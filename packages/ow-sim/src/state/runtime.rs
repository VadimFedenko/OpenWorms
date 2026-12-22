use super::RoundSimulationState;
use ow_types::Fix16;

/// Tracks when the native game expects a turn checksum without storing a snapshot.
#[derive(Clone, Copy, Default)]
pub struct TurnCheckpoint {
    pub arm_pending: bool,
    pub cpu_turn: bool,
    pub(crate) checkpoint_input_byte_count: usize,
    pub checksum_expected: bool,
    pub armed_at_frame: u32,
}
impl TurnCheckpoint {
    // The native game retires the checkpoint before recording another command
    // when its input ring reports more than 95% full. No commands are retained here.
    pub(crate) fn account_input(&mut self, message_size: usize) {
        const CAPACITY: usize = 65536;
        if !self.checksum_expected {
            return;
        }
        if (self.checkpoint_input_byte_count % CAPACITY) * 100 / CAPACITY > 95 {
            self.checksum_expected = false;
            return;
        }
        let len = message_size.next_multiple_of(4) + 12;
        let end = self.checkpoint_input_byte_count + len;
        self.checkpoint_input_byte_count = if end >= CAPACITY { len } else { end };
    }

    pub(crate) fn finish_frame(&mut self, frame: u32) {
        if self.arm_pending && !self.checksum_expected && !self.cpu_turn {
            self.checksum_expected = true;
            self.armed_at_frame = frame;
            self.checkpoint_input_byte_count = 0;
        }
        self.arm_pending = false;
    }
}
#[derive(Clone, Copy, Default)]
pub struct EngineFrameAccounting {
    pub signed_local_frame_run_count: i32,
    pub pending_implicit_frames: i32,
}
#[derive(Clone, Copy, Default)]
pub struct CameraViewportBounds {
    pub left: Fix16,
    pub right: Fix16,
    pub top: Fix16,
    pub bottom: Fix16,
}
impl CameraViewportBounds {
    fn include_target_point(slot: &mut Option<Self>, x: Fix16, y: Fix16) {
        let b = slot.get_or_insert(Self {
            left: x,
            right: x,
            top: y,
            bottom: y,
        });
        b.left = b.left.min(x);
        b.right = b.right.max(x);
        b.top = b.top.min(y);
        b.bottom = b.bottom.max(y);
    }
}
#[derive(Clone)]
pub struct CameraViewTarget {
    pub level: i32,
    pub explicit_bounds: Option<CameraViewportBounds>,
    pub grouped_by_reason: [Option<CameraViewportBounds>; 14],
}
impl Default for CameraViewTarget {
    fn default() -> Self {
        Self {
            level: -1,
            explicit_bounds: None,
            grouped_by_reason: [None; 14],
        }
    }
}
impl CameraViewTarget {
    pub fn clear_bounds(&mut self) {
        self.explicit_bounds = None;
        self.grouped_by_reason.fill(None)
    }
}

fn roster_index(one_based_number: i32) -> Option<usize> {
    usize::try_from(one_based_number.checked_sub(1)?).ok()
}

impl RoundSimulationState {
    /// Input timing and sync verification use the same live control count.
    pub fn human_control_active(&self) -> bool {
        self.transient
            .active_worm_control_counts
            .controlled_by_player
            != 0
    }

    pub(crate) fn uses_manual_worm_placement(&self) -> bool {
        self.manual_worm_placement_mode.cast_signed() > 0
    }

    pub(crate) fn request_manual_worm_placement(&mut self) {
        if self.manual_worm_placement_mode.cast_signed() >= 0 {
            self.manual_worm_placement_mode = 1;
        }
    }

    pub(crate) fn active_worm_record(&self) -> Option<&super::WormRosterEntry> {
        self.worm(self.turn.active_team_number, self.turn.active_worm_slot)
    }

    pub fn turn_timer_running(&self) -> bool {
        let t = &self.turn;
        t.active_team_number != 0
            && t.control_of_worm_ended == 0
            && t.retreat_time_active == 0
            && t.retreat_time_remaining_ms == 0
            && t.timer_paused == 0
            && (self
                .round_initialization
                .rules
                .extended
                .pause_timer_while_firing
                == 0
                || self
                    .active_worm_record()
                    .is_some_and(|w| w.weapon_action_in_progress == 0))
    }

    pub fn delay_turn_resolution(&mut self, frames: i32) {
        for counter in [
            &mut self.turn_control.turn_resolution_delay_frames.0,
            &mut self.transient.online_settle_delay_frames.0,
        ] {
            if *counter >= frames.wrapping_neg() {
                *counter = frames
            }
        }
    }
    pub fn set_camera_target(&mut self, x: Fix16, y: Fix16) {
        let slot = &mut self.transient.camera_view_target.explicit_bounds;
        *slot = None;
        CameraViewportBounds::include_target_point(slot, x, y)
    }
    pub fn record_camera_target(&mut self, x: Fix16, y: Fix16, reason: i32) {
        if self
            .random
            .suppress_grouped_camera_tracking_for_global_weapon_event
            == 0
            && let Some(slot) = usize::try_from(reason).ok().and_then(|i| {
                self.transient
                    .camera_view_target
                    .grouped_by_reason
                    .get_mut(i)
            })
        {
            CameraViewportBounds::include_target_point(slot, x, y)
        }
    }
    pub fn track_weapon_camera_target(&mut self, x: Fix16, y: Fix16, submerged: bool) {
        self.record_camera_target(
            x,
            y,
            if submerged {
                10
            } else if x >= self.bounds.left && x <= self.bounds.right && y >= self.bounds.top {
                5
            } else {
                8
            },
        )
    }
    pub fn team(&self, id: i32) -> Option<&super::Team> {
        self.teams.roster.get(roster_index(id)?)
    }
    pub fn team_mut(&mut self, id: i32) -> Option<&mut super::Team> {
        self.teams.roster.get_mut(roster_index(id)?)
    }
    pub fn worm(&self, team: i32, slot: i32) -> Option<&super::WormRosterEntry> {
        self.team(team)?.worms.get(roster_index(slot)?)
    }
    pub fn worm_mut(&mut self, team: i32, slot: i32) -> Option<&mut super::WormRosterEntry> {
        self.team_mut(team)?.worms.get_mut(roster_index(slot)?)
    }
}
