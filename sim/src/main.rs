//! Shokado's screens and controls in a window, to try how it works before it runs on the
//! bento. The screens and the sound engine are the bento's own code, from `proto/`.
//!
//!   cargo run --release -p shokado-sim [-- <folder>]
//!   cargo run --release -p shokado-sim -- --shots <folder>
//!
//! With a folder that has `Kits/A` and `Keys/Piano`, like the test card, those are loaded
//! on tracks 1 and 3. Projects are saved in `target/sim-projects/`.

mod audio;
mod demo;
mod hands;
mod library;
mod machine;
mod panel;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use minifb::{Window, WindowOptions};
use shokado_proto::resample;
use shokado_proto::ui::canvas::Canvas;
use shokado_proto::ui::{buttons, Request, Ui, HEIGHT, WIDTH};

use crate::machine::Machine;

/// The window: the knobs, the screen, and the buttons and pads.
pub const WINDOW_HIGH: usize = HEIGHT + panel::HIGH;

/// A 16 bit pixel as the window wants it.
fn widen(pixel: u16) -> u32 {
    let pixel = u32::from(pixel);
    let (red, green, blue) = (pixel >> 11, pixel >> 5 & 0x3F, pixel & 0x1F);
    (red << 3 | red >> 2) << 16 | (green << 2 | green >> 4) << 8 | (blue << 3 | blue >> 2)
}

/// Draw the screen and the panel.
fn paint(ui: &mut Ui, machine: &mut Machine, panel: &panel::Panel, picture: &mut [u16]) {
    let studio = machine.studio();
    let screen = &mut picture[panel::SCREEN_AT * WIDTH..][..WIDTH * HEIGHT];
    ui.draw(&mut Canvas::new(screen, WIDTH, HEIGHT), &studio);
    let mut canvas = Canvas::new(picture, WIDTH, WINDOW_HIGH);
    panel.draw(&mut canvas, &ui.lights(&studio));
}

/// Do what the screens can't do themselves.
fn serve(request: Request, ui: &mut Ui, machine: &mut Machine) {
    let message = match request {
        Request::Open(number) => machine.open(ui, number),
        Request::Save | Request::SaveCopy => match machine.save(ui, request == Request::SaveCopy) {
            Ok(message) => message,
            Err(why) => {
                ui.give_up();
                format!("Not saved: {why}")
            }
        },
        Request::SaveAs | Request::SaveOver => {
            match machine.save_typed(ui, request == Request::SaveOver) {
                Ok(message) => message,
                Err(why) => {
                    ui.give_up();
                    format!("Not saved: {why}")
                }
            }
        }
        Request::Preset(ask) => match machine.preset(ui, ask) {
            Some(message) => message,
            None => return,
        },
        Request::Make(kind) => machine.make(ui, kind),
        Request::StepBack => machine.step_back(ui.track()),
        Request::New => {
            machine.clear(ui);
            let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            let random = clock.map_or(0, |time| time.subsec_micros());
            let key =
                shokado_proto::ui::scale::new_key(ui.extras.new_root, ui.extras.new_scale, random);
            (machine.project.root, machine.project.scale) = key;
            "New project".to_string()
        }
        // The demo says how much it is.
        Request::CardRoom => return,
        Request::SaveSystem => "Pad settings are only kept on the bento".to_string(),
        Request::Delete(_) => "Projects are only deleted on the bento".to_string(),
        Request::Rename => "Projects are only renamed on the bento".to_string(),
        Request::CardMode => "microSD mode is only on the bento".to_string(),
        Request::Idea(_) | Request::IdeaBack => {
            "Random ideas are only made on the bento".to_string()
        }
        Request::ExportStems | Request::NextStem => {
            "Stems are only exported on the bento".to_string()
        }
        Request::SaveTake => match machine.save_take() {
            Some(Ok(message)) => message,
            Some(Err(why)) => format!("Not saved: {why}"),
            None => return,
        },
        // The PC never turns off with unsaved work.
        Request::Recover | Request::ForgetRecovery | Request::Start => return,
        Request::SaveTemplate => "Templates are only kept on the bento".to_string(),
        Request::BackToStock => "The bento would restart into stock now".to_string(),
        Request::Projects => {
            machine.list_projects(ui);
            return;
        }
        Request::Undo | Request::Redo => {
            machine.step_history(ui, request == Request::Redo);
            return;
        }
    };
    ui.say(&message);
}

fn run(machine: Arc<Mutex<Machine>>, mut ui: Ui) -> Result<(), minifb::Error> {
    let mut window = Window::new("Shokado", WIDTH, WINDOW_HIGH, WindowOptions::default())?;
    window.set_target_fps(60);
    let sound = audio::start(Arc::clone(&machine));
    if let Err(why) = &sound {
        eprintln!("no sound: {why}");
    }
    let mut hands = hands::Hands::default();
    let mut panel = panel::Panel::default();
    let mut picture = vec![0u16; WIDTH * WINDOW_HIGH];
    let mut shown = vec![0u32; WIDTH * WINDOW_HIGH];
    let start = Instant::now();
    let mut made = 0;
    let mut reported = 0;
    ui.splash(0);
    while window.is_open() {
        {
            let mut machine = machine.lock().expect("the sound thread crashed");
            if sound.is_err() {
                // Nothing plays, but the sequencer should still move.
                let due = start.elapsed().as_millis() as u64 * 48;
                for _ in made..due {
                    machine.next();
                }
                made = due;
            }
            let now = start.elapsed().as_millis() as u32;
            ui.frame(now);
            ui.follow(&mut machine.studio());
            hands.apply(&window, &mut ui, &mut machine, &mut panel);
            if let Some(request) = ui.take_request() {
                serve(request, &mut ui, &mut machine);
            }
            if machine.engine.take.state() == resample::State::Done {
                serve(Request::SaveTake, &mut ui, &mut machine);
            }
            machine.follow_history(&mut ui);
            machine.serve_presets(&mut ui);
            if now >= reported {
                machine.report(&mut ui);
                reported = now + 500;
            }
            paint(&mut ui, &mut machine, &panel, &mut picture);
        }
        for (to, from) in shown.iter_mut().zip(&picture) {
            *to = widen(*from);
        }
        window.update_with_buffer(&shown, WIDTH, WINDOW_HIGH)?;
    }
    Ok(())
}

/// Write a picture of every page, to look at without a window.
fn shots(folder: &Path, machine: &mut Machine, ui: &mut Ui) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let panel = panel::Panel::default();
    let mut picture = vec![0u16; WIDTH * WINDOW_HIGH];
    machine.engine.play(&machine.project, false);
    for _ in 0..48_000 * 5 / 4 {
        machine.next();
    }
    let mut save = |ui: &mut Ui, machine: &mut Machine, name: &str| {
        machine.serve_presets(ui);
        machine.report(ui);
        paint(ui, machine, &panel, &mut picture);
        let mut file = format!("P6\n{WIDTH} {WINDOW_HIGH}\n255\n").into_bytes();
        for pixel in &picture {
            file.extend(&widen(*pixel).to_be_bytes()[1..]);
        }
        std::fs::write(folder.join(format!("{name}.ppm")), file)
    };
    ui.splash(0);
    save(ui, machine, "splash")?;
    ui.loading("Evening set");
    save(ui, machine, "splash-loading")?;
    ui.loaded();
    let mut now = 10_000;
    ui.frame(now);
    for (button, name) in [
        (buttons::TRACKS, "tracks"),
        (buttons::INST, "inst"),
        (buttons::SEQ, "notes-drums"),
        (buttons::LAUNCH, "launch"),
        (buttons::SONG, "song"),
        (buttons::MIXER, "mixer"),
        (buttons::MIXER, "mixer-eq"),
        (buttons::MIXER, "mixer-sends"),
        (buttons::MIXER, "mixer-master"),
        (buttons::FX, "fx"),
        (buttons::FX, "fx-sends"),
        (buttons::PROJ, "proj"),
    ] {
        press(ui, machine, button);
        save(ui, machine, name)?;
    }
    press(ui, machine, buttons::SCENE);
    save(ui, machine, "scene")?;
    press(ui, machine, buttons::PROJ);
    // Proj again goes to its next tab, and once more back to the project.
    to_tab(ui, machine, buttons::PROJ, 0);
    save(ui, machine, "proj")?;
    ui.touch(1244, 460, &mut machine.studio());
    save(ui, machine, "proj-menu")?;
    ui.touch(1244, 460, &mut machine.studio());
    for (tab, name) in [(1, "proj-projects"), (2, "proj-setup"), (3, "proj-bento")] {
        to_tab(ui, machine, buttons::PROJ, tab);
        if let Some(Request::Projects) = ui.take_request() {
            machine.list_projects(ui);
        }
        save(ui, machine, name)?;
    }
    // Leave Proj as it came.
    to_tab(ui, machine, buttons::PROJ, 0);
    // A track of keys: notes, its presets, and the drawer.
    press(ui, machine, buttons::DOWN);
    press(ui, machine, buttons::SEQ);
    save(ui, machine, "notes-keys")?;
    ui.knob(0, 1, &mut machine.studio());
    save(ui, machine, "drawer")?;
    now += 10_000;
    ui.frame(now);
    // The preset button of the second track, then into the first folders.
    press(ui, machine, buttons::TRACKS);
    save(ui, machine, "tracks")?;
    ui.touch(228, 412, &mut machine.studio());
    save(ui, machine, "presets-top")?;
    for _ in 0..2 {
        ui.touch(798, 99, &mut machine.studio());
        if let Some(Request::Preset(ask)) = ui.take_request() {
            machine.preset(ui, ask);
        }
        save(ui, machine, "presets")?;
    }
    instrument_shots(ui, machine, &mut save)?;
    Ok(())
}

/// Writes the picture of what is on the screen now under a name.
type Save<'a> = dyn FnMut(&mut Ui, &mut Machine, &str) -> std::io::Result<()> + 'a;

fn instrument_shots(ui: &mut Ui, machine: &mut Machine, save: &mut Save) -> std::io::Result<()> {
    // Every kind of instrument, tab by tab.
    for (track, name, tabs) in [
        (2, "keys", &["sample", "envelope", "filter", "play"][..]),
        (3, "granular", &["grain"]),
        (4, "wavetable", &["waves", "envelope"]),
        (5, "sampler", &["sample"]),
    ] {
        press(ui, machine, buttons::TRACKS);
        // A tap goes by what was last drawn.
        save(ui, machine, "tracks")?;
        ui.touch(track * 160 + 80, 120, &mut machine.studio());
        for (n, tab) in tabs.iter().enumerate() {
            press(ui, machine, buttons::INST);
            // The page keeps its tab, so go round to the first one.
            if n == 0 && ui.tab_shown(&machine.project) != 0 {
                to_tab(ui, machine, buttons::INST, 0);
            }
            save(ui, machine, &format!("{name}-{tab}"))?;
        }
    }
    // The arpeggiator on, and the question before going back to stock.
    press(ui, machine, buttons::TRACKS);
    save(ui, machine, "tracks")?;
    ui.touch(400, 120, &mut machine.studio());
    to_tab(ui, machine, buttons::INST, 4);
    save(ui, machine, "keys-play")?;
    ui.touch(1202, 38, &mut machine.studio());
    ui.touch(400, 38, &mut machine.studio());
    save(ui, machine, "keys-play-on")?;
    press(ui, machine, buttons::TRACKS);
    save(ui, machine, "tracks-arp")?;
    // Pad settings, from Setup's menu.
    to_tab(ui, machine, buttons::PROJ, 2);
    ui.touch(1244, 460, &mut machine.studio());
    save(ui, machine, "setup-menu")?;
    ui.touch(1090, 400, &mut machine.studio());
    ui.pad_reading(3, 2704);
    save(ui, machine, "pad-settings")?;
    Ok(())
}

/// Press a page's button until the page shows this tab.
fn to_tab(ui: &mut Ui, machine: &mut Machine, button: usize, tab: usize) {
    loop {
        press(ui, machine, button);
        if ui.tab_shown(&machine.project) == tab {
            return;
        }
    }
}

fn press(ui: &mut Ui, machine: &mut Machine, button: usize) {
    ui.button(button, true, &mut machine.studio());
    ui.button(button, false, &mut machine.studio());
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args().skip(1);
    let first = arguments.next();
    let mut ui = Ui::new();
    let mut machine = Machine::new();
    demo::fill(&mut machine, &mut ui);
    let mut presets = demo::presets();
    if let Some(folder) = first.as_deref().filter(|folder| !folder.starts_with('-')) {
        let card = library::from_folder(Path::new(folder));
        presets.push(library::Item::Folder("From the card".to_string(), card));
    }
    machine.library = library::Library::new(presets);
    match first.as_deref() {
        Some("--shots") => {
            let folder = arguments.next().ok_or("--shots needs a folder")?;
            machine.list_projects(&mut ui);
            shots(Path::new(&folder), &mut machine, &mut ui)?;
            return Ok(());
        }
        Some(folder) => machine.load_card(&mut ui, Path::new(folder))?,
        None => {}
    }
    machine.list_projects(&mut ui);
    machine.forget_history();
    run(Arc::new(Mutex::new(machine)), ui)?;
    Ok(())
}
