//! The count on made-up readings.

use super::*;

const EVERY_MS: u32 = 10_000;

struct Run {
    gauge: Gauge,
    now: u32,
}

impl Run {
    fn new() -> Self {
        Self {
            gauge: Gauge::default(),
            now: 0,
        }
    }

    fn read(&mut self, millivolts: u16, milliamps: i32, charging: bool, powered: bool) -> u8 {
        let mut battery = Battery {
            millivolts,
            milliamps: Some(milliamps),
            charging,
            powered,
            percent: 0,
        };
        self.now += EVERY_MS;
        self.gauge.read(&mut battery, self.now);
        battery.percent
    }

    fn on_battery(&mut self, millivolts: u16, milliamps: i32) -> u8 {
        self.read(millivolts, -milliamps, false, false)
    }

    /// Draw this much in one hour.
    fn draw(&mut self, milliamps: i32, hours: i32) -> u8 {
        let mut percent = 0;
        for _ in 0..hours * 360 {
            percent = self.on_battery(3900, milliamps);
        }
        percent
    }

    fn charged_full(&mut self) -> u8 {
        for _ in 0..2 {
            self.read(4090, 0, false, true);
        }
        self.read(4074, 0, false, true)
    }

    fn run_empty(&mut self) -> u8 {
        for _ in 0..2 {
            self.on_battery(3480, 700);
        }
        self.on_battery(3480, 700)
    }
}

#[test]
fn the_voltage_until_a_capacity_is_learned() {
    let mut run = Run::new();
    assert_eq!(run.charged_full(), 100);
    assert_eq!(run.gauge.saved().drawn, 0);
    assert_eq!(run.draw(720, 1), 70, "3.9 V on the curve");
    assert_eq!(run.gauge.saved().drawn, 720);
    assert_eq!(run.gauge.saved().capacity, 0);
}

#[test]
fn learned_from_full_to_nearly_empty_then_counted() {
    let mut run = Run::new();
    run.charged_full();
    run.draw(720, 5);
    assert_eq!(run.run_empty(), 10);
    let capacity = run.gauge.saved().capacity;
    assert!((3990..=4020).contains(&capacity), "{capacity}");
    for _ in 0..30 {
        run.on_battery(3480, 700);
    }
    assert_eq!(run.gauge.saved().capacity, capacity, "once a run");
    run.charged_full();
    assert_eq!(run.draw(1000, 1), 76, "counted, whatever the voltage");
    // Charging it back.
    for _ in 0..180 {
        run.read(4090, 1000, true, true);
    }
    assert_eq!(run.read(4090, 1000, true, true), 88);
    for _ in 0..360 {
        run.read(4090, 1000, true, true);
    }
    assert_eq!(
        run.read(4090, 1000, true, true),
        99,
        "not before it is done"
    );
    assert_eq!(run.charged_full(), 100);
}

#[test]
fn an_older_battery_is_followed() {
    let mut run = Run::new();
    run.gauge.restore(Saved {
        capacity: 4000,
        ..Saved::NONE
    });
    run.charged_full();
    run.draw(720, 3);
    run.run_empty();
    let capacity = run.gauge.saved().capacity;
    assert!((3190..=3230).contains(&capacity), "{capacity}");
}

#[test]
fn what_is_not_believed() {
    // Empty without a full battery before it, or after hardly anything.
    let mut run = Run::new();
    run.draw(720, 3);
    run.run_empty();
    assert_eq!(run.gauge.saved(), Saved::NONE);
    run.charged_full();
    run.run_empty();
    assert_eq!(run.gauge.saved().capacity, 0, "too little to be a battery");
    // One high reading with no charging isn't full, a long hole loses the count.
    let mut run = Run::new();
    run.on_battery(3900, 700);
    run.read(4090, 0, false, true);
    assert_eq!(run.gauge.saved().drawn, NO_COUNT);
    run.charged_full();
    run.now += LONGEST_GAP_MS;
    run.on_battery(3900, 700);
    assert_eq!(run.gauge.saved().drawn, NO_COUNT);
}

#[test]
fn full_at_rest_at_the_start() {
    let mut run = Run::new();
    run.on_battery(4070, 300);
    assert_eq!(run.gauge.saved().drawn, 0);
    let mut run = Run::new();
    run.on_battery(3950, 300);
    assert_eq!(run.gauge.saved().drawn, NO_COUNT);
}

#[test]
fn taken_up_from_the_card_if_the_voltage_fits() {
    let saved = Saved {
        capacity: 4000,
        drawn: 1000,
        millivolts: 3800,
    };
    let restored = |millivolts| {
        let mut run = Run::new();
        run.on_battery(millivolts, 0);
        run.gauge.restore(saved);
        (run.gauge.saved().capacity, run.gauge.saved().drawn)
    };
    assert_eq!(restored(3900), (4000, 1000));
    assert_eq!(restored(4020), (4000, NO_COUNT), "charged meanwhile");
    assert_eq!(restored(3650), (4000, NO_COUNT), "used meanwhile");
    assert_eq!(restored(4070), (4000, 0), "full at rest goes first");
    let nearly = Saved {
        capacity: 1,
        ..saved
    };
    let mut run = Run::new();
    run.gauge.restore(nearly);
    assert_eq!(run.gauge.saved().capacity, 0, "no battery is that small");
}

#[test]
fn charged_while_off_and_started_on_battery() {
    let mut off = Run::new();
    off.charged_full();
    let mut on = Run::new();
    // A full battery sags with the bento running from it.
    on.on_battery(3950, 700);
    on.gauge.restore(off.gauge.saved());
    assert_eq!(on.gauge.saved().drawn, 0);
}

#[test]
fn small_changes_are_not_worth_writing() {
    let saved = |drawn| Saved {
        capacity: 4000,
        drawn,
        millivolts: 3800,
    };
    assert!(!saved(1049).differs(&saved(1000)));
    assert!(saved(950).differs(&saved(1000)));
    assert!(saved(NO_COUNT).differs(&saved(NO_COUNT - 1)));
    assert!(!Saved::NONE.differs(&Saved::NONE));
}
