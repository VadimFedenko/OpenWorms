// SPDX-License-Identifier: 0BSD

use ow_formats::ReplayMessage;
use ow_types::{
    GameInputEvent as A, ServiceKind as S, TeamNumber, WeaponCode, WeaponParameterChange,
    WormAddress, WormControl as C, WormNumber,
};

pub(crate) fn translate_replay_message(command: &ReplayMessage) -> Option<A> {
    let word0 = command.zero_padded_word(0);
    let word1 = command.zero_padded_word(1);
    let word2 = command.zero_padded_word(2);
    let target = WormAddress {
        team: TeamNumber(word0),
        worm: WormNumber(word1),
    };
    let service = |kind, source| Some(A::Service { kind, source });
    let control = |control, pressed| {
        Some(A::Control {
            target: WormAddress {
                worm: WormNumber(0),
                ..target
            },
            control,
            pressed,
        })
    };
    let setting = |setting| Some(A::SetWeaponSetting { target, setting });
    match command.engine_message_code {
        0 => Some(A::ControlSpacer),
        2 => Some(A::FrameEnd),
        6 => Some(A::RoundFinishAcknowledgement(word0)),
        8 => service(S::FrameChecksum, 0),
        9 => service(S::FrameZeroChecksum, 0),
        10 => service(S::Loading, word0),
        12 => Some(A::ReplayEvent0C {
            tag: u8::try_from(word1).ok()?,
            value: word0.cast_unsigned(),
        }),
        13 => Some(A::SupplementaryDisconnectionInfo(word0, word1)),
        14 => service(S::LegacyCheatActivation, word0),
        15 => service(S::Chat, word0),
        17 => Some(A::CursorMovement {
            team: TeamNumber(word0),
            x: word1,
            y: word2,
        }),
        18 => Some(A::ChangeGirderOrientation(TeamNumber(word0), word1)),
        19 => Some(A::ChangeStrikeAimerDirection(TeamNumber(word0), word1)),
        22 => Some(A::GameEnd {
            reason_code: word0,
            confirmation_flag_raw: word1,
        }),
        23 => Some(A::CutCrateParachutes),
        26 => control(C::ShowThoughtBubble, true),
        27 => control(C::PinThoughtBubble, true),
        30 => control(C::Left, true),
        31 => control(C::Right, true),
        32 => control(C::UpArrow, true),
        33 => control(C::DownArrow, true),
        36 => control(C::JumpOrDetach, true),
        37 => control(C::UpwardJumpOrBackflip, true),
        38 => control(C::SpacebarAction, true),
        39 => control(C::SpacebarAction, false),
        43 => Some(A::TeamForcedOut(TeamNumber(word0))),
        44 => control(C::TriggerSelfManagedWeapon, true),
        45 => control(C::SteerFlyingWeaponLeft, true),
        46 => control(C::SteerFlyingWeaponRight, true),
        47 => setting(WeaponParameterChange::FuseSecondsMinusOne(word2)),
        48 => setting(WeaponParameterChange::HerdSize(word2)),
        49 => setting(WeaponParameterChange::BounceHeight(word2)),
        50 => {
            let [x, y] = ow_types::unpack_target_pixels(word2);
            Some(A::ClickWeaponTarget {
                target,
                x,
                y,
                direction: command.zero_padded_word(3),
                placement_mask_index: command.zero_padded_word(4),
            })
        }
        51 => Some(A::WeaponSelection {
            target,
            weapon: WeaponCode(word2),
            announce_selection: command.zero_padded_word(3),
        }),
        58 => Some(A::SuddenDeath),
        67 => Some(A::SelectNextWorm(target)),
        96 => service(S::PauseTurnTimerForHotSeat, 0),
        97 => service(S::TeamIsReady, 0),
        98 => control(C::KeepWormFacing, true),
        99 => service(S::DesyncStatus, 0),
        102 => Some(A::ReplayEvent66([
            word0.cast_unsigned(),
            word1.cast_unsigned(),
        ])),
        103 => Some(A::ReplayBlock67 {
            sender: u8::try_from(word0).ok()?,
            length: u16::try_from(word1).ok()?,
        }),
        104 => service(S::TeamMessageRouting, word0),
        107 => Some(A::ReplayEvent6B {
            tag: u8::try_from(word1).ok()?,
            value: word0.cast_unsigned(),
        }),
        108 => Some(A::ExtraFrameBoundary),
        109 => Some(A::PeerDisconnected(word0, word1)),
        110 => service(S::InvalidNetworkPacket, word0),
        111 => service(S::InvalidReplayEvents, word0),
        112 => Some(A::PlayerInformationBlock {
            source_machine: word0,
            payload_byte_length: word1,
            packed_subtype_and_peer: word2,
        }),
        116 => service(S::PacketIndexJump, word0),
        119 => Some(A::PeerQuitRequested(word0, word1)),
        _ => None,
    }
}
