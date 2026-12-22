// SPDX-License-Identifier: 0BSD
//! Geometry shared by the Windows menu and both HUD renderers.
use crate::{
    chat::{Font, fit_text},
    raster::SpriteCanvas,
};
use ow_scene::{ChatColour as Ink, Scene};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Minimize,
    Quit,
    Draw,
    SuddenDeath,
    Volume,
    Panel,
    Outside,
}

#[derive(Clone, Copy)]
pub struct Layout {
    widths: [i32; 4],
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    commands: bool,
}

impl Layout {
    pub fn new(size: (usize, usize), teams: usize, progress: u16) -> Self {
        Self::with_commands(size, teams, progress, false)
    }
    pub fn with_commands(
        size: (usize, usize),
        teams: usize,
        progress: u16,
        commands: bool,
    ) -> Self {
        let (w, h) = (size.0 as i32, size.1 as i32);
        let width = (w - 8).clamp(120, 340);
        let height = 80 + i32::from(commands) * 34 + 17 * teams.min(6) as i32;
        let left = 20.min((w - width) / 2);
        let x = -width + (width + left) * i32::from(progress) / 65535;
        let y = (h * 3 / 7 - height / 2).clamp(0, (h - height).max(0));
        Self {
            x,
            y,
            width,
            height,
            commands,
            widths: [110; 4],
        }
    }
    fn actions(&self) -> i32 {
        self.y + self.height - 56
    }
    fn track(&self) -> (i32, i32) {
        (self.x + 61, self.width - 70)
    }
    pub fn volume(&self, x: i32) -> u32 {
        let (start, len) = self.track();
        ((x.saturating_sub(start).clamp(0, len) * 100 + len / 2) / len) as u32
    }
    pub fn hit(&self, (x, y): (i32, i32)) -> Item {
        if !(self.x..self.x + self.width).contains(&x)
            || !(self.y..self.y + self.height).contains(&y)
        {
            return Item::Outside;
        }
        let (start, len) = self.track();
        let dy = y - self.actions();
        if (34..=51).contains(&dy) && (start - 3..=start + len + 3).contains(&x) {
            return Item::Volume;
        }
        if (-34..34).contains(&dy) {
            let slot = ((dy + 34) / 17) as usize;
            let width = self.widths[slot];
            let left = self.x + (self.width - width) / 2;
            if width > 0 && (left - 4..left + width + 4).contains(&x) {
                if self.commands {
                    return [Item::Minimize, Item::SuddenDeath, Item::Draw, Item::Quit][slot];
                }
                if slot == 2 {
                    return Item::Minimize;
                }
                if slot == 3 {
                    return Item::Quit;
                }
            }
        }
        Item::Panel
    }
}

pub(crate) fn draw(
    canvas: &mut SpriteCanvas<'_>,
    scene: &Scene<'_>,
    font: &impl Font,
) -> Option<Layout> {
    draw_at(canvas, scene, font, scene.menu?.progress)
}

pub(crate) fn draw_at(
    canvas: &mut SpriteCanvas<'_>,
    scene: &Scene<'_>,
    font: &impl Font,
    progress: u16,
) -> Option<Layout> {
    let menu = scene.menu?;
    if progress == 0 {
        return None;
    }
    let mut layout = Layout::with_commands(
        (canvas.width as usize, canvas.height as usize),
        scene.teams.len(),
        progress,
        menu.can_issue_commands,
    );
    let Layout {
        x,
        y,
        width: w,
        height: h,
        ..
    } = layout;
    let edge = 0x9c9e9c;
    canvas.rect(x, y, w, h, edge);
    canvas.rect(x + 2, y + 2, w - 4, h - 4, 0);
    for line in [
        y + 19,
        layout.actions() - 3 - i32::from(layout.commands) * 34,
    ] {
        canvas.rect(x + 2, line, w - 4, 2, edge);
    }
    let lang = scene.language();
    let title = lang.message(
        "hud.menu_target",
        &[("count", &scene.wins_required.to_string())],
    );
    let fit = |text: &[u8], limit: i32| {
        let mut width = 0;
        text.iter()
            .take_while(|c| {
                width += font.width(std::slice::from_ref(*c));
                width <= limit
            })
            .count()
    };
    let title = fit_text(&title, w - 6, |s| font.width_text(s));
    font.draw_text(
        canvas,
        x + (w - font.width_text(title)) / 2,
        y + 3,
        title,
        Ink::Plain,
    );
    let mut ranked: Vec<_> = scene.teams.iter().collect();
    ranked.sort_by_key(|t| (std::cmp::Reverse(t.wins), std::cmp::Reverse(t.health)));
    for (i, team) in ranked.into_iter().take(6).enumerate() {
        let row = y + 22 + i as i32 * 17;
        let name = &team.name[..fit(team.name, w - 48)];
        let ink = Ink::Team(team.colour);
        font.draw(canvas, x + (w - 32 - font.width(name)) / 2, row, name, ink);
        let score = team.wins.to_string();
        font.draw(
            canvas,
            x + w - 16 - font.width(score.as_bytes()),
            row,
            score.as_bytes(),
            ink,
        );
    }
    for (item, key, dy) in [
        (Item::Draw, "hud.menu_draw", 0),
        (Item::SuddenDeath, "hud.sudden_death", -17),
        (
            Item::Minimize,
            "hud.menu_minimize",
            if layout.commands { -34 } else { 0 },
        ),
        (Item::Quit, "hud.menu_quit", 17),
    ] {
        if !layout.commands && matches!(item, Item::Draw | Item::SuddenDeath) {
            continue;
        }
        let text = fit_text(lang.text(key), w - 12, |s| font.width_text(s));
        let len = font.width_text(text);
        let left = x + (w - len) / 2;
        let row = layout.actions() + dy;
        layout.widths[((dy + 34) / 17) as usize] = len;
        let hover = layout.hit(menu.pointer) == item;
        if hover {
            canvas.rect(left - 4, row - 1, len + 8, 18, 0xff8080);
            canvas.rect(left - 3, row, len + 6, 16, 0);
        }
        font.draw_text(
            canvas,
            left,
            row,
            text,
            if hover { Ink::Plain } else { Ink::Dim },
        );
    }
    let label = fit_text(lang.text("hud.menu_volume"), 54, |s| font.width_text(s));
    font.draw_text(canvas, x + 6, layout.actions() + 34, label, Ink::Dim);
    let (start, len) = layout.track();
    let row = layout.actions() + 39;
    let filled = len * menu.volume.min(100) as i32 / 100;
    if filled > 0 {
        canvas.rect(start, row, filled, 10, edge);
    }
    if layout.hit(menu.pointer) == Item::Volume {
        canvas.rect(start + filled - 1, row - 1, 2, 12, 0xffffff);
    }
    Some(layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_commands_have_separate_rows_and_are_unavailable_during_replay() {
        let size = (1280, 720);
        let menu = Layout::with_commands(size, 2, u16::MAX, true);
        let x = menu.x + menu.width / 2;
        for (dy, expected) in [
            (-29, Item::Minimize),
            (-12, Item::SuddenDeath),
            (5, Item::Draw),
            (22, Item::Quit),
            (40, Item::Volume),
        ] {
            assert_eq!(menu.hit((x, menu.actions() + dy)), expected);
        }
        let menu = Layout::new(size, 2, u16::MAX);
        for y in 0..720 {
            assert!(!matches!(menu.hit((x, y)), Item::Draw | Item::SuddenDeath));
        }
    }
}
