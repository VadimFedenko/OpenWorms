// SPDX-License-Identifier: 0BSD
//! Owned motion data only. No world, texture, mask or borrowed name survives a tick.
use super::{AimView, RopeView, Scene, SpritePose, TaskId, VisualObjectKind};
use alloc::vec::Vec;

type Point = (i32, i32);
const ONE: u32 = 65536;

struct RenderObjectPose {
    id: TaskId,
    kind: VisualObjectKind,
    at: Point,
    sprite: Option<SpritePose>,
    arrow: Option<Point>,
    bubble: Option<(Point, i32)>,
    icon: Option<(i32, i32)>,
    icon_facing: i32,
    label_scale: i32,
    rope: Option<PreviousRope>,
}

/// One previous presentation sample for replay or live clients. The caller
/// keeps authoritative state and can discard this on any discontinuity.
pub struct MotionSample {
    frame: u32,
    active: Option<TaskId>,
    aim: Option<AimView>,
    poses: Vec<RenderObjectPose>,
    slots: Vec<usize>,
}

fn mix(old: i32, new: i32, t: u32) -> i32 {
    (i64::from(old) + (((i64::from(new) - i64::from(old)) * i64::from(t) + 32768) >> 16)) as i32
}
fn point(a: Point, b: Point, t: u32) -> Point {
    (mix(a.0, b.0, t), mix(a.1, b.1, t))
}
fn nearby(a: Point, b: Point) -> bool {
    a.0.abs_diff(b.0) <= 96 && a.1.abs_diff(b.1) <= 96
}
fn phase(a: i32, b: i32, t: u32) -> i32 {
    let delta = b.wrapping_sub(a) as i16;
    (a.wrapping_add(mix(0, i32::from(delta), t))) & 65535
}

struct PreviousRope {
    attached: bool,
    fixed_points: Vec<Point>,
    tip_sprite_orientation_phase: i32,
}

fn rope(old: &PreviousRope, new: &mut RopeView, t: u32) {
    if old.attached != new.attached || old.fixed_points.is_empty() || new.fixed_points.is_empty() {
        return;
    }
    // Reeling can add or remove a link between ticks. Pair links from the
    // anchor and collapse any unmatched tail onto the worm, not the next bend.
    let count = old.fixed_points.len().max(new.fixed_points.len());
    let last = *new.fixed_points.last().unwrap();
    new.fixed_points.resize(count, last);
    new.points.resize(count, (last.0 >> 16, last.1 >> 16));
    for (i, (b, pixel)) in new.fixed_points.iter_mut().zip(&mut new.points).enumerate() {
        let a = old.fixed_points[i.min(old.fixed_points.len() - 1)];
        *b = point(a, *b, t);
        *pixel = (b.0 >> 16, b.1 >> 16);
    }
    new.tip_sprite_orientation_phase = phase(
        old.tip_sprite_orientation_phase,
        new.tip_sprite_orientation_phase,
        t,
    );
}

impl MotionSample {
    pub fn capture(scene: &Scene<'_>) -> Self {
        let mut sample = Self {
            frame: scene.frame,
            active: None,
            aim: None,
            poses: Vec::new(),
            slots: Vec::new(),
        };
        sample.refresh(scene);
        sample
    }

    pub fn refresh(&mut self, scene: &Scene<'_>) {
        self.frame = scene.frame;
        self.active = scene.hud.worm_in_control;
        self.aim = scene.aim;
        self.slots.clear();
        for (i, o) in scene.objects.iter().enumerate() {
            self.store_pose(i, o);
        }
        self.poses.truncate(scene.objects.len());
    }

    /// Capture just the fields used for interpolation. Object projection is
    /// shared with Scene, but HUD, teams, placement checks and sorting are skipped.
    pub fn capture_world(world: &ow_sim::RoundWorld) -> Self {
        let mut sample = Self {
            frame: 0,
            active: None,
            aim: None,
            poses: Vec::new(),
            slots: Vec::new(),
        };
        sample.refresh_world(world);
        sample
    }

    pub fn refresh_world(&mut self, world: &ow_sim::RoundWorld) {
        let state = world.state();
        let active = super::worm_in_control(world);
        self.frame = world.frame().0;
        self.active = active.map(|(id, _)| id);
        self.aim = active.and_then(|(_, w)| {
            super::worm::project_weapon_aim(state, w, super::selected_weapon(state, active))
        });
        self.slots.clear();
        let mut i = 0;
        for (id, task) in world.tasks().iter() {
            if let Some(obj) = super::object::project(state, id, task, self.active == Some(id)) {
                self.store_pose(i, &obj);
                i += 1;
            }
        }
        self.poses.truncate(i);
    }

    fn store_pose(&mut self, i: usize, o: &super::VisualObject<'_>) {
        let slot = o.id.slot_index();
        if slot >= self.slots.len() {
            self.slots.resize(slot + 1, usize::MAX);
        }
        self.slots[slot] = i;
        let rope = o.rope.as_ref().map(|r| {
            let mut fixed_points = self
                .poses
                .get_mut(i)
                .and_then(|p| p.rope.take())
                .map(|r| r.fixed_points)
                .unwrap_or_default();
            fixed_points.clone_from(&r.fixed_points);
            PreviousRope {
                attached: r.attached,
                fixed_points,
                tip_sprite_orientation_phase: r.tip_sprite_orientation_phase,
            }
        });
        let pose = RenderObjectPose {
            id: o.id,
            kind: o.kind,
            at: o.position,
            sprite: o.sprite,
            arrow: o.turn_arrow,
            bubble: o.thought_bubble_overlay,
            icon: o.icon,
            icon_facing: o.icon_facing,
            label_scale: o.label_scale,
            rope,
        };
        if i == self.poses.len() {
            self.poses.push(pose);
        } else {
            self.poses[i] = pose;
        }
    }

    /// Apply to a newly projected scene. Q16 t=0 shows previous positions,
    /// t=65536 keeps the exact current tick. Discrete events stay current.
    pub fn apply(&self, scene: &mut Scene<'_>, t: u32) -> bool {
        if t >= ONE || scene.frame != self.frame.wrapping_add(1) {
            return false;
        }
        scene.lag = ONE - t;
        for obj in &mut scene.objects {
            let Some(old) = self
                .slots
                .get(obj.id.slot_index())
                .and_then(|&i| self.poses.get(i))
            else {
                continue;
            };
            if old.id != obj.id || obj.kind != old.kind || !nearby(old.at, obj.position) {
                continue;
            }
            if let Some((id, size)) = &mut obj.icon {
                let start = old
                    .icon
                    .filter(|(prev, _)| prev == id)
                    .map_or(0, |(_, q)| q);
                *size = mix(start, *size, t);
            }
            obj.icon_facing = mix(old.icon_facing, obj.icon_facing, t);
            if obj.active
                && self.active == Some(obj.id)
                && obj.label_scale > 0
                && old.label_scale > 0
            {
                obj.label_scale = mix(old.label_scale, obj.label_scale, t);
            }
            let at = obj.position;
            obj.position = point(old.at, at, t);
            let shift = |p: Point| (p.0 + obj.position.0 - at.0, p.1 + obj.position.1 - at.1);
            if let Some(s) = &mut obj.sprite {
                // Walk and blowtorch frames contain horizontal travel. Their X
                // origin advances a whole stride when the animation wraps, so
                // the origin and phase must come from the same tick (including
                // reverse walking). Terrain height still follows the body.
                if obj.kind == VisualObjectKind::Worm
                    && matches!(s.sprite_code & 0xffff, 137 | 140..=142)
                {
                    s.position.1 = shift(s.position).1;
                } else if let Some(prev) = old.sprite.filter(|p| {
                    (p.sprite_code == s.sprite_code || obj.kind == VisualObjectKind::Mine)
                        && p.underwater == s.underwater
                        && p.slope == s.slope
                        && nearby(p.position, s.position)
                }) {
                    s.position = point(prev.position, s.position, t);
                    if prev.phase.abs_diff(s.phase) < ONE / 2 {
                        // Cyclic poses can store an unbounded or signed phase.
                        // Retain that domain for sprites which clamp the phase.
                        s.phase = mix(prev.phase, s.phase, t);
                    } else if (0..ONE as i32).contains(&prev.phase)
                        && (0..ONE as i32).contains(&s.phase)
                    {
                        s.phase = phase(prev.phase, s.phase, t);
                    }
                } else {
                    s.position = shift(s.position);
                }
            }
            if let (Some((origin, start)), Some((pos, progress))) =
                (old.bubble, &mut obj.thought_bubble_overlay)
                && nearby(origin, *pos)
            {
                *pos = point(origin, *pos, t);
                *progress = mix(start, *progress, t);
            }
            if let (Some(a), Some(b)) = (old.arrow, &mut obj.turn_arrow) {
                *b = point(a, *b, t);
            }
            if let (Some(a), Some(b)) = (&old.rope, &mut obj.rope) {
                rope(a, b, t);
                if Some(obj.id) == scene.hud.worm_in_control {
                    scene.rope = Some(b.clone());
                }
            }
        }
        if self.active == scene.hud.worm_in_control
            && scene.placement.is_none()
            && let (Some(a), Some(b)) = (self.aim, &mut scene.aim)
            && a.mode == b.mode
            && a.laser == b.laser
            && nearby(a.origin, b.origin)
            && nearby(a.target, b.target)
        {
            b.origin = point(a.origin, b.origin, t);
            b.target = point(a.target, b.target, t);
            if let (Some(a), Some(p)) = (a.pointer, &mut b.pointer) {
                *p = point(a, *p, t);
            }
            b.charge = mix(a.charge, b.charge, t);
            b.phase = phase(a.phase, b.phase, t);
            if let (Some(prev), Some(now)) = (a.ray, &mut b.ray) {
                for i in 0..2 {
                    now[i] = point(prev[i], now[i], t);
                }
            }
        }
        true
    }
}

/// Checkpointed animation state. A task may outlive its last nonzero
/// velocity or change its animation while staying at the same position.
#[derive(Clone)]
pub struct DisplayHistory {
    particles: super::ParticleField,
    angles: Vec<Option<(TaskId, i32, i32)>>,
}

impl DisplayHistory {
    pub fn new(seed: u32, frame: u32) -> Self {
        Self {
            particles: super::ParticleField::new(seed, frame),
            angles: Vec::new(),
        }
    }

    pub fn update(&mut self, world: &ow_sim::RoundWorld, events: &[super::VisualEffect]) {
        use ow_sim::{
            objects::{CrateKind, Object},
            tasks::TaskData,
            weapons::ProjectileBehaviour,
        };
        self.particles.update(world, events);
        for (id, task) in world.tasks().iter() {
            let TaskData::Object(object) = task else {
                continue;
            };
            let index = id.slot_index();
            let last = self
                .angles
                .get(index)
                .copied()
                .flatten()
                .filter(|r| r.0 == id);
            let heading = |vx: ow_types::Fix16, vy: ow_types::Fix16| {
                if vx.raw() == 0 && vy.raw() == 0 {
                    last.map_or(0, |r| r.2)
                } else {
                    i32::from(ow_sim::physics::screen_heading(vx, vy).0)
                }
            };
            let next = match object {
                Object::SupplyCrate(k) => {
                    let state = k.entity.object_state_code;
                    let period = match state {
                        101 | 102 => 50,
                        104 if k.contents.kind == CrateKind::DonorCard => 100,
                        104 => 25,
                        _ => 0,
                    };
                    if period == 0 {
                        None
                    } else {
                        let phase = last
                            .filter(|r| r.1 == state)
                            .map_or(0, |r| (r.2 + 65536 / period) & 65535);
                        Some((id, state, phase))
                    }
                }
                Object::Flamelet(f) if f.blast_scatter_active => {
                    Some((id, 0, heading(f.velocity_x, f.velocity_y)))
                }
                Object::Projectile(p) => {
                    let data = p.shot();
                    let spin = if p.homing_guidance_active {
                        data.guided_spin()
                    } else {
                        data.spin()
                    };
                    if spin == 2
                        && !matches!(
                            data.behaviour(),
                            ProjectileBehaviour::Digging | ProjectileBehaviour::Walking
                        )
                    {
                        Some((id, 0, heading(p.entity.velocity_x, p.entity.velocity_y)))
                    } else {
                        None
                    }
                }
                _ => continue,
            };
            if index >= self.angles.len() {
                self.angles.resize(index + 1, None);
            }
            self.angles[index] = next;
        }
    }

    fn orient(&self, id: TaskId, pose: &mut Option<SpritePose>, kind: VisualObjectKind) {
        if let Some((key, _, phase)) = self.angles.get(id.slot_index()).copied().flatten()
            && key == id
            && let Some(s) = pose
            && !(kind == VisualObjectKind::Projectile && s.underwater)
        {
            s.phase = phase;
        }
    }
    pub fn prepare(&self, scene: &mut Scene<'_>) {
        scene.particles.clone_from(&self.particles);
        for o in &mut scene.objects {
            self.orient(o.id, &mut o.sprite, o.kind);
        }
    }
    pub fn prepare_previous(&self, sample: &mut MotionSample) {
        for o in &mut sample.poses {
            self.orient(o.id, &mut o.sprite, o.kind);
        }
    }
}
