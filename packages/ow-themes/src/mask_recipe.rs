// SPDX-License-Identifier: 0BSD
//! Data-driven mask terrain, object shapes, cues and overlays.
use crate::{
    Canvas, GraphicsPack, TextHud, UiPack, Viewport,
    mask_terrain::{Land, MaskColours},
    raster::SpriteCanvas,
    shape_objects as objects,
    worm_path::WormPath,
};
use ow_scene::{EffectKind, Scene, TeamView, VisualEffect, VisualObject, VisualObjectKind};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Ropes,
    Shapes,
    Cues,
    Placement,
    Aim,
    Targets,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskRecipe {
    version: u32,
    id: String,
    name: String,
    hud: Option<crate::text_hud::TextStyle>,
    background: bool,
    world: Vec<Stage>,
    colours: MaskColours,
    shapes: Shapes,
    worm_path: Option<WormPath>,
    effects: Effects,
}

pub struct PreparedMask {
    recipe: MaskRecipe,
    land: Land,
    ui: Option<TextHud>,
    palette: crate::canvas::Cached,
}

impl MaskRecipe {
    pub(crate) fn from_toml(text: &str) -> Result<Self, Box<dyn std::error::Error>> {
        if text.len() > crate::external::MAX_MANIFEST_BYTES {
            return Err("Graphics manifest too large".into());
        }
        toml::from_str::<Self>(text)?.checked()
    }

    pub(crate) fn from_table(table: toml::Table) -> Result<Self, Box<dyn std::error::Error>> {
        toml::Value::Table(table).try_into::<Self>()?.checked()
    }

    fn checked(self) -> Result<Self, Box<dyn std::error::Error>> {
        let recipe = self;

        if recipe.version != 2
            || !(1..=48).contains(&recipe.id.len())
            || !recipe
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || !(1..=80).contains(&recipe.name.trim().len())
            || recipe.world.is_empty()
            || recipe.world.len() > 12
            || !recipe.shapes.valid()
            || !recipe.effects.valid()
            || recipe.hud.is_some_and(|style| !style.valid())
        {
            return Err("invalid scene recipe".into());
        }
        if let Some(path) = &recipe.worm_path {
            path.validate()?;
        }
        Ok(recipe)
    }

    pub fn prepare(self) -> PreparedMask {
        let land = Land::new(self.colours, self.background);
        let ui = self
            .hud
            .map(|style| TextHud::styled(style, self.shapes.clone()));
        PreparedMask {
            recipe: self,
            land,
            ui,
            palette: Default::default(),
        }
    }
}

impl PreparedMask {
    pub fn from_toml(text: &str) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(MaskRecipe::from_toml(text)?.prepare())
    }
    pub fn background(&self) -> bool {
        self.land.background
    }

    fn world(&self, mut c: SpriteCanvas<'_>, s: &Scene<'_>, v: Viewport) {
        for stage in &self.recipe.world {
            match stage {
                Stage::Ropes => {
                    for o in &s.objects {
                        if let Some(r) = &o.rope {
                            objects::rope(&mut c, v, r)
                        }
                    }
                }
                Stage::Shapes => {
                    for (index, objects) in s.body_layers().into_iter().enumerate() {
                        if index == 1
                            && v.hud_percent == 0
                            && let Some(ui) = &self.ui
                        {
                            ui.world_labels(&mut c, s, v);
                        }
                        for o in objects {
                            self.recipe.shapes.draw(
                                &mut c,
                                v,
                                o,
                                &s.teams,
                                self.recipe.worm_path.as_ref(),
                            );
                            if let Some(((wx, wy), phase)) = o.thought_bubble_overlay {
                                let (x, y) = v.screen(wx, wy);
                                let r = 2 + ((phase.clamp(0, 65536) * 4) >> 16);
                                for (dx, dy, size) in
                                    [(-6, 9, 1), (-4, 6, 2), (-3, 0, r), (3, 0, r), (0, -2, r)]
                                {
                                    c.disc(
                                        x + dx,
                                        y + dy,
                                        size,
                                        size,
                                        self.recipe.shapes.colour(o, &s.teams),
                                    );
                                }
                            }
                            if o.invisible {
                                let (x, y) = v.screen(o.position.0, o.position.1);
                                c.tint([x - 7, y - 7, 15, 14], 0x72e7ea, 96);
                            }
                        }
                    }
                }
                Stage::Cues => {
                    self.recipe.effects.draw_particles(&mut c, v, s);
                    for e in &s.effects {
                        self.recipe.effects.draw(&mut c, v, s.frame, e)
                    }
                }
                Stage::Placement => {
                    if let Some(p) = &s.placement {
                        objects::placement(&mut c, v, p)
                    }
                }
                Stage::Aim => {
                    if let Some(a) = &s.aim
                        && !s.hud.laser
                    {
                        objects::aim(&mut c, v, a)
                    }
                }
                Stage::Targets => {
                    for t in &s.teams {
                        if t.worms_alive > 0
                            && let Some(p) = t.target
                        {
                            objects::target(&mut c, v, p, self.recipe.shapes.team_colour(t.colour))
                        }
                    }
                }
            }
        }
        crate::match_hud::atmosphere(&mut c, s);
    }
}

impl GraphicsPack for PreparedMask {
    fn hud_size(&self, view: Viewport) -> (usize, usize) {
        view.scaled_hud()
    }
    fn hud_feedback(&self) -> crate::HudFeedback {
        self.ui
            .as_ref()
            .map_or_else(Default::default, |ui| ui.hud_feedback())
    }
    fn weapon_at(&self, x: i32, y: i32) -> Option<i32> {
        self.ui.as_ref()?.weapon_at(x, y)
    }
    fn name(&self) -> &str {
        &self.recipe.name
    }
    fn set_background(&mut self, yes: bool) {
        self.land.background = yes;
    }
    fn reset(&mut self) {
        if let Some(ui) = &mut self.ui {
            ui.reset();
        }
    }
    fn draw(&mut self, scene: &Scene<'_>, view: Viewport, pixels: &mut [u32]) {
        let Some(n) = view
            .width
            .checked_mul(view.height)
            .filter(|n| *n > 0 && *n <= i32::MAX as usize && *n <= pixels.len())
        else {
            return;
        };
        let pixels = &mut pixels[..n];
        let mut canvas = SpriteCanvas::new(view.width as i32, view.height as i32, pixels);
        self.land.draw(&mut canvas, scene, view);
        self.world(canvas, scene, view);
        if view.hud
            && let Some(ui) = &mut self.ui
        {
            ui.draw_hud(scene, view, pixels);
        }
        crate::match_hud::transition(
            &mut SpriteCanvas::new(view.width as i32, view.height as i32, &mut pixels[..n]),
            scene,
        );
    }
    fn record(&mut self, scene: &Scene<'_>, view: Viewport, canvas: &mut Canvas) {
        canvas.land_with_colours(
            scene,
            view,
            self.land.background && scene.display.sky_visible(),
            self.land.colours,
            &self.palette,
        );
        self.world(SpriteCanvas::recording(view, canvas), scene, view);
        canvas.finish_world();
        if view.hud
            && let Some(ui) = &mut self.ui
        {
            ui.record_hud(scene, view, canvas);
        }
        crate::match_hud::transition(&mut SpriteCanvas::recording(view, canvas), scene);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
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
impl From<VisualObjectKind> for Kind {
    fn from(kind: VisualObjectKind) -> Self {
        match kind {
            VisualObjectKind::Worm => Self::Worm,
            VisualObjectKind::BackgroundCloud => Self::BackgroundCloud,
            VisualObjectKind::Mine => Self::Mine,
            VisualObjectKind::OilDrum => Self::OilDrum,
            VisualObjectKind::SupplyCrate => Self::SupplyCrate,
            VisualObjectKind::PoisonGasCloud => Self::PoisonGasCloud,
            VisualObjectKind::Flamelet => Self::Flamelet,
            VisualObjectKind::GasCanister => Self::GasCanister,
            VisualObjectKind::AirStrikeRun => Self::AirStrikeRun,
            VisualObjectKind::Arrow => Self::Arrow,
            VisualObjectKind::DragonBall => Self::DragonBall,
            VisualObjectKind::Projectile => Self::Projectile,
            VisualObjectKind::Gravestone => Self::Gravestone,
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Shapes {
    default_colour: u32,
    default_radius: i32,
    team_colours: [u32; 6],
    unknown_team: u32,
    #[serde(default)]
    bindings: BTreeMap<Kind, Shape>,
}
#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Shape {
    hidden: bool,
    colour: Option<u32>,
    active_colour: Option<u32>,
    team_colour: bool,
    mark_active: Option<u32>,
    radius: Option<i32>,
    #[serde(deserialize_with = "phase_colours")]
    phase: BTreeMap<i32, u32>,
}
fn phase_colours<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<i32, u32>, D::Error> {
    use serde::de::Error;
    BTreeMap::<String, u32>::deserialize(input)?
        .into_iter()
        .map(|(key, value)| {
            let phase = key.parse().map_err(D::Error::custom)?;
            Ok((phase, value))
        })
        .collect()
}
impl Shapes {
    pub(crate) fn valid(&self) -> bool {
        (1..=32).contains(&self.default_radius)
            && self
                .bindings
                .values()
                .all(|r| r.radius.is_none_or(|x| (1..=32).contains(&x)))
    }
    pub(crate) fn team_colour(&self, colour: u8) -> u32 {
        self.team_colours
            .get(usize::from(colour))
            .copied()
            .unwrap_or(self.unknown_team)
    }

    pub(crate) fn colour(&self, o: &VisualObject<'_>, teams: &[TeamView<'_>]) -> u32 {
        self.colour_with_binding(o, teams, self.bindings.get(&o.kind.into()))
    }

    fn colour_with_binding(
        &self,
        o: &VisualObject<'_>,
        teams: &[TeamView<'_>],
        binding: Option<&Shape>,
    ) -> u32 {
        let mut ink = self.default_colour;
        if let Some(r) = binding {
            ink = r.colour.unwrap_or(ink);
            if let Some(colour) = r.active_colour.filter(|_| o.active) {
                ink = colour;
            }
            if let Some(colour) = r.phase.get(&o.phase) {
                ink = *colour;
            }
            if r.team_colour
                && let Some(team) = o.team.and_then(|id| teams.iter().find(|t| t.id == id))
            {
                ink = self.team_colour(team.colour);
            }
        }
        ink
    }

    fn draw(
        &self,
        c: &mut SpriteCanvas<'_>,
        v: Viewport,
        o: &VisualObject<'_>,
        teams: &[TeamView<'_>],
        path: Option<&WormPath>,
    ) {
        let binding = self.bindings.get(&o.kind.into());
        if binding.is_some_and(|r| r.hidden) {
            return;
        }
        let ink = self.colour_with_binding(o, teams, binding);
        let (x, y) = v.screen(o.position.0, o.position.1);
        let replaced = crate::contours::draw(c, v, o, (x, y), ink);

        if !replaced && let Some(path) = path.filter(|_| o.kind == VisualObjectKind::Worm) {
            path.draw(c, v, o, (x, y), ink);
        } else if !replaced && let Some(mask) = o.hitbox {
            objects::paint_mask(c, v, mask, ink, false);
        } else if !replaced {
            let size = binding
                .and_then(|r| r.radius)
                .unwrap_or(self.default_radius);
            let d = (size * v.zoom_256 / 256).clamp(1, 32);
            c.rect(x - d, y - d, 2 * d + 1, 2 * d + 1, ink);
        }
        if v.hud
            && o.active
            && let Some(colour) = binding.and_then(|r| r.mark_active)
        {
            let top = o.hitbox.map_or(y, |b| v.screen(b.left, b.top).1);
            c.line((x - 3, top - 7), (x, top - 4), colour);
            c.line((x + 3, top - 7), (x, top - 4), colour);
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Effects {
    explosion: Ring,
    particles: Option<ParticleInks>,
    impact: Streak,
    strike: Streak,
    land_arrow: Streak,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct ParticleInks {
    smoke: u32,
    ember: u32,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ring {
    ticks: u32,
    ink: u32,
    max_size: i32,
    max_radius: i32,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Streak {
    ticks: u32,
    ink: u32,
    length: i32,
    head: Option<i32>,
}
impl Effects {
    fn draw_particles(&self, c: &mut SpriteCanvas<'_>, view: Viewport, scene: &Scene<'_>) {
        let Some(inks) = self.particles else { return };
        for (kind, (x, y), phase) in scene.particles.sample(scene.lag) {
            let (ink, size) = match kind {
                ow_scene::ParticleKind::Smoke(_) => (inks.smoke, 1 + ((65536 - phase) >> 15)),
                ow_scene::ParticleKind::Ember { .. } => (inks.ember, 2),
            };
            let (cx, cy) = view.screen(x, y);
            let radius = (size * view.zoom_256 / 256).clamp(1, 8);
            c.disc(cx, cy, radius, radius, ink);
        }
    }

    pub(crate) fn valid(&self) -> bool {
        let r = &self.explosion;
        self.particles
            .is_none_or(|p| p.smoke <= 0xffffff && p.ember <= 0xffffff)
            && (1..=200).contains(&r.ticks)
            && (1..=4096).contains(&r.max_size)
            && (1..=4096).contains(&r.max_radius)
            && [&self.impact, &self.strike, &self.land_arrow]
                .iter()
                .all(|s| {
                    (1..=200).contains(&s.ticks)
                        && (1..=128).contains(&s.length)
                        && s.head.is_none_or(|h| (1..=128).contains(&h))
                })
    }
    pub(crate) fn draw(
        &self,
        c: &mut SpriteCanvas<'_>,
        v: Viewport,
        frame: u32,
        cue: &VisualEffect,
    ) {
        let Some(age) = frame.checked_sub(cue.frame) else {
            return;
        };
        let (x, y) = v.screen(cue.position.0, cue.position.1);
        if cue.kind == EffectKind::Explosion {
            let Ring {
                ticks,
                ink,
                max_size,
                max_radius,
            } = self.explosion;
            if age < ticks {
                let size = cue.size.clamp(1, max_size);
                let radius = (i64::from(size) * i64::from(v.zoom_256) * i64::from(age + 1)
                    / (i64::from(ticks) * 256))
                    .clamp(1, i64::from(max_radius)) as i32;
                c.ring(x, y, radius, ink, (ticks - age) * 256 / ticks);
            }
            return;
        }
        let paint = match cue.kind {
            EffectKind::Impact => &self.impact,
            EffectKind::Strike => &self.strike,
            EffectKind::LandArrow => &self.land_arrow,
            _ => return,
        };
        let Streak {
            ticks,
            ink,
            length: d,
            head,
        } = *paint;
        if age >= ticks {
            return;
        }
        if let Some(h) = head {
            let sign = if cue.seed & 1 == 0 { 1 } else { -1 };
            let tip = x + sign * d;
            c.line((x - sign * d, y), (tip, y), ink);
            c.line((tip - sign * h, y - h), (tip, y), ink);
            c.line((tip - sign * h, y + h), (tip, y), ink);
        } else {
            c.line((x - d, y - d), (x + d, y + d), ink);
            c.line((x - d, y + d), (x + d, y - d), ink);
        }
    }
}
