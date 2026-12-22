//! One team task controls the selection and input of one active worm.
use crate::worms::WormState;
use crate::{
    GameCtx, GameEvent, GameMessageCode as M, Message, RoundSimulationState, StepError,
    round_manager::lines,
    state::Team,
    tasks::{TaskData, TaskId},
};
use ow_types::{Fix16, WeaponCode};
mod choice;
pub use choice::WeaponBehaviourFlags;
type Result<T = ()> = core::result::Result<T, StepError>;

enum AmmoDebit {
    SelectedShot,
    SettlePending,
}

impl RoundSimulationState {
    pub fn usable_weapon_ammo(&self, team: i32, weapon: i32) -> i32 {
        let Some(t) = self.team(team) else { return 0 };
        let Some(w) = WeaponCode(weapon).index() else {
            return 0;
        };
        let inventory = &self.teams.inventories[t.alliance_index];
        if inventory.weapon_delay_turns_or_lock[w] != 0
            && (!self.teams.manual_worm_placement_phase_pending
                || self.round_initialization.rules.version.logic.0 >= 484 && weapon != 40)
        {
            return 0;
        }
        if self.round_initialization.rules.version.logic.0 >= -2
            && weapon == 59
            && t.worms.iter().filter(|w| w.health > 0).take(2).count() < 2
        {
            return 0;
        }
        inventory.weapon_ammo_counts[w]
    }
    pub fn assign_controlled_worm(&mut self, team: i32, slot: i32) {
        let Some(row) = self.team_mut(team) else {
            return;
        };
        let old = core::mem::replace(&mut row.worm_in_control, slot);
        let owner = row.owner_participant_or_cpu_code;
        if (old == 0) == (slot == 0) {
            return;
        }
        let active = &mut self.transient.active_worm_control_counts;
        let adjust = |n: &mut usize| {
            if slot == 0 {
                *n = n.saturating_sub(1)
            } else {
                *n += 1
            }
        };
        adjust(&mut active.count);
        if slot != 0 {
            active.previous_player = owner.to_le_bytes()[0].cast_signed();
            active.last_controlling_team_number = team.to_le_bytes()[0]
        }
        if owner >= 0 {
            adjust(&mut active.controlled_by_player);
            if owner == self.local_machine_player {
                adjust(&mut active.local)
            } else {
                adjust(&mut active.remote_machine)
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Control {
    task: TaskId,
    index: usize,
    team: i32,
}
impl Control {
    fn get(self, s: &RoundSimulationState) -> &Team {
        &s.teams.roster[self.index]
    }
    fn row(self, s: &mut RoundSimulationState) -> &mut Team {
        &mut s.teams.roster[self.index]
    }
    fn worm(self, ctx: &GameCtx<'_>) -> Option<TaskId> {
        ctx.tasks.registered(
            2,
            (16 * self.team + self.get(ctx.state).selected_worm_slot).to_le_bytes()[0],
        )
    }
    fn send(self, ctx: &mut GameCtx<'_>, m: &mut Message) -> Result<bool> {
        let Some(id) = self.worm(ctx) else {
            return Ok(false);
        };
        ctx.send(id, m)?;
        Ok(true)
    }
    fn ready(self, ctx: &mut GameCtx<'_>) -> Result {
        if core::mem::take(&mut self.row(ctx.state).hot_seat_timer_ms) != 0 {
            ctx.round_manager(&mut Message::new(self.task, M::TEAM_IS_READY, &[]))?
        }
        Ok(())
    }
    fn debit_ammo(self, s: &mut RoundSimulationState, mode: AmmoDebit) {
        let t = self.row(s);
        let kind = t.selected_weapon_id;
        let group = t.alliance_index;
        if matches!(mode, AmmoDebit::SettlePending) {
            t.pending_ammunition_debit = 0;
            t.selected_weapon_id = 0
        }
        if let Some(i) = WeaponCode(kind).index() {
            let count = &mut s.teams.inventories[group].weapon_ammo_counts[i];
            if *count > 0 {
                *count -= 1
            }
        }
    }
    fn next(self, ctx: &mut GameCtx<'_>) -> Result<i32> {
        let t = self.get(ctx.state);
        let count = i32::try_from(t.worms.len()).unwrap();
        let mut slot = t.selected_worm_slot;
        if ctx
            .state
            .round_initialization
            .rules
            .base
            .worm_selection_mode
            != 2
        {
            for _ in 0..count {
                slot += 1;
                if slot > count {
                    slot = 1
                }
                if ctx
                    .state
                    .worm(self.team, slot)
                    .is_some_and(|w| w.health > 0)
                {
                    return Ok(slot);
                }
            }
            return Ok(0);
        }
        for attempt in 0..2 * count {
            let candidate = loop {
                let roll = usize::try_from(ctx.game_random() & 65535).unwrap();
                let t = self.row(ctx.state);
                let i = roll
                    .checked_rem(t.worm_selection_bag_size)
                    .ok_or(StepError::Fatal("empty worm order"))?;
                let token = t.worm_selection_bag[i];
                let used = t.spent_worm_selection_count;
                if t.spent_worm_selection_bag.len() == used {
                    t.spent_worm_selection_bag.push(token)
                } else {
                    t.spent_worm_selection_bag[used] = token
                }
                t.spent_worm_selection_count += 1;
                t.worm_selection_bag_size -= 1;
                t.worm_selection_bag[i] = t.worm_selection_bag[t.worm_selection_bag_size];
                if t.worm_selection_bag_size == 0 {
                    t.worm_selection_bag_size = core::mem::take(&mut t.spent_worm_selection_count);
                    t.worm_selection_bag[..t.worm_selection_bag_size]
                        .copy_from_slice(&t.spent_worm_selection_bag[..t.worm_selection_bag_size]);
                }
                if ctx.state.participants.skip_legacy_roster_token_filter
                    || token.cast_signed() <= count
                {
                    break token.cast_signed();
                }
            };
            if attempt < 2
                && slot == candidate
                && ctx.state.turn_control.worm_selection_enabled_this_turn
            {
                continue;
            }
            if ctx
                .state
                .worm(self.team, candidate)
                .is_some_and(|w| w.health > 0)
            {
                return Ok(candidate);
            }
        }
        ctx.state.random.round_end_result_code = 6;
        Ok(0)
    }
    fn switch(self, ctx: &mut GameCtx<'_>, slot: i32) -> Result {
        let t = self.row(ctx.state);
        t.traits = Default::default();
        t.weapon_target_marked = 0;
        if t.selected_worm_slot == slot || t.controls_current_turn == 0 {
            t.selected_worm_slot = slot;
            return Ok(());
        }
        self.send(ctx, &mut Message::new(self.task, M::FINISH_WORM_TURN, &[]))?;
        if ctx.logic() >= 487 {
            self.row(ctx.state).restore_selected_weapon = 0
        }
        ctx.emit(GameEvent::Audio(crate::AudioCue::effect(
            118,
            8,
            crate::SoundOrigin::Screen,
        )));
        self.row(ctx.state).selected_worm_slot = slot;
        self.send(ctx, &mut Message::new(self.task, M::BEGIN_WORM_TURN, &[]))?;
        self.give(ctx)
    }
    fn advance_weapon_delays_and_announce(self, ctx: &mut GameCtx<'_>) -> bool {
        let t = self.get(ctx.state);
        let v = ctx.logic();
        let n = if v >= 301 {
            ctx.state.teams.alliance_turn_counts[t.alliance_index].cast_signed()
        } else {
            t.number_of_turns_taken
        };
        if n <= 1 {
            return false;
        }
        let group = t.alliance_index;
        let inv = &mut ctx.state.teams.inventories[group];
        let mut freed = false;
        let mut unlocked = [0; 7];
        let mut count = 0;
        for i in 1..71 {
            let d = &mut inv.weapon_delay_turns_or_lock[i];
            if *d > 0 {
                *d -= 1;
                if *d == 0 && (v < 413 || inv.weapon_ammo_counts[i] != 0) {
                    freed = true;
                    if count < unlocked.len() {
                        unlocked[count] = i32::try_from(i).unwrap();
                        count += 1;
                    }
                }
            }
        }
        if !freed {
            return false;
        }
        lines::unlocked(ctx, self.team, &unlocked[..count]);
        let source = self.voice_source(ctx, false);
        if v >= 35 {
            ctx.emit(GameEvent::Audio(crate::AudioCue::effect(124, 8, source)))
        }
        ctx.emit(GameEvent::Audio(crate::AudioCue {
            clip: crate::AudioClip::Speech {
                team: self.team,
                category: if v < 35 { 7 } else { 11 },
            },
            source: if v < 35 {
                crate::SoundOrigin::Screen
            } else {
                source
            },
            priority: 8,
            action: if v < 35 {
                crate::AudioAction::Start
            } else {
                crate::AudioAction::Queue
            },
            ..Default::default()
        }));
        v >= 35
    }
    fn voice_source(self, ctx: &GameCtx<'_>, opening: bool) -> crate::SoundOrigin {
        let Some((id, e)) = self
            .worm(ctx)
            .and_then(|id| Some((id, ctx.tasks.physics_body(id)?)))
        else {
            return crate::SoundOrigin::Screen;
        };
        if opening && e.y <= Fix16::from_pixels(-10000) {
            let [x, y] = ctx.state.cursor;
            crate::SoundOrigin::Point(x, y)
        } else {
            crate::SoundOrigin::Object(id, e.x, e.y)
        }
    }
    fn start(self, ctx: &mut GameCtx<'_>, msg: &mut Message) -> Result {
        let mut leave = msg.clone();
        leave.kind = M::THAW_TEAM;
        ctx.deliver_task_message(self.task, &mut leave)?;
        let placement = ctx.state.teams.manual_worm_placement_phase_pending;
        let t = self.row(ctx.state);
        if t.placement_cursor_mask_index == 0 {
            t.placement_cursor_mask_index = 1
        }
        t.weapon_selection_enabled = 1;
        t.weapon_target_marked = 0;
        if !placement {
            t.number_of_turns_taken = t.number_of_turns_taken.wrapping_add(1);
            let a = t.alliance_index;
            let turns = &mut ctx.state.teams.alliance_turn_counts[a];
            *turns = turns.wrapping_add(1)
        }
        ctx.deliver_task_message(
            self.task,
            &mut Message::new(self.task, M::FOCUS_ALL_WORMS, &[]),
        )?;
        self.row(ctx.state).controls_current_turn = 1;
        if !self.send(ctx, msg)? {
            ctx.state.random.round_end_result_code = 6;
            return Ok(());
        }
        let announced = self.advance_weapon_delays_and_announce(ctx);
        if self.get(ctx.state).owner_participant_or_cpu_code == ctx.state.local_machine_player {
            self.row(ctx.state).traits = Default::default()
        }
        self.give(ctx)?;
        let t = self.row(ctx.state);
        if t.owner_participant_or_cpu_code < 0 {
            t.legacy_cpu_turn_adjustment = (t.legacy_cpu_turn_adjustment - 15).max(0);
            t.cpu_turn_without_spacebar_action = 1;
            return Ok(());
        }
        let seconds = ctx
            .state
            .round_initialization
            .rules
            .base
            .hot_seat_delay_seconds;
        if seconds != 0 {
            ctx.round_manager(&mut Message::new(
                self.task,
                M::PAUSE_TURN_TIMER_FOR_HOT_SEAT,
                &[],
            ))?;
            self.row(ctx.state).hot_seat_timer_ms = i32::from(seconds) * 1000
        }
        if !announced {
            ctx.emit(GameEvent::Audio(crate::AudioCue {
                clip: crate::AudioClip::Speech {
                    team: self.team,
                    category: 55,
                },
                source: self.voice_source(ctx, true),
                action: crate::AudioAction::Start,
                ..Default::default()
            }))
        }
        Ok(())
    }
    fn end(self, ctx: &mut GameCtx<'_>, msg: &mut Message) -> Result {
        let t = self.row(ctx.state);
        if t.owner_participant_or_cpu_code < 0 && t.cpu_turn_without_spacebar_action != 0 {
            t.legacy_cpu_turn_adjustment = (t.legacy_cpu_turn_adjustment + 40).min(100)
        }
        let slot = t.selected_worm_slot;
        if ctx
            .state
            .worm(self.team, slot)
            .is_some_and(|w| w.state() != WormState::Dead)
        {
            self.send(ctx, msg)?;
        }
        let t = self.row(ctx.state);
        t.controls_current_turn = 0;
        t.worm_action_finished = 0;
        ctx.state.assign_controlled_worm(self.team, 0);
        if self.get(ctx.state).pending_ammunition_debit != 0 {
            self.debit_ammo(ctx.state, AmmoDebit::SettlePending)
        }
        let t = self.row(ctx.state);
        t.selected_weapon_id = 0;
        t.restore_selected_weapon = 0;
        t.auto_reselection_blocked_during_retreat = 0;
        if t.active_projectile_count == 0 {
            t.weapon_target_marked = 0
        }
        self.ready(ctx)?;
        let rows = &ctx.state.teams.roster;
        let frames = if ctx.logic() >= 24
            && rows.iter().any(|r| {
                !r.eliminated
                    && r.worms
                        .iter()
                        .any(|w| w.state() == WormState::ManualPlacementPending)
            }) {
            12
        } else if ctx.logic() >= 455
            && rows.iter().any(|r| {
                !r.eliminated
                    && r.worms
                        .iter()
                        .any(|w| w.state() == WormState::PlacedAwaitingTurn)
            })
        {
            36
        } else {
            100
        };
        ctx.state.delay_turn_resolution(frames);
        Ok(())
    }
    fn frame(self, ctx: &mut GameCtx<'_>, m: &mut Message) -> Result {
        ctx.deliver_task_message(self.task, m)?;
        self.reselect(ctx)?;
        if core::mem::take(&mut self.row(ctx.state).crosshair_visible) != 0 {
            let [x, y] = ctx.state.cursor;
            ctx.state.record_camera_target(x, y, 0)
        }
        let t = self.row(ctx.state);
        if t.hot_seat_timer_ms != 0 {
            t.hot_seat_timer_ms = t.hot_seat_timer_ms.wrapping_sub(20);
            let left = t.hot_seat_timer_ms;
            if (left <= 0 || (left <= 3000 && left / 1000 != t.previous_hot_seat_timer_ms / 1000))
                && !ctx.state.round_initialization.session.playback
            {
                let seconds = (left.max(0) + 999) / 1000;
                ctx.events.emit(GameEvent::Audio(crate::AudioCue {
                    pitch: Fix16::from_raw(0x13333 - (seconds << 16) / 24),
                    ..crate::AudioCue::effect(92, 8, crate::SoundOrigin::Screen)
                }));
            }
            let t = self.row(ctx.state);
            if t.hot_seat_timer_ms <= 0 {
                t.hot_seat_timer_ms = 0;
                ctx.round_manager(&mut Message::new(self.task, M::TEAM_IS_READY, &[]))?
            } else {
                t.previous_hot_seat_timer_ms = t.hot_seat_timer_ms
            }
        }
        Ok(())
    }
}
pub(crate) fn handle_message(ctx: &mut GameCtx<'_>, id: TaskId, m: &mut Message) -> Result {
    let Some(TaskData::Team(n)) = ctx.tasks.get(id) else {
        return Ok(());
    };
    let team = i32::from(*n);
    let c = Control {
        team,
        task: id,
        index: usize::from(*n - 1),
    };
    let v = ctx.logic();
    let (owner, b) = m.first_two_words();
    let hit = owner == team;
    let t = c.get(ctx.state);
    let slot = t.selected_worm_slot;
    let playing = t.controls_current_turn != 0;
    let active = playing && t.worm_action_finished == 0;
    match m.kind {
        M::SIMULATION_FRAME_END => c.frame(ctx, m)?,
        M::CURSOR_MOVEMENT => {
            if hit {
                let cursor = crate::messages::CursorMove::read(m);
                ctx.state.cursor = [Fix16::from_pixels(cursor.x), Fix16::from_pixels(cursor.y)];
                c.row(ctx.state).crosshair_visible = 1
            }
        }
        M::GIRDER_ORIENTATION => {
            if hit {
                c.row(ctx.state).placement_cursor_mask_index = b
            }
        }
        M::STRIKE_AIMER_DIRECTION => {
            if hit && matches!(b, 1 | -1) {
                c.row(ctx.state).strike_aimer_direction = b
            }
        }
        M::SHOW_THOUGHT_BUBBLE
        | M::PIN_THOUGHT_BUBBLE
        | M::LEFT_ARROW
        | M::RIGHT_ARROW
        | M::UP_ARROW
        | M::DOWN_ARROW
        | M::TURN_TO_FACE_LEFT
        | M::TURN_TO_FACE_RIGHT
        | M::JUMP_OR_DETACH
        | M::UPWARD_JUMP_OR_BACKFLIP
        | M::SPACE_KEY_DOWN
        | M::SPACE_KEY_UP => {
            if hit && active {
                if m.kind == M::SPACE_KEY_DOWN {
                    let t = c.row(ctx.state);
                    t.cpu_turn_without_spacebar_action = 0;
                    if t.weapon_target_marked != 0 {
                        t.retain_weapon_target_marker = 1
                    }
                }
                c.send(ctx, m)?;
            }
        }
        M::FREEZE_TEAM => {
            if hit {
                ctx.deliver_task_message(id, m)?
            }
        }
        M::TEAM_FORCED_OUT => {
            if hit {
                if v >= 245 {
                    let mut leave = m.clone();
                    leave.kind = M::THAW_TEAM;
                    ctx.deliver_task_message(id, &mut leave)?
                }
                c.row(ctx.state).eliminated = true;
                ctx.deliver_task_message(id, m)?
            }
        }
        M::CHANGE_WEAPON_FUSE | M::CHANGE_HERD_SIZE | M::CHANGE_BOUNCE_HEIGHT => {
            if hit
                && active
                && ctx
                    .state
                    .worm(team, slot)
                    .is_some_and(|w| w.weapon_action_in_progress == 0)
            {
                ctx.deliver_task_message(id, m)?
            }
        }
        M::MOUSE_TARGET_CLICK => {
            if hit && b == slot && active {
                c.target(ctx, m)?
            }
        }
        M::WEAPON_SELECTION | M::TRACK_PENDING_WEAPON_SELECTION => {
            if hit {
                c.choose(ctx, m)?
            }
        }
        M::BEGIN_WORM_TURN => {
            if hit {
                c.start(ctx, m)?
            }
        }
        M::WORM_ACTION_COMPLETE | M::WORM_ACTION_AVAILABLE => {
            if hit {
                c.send(ctx, m)?;
                c.row(ctx.state).worm_action_finished = i32::from(m.kind == M::WORM_ACTION_COMPLETE)
            }
        }
        M::FINISH_WORM_TURN => {
            if hit {
                c.end(ctx, m)?
            }
        }
        M::BEGIN_RETREAT_TIME | M::RETREAT_TIME_EXPIRED => {
            if hit {
                c.row(ctx.state).auto_reselection_blocked_during_retreat =
                    i32::from(m.kind == M::BEGIN_RETREAT_TIME)
            }
            ctx.deliver_task_message(id, m)?
        }
        M::WORM_SELECTION => {
            if hit && (1..=8).contains(&b) {
                c.switch(ctx, b)?
            }
        }
        M::CONTROL_NEXT_WORM => {
            if hit && (v < 487 || t.worm_action_finished == 0) {
                if ctx
                    .state
                    .round_initialization
                    .rules
                    .extended
                    .worm_select_preserves_hot_seat
                    == 0
                {
                    c.ready(ctx)?
                }
                let n = c.next(ctx)?;
                if n != 0 {
                    c.switch(ctx, n)?
                } else if v < 491 {
                    ctx.state.random.round_end_result_code = 6
                }
            }
        }
        M::ACTIVATE_WORM | M::DISABLE_WORM_ACTIONS => {
            c.row(ctx.state).weapon_selection_enabled = i32::from(m.kind == M::ACTIVATE_WORM);
            ctx.deliver_task_message(id, m)?
        }
        M::GAME_KEY_DOWN => {
            if hit {
                c.ready(ctx)?;
                ctx.deliver_task_message(id, m)?
            }
        }
        M::WEAPON_ATTACK_USED => {
            if hit {
                c.row(ctx.state).pending_ammunition_debit = 1;
                let attack = crate::messages::WeaponAttack::read(m);
                if attack.herd != 0 && attack.burst_index > 1 {
                    c.debit_ammo(ctx.state, AmmoDebit::SelectedShot)
                }
                if attack.limit > 1 {
                    let left = attack.limit.wrapping_sub(attack.shots);
                    let kind = 17 + i32::from(c.get(ctx.state).team_colour_index);
                    lines::say(
                        ctx,
                        kind,
                        left <= 1 || !ctx.state.participants.legacy_plural_status_line_variant,
                        if left == 0 {
                            1715
                        } else if left <= 1 {
                            1716
                        } else {
                            1717
                        },
                        left,
                    )
                }
                ctx.deliver_task_message(id, m)?
            }
        }
        M::WEAPON_HOLSTERED => {
            if hit {
                c.finish_worm_control(ctx)
            }
        }
        M::PROJECTILE_CREATED => {
            c.row(ctx.state).active_projectile_count = t.active_projectile_count.wrapping_add(1)
        }
        M::WEAPON_HOMING_SOUND_TRIGGER => {
            if hit && t.weapon_homing_sound_requested == 0 {
                c.row(ctx.state).weapon_homing_sound_requested = 1;
                if let Some(e) = ctx.tasks.physics_body(m.sender) {
                    ctx.emit(GameEvent::Audio(crate::AudioCue::effect(
                        91,
                        8,
                        crate::SoundOrigin::Object(m.sender, e.x, e.y),
                    )));
                }
                ctx.emit(GameEvent::Notification {
                    sender: m.sender,
                    kind: m.kind,
                    words: m.words.to_vec(),
                })
            }
        }
        M::PROJECTILE_REMOVED => {
            let t = c.row(ctx.state);
            t.active_projectile_count = t.active_projectile_count.wrapping_sub(1);
            if t.active_projectile_count == 0 {
                t.weapon_target_marked = 0
            }
        }
        M::ENTER_FLIGHT_STATE | M::EXIT_FLIGHT_STATE => {
            if hit {
                c.row(ctx.state).active_roaming_flight_count = t
                    .active_roaming_flight_count
                    .wrapping_add(if m.kind == M::ENTER_FLIGHT_STATE {
                        1
                    } else {
                        -1
                    })
            }
        }
        M::REMOTE_TRIGGER_ENABLED | M::REMOTE_TRIGGER_REMOVED => {
            if hit {
                c.row(ctx.state).registered_remote_trigger_count = t
                    .registered_remote_trigger_count
                    .wrapping_add(if m.kind == M::REMOTE_TRIGGER_ENABLED {
                        1
                    } else {
                        -1
                    })
            }
        }
        M::ROUND_END_SEQUENCE_START => {
            if playing {
                c.send(ctx, m)?;
            }
        }
        M::TURN_TIMEOUT => {
            let t = c.row(ctx.state);
            t.traits = Default::default();
            if t.retain_weapon_target_marker == 0 {
                t.weapon_target_marked = 0
            }
            if t.pending_ammunition_debit != 0 && v >= 487 {
                c.debit_ammo(ctx.state, AmmoDebit::SettlePending)
            }
            let t = c.row(ctx.state);
            t.selected_weapon_id = 0;
            t.restore_selected_weapon = 0;
            if ctx
                .state
                .round_initialization
                .rules
                .extended
                .worm_selection_never_cancelled
                == 0
            {
                ctx.state.turn_control.worm_selection_enabled_this_turn = false
            }
        }
        M::FLYING_WEAPON_LANDED | M::FLIGHT_PHASE_PROJECTILE_REMOVED => {
            if hit {
                c.row(ctx.state)
                    .legacy_landed_projectile_notification_balance = t
                    .legacy_landed_projectile_notification_balance
                    .wrapping_add(if m.kind == M::FLYING_WEAPON_LANDED {
                        1
                    } else {
                        -1
                    })
            }
        }
        M::SNAPSHOT_TEAM_WEAPON_SELECTION => {
            c.row(ctx.state).polled_weapon_selection = t.selected_weapon_id
        }
        M::POLL_TARGET_SELECTION => {
            if hit
                && b == slot
                && active
                && t.polled_weapon_selection == 40
                && usize::try_from(t.owner_participant_or_cpu_code).is_ok_and(|i| {
                    ctx.state
                        .participants
                        .legacy_teleport_target_poll_enabled_by_participant
                        .get(i)
                        == Some(&true)
                })
            {
                ctx.deliver_task_message(id, m)?
            }
        }
        M::MOUSE_CURSOR_MOVED | M::PRESENTATION_FRAME_END => {}
        M::PENDING_REMOTE_DETONATION => {
            if hit && playing {
                ctx.emit(GameEvent::Notification {
                    sender: id,
                    kind: m.kind,
                    words: m.words.to_vec(),
                })
            }
        }
        _ => ctx.deliver_task_message(id, m)?,
    }
    Ok(())
}
