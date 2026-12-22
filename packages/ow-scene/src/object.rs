// SPDX-License-Identifier: 0BSD
use ow_sim::{
    RoundSimulationState,
    landgen::SolidPixelMask,
    objects::{Object, PhysicsObjectState},
    tasks::{TaskData, TaskId},
    worms::WormState,
};

use crate::{RopeView, floor_world_to_pixels, label_bytes, some_weapon};

#[path = "object_sprite.rs"]
mod sprite;
pub use sprite::SpritePose;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualObjectKind {
    Worm,
    BackgroundCloud,
    Mine,
    OilDrum,
    SupplyCrate,
    PoisonGasCloud,
    Flamelet,
    GasCanister,
    AirStrikeRun,
    Arrow,
    DragonBall,
    Projectile,
    Gravestone,
}

/// An exact collision mask positioned at the entity's simulation hotspot.
/// The rectangle is inclusive and may contain clear pixels.
#[derive(Clone, Copy, Debug)]
pub struct Hitbox<'a> {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    mask: &'a SolidPixelMask,
}

impl<'a> Hitbox<'a> {
    /// Packed LSB-first rows, including the original row padding.
    pub fn bits(&self) -> (&'a [u8], usize) {
        (self.mask.bytes(), self.mask.stride())
    }

    pub(super) fn new(mask: &'a SolidPixelMask, left: i32, top: i32) -> Option<Self> {
        let width = i32::from(mask.width());
        let height = i32::from(mask.height());
        (width != 0 && height != 0).then_some(Self {
            left,
            top,
            right: left + width - 1,
            bottom: top + height - 1,
            mask,
        })
    }

    pub fn solid(&self, x: i32, y: i32) -> bool {
        (self.left..=self.right).contains(&x)
            && (self.top..=self.bottom).contains(&y)
            && self.mask.get(x - self.left, y - self.top)
    }
}

#[derive(Clone, Debug)]
pub struct VisualObject<'a> {
    pub id: TaskId,
    pub sprite: Option<SpritePose>,
    /// A named posture overlay and its 16.16 phase.
    pub thought_bubble_overlay: Option<((i32, i32), i32)>,
    pub turn_arrow: Option<(i32, i32)>,
    /// Jetpack lean, horizontal thrust, and vertical thrust in 16.16.
    pub jetpack: Option<[i32; 3]>,
    pub kind: VisualObjectKind,
    pub position: (i32, i32),
    pub depth: i32,
    pub looking_left: bool,
    pub team: Option<u8>,
    pub hitbox: Option<Hitbox<'a>>,
    pub label: Option<&'a [u8]>,
    pub health: Option<i32>,
    /// Damage text and normalized 16.16 progress of the floating label.
    pub damage_popup: Option<(&'a [u8], i32)>,
    pub velocity: (i32, i32),
    pub icon: Option<(i32, i32)>,
    pub icon_facing: i32,
    pub fuel: Option<i32>,
    /// Q16 progress of the name and health block, from hidden to fully shown.
    pub label_scale: i32,
    /// Fractional part of the worm's world Y, retained until the label is projected.
    pub label_y_fraction: u16,
    pub invisible: bool,
    pub countdown_window: i32,
    pub tracked_crate: bool,
    pub fixed_mine_fuse: bool,
    pub timer_millis: Option<i32>,
    pub weapon: Option<i32>,
    pub super_weapon_crate: bool,
    /// State or animation phase, keyed by object kind.
    pub phase: i32,
    /// Active worm, triggered mine, burning fire or aircraft over its target.
    pub active: bool,
    /// Simulation state code, where the task has an entity.
    pub state: Option<i32>,
    pub submerged: bool,
    pub poisoned: bool,
    /// Selected worm's rope is also available on the scene.
    pub rope: Option<RopeView>,
}

// The block slides toward a fixed world height above the map. Project only
// after scaling so that the camera and zoom do not change the trajectory.
fn label_height(y: i32, fraction: u16, progress: i32) -> i32 {
    const HIDDEN_Y: i32 = -384;
    let distance = ((i64::from(y) - i64::from(HIDDEN_Y)) << 16) + i64::from(fraction);
    HIDDEN_Y + ((distance * i64::from(progress)) >> 32) as i32
}

impl<'a> VisualObject<'a> {
    /// World anchor shared by all rows. Packs apply their own text layout here.
    pub fn worm_label_anchor(&self) -> Option<(i32, i32)> {
        if self.kind != VisualObjectKind::Worm
            || self.label_scale <= 0
            || self.icon.is_some()
            || self.fuel.is_some()
        {
            return None;
        }
        let (x, y) = self.position;
        Some((x, label_height(y, self.label_y_fraction, self.label_scale)))
    }

    /// The worm's normalized landing-pose phase, not a generic impact event.
    pub fn landing_progress_q16(&self) -> Option<i32> {
        if self.kind != VisualObjectKind::Worm || self.state != Some(WormState::Landing as i32) {
            return None;
        }
        self.sprite.map(|pose| pose.phase.clamp(0, 65536))
    }

    fn new(id: TaskId, kind: VisualObjectKind, position: (i32, i32), depth: i32) -> Self {
        Self {
            id,
            sprite: None,
            thought_bubble_overlay: None,
            turn_arrow: None,
            jetpack: None,
            kind,
            position,
            depth,
            looking_left: false,
            team: None,
            hitbox: None,
            label: None,
            health: None,
            damage_popup: None,
            velocity: (0, 0),
            icon: None,
            icon_facing: 0,
            fuel: None,
            label_scale: 65536,
            label_y_fraction: 0,
            invisible: false,
            countdown_window: 3000,
            tracked_crate: false,
            fixed_mine_fuse: false,
            timer_millis: None,
            weapon: None,
            super_weapon_crate: false,
            phase: 0,
            active: false,
            state: None,
            submerged: false,
            poisoned: false,
            rope: None,
        }
    }

    pub(crate) fn projectile_timer(&self, precise: bool) -> Option<i32> {
        self.timer_millis
            .filter(|&ms| !self.submerged && ms > 0 && (precise || ms < self.countdown_window))
    }

    /// Damage numbers rise from the same world anchor regardless of pose.
    pub fn label_behind_bodies(&self) -> bool {
        matches!(
            self.kind,
            VisualObjectKind::Worm | VisualObjectKind::Mine | VisualObjectKind::SupplyCrate
        )
    }
    pub fn damage_center(&self) -> (i32, i32) {
        let amount = self.damage_popup.map_or(0, |(_, p)| p.clamp(0, 32768));
        let rise = amount * 55 / 32768;
        (self.position.0, self.position.1 - 42 - rise)
    }

    fn at_entity(
        state: &'a RoundSimulationState,
        id: TaskId,
        kind: VisualObjectKind,
        entity: &PhysicsObjectState,
    ) -> Self {
        let mut visual = Self::new(id, kind, floor_world_to_pixels(entity.x, entity.y), 30);
        visual.velocity = (entity.velocity_x.raw(), entity.velocity_y.raw());
        visual.looking_left = entity.velocity_x.raw() < 0;
        visual.phase = entity.orientation_angle_raw.cast_signed();
        visual.state = Some(entity.object_state_code);
        visual.submerged = entity.submerged;
        let (x, y) = visual.position;
        visual.hitbox = if entity.collision_shape_id == 1 {
            Hitbox::new(&state.landscape.collision_mask, x, y)
        } else {
            usize::try_from(entity.collision_shape_id)
                .ok()
                .and_then(|index| state.round_game_resources.collision_shapes.get(index))
                .and_then(Option::as_ref)
                .and_then(|shape| {
                    Hitbox::new(&shape.mask, x - shape.hotspot_x, y - shape.hotspot_y)
                })
        };
        visual
    }
}

pub(super) fn project<'a>(
    state: &'a RoundSimulationState,
    id: TaskId,
    task: &'a TaskData,
    active: bool,
) -> Option<VisualObject<'a>> {
    match task {
        TaskData::RoundManagerState | TaskData::Team(_) => None,
        TaskData::Object(object) => project_object(state, id, object),
        TaskData::Worm(worm) => {
            // An unplaced worm uses the cursor and has no body on the landscape.
            if worm.state() == WormState::ManualPlacementPending {
                return None;
            }
            let mut view = VisualObject::at_entity(state, id, VisualObjectKind::Worm, &worm.entity);
            view.depth = 36 + i32::from(worm.state().layer()) + i32::from(active);
            view.submerged |= worm.state() == WormState::Drowning;
            view.looking_left = worm.facing < 0;
            view.team = Some(worm.team);
            view.label = Some(label_bytes(&worm.name));
            // The task's initial health never tracks later hits. Use the same
            // eased counter that produces W:A's health text.
            view.health = Some((worm.body.displayed_health_fixed >> 16).clamp(0, 9999));
            if worm.body.damage_number_visible != 0 {
                view.damage_popup = Some((
                    label_bytes(&worm.body.energy_label[9..]),
                    worm.body.damage_number_animation.clamp(0, 65536),
                ));
            }
            view.weapon = some_weapon(worm.body.selected_weapon_id);
            view.active = active;
            view.label_y_fraction = worm.entity.y.raw() as u16;
            view.label_scale = if active {
                worm.shown.label_scale_in.value.clamp(0, 65536)
            } else {
                65536
            };
            let body = &worm.body;
            let retreat = body.retreat_time_active != 0;
            if active
                && body.worm_actions_enabled != 0
                && body.worm_action_finished == 0
                && !retreat
            {
                view.icon = some_weapon(worm.shown.weapon_icon)
                    .filter(|_| worm.shown.icon_scale_animation.value > 0)
                    .map(|w| (w, worm.shown.icon_scale_animation.value));
                view.icon_facing = body.interpolated_facing_direction.clamp(-65536, 65536);
            }
            let persistent = body.controls_current_turn == 0
                && state.round_initialization.rules.version.logic.0 >= 487;
            if worm.state() == WormState::JetPack
                && body.jetpack_fuel_counter != 0
                && (persistent || (active && !retreat && body.worm_action_finished == 0))
            {
                view.fuel = Some(body.jetpack_fuel_counter >> 16);
            }
            view.poisoned = worm.body.accumulated_poison_strength_hp != 0;
            view.rope = crate::worm::rope(state, worm);
            sprite::project_worm(&mut view, state, worm);
            Some(view)
        }
    }
}

fn project_object<'a>(
    state: &'a RoundSimulationState,
    id: TaskId,
    object: &'a Object,
) -> Option<VisualObject<'a>> {
    let at = |kind, entity| VisualObject::at_entity(state, id, kind, entity);
    let positive_timer = |millis| (millis > 0 && millis != i32::MAX).then_some(millis);
    let mut view = match object {
        // The landscape is the scene's mask. The listener only dispatches tasks.
        Object::Landscape(_) | Object::TaskMessageForwarder(_) => return None,
        Object::BackgroundCloud(scenery) => {
            let depth = scenery.depth - 0x190000;
            let mut view = VisualObject::new(
                id,
                VisualObjectKind::BackgroundCloud,
                (scenery.x >> 16, scenery.y >> 16),
                depth,
            );
            view.phase = scenery.animation_phase_fixed;
            view
        }
        Object::Mine(mine) => {
            let mut view = at(VisualObjectKind::Mine, &mine.entity);
            view.submerged |= mine.has_entered_water;
            view.active = mine.fuse_countdown_active;
            view.fixed_mine_fuse = !view.active
                && mine.launch.fuse_duration_ms >= 0
                && state
                    .round_initialization
                    .rules
                    .base
                    .hazard_placement
                    .mine_delay_seconds_or_random
                    < 128;
            view.phase = i32::from(mine.dud);
            view.timer_millis = (0..i32::MAX)
                .contains(&mine.fuse_remaining_ms)
                .then_some(mine.fuse_remaining_ms)
                .filter(|_| !mine.dud || mine.fuse_countdown_active);
            view
        }
        Object::OilDrum(drum) => at(VisualObjectKind::OilDrum, &drum.entity),
        Object::SupplyCrate(krate) => {
            let mut view = at(VisualObjectKind::SupplyCrate, &krate.entity);
            view.depth = if krate.contents.kind == ow_sim::objects::CrateKind::DonorCard {
                25
            } else {
                45
            };
            view.tracked_crate =
                !krate.crate_destruction_started && krate.contents.mission_counted != 0;
            view.phase = if krate.contents.undetermined_reward_mode != 0 {
                0
            } else {
                krate.contents.kind.code()
            };
            view
        }
        Object::PoisonGasCloud(gas) => {
            let mut view = VisualObject::new(
                id,
                VisualObjectKind::PoisonGasCloud,
                floor_world_to_pixels(gas.x, gas.y),
                50,
            );
            view.phase = gas.lifetime_progress_fixed;
            view
        }
        Object::Flamelet(fire) => {
            let mut view = VisualObject::new(
                id,
                VisualObjectKind::Flamelet,
                floor_world_to_pixels(fire.x, fire.y),
                50,
            );
            view.phase = fire.flicker_phase;
            view.active = fire.damage_and_scorch_enabled;
            view
        }
        Object::GasCanister(charge) => {
            let mut view = at(VisualObjectKind::GasCanister, &charge.entity);
            view.timer_millis = positive_timer(charge.explosion_countdown_ms);
            view.phase = charge.animation_phase;
            view
        }
        Object::AirStrikeRun(strike) => {
            let mut view = VisualObject::new(
                id,
                VisualObjectKind::AirStrikeRun,
                floor_world_to_pixels(strike.x, strike.y),
                20,
            );
            view.looking_left = strike.launch.velocity_x.raw() < 0;
            view.phase = strike.animation_phase;
            view.active = strike.drop_run_started;
            view
        }
        Object::Arrow(arrow) => {
            let mut view = at(VisualObjectKind::Arrow, &arrow.entity);
            view.phase = i32::from(arrow.heading);
            view.weapon = Some(15);
            view
        }
        Object::DragonBall(ball) => {
            let mut view = VisualObject::new(
                id,
                VisualObjectKind::DragonBall,
                floor_world_to_pixels(ball.x, ball.y),
                50,
            );
            view.looking_left = ball.launch.velocity_x.raw() < 0;
            view.phase = ball.spin;
            view.weapon = Some(17);
            view
        }
        Object::Projectile(shot) => {
            let mut view = at(VisualObjectKind::Projectile, &shot.entity);
            // A released shot remains visible when it overlaps the launcher.
            view.depth = 44;
            view.timer_millis = positive_timer(shot.fuse_remaining_ms);
            view.countdown_window = shot.shot().countdown_window_ms();
            view.phase = shot.heading;
            view
        }
        Object::Gravestone(stone) => {
            let mut view = at(VisualObjectKind::Gravestone, &stone.entity);
            view.depth = 25;
            view.phase = stone.sprite_rotation;
            view.submerged |= stone.has_entered_water;
            view.looking_left = stone.source_worm_facing > 0;
            view
        }
    };
    view.sprite = sprite::project_object(state, object, view.position);
    let team = object.owning_team();
    view.team = (team != 0).then_some(team);
    Some(view)
}

#[cfg(test)]
mod tests {
    use super::label_height;

    #[test]
    fn worm_label_slides_above_the_map() {
        // Kawoosh benchmark, frames 328 through 332, before the font offset.
        let heights = [65536, 62260, 59147, 56190, 53381].map(|q| label_height(1217, 0, q));
        assert_eq!(heights, [1217, 1136, 1060, 988, 920]);
        assert_eq!(label_height(1217, 0, 0), -384);
        assert_eq!(label_height(1217, 0, 32768), 416);
        assert_eq!(label_height(1, 65535, 49152), -95);
    }
}
