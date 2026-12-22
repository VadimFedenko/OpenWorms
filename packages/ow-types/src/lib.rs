// SPDX-License-Identifier: 0BSD
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic, clippy::float_cmp, clippy::as_conversions)]

use core::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

/// W:A byte strings may occupy the entire field without a trailing NUL.
pub fn bytes_before_nul(bytes: &[u8]) -> &[u8] {
    bytes.split(|&byte| byte == 0).next().unwrap_or_default()
}

/// The low 32 bits of a wider, wrapping simulation result.
pub const fn wrapping_low_i32(value: i64) -> i32 {
    let [a, b, c, d, ..] = value.to_le_bytes();
    i32::from_le_bytes([a, b, c, d])
}

/// Multiply two raw Q16.16 words, discarding the low 16 product bits.
pub fn mul_q16_raw(a: i32, b: i32) -> i32 {
    wrapping_low_i32((i64::from(a) * i64::from(b)) >> 16)
}

/// Target-click and teleport packets store signed pixel coordinates in one word (X in the low half).
pub const fn unpack_target_pixels(word: i32) -> [i16; 2] {
    let [xl, xh, yl, yh] = word.to_le_bytes();
    [i16::from_le_bytes([xl, xh]), i16::from_le_bytes([yl, yh])]
}

/// Replies may carry wider coordinates; W:A writes the low half of each.
pub const fn pack_target_pixels(x: i32, y: i32) -> i32 {
    (x & 0xffff) | (y << 16)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct Fix16(i32);

impl Fix16 {
    pub const FIXED16_UNIT_RAW: i32 = 65_536;
    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(Self::FIXED16_UNIT_RAW);

    pub const fn from_raw(raw: i32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> i32 {
        self.0
    }

    pub const fn from_pixels(pixels: i32) -> Self {
        Self(pixels.wrapping_mul(Self::FIXED16_UNIT_RAW))
    }

    pub const fn trunc_pixels(self) -> i32 {
        self.0 / Self::FIXED16_UNIT_RAW
    }

    pub const fn floor_pixels(self) -> i32 {
        self.0 >> 16
    }

    pub const fn wrapping_add(self, other: Self) -> Self {
        Self(self.0.wrapping_add(other.0))
    }

    pub const fn wrapping_sub(self, other: Self) -> Self {
        Self(self.0.wrapping_sub(other.0))
    }

    pub const fn wrapping_neg(self) -> Self {
        Self(self.0.wrapping_neg())
    }

    pub fn wrapping_mul(self, other: Self) -> Self {
        Self(mul_q16_raw(self.0, other.0))
    }

    pub fn checked_div(self, other: Self) -> Option<Self> {
        (i64::from(self.0) << 16)
            .checked_div(i64::from(other.0))
            .and_then(|quotient| i32::try_from(quotient).ok())
            .map(Self)
    }
}

impl Add for Fix16 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        self.wrapping_add(rhs)
    }
}

impl Sub for Fix16 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        self.wrapping_sub(rhs)
    }
}

impl Neg for Fix16 {
    type Output = Self;

    fn neg(self) -> Self {
        self.wrapping_neg()
    }
}

impl Mul for Fix16 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        self.wrapping_mul(rhs)
    }
}

impl MulAssign for Fix16 {
    fn mul_assign(&mut self, rhs: Self) {
        *self = self.wrapping_mul(rhs);
    }
}

impl AddAssign for Fix16 {
    fn add_assign(&mut self, rhs: Self) {
        *self = self.wrapping_add(rhs);
    }
}

impl SubAssign for Fix16 {
    fn sub_assign(&mut self, rhs: Self) {
        *self = self.wrapping_sub(rhs);
    }
}

macro_rules! scalar {
    ($name:ident, $raw:ty) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(transparent)]
        pub struct $name(pub $raw);
    };
}

scalar!(GameFrame, u32);
scalar!(Frames, i32);
scalar!(TimerMs, i32);
scalar!(EmulatedEngineVersion, i32);
scalar!(WeaponCode, i32);
scalar!(TeamNumber, i32);
scalar!(WormNumber, i32);

impl TimerMs {
    pub const PER_FRAME: Self = Self(20);

    pub const fn from_frames(frames: Frames) -> Self {
        Self(frames.0.wrapping_mul(Self::PER_FRAME.0))
    }

    pub const fn after_frame(self) -> Self {
        Self(self.0.wrapping_sub(Self::PER_FRAME.0))
    }
}

impl WeaponCode {
    pub const COUNT: usize = 71;

    pub fn index(self) -> Option<usize> {
        usize::try_from(self.0).ok().filter(|&id| id < Self::COUNT)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WormAddress {
    pub team: TeamNumber,
    pub worm: WormNumber,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WormControl {
    Left,
    Right,
    UpArrow,
    DownArrow,
    SpacebarAction,
    JumpOrDetach,
    UpwardJumpOrBackflip,
    /// Shift input (0x62). The engine locks facing; both requests deliver the same message.
    ShiftKey,
    KeepWormFacing,
    ShowThoughtBubble,
    PinThoughtBubble,
    TriggerSelfManagedWeapon,
    SteerFlyingWeaponLeft,
    SteerFlyingWeaponRight,
}

impl WormControl {
    /// Compatibility spelling for the Shift input.
    #[allow(non_upper_case_globals)]
    pub const KeepCrosshairAngle: Self = Self::ShiftKey;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeaponParameterChange {
    /// Native fuse selector: 0..4 correspond to 1..5 seconds; -1 is a historical special value.
    FuseSecondsMinusOne(i32),
    HerdSize(i32),
    BounceHeight(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameInputEvent {
    FrameEnd,
    ExtraFrameBoundary,
    ControlSpacer,
    CutCrateParachutes,
    ChangeGirderOrientation(TeamNumber, i32),
    ChangeStrikeAimerDirection(TeamNumber, i32),
    TeamForcedOut(TeamNumber),
    GameEnd {
        reason_code: i32,
        confirmation_flag_raw: i32,
    },
    /// The file stores the tag first. The engine receives the value first.
    ReplayEvent0C {
        tag: u8,
        value: u32,
    },
    ReplayEvent6B {
        tag: u8,
        value: u32,
    },
    ReplayEvent66([u32; 2]),
    ReplayBlock67 {
        sender: u8,
        length: u16,
    },
    PeerQuitRequested(i32, i32),
    PeerDisconnected(i32, i32),
    RoundFinishAcknowledgement(i32),
    SupplementaryDisconnectionInfo(i32, i32),
    PlayerInformationBlock {
        source_machine: i32,
        payload_byte_length: i32,
        packed_subtype_and_peer: i32,
    },
    /// The transport keeps checksum values and chat text outside the simulation.
    Service {
        kind: ServiceKind,
        source: i32,
    },
    Control {
        target: WormAddress,
        control: WormControl,
        pressed: bool,
    },
    SelectNextWorm(WormAddress),
    WeaponSelection {
        target: WormAddress,
        weapon: WeaponCode,
        announce_selection: i32,
    },
    SetWeaponSetting {
        target: WormAddress,
        setting: WeaponParameterChange,
    },
    CursorMovement {
        team: TeamNumber,
        x: i32,
        y: i32,
    },
    ClickWeaponTarget {
        target: WormAddress,
        x: i16,
        y: i16,
        direction: i32,
        placement_mask_index: i32,
    },
    SuddenDeath,
    Quit,
    Draw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceKind {
    FrameZeroChecksum,
    FrameChecksum,
    Loading,
    Chat,
    DesyncStatus,
    TeamMessageRouting,
    InvalidNetworkPacket,
    InvalidReplayEvents,
    PacketIndexJump,
    LegacyCheatActivation,
    PauseTurnTimerForHotSeat,
    TeamIsReady,
}

/// The checksum of a simulation frame, computed locally or read from a replay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameChecksumRecord {
    pub frame: GameFrame,
    pub hash: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum ReplayEndState {
    #[default]
    Playing = 0,
    Quit = 1,
    Draw = 2,
    RoundFinished = 3,
    GameOver = 4,
    UndocumentedResult5 = 5,
    Fault = 6,
    UndocumentedResult7 = 7,
    PlaybackObjectsSettled = 8,
    UnrecognizedResult = 9,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatchOutcome {
    pub state: ReplayEndState,
    pub winner: Option<TeamNumber>,
}
