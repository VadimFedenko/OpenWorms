//! Presentation ticks are independent of physics. The idle call can reset
//! a serialized counter, even when there is no renderer.
use super::{Worm, WormState, low_i32, runtime};
use crate::{GameCtx, tasks::TaskId, team::WeaponBehaviourFlags, weapons::WeaponActivationType};
use ow_types::WeaponCode;

#[derive(Default, Debug, Clone, Copy)]
pub struct SmoothedValue {
    pub value: i32,
    pub target: i32,
}
#[derive(Clone, Copy)]
enum FadeCurve {
    LabelOrCrosshair,
    WeaponIcon,
}

impl SmoothedValue {
    fn tick(&mut self, curve: FadeCurve) {
        let diff = self.target.wrapping_sub(self.value);
        let step = match curve {
            FadeCurve::WeaponIcon => {
                let n = low_i32((6553 * i64::from(diff)) >> 16)
                    .wrapping_abs()
                    .max(6553);
                if self.target < self.value { -n } else { n }
            }
            FadeCurve::LabelOrCrosshair => {
                let n = low_i32((3276 * i64::from(diff)) >> 16);
                if n < 0 { n.min(-524) } else { n.max(524) }
            }
        };
        self.value = if diff.wrapping_abs() <= step.wrapping_abs() {
            self.target
        } else {
            self.value.wrapping_add(step)
        };
    }
}
#[derive(Default, Debug, Clone, Copy)]
pub struct WormPresentation {
    pub label_fade: SmoothedValue,
    pub label_scale_in: SmoothedValue,
    pub crosshair_opacity: SmoothedValue,
    pub crosshair_scale_in: SmoothedValue,
    pub icon_scale_animation: SmoothedValue,
    /// Weapon ID displayed by the animated icon, or zero when no icon is shown.
    pub weapon_icon: i32,
    pub(crate) request_worm_camera_focus: bool,
}
impl WormPresentation {
    pub(super) fn set_visibility_targets(&mut self, label_target: i32, crosshair_target: i32) {
        self.label_fade.target = label_target;
        self.label_scale_in.target = label_target;
        self.crosshair_opacity.target = crosshair_target;
        self.crosshair_scale_in.target = crosshair_target;
    }
    pub(super) fn show(&mut self) {
        self.set_visibility_targets(65536, 65536);
        self.label_fade.value = 65536;
        self.label_scale_in.value = 65536;
        self.crosshair_opacity.value = 65536;
        self.crosshair_scale_in.value = 65536;
    }
}
impl Worm {
    pub(super) fn show_icon(&mut self, ctx: &GameCtx<'_>) {
        let weapon = self.body.selected_weapon_id;
        let size = if weapon == 0 {
            0
        } else {
            match self.state() {
                WormState::Aiming
                    if ctx.state.weapons.get(WeaponCode(weapon)).is_some_and(|w| {
                        w.activation_type() == WeaponActivationType::Spacebar
                            && matches!(w.subtype(), 5 | 19 | 21..=24)
                    }) =>
                {
                    1
                }
                WormState::NinjaRope | WormState::Bungee => 1,
                WormState::JetPack | WormState::Parachute => 2,
                _ => 0,
            }
        };
        let s = &mut self.shown;
        if size == 0 || weapon != s.weapon_icon {
            s.icon_scale_animation.value = 0
        }
        s.weapon_icon = if size == 0 { 0 } else { weapon };
        s.icon_scale_animation.target = size << 16;
    }
    pub(super) fn present(&mut self, ctx: &mut GameCtx<'_>, id: TaskId) {
        let s = &mut self.shown;
        s.label_fade.tick(FadeCurve::LabelOrCrosshair);
        s.label_scale_in.tick(FadeCurve::LabelOrCrosshair);
        s.icon_scale_animation.tick(FadeCurve::WeaponIcon);
        if s.icon_scale_animation.value != 0 && self.body.controls_current_turn != 0 {
            s.label_fade.target = 0;
            s.label_scale_in.target = 0
        }
        s.crosshair_opacity.tick(FadeCurve::LabelOrCrosshair);
        s.crosshair_scale_in.tick(FadeCurve::LabelOrCrosshair);
        if self.body.idle_frame_count < 500
            || self.body.controls_current_turn == 0
            || self.body.worm_action_finished != 0
            || s.crosshair_opacity.value != 0 && s.label_fade.value != 0
            || runtime::record(ctx, self).weapon_action_in_progress != 0
            || runtime::active_physics_object(self)
        {
            return;
        }
        if self.body.retreat_time_active == 0 {
            let alternate_idle_voice = (ctx.state.frame.0.cast_signed() / 31) & 1 != 0;
            self.queue_sound(
                ctx,
                id,
                self.team_speech_line(if alternate_idle_voice { 8 } else { 20 }),
                8,
            );
            self.body.idle_frame_count = 0;
        }
        self.shown.set_visibility_targets(65536, 65536);
        let traits = ctx
            .state
            .weapons
            .get(WeaponCode(self.body.selected_weapon_id))
            .map(WeaponBehaviourFlags::new)
            .unwrap_or_default();
        if !traits.needs_mouse_target && !traits.supports_directional_aimer {
            self.shown.request_worm_camera_focus = true
        }
    }
}
