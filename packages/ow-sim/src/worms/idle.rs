// SPDX-License-Identifier: 0BSD
use super::{Worm, WormState};
use crate::{GameCtx, StepError, objects::pick_weighted, tasks::TaskId};

#[derive(Clone, Copy)]
enum IdleAction {
    Pose(usize),
    Weapon(usize),
    Fidget,
    Restore,
}

// Several stances share the same resting pose. Keep their reverse lookup
// alongside the transition so the two directions cannot drift apart.
macro_rules! transitions {
    ($($kind:ident ($target:literal) from [$($source:pat),+] $(since $version:expr)?;)+) => {
        fn action(sprite:i32, logic:i32) -> IdleAction {
            match sprite {
                $($($source)|+ $(if logic >= $version)? => IdleAction::$kind($target),)+
                _ if is_idle_fidget(sprite) => IdleAction::Fidget,
                _ => IdleAction::Restore,
            }
        }
        fn is_destination(sprite:i32, logic:i32) -> bool {
            match sprite {
                $($target $(if logic >= $version)? => true,)+
                _ => false,
            }
        }
    };
}

transitions! {
    Pose(0x80014b) from [167..=170];
    Pose(0x80012d) from [179] since 95;
    Pose(0x8001c0) from [242];
    Pose(0x800187) from [263];
    Pose(0x80018a) from [266];
    Pose(0x800199) from [284, 381, 385, 409];
    Pose(0x800133) from [307];
    Pose(0x800136) from [310];
    Pose(0x800148) from [328];
    Pose(0x80014e) from [334];
    Pose(0x800151) from [337];
    Pose(0x800154) from [340];
    Pose(0x800157) from [343];
    Pose(0x80015a) from [346];
    Pose(0x80015d) from [349];
    Pose(0x800160) from [352];
    Pose(0x800166) from [358, 361];
    Pose(0x80016a) from [362];
    Pose(368) from [365];
    Pose(0x800184) from [388];
    Pose(0x80018d) from [397, 400, 406];
    Pose(0x80019c) from [412, 415];
    Pose(0x8001a2) from [418, 424];
    Pose(0x8001d5) from [469] since 95;
    Pose(0x8001db) from [472, 475, 478, 479, 480, 481];
    Weapon(0x800130) from [143];
    Weapon(0x8001ee) from [516];
    Weapon(0x8001ae) from [519];
    Weapon(433) from [522];
    Weapon(0x8001b4) from [525];
    Weapon(0x8001b7) from [528];
    Weapon(0x8001ba) from [531];
    Weapon(0x8001bd) from [534];
    Weapon(0x8001e2) from [537];
    Weapon(485) from [540];
    Weapon(0x8001eb) from [543];
    Weapon(0x8001f4) from [558];
    Weapon(0x8001e8) from [564];
    Weapon(0x8001f7) from [570];
    Weapon(0x800139) from [576];
    Weapon(0x80013c) from [579];
    Weapon(0x80013f) from [582];
    Weapon(0x800142) from [585];
    Weapon(0x800145) from [588];
    Weapon(427) from [591];
    Weapon(0x8002b3) from [685];
    Weapon(0x8002b6) from [688];
}

fn is_idle_fidget(sprite_code: i32) -> bool {
    matches!(
        sprite_code,
        182 | 191
            | 194
            | 197
            | 200
            | 203
            | 206
            | 209
            | 212
            | 215
            | 218
            | 226
            | 229
            | 232
            | 235
            | 238
    )
}

fn idle_sprite_codes(worm: &Worm, ctx: &GameCtx<'_>) -> (usize, Option<usize>) {
    let team = &ctx.state.teams.roster[usize::from(worm.team - 1)];
    let bank = usize::from(worm.team_colour_index);
    if worm.body.celebrating != 0 {
        (241, None)
    } else if team.eliminated {
        (242, Some(448))
    } else if !team.is_playing_team() {
        (245 + bank, Some(451 + bank))
    } else if worm.body.accumulated_poison_strength_hp != 0 {
        (179, Some(301))
    } else if team.worms[usize::from(worm.slot - 1)].health < 30 {
        (188, None)
    } else {
        (185, None)
    }
}

pub(super) fn restore(worm: &mut Worm, ctx: &GameCtx<'_>) -> Result<(), StepError> {
    let [sprite_code, frame, ..] = worm.animation.current;
    let (main, alternate) = idle_sprite_codes(worm, ctx);
    if usize::try_from(sprite_code)
        .ok()
        .is_some_and(|sprite_code| sprite_code == main || Some(sprite_code) == alternate)
    {
        return Ok(());
    }

    if is_destination(sprite_code, ctx.logic()) {
        if frame >> 16 >= 1 {
            queue(worm, ctx, main)?;
        }
        return Ok(());
    }
    match action(sprite_code, ctx.logic()) {
        IdleAction::Weapon(idle) => {
            if frame == 0x8000 {
                queue(worm, ctx, idle)?;
            } else if worm.animation.current[2] == 0 {
                worm.animation.current[1] = if frame.wrapping_sub(0x8000).wrapping_abs() < 0x71c {
                    0x8000
                } else {
                    super::low_i32((i64::from(frame) * 0xb333) >> 16).wrapping_add(0x2666)
                };
            }
        }
        IdleAction::Pose(_) | IdleAction::Fidget => {}
        IdleAction::Restore => {
            worm.animation.reset();
            if let Some(alternate) = alternate {
                queue(worm, ctx, alternate)?;
            }
            queue(worm, ctx, main)?;
        }
    }
    Ok(())
}

pub(super) fn play_variant(worm: &mut Worm, ctx: &GameCtx<'_>) -> Result<(), StepError> {
    let sprite_code = worm.animation.current[0];
    if let IdleAction::Pose(replacement) = action(sprite_code, ctx.logic()) {
        worm.animation.reset();
        queue(worm, ctx, replacement)?;
    }
    Ok(())
}

fn queue(worm: &mut Worm, ctx: &GameCtx<'_>, sprite_code: usize) -> Result<(), StepError> {
    worm.animation
        .queue(&ctx.state.round_game_resources, sprite_code)
        .map_err(|_| StepError::Fatal("missing worm sprite timing"))
}

pub(super) fn idle_fidget_animation(
    worm: &mut Worm,
    ctx: &mut GameCtx<'_>,
    id: TaskId,
) -> Result<(), StepError> {
    let [sprite_code, frame, ..] = worm.animation.current;
    if worm.body.controls_current_turn != 0
        || worm.body.worm_action_finished != 0
        || !matches!(
            worm.state(),
            WormState::Idle | WormState::PlacedAwaitingTurn
        )
        || !matches!(sprite_code, 179 | 185 | 188)
    {
        return Ok(());
    }
    if worm.body.idle_fidget_cooldown_frames != 0 {
        worm.body.idle_fidget_cooldown_frames -= 1;
        return Ok(());
    }
    if 65536 - (frame & 65535) > 0x1999 {
        return Ok(());
    }
    worm.body.idle_fidget_cooldown_frames =
        i32::try_from((ctx.game_random() & 65535) % 100).unwrap_or_default() + 200;
    let cough = [(182, 10)];
    let recent = [(
        if worm.body.idle_reaction_damage_total <= 25 {
            229
        } else {
            206
        },
        10,
    )];
    let ordinary = [
        (191, 50),
        (194, 20),
        (197, 50),
        (200, 20),
        (203, 20),
        (209, 30),
        (212, 50),
        (215, 20),
        (226, 30),
        (235, 20),
        (232, 5),
        (238, 5),
        (218, 5),
    ];
    let weighted_idle_sprite_choices = match sprite_code {
        179 if worm.body.accumulated_poison_strength_hp != 0 => cough.as_slice(),
        185 if worm.body.idle_reaction_damage_total != 0 => {
            worm.body.idle_reaction_damage_total = 0;
            recent.as_slice()
        }
        185 => ordinary.as_slice(),
        _ => &[],
    };
    let roll = ctx.game_random() >> 8;
    if let Some(sprite_code) = pick_weighted(weighted_idle_sprite_choices, roll) {
        queue(worm, ctx, sprite_code)?;
        queue(worm, ctx, idle_sprite_codes(worm, ctx).0)?;
        ctx.state.handles.touch(worm.handle);
        if sprite_code == 182 {
            let sound = i32::try_from((ctx.game_random() & 255) % 6).unwrap_or_default();
            worm.play_worm_effect(ctx, id, super::COUGH_FIRST + sound);
        }
    }
    Ok(())
}
