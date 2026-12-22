use crate::{GameMessageCode as M, Message, tasks::TaskId};
use ow_types::{GameInputEvent as A, WeaponParameterChange};

pub(super) fn message(root: TaskId, action: A) -> Message {
    let make = |kind, words: &[i32]| Message::new(root, kind, words);
    match action {
        A::FrameEnd => make(M::SIMULATION_FRAME_END, &[]),
        A::ExtraFrameBoundary => make(M::EXTRA_FRAME_BOUNDARY, &[]),
        A::ControlSpacer => make(M::CONTROL_SPACER, &[]),
        A::CutCrateParachutes => make(M::CUT_CRATE_PARACHUTES, &[]),
        A::ChangeGirderOrientation(t, n) => make(M::GIRDER_ORIENTATION, &[t.0, n]),
        A::ChangeStrikeAimerDirection(t, n) => make(M::STRIKE_AIMER_DIRECTION, &[t.0, n]),
        A::TeamForcedOut(t) => make(M::TEAM_FORCED_OUT, &[t.0]),
        A::GameEnd {
            reason_code,
            confirmation_flag_raw,
        } => make(M::GAME_END_REQUEST, &[reason_code, confirmation_flag_raw]),
        A::ReplayEvent0C { tag, value } => {
            make(M::REPLAY_EVENT_0C, &[value.cast_signed(), i32::from(tag)])
        }
        A::ReplayEvent6B { tag, value } => {
            make(M::REPLAY_EVENT_6B, &[value.cast_signed(), i32::from(tag)])
        }
        A::ReplayEvent66(words) => make(M::REPLAY_EVENT_66, &words.map(u32::cast_signed)),
        A::ReplayBlock67 { sender, length } => {
            make(M::REPLAY_BLOCK_67, &[i32::from(sender), i32::from(length)])
        }
        A::PeerQuitRequested(a, b) => make(M::PLAYER_QUIT_REQUEST, &[a, b]),
        A::PeerDisconnected(a, b) => make(M::PLAYER_DISCONNECTED, &[a, b]),
        A::RoundFinishAcknowledgement(p) => make(M::ROUND_FINISH_ACKNOWLEDGEMENT, &[p]),
        A::SupplementaryDisconnectionInfo(a, b) => make(M::DISCONNECTION_INFO, &[a, b]),
        A::PlayerInformationBlock {
            source_machine: from,
            payload_byte_length: len,
            packed_subtype_and_peer: information_subject,
        } => crate::messages::PlayerInfo {
            machine: from,
            length: len,
            subject: information_subject,
        }
        .message(root),
        A::Service { kind, source } => make(M::service(kind), &[source]),
        A::Control {
            target,
            control,
            pressed,
        } => make(M::control(control, pressed), &[target.team.0]),
        A::SelectNextWorm(t) => make(M::CONTROL_NEXT_WORM, &[t.team.0]),
        A::WeaponSelection {
            target,
            weapon,
            announce_selection,
        } => crate::messages::WeaponChoice {
            team: target.team.0,
            slot: target.worm.0,
            weapon: weapon.0,
            announce: announce_selection,
        }
        .message(root),
        A::SetWeaponSetting { target, setting } => {
            let (k, v) = match setting {
                WeaponParameterChange::FuseSecondsMinusOne(v) => (M::CHANGE_WEAPON_FUSE, v),
                WeaponParameterChange::HerdSize(v) => (M::CHANGE_HERD_SIZE, v),
                WeaponParameterChange::BounceHeight(v) => (M::CHANGE_BOUNCE_HEIGHT, v),
            };
            make(k, &[target.team.0, target.worm.0, v])
        }
        A::CursorMovement { team, x, y } => {
            crate::messages::CursorMove { team: team.0, x, y }.message(root)
        }
        A::ClickWeaponTarget {
            target,
            x,
            y,
            direction,
            placement_mask_index,
        } => crate::messages::TargetClick {
            team: target.team.0,
            slot: target.worm.0,
            coordinates: ow_types::pack_target_pixels(i32::from(x), i32::from(y)),
            direction,
            placement_mask_index,
        }
        .message(root),
        A::SuddenDeath => make(M::SUDDEN_DEATH, &[]),
        A::Quit => make(M::GAME_END_REQUEST, &[1, 1]),
        A::Draw => make(M::GAME_END_REQUEST, &[2, 1]),
    }
}
