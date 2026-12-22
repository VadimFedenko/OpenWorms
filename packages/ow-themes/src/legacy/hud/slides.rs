// SPDX-License-Identifier: 0BSD
//! Panel transitions use the viewer clock.
use ow_scene::Scene;

#[derive(Default)]
struct Slide {
    started: Option<u64>,
    origin: u16,
    target: u16,
    position: u16,
}

impl Slide {
    fn update(&mut self, now: u64, open: bool, travel_ms: u64) {
        let target = if open { u16::MAX } else { 0 };
        if travel_ms == 0 {
            self.target = target;
            self.position = target;
            return;
        }
        // Initial settings and restored seek points appear fully laid out.
        if self.started.is_none_or(|t| now < t) {
            self.position = target;
            self.origin = target;
            self.started = Some(now);
        }
        if self.target != target {
            self.started = Some(now);
            self.origin = self.position;
            self.target = target;
        }
        let elapsed = now
            .saturating_sub(self.started.unwrap_or(now))
            .min(travel_ms);
        let travel = (elapsed * u64::from(u16::MAX) / travel_ms) as u16;
        self.position = if open {
            self.origin.saturating_add(travel)
        } else {
            self.origin.saturating_sub(travel)
        };
    }

    fn moving(&self) -> bool {
        self.position != self.target
    }
}

#[derive(Default)]
pub(super) struct Slides {
    pub chat: crate::chat::ChatMotion,
    inventory: Slide,
    menu: Slide,
}

impl Slides {
    pub fn update(&mut self, scene: &Scene<'_>, travel_ms: u64) {
        let now = scene.hud.animation_millis;
        self.chat.update(scene, travel_ms);
        self.inventory.update(now, scene.show_inventory, travel_ms);
        self.menu
            .update(now, scene.menu.is_some_and(|m| m.progress > 0), travel_ms);
    }
    pub fn feedback(&self) -> crate::HudFeedback {
        let mut feedback = crate::HudFeedback {
            inventory_dx: 0,
            inventory_bounds: None,
            repaint: self.inventory.moving() || self.menu.moving(),
            chat_progress: None,
            menu_layout: None,
            menu_progress: Some(self.menu.position),
        };
        self.chat.feedback(&mut feedback);
        feedback
    }
    pub fn menu(&self) -> u16 {
        self.menu.position
    }
    pub fn inventory_dx(&self, distance: i32) -> Option<i32> {
        (self.inventory.position > 0)
            .then(|| distance * i32::from(u16::MAX - self.inventory.position) / 65535)
    }
}
