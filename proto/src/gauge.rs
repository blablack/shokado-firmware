//! How full the battery is (#39): the current that goes in and out is counted from a full
//! battery, and what it holds is learned from a run down to nearly empty. Until then the
//! percentage comes from the voltage.
//!
//! The levels for full and empty are read off the curve, not measured on a battery that ran out.

use crate::charger;

/// What the charger said last, and the percentage that we make of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Battery {
    pub millivolts: u16,
    /// Into the battery, negative out of it. None if the meter has no number.
    pub milliamps: Option<i32>,
    pub charging: bool,
    /// Power comes in over USB.
    pub powered: bool,
    pub percent: u8,
}

/// What is kept on the card, in `system.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Saved {
    /// What the battery holds, in mAh. 0: not learned.
    pub capacity: u16,
    /// Taken out since it was full, in mAh, or [`NO_COUNT`].
    pub drawn: u16,
    /// The voltage when this was saved, to tell whether the battery was charged or used
    /// without us counting.
    pub millivolts: u16,
}

pub const NO_COUNT: u16 = u16::MAX;

impl Saved {
    pub const NONE: Self = Self {
        capacity: 0,
        drawn: NO_COUNT,
        millivolts: 0,
    };

    /// Is it worth writing the card for this, when `old` is there?
    pub fn differs(&self, old: &Self) -> bool {
        const WORTH_MAH: u16 = 50;
        self.capacity != old.capacity
            || (self.drawn == NO_COUNT) != (old.drawn == NO_COUNT)
            || self.drawn.abs_diff(old.drawn) >= WORTH_MAH
    }
}

/// A battery that isn't being charged is full from here, at rest or with USB power.
const FULL_MV: u16 = 4040;
/// With no more current than this it is at rest.
const REST_MA: u32 = 20;
/// Nearly empty: this low while the bento runs from it, and then this much is left.
const EMPTY_MV: u16 = 3500;
const EMPTY_LEFT: i32 = 10;
/// Readings in a row before a full or empty battery is believed.
const SURE: u8 = 3;
/// Longer than this without a reading, and the count is lost.
const LONGEST_GAP_MS: u32 = 120_000;
/// What a learned capacity may be, in mAh. Anything else is a wrong count.
const PLAUSIBLE: core::ops::RangeInclusive<i32> = 1_000..=15_000;
/// How far the voltage at the start may be under and over the saved one. It is higher when
/// little was drawing from the battery just before.
const BELOW_MV: u16 = 100;
const ABOVE_MV: u16 = 200;
/// A battery saved as full reads this far under at most, with the bento running from it (#194).
const FULL_BELOW_MV: u16 = 150;
const SECONDS: i32 = 3600;

#[derive(Default)]
pub struct Gauge {
    capacity: u16,
    /// Taken out since full, in mAs.
    drawn: Option<i32>,
    last: Battery,
    /// When the last reading was, and the voltage at the first one, with little drawing.
    at: Option<u32>,
    first_mv: Option<u16>,
    full: u8,
    empty: u8,
    /// The count from full may still teach us the capacity.
    armed: bool,
    restored: bool,
}

impl Gauge {
    /// Take a reading, `now` in ms, and say in it how full the battery is.
    pub fn read(&mut self, battery: &mut Battery, now: u32) {
        let first = self.first_mv.is_none() && battery.millivolts >= charger::BATTERY_MV;
        if first {
            self.first_mv = Some(battery.millivolts);
        }
        self.count(battery.milliamps, now);
        let idle = !battery.charging && battery.millivolts >= FULL_MV;
        let done = idle
            && battery.powered
            && battery
                .milliamps
                .is_some_and(|ma| ma.unsigned_abs() <= REST_MA);
        self.full = if done { self.full.saturating_add(1) } else { 0 };
        if self.full >= SURE || (first && idle && !battery.powered) {
            (self.drawn, self.armed) = (Some(0), true);
        }
        self.learn(battery);
        battery.percent = self.percent(battery);
        self.last = *battery;
    }

    fn count(&mut self, milliamps: Option<i32>, now: u32) {
        let ms = self.at.map_or(0, |at| now.wrapping_sub(at));
        self.at = Some(now);
        if ms > LONGEST_GAP_MS {
            self.drawn = None;
        }
        let milliamps = milliamps.or(self.last.milliamps).unwrap_or(0);
        let moved = milliamps * ms as i32 / 1000;
        let most = *PLAUSIBLE.end() * SECONDS;
        self.drawn = self.drawn.map(|drawn| (drawn - moved).clamp(0, most));
    }

    /// Nearly empty: what was drawn since full is most of what it holds.
    fn learn(&mut self, battery: &Battery) {
        let empty = battery.millivolts <= EMPTY_MV && battery.milliamps.is_some_and(|ma| ma < 0);
        self.empty = if empty {
            self.empty.saturating_add(1)
        } else {
            0
        };
        let Some(drawn) = self.drawn else {
            return;
        };
        if !self.armed || self.empty < SURE {
            return;
        }
        let measured = drawn / (SECONDS * (100 - EMPTY_LEFT) / 100);
        if !PLAUSIBLE.contains(&measured) {
            return;
        }
        // Half of the old, so that one odd run doesn't decide, and it still follows ageing.
        let old = i32::from(self.capacity);
        let capacity = if old == 0 {
            measured
        } else {
            (old + measured) / 2
        };
        self.capacity = capacity as u16;
        // The voltage says where we are.
        self.drawn = Some(capacity * (SECONDS * (100 - EMPTY_LEFT) / 100));
        self.armed = false;
    }

    fn percent(&self, battery: &Battery) -> u8 {
        let percent = match self.drawn {
            _ if self.full >= SURE => 100,
            Some(drawn) if self.capacity > 0 => {
                let used = drawn / (i32::from(self.capacity) * SECONDS / 100);
                (100 - used).max(0) as u32
            }
            _ => charger::percent(battery.millivolts, battery.charging),
        };
        percent.min(if battery.charging { 99 } else { 100 }) as u8
    }

    /// Take up what the card had, once. What we know from this run goes before it.
    pub fn restore(&mut self, saved: Saved) {
        if core::mem::replace(&mut self.restored, true) {
            return;
        }
        if self.capacity == 0 && PLAUSIBLE.contains(&i32::from(saved.capacity)) {
            self.capacity = saved.capacity;
        }
        let below = if saved.drawn == 0 {
            FULL_BELOW_MV
        } else {
            BELOW_MV
        };
        let near = |first: u16| {
            (saved.millivolts.saturating_sub(below)..=saved.millivolts.saturating_add(ABOVE_MV))
                .contains(&first)
        };
        if self.drawn.is_none() && saved.drawn != NO_COUNT && self.first_mv.is_some_and(near) {
            let drawn = i32::from(saved.drawn) * SECONDS;
            self.drawn = Some(drawn);
            // Not again near empty, or one run down would be learned twice.
            self.armed =
                self.capacity == 0 || drawn / SECONDS * 100 < i32::from(self.capacity) * 85;
        }
    }

    pub fn saved(&self) -> Saved {
        let drawn = self
            .drawn
            .map_or(NO_COUNT, |drawn| (drawn / SECONDS) as u16);
        Saved {
            capacity: self.capacity,
            drawn,
            millivolts: if drawn == NO_COUNT {
                0
            } else {
                self.last.millivolts
            },
        }
    }
}

#[cfg(test)]
#[path = "gauge_tests.rs"]
mod tests;
