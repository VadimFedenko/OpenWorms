// SPDX-License-Identifier: 0BSD
use std::time::Duration;

/// One regular presentation tick is 20 ms. All default W:A replay rates
/// have denominators dividing 384, so fractional steps are exact.
const SCALE: u32 = 384;
const TOOLBAR_RATES: [(u32, u32); 7] = [(1, 4), (1, 2), (1, 1), (2, 1), (4, 1), (8, 1), (16, 1)];
const UNITS_PER_STEP: u128 = 20_000_000 * SCALE as u128;

#[derive(Clone, Copy)]
pub enum SpeedShortcut {
    Normal,
    Fast,
    Slow,
    VerySlow,
}

#[derive(Debug)]
pub struct PlaybackClock {
    rate: (u32, u32),
    playback_paused: bool,
    focus_paused: bool,
    credit: u128,
}

impl Default for PlaybackClock {
    fn default() -> Self {
        Self {
            rate: (1, 1),
            playback_paused: false,
            focus_paused: false,
            credit: 0,
        }
    }
}
impl PlaybackClock {
    pub fn pause(&mut self, value: bool) {
        self.playback_paused = value;
    }
    /// Focus is a temporary suspension independent of the user's pause setting.
    /// Hosts reset their wall-clock baseline when this returns true.
    pub fn set_window_active(&mut self, active: bool) -> bool {
        if self.focus_paused == !active {
            return false;
        }
        self.focus_paused = !active;
        self.reset_elapsed();
        true
    }

    pub fn playback_paused(&self) -> bool {
        self.playback_paused || self.focus_paused
    }
    /// Approximate legacy quarter-rate representation. Hosts needing the full
    /// replay speed range should use rate().
    pub fn rate_quarters(&self) -> u32 {
        (self.rate.0 * 4 / self.rate.1).max(1)
    }
    pub fn rate(&self) -> (u32, u32) {
        self.rate
    }
    pub fn set_replay_speed(&mut self, index: usize, fast: bool, slow: bool) {
        let shortcut = match (fast, slow) {
            (false, false) => SpeedShortcut::Normal,
            (true, false) => SpeedShortcut::Fast,
            (false, true) => SpeedShortcut::Slow,
            (true, true) => SpeedShortcut::VerySlow,
        };
        self.set_shortcut_rate(index, shortcut);
    }

    pub fn set_shortcut_rate(&mut self, index: usize, shortcut: SpeedShortcut) {
        let rates = if matches!(shortcut, SpeedShortcut::Fast | SpeedShortcut::VerySlow) {
            [
                (24, 1),
                (32, 1),
                (48, 1),
                (64, 1),
                (96, 1),
                (128, 1),
                (192, 1),
                (256, 1),
                (384, 1),
            ]
        } else {
            [
                (1, 1),
                (3, 2),
                (2, 1),
                (3, 1),
                (4, 1),
                (6, 1),
                (8, 1),
                (12, 1),
                (16, 1),
            ]
        };
        if let Some(&(numerator, denominator)) = rates.get(index) {
            self.rate = if matches!(shortcut, SpeedShortcut::Slow | SpeedShortcut::VerySlow) {
                (denominator, numerator)
            } else {
                (numerator, denominator)
            };
        }
    }
    pub(crate) fn restore_rate(&mut self, rate: (u32, u32)) {
        let mut candidate = Self::default();
        for index in 0..9 {
            for (fast, slow) in [(false, false), (true, false), (false, true), (true, true)] {
                candidate.set_replay_speed(index, fast, slow);
                if candidate.rate == rate {
                    self.rate = rate;
                    return;
                }
            }
        }
    }
    pub fn faster(&mut self) {
        if let Some(&next) = TOOLBAR_RATES
            .iter()
            .find(|&&(n, d)| n * self.rate.1 > self.rate.0 * d)
        {
            self.rate = next;
        }
    }
    pub fn slower(&mut self) {
        if let Some(&next) = TOOLBAR_RATES
            .iter()
            .rev()
            .find(|&&(n, d)| n * self.rate.1 < self.rate.0 * d)
        {
            self.rate = next;
        }
    }
    pub fn normal(&mut self) {
        self.rate = (1, 1);
    }
    pub fn cycle_toolbar_speed(&mut self) {
        if self.rate.0 >= 16 * self.rate.1 {
            self.rate = TOOLBAR_RATES[0];
        } else {
            self.faster();
        }
    }
    pub fn reset_elapsed(&mut self) {
        self.credit = 0;
    }

    /// Fraction of a 50 Hz tick, in Q16. Saturate during catch-up.
    pub fn fraction(&self) -> u32 {
        (self.credit.min(UNITS_PER_STEP) * 65536 / UNITS_PER_STEP) as u32
    }

    /// Bound work per event-loop iteration, retaining all unspent credit.
    pub fn due(&mut self, elapsed: Duration, max_steps_this_update: usize) -> usize {
        if self.playback_paused() {
            return 0;
        }
        self.credit = self
            .credit
            .saturating_add(elapsed.as_nanos() * u128::from(self.rate.0 * SCALE / self.rate.1));
        let n = (self.credit / UNITS_PER_STEP).min(max_steps_this_update as u128);
        self.credit -= n * UNITS_PER_STEP;
        n as usize
    }

    pub fn return_steps(&mut self, count: usize) {
        self.credit = self.credit.saturating_add(count as u128 * UNITS_PER_STEP);
    }
}
