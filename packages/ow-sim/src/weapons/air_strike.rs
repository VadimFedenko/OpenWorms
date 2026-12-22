// SPDX-License-Identifier: 0BSD
use super::{
    ProjectileLaunchParameters, WeaponDefinition,
    projectile::{ProjectileLauncherRecord, release_projectile},
};
use crate::sprite_wire::SpriteCodec;
use crate::{
    GameCtx, StepError,
    objects::{MinePlacementSettings, Object, runtime::store, spawn_mine},
    sync::ByteSink,
    tasks::{TaskData, TaskId},
};
use alloc::boxed::Box;
use ow_types::Fix16;

const HEIGHT: i32 = -0xd00000;

#[derive(Clone, Copy, Debug)]
enum StrikePayloadKind {
    Mines,
    Projectiles,
}

impl StrikePayloadKind {
    fn code(self) -> i32 {
        match self {
            Self::Mines => 0,
            Self::Projectiles => 2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct StrikePlan {
    // Retained unchanged in the strike snapshot; payload_kind selects the drop.
    weapon_subtype_word: i32,
    sprite: i32,
    remaining: i32,
    drop_spacing_px: i32,
    speed: i32,
    sound: i32,
    payload_kind: StrikePayloadKind,
    launch_words: [i32; super::LAUNCH_WORDS],
}
impl StrikePlan {
    pub(crate) fn new(header: [i32; 7], launch_words: [i32; super::LAUNCH_WORDS]) -> Option<Self> {
        let [
            weapon_subtype_word,
            sprite,
            remaining,
            drop_spacing_px,
            speed,
            sound,
            payload_kind,
        ] = header;
        // The stock format skips code 1, which was the unreleased Worm Strike.
        let payload_kind = match payload_kind {
            0 => StrikePayloadKind::Mines,
            2 => StrikePayloadKind::Projectiles,
            _ => return None,
        };
        Some(Self {
            weapon_subtype_word,
            sprite,
            remaining,
            drop_spacing_px,
            speed,
            sound,
            payload_kind,
            launch_words,
        })
    }
    fn header(&self) -> [i32; 7] {
        [
            self.weapon_subtype_word,
            self.sprite,
            self.remaining,
            self.drop_spacing_px,
            self.speed,
            self.sound,
            self.payload_kind.code(),
        ]
    }
    fn wind_sensitive_projectile(&self) -> bool {
        matches!(self.payload_kind, StrikePayloadKind::Projectiles)
            && super::Launch(&self.launch_words)
                .primary_projectile()
                .wind_strength_percentage()
                != 0
    }
}

#[derive(Clone, Debug)]
pub struct AirStrikeRun {
    pub animation_phase: i32,
    pub drop_run_started: bool,
    pub x: Fix16,
    pub y: Fix16,
    pub drop_start_distance: i32,
    pub(crate) plan: StrikePlan,
    pub launch: ProjectileLaunchParameters,
}
impl AirStrikeRun {
    pub fn sprite(&self) -> i32 {
        self.plan.sprite
    }
    pub(crate) fn write_body(&self, logic: i32, out: &mut impl ByteSink) {
        let (header, launch_words) =
            SpriteCodec::encode(logic).strike(self.plan.header(), self.plan.launch_words);
        out.write(&[2, 17]);
        out.align(4);
        for word in [
            self.animation_phase,
            i32::from(self.drop_run_started),
            self.x.raw(),
            self.y.raw(),
            self.drop_start_distance,
        ]
        .into_iter()
        .chain(header)
        .chain(launch_words)
        .chain(self.launch.words())
        {
            out.write(&word.to_le_bytes());
        }
    }
    fn half_row_width(&self) -> i32 {
        (self.plan.remaining.wrapping_mul(self.plan.drop_spacing_px) << 16) / 2
    }
    fn minimum_placement_reach(&self) -> i32 {
        (self.plan.drop_spacing_px.wrapping_mul(4) / 3) << 16
    }
}

fn horizontal_drop_lead(gravity: i32, target: i32, step: i32) -> Option<i32> {
    if target <= HEIGHT {
        return Some(0);
    }
    if gravity == 0 {
        return None;
    }
    let orbit_step_limit = 1u64 << (33 - gravity.cast_unsigned().trailing_zeros());
    let mut v = 0i32;
    let mut y = HEIGHT;
    let mut x = 0i32;
    // The highest visited signed coordinate bounds meaningful gravity inputs.
    // Degenerate custom gravities may traverse a repeating orbit.
    for _ in 0..orbit_step_limit {
        v = v.wrapping_add(gravity);
        y = y.wrapping_add(v);
        x = x.wrapping_add(step);
        if y >= target {
            return Some(x);
        }
    }
    None
}

fn release_strike_payload(ctx: &mut GameCtx<'_>, strike: &AirStrikeRun) -> Result<(), StepError> {
    let owner = ctx
        .tasks
        .projectile_listener()
        .ok_or(StepError::Fatal("strike drop without launcher"))?;
    let launch = ProjectileLaunchParameters {
        x: strike.x,
        y: strike.y,
        velocity_x: Fix16::from_raw(
            strike
                .plan
                .speed
                .wrapping_mul(strike.launch.velocity_x.raw())
                / 25,
        ),
        velocity_y: Fix16::ZERO,
        fragment_index: 0,
        ..strike.launch
    };
    match strike.plan.payload_kind {
        StrikePayloadKind::Mines => {
            spawn_mine(
                ctx,
                MinePlacementSettings::from_words(
                    strike.plan.launch_words[..8].try_into().unwrap(),
                ),
                launch,
                true,
            )?;
        }
        StrikePayloadKind::Projectiles => {
            let launch_definition =
                ProjectileLauncherRecord::from_launch(super::Launch(&strike.plan.launch_words));
            release_projectile(ctx, owner, launch_definition, launch)?;
        }
    }
    Ok(())
}

pub(super) fn launch_strike(
    ctx: &mut GameCtx<'_>,
    weapon: WeaponDefinition,
    launch: ProjectileLaunchParameters,
) -> Result<(), StepError> {
    let owner = ctx
        .tasks
        .projectile_listener()
        .ok_or(StepError::Fatal("strike without launcher"))?;
    let (settings, launch_words) = weapon.effect_words().split_at(6);
    let mut header = [0; 7];
    header[0] = weapon.subtype();
    header[1..].copy_from_slice(settings);
    let plan = StrikePlan::new(header, launch_words.try_into().unwrap())
        .ok_or(StepError::Fatal("invalid air strike payload"))?;
    let mut strike = AirStrikeRun {
        animation_phase: 0,
        drop_run_started: false,
        x: launch.target_pos_x - Fix16::from_raw(launch.velocity_x.raw() << 10),
        y: Fix16::from_raw(HEIGHT),
        drop_start_distance: 0,
        plan,
        launch,
    };
    strike.drop_start_distance = if plan.wind_sensitive_projectile() {
        strike.minimum_placement_reach()
    } else {
        let Some(shift) = horizontal_drop_lead(
            ctx.state.gravity.raw(),
            launch.target_pos_y.raw(),
            (plan.speed << 16) / 25,
        ) else {
            return Ok(());
        };
        strike
            .half_row_width()
            .wrapping_add(shift)
            .max(strike.minimum_placement_reach())
    };
    let id = ctx.spawn(
        owner,
        TaskData::Object(Object::AirStrikeRun(Box::new(strike.clone()))),
    );
    if plan.sound != 0 {
        let sample = plan.sound & 65535;
        let from = if sample == 52 {
            crate::SoundOrigin::Object(id, strike.x, strike.y)
        } else {
            crate::SoundOrigin::Screen
        };
        ctx.emit(crate::GameEvent::Audio(crate::AudioCue::effect(
            sample, 8, from,
        )));
    }
    ctx.state.delay_turn_resolution(12);
    if plan.sprite != 0 {
        return Ok(());
    }
    for i in 0..plan.remaining {
        strike.x = launch.target_pos_x
            + Fix16::from_raw(
                (i.wrapping_mul(plan.drop_spacing_px) << 16).wrapping_sub(strike.half_row_width()),
            );
        release_strike_payload(ctx, &strike)?;
    }
    ctx.despawn_subtree(id);
    Ok(())
}

pub(crate) fn frame(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    mut strike: Box<AirStrikeRun>,
) -> Result<(), StepError> {
    if !strike.drop_run_started {
        if (strike.x - strike.launch.target_pos_x).raw().wrapping_abs()
            <= strike.drop_start_distance
        {
            strike.drop_run_started = true;
        }
        ctx.state.record_camera_target(strike.x, strike.y, 7);
    }
    if strike.drop_run_started {
        if strike.plan.remaining > 0 {
            release_strike_payload(ctx, &strike)?;
            strike.plan.remaining -= 1;
        } else {
            let horizontal_speed_raw = strike.launch.velocity_x.raw();
            let right = (i32::from(ctx.state.landscape.collision_mask.width()) + 1024) << 16;
            if (horizontal_speed_raw < 0 && strike.x.raw() < -0x4000000)
                || (horizontal_speed_raw > 0 && strike.x.raw() > right)
            {
                if !ctx
                    .state
                    .participants
                    .skip_legacy_launch_cleanup_settle_delay
                {
                    ctx.state.delay_turn_resolution(12);
                }
                ctx.despawn_subtree(id);
                return Ok(());
            }
        }
    }
    strike.x += Fix16::from_raw(
        strike
            .plan
            .drop_spacing_px
            .wrapping_mul(strike.launch.velocity_x.raw()),
    );
    strike.animation_phase = strike.animation_phase.wrapping_add(0x4000);
    ctx.state.delay_turn_resolution(12);
    store(ctx, id, Object::AirStrikeRun(strike));
    Ok(())
}
