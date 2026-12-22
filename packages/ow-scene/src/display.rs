// SPDX-License-Identifier: 0BSD
//! Match information policy. No pack-specific sizes, sprites or colours.
use super::*;
use alloc::{
    format,
    string::{String, ToString},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayMode {
    #[default]
    Replay,
    Play,
    Review {
        remaining: u32,
        elapsed: u32,
    },
}

/// Short presentation-only transition after restoring the local checkpoint.
#[derive(Clone, Copy, Debug)]
pub struct ReviewExit {
    pub age: u32,
    pub remaining: u32,
    pub elapsed: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct DisplayOptions {
    pub mode: DisplayMode,
    pub extra: bool,
    /// None means shared hot-seat control. A network client supplies its alliance.
    pub alliance: Option<u8>,
    pub round_clock: bool,
    pub review_exit: Option<ReviewExit>,
    pub detail: u8,
}
impl DisplayOptions {
    pub fn sky_visible(self) -> bool {
        self.detail >= 2
    }
    pub fn banded_sky(self) -> bool {
        self.detail == 2
    }
    pub fn distant_scenery(self) -> bool {
        self.detail >= 5
    }
    pub fn airborne_debris(self) -> bool {
        self.detail >= 4
    }
}
impl Default for DisplayOptions {
    fn default() -> Self {
        Self {
            mode: DisplayMode::Replay,
            extra: true,
            alliance: None,
            round_clock: true,
            review_exit: None,
            detail: 5,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Board {
    pub text: String,
    pub ink: ChatColour,
    pub opacity: i32,
}
/// World position and emphasis shared by all graphics packs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuseLabel {
    pub center: (i32, i32),
    pub warning: bool,
    pub highlight: bool,
}

pub fn seconds(ms: i32, precise: bool, up: bool) -> String {
    let ms = ms.max(0) as u32;
    if precise {
        format!("{}.{:02}", ms / 1000, ms / 10 % 100)
    } else if up {
        (ms / 1000).to_string()
    } else {
        ms.div_ceil(1000).to_string()
    }
}
pub fn clock(ms: i32, precise: bool) -> String {
    let ms = ms.max(0) as u32;
    let s = if precise {
        ms / 1000
    } else {
        ms.div_ceil(1000)
    };
    let mut time = format!("{:02}:{:02}", s / 60, s % 60);
    if precise {
        time.push_str(&format!(".{:02}", ms / 10 % 100));
    }
    time
}
impl Scene<'_> {
    pub fn reviewing(&self) -> bool {
        matches!(self.display.mode, DisplayMode::Review { .. })
    }
    pub fn can_inspect(&self, t: &TeamView<'_>) -> bool {
        self.display.mode == DisplayMode::Replay
            || self
                .display
                .alliance
                .or_else(|| self.teams.iter().find(|t| t.active).map(|t| t.alliance))
                .is_none_or(|a| t.alliance == a)
    }
    /// Replay of a shot within local play has a separate time remaining display.
    pub fn review_clock(&self) -> Option<String> {
        let remaining = match self.display.mode {
            DisplayMode::Review { remaining, .. } => remaining,
            DisplayMode::Play => {
                let ReviewExit { age, remaining, .. } = self.display.review_exit?;
                if age >= 2 {
                    return None;
                }
                remaining
            }
            DisplayMode::Replay => return None,
        };
        let minutes = remaining / 3000;
        let seconds = remaining / 50 % 60;
        let fraction = remaining % 50 * 2;
        let prefix = match minutes {
            0 if seconds < 10 => format!("--;-{seconds}"),
            0 => format!("--;{seconds}"),
            1..=9 => format!("-{minutes}:{seconds:02}"),
            _ => format!("{minutes}:{seconds:02}"),
        };
        Some(format!("{prefix}.{fraction:02}"))
    }

    /// Vertical displacement in logical pixels, independent of the pack's gauge size.
    pub fn wind_drop(&self) -> i32 {
        let age = match self.display.mode {
            DisplayMode::Review { elapsed, .. } => elapsed.min(34),
            DisplayMode::Play => self
                .display
                .review_exit
                .map_or(0, |exit| exit.elapsed.min(34).saturating_sub(exit.age)),
            DisplayMode::Replay => 0,
        };
        (age * 96 / 100) as i32
    }

    pub fn speed_label(&self) -> Option<String> {
        let speed = self.hud.speed;
        if speed == 65536 {
            return None;
        }
        let places = if self.extra_info { 5 } else { 3 };
        let scale = 10u64.pow(places);
        let value = (u64::from(speed.unsigned_abs()) * scale + 32768) / 65536;
        let sign = if speed < 0 { "-" } else { "" };
        Some(format!(
            "{sign}{}.{:0width$}\u{d7}",
            value / scale,
            value % scale,
            width = places as usize
        ))
    }

    pub fn elapsed_clock(&self) -> String {
        let cs = u64::from(self.frame) * 2;
        let s = cs / 100;
        let mut time = format!("{:02}:{:02}", s / 3600, s / 60 % 60);
        if self.extra_info {
            time.push_str(&format!(":{:02}.{:02}", s % 60, cs % 100));
        }
        time
    }
    pub fn apply_display(&mut self, world: &RoundWorld, options: DisplayOptions) {
        self.display = options;
        self.effects.retain(|fx| match fx.kind {
            EffectKind::Dust | EffectKind::Debris => options.detail >= 5,
            EffectKind::Bubble | EffectKind::Rain => options.detail >= 4,
            EffectKind::Casing => options.detail >= 3,
            // Primary impact cues also drive the flash and explosion lettering.
            EffectKind::Smoke => fx.blast_damage_class.is_some() || options.detail >= 2,
            _ => true,
        });
        self.extra_info = options.mode == DisplayMode::Replay && options.extra;
        // The extra retreat readout is a recording aid. Until retreat starts
        // normally, keep the game's smoothed turn clock in local play.
        if !self.extra_info && self.hud.display_retreat && !self.hud.retreating {
            self.hud.display_retreat = false;
            (self.hud.display_turn_millis, self.hud.turn_counts_up) =
                turn_readout(world.state(), false);
        }
        let spy = self.teams.iter().any(|t| {
            self.can_inspect(t) && t.utilities & 32 != 0 && (t.active || options.alliance.is_some())
        });
        let reveal = self.extra_info || (options.mode != DisplayMode::Replay && spy);
        self.crate_contents_visible = reveal;
        if reveal {
            self.reveal_crate_contents(world);
        }
        // In local hot-seat play the current alliance owns the screen.
        let observer = options
            .alliance
            .or_else(|| self.teams.iter().find(|t| t.active).map(|t| t.alliance));
        let mut hidden = 0u32;
        for team in &mut self.teams {
            if options.mode != DisplayMode::Replay && observer.is_some_and(|a| a != team.alliance) {
                team.target = None;
                if team.utilities & 8 != 0 {
                    hidden |= 1 << team.id;
                }
            }
        }
        let private = self.teams.iter().any(|t| t.active && !self.can_inspect(t));
        if private {
            self.hud.weapon = None;
            self.hud.ammo = None;
            self.hud.display_weapon_label = None;
            self.hud.utilities = 0;
            self.hud.strip = (0, 0);
            self.aim = None;
            self.placement = None;
            if hidden != 0 {
                self.rope = None;
            }
        }
        self.hud.laser &= self.hud.utilities & 4 != 0;
        self.objects.retain_mut(|o| {
            if o.kind == VisualObjectKind::BackgroundCloud && options.detail < 3 {
                return false;
            }
            if o.kind == VisualObjectKind::Worm {
                if let Some(t) = self.teams.iter().find(|t| Some(t.id) == o.team) {
                    if hidden & (1 << t.id) != 0 {
                        return false;
                    }
                    o.invisible = t.utilities & 8 != 0;
                }
                if private || self.hud.ending || self.hud.retreating && o.active {
                    o.icon = None;
                    o.fuel = None;
                }
                if o.active
                    && (o.icon.is_some()
                        || o.fuel.is_some()
                        || o.rope.is_some()
                        || o.state.is_some_and(|s| {
                            matches!(
                                WormState::from_code(s),
                                WormState::Walking
                                    | WormState::JetPack
                                    | WormState::Bungee
                                    | WormState::Parachute
                                    | WormState::NinjaRope
                            )
                        }))
                {
                    o.label_scale = 0;
                }
                if o.submerged {
                    o.label_scale = 0;
                    o.icon = None;
                    o.fuel = None;
                    o.turn_arrow = None;
                }
            }
            if o.kind == VisualObjectKind::SupplyCrate && (!reveal || o.phase == 0) {
                o.weapon = None;
                o.super_weapon_crate = false;
            }
            if o.kind == VisualObjectKind::Mine && !self.extra_info {
                o.phase = 0;
            }
            if o.kind == VisualObjectKind::Projectile {
                o.timer_millis =
                    o.projectile_timer(self.extra_info && self.worm_info != WormInfo::Hidden);
            } else if (o.submerged && o.kind != VisualObjectKind::Mine)
                || self.worm_info == WormInfo::Hidden
                || (!self.extra_info
                    && (o.kind == VisualObjectKind::Mine
                        || o.timer_millis.is_some_and(|ms| ms > o.countdown_window)))
            {
                o.timer_millis = None;
            }
            true
        });
        self.hud.transition = match options.mode {
            DisplayMode::Review { remaining, elapsed } => {
                8u32.saturating_sub(remaining.min(elapsed)) * 24
            }
            // A recording starts black and gains six percent per simulation tick.
            _ => (256 - (self.frame.min(17) * 256 * 6 / 100).min(256))
                .max((world.round_conclusion().fade().raw().clamp(0, 65536) as u32) >> 8),
        };
        self.board = world
            .state()
            .status_line()
            .and_then(|(w, name, q)| self.message(w, label_bytes(name), q));
    }
    pub fn object_caption(&self, o: &VisualObject<'_>) -> Option<String> {
        if o.kind == VisualObjectKind::Projectile {
            // Hiding names suppresses precision, but never the gameplay warning.
            let precise = self.extra_info && self.worm_info != WormInfo::Hidden;
            return o
                .projectile_timer(precise)
                .map(|ms| seconds(ms, precise, false));
        }
        if self.worm_info == WormInfo::Hidden || (o.submerged && o.kind != VisualObjectKind::Mine) {
            return None;
        }
        if o.kind == VisualObjectKind::Mine {
            if !self.extra_info {
                return None;
            }
            if o.phase != 0 {
                return Some(self.language.text("hud.dud").into());
            }
            let Some(ms) = o.timer_millis else {
                return Some("?".into());
            };
            if o.fixed_mine_fuse {
                return Some((ms / 1000).to_string());
            }
            return Some(seconds(ms.saturating_add(19) / 20 * 20, true, false));
        }
        if let Some(ms) = o.timer_millis {
            return Some(seconds(ms, self.extra_info, false));
        }
        if o.kind == VisualObjectKind::SupplyCrate {
            if o.phase == 0 && self.crate_contents_visible {
                return Some("???".into());
            }
            return o
                .weapon
                .and_then(|w| self.language.display_weapon_label(w))
                .map(String::from);
        }
        None
    }
    pub fn foreign_stock(&self) -> bool {
        self.stock_alliance
            .is_some_and(|shown| self.teams.iter().any(|t| t.active && t.alliance != shown))
    }

    /// The count has its own column. Infinite stock has no numeric readout.
    pub fn inventory_columns(&self, id: i32) -> (String, String) {
        let mut name = String::from(self.language.display_weapon_label(id).unwrap_or("?"));
        if let Some(&(_, wait)) = self.delays.iter().find(|&&(w, _)| w == id)
            && wait > 0
        {
            name = self.language.message(
                "hud.inventory_delayed",
                &[("weapon", &name), ("wait", &wait.to_string())],
            );
        }
        let count = self
            .inventory
            .iter()
            .find(|&&(w, _)| w == id)
            .map(|&(_, count)| count)
            .or_else(|| {
                self.delayed_counts
                    .iter()
                    .find(|&&(w, _)| w == id)
                    .map(|&(_, n)| n)
            })
            .filter(|&n| n > 0)
            .map(|n| {
                self.language
                    .message("hud.inventory_count", &[("count", &n.to_string())])
            })
            .unwrap_or_default();
        (name, count)
    }

    pub fn inventory_label(&self, id: i32) -> String {
        let (name, count) = self.inventory_columns(id);
        if count.is_empty() {
            name
        } else {
            format!("{name}  {count}")
        }
    }
    fn weapon_count(&self, name: &str, count: i32) -> String {
        if count < 0 {
            return self.language.message(
                "hud.weapon_unlimited",
                &[
                    ("weapon", name),
                    ("count", self.language.text("hud.unlimited")),
                ],
            );
        }
        let n = count.to_string();
        self.language
            .message("hud.weapon_count", &[("weapon", name), ("count", &n)])
    }
    fn message(&self, w: &[i32; 14], name: &[u8], opacity: i32) -> Option<Board> {
        let team = self.teams.iter().find(|t| i32::from(t.id) == w[0]);
        if w[1] != 0 && team.is_some_and(|t| !self.can_inspect(t)) {
            return None;
        }
        let ink = match w[4].unsigned_abs() {
            17..=22 => ChatColour::Team((w[4].unsigned_abs() - 17) as u8),
            _ => ChatColour::Plain,
        };
        let lang = self.language;
        let text = match w[5] {
            4 | 5 => {
                let weapon = lang.display_weapon_label(w[6])?;
                let mut line = if w[5] == 4 && w[8] <= 0 {
                    String::from(weapon)
                } else {
                    self.weapon_count(weapon, w[8])
                };
                if w[5] == 5 {
                    line = if w[10] == 0 {
                        String::from(weapon)
                    } else {
                        lang.message("hud.collected", &[("item", &line)])
                    };
                } else {
                    if w[10] & 1 != 0 {
                        line.push_str(
                            &lang.message("hud.fuse_setting", &[("seconds", &w[11].to_string())]),
                        );
                    }
                    if w[10] & 2 != 0 {
                        line.push_str(", ");
                        line.push_str(lang.text(if w[12] == 0 {
                            "hud.min_bounce"
                        } else {
                            "hud.max_bounce"
                        }));
                    }
                    if w[10] & 4 != 0 {
                        line.push_str(
                            &lang.message("hud.herd_setting", &[("count", &w[13].to_string())]),
                        );
                    }
                }
                line
            }
            3 => lang.message("hud.health_gain", &[("count", &w[8].to_string())]),
            1692 => {
                let mut line =
                    lang.message("hud.available", &[("name", &decode_label_bytes(name))]);
                for id in &w[7..] {
                    if *id > 0
                        && let Some(label) = lang.display_weapon_label(*id)
                    {
                        line.push_str("  ");
                        line.push_str(label);
                    }
                }
                line
            }
            1700..=1713 => lang.message(
                "hud.kills",
                &[
                    ("name", &decode_label_bytes(name)),
                    ("count", &(w[5] - 1699).to_string()),
                ],
            ),
            id => {
                let key = match id {
                    0 if w[4] != 23 => "ropes",
                    0 if w[7] == 1 => "quake",
                    0 if w[7] == 2 => "rain",
                    1691 => "crate",
                    1693 => "worm_move",
                    1694 => "winner",
                    1695 => "death",
                    1696 => "out",
                    1697 => "draw",
                    1698 => "drowned",
                    1699 => "sudden_death",
                    1714 => "ending",
                    1715..=1717 => "shots",
                    1719 => "left",
                    1736 => "donor",
                    1738 => "radiation",
                    1739 => "scales",
                    1740 => "homerun",
                    1741 => "utility_drop",
                    1742 => "health_drop",
                    1743 => "poison",
                    _ => return None,
                };
                lang.message(
                    &format!("hud.{key}"),
                    &[
                        ("name", &decode_label_bytes(name)),
                        ("count", &w[6].to_string()),
                    ],
                )
            }
        };
        Some(Board {
            text: text.trim().into(),
            ink,
            opacity,
        })
    }
}

pub fn inventory_tab(w: i32, h: i32, x: i32, y: i32) -> Option<usize> {
    let dx = x.saturating_sub(w - 187);
    ((0..174).contains(&dx) && (h - 44..h - 25).contains(&y)).then_some((dx / 29) as usize)
}
impl Scene<'_> {
    pub fn tabs(&self) -> Vec<(u8, u8)> {
        let mut tabs = Vec::new();
        for t in &self.teams {
            if self.can_inspect(t) && !tabs.iter().any(|&(a, _)| a == t.alliance) {
                tabs.push((t.alliance, t.colour));
            }
        }
        tabs
    }
    pub fn ready_prompt(&self) -> Option<(ChatColour, String)> {
        if self.hud.hot_seat_remaining_ms <= 0 {
            return None;
        }
        let team = self.teams.iter().find(|t| t.active)?;
        let time = seconds(self.hud.hot_seat_remaining_ms, false, false);
        let ready = self.language.message(
            "hud.ready_time",
            &[("name", &decode_label_bytes(team.name)), ("seconds", &time)],
        );
        let ink = if self.blink() {
            ChatColour::Team(team.colour)
        } else {
            ChatColour::Plain
        };
        Some((ink, ready))
    }
    /// Objects are sorted back to front. Mine and crate captions belong
    /// above the hazards but behind the worms occupying the same pixels.
    pub fn body_layers(&self) -> [&[VisualObject<'_>]; 2] {
        let (back, front) = self
            .objects
            .split_at(self.objects.partition_point(|o| o.depth < 36));
        [back, front]
    }
    /// Draw fuses last so an overlapping name cannot obscure the countdown.
    pub fn label_order(&self) -> impl Iterator<Item = &VisualObject<'_>> {
        let objects = &self.objects;
        objects
            .iter()
            .filter(|o| o.kind != VisualObjectKind::Projectile)
            .chain(
                objects
                    .iter()
                    .filter(|o| o.kind == VisualObjectKind::Projectile),
            )
    }

    pub fn projectile_label(&self, object: &VisualObject<'_>) -> Option<FuseLabel> {
        if object.kind != VisualObjectKind::Projectile {
            return None;
        }
        let warning =
            object.projectile_timer(self.extra_info && self.worm_info != WormInfo::Hidden)? < 3000;
        let (x, y) = object.position;
        Some(FuseLabel {
            center: (x - 18, y - 18),
            warning,
            highlight: warning && self.blink(),
        })
    }

    pub fn timer_alert(&self) -> bool {
        let hud = &self.hud;
        let ms = hud.display_turn_millis;
        hud.ending
            || hud.display_retreat
            || (!hud.turn_counts_up && (1..=5000).contains(&ms) && (ms / 250) & 1 != 0)
    }
    pub fn phase_key(&self) -> Option<&'static str> {
        let h = &self.hud;
        if self.board.is_some() || h.hot_seat_remaining_ms > 0 {
            return None;
        }
        if h.round_finished {
            Some("hud.round_over")
        } else if h.placing {
            Some("hud.place_worm")
        } else if h.worm_selection_enabled {
            Some("hud.select_worm")
        } else if h.retreating {
            Some("hud.retreat")
        } else if h.sudden_death {
            Some("hud.sudden_death")
        } else {
            None
        }
    }
    pub fn round_clock(&self) -> Option<String> {
        let h = &self.hud;
        (self.display.round_clock
            && !h.display_retreat
            && (self.extra_info || h.round_countdown_ms > 0))
            .then(|| clock(h.round_countdown_ms, self.extra_info))
    }
    pub fn turn_clock(&self) -> String {
        let h = &self.hud;
        seconds(
            if h.timer_team.is_some() {
                h.display_turn_millis
            } else {
                h.turn_millis
            },
            self.extra_info,
            h.turn_counts_up,
        )
    }
    /// Laser geometry uses the launch direction in world space, before zoom.
    pub fn laser_points(&self) -> impl Iterator<Item = (i32, i32)> {
        let water = self.water_surface_y_px;
        let phase = self.frame % 20;
        self.aim
            .filter(|a| a.laser && self.hud.laser)
            .and_then(|a| a.ray)
            .into_iter()
            .flat_map(move |[(x, y), (dx, dy)]| {
                (phase..=400).step_by(20).map(move |d| {
                    let pixel = |start: i32, velocity: i32| {
                        ((i64::from(start) + i64::from(velocity) * i64::from(d) + 32768) >> 16)
                            as i32
                    };
                    (pixel(x, dx), pixel(y, dy))
                })
            })
            .take_while(move |&(_, y)| y < water)
    }

    pub fn blink(&self) -> bool {
        (self.frame / 25) & 1 != 0
    }
    pub fn poison_warning(&self, worm: &VisualObject<'_>) -> bool {
        worm.poisoned && self.blink()
    }

    pub fn highlighted(&self, active: bool) -> bool {
        active && !self.hud.ending && self.blink()
    }
    pub fn standings_offset(&self, id: u8, line: i32) -> i32 {
        self.standing_rows
            .iter()
            .find(|&&(n, _)| n == id)
            .map_or(0, |&(_, q)| line * q / 65536)
    }
}
