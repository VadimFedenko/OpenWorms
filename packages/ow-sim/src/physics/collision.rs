// SPDX-License-Identifier: 0BSD

use crate::StepError;
use crate::landgen::SolidPixelMask;
use crate::objects::PhysicsObjectState;
use crate::state::RoundSimulationState;
use crate::tasks::{TaskData, TaskId, TaskTree};
use ow_types::Fix16;

pub const LANDSCAPE_LAYER: u8 = 1;
pub const LANDSCAPE_BIT: u32 = 1 << LANDSCAPE_LAYER;
const PIXEL: i32 = Fix16::FIXED16_UNIT_RAW;
const FRACTION: i32 = PIXEL - 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum CollisionApproachSide {
    #[default]
    None = 0,
    Up = 1,
    Right = 2,
    Down = 3,
    Left = 4,
}

impl CollisionApproachSide {
    pub fn from_word(word: i32) -> Self {
        match word {
            1 => Self::Up,
            2 => Self::Right,
            3 => Self::Down,
            4 => Self::Left,
            _ => Self::None,
        }
    }

    pub const fn word(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Up => 1,
            Self::Right => 2,
            Self::Down => 3,
            Self::Left => 4,
        }
    }

    pub const fn inverse(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Right => Self::Left,
            Self::Down => Self::Up,
            Self::Left => Self::Right,
            Self::None => Self::None,
        }
    }

    pub const fn vertical(self) -> bool {
        matches!(self, Self::Up | Self::Down)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CollisionHit {
    pub other: Option<TaskId>,
    pub direction: CollisionApproachSide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroundSlideResult {
    SlideObstructed,
    SlideAdvanced,
    Falling,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OverlapQuery {
    entity: TaskId,
    position: [Fix16; 2],
    shape: u32,
    layers: u32,
}

#[derive(Clone, Debug, Default)]
pub struct ContactCache {
    query: Option<OverlapQuery>,
}

impl ContactCache {
    pub fn invalidate(&mut self) {
        self.query = None;
    }

    pub fn entity(&self) -> Option<TaskId> {
        self.query.map(|query| query.entity)
    }
}

fn layers(mut mask: u32) -> impl Iterator<Item = u8> {
    core::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let layer = mask.trailing_zeros();
        mask &= mask - 1;
        u8::try_from(layer).ok()
    })
}

/// Native contacts can read the base row's padding up to its next dword boundary.
fn masks_overlap(base: &SolidPixelMask, overlay: &SolidPixelMask, at: [i32; 2]) -> bool {
    let padded_width = (i32::from(base.width()) + 31) & !31;
    overlapping_rows(base, overlay, at, padded_width)
}

/// Placement counts only pixels inside both shapes.
pub(super) fn visible_masks_overlap(
    base: &SolidPixelMask,
    overlay: &SolidPixelMask,
    at: [i32; 2],
) -> bool {
    overlapping_rows(base, overlay, at, i32::from(base.width()))
}

fn overlapping_rows(
    base: &SolidPixelMask,
    overlay: &SolidPixelMask,
    [x, y]: [i32; 2],
    base_row_end: i32,
) -> bool {
    let left = x.max(0);
    let end = x
        .saturating_add(i32::from(overlay.width()))
        .min(base_row_end);
    let top = y.max(0);
    let bottom = y
        .saturating_add(i32::from(overlay.height()))
        .min(i32::from(base.height()));
    if x >= i32::from(base.width()) || left >= end || top >= bottom {
        return false;
    }

    // Seven bytes leave room for either bitmap's bit offset in a single u64.
    for column in (left..end).step_by(56) {
        let valid = (1u64 << (end - column).min(56)) - 1;
        let src = column - x;
        let mut a = index(top) * base.stride() + index(column / 8);
        let mut b = index(top - y) * overlay.stride() + index(src / 8);
        for _ in top..bottom {
            let solid = (mask_word(base.bytes(), a) >> (column & 7)) & valid;
            if solid != 0 && solid & (mask_word(overlay.bytes(), b) >> (src & 7)) != 0 {
                return true;
            }
            a += base.stride();
            b += overlay.stride();
        }
    }
    false
}

fn index(value: i32) -> usize {
    usize::try_from(value).expect("nonnegative mask index")
}

fn mask_word(bytes: &[u8], offset: usize) -> u64 {
    let Some(tail) = bytes.get(offset..) else {
        return 0;
    };
    if let Some(full) = tail.first_chunk::<8>() {
        return u64::from_le_bytes(*full);
    }
    let mut word = [0; 8];
    word[..tail.len()].copy_from_slice(tail);
    u64::from_le_bytes(word)
}

pub(crate) fn collision_shapes_intersect(
    state: &RoundSimulationState,
    a: u32,
    apos: [i32; 2],
    b: u32,
    bpos: [i32; 2],
) -> bool {
    let shape = |id: u32| -> Option<(&SolidPixelMask, [i32; 2])> {
        if id == 1 {
            Some((&state.landscape.collision_mask, [0; 2]))
        } else {
            let shape = state
                .round_game_resources
                .collision_shapes
                .get(usize::try_from(id).ok()?)?
                .as_ref()?;
            Some((&shape.mask, [shape.hotspot_x, shape.hotspot_y]))
        }
    };
    let Some((a_mask, a_hot)) = shape(a) else {
        return false;
    };
    let Some((b_mask, b_hot)) = shape(b) else {
        return false;
    };
    let distance = core::array::from_fn(|i| {
        apos[i]
            .wrapping_sub(bpos[i])
            .wrapping_add(b_hot[i])
            .wrapping_sub(a_hot[i])
    });
    match (a, b) {
        (1, 1) => false,
        (1, _) => masks_overlap(a_mask, b_mask, distance.map(i32::wrapping_neg)),
        _ => masks_overlap(b_mask, a_mask, distance),
    }
}

pub(crate) fn owning_team(tasks: &TaskTree, id: TaskId) -> u8 {
    match tasks.get(id) {
        Some(TaskData::Worm(worm)) => worm.team,
        Some(TaskData::Object(object)) => object.owning_team(),
        _ => 0,
    }
}

pub(crate) fn alliance(state: &RoundSimulationState, team: u8) -> Option<usize> {
    state
        .teams
        .roster
        .get(usize::from(team.checked_sub(1)?))
        .map(|row| row.alliance_index)
}

fn worm_physics_layer(layer: u8) -> bool {
    (2..=7).contains(&layer)
}

pub(crate) fn collision_probe_shape(
    state: &RoundSimulationState,
    tasks: &TaskTree,
    shape: u32,
    x: Fix16,
    y: Fix16,
    mask: u32,
) -> Option<TaskId> {
    let position = [x.floor_pixels(), y.floor_pixels()];
    for layer in layers(mask) {
        if let Some(hit) = tasks.physics_layer(layer).find(|&id| {
            tasks
                .get(id)
                .and_then(TaskData::physics_body)
                .is_some_and(|entity| {
                    entity.physics_enabled && overlaps_entity(state, shape, position, entity)
                })
        }) {
            return Some(hit);
        }
    }
    None
}

fn overlaps_entity(
    state: &RoundSimulationState,
    shape: u32,
    position: [i32; 2],
    other: &PhysicsObjectState,
) -> bool {
    collision_shapes_intersect(
        state,
        shape,
        position,
        other.collision_shape_id,
        [other.x.floor_pixels(), other.y.floor_pixels()],
    )
}

fn overlap_query(id: TaskId, entity: &PhysicsObjectState) -> OverlapQuery {
    OverlapQuery {
        entity: id,
        position: [entity.x, entity.y],
        shape: entity.collision_shape_id,
        layers: entity.collision_layer_mask,
    }
}

fn origin_overlap(
    state: &RoundSimulationState,
    shape: u32,
    origin: [i32; 2],
    layer: u8,
    entity: &PhysicsObjectState,
) -> bool {
    (layer != LANDSCAPE_LAYER
        || state
            .round_initialization
            .rules
            .extended
            .terrain_overlap_phasing_glitch
            != 0)
        && overlaps_entity(state, shape, origin, entity)
}

pub(crate) fn update_collision_overlaps(
    state: &mut RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
) {
    let Some(entity) = tasks.get(id).and_then(TaskData::physics_body) else {
        return;
    };
    let query = overlap_query(id, entity);
    if state.transient.cached_contacts.query == Some(query) {
        return;
    }
    let position = query.position.map(Fix16::floor_pixels);
    // Only the queried layers are refreshed. Other layers keep their previous flags.
    for layer in layers(query.layers) {
        tasks.for_each_body_in_layer(layer, |other, entity| {
            entity.initial_shape_overlap = other != id
                && entity.physics_enabled
                && origin_overlap(state, query.shape, position, layer, entity);
        });
    }
    state.transient.cached_contacts.query = Some(query);
}

pub(crate) fn query_collision_position(
    state: &mut RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
    x: Fix16,
    y: Fix16,
) -> Option<TaskId> {
    let entity = tasks.get(id)?.physics_body()?;
    query_first_collision(
        state,
        tasks,
        id,
        x,
        y,
        entity.collision_shape_id,
        entity.collision_layer_mask,
    )
}

pub(crate) fn query_first_collision(
    state: &mut RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
    x: Fix16,
    y: Fix16,
    shape: u32,
    mask: u32,
) -> Option<TaskId> {
    if mask == 0 {
        return None;
    }
    update_collision_overlaps(state, tasks, id);
    find_collision_from(state, tasks, id, [x, y], shape, mask, |_, entity| {
        entity.initial_shape_overlap
    })
}

// Audio probes use the same collision policy without changing which object owns the cache.
pub(crate) fn find_collision_at_read_only(
    state: &RoundSimulationState,
    tasks: &TaskTree,
    id: TaskId,
    x: Fix16,
    y: Fix16,
) -> Option<TaskId> {
    query_body(state, tasks, id, tasks.physics_body(id)?, x, y)
}

pub(crate) fn query_body(
    state: &RoundSimulationState,
    tasks: &TaskTree,
    id: TaskId,
    body: &PhysicsObjectState,
    x: Fix16,
    y: Fix16,
) -> Option<TaskId> {
    if body.collision_layer_mask == 0 {
        return None;
    }
    let query = overlap_query(id, body);
    let origin = query.position.map(Fix16::floor_pixels);
    let cached = state.transient.cached_contacts.query == Some(query);
    find_collision_from(
        state,
        tasks,
        id,
        [x, y],
        query.shape,
        query.layers,
        |layer, entity| {
            if cached {
                entity.initial_shape_overlap
            } else {
                origin_overlap(state, query.shape, origin, layer, entity)
            }
        },
    )
}

fn find_collision_from(
    state: &RoundSimulationState,
    tasks: &TaskTree,
    id: TaskId,
    position: [Fix16; 2],
    shape: u32,
    mask: u32,
    overlaps_origin: impl Fn(u8, &PhysicsObjectState) -> bool,
) -> Option<TaskId> {
    let task = tasks.get(id)?;
    let own_layer = task.physics_body()?.layer;
    let is_worm_object = task.native_class_code() == 18;
    let options = &state.round_initialization.rules.extended;
    let owner = if options.allied_worm_phasing != 0 || options.enemy_worm_phasing != 0 {
        alliance(state, owning_team(tasks, id))
    } else {
        None
    };
    let position = position.map(Fix16::floor_pixels);
    for layer in layers(mask) {
        let ceiling_blocks_worm = is_worm_object
            && layer == LANDSCAPE_LAYER
            && state.has_cavern_ceiling_or_indestructible_border
            && options.block_roofing_mode != 0
            && position[1] < 17
            && (options.block_roofing_mode > 1
                || position[0].cast_unsigned().wrapping_add(4)
                    < u32::from(state.landscape.collision_mask.width()) + 8);
        for other in tasks.physics_layer(layer) {
            let Some(entity) = tasks.get(other).and_then(TaskData::physics_body) else {
                continue;
            };
            if other == id || !entity.physics_enabled || overlaps_origin(layer, entity) {
                continue;
            }
            if let Some(own) = owner
                && let Some(theirs) = alliance(state, owning_team(tasks, other))
            {
                let phasing = if own == theirs {
                    options.allied_worm_phasing
                } else {
                    options.enemy_worm_phasing
                };
                let threshold = if worm_physics_layer(own_layer) && worm_physics_layer(layer) {
                    1
                } else {
                    2
                };
                if phasing >= threshold {
                    continue;
                }
            }
            if ceiling_blocks_worm || overlaps_entity(state, shape, position, entity) {
                return Some(other);
            }
        }
    }
    None
}

pub(crate) fn relocate_to(
    state: &mut RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
    x: Fix16,
    y: Fix16,
) -> bool {
    if query_collision_position(state, tasks, id, x, y).is_some() {
        return false;
    }
    let Some(entity) = tasks.physics_body_mut(id) else {
        return false;
    };
    entity.update_position(x, y);
    entity.motion_update_state = entity.motion_update_state.min(0);
    true
}

pub fn probe_collision_at_position(
    state: &mut RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
    x: Fix16,
    y: Fix16,
) -> bool {
    if !state
        .round_initialization
        .rules
        .version
        .use_collision_mask_for_probes()
    {
        let Some(entity) = tasks.get(id).and_then(TaskData::physics_body) else {
            return false;
        };
        let [previous_x, previous_y] = [entity.x, entity.y];
        if relocate_to(state, tasks, id, x, y) {
            relocate_to(state, tasks, id, previous_x, previous_y);
            return true;
        }
        return false;
    }
    if query_collision_position(state, tasks, id, x, y).is_some() {
        return false;
    }
    let Some(entity) = tasks.physics_body_mut(id) else {
        return false;
    };
    entity.motion_update_state = entity.motion_update_state.min(0);
    true
}

fn step_raw(start: i32, offset: i32, saturate: bool) -> i32 {
    let next = start.wrapping_add(offset);
    if saturate {
        if start < 0 && offset < 0 && next > 0 {
            return i32::MIN;
        }
        if start > 0 && offset > 0 && next < 0 {
            return i32::MAX;
        }
    }
    next
}

pub(crate) fn slide_position_x(
    state: &mut RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
    dx: Fix16,
    x: &mut Fix16,
    y: &mut Fix16,
    maximum_step_count: i32,
) -> GroundSlideResult {
    let following_x = Fix16::from_raw(step_raw(
        x.raw(),
        dx.raw(),
        state
            .round_initialization
            .rules
            .version
            .clamp_sliding_coordinates(),
    ));
    let mut following_y = *y;
    if query_collision_position(state, tasks, id, following_x, following_y).is_some() {
        for _ in 0..maximum_step_count {
            following_y -= Fix16::ONE;
            if query_collision_position(state, tasks, id, following_x, following_y).is_none() {
                *x = following_x;
                *y = following_y;
                return GroundSlideResult::SlideAdvanced;
            }
        }
        return GroundSlideResult::SlideObstructed;
    }

    *x = following_x;
    for _ in 0..maximum_step_count {
        if query_collision_position(state, tasks, id, following_x, following_y + Fix16::ONE)
            .is_some()
        {
            *y = following_y;
            return GroundSlideResult::SlideAdvanced;
        }
        following_y += Fix16::ONE;
    }
    GroundSlideResult::Falling
}

pub(crate) fn sample_terrain_slope_fixed(
    state: &mut RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
    x: Fix16,
    y: Fix16,
    maximum_step_count: i32,
) -> Option<i32> {
    let entity = tasks.physics_body_mut(id)?;
    let saved_collision_layer_mask =
        core::mem::replace(&mut entity.collision_layer_mask, LANDSCAPE_BIT);

    let result = if query_collision_position(state, tasks, id, x, y + Fix16::ONE).is_some() {
        let mut total = 0i32;
        let mut count = 0;
        for direction in [-1, 1] {
            let (mut probe_x, mut probe_y) = (x, y);
            for _ in 0..3 {
                let before = probe_y;
                let dx = Fix16::from_pixels(direction);
                if slide_position_x(
                    state,
                    tasks,
                    id,
                    dx,
                    &mut probe_x,
                    &mut probe_y,
                    maximum_step_count,
                ) == GroundSlideResult::SlideObstructed
                {
                    break;
                }
                total = total.wrapping_add((probe_y - before).raw().wrapping_mul(direction));
                count += 1;
            }
        }
        total.checked_div(count)
    } else {
        None
    };
    tasks.physics_body_mut(id)?.collision_layer_mask = saved_collision_layer_mask;
    result
}

fn same_pixel(a: i32, b: i32) -> bool {
    (a ^ b) & !FRACTION == 0
}

fn axis_hit(axis: usize, start: i32, target: i32) -> CollisionApproachSide {
    match (axis, target >= start) {
        (0, false) => CollisionApproachSide::Left,
        (0, true) => CollisionApproachSide::Right,
        (_, false) => CollisionApproachSide::Up,
        (_, true) => CollisionApproachSide::Down,
    }
}

fn stop_edge(position: i32, hit: CollisionApproachSide) -> i32 {
    if matches!(
        hit,
        CollisionApproachSide::Down | CollisionApproachSide::Right
    ) {
        position | FRACTION
    } else {
        position & !FRACTION
    }
}

pub(crate) fn integrate_velocity(
    state: &mut RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
    remaining_duration: &mut i32,
) -> Result<CollisionHit, StepError> {
    let Some(mut motion) = super::motion::Live::new(state, tasks, id) else {
        return Ok(CollisionHit::default());
    };
    move_body(&mut motion, remaining_duration)
}

pub(super) fn move_body(
    motion: &mut impl super::motion::Motion,
    remaining_duration: &mut i32,
) -> Result<CollisionHit, StepError> {
    let entity = motion.body();
    let rules = motion.world().round_initialization.rules.version;
    let start = [entity.x.raw(), entity.y.raw()];
    let speed = [entity.velocity_x.raw(), entity.velocity_y.raw()];
    let target: [i32; 2] = core::array::from_fn(|axis| {
        step_raw(
            start[axis],
            ow_types::mul_q16_raw(*remaining_duration, speed[axis]),
            rules.clamp_motion_coordinates(),
        )
    });
    let skip_submerged_terrain_collision = rules.skip_terrain_collision_for_submerged_shapes()
        && entity.submerged
        && (matches!(entity.collision_shape_id, 5 | 9)
            || (rules.skip_terrain_collision_for_submerged_layer_12() && entity.layer == 12));
    let delta: [i32; 2] = core::array::from_fn(|axis| target[axis].wrapping_sub(start[axis]));
    let span = delta.map(i32::wrapping_abs);
    let major = usize::from(span[1] > span[0]);
    let minor = 1 - major;

    let mut safe = start;
    let mut progress = 0;
    let mut collision = CollisionHit::default();
    if !skip_submerged_terrain_collision
        && !(same_pixel(start[0], target[0]) && same_pixel(start[1], target[1]))
        && start[major] != target[major]
    {
        let primary_side = axis_hit(major, start[major], target[major]);
        let direction = if target[major] >= start[major] {
            PIXEL
        } else {
            -PIXEL
        };
        loop {
            let mut probe_position = safe;
            probe_position[major] =
                if target[major].wrapping_sub(safe[major]).wrapping_abs() >= PIXEL {
                    safe[major].wrapping_add(direction) & !FRACTION
                } else {
                    target[major]
                };
            let mut query = |position: [i32; 2]| {
                motion.collision(Fix16::from_raw(position[0]), Fix16::from_raw(position[1]))
            };
            if let Some(other) = query(probe_position) {
                safe[major] = stop_edge(safe[major], primary_side);
                collision = CollisionHit {
                    other: Some(other),
                    direction: primary_side,
                };
                break;
            }

            safe[major] = probe_position[major];
            let covered = span[major].wrapping_sub(
                target[major]
                    .wrapping_sub(probe_position[major])
                    .wrapping_abs(),
            );
            progress = Fix16::from_raw(covered)
                .checked_div(Fix16::from_raw(span[major]))
                .ok_or(StepError::Fatal("entity movement progress division"))?
                .raw();
            probe_position[minor] =
                start[minor].wrapping_add(ow_types::mul_q16_raw(progress, delta[minor]));
            if !same_pixel(safe[minor], probe_position[minor])
                && let Some(other) = query(probe_position)
            {
                let direction = axis_hit(minor, start[minor], target[minor]);
                safe[minor] = stop_edge(safe[minor], direction);
                collision = CollisionHit {
                    other: Some(other),
                    direction,
                };
                break;
            }
            if probe_position[major] == target[major] {
                break;
            }
            safe = probe_position;
        }
    }

    let destination = if collision.other.is_some() {
        *remaining_duration =
            remaining_duration.wrapping_sub(ow_types::mul_q16_raw(progress, *remaining_duration));
        safe
    } else {
        *remaining_duration = 0;
        target
    };
    motion.body_mut().update_position(
        Fix16::from_raw(destination[0]),
        Fix16::from_raw(destination[1]),
    );
    Ok(collision)
}

pub(crate) fn migrate_physics_layer(
    state: &mut RoundSimulationState,
    tasks: &mut TaskTree,
    id: TaskId,
    to: u8,
) -> Result<(), StepError> {
    let Some(entity) = tasks.physics_body_mut(id) else {
        return Ok(());
    };
    if entity.layer == to {
        return Ok(());
    }
    if to >= 32 || entity.layer >= 32 {
        return Err(StepError::Fatal("entity layer is outside the world"));
    }
    entity.layer = to;
    state.transient.cached_contacts.invalidate();
    tasks.register_in_physics_layer(id, to);
    Ok(())
}
