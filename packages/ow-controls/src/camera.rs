// SPDX-License-Identifier: 0BSD
//! Client camera controls. These inputs are consumed by presentation and never
//! enter the simulation command stream.
use core::time::Duration;

/// Current pointer routing. This belongs to the player, never to the replay.
#[derive(Clone, Copy, Default)]
pub struct CameraInput {
    pub dragging: bool,
    pub home: bool,
    pub scroll_lock: bool,
    pub drag_only: bool,
}

impl CameraInput {
    pub fn manual(self) -> bool {
        self.dragging || (self.scroll_lock && !self.home)
    }

    pub fn accepts(self, hold: i32, dx: i32, dy: i32) -> bool {
        if (dx, dy) == (0, 0) {
            return false;
        }
        if self.dragging {
            return true;
        }
        if self.home {
            return false;
        }
        if self.scroll_lock {
            return !self.drag_only;
        }
        match hold.cmp(&0) {
            core::cmp::Ordering::Less => false,
            core::cmp::Ordering::Greater => true,
            core::cmp::Ordering::Equal => {
                i64::from(dx).pow(2).saturating_add(i64::from(dy).pow(2)) >= 16 * 16
            }
        }
    }
}

/// Shared state for relative mouse input on every host.
#[derive(Default)]
pub struct CameraControls {
    captured: bool,
    dragging: bool,
    home: bool,
    latched: bool,
    scroll: bool,
    drag_only: bool,
    keep_scroll: bool,
    local_turn: Option<i32>,
    motion: (i32, i32),
    aim_remainder: (i32, i32),
    elapsed: Duration,
}

impl CameraControls {
    pub fn captured(&self) -> bool {
        self.captured
    }

    pub fn set_captured(&mut self, captured: bool) {
        self.captured = captured;
        self.release();
    }

    pub fn release(&mut self) {
        self.dragging = false;
        self.home = false;
        self.clear_motion();
    }

    pub fn clear_motion(&mut self) {
        self.motion = (0, 0);
        self.aim_remainder = (0, 0);
        self.elapsed = Duration::ZERO;
    }

    pub fn pan_button(&mut self, pressed: bool) {
        self.dragging = pressed;
    }

    pub fn home(&mut self, pressed: bool, latch: bool) {
        self.home = pressed;
        if pressed {
            self.latched = latch;
            self.clear_motion();
        }
    }

    pub fn toggle_scroll(&mut self, drag_only: bool, keep: bool) {
        self.scroll = !self.scroll;
        self.drag_only = self.scroll && drag_only;
        self.keep_scroll = self.scroll && keep;
    }

    pub fn observe_turn(&mut self, turn: Option<i32>) -> bool {
        let previous = self.scroll;
        if let (Some(old), Some(new)) = (self.local_turn, turn)
            && old != new
            && !self.keep_scroll
        {
            self.scroll = false;
            self.drag_only = false;
        }
        self.local_turn = turn;
        previous != self.scroll
    }

    pub fn input(&self) -> CameraInput {
        CameraInput {
            dragging: self.dragging,
            home: self.latched || self.home,
            scroll_lock: self.scroll,
            drag_only: self.drag_only,
        }
    }

    pub fn motion(&mut self, dx: i32, dy: i32, multiplier: i32) {
        if self.captured {
            self.motion.0 = self.motion.0.saturating_add(dx.saturating_mul(multiplier));
            self.motion.1 = self.motion.1.saturating_add(dy.saturating_mul(multiplier));
        }
    }

    /// Sample at 50 Hz on the presentation clock, independent of replay speed.
    pub fn advance(&mut self, elapsed: Duration) -> bool {
        let period = Duration::from_millis(20);
        self.elapsed = self.elapsed.saturating_add(elapsed);
        if self.elapsed < period {
            return false;
        }
        self.elapsed = Duration::from_nanos((self.elapsed.as_nanos() % period.as_nanos()) as u64);
        true
    }

    pub fn take_motion(&mut self) -> (i32, i32) {
        core::mem::take(&mut self.motion)
    }

    pub fn aim_delta(&mut self, dx: i32, dy: i32, zoom: i32) -> (i32, i32) {
        let x = dx.saturating_mul(256).saturating_add(self.aim_remainder.0);
        let y = dy.saturating_mul(256).saturating_add(self.aim_remainder.1);
        self.aim_remainder = (x % zoom, y % zoom);
        (x / zoom, y / zoom)
    }

    pub fn reset_aim(&mut self) {
        self.aim_remainder = (0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_temporary_and_ctrl_home_survives_release() {
        let mut controls = CameraControls::default();
        controls.home(true, false);
        assert!(controls.input().home);
        controls.home(false, false);
        assert!(!controls.input().home);
        controls.home(true, true);
        controls.home(false, true);
        assert!(controls.input().home);
        controls.home(true, false);
        controls.home(false, false);
        assert!(!controls.input().home);
    }

    #[test]
    fn only_shift_scroll_lock_survives_local_turn_changes() {
        for keep in [false, true] {
            let mut controls = CameraControls::default();
            controls.observe_turn(Some(1));
            controls.toggle_scroll(true, keep);
            controls.observe_turn(Some(1));
            assert!(controls.input().drag_only);
            controls.observe_turn(Some(2));
            assert_eq!(controls.input().scroll_lock, keep);
            assert_eq!(controls.input().drag_only, keep);
        }
    }

    #[test]
    fn capture_samples_relative_input_and_discards_pending_motion_on_unlock() {
        let mut controls = CameraControls::default();
        controls.motion(7, 9, 4);
        assert_eq!(controls.take_motion(), (0, 0));
        controls.set_captured(true);
        controls.motion(3, -2, 4);
        controls.motion(2, 2, 1);
        assert!(!controls.advance(Duration::from_millis(12)));
        assert!(controls.advance(Duration::from_millis(8)));
        assert_eq!(controls.take_motion(), (14, -6));
        controls.motion(3, 5, 1);
        controls.set_captured(false);
        assert_eq!(controls.take_motion(), (0, 0));
    }
}
