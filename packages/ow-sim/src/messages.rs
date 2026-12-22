// SPDX-License-Identifier: 0BSD
//! Wire identifiers for synchronous messages and replay events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameMessageCode(pub u32);

impl GameMessageCode {
    /// WAgame Control Spacer: <https://worms2d.info/index.php?oldid=26603#Events>.
    pub const CONTROL_SPACER: Self = Self(0);
    pub const BEFORE_PHYSICS_TICK: Self = Self(1);
    pub const SIMULATION_FRAME_END: Self = Self(2);
    pub const DRAW_SCENE: Self = Self(3);
    pub const POLL_PLAYER_INPUT: Self = Self(4);
    pub const UPDATE_PRESENTATION: Self = Self(5);
    pub const ROUND_FINISH_ACKNOWLEDGEMENT: Self = Self(6);
    pub const CRATE_PICKUP: Self = Self(7);
    pub const FRAME_CHECKSUM: Self = Self(8);
    pub const FRAME_ZERO_CHECKSUM: Self = Self(9);
    pub const LOAD_PROGRESS: Self = Self(10);
    pub const WORM_DEATH: Self = Self(11);
    /// WAgame 0x0C has an unverified general meaning. Legacy replay decoding recognizes
    /// a quit marker when the second word is 32 and the machine/version checks pass.
    /// See [replay format](https://worms2d.info/index.php?oldid=26603#Events).
    pub const REPLAY_EVENT_0C: Self = Self(12);
    pub const DISCONNECTION_INFO: Self = Self(13);
    pub const LEGACY_CHEAT_ACTIVATED: Self = Self(14);
    pub const CHAT_MESSAGE: Self = Self(15);
    pub const SET_CAMERA_FOCUS_HOLD: Self = Self(16);
    pub const CURSOR_MOVEMENT: Self = Self(17);
    pub const GIRDER_ORIENTATION: Self = Self(18);
    pub const STRIKE_AIMER_DIRECTION: Self = Self(19);
    pub const VICTORY_CELEBRATION: Self = Self(20);
    pub const ROUND_FINISHED: Self = Self(21);
    pub const GAME_END_REQUEST: Self = Self(22);
    /// Recorded event 0x17 cuts the parachute of a falling crate.
    /// See [Replay file](https://worms2d.info/index.php?oldid=26603#Events).
    pub const CUT_CRATE_PARACHUTES: Self = Self(23);
    pub const END_CURRENT_TURN: Self = Self(24);
    pub const BASEBALL_BAT_HOME_RUN: Self = Self(25);
    /// Recorded event 0x1A displays the thought bubble (default T key).
    pub const SHOW_THOUGHT_BUBBLE: Self = Self(26);
    /// Event 0x1B pins the bubble to the worm's current position in this
    /// implementation. WKB lists the external event as undocumented.
    pub const PIN_THOUGHT_BUBBLE: Self = Self(27);
    pub const APPLY_EXPLOSION: Self = Self(28);
    pub const REPORT_BLAST_HIT_PERCENTAGE: Self = Self(29);
    pub const LEFT_ARROW: Self = Self(30);
    pub const RIGHT_ARROW: Self = Self(31);
    pub const UP_ARROW: Self = Self(32);
    pub const DOWN_ARROW: Self = Self(33);
    pub const TURN_TO_FACE_LEFT: Self = Self(34);
    pub const TURN_TO_FACE_RIGHT: Self = Self(35);
    pub const JUMP_OR_DETACH: Self = Self(36);
    pub const UPWARD_JUMP_OR_BACKFLIP: Self = Self(37);
    pub const SPACE_KEY_DOWN: Self = Self(38);
    pub const SPACE_KEY_UP: Self = Self(39);
    pub const FINISH_TURN_REQUEST: Self = Self(40);
    /// Applies [Freeze](https://worms2d.info/index.php?oldid=36838) to the team.
    pub const FREEZE_TEAM: Self = Self(41);
    pub const THAW_TEAM: Self = Self(42);
    pub const TEAM_FORCED_OUT: Self = Self(43);
    pub const SELF_MANAGED_WEAPON_TRIGGER: Self = Self(44);
    pub const STEER_FLYING_WEAPON_LEFT: Self = Self(45);
    pub const STEER_FLYING_WEAPON_RIGHT: Self = Self(46);
    pub const CHANGE_WEAPON_FUSE: Self = Self(47);
    pub const CHANGE_HERD_SIZE: Self = Self(48);
    pub const CHANGE_BOUNCE_HEIGHT: Self = Self(49);
    pub const MOUSE_TARGET_CLICK: Self = Self(50);
    pub const WEAPON_SELECTION: Self = Self(51);
    pub const BEGIN_WORM_TURN: Self = Self(52);
    pub const WORM_ACTION_COMPLETE: Self = Self(53);
    pub const WORM_ACTION_AVAILABLE: Self = Self(54);
    pub const FINISH_WORM_TURN: Self = Self(55);
    pub const WORM_TURN_BEGAN: Self = Self(56);
    pub const WORM_CONTROL_ENDED: Self = Self(57);
    pub const SUDDEN_DEATH: Self = Self(58);
    pub const REDUCE_WORM_ENERGY: Self = Self(59);
    pub const BEGIN_RETREAT_TIME: Self = Self(60);
    pub const RETREAT_TIME_EXPIRED: Self = Self(61);
    pub const APPLY_POISON_HEALTH_TICK: Self = Self(62);
    pub const WORM_SELECTION: Self = Self(63);
    pub const WORM_COLLAPSE: Self = Self(64);
    pub const REQUEST_ALTERNATE_DEATH_COLLAPSE: Self = Self(65);
    pub const ZERO_WORM_ENERGY: Self = Self(66);
    pub const CONTROL_NEXT_WORM: Self = Self(67);
    pub const DISPLAY_DAMAGE_NUMBER: Self = Self(68);
    pub const ACTIVATE_WORM: Self = Self(69);
    pub const DISABLE_WORM_ACTIONS: Self = Self(70);
    pub const GAME_KEY_DOWN: Self = Self(71);
    pub const WORM_ENERGY_LOST: Self = Self(72);
    pub const WEAPON_ATTACK_USED: Self = Self(73);
    pub const WEAPON_HOLSTERED: Self = Self(74);
    pub const APPLY_KNOCKBACK: Self = Self(75);
    pub const PROJECTILE_CREATED: Self = Self(76);
    pub const WEAPON_HOMING_SOUND_TRIGGER: Self = Self(77);
    pub const PROJECTILE_REMOVED: Self = Self(78);
    pub const ENTER_FLIGHT_STATE: Self = Self(79);
    pub const EXIT_FLIGHT_STATE: Self = Self(80);
    pub const WORM_POISONED: Self = Self(81);
    pub const REMOTE_TRIGGER_ENABLED: Self = Self(82);
    pub const REMOTE_TRIGGER_REMOVED: Self = Self(83);
    pub const UPDATE_WIND_STRENGTH: Self = Self(84);
    pub const HUD_STATUS_MESSAGE: Self = Self(85);
    pub const CREATE_EFFECT_PARTICLE: Self = Self(86);
    pub const CREATE_TERRAIN_DEBRIS: Self = Self(87);
    pub const FOCUS_ALL_WORMS: Self = Self(88);
    pub const RAISE_WATER_LEVEL: Self = Self(89);
    pub const SCREEN_FLASH: Self = Self(90);
    pub const WEAPON_RAIN_EVENT: Self = Self(91);
    pub const DETONATE_CRATE: Self = Self(92);
    pub const EARTHQUAKE: Self = Self(93);
    pub const SCALES_OF_JUSTICE: Self = Self(94);
    pub const CRATE_PICKUP_BONUS: Self = Self(95);
    pub const PAUSE_TURN_TIMER_FOR_HOT_SEAT: Self = Self(96);
    pub const TEAM_IS_READY: Self = Self(97);
    pub const KEEP_WORM_FACING: Self = Self(98);
    pub const DESYNC_STATUS: Self = Self(99);
    pub const REPLAY_EVENT_66: Self = Self(102);
    pub const REPLAY_BLOCK_67: Self = Self(103);
    pub const TEAM_MESSAGE_ROUTING: Self = Self(104);
    /// WAgame 0x6B uses the same opaque two-word representation as 0x0C; its purpose is unverified.
    pub const REPLAY_EVENT_6B: Self = Self(107);
    pub const EXTRA_FRAME_BOUNDARY: Self = Self(108);
    pub const PLAYER_DISCONNECTED: Self = Self(109);
    pub const INVALID_NETWORK_PACKET: Self = Self(110);
    pub const INVALID_INPUT_MESSAGES: Self = Self(111);
    pub const PLAYER_INFORMATION_BLOCK: Self = Self(112);
    pub const PACKET_INDEX_JUMP: Self = Self(116);
    pub const ROUND_END_SEQUENCE_START: Self = Self(117);
    pub const GUN_IMPACT_TERRAIN_EFFECT: Self = Self(118);
    pub const PLAYER_QUIT_REQUEST: Self = Self(119);
    pub const TURN_TIMEOUT: Self = Self(121);
    pub const FLYING_WEAPON_LANDED: Self = Self(123);
    pub const FLIGHT_PHASE_PROJECTILE_REMOVED: Self = Self(124);
    pub const UTILITY_ACTIVATED: Self = Self(125);
    pub const TURN_TIMER_EXTENDED: Self = Self(126);
    pub const SNAPSHOT_TEAM_WEAPON_SELECTION: Self = Self(127);
    pub const TRACK_PENDING_WEAPON_SELECTION: Self = Self(128);
    pub const POLL_TARGET_SELECTION: Self = Self(129);
    pub const CAMERA_CURSOR_POSITION: Self = Self(130);
    pub const MOUSE_CURSOR_MOVED: Self = Self(131);
    pub const PRESENTATION_FRAME_END: Self = Self(132);
    pub const PENDING_REMOTE_DETONATION: Self = Self(134);
}

use ow_types::{ServiceKind, WormControl};
impl GameMessageCode {
    pub(crate) fn service(kind: ServiceKind) -> Self {
        match kind {
            ServiceKind::FrameZeroChecksum => Self::FRAME_ZERO_CHECKSUM,
            ServiceKind::FrameChecksum => Self::FRAME_CHECKSUM,
            ServiceKind::Loading => Self::LOAD_PROGRESS,
            ServiceKind::Chat => Self::CHAT_MESSAGE,
            ServiceKind::DesyncStatus => Self::DESYNC_STATUS,
            ServiceKind::TeamMessageRouting => Self::TEAM_MESSAGE_ROUTING,
            ServiceKind::InvalidNetworkPacket => Self::INVALID_NETWORK_PACKET,
            ServiceKind::InvalidReplayEvents => Self::INVALID_INPUT_MESSAGES,
            ServiceKind::PacketIndexJump => Self::PACKET_INDEX_JUMP,
            ServiceKind::LegacyCheatActivation => Self::LEGACY_CHEAT_ACTIVATED,
            ServiceKind::PauseTurnTimerForHotSeat => Self::PAUSE_TURN_TIMER_FOR_HOT_SEAT,
            ServiceKind::TeamIsReady => Self::TEAM_IS_READY,
        }
    }
    pub(crate) fn control(control: WormControl, pressed: bool) -> Self {
        match control {
            WormControl::Left => Self::LEFT_ARROW,
            WormControl::Right => Self::RIGHT_ARROW,
            WormControl::UpArrow => Self::UP_ARROW,
            WormControl::DownArrow => Self::DOWN_ARROW,
            WormControl::SpacebarAction if !pressed => Self::SPACE_KEY_UP,
            WormControl::SpacebarAction => Self::SPACE_KEY_DOWN,
            WormControl::JumpOrDetach => Self::JUMP_OR_DETACH,
            WormControl::UpwardJumpOrBackflip => Self::UPWARD_JUMP_OR_BACKFLIP,
            WormControl::ShiftKey | WormControl::KeepWormFacing => Self::KEEP_WORM_FACING,
            WormControl::ShowThoughtBubble => Self::SHOW_THOUGHT_BUBBLE,
            WormControl::PinThoughtBubble => Self::PIN_THOUGHT_BUBBLE,
            WormControl::TriggerSelfManagedWeapon => Self::SELF_MANAGED_WEAPON_TRIGGER,
            WormControl::SteerFlyingWeaponLeft => Self::STEER_FLYING_WEAPON_LEFT,
            WormControl::SteerFlyingWeaponRight => Self::STEER_FLYING_WEAPON_RIGHT,
        }
    }
}

/// Seven signed words used by tools, flames, arrows and melee strikes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Knockback {
    pub kind: i32,
    pub origin: [ow_types::Fix16; 2],
    pub impulse: [i32; 2],
    pub damage: i32,
    pub team: i32,
}

impl Knockback {
    pub fn message(self, sender: crate::tasks::TaskId) -> crate::Message {
        let [x, y] = self.origin;
        let [dx, dy] = self.impulse;
        crate::Message::new(
            sender,
            GameMessageCode::APPLY_KNOCKBACK,
            &[self.kind, x.raw(), y.raw(), dx, dy, self.damage, self.team],
        )
    }

    pub fn read(message: &crate::Message) -> Self {
        Self {
            kind: message.word(0),
            origin: [
                ow_types::Fix16::from_raw(message.word(1)),
                ow_types::Fix16::from_raw(message.word(2)),
            ],
            impulse: [message.word(3), message.word(4)],
            damage: message.word(5),
            team: message.word(6),
        }
    }
}

// Fixed-size internal notifications. Keep the wire order in one place.
// Older senders may omit trailing fields, just as Message::word allows.
macro_rules! notification {
    ($name:ident, $code:ident, $($field:ident),+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) struct $name { $(pub $field: i32),+ }
        impl $name {
            pub fn read(message: &crate::Message) -> Self {
                let mut words = message.words.iter().copied();
                Self { $($field: words.next().unwrap_or_default()),+ }
            }
            pub fn message(self, sender: crate::tasks::TaskId) -> crate::Message {
                crate::Message::new(sender, GameMessageCode::$code, &[$(self.$field),+])
            }
        }
    };
}

notification!(
    WeaponAttack,
    WEAPON_ATTACK_USED,
    team,
    slot,
    shots,
    limit,
    burst_index,
    burst_count,
    herd,
    weapon
);
notification!(Holster, WEAPON_HOLSTERED, team, slot, weapon);
notification!(Poison, WORM_POISONED, amount, mask, source);
notification!(EnergyLoss, WORM_ENERGY_LOST, team, slot, amount, credit);
notification!(CratePickup, CRATE_PICKUP, team, slot, kind);
notification!(
    TimerScale,
    TURN_TIMER_EXTENDED,
    team,
    numerator,
    denominator
);

/// Mouse input and teleport queries share two signed pixel coordinates.
pub(crate) struct TargetPoint {
    pub x: i32,
    pub y: i32,
}
impl TargetPoint {
    pub fn read(message: &crate::Message) -> Self {
        let [x, y] = ow_types::unpack_target_pixels(message.word(2));
        Self {
            x: i32::from(x),
            y: i32::from(y),
        }
    }
    pub fn write(self, message: &mut crate::Message) {
        if let Some(word) = message.words.get_mut(2) {
            *word = ow_types::pack_target_pixels(self.x, self.y);
        }
    }
}

pub(crate) struct TeleportTargetPoll {
    pub point: TargetPoint,
    pub search_mode: i32,
}
impl TeleportTargetPoll {
    pub fn read(message: &crate::Message) -> Self {
        Self {
            point: TargetPoint::read(message),
            search_mode: message.word(3),
        }
    }

    /// Reply in place without extending a short historical message.
    pub fn reply(message: &mut crate::Message, point: Option<(i32, i32)>) {
        if let Some((x, y)) = point {
            TargetPoint { x, y }.write(message);
        }
        if let Some(word) = message.words.get_mut(4) {
            *word = i32::from(point.is_some());
        }
    }
}

notification!(WaterRise, RAISE_WATER_LEVEL, pixels, seconds);
notification!(Earthquake, EARTHQUAKE, seconds, team);
notification!(
    WeaponRain,
    WEAPON_RAIN_EVENT,
    count,
    interval_ms,
    weapon,
    team
);
notification!(CrateBonus, CRATE_PICKUP_BONUS, points, extra_seconds);
notification!(WindChange, UPDATE_WIND_STRENGTH, strength);
notification!(CursorMove, CURSOR_MOVEMENT, team, x, y);
notification!(
    PlayerInfo,
    PLAYER_INFORMATION_BLOCK,
    machine,
    length,
    subject
);
notification!(WeaponChoice, WEAPON_SELECTION, team, slot, weapon, announce);
notification!(
    TargetClick,
    MOUSE_TARGET_CLICK,
    team,
    slot,
    coordinates,
    direction,
    placement_mask_index
);

/// Commands addressed to one worm share the same prefix.
pub(crate) struct WormCommand {
    pub team: i32,
    pub slot: i32,
    pub value: i32,
}
impl WormCommand {
    pub fn read(m: &crate::Message) -> Self {
        Self {
            team: m.word(0),
            slot: m.word(1),
            value: m.word(2),
        }
    }
}

impl crate::Message {
    pub(crate) fn first_two_words(&self) -> (i32, i32) {
        (self.word(0), self.word(1))
    }
    pub(crate) fn status_replaces_queue(&self) -> bool {
        self.word(2) != 0
    }
}
