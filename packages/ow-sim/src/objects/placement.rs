// SPDX-License-Identifier: 0BSD
use super::{Mine, Object, OilDrum, PhysicsObjectState};
use crate::{
    RoundWorld,
    init::{HazardousObjectTypes, StartError},
    landgen::SolidPixelMask,
    round_game_resources::{CollisionShapeMask, GameResources},
    tasks::{TaskData, TaskId},
};
use alloc::vec::Vec;
use ow_types::Fix16;

type Point = (i32, i32);

pub(super) fn occupancy_overlap(
    shape: &CollisionShapeMask,
    at: Point,
    other: &SolidPixelMask,
    origin: Point,
) -> bool {
    let (offset_x, offset_y) = (
        at.0 - shape.hotspot_x - origin.0,
        at.1 - shape.hotspot_y - origin.1,
    );
    let x0 = 0.max(-offset_x);
    let y0 = 0.max(-offset_y);
    let x1 = i32::from(shape.mask.width()).min(i32::from(other.width()) - offset_x);
    let y1 = i32::from(shape.mask.height()).min(i32::from(other.height()) - offset_y);
    (y0..y1)
        .any(|y| (x0..x1).any(|x| shape.mask.get(x, y) && other.get(offset_x + x, offset_y + y)))
}

struct ObjectCollision<'a> {
    shape: &'a CollisionShapeMask,
    land: &'a SolidPixelMask,
    data: &'a GameResources,
    already_placed_bodies: &'a [PhysicsObjectState],
    terrain_phasing: bool,
    layers: u32,
}

impl ObjectCollision<'_> {
    fn overlaps_terrain_at(&self, x: i32, y: i32) -> bool {
        occupancy_overlap(self.shape, (x, y), self.land, (0, 0))
    }

    fn blocks_placement(&self, start: Point, candidate: Point) -> bool {
        if self.overlaps_terrain_at(candidate.0, candidate.1)
            && !(self.terrain_phasing && self.overlaps_terrain_at(start.0, start.1))
        {
            return true;
        }
        self.already_placed_bodies.iter().any(|entity| {
            if self.layers & (1 << entity.layer) == 0 {
                return false;
            }
            let Some(other) = usize::try_from(entity.collision_shape_id)
                .ok()
                .and_then(|i| self.data.collision_shapes.get(i))
                .and_then(Option::as_ref)
            else {
                return false;
            };
            let pos = entity.pixel_position();
            let origin = (pos.0 - other.hotspot_x, pos.1 - other.hotspot_y);
            occupancy_overlap(self.shape, candidate, &other.mask, origin)
                && !occupancy_overlap(self.shape, start, &other.mask, origin)
        })
    }

    fn slope(&self, x: i32, y: i32, start: Point) -> Option<i32> {
        if self.terrain_phasing && self.overlaps_terrain_at(start.0, start.1)
            || !self.overlaps_terrain_at(x, y + 1)
        {
            return None;
        }
        let mut sum = 0;
        let mut count = 0;
        for direction in [-1, 1] {
            let mut sample_y = y;
            for step in 1..=3 {
                let px = x + step * direction;
                let before = sample_y;
                if self.overlaps_terrain_at(px, sample_y) {
                    let Some(clear) =
                        (1..=4).find(|dy| !self.overlaps_terrain_at(px, sample_y - dy))
                    else {
                        break;
                    };
                    sample_y -= clear;
                } else {
                    let mut probe_y = sample_y;
                    while probe_y < sample_y + 4 && !self.overlaps_terrain_at(px, probe_y + 1) {
                        probe_y += 1;
                    }
                    // Leaving a ledge updates the column and keeps the previous height.
                    if probe_y < sample_y + 4 {
                        sample_y = probe_y;
                    }
                }
                count += 1;
                sum += (sample_y - before) * direction;
            }
        }
        (sum << 16).checked_div(count)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InitialHazard {
    Mine,
    OilDrum,
}

fn place_entity(
    ctx: &RoundWorld,
    placed: &[PhysicsObjectState],
    pos: Point,
    kind: InitialHazard,
) -> Result<PhysicsObjectState, StartError> {
    let (shape, layer, collision_layers) = match kind {
        InitialHazard::Mine => (2u8, 10, 0x421846),
        InitialHazard::OilDrum => (9, 17, 0x40180e),
    };
    let control = ctx.state.participants.batty_rope_mode;
    let control_mask = if control >= 8 { 0x10 } else { 0 } | if control >= 2 { 0x20 } else { 0 };
    let layers = control_mask | collision_layers;
    let shape_collision_mask = ctx.state.round_game_resources.collision_shapes[usize::from(shape)]
        .as_ref()
        .ok_or(StartError::InvalidGameData)?;
    let collision = ObjectCollision {
        shape: shape_collision_mask,
        land: &ctx.state.landscape.collision_mask,
        data: &ctx.state.round_game_resources,
        already_placed_bodies: placed,
        terrain_phasing: ctx
            .state
            .round_initialization
            .rules
            .extended
            .terrain_overlap_phasing_glitch
            != 0,
        layers,
    };
    let mut entity = PhysicsObjectState::new(
        layer,
        u32::from(shape),
        ctx.state
            .round_initialization
            .rules
            .extended
            .terrain_friction,
    );
    let (x, y) = pos;
    let start = entity.pixel_position();
    if !collision.overlaps_terrain_at(x, y)
        || collision.terrain_phasing && collision.overlaps_terrain_at(start.0, start.1)
    {
        entity.update_position(Fix16::from_pixels(x), Fix16::from_pixels(y));
    }
    entity.collision_layer_mask = layers;
    entity.physics_enabled = true;
    entity.restitution_y = Fix16::from_raw(0x8000);
    if kind == InitialHazard::Mine {
        let coords = (x << 16).wrapping_add(y << 16) / 256;
        entity.allow_wall_step = true;
        entity.underwater_velocity_retention = Fix16::from_raw((coords & 65535) / 20 + 0xcccc);
        entity.restitution_x = Fix16::from_raw(0x9999);
        entity.restitution_y = Fix16::from_raw(0x9999);
    }
    let mut at = y + i32::from(kind == InitialHazard::Mine);
    while at < ctx.state.water_surface_y_px {
        if collision.blocks_placement(entity.pixel_position(), (x, at)) {
            break;
        }
        entity.update_position(Fix16::from_pixels(x), Fix16::from_pixels(at));
        at += 1;
    }
    if kind == InitialHazard::Mine
        && let Some(slope) = collision.slope(x, at, entity.pixel_position())
    {
        entity.orientation_angle_raw = u32::from(ow_math::atan(Fix16::from_raw(slope)).0);
    }
    Ok(entity)
}

fn key_for_turn(ctx: &mut RoundWorld, turn: usize, ordering: usize) -> Option<i32> {
    let choice = if ordering == 0 { 2 } else { turn % ordering };
    match choice {
        0 => ctx.state.initial_placement_sites.last(),
        1 => ctx.state.initial_placement_sites.first(),
        _ => ctx
            .state
            .initial_placement_sites
            .pick(ctx.state.random.initial_placement_rng.next() >> 8),
    }
}

pub(super) fn seed_spawn_locations(
    ctx: &mut RoundWorld,
    listener: TaskId,
) -> Result<(), StartError> {
    let worms: usize = ctx
        .state
        .round_initialization
        .teams
        .roster
        .iter()
        .map(|team| usize::from(team.number_of_worms))
        .sum();
    if ctx.state.initial_placement_sites.len() < worms {
        ctx.state.request_manual_worm_placement();
        return Ok(());
    }

    let options = ctx.state.round_initialization.rules.base.hazard_placement;
    let extended = &ctx.state.round_initialization.rules.extended;
    let order = if extended.auto_place_worms_by_ally == 0 {
        0
    } else {
        3
    };
    let late_fuse = extended.undetermined_mine_fuses != 0;
    let mut turn = 0;
    let mut mine_slot = 0;
    let mut placed = Vec::new();
    while turn < usize::from(options.maximum_object_count)
        && ctx.state.initial_placement_sites.len() > worms
    {
        let Some(key) = key_for_turn(ctx, turn, order) else {
            break;
        };
        ctx.state.initial_placement_sites.remove(key);
        let fuse = match options.mine_delay_seconds_or_random.cast_signed() {
            0..=127 => i32::from(options.mine_delay_seconds_or_random) * 1000,
            _ if late_fuse => -1,
            _ => i32::try_from(ctx.state.random.initial_placement_rng.next() % 3000)
                .unwrap_or_default(),
        };
        let kind = match options.hazardous_object_types {
            HazardousObjectTypes::OilDrumsOnly => InitialHazard::OilDrum,
            HazardousObjectTypes::MinesAndOilDrums if turn % 2 == 0 => InitialHazard::OilDrum,
            _ => InitialHazard::Mine,
        };
        let pos = (key >> 16, key & 65535);
        let entity = place_entity(ctx, &placed, pos, kind)?;
        placed.push(entity.clone());
        let handle = ctx.state.handles.take();
        ctx.state.handles.touch(handle);
        let layer = entity.layer;
        let obj = if kind == InitialHazard::OilDrum {
            Object::OilDrum(OilDrum {
                entity,
                handle,
                has_entered_water: false,
                accumulated_fire_damage: 0,
                water_bubble_emission_accumulator: 0,
                detonation_source_team: 0,
            })
        } else {
            let mine = Mine::placed(entity, mine_slot, handle, fuse, pos);
            mine_slot += 1;
            Object::Mine(mine)
        };
        let id = ctx.tasks.add(listener, TaskData::Object(obj));
        ctx.tasks.register_in_physics_layer(id, layer);
        turn += 1;
    }
    while ctx.state.initial_placement_sites.len() > worms {
        let Some(key) = key_for_turn(ctx, turn, 5) else {
            break;
        };
        ctx.state.initial_placement_sites.remove(key);
        turn += 1;
    }
    Ok(())
}
