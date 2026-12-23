// SPDX-License-Identifier: 0BSD
use ow_sim::{
    GameEvent, RoundWorld,
    state::{CameraViewTarget, CameraViewportBounds},
};
use ow_themes::Viewport;

/// Toolbar order and translation keys shared by desktop and web.
pub const CAMERA_MODES: [bool; 2] = [false, true];
pub const DEFAULT_FREE_CAMERA: bool = true;

pub fn camera_name(free: bool) -> &'static str {
    if free {
        "toolbar.camera_free"
    } else {
        "toolbar.camera_classic"
    }
}

/// Current pointer routing. This belongs to the player, never to the replay.
#[derive(Clone, Copy, Default)]
pub struct CameraInput {
    pub dragging: bool,
    pub home: bool,
    pub scroll_lock: bool,
    pub drag_only: bool,
}

impl CameraInput {
    pub(super) fn manual(self) -> bool {
        self.dragging || (self.scroll_lock && !self.home)
    }

    fn accepts(self, hold: i32, dx: i32, dy: i32) -> bool {
        if (dx, dy) == (0, 0) {
            return false;
        }
        if self.dragging {
            return true;
        }
        if self.home {
            return false;
        }
        if self.scroll_lock {
            return !self.drag_only;
        }
        match hold.cmp(&0) {
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Equal => {
                i64::from(dx).pow(2).saturating_add(i64::from(dy).pow(2)) >= 16 * 16
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FollowProjection {
    width: usize,
    height: usize,
    zoom: i32,
}

#[derive(Clone)]
pub(super) struct Camera {
    pub view: Viewport,
    pub manual: bool,
    pub home: bool,
    was_held: bool,
    recentering: bool,
    map: (i32, i32),
    closed: bool,
    bounds: (i32, i32, i32, i32),
    target: (i64, i64),
    motion_target: (i64, i64),
    position: (i64, i64),
    level: i32,
    stamp: u32,
    hold: i32,
    rain: bool,
    recoil: i32,
}

impl Camera {
    pub fn new(world: &RoundWorld) -> Self {
        let scene = ow_scene::Scene::from_world(world);
        let map = (scene.width, scene.height);
        let center = scene.focus.unwrap_or((map.0 / 2, map.1 / 2));
        let b = world.state().bounds;
        let mut camera = Self {
            view: Viewport {
                width: 1280,
                height: 720,
                zoom_256: 256,
                center,
                hud: true,
                hud_percent: 0,
            },
            manual: false,
            home: false,
            was_held: false,
            recentering: false,
            map,
            closed: world.state().has_cavern_ceiling_or_indestructible_border,
            bounds: (
                b.left.floor_pixels(),
                b.top.floor_pixels(),
                b.right.floor_pixels(),
                camera_floor(world),
            ),
            motion_target: (i64::from(center.0) << 16, i64::from(center.1) << 16),
            target: (i64::from(center.0) << 16, i64::from(center.1) << 16),
            position: (i64::from(center.0) << 16, i64::from(center.1) << 16),
            level: -1,
            stamp: 0,
            hold: 0,
            rain: false,
            recoil: 0,
        };
        camera.clamp();
        camera
    }

    fn bottom(&self) -> i32 {
        if self.closed {
            self.bounds.3.min(self.map.1)
        } else {
            self.bounds.3
        }
    }

    fn min_zoom(&self) -> i32 {
        // The camera is centered on whole world pixels. Round the required
        // scale up so both halves fit, even at a fractional zoom.
        let axis = |size: usize, span: i32| {
            size.saturating_mul(128)
                .div_ceil((span / 2).max(1) as usize)
        };
        // Open maps allow panning past the landscape, but that extra space
        // must never count towards the width available for zooming out.
        let width_zoom = axis(self.view.width, self.map.0);
        let required = if self.closed {
            width_zoom.max(axis(self.view.height, self.bottom() - self.bounds.1))
        } else {
            width_zoom
        };
        required.clamp(16, i32::MAX as usize) as i32
    }

    pub fn adapt(&mut self, w: usize, h: usize) {
        if self.view.zoom_256
            == adaptive_zoom(self.view.width, self.view.height).max(self.min_zoom())
        {
            self.view.zoom_256 = adaptive_zoom(w, h);
        }
        self.resize(w, h);
    }

    pub fn resize(&mut self, w: usize, h: usize) {
        self.view.width = w;
        self.view.height = h;
        self.clamp();
    }

    fn clamp(&mut self) {
        self.view.zoom_256 = self.view.zoom_256.max(self.min_zoom());
        self.view.center = self.limit(self.view.center);
    }

    pub(super) fn limit(&self, center: (i32, i32)) -> (i32, i32) {
        let (left, top, right, _) = self.bounds;
        let axis = |x: i32, size: usize, start: i32, end: i32| {
            let half = (size as u64 * 128).div_ceil(self.view.zoom_256 as u64) as i32;
            if half * 2 >= end - start {
                (start + end) / 2
            } else {
                x.clamp(start + half, end - half)
            }
        };
        (
            axis(center.0, self.view.width, left, right),
            axis(center.1, self.view.height, top, self.bottom()),
        )
    }

    fn set_center(&mut self, point: (i32, i32)) {
        self.view.center = point;
        self.clamp();
        self.target = (
            i64::from(self.view.center.0) << 16,
            i64::from(self.view.center.1) << 16,
        );
        self.motion_target = self.target;
        self.position = self.target;
        self.recentering = false;
    }

    pub fn pan(&mut self, input: CameraInput, dx: i32, dy: i32) -> bool {
        if !input.accepts(self.hold, dx, dy) {
            return false;
        }
        let delta = |d: i32| (i64::from(d) << 24) / i64::from(self.view.zoom_256);
        self.target.0 += delta(dx);
        self.target.1 += delta(dy);
        self.target = self.bounded(self.target);
        self.motion_target = self.target;
        self.recentering = false;
        self.hold = 100;
        true
    }

    /// Apply a screen-space displacement immediately, independent of simulation ticks.
    pub fn pan_direct(&mut self, dx: f64, dy: f64) -> bool {
        let before = self.view.center;
        let delta = |d: f64| (d * 16_777_216.0 / f64::from(self.view.zoom_256)).round() as i64;
        // Automatic following may be one simulation tick ahead of the displayed
        // position. Begin manual movement from the visible camera position.
        if before
            != (
                (self.position.0 >> 16) as i32,
                (self.position.1 >> 16) as i32,
            )
        {
            self.position = (i64::from(before.0) << 16, i64::from(before.1) << 16);
        }
        self.position = self.bounded((self.position.0 + delta(dx), self.position.1 + delta(dy)));
        self.target = self.position;
        self.motion_target = self.position;
        self.view.center = (
            (self.position.0 >> 16) as i32,
            (self.position.1 >> 16) as i32,
        );
        self.recentering = false;
        self.hold = 100;
        self.view.center != before
    }

    pub fn steering(&self) -> bool {
        self.manual || self.hold > 0
    }

    // Pointer movement runs on real time, independently of replay speed.
    pub fn slew(&mut self, elapsed: std::time::Duration, paused: bool) -> bool {
        if (self.hold <= 0 && !(paused && self.recentering)) || elapsed.is_zero() {
            return false;
        }
        let before = self.view.center;
        let weight = (65536.0 * 0.8_f64.powf(elapsed.as_secs_f64() * 50.0)) as i64;
        self.position = (
            approach(self.position.0, self.target.0, weight),
            approach(self.position.1, self.target.1, weight),
        );
        self.view.center = (
            (self.position.0 >> 16) as i32,
            (self.position.1 >> 16) as i32,
        );
        self.clamp();
        self.view.center != before
    }

    pub fn zoom(&mut self, zoom_direction: i32, screen_anchor: (i32, i32)) {
        let anchor_before_zoom = self.view.world(screen_anchor.0, screen_anchor.1);
        let previous_zoom_256 = self.view.zoom_256;
        let zoom = i64::from(previous_zoom_256);
        let next = if zoom_direction > 0 {
            (zoom * 5 + 3) / 4
        } else {
            zoom * 4 / 5
        };
        // Only exceed the normal 6x cap when a small map requires it.
        self.view.zoom_256 = (next.min(1536) as i32).max(self.min_zoom());
        if self.view.zoom_256 == previous_zoom_256 {
            return;
        }
        let anchor_after_zoom = self.view.world(screen_anchor.0, screen_anchor.1);
        self.set_center((
            self.view.center.0 + anchor_before_zoom.0 - anchor_after_zoom.0,
            self.view.center.1 + anchor_before_zoom.1 - anchor_after_zoom.1,
        ));
    }

    pub fn center_worm(&mut self, world: &RoundWorld) {
        self.recenter(ow_scene::home_position(world, true));
    }

    pub fn center_locked(&mut self, world: &RoundWorld) {
        self.recenter(ow_scene::home_position(world, false));
    }

    fn recenter(&mut self, point: Option<(i32, i32)>) {
        if let Some((x, y)) = point {
            self.hold = 0;
            self.recentering = true;
            self.level = -1;
            self.target = (i64::from(x) << 16, i64::from(y) << 16);
            self.target = self.bounded(self.target);
            self.motion_target = self.target;
        }
    }

    pub fn follow_projection(&self) -> Option<FollowProjection> {
        (!self.manual && !self.home).then_some(FollowProjection {
            width: self.view.width,
            height: self.view.height,
            zoom: self.view.zoom_256,
        })
    }

    pub fn set_follow_projection(&mut self, projection: FollowProjection) {
        self.view.zoom_256 = projection.zoom;
        self.resize(projection.width, projection.height);
    }

    pub fn restore_seek(&mut self, world: &RoundWorld, saved: Option<&Self>) -> bool {
        let projection = self.follow_projection();
        if let Some(camera) =
            saved.filter(|c| projection.is_some() && c.follow_projection() == projection)
        {
            let hud = self.view.hud;
            self.clone_from(camera);
            self.view.hud = hud;
            return true;
        }

        self.bounds.3 = camera_floor(world);
        if !self.manual {
            self.level = -1;
            self.stamp = world.frame().0;
            self.hold = 0;
            self.was_held = false;
            let position = ow_scene::Scene::from_world(world)
                .focus
                .unwrap_or((self.map.0 / 2, self.map.1 / 2));
            self.set_center(position);
        } else {
            // Manual navigation survives a seek.
            self.resize(self.view.width, self.view.height);
        }
        false
    }

    // One priority level remains in force for a second after its last hit.
    fn pick(&mut self, frame: u32, focus: &CameraViewTarget) -> Option<CameraViewportBounds> {
        if self.level < 0 || frame.wrapping_sub(self.stamp) >= 50 {
            self.level = 13;
            self.stamp = frame;
        }
        for (i, &item) in focus
            .grouped_by_reason
            .iter()
            .enumerate()
            .take(self.level as usize + 1)
        {
            if item.is_some() {
                self.level = i as i32;
                self.stamp = frame;
                return item;
            }
        }
        None
    }

    pub fn shake_pixels(&self, scene: &ow_scene::Scene<'_>) -> i32 {
        let strength = if scene.hud.shake > 0 {
            scene.hud.shake * 8
        } else {
            self.recoil
        };
        if strength == 0 {
            return 0;
        }
        let tick = f64::from(scene.frame % 50) - f64::from(scene.lag) / 65536.;
        let wave = (tick * std::f64::consts::TAU * 7. / 50.).cos();
        (wave * f64::from(strength) / 65536.).floor() as i32
    }

    pub fn tick(&mut self, world: &RoundWorld, events: &[GameEvent]) {
        self.recentering = false;
        let rain = world.state().turn.remaining_rain_projectiles > 0;
        if rain || self.rain {
            for event in events {
                if matches!(
                    event,
                    GameEvent::BlastVisualEffects {
                        cause: ow_sim::GameMessageCode::APPLY_EXPLOSION,
                        ..
                    }
                ) {
                    self.recoil = (self.recoil + (8 << 16)).min(32 << 16);
                }
            }
        }
        self.rain = rain;
        self.recoil = (self.recoil - ((self.recoil + 9) / 10).max(1966)).max(0);

        let floor = camera_floor(world);
        if self.bounds.3 != floor {
            self.bounds.3 = floor;
            self.clamp();
        }
        for event in events {
            match event {
                GameEvent::CameraFocusHold(n) => self.hold = *n,
                GameEvent::FocusReset(n) => self.level = *n,
                _ => {}
            }
        }
        // Home is a continuous request for a point, not the normal focus
        // rectangle. Dragging takes priority until the button is released.
        let locked = if self.home && !self.manual {
            ow_scene::home_position(world, false)
        } else {
            None
        };
        if locked.is_some() {
            self.hold = 0;
            self.level = -1;
        }
        let held = self.hold > 0;
        if held || !self.manual {
            self.hold -= self.hold.signum();
        }
        // A selection or turn change may cancel a pan between two ticks.
        // Never advance the old pan target again on that transition.
        let settling = std::mem::replace(&mut self.was_held, self.hold > 0);
        if held {
            self.motion_target = self.target;
            return;
        }
        let previous = self.target;
        let focus = &world.state().transient.camera_view_target;
        let frame = world.frame().0;
        if let Some((x, y)) = locked {
            self.target = (i64::from(x) << 16, i64::from(y) << 16);
        } else if !self.manual
            && let Some(b) = focus.explicit_bounds.or_else(|| self.pick(frame, focus))
        {
            let reach =
                |pixels: usize| (pixels as i64 * (64 << 16)) / i64::from(self.view.zoom_256);
            self.target = fit_focus(
                previous,
                [(b.left.raw(), b.right.raw()), (b.top.raw(), b.bottom.raw())],
                [reach(self.view.width), reach(self.view.height)],
                focus.explicit_bounds.is_some(),
            );
        }
        if settling {
            self.motion_target = self.position;
        }
        self.present_tick(previous);
    }

    fn present_tick(&mut self, display_target: (i64, i64)) {
        // The displayed sample can snap to a whole pixel without changing the
        // fractional position used by subsequent simulation ticks.
        let shown = |p, goal| (approach(p, goal, 65536) >> 16) as i32;
        self.view.center = self.limit((
            shown(self.position.0, display_target.0),
            shown(self.position.1, display_target.1),
        ));

        // An off-screen focus still pulls at full speed. Clip the result of
        // motion and the anchor for the next focus box independently.
        self.position = self.bounded((
            ease(self.position.0, self.motion_target.0),
            ease(self.position.1, self.motion_target.1),
        ));
        self.motion_target = self.target;
        self.target = self.bounded(self.target);
    }

    fn bounded(&self, point: (i64, i64)) -> (i64, i64) {
        let pixels = ((point.0 >> 16) as i32, (point.1 >> 16) as i32);
        let limit = self.limit(pixels);
        let axis = |value: i64, px, edge: i32| {
            if px == edge {
                value
            } else {
                i64::from(edge) << 16
            }
        };
        (
            axis(point.0, pixels.0, limit.0),
            axis(point.1, pixels.1, limit.1),
        )
    }
}

fn camera_floor(world: &RoundWorld) -> i32 {
    let state = world.state();
    let floor = (state.water_surface_y_px + 160).max(state.bounds.top.floor_pixels() + 768);
    if state.round_initialization.rules.version.logic.0 >= 287 {
        floor.min(i32::from(i16::MAX) - 40)
    } else {
        floor
    }
}

// Keep native pixels on ordinary displays and integral magnification on
// high-resolution screens. Preserve a usable field of view on small panels.
fn adaptive_zoom(width: usize, height: usize) -> i32 {
    let factor = (width / 1280).min(height / 720).clamp(1, 6);
    let fit_zoom_256 = (width.saturating_mul(256) / 640).min(height.saturating_mul(256) / 360);
    if fit_zoom_256 < 256 {
        fit_zoom_256.max(16) as i32
    } else {
        (factor * 256) as i32
    }
}

// PRESENTATION retains 0.8 of the previous position in 16.16 units.
fn ease(current: i64, dest: i64) -> i64 {
    approach(current, dest, 52428)
}

fn approach(current: i64, dest: i64, weight: i64) -> i64 {
    let dest = dest & !65535;
    let next = dest + (((current - dest) * weight) >> 16);
    if (dest - next).abs() < 13107 {
        dest
    } else {
        next
    }
}

// Keep the group inside the middle half of the view. When it cannot fit,
// project both axes by the same ratio, retaining the direction of travel.
fn fit_focus(
    old: (i64, i64),
    bounds: [(i32, i32); 2],
    reach: [i64; 2],
    explicit: bool,
) -> (i64, i64) {
    let edges = bounds.map(|(l, r)| (i64::from(l), i64::from(r)));
    let scale = (0..2)
        .map(|i| {
            let span = (edges[i].1 - edges[i].0).max(1);
            (reach[i] * 2 * 65536 / span).min(65536)
        })
        .min()
        .unwrap_or(65536);
    let next = |i: usize, anchor: i64| {
        let (lo, hi) = edges[i];
        if explicit {
            return (lo + hi) / 2;
        }
        let relative = |x: i64| ((x - anchor) * scale) >> 16;
        anchor + 0i64.clamp(relative(hi) - reach[i], relative(lo) + reach[i])
    };
    (next(0, old.0), next(1, old.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn test_camera() -> Camera {
        let replay = ow_setup::ReplayLimits::NATIVE
            .parse(include_bytes!(
                "../../../tests/fixtures/quartz-slate.WAgame"
            ))
            .unwrap();
        let (game, _) = ow_setup::prepare_replay(replay, Default::default(), |_| Ok(None)).unwrap();
        let mut camera = Camera::new(&game.world);
        camera.map = (2000, 1000);
        camera.closed = true;
        camera.bounds = (0, 0, 2000, 1000);
        camera.view.zoom_256 = 256;
        camera.set_center((800, 500));
        camera
    }

    #[test]
    fn zoom_out_stops_at_bounds_on_both_axes() {
        let mut camera = test_camera();
        for _ in 0..10 {
            camera.zoom(-1, (0, 0));
        }
        assert_eq!(camera.view.zoom_256, 185);
        camera.set_center((0, 0));
        assert_eq!(camera.view.world(0, 0), (0, 0));

        camera.resize(2100, 720);
        assert_eq!(camera.view.zoom_256, 269);
        camera.zoom(-1, (2099, 719));
        assert_eq!(camera.view.zoom_256, 269);
        assert!(camera.view.world(2099, 719).0 < 2000);
        camera.zoom(1, (1050, 360));
        assert!(camera.view.zoom_256 > 269);
    }

    #[test]
    fn open_map_limits_zoom_by_landscape_width_but_allows_panning_outside() {
        let mut camera = test_camera();
        camera.closed = false;
        camera.bounds = (-2046, -2046, 4046, 1160);
        camera.resize(1280, 2200);
        for _ in 0..10 {
            camera.zoom(-1, (640, 1100));
        }
        assert_eq!(camera.view.zoom_256, 164);
        camera.set_center((-500, 0));
        assert_eq!(camera.view.center.0, -500);
        camera.set_center((2500, 0));
        assert_eq!(camera.view.center.0, 2500);
    }

    #[test]
    fn small_closed_map_keeps_all_edges_inside_the_landscape() {
        let mut camera = test_camera();
        camera.map = (640, 360);
        camera.bounds = (0, 2, 640, 770);
        for (w, h) in [(1920, 1080), (5120, 2880)] {
            camera.adapt(w, h);
            camera.zoom(-1, (0, 0));
            camera.set_center((-1000, -1000));
            let (x, y) = camera.view.world(0, 0);
            assert!(x >= 0 && y >= 2);
            camera.set_center((1000, 1000));
            let (x, y) = camera.view.world(w as i32 - 1, h as i32 - 1);
            assert!(x < 640 && y < 360);
        }
    }

    #[test]
    fn adaptive_zoom_recovers_after_a_large_window() {
        let mut camera = test_camera();
        camera.adapt(2400, 900);
        assert_eq!(camera.view.zoom_256, 308);
        camera.adapt(1280, 720);
        assert_eq!(camera.view.zoom_256, 256);
    }

    #[test]
    fn offscreen_focus_pulls_before_viewport_clipping() {
        let mut camera = test_camera();
        let origin = camera.target;
        camera.target.1 = 900 << 16;
        camera.present_tick(origin);
        assert_eq!(camera.target.1, 640 << 16);
        camera.present_tick(camera.target);
        assert_eq!(camera.position.1 >> 16, 580);
        assert_eq!(camera.view.center.1, 500);
        camera.present_tick(camera.target);
        assert_eq!(camera.view.center.1, 580);
    }

    #[test]
    fn display_snap_preserves_fractional_motion() {
        let mut camera = test_camera();
        camera.position.0 -= 8192;
        camera.motion_target.0 += 10 << 16;
        let expected = ease(camera.position.0, camera.motion_target.0);
        camera.present_tick(camera.target);
        assert_eq!(camera.view.center.0, 800);
        assert_eq!(camera.position.0, expected);
    }

    #[test]
    fn pan_threshold_and_drag_overrides() {
        let normal = CameraInput::default();
        assert!(!normal.accepts(0, 12, 10));
        assert!(normal.accepts(0, 0, -16));
        assert!(normal.accepts(1, 1, 0));
        assert!(!normal.accepts(-1, 500, 0));
        let scroll = CameraInput {
            scroll_lock: true,
            ..normal
        };
        assert!(scroll.manual() && scroll.accepts(-1, 0, 1));
        assert!(
            !CameraInput {
                drag_only: true,
                ..scroll
            }
            .accepts(100, 50, 0)
        );
        let home = CameraInput {
            home: true,
            ..scroll
        };
        assert!(!home.manual() && !home.accepts(10, 80, 40));
        let drag = CameraInput {
            dragging: true,
            drag_only: true,
            ..home
        };
        assert!(drag.manual() && drag.accepts(-1, 1, 1));
        assert!(!drag.accepts(0, 0, 0));
    }

    #[test]
    fn direct_pan_keeps_fractional_motion_and_respects_map_bounds() {
        let mut camera = test_camera();
        let start = camera.view.center;
        for _ in 0..4 {
            camera.pan_direct(0.25, 0.0);
        }
        assert_eq!(camera.view.center, (start.0 + 1, start.1));
        camera.zoom(1, (640, 360));
        let before = camera.position;
        let zoom = camera.view.zoom_256;
        camera.pan_direct(256.0, 0.0);
        assert_eq!(
            camera.position.0 - before.0,
            (256.0 * 16_777_216.0 / f64::from(zoom)).round() as i64
        );
        camera.pan_direct(10_000.0, -10_000.0);
        assert_eq!(camera.view.center, camera.limit((10_000, -10_000)));
        assert!(!camera.slew(std::time::Duration::from_secs(1), true));
    }

    #[test]
    fn focus_retains_fraction_and_scales_both_axes() {
        assert_eq!(
            fit_focus((0, 0), [(65535, 65537), (-4, -1)], [100, 100], true),
            (65536, -2)
        );
        assert_eq!(
            fit_focus((0, 0), [(100, 500), (130, 150)], [100, 100], false),
            (150, 0)
        );
    }
}
