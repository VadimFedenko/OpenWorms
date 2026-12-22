// SPDX-License-Identifier: 0BSD
//! Placement sampling shares the game's bit order and its pre-56 row stride.

use super::collision_probe_shape;
use crate::round_game_resources::CollisionShapeMask;
use crate::{GameCtx, RoundSimulationState, StepError, tasks::TaskTree};
use alloc::{vec, vec::Vec};
use ow_types::Fix16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacementFootprint {
    pub width: i32,
    pub height: i32,
    pub hotspot_offset_x: i32,
    pub hotspot_offset_y: i32,
}

pub const SUPPLY_CRATE_BOUNDS: PlacementFootprint = PlacementFootprint {
    width: 24,
    height: 29,
    hotspot_offset_x: 12,
    hotspot_offset_y: 19,
};
pub const WORM_COLLISION_BOUNDS: PlacementFootprint = PlacementFootprint {
    width: 9,
    height: 16,
    hotspot_offset_x: 4,
    hotspot_offset_y: 9,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementRngSource {
    Match,
    InitialPlacement,
}

impl PlacementRngSource {
    fn draw(self, ctx: &mut GameCtx<'_>) -> u32 {
        match self {
            Self::Match => ctx.game_random(),
            Self::InitialPlacement => ctx.state.random.initial_placement_rng.next(),
        }
    }
}

#[derive(Clone, Default)]
struct MonochromePicture {
    stride: usize,
    bytes: Vec<u8>,
}

impl MonochromePicture {
    fn new(width: i32, height: i32) -> Self {
        let stride = index(width).div_ceil(8).next_multiple_of(4);
        Self {
            stride,
            bytes: vec![0; stride * index(height) + 32],
        }
    }

    fn terrain(mask: &crate::landgen::SolidPixelMask) -> Self {
        let width = i32::from(mask.width());
        let height = i32::from(mask.height());
        let mut solids = Self::new(width, height);

        let visible_bytes = index(width).div_ceil(8);
        for y in 0..height {
            let source = index(y) * mask.stride();
            let dest = solids.row_byte_offset(y);
            solids.bytes[dest..dest + visible_bytes]
                .copy_from_slice(&mask.bytes()[source..source + visible_bytes]);
        }

        let edge_bits = width & 7;
        if edge_bits != 0 && visible_bytes != 0 {
            for y in 0..height {
                let edge = solids.row_byte_offset(y) + visible_bytes - 1;
                solids.bytes[edge] &= (1 << edge_bits) - 1;
            }
        }
        solids
    }

    fn horizontal(
        &self,
        out: &mut Self,
        start: i32,
        rows: i32,
        columns: i32,
        footprint: PlacementFootprint,
    ) {
        // Build eight rows at once and store the transposed bytes directly.
        for y in (start..rows).step_by(8) {
            for x in (0..columns).step_by(32) {
                let mut block = [[0u8; 4]; 8];
                for (dy, row) in block.iter_mut().take(index((rows - y).min(8))).enumerate() {
                    *row = self
                        .blocked_window_mask(
                            self.row_byte_offset(y + i32::try_from(dy).unwrap()) + index(x / 8),
                            footprint.width,
                        )
                        .to_le_bytes();
                }
                for group in 0..4 {
                    let column = x + i32::try_from(group * 8).unwrap();
                    let count = index((columns - column).clamp(0, 8));
                    let transposed = transpose8(u64::from_le_bytes(block.map(|row| row[group])));
                    for (dx, &byte) in transposed[..count].iter().enumerate() {
                        let dest =
                            out.row_byte_offset(column + i32::try_from(dx).unwrap()) + index(y / 8);
                        out.bytes[dest] = byte;
                    }
                }
            }
        }
    }

    // Horizontal dilation distributes over OR. Merge each shape's expanded
    // runs into the cached transposed terrain mask, before the vertical pass.
    fn stamp_windows(
        &mut self,
        shape: &CollisionShapeMask,
        x: i32,
        y: i32,
        width: i32,
        rows: i32,
        footprint: PlacementFootprint,
    ) {
        let left = x - shape.hotspot_x;
        let top = y - shape.hotspot_y;
        let last = width - footprint.width;
        for row in 0..i32::from(shape.mask.height()) {
            let py = top + row;
            if !(0..rows).contains(&py) {
                continue;
            }
            let mut start = 0;
            let mut end = -1;
            let mut flush = |start: i32, end: i32| {
                for px in start.max(0)..=end.min(last) {
                    self.set_storage_bit(py, px);
                }
            };
            for col in 0..i32::from(shape.mask.width()) {
                let px = left + col;
                if !(0..width).contains(&px) || !shape.mask.get(col, row) {
                    continue;
                }
                let next = px - footprint.width + 1;
                if end < start || next > end + 1 {
                    flush(start, end);
                    start = next;
                }
                end = px;
            }
            flush(start, end);
        }
    }

    fn row_byte_offset(&self, storage_row: i32) -> usize {
        index(storage_row) * self.stride
    }

    fn word(&self, at: usize) -> u64 {
        u64::from_le_bytes(self.bytes[at..at + 8].try_into().unwrap())
    }

    // Bit i covers [i, i + span). The upper half supplies the lookahead
    // for 32 adjacent windows of up to 32 pixels each.
    fn blocked_window_mask(&self, at: usize, span: i32) -> u32 {
        let mut bits = self.word(at);
        let mut covered = 1;
        while covered < span {
            let shift = covered.min(span - covered);
            bits |= bits >> shift;
            covered += shift;
        }
        super::low_i32(bits.cast_signed()).cast_unsigned()
    }

    fn set_storage_bit(&mut self, column: i32, storage_row: i32) {
        let at = self.row_byte_offset(storage_row) + index(column / 8);
        self.bytes[at] |= 1 << (column & 7);
    }

    fn stamp(&mut self, shape: &CollisionShapeMask, x: i32, y: i32, width: i32, height: i32) {
        let left = x - shape.hotspot_x;
        let top = y - shape.hotspot_y;
        for row in 0..i32::from(shape.mask.height()) {
            let py = top + row;
            if py < 0 || py >= height {
                continue;
            }
            for column in 0..i32::from(shape.mask.width()) {
                let px = left + column;
                if px >= 0 && px < width && shape.mask.get(column, row) {
                    self.set_storage_bit(px, py);
                }
            }
        }
    }
}

// Transpose eight rows of eight bits. Bit (x,y) moves from y*8+x
// to x*8+y. Three exchanges along the diagonal replace up to 64 bit writes.
fn transpose8(mut word: u64) -> [u8; 8] {
    for (shift, mask) in [
        (7, 0x00aa_00aa_00aa_00aau64),
        (14, 0x0000_cccc_0000_cccc),
        (28, 0x0000_0000_f0f0_f0f0),
    ] {
        let swap = (word ^ (word >> shift)) & mask;
        word ^= swap ^ (swap << shift);
    }
    word.to_le_bytes()
}

fn index(value: i32) -> usize {
    usize::try_from(value).expect("nonnegative drop picture offset")
}

fn for_placement_shapes(
    state: &RoundSimulationState,
    tasks: &TaskTree,
    mut stamp: impl FnMut(&CollisionShapeMask, i32, i32),
) {
    let mut layers = 0x1804u32;
    if state
        .round_initialization
        .rules
        .version
        .avoid_frozen_worms_in_drops()
    {
        layers |= 0x40;
    }
    if state.participants.batty_rope_mode >= 2 {
        layers |= 0x20;
    }
    for layer in (0..32).filter(|&layer| layers & (1 << layer) != 0) {
        for id in tasks.physics_layer(layer) {
            let Some(entity) = tasks.get(id).and_then(crate::tasks::TaskData::physics_body) else {
                continue;
            };
            if !entity.physics_enabled {
                continue;
            }
            let Some(shape) = usize::try_from(entity.collision_shape_id)
                .ok()
                .and_then(|index| state.round_game_resources.collision_shapes.get(index))
                .and_then(Option::as_ref)
            else {
                continue;
            };
            stamp(shape, entity.x.floor_pixels(), entity.y.floor_pixels());
        }
    }
}

#[derive(Default)]
pub(crate) struct DropMaskCache {
    landscape_identity: Option<alloc::sync::Arc<()>>,
    last_edit_revision: u64,
    footprint: Option<PlacementFootprint>,
    rows: i32,
    horizontal: MonochromePicture,
}

impl Clone for DropMaskCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl DropMaskCache {
    fn horizontal(
        &mut self,
        land: &crate::state::Landscape,
        rows: i32,
        footprint: PlacementFootprint,
    ) -> MonochromePicture {
        let changes = &land.changes;
        let width = i32::from(land.collision_mask.width());
        let height = i32::from(land.collision_mask.height());
        let columns = width - footprint.width + 1;
        let reset = self.footprint != Some(footprint)
            || self.rows != rows
            || !self
                .landscape_identity
                .as_ref()
                .is_some_and(|s| alloc::sync::Arc::ptr_eq(s, changes.landscape_identity()));
        if reset || self.last_edit_revision != changes.edit_revision() {
            let solids = MonochromePicture::terrain(&land.collision_mask);
            if reset {
                self.horizontal = MonochromePicture::new(height, width);
                solids.horizontal(&mut self.horizontal, 0, rows, columns, footprint);
            } else {
                // Each edited terrain tile affects its entire horizontal band.
                // Rebuild only those bands; unaffected columns retain their bytes.
                let side = crate::state::TerrainChanges::SIDE;
                let stride = index(width).div_ceil(side);
                for (tile_y, tiles) in changes.tile_revisions().chunks_exact(stride).enumerate() {
                    if tiles.iter().any(|&v| v > self.last_edit_revision) {
                        let start = i32::try_from(tile_y * side).unwrap();
                        let end = i32::try_from((tile_y + 1) * side).unwrap().min(rows);
                        solids.horizontal(&mut self.horizontal, start, end, columns, footprint);
                    }
                }
            }
            self.landscape_identity = Some(changes.landscape_identity().clone());
            self.last_edit_revision = changes.edit_revision();
            self.footprint = Some(footprint);
            self.rows = rows;
        }
        self.horizontal.clone()
    }
}

#[derive(Clone, Copy)]
enum PlacementExclusion {
    LegacySquare,
    DiamondIncludingCrates,
}

impl PlacementExclusion {
    fn for_version(version: crate::init::VersionRules) -> Self {
        if version.use_diamond_crate_exclusion() {
            Self::DiamondIncludingCrates
        } else {
            Self::LegacySquare
        }
    }

    fn includes_layer(self, layer: u8) -> bool {
        matches!(layer, 2 | 10..=12 | 17)
            || (matches!(self, Self::DiamondIncludingCrates) && matches!(layer, 5 | 6))
    }

    fn half_height_at_offset(self, dx: i32) -> i32 {
        match self {
            Self::LegacySquare => 64,
            Self::DiamondIncludingCrates => 64 - dx.abs(),
        }
    }
}

struct PlacementSiteSampler {
    possible_drop_sites: MonochromePicture,
    width: i32,
    last: i32,
    footprint: PlacementFootprint,
    count: u32,
}

impl PlacementSiteSampler {
    fn new(
        state: &mut RoundSimulationState,
        tasks: &TaskTree,
        footprint: PlacementFootprint,
    ) -> Self {
        let mask = &state.landscape.collision_mask;
        let height = i32::from(mask.height());
        let width = i32::from(mask.width());
        let rows = state.water_surface_y_px;
        let columns = width - footprint.width + 1;
        let possible_drop_sites = if state
            .round_initialization
            .rules
            .version
            .use_crate_mask_row_stride()
        {
            let mut sites =
                state
                    .transient
                    .drop_cache
                    .horizontal(&state.landscape, rows, footprint);
            for_placement_shapes(state, tasks, |shape, x, y| {
                sites.stamp_windows(shape, x, y, width, rows, footprint)
            });
            sites
        } else {
            let mut solids = MonochromePicture::terrain(mask);
            for_placement_shapes(state, tasks, |shape, x, y| {
                solids.stamp(shape, x, y, width, height)
            });
            let mut possible_drop_sites = MonochromePicture::new(height, width);
            // Historical layout truncates both pitches to whole bytes. Its
            // overlapping columns must retain the original bitwise writes.
            possible_drop_sites.stride = index(height / 8);
            let source_stride = index(width / 8);
            for y in 0..rows {
                let row = index(y) * source_stride;
                for x in (0..columns).step_by(32) {
                    let valid = u32::MAX >> (32 - (columns - x).min(32));
                    let mut blocked =
                        solids.blocked_window_mask(row + index(x / 8), footprint.width) & valid;
                    while blocked != 0 {
                        possible_drop_sites
                            .set_storage_bit(y, x + blocked.trailing_zeros().cast_signed());
                        blocked &= blocked - 1;
                    }
                }
            }
            possible_drop_sites
        };
        let mut sampler = Self {
            possible_drop_sites,
            width,
            last: rows - footprint.height,
            footprint,
            count: 0,
        };
        sampler.mark_slot_available();
        sampler
    }

    fn mark_slot_available(&mut self) {
        for x in 0..=self.width - self.footprint.width {
            let sites = &mut self.possible_drop_sites;
            let row = sites.row_byte_offset(x);
            for y in (0..=self.last).step_by(32) {
                let at = row + index(y / 8);
                let valid = u32::MAX >> (32 - (self.last - y + 1).min(32));
                let free = !sites.blocked_window_mask(at, self.footprint.height) & valid;
                self.count = self.count.wrapping_add(free.count_ones());
                // The final word may overlap the next column, especially before v56.
                let untouched_tail_bits =
                    u32::from_le_bytes(sites.bytes[at..at + 4].try_into().unwrap()) & !valid;
                sites.bytes[at..at + 4]
                    .copy_from_slice(&(untouched_tail_bits | free).to_le_bytes());
            }
            self.bottom_spawn_run(row);
        }
    }

    fn bottom_spawn_run(&mut self, row: usize) {
        let last = self.last;
        let mut at = row + index(last / 8);
        if self.possible_drop_sites.bytes[at] & (1 << (last & 7)) == 0 {
            return;
        }

        self.count = self.count.wrapping_add((!last & 7).cast_unsigned());
        self.possible_drop_sites.bytes[at] |= u8::MAX << (last & 7);
        while at > row && self.possible_drop_sites.bytes[at] == u8::MAX {
            self.possible_drop_sites.bytes[at] = 0;
            at -= 1;
            self.count = self.count.wrapping_sub(8);
        }
        for shift in (0..8).rev() {
            let bit = 1 << shift;
            if self.possible_drop_sites.bytes[at] & bit == 0 {
                break;
            }
            self.possible_drop_sites.bytes[at] &= !bit;
            self.count = self.count.wrapping_sub(1);
        }
    }

    fn is_drop_site_set(&self, column_byte_start: usize, y: i32) -> bool {
        self.possible_drop_sites.bytes[column_byte_start + index(y / 8)] & (1 << (y & 7)) != 0
    }

    fn exclude_nearby_objects(&mut self, tasks: &TaskTree, version: crate::init::VersionRules) {
        let exclusion = PlacementExclusion::for_version(version);
        for (_, entity) in tasks.physics() {
            if !exclusion.includes_layer(entity.layer) {
                continue;
            }
            let center = entity.x.floor_pixels() - self.footprint.hotspot_offset_x;
            let y = entity.y.floor_pixels() - self.footprint.hotspot_offset_y;
            for dx in -64i32..=64 {
                let x = center + dx;
                if x < 0 || x > self.width - self.footprint.width {
                    continue;
                }
                let radius = exclusion.half_height_at_offset(dx);
                self.erase_column(
                    self.possible_drop_sites.row_byte_offset(x),
                    y + radius + 1,
                    2 * radius + 1,
                );
            }
        }
    }

    fn erase_column(&mut self, row: usize, mut y: i32, mut span: i32) {
        let mut below = true;
        loop {
            if y >= 0 && y < self.last {
                let here = self.is_drop_site_set(row, y);
                if !below && here {
                    break;
                }
                below = here;
            }
            span -= 1;
            if span < 0 {
                return;
            }
            y -= 1;
        }

        for y in (0..=y).rev() {
            if self.is_drop_site_set(row, y) {
                self.possible_drop_sites.bytes[row + index(y / 8)] &= !(1 << (y & 7));
                self.count = self.count.wrapping_sub(1);
            } else if span < 0 {
                break;
            }
            span -= 1;
        }
    }

    fn pick(
        &self,
        roll: u32,
        edge: PlacementEdge,
        closed_ceiling: bool,
    ) -> Result<(Fix16, Fix16), StepError> {
        let mut remaining = roll % self.count;
        for x in 0..=self.width - self.footprint.width {
            let row = self.possible_drop_sites.row_byte_offset(x);
            for base in (0..=self.last).step_by(64) {
                let valid = (self.last - base + 1).min(64);
                let mut bits = self.possible_drop_sites.word(row + index(base / 8))
                    & (u64::MAX >> (64 - valid));
                let count = bits.count_ones();
                if remaining >= count {
                    remaining -= count;
                    continue;
                }
                // Select in increasing y order without touching empty sites.
                for _ in 0..remaining {
                    bits &= bits - 1;
                }
                let y = base + bits.trailing_zeros().cast_signed();
                let end = if edge == PlacementEdge::Top {
                    let top = (0..y)
                        .rev()
                        .find(|&r| !self.is_drop_site_set(row, r))
                        .map_or(0, |r| r + 1);
                    if top == 0 && !closed_ceiling {
                        -256
                    } else {
                        top
                    }
                } else {
                    (y + 1..=self.last)
                        .find(|&r| !self.is_drop_site_set(row, r))
                        .map_or(self.last, |r| r - 1)
                };
                return Ok((
                    Fix16::from_pixels(self.footprint.hotspot_offset_x + x),
                    Fix16::from_pixels(self.footprint.hotspot_offset_y + end),
                ));
            }
        }
        Err(StepError::Fatal("drop sample count does not match bitmap"))
    }
}

/// Initial placement consumes the placement RNG only after finding at least
/// one candidate. A failed separation pass must leave the generator untouched.
pub(crate) fn initial_worm_position(
    world: &mut crate::RoundWorld,
) -> Result<Option<(i32, i32)>, crate::init::StartError> {
    let state = &mut world.state;
    let mask = &state.landscape.collision_mask;
    let footprint = WORM_COLLISION_BOUNDS;
    if state.water_surface_y_px < footprint.height
        || state.water_surface_y_px > i32::from(mask.height())
        || i32::from(mask.width()) < footprint.width
    {
        return Ok(None);
    }
    let mut sampler = PlacementSiteSampler::new(state, &world.tasks, footprint);
    if sampler.count == 0 {
        return Ok(None);
    }
    sampler.exclude_nearby_objects(&world.tasks, state.round_initialization.rules.version);
    if sampler.count == 0 {
        sampler = PlacementSiteSampler::new(state, &world.tasks, footprint);
    }
    let roll = world.state.random.initial_placement_rng.next();
    let (x, y) = sampler
        .pick(roll, PlacementEdge::Bottom, false)
        .map_err(|_| crate::init::StartError::InvalidLand)?;
    Ok(Some((x.raw(), y.raw())))
}

pub(crate) fn fallback_height(state: &RoundSimulationState) -> Fix16 {
    if state
        .round_initialization
        .rules
        .version
        .fallback_crate_above_map()
    {
        Fix16::from_pixels(-7)
    } else {
        Fix16::from_raw(
            (-Fix16::from_pixels(i32::from(state.landscape.collision_mask.height()))).raw() / 4,
        )
    }
}
pub(crate) fn respawn_above_bottom(state: &RoundSimulationState) -> Option<Fix16> {
    state
        .round_initialization
        .rules
        .version
        .try_respawn_above_bottom()
        .then(|| Fix16::from_pixels(state.bounds.bottom_despawn_y) - Fix16::ONE)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlacementEdge {
    Top,
    Bottom,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NearbyObjects {
    Avoid,
    Allow,
}

pub(crate) fn find_placement_position(
    ctx: &mut GameCtx<'_>,
    edge: PlacementEdge,
    nearby_objects: NearbyObjects,
    footprint: PlacementFootprint,
    random: PlacementRngSource,
) -> Result<Option<(Fix16, Fix16)>, StepError> {
    if !ctx
        .state
        .round_initialization
        .rules
        .version
        .use_crate_spawn_mask()
        && footprint == SUPPLY_CRATE_BOUNDS
    {
        return earliest_crate_spawn(ctx, edge, nearby_objects);
    }
    let mask = &ctx.state.landscape.collision_mask;
    if !(1..=32).contains(&footprint.width) || !(1..=32).contains(&footprint.height) {
        return Err(StepError::Fatal("invalid drop point box"));
    }
    if ctx.state.water_surface_y_px < footprint.height
        || ctx.state.water_surface_y_px > i32::from(mask.height())
        || i32::from(mask.width()) < footprint.width
    {
        return Ok(None);
    }
    let mut sampler = PlacementSiteSampler::new(ctx.state, ctx.tasks, footprint);
    if nearby_objects == NearbyObjects::Avoid {
        sampler.exclude_nearby_objects(ctx.tasks, ctx.state.round_initialization.rules.version);
    }
    if sampler.count == 0 {
        return Ok(None);
    }
    Ok(Some(sampler.pick(
        random.draw(ctx),
        edge,
        ctx.state.has_cavern_ceiling_or_indestructible_border,
    )?))
}

fn earliest_crate_spawn(
    ctx: &mut GameCtx<'_>,
    edge: PlacementEdge,
    nearby_objects: NearbyObjects,
) -> Result<Option<(Fix16, Fix16)>, StepError> {
    let spawn_x_span = (i32::from(ctx.state.landscape.collision_mask.width()) - 64).cast_unsigned();
    let down = if ctx.state.has_cavern_ceiling_or_indestructible_border {
        1920
    } else {
        480
    };
    let water = ctx.state.water_surface_y_px;
    let step = Fix16::from_pixels(8);
    let downward_probe_limit_y = Fix16::from_pixels(water.wrapping_sub(64));
    let water_boundary_margin = Fix16::from_pixels(water.wrapping_sub(32));
    let top = Fix16::from_pixels(-256);
    for _ in 0..75 {
        let draw = ctx.game_random() & 0xffff;
        let column = draw
            .checked_rem(spawn_x_span)
            .ok_or(StepError::Fatal("legacy drop point map width"))?;
        let x = Fix16::from_pixels(column.cast_signed().wrapping_add(32));
        let y = Fix16::from_pixels(((ctx.game_random() & 0xffff) % down).cast_signed());
        let blocked_at_y =
            |y| collision_probe_shape(ctx.state, ctx.tasks, 5, x, y, 0x1806).is_some();
        if blocked_at_y(y) {
            continue;
        }
        let mut rest = y;
        while !blocked_at_y(rest + step) && rest < downward_probe_limit_y {
            rest += step;
        }
        if !blocked_at_y(rest + step) {
            continue;
        }
        let mut place = rest;
        if edge == PlacementEdge::Top {
            place = y;
            while !blocked_at_y(place - step) && place > top {
                place -= step;
            }
        }
        if nearby_objects == NearbyObjects::Avoid
            && ctx.tasks.physics().any(|(_, entity)| {
                (1u32 << (entity.layer & 31)) & 0x21c04 != 0
                    && (rest - entity.y)
                        .raw()
                        .wrapping_abs()
                        .wrapping_add((x - entity.x).raw().wrapping_abs())
                        < 0x40_0000
            })
        {
            continue;
        }
        if rest < water_boundary_margin && rest > Fix16::ZERO {
            return Ok(Some((x, place)));
        }
    }
    Ok(None)
}

pub(crate) fn fallback_placement_position(
    ctx: &mut GameCtx<'_>,
    random: PlacementRngSource,
) -> Result<(Fix16, Fix16), StepError> {
    let width = ctx.state.landscape.collision_mask.width();
    if ctx.state.has_cavern_ceiling_or_indestructible_border {
        let x = Fix16::from_raw(Fix16::from_pixels(i32::from(width)).raw() / 2);
        let y = Fix16::from_pixels(ctx.state.bounds.bottom_despawn_y.wrapping_add(64));
        return Ok((x, y));
    }
    if width == 0 {
        return Err(StepError::Fatal("fallback drop point map width"));
    }
    let roll = random.draw(ctx) & 0xffff;
    let x = Fix16::from_pixels((roll % u32::from(width)).cast_signed());
    let y = fallback_height(ctx.state);
    Ok((x, y))
}

pub(crate) fn select_worm_respawn_location(
    ctx: &mut GameCtx<'_>,
    random: PlacementRngSource,
) -> Result<(Fix16, Fix16), StepError> {
    for nearby_objects in [NearbyObjects::Avoid, NearbyObjects::Allow] {
        if let Some(point) = find_placement_position(
            ctx,
            PlacementEdge::Bottom,
            nearby_objects,
            WORM_COLLISION_BOUNDS,
            random,
        )? {
            return Ok(point);
        }
    }
    if ctx.state.has_cavern_ceiling_or_indestructible_border {
        if let Some(y) = respawn_above_bottom(ctx.state) {
            let width = i32::from(ctx.state.landscape.collision_mask.width());
            let x = Fix16::from_raw(Fix16::from_pixels(width).raw() / 2);
            return Ok((x, y));
        }
        ctx.state.random.round_end_result_code = 6;
    }
    fallback_placement_position(ctx, random)
}
