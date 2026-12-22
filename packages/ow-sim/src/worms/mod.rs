// SPDX-License-Identifier: 0BSD
mod body;
mod damage;
mod idle;
mod physical;
mod pickup;
mod placement;
mod runtime;
mod sound;
mod state;
pub(crate) use physical::{
    confirm_collision_contact, handle_collision_impact, handle_rope_collision,
    on_rope_terrain_contact_lost, push, skimmed_water,
};
pub(crate) use pickup::{collect_crate_at, collect_crates_at};
mod movement;
mod presentation;
pub use presentation::{SmoothedValue, WormPresentation};
mod flight;
mod rope;
mod teleport;
mod tools;
mod weapons;
use crate::sprite_wire::SpriteCodec;
use crate::state::{ReloadError, RoundSimulationState, stream::Reader};
pub use body::WormBody;
use body::{AntiSinkCheckpoint, BodyField};
pub use state::WormState;

use crate::{
    RoundWorld,
    init::{StartError, TeamRoster},
    objects::PhysicsObjectState,
    round_game_resources::GameResources,
    sync::ByteSink,
    tasks::{TaskData, TaskId},
};
use alloc::{boxed::Box, string::ToString};
use ow_types::Fix16;
use placement::{collision, spawn};

const STANDING_LAYER: u8 = 2;
const WORM_COLLISION_SHAPE: u32 = 3;
const WORM_PHYSICS_LAYERS: i32 = 0x420cc6;
const CONTACT_PROBE_LAYERS: i32 = 0x21cce;
const COUGH_FIRST: i32 = 14;

use ow_types::wrapping_low_i32 as low_i32;

fn queue(
    worm: &mut Worm,
    ctx: &crate::GameCtx<'_>,
    sprite_code: usize,
) -> Result<(), crate::StepError> {
    worm.animation
        .queue(&ctx.state.round_game_resources, sprite_code)
        .map_err(|_| crate::StepError::Fatal("missing worm sprite timing"))
}

pub(crate) fn handle_message(
    ctx: &mut crate::GameCtx<'_>,
    id: TaskId,
    msg: &mut crate::Message,
) -> Result<(), crate::StepError> {
    runtime::receive_task_message(ctx, id, msg)
}

pub(crate) fn search_free_space(
    ctx: &mut crate::GameCtx<'_>,
    id: TaskId,
    x: i32,
    y: i32,
) -> Option<(i32, i32)> {
    let layers = match ctx.tasks.get(id) {
        Some(TaskData::Worm(worm)) => worm.body.collision_probe_layers.cast_unsigned(),
        _ => return None,
    };
    teleport::empty_space_clearance(ctx, id, x, y, layers)
}

#[derive(Clone, Debug)]
pub struct Worm {
    pub team: u8,
    pub slot: u8,
    pub entity: PhysicsObjectState,
    pub alliance: usize,
    pub health: u16,
    pub handle: i32,
    pub facing: i32,
    pub name: [u8; 17],
    pub roster_team_name: [u8; 17],
    pub body: WormBody,
    team_colour_index: u8,
    // Initialized from a negative owner code (usually CPU). Native use is unverified.
    negative_owner_code_flag: bool,
    animation: Animation,
    pub shown: WormPresentation,
    anti_sink_checkpoint: AntiSinkCheckpoint,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Animation {
    current: [i32; 5],
    tail: usize,
    head: usize,
    queue: [[i32; 5]; 16],
}

impl Animation {
    pub(crate) fn sprite_and_phase(&self) -> (i32, i32) {
        (self.current[0], self.current[1])
    }
    pub(crate) fn queue(
        &mut self,
        data: &GameResources,
        sprite_code: usize,
    ) -> Result<(), StartError> {
        self.queue_at(data, sprite_code, 0)
    }

    fn queue_at(
        &mut self,
        data: &GameResources,
        sprite_code: usize,
        target: i32,
    ) -> Result<(), StartError> {
        let next = (self.tail + 1) % self.queue.len();
        if next == self.head {
            return Ok(());
        }
        let timing = data
            .sprite_timings
            .get(sprite_code & 65535)
            .copied()
            .flatten()
            .ok_or(StartError::InvalidGameData)?;
        let sprite_code = i32::try_from(sprite_code).map_err(|_| StartError::InvalidGameData)?;
        let step = [
            target,
            sprite_code,
            if sprite_code == 0x80012d {
                timing.playback_rate_fixed.wrapping_mul(4)
            } else {
                timing.playback_rate_fixed
            },
            i32::from(timing.wraps),
            if sprite_code == 0x8001d5 {
                8
            } else {
                timing.divisor
            },
        ];
        self.queue[self.tail] = step;
        self.tail = next;
        if self.current[0] & 65535 == 0 {
            self.advance_animation_queue();
        }
        Ok(())
    }

    fn advance_animation_queue(&mut self) {
        let [target, sprite_code, speed, wraps, divisor] = self.queue[self.head];
        self.current = [sprite_code, target, speed, wraps, divisor];
        self.head = (self.head + 1) % self.queue.len();
    }

    pub(crate) fn reset(&mut self) {
        self.current = [0; 5];
        self.head = 0;
        self.tail = 0;
    }

    pub(crate) fn advance(&mut self, mut delta: i32) -> Result<(), crate::StepError> {
        while delta != 0 && self.current[0] != 0 {
            let [_, previous, speed, wraps, divisor] = self.current;
            let scaled = (i64::from(delta) * i64::from(speed)) >> 16;
            let scaled =
                i32::from_le_bytes(scaled.to_le_bytes()[..4].try_into().expect("fixed product"));
            let increment = scaled
                .checked_div(divisor)
                .ok_or(crate::StepError::Fatal("body animation step division"))?;
            let current = previous.wrapping_add(increment);
            self.current[1] = current;
            if self.tail == self.head
                || ((current ^ previous) >> 16 == 0
                    && (wraps != 0 || current < 65536)
                    && speed != 0)
            {
                return Ok(());
            }
            delta = if speed == 0 {
                0
            } else {
                let numerator =
                    i64::from(current.wrapping_sub(previous).wrapping_mul(divisor)) << 16;
                i32::try_from(numerator / i64::from(speed))
                    .map_err(|_| crate::StepError::Fatal("body animation remainder division"))?
            };
            self.advance_animation_queue();
        }
        Ok(())
    }

    fn initial(data: &GameResources, team: &TeamRoster) -> Result<Self, StartError> {
        let mut animation = Self::default();
        if team.non_playing_team_flag != 0 {
            let bank = usize::from(team.team_colour_index);
            animation.queue(data, 451 + bank)?;
            animation.queue(data, 245 + bank)?;
        } else {
            animation.queue(
                data,
                if team.initial_worm_energy < 30 {
                    188
                } else {
                    185
                },
            )?;
        }
        Ok(animation)
    }

    pub(crate) fn read(h: &mut Reader<'_>, logic: i32) -> Result<Self, ReloadError> {
        let codec = SpriteCodec::animation_decoder(logic);
        let mut current = h.ints()?;
        current[0] = codec.convert(current[0]);
        let tail = h.limited_count(15)?;
        let head = h.limited_count(15)?;
        let mut queue = [[0; 5]; 16];
        for entry in &mut queue {
            *entry = h.ints()?;
            entry[1] = codec.convert(entry[1]);
        }
        Ok(Self {
            current,
            tail,
            head,
            queue,
        })
    }

    pub(crate) fn write(&self, logic: i32, out: &mut impl ByteSink) {
        let codec = SpriteCodec::animation_encoder(logic);
        let mut current = self.current;
        current[0] = codec.convert(current[0]);
        out.align(4);
        for word in current
            .into_iter()
            .chain([
                i32::try_from(self.tail).expect("animation ring index"),
                i32::try_from(self.head).expect("animation ring index"),
            ])
            .chain(self.queue.into_iter().flat_map(|mut step| {
                step[1] = codec.convert(step[1]);
                step
            }))
        {
            out.write(&word.to_le_bytes());
        }
    }
}

impl Worm {
    /// Sprite ID with render flags and the current 16.16 animation phase.
    pub fn visual_animation(&self) -> (i32, i32) {
        self.animation.sprite_and_phase()
    }

    pub fn task_registration_keys(&self) -> [u8; 2] {
        [2, self.team * 16 + self.slot]
    }

    pub fn write_body(
        &self,
        logic: i32,
        indices: [u32; 2],
        checksummed_bytes: &mut impl ByteSink,
        non_checksummed_bytes: &mut impl ByteSink,
    ) {
        self.entity.write(indices, checksummed_bytes);
        checksummed_bytes.write(&[18]);
        let body = self.object_state_bytes();
        let length = worm_body_length(logic);
        checksummed_bytes.block(&body[..length]);
        checksummed_bytes.write(&[0x20]);
        self.animation.write(logic, checksummed_bytes);
        non_checksummed_bytes.block(&self.anti_sink_checkpoint.bytes());
    }

    pub fn reset_crosshair_to_horizontal(&mut self) {
        self.body.crosshair_angle = 0x8000;
        self.body.displayed_crosshair_angle = 0x8000;
    }
}

fn roster_text(name: &[u8; 17]) -> [u8; 17] {
    let count = ow_types::bytes_before_nul(&name[..16]).len();
    let mut buffer = [0; 17];
    buffer[..count].copy_from_slice(&name[..count]);
    buffer
}

pub(crate) fn construct_game_object(
    world: &mut RoundWorld,
    parent: TaskId,
    team: u8,
    slot: u8,
) -> Result<(), StartError> {
    let roster_team_index = usize::from(team.checked_sub(1).ok_or(StartError::InvalidRoster)?);
    let slot_index = usize::from(slot.checked_sub(1).ok_or(StartError::InvalidRoster)?);
    let roster = world
        .state
        .round_initialization
        .teams
        .roster
        .get(roster_team_index)
        .ok_or(StartError::InvalidRoster)?;
    let name = roster_text(
        roster
            .worms
            .get(slot_index)
            .ok_or(StartError::InvalidRoster)?,
    );
    let roster_team_name = roster_text(&roster.name);
    let (alliance, initial_worm_energy, team_colour_index, artillery, negative_owner_code_flag) = (
        roster.alliance_index,
        roster.initial_worm_energy,
        roster.team_colour_index,
        roster.artillery,
        roster.owner_participant_or_cpu_code < 0,
    );
    let needs_manual_placement = world.state.uses_manual_worm_placement();
    let animation = if needs_manual_placement {
        Animation::default()
    } else {
        Animation::initial(&world.state.round_game_resources, roster)?
    };

    let (x, y) = spawn(world, alliance, needs_manual_placement)?;
    let state = &world.state;
    let width = i32::from(state.landscape.collision_mask.width());
    let height = i32::from(state.landscape.collision_mask.height());
    let rules = state.participants.batty_rope_mode;
    let adjustment = (if rules >= 2 { 0x20 } else { 0 }) | (if rules >= 8 { 0x10 } else { 0 });
    let layers = WORM_PHYSICS_LAYERS | adjustment;
    let mut entity = PhysicsObjectState::new(
        STANDING_LAYER,
        WORM_COLLISION_SHAPE,
        state.round_initialization.rules.extended.terrain_friction,
    );
    let mut position = (entity.x.raw(), entity.y.raw());
    if !collision(world, alliance, position, (x, y), 2) {
        position = (x, y);
    }
    if !needs_manual_placement {
        let mut next = y;
        while next >> 16 < state.water_surface_y_px
            && !collision(world, alliance, position, (x, next), layers)
        {
            position = (x, next);
            let Some(y) = next.checked_add(65536) else {
                break;
            };
            next = y;
        }
    }
    entity.update_position(Fix16::from_raw(position.0), Fix16::from_raw(position.1));
    entity.collision_layer_mask = layers.cast_unsigned();
    entity.physics_enabled = true;
    entity.allow_wall_step = true;
    entity.object_state_code = if needs_manual_placement { 100 } else { 101 };
    entity.motion_lock = i32::from(needs_manual_placement);
    entity.underwater_velocity_retention =
        Fix16::from_raw(((x.wrapping_add(y) / 256) & 65535) / 20 + 0xc000);
    entity.restitution_x = Fix16::from_raw(0x9999);
    entity.water_skimming_horizontal_speed_multiplier = Fix16::from_raw(0x20000);
    let handle = world.state.handles.take();
    world.state.handles.touch(handle);

    let facing = if x >> 16 < width / 2 { 1 } else { -1 };
    let target_health = i32::from(initial_worm_energy) << 16;
    let mut body = WormBody {
        starting_health: initial_worm_energy,
        starting_name: name,
        artillery_mode: artillery,
        displayed_health_fixed: target_health,
        target_health_display_fixed: target_health,
        collision_probe_layers: CONTACT_PROBE_LAYERS | adjustment,
        terrain_slope_sample_pending: 1,
        interpolated_facing_direction: facing << 16,
        bungee_unstretched_length: 0x800000,
        walking_step_rate_fixed: 0x10000,
        pending_manual_placement: i32::from(needs_manual_placement),
        crosshair_angle: 0x8000,
        maximum_ninja_rope_length_px: 420,
        displayed_crosshair_angle: 0x8000,
        saved_collision_layer_mask: layers,
        shots_used: -1,
        weapon_use_shot_limit: -1,
        jump_style_code: 1,
        idle_fidget_cooldown_frames: (((x >> 16).wrapping_add(y >> 16).wrapping_mul(0x660d))
            & 65535)
            % 100
            + 200,
        selected_fuse_seconds_minus_one: 2,
        herd_size_setting: 3,
        target_pos_x: width.wrapping_shl(16) / 2,
        target_pos_y: height.wrapping_shl(16) / 2,
        ..WormBody::default()
    };
    let energy_label = initial_worm_energy.min(9999).to_string();
    body.energy_label[..energy_label.len()].copy_from_slice(energy_label.as_bytes());
    let worm = Worm {
        team,
        slot,
        entity,
        alliance,
        health: initial_worm_energy,
        handle,
        facing,
        name,
        roster_team_name,
        team_colour_index,
        negative_owner_code_flag,
        body,
        animation,
        anti_sink_checkpoint: AntiSinkCheckpoint::default(),
        shown: Default::default(),
    };
    let id = world.tasks.add(parent, TaskData::Worm(Box::new(worm)));
    world.tasks.register_in_physics_layer(id, STANDING_LAYER);
    Ok(())
}

fn worm_body_length(logic: i32) -> usize {
    match logic {
        392.. => 0x248,
        93..=391 => 0x244,
        52..=92 => 0x240,
        30..=51 => 0x23c,
        _ => 0x228,
    }
}

impl Worm {
    pub(crate) fn read_body(
        s: &RoundSimulationState,
        checksummed: &mut Reader<'_>,
        auxiliary: &mut Reader<'_>,
    ) -> Result<(Self, [u32; 2]), ReloadError> {
        let (entity, indices) = PhysicsObjectState::read(checksummed)?;
        checksummed.expect(&[18])?;
        checksummed.align(4)?;
        let logic = s.round_initialization.rules.version.logic.0;
        let length = worm_body_length(logic);
        let mut bytes = [0; 584];
        bytes[..length].copy_from_slice(checksummed.take(length)?);
        checksummed.expect(&[0x20])?;
        let animation = Animation::read(checksummed, logic)?;
        auxiliary.align(4)?;
        let idle: [u8; 12] = auxiliary.bytes()?;
        let team = u8::try_from(i32::read(&bytes)).map_err(|_| ReloadError::InvalidRecord)?;
        let slot = u8::try_from(i32::read(&bytes[4..])).map_err(|_| ReloadError::InvalidRecord)?;
        let roster = s
            .round_initialization
            .teams
            .roster
            .get(usize::from(
                team.checked_sub(1).ok_or(ReloadError::InvalidRecord)?,
            ))
            .ok_or(ReloadError::InvalidRecord)?;
        if slot == 0 || slot > roster.number_of_worms {
            return Err(ReloadError::InvalidRecord);
        }
        let mut body = WormBody::from_bytes(&bytes);
        if logic < 30 && body.ninja_rope_projectile_flying != 0 {
            // Short worm records store the tip's reach in whole pixels only.
            body.rope_tip_travel_fixed = body
                .rope_tip_travel_px
                .checked_mul(1 << 16)
                .ok_or(ReloadError::InvalidRecord)?;
        }
        let worm = Self {
            team,
            slot,
            entity,
            alliance: roster.alliance_index,
            health: roster.initial_worm_energy,
            handle: i32::read(&bytes[0x05c..]),
            facing: i32::read(&bytes[0x0ac..]),
            name: BodyField::read(&bytes[0x1f4..]),
            roster_team_name: BodyField::read(&bytes[0x205..]),
            body,
            team_colour_index: u8::try_from(i32::read(&bytes[0x010..]))
                .map_err(|_| ReloadError::InvalidRecord)?,
            negative_owner_code_flag: Reader::bool_word(u32::from_le_bytes(
                bytes[0x03c..0x040].try_into().unwrap(),
            ))?,
            animation,
            shown: WormPresentation::default(),
            anti_sink_checkpoint: AntiSinkCheckpoint {
                x: i32::read(&idle),
                y: i32::read(&idle[4..]),
                restore_state: idle[8].cast_signed(),
            },
        };
        if worm.object_state_bytes()[..length] != bytes[..length] || idle[9..] != [0; 3] {
            return Err(ReloadError::InvalidRecord);
        }
        Ok((worm, indices))
    }
}
