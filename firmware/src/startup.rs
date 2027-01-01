//! What the groovebox opens with (#74): nothing, the last project or a template. And keeping
//! the template and the name of the last project.

use super::*;
use crate::crash;
use shokado_proto::crc32;
use shokado_proto::system::{START_LAST, START_TEMPLATE};

/// The file of the template. It doesn't end like a project, so it isn't in their list.
const TEMPLATE: &str = "template.json";

/// Put a full battery into the settings on the card while the groovebox isn't open, as when
/// off (#194): unplugging or a restart would lose it. Takes what the card knows of the
/// capacity into `gauge`. A card without settings is left alone.
#[inline(never)]
pub fn keep_full(
    time: &mut Millis,
    say: &mut impl Write,
    gauge: &mut Gauge,
) -> Result<(), &'static str> {
    let (card, volume) = files::open_card(time)?;
    let mut disk = CardDisk::new(&card, time);
    let Some(mut folder) = volume.folder_at(&mut disk, FOLDER)? else {
        return Ok(());
    };
    let mut name = Name::new();
    let entry = loop {
        match volume.next(&mut disk, &mut folder, &mut name)? {
            None => return Ok(()),
            Some(entry) if !entry.folder && name.as_str().eq_ignore_ascii_case(system::FILE) => {
                break entry
            }
            Some(_) => {}
        }
    };
    let text = files::read_file(time, &card, &volume, &entry)?;
    let text = core::str::from_utf8(text).map_err(|_| "system.json looks damaged")?;
    let mut settings = system::read(text)?;
    gauge.restore(settings.battery);
    let saved = gauge.saved();
    if !saved.differs(&settings.battery) {
        return Ok(());
    }
    settings.battery = saved;
    // Safe: only saving uses this part of the memory, one file at a time.
    let bytes = unsafe { core::slice::from_raw_parts_mut(TEXT as *mut u8, project_file::TEXT_MAX) };
    let mut text = Text { bytes, len: 0 };
    system::write(&settings, &mut text).map_err(|_| "no room")?;
    let len = text.len;
    watchdog::feed();
    let mut disk = CardDisk::new(&card, time);
    volume.save(&mut disk, FOLDER, system::FILE, &text.bytes[..len])?;
    let _ = write!(say, "# groove ok: saved {FOLDER}/{}\r\n", system::FILE);
    Ok(())
}

impl Session {
    pub fn start_up_next(&mut self) {
        self.screens.start_up();
    }

    /// Open what the settings say. If that doesn't work we start empty, and say why.
    #[inline(never)]
    pub(super) fn start_up(
        &mut self,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        let extras = &self.screens.extras;
        let last = extras.last_project;
        let template = match extras.start {
            START_LAST if !last.as_str().is_empty() => false,
            START_TEMPLATE => true,
            _ => return Ok(()),
        };
        let what = if template { TEMPLATE } else { last.as_str() };
        let mark = crc32(what.as_bytes());
        let result = if crash::was_opening(mark) {
            Err("the bento restarted while opening it")
        } else {
            crash::opening(mark);
            self.screens
                .loading(if template { "the template" } else { what });
            self.draw_all();
            if template {
                self.open_template(time, say)
            } else {
                self.open(time, last.as_str(), say)
            }
        };
        // Whatever came of it, the next start may try again.
        crash::opened();
        self.screens.loaded();
        match result {
            Ok(()) => self.screens.say("Loaded"),
            Err(why) => {
                let mut message = Label::EMPTY;
                let _ = write!(message, "Started empty: {why}");
                self.screens.say(message.as_str());
                let _ = write!(say, "# groove {what}: {why}\r\n");
            }
        }
        Ok(())
    }

    fn open_template(
        &mut self,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        let missing = self.read_project(time, (FOLDER, TEMPLATE), say)?;
        // A new project, without a name.
        self.opened("");
        let _ = write!(
            say,
            "# groove ok: opened the template, {missing} missing\r\n"
        );
        Ok(())
    }

    /// Keep the project as the template. The project stays as it is, saved or not.
    #[inline(never)]
    pub(super) fn save_template(
        &mut self,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        // Safe: only saving uses this part of the memory, one file at a time.
        let bytes =
            unsafe { core::slice::from_raw_parts_mut(TEXT as *mut u8, project_file::TEXT_MAX) };
        let mut text = Text { bytes, len: 0 };
        self.screens
            .write_project(self.project, &mut text)
            .map_err(|_| "the project is too big")?;
        let len = text.len;
        watchdog::feed();
        let (card, volume) = files::open_card(time)?;
        let mut disk = CardDisk::new(&card, time);
        volume.save(&mut disk, FOLDER, TEMPLATE, &text.bytes[..len])?;
        self.screens.say("Saved as the template");
        let _ = write!(say, "# groove ok: saved {FOLDER}/{TEMPLATE}\r\n");
        Ok(())
    }

    /// Save under the typed name, then delete the file of the old one (#54). A name that
    /// another project has is refused.
    #[inline(never)]
    pub(super) fn rename_project(
        &mut self,
        time: &mut Millis,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        let (mut old, mut new) = (Label::EMPTY, Label::EMPTY);
        let _ = old.write_str(self.screens.project_name());
        let _ = new.write_str(self.screens.typed_name());
        if old.as_str().eq_ignore_ascii_case(new.as_str()) {
            return self.save_showing(time, old.as_str(), say);
        }
        if project_exists(time, new.as_str())? {
            self.screens.say("A project of that name is there");
            return Ok(());
        }
        self.save_showing(time, new.as_str(), say)?;
        let mut file = [0; 64];
        let file = file_name(&mut file, old.as_str())?;
        watchdog::feed();
        let (card, volume) = files::open_card(time)?;
        let mut disk = CardDisk::new(&card, time);
        volume.delete_project(&mut disk, file)?;
        self.list_projects(time)
    }

    /// Delete a project of the list (#110). The open one stays, as one that was never
    /// saved, and one that was to open at the next start is not looked for then.
    #[inline(never)]
    pub(super) fn delete_project(
        &mut self,
        time: &mut Millis,
        number: usize,
        say: &mut impl Write,
    ) -> Result<(), &'static str> {
        let mut name = Label::EMPTY;
        let found = self.screens.project_at(number).ok_or("no such project")?;
        let _ = name.write_str(found);
        let mut file = [0; 64];
        let file = file_name(&mut file, name.as_str())?;
        watchdog::feed();
        let (card, volume) = files::open_card(time)?;
        let mut disk = CardDisk::new(&card, time);
        volume.delete_project(&mut disk, file)?;
        // The card doesn't tell capitals apart, so neither do we.
        if self
            .screens
            .project_name()
            .eq_ignore_ascii_case(name.as_str())
        {
            (self.changes.deleted, self.changes.changed) = (true, true);
            self.screens.set_project("", true);
        }
        let last = self.screens.extras.last_project;
        if self.settings_read && last.as_str().eq_ignore_ascii_case(name.as_str()) {
            self.screens.extras.last_project = Label::EMPTY;
            self.write_system(time, say)?;
        }
        self.list_projects(time)?;
        self.screens.say("Deleted");
        let _ = write!(say, "# groove ok: deleted {PROJECTS}/{file}\r\n");
        Ok(())
    }

    /// After a project was opened or saved: it is the one to start with next time.
    /// Not built into its callers, which are deep in the stack already.
    #[inline(never)]
    pub(super) fn remember(&mut self, time: &mut Millis, say: &mut impl Write) {
        let mut name = Label::EMPTY;
        let _ = name.write_str(self.screens.project_name());
        // The card doesn't tell capitals apart, so neither do we: no write for those.
        let last = self.screens.extras.last_project;
        if !self.settings_read || last.as_str().eq_ignore_ascii_case(name.as_str()) {
            return;
        }
        self.screens.extras.last_project = name;
        // The project's work is done, so a failure here isn't its.
        if let Err(why) = self.write_system(time, say) {
            let _ = write!(say, "# groove settings: {why}\r\n");
        }
    }
}
