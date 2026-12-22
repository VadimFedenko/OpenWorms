// SPDX-License-Identifier: 0BSD
use crate::{
    RoundWorld, init::StartError, landgen::SolidPixelMask,
    round_game_resources::CollisionShapeMask, tasks::TaskData,
};

pub(super) fn spawn(
    world: &mut RoundWorld,
    alliance: usize,
    placing: bool,
) -> Result<(i32, i32), StartError> {
    let state = &mut world.state;
    let width = i32::from(state.landscape.collision_mask.width());
    let center = width.wrapping_shl(16) / 2;
    if placing {
        return Ok((center, -10000 << 16));
    }
    let key = if state
        .round_initialization
        .rules
        .extended
        .auto_place_worms_by_ally
        != 0
    {
        if alliance & 1 == 0 {
            state.initial_placement_sites.first()
        } else {
            state.initial_placement_sites.last()
        }
    } else {
        state
            .initial_placement_sites
            .pick(state.random.initial_placement_rng.next() >> 8)
    };
    if let Some(key) = key {
        state.initial_placement_sites.remove(key);
        return Ok((key & !65535, (key & 65535) << 16));
    }
    if let Some(point) = crate::physics::initial_worm_position(world)? {
        return Ok(point);
    }
    let state = &mut world.state;
    let lowest = state.bounds.bottom_despawn_y;
    if state.has_cavern_ceiling_or_indestructible_border {
        if let Some(y) = crate::physics::respawn_above_bottom(state) {
            return Ok((center, y.raw()));
        }
        state.random.round_end_result_code = 6;
        return Ok((center, lowest.wrapping_add(64).wrapping_shl(16)));
    }
    let width = u32::try_from(width)
        .ok()
        .filter(|&value| value != 0)
        .ok_or(StartError::InvalidLand)?;
    let x = ((state.random.initial_placement_rng.next() & 65535) % width)
        .wrapping_shl(16)
        .cast_signed();
    let y = crate::physics::fallback_height(state).raw();
    Ok((x, y))
}

pub(super) fn collision(
    world: &RoundWorld,
    alliance: usize,
    origin: (i32, i32),
    target: (i32, i32),
    layers: i32,
) -> bool {
    let state = &world.state;
    let Some(worm) = &state.round_game_resources.collision_shapes[3] else {
        return false;
    };
    let origin = (origin.0 >> 16, origin.1 >> 16);
    let target = (target.0 >> 16, target.1 >> 16);
    let target_left = target.0 - worm.hotspot_x;
    let target_top = target.1 - worm.hotspot_y;
    if layers & 2 != 0 {
        let options = &state.round_initialization.rules.extended;
        let width = u32::from(state.landscape.collision_mask.width());
        let roof = options.block_roofing_mode != 0
            && (state.round_initialization.map_indestructible_border
                || state.has_cavern_ceiling_or_indestructible_border)
            && target.1 < 17
            && (options.block_roofing_mode > 1
                || target.0.cast_unsigned().wrapping_add(4) < width + 8);
        let terrain_overlap = options.terrain_overlap_phasing_glitch != 0;
        let passes_terrain = terrain_overlap
            && mask_overlap(
                worm,
                origin.0 - worm.hotspot_x,
                origin.1 - worm.hotspot_y,
                &state.landscape.collision_mask,
                0,
                0,
            );
        if !passes_terrain
            && (roof
                || mask_overlap(
                    worm,
                    target_left,
                    target_top,
                    &state.landscape.collision_mask,
                    0,
                    0,
                ))
        {
            return true;
        }
    }
    world.tasks.iter().any(|(_, task)| {
        let Some(entity) = task.physics_body() else {
            return false;
        };
        let layer = entity.layer;
        let shape = usize::try_from(entity.collision_shape_id)
            .ok()
            .and_then(|index| state.round_game_resources.collision_shapes.get(index))
            .and_then(Option::as_ref);
        let Some(shape) = shape else {
            return false;
        };
        if layer <= 1 || !entity.physics_enabled || layers & (1 << layer) == 0 {
            return false;
        }
        if let TaskData::Worm(other) = task {
            let extended = &state.round_initialization.rules.extended;
            let phasing = if other.alliance == alliance {
                extended.allied_worm_phasing
            } else {
                extended.enemy_worm_phasing
            };
            if phasing >= 1 {
                return false;
            }
        }
        let left = (entity.x.floor_pixels()) - shape.hotspot_x;
        let top = (entity.y.floor_pixels()) - shape.hotspot_y;
        !mask_overlap(
            worm,
            origin.0 - worm.hotspot_x,
            origin.1 - worm.hotspot_y,
            &shape.mask,
            left,
            top,
        ) && mask_overlap(worm, target_left, target_top, &shape.mask, left, top)
    })
}

fn mask_overlap(
    shape: &CollisionShapeMask,
    left: i32,
    top: i32,
    other: &SolidPixelMask,
    other_left: i32,
    alternate_top_y: i32,
) -> bool {
    let dx = left - other_left;
    let dy = top - alternate_top_y;
    let x0 = (-dx).max(0);
    let y0 = (-dy).max(0);
    let x1 = i32::from(shape.mask.width()).min(i32::from(other.width()) - dx);
    let y1 = i32::from(shape.mask.height()).min(i32::from(other.height()) - dy);
    (y0..y1).any(|y| (x0..x1).any(|x| shape.mask.get(x, y) && other.get(x + dx, y + dy)))
}
