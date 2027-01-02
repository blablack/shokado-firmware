//! Drawing the screens on the second core (issue #40). The M7 copies what they show into
//! the second core's memory, the M4 draws all of a picture from that copy with the blitter,
//! and the M7 shows it. So drawing no longer keeps the sound waiting, only the copying does.

use core::mem::size_of;

use shokado_proto::engine::{Bank, Engine};
use shokado_proto::project::Project;
use shokado_proto::ui::tiles::{self, Op, Prints};
use shokado_proto::ui::{Studio, Ui};

use crate::blitter::Blitter;
use crate::display::Display;
use crate::groove::{BANK, POOL, POOL_LEN, PROJECT};
use crate::screen;
use crate::second_core;
use crate::timing::{self, Part};

/// In the second core's memory, in this order. Its program, mailbox and stack come after,
/// see second_core.rs. Stock's sleeping stack at 3003BCD8 is left alone. The project and
/// the bank are too big for it: the second core reads those where they are.
const UI: u32 = 0x3000_A000;
const ENGINE: u32 = 0x3001_4000;
/// What each of the two pictures holds, so that only what changes is painted.
const PRINTS: u32 = ENGINE - size_of::<[Prints; 2]>() as u32;
const END: u32 = 0x3003_5000;
const _: () = assert!(crate::far::END <= UI);
const _: () = assert!(size_of::<Ui>() <= (PRINTS - UI) as usize);
const _: () = assert!(size_of::<Engine>() <= (END - ENGINE) as usize);

/// A picture that we have waited this long for won't come. The loop can be busy for longer
/// than that, as when a project opens, so each turn counts for no more than `TURN_MS`.
const GIVE_UP_MS: u32 = 1_000;
const TURN_MS: u32 = 20;

/// Draws with the second core, if it runs our program.
#[derive(Default)]
pub struct SecondScreen {
    /// When the picture that is being drawn was asked for.
    since: Option<u32>,
    /// How long we have waited for it, and when we last looked.
    waited: u32,
    looked: u32,
    /// It didn't finish a picture in time: how long it had, until that was said.
    pub gave_up: Option<u32>,
    /// The longest a picture has taken, for the log.
    pub slowest_ms: u32,
    /// How long the last one took, and all of them since the monitor asked.
    pub last_ms: u32,
    drawing_ms: u32,
    /// Which pictures hold what their prints say. Not after anything else drew into them.
    known: [bool; 2],
}

/// Where the second core writes down a picture before it paints it, behind the file that
/// is read. Of the big memory, as it is much: at most about 5500 boxes and letters.
const LIST: u32 = 0xC420_0000;
const LIST_LEN: usize = 16_384;
const _: () = assert!(crate::files::FILE as u64 + crate::files::FILE_MAX <= LIST as u64);
const _: () = assert!(LIST as usize + size_of::<[Op; LIST_LEN]>() <= PROJECT as usize);

/// The job's argument: which picture, and whether it is known.
const KNOWN: u32 = 2;

impl SecondScreen {
    /// Call at each turn. False: the second core doesn't draw, so the caller must.
    pub fn turn(
        &mut self,
        display: &mut Display,
        ui: &mut Ui,
        studio: &Studio,
        (now, held): (u32, bool),
    ) -> bool {
        if !second_core::ready() {
            return false;
        }
        if let Some(since) = self.since {
            let took = now.wrapping_sub(since);
            if second_core::busy() {
                self.waited += now.wrapping_sub(self.looked).min(TURN_MS);
                self.looked = now;
                if self.waited > GIVE_UP_MS {
                    second_core::give_up();
                    self.since = None;
                    self.gave_up = Some(took);
                }
                return true;
            }
            self.since = None;
            self.slowest_ms = self.slowest_ms.max(took);
            self.last_ms = took;
            self.drawing_ms += took;
            // Safe: the second core is done with the copy.
            ui.take_drawn(unsafe { &*(UI as *const Ui) });
            if second_core::result() == 0 {
                second_core::give_up();
                self.gave_up = Some(took);
                return false;
            }
            screen::swap();
        }
        let before = timing::now();
        // The picture to draw into is on the screen until the swap happens.
        if !held && !screen::swapping() {
            display.forget();
            copy(ui, UI);
            copy(&*studio.engine, ENGINE);
            let hidden = 1 - screen::front();
            let known = if self.known[hidden] { KNOWN } else { 0 };
            self.known[hidden] = true;
            second_core::run(draw_picture, hidden as u32 | known);
            self.since = Some(now);
            (self.waited, self.looked) = (0, now);
        }
        timing::took(Part::Draw, before);
        true
    }

    /// Percent of the last `ms` milliseconds that the second core was drawing. Starts over.
    pub fn take_drawing(&mut self, ms: u32) -> u16 {
        let drawing = core::mem::take(&mut self.drawing_ms);
        (drawing * 100 / ms.max(1)).min(100) as u16
    }

    /// Wait until nothing draws any more: before the M7 draws itself, or uses the big
    /// memory for something else.
    pub fn rest(&mut self) {
        second_core::rest();
        self.since = None;
        // What comes now may draw into the pictures.
        self.known = [false; 2];
    }
}

fn copy<T>(from: &T, to: u32) {
    // Safe: the sizes are checked above, and the second core is between two jobs.
    unsafe { core::ptr::copy_nonoverlapping(from, to as *mut T, 1) }
}

/// Runs on the second core. 0 if the blitter failed.
extern "C" fn draw_picture(job: u32) -> u32 {
    let (picture, known) = (job & !KNOWN, job & KNOWN != 0);
    // Safe: the M7 wrote the copies before it gave this job, and leaves them alone until it
    // is done. The project and the bank it may change meanwhile, which shows in part until
    // the next picture: every number that is used to look something up is checked where it
    // is used, and before a project or sounds are replaced, the M7 waits for us.
    unsafe {
        let ui = &mut *(UI as *mut Ui);
        let studio = Studio {
            engine: &mut *(ENGINE as *mut Engine),
            // Drawing only reads it.
            project: &mut *(PROJECT as *mut Project),
            bank: &*(BANK as *const Bank),
            data: core::slice::from_raw_parts(POOL as *const i16, POOL_LEN),
        };
        let mut blitter = Blitter::new(picture as usize);
        // Only this job uses them.
        let painted = &mut (*(PRINTS as *mut [Prints; 2]))[picture as usize];
        let list = core::slice::from_raw_parts_mut(LIST as *mut Op, LIST_LEN);
        tiles::paint_changes(painted, known, list, &mut blitter, |canvas| {
            ui.draw(canvas, &studio);
        });
        u32::from(blitter.finish())
    }
}
