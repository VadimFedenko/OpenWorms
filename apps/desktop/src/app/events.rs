// SPDX-License-Identifier: 0BSD
use super::*;
use std::ops::ControlFlow::{self, Break, Continue};

impl Session {
    /// Break with a new recording to open, or None when the viewer closes.
    pub(super) fn process_events(
        &mut self,
        window: &mut Window,
        root: &Path,
        pointer: &platform::PointerCapture,
        unlock_character: &mut bool,
    ) -> ControlFlow<Option<PathBuf>> {
        let (w, h) = window.size();
        let top = h - TOOLBAR_HEIGHT_PX;
        let events = window.events();
        if self
            .playback
            .clock_mut()
            .set_window_active(window.foreground())
        {
            self.clear_audio();
            self.last = Instant::now();
            self.screen_redraw_pending = true;
        }
        for event in events {
            if self.library.active() {
                if matches!(event, Event::CloseViewer) {
                    return Break(None);
                }
                if let Some(path) = self.library.input(event, window.handle) {
                    return Break(Some(path));
                }
                continue;
            }
            if let Event::Motion(dx, dy, buttons) = event {
                if self.playback.pointer_locked() && pointer.relative() {
                    let factor = crate::bindings::cursor_multiplier(&self.bindings, buttons);
                    self.playback.camera_motion(dx, dy, factor);
                    self.screen_redraw_pending = true;
                }
                continue;
            }
            let unlocking = self.playback.pointer_locked()
                && matches!(event, Event::Key(chord, _) if self.bindings.resolve(chord, self.playback.playing_locally()).is_some_and(|(action, _)| action == Command::UnlockPointer));
            if matches!(event, Event::Key(..)) {
                *unlock_character = unlocking;
            } else if matches!(event, Event::KeyUp(..) | Event::LostFocus) {
                *unlock_character = false;
            }
            if !unlocking
                && matches!(
                    event,
                    Event::Down(..)
                        | Event::Up(..)
                        | Event::Key(..)
                        | Event::KeyUp(..)
                        | Event::MouseWheel { .. }
                )
            {
                self.playback.flush_camera_motion();
            }
            self.screen_redraw_pending = true;
            if self.programs.has_work()
                && (matches!(
                    event,
                    Event::Key(_, _) | Event::MouseWheel { .. } | Event::Down(..) | Event::Up(..)
                ) || (matches!(event, Event::MouseMove(..)) && self.drag.is_some()))
            {
                self.programs.invalidate();
            }

            if self.help && self.editor_event(&event, w, top) {
                continue;
            }
            match event {
                Event::CloseViewer => return Break(None),
                Event::MouseLeave => self.mouse = (-1, -1),
                Event::Motion(..) => unreachable!(),
                Event::LostFocus => {
                    self.editor.cancel();
                    self.popup = None;
                    self.volume.save(&self.assets, window, &self.language);
                    self.unlock_pointer();
                    self.mouse = (-1, -1);
                    self.drag = None;
                    self.last = Instant::now();
                }
                Event::Key(_, true) if self.help => {}
                Event::KeyUp(key) => self.release_key(key),
                Event::Key(_, _) if unlocking => self.unlock_pointer(),
                Event::Key(chord, _)
                    if !self.playback.pointer_locked()
                        && chord.key()
                            == windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE
                        && !chord.shift() =>
                {
                    if self.popup.is_some() {
                        self.popup = None;
                    } else if self.help {
                        self.help = false;
                    } else if let Some(chat) = self.playback.chat_ui()
                        && chat.editing()
                    {
                        chat.input('\x1b');
                    }
                }
                Event::Character('\x1b') => {}
                Event::Character(_) if *unlock_character || self.popup.is_some() => {}
                Event::Key(_, _) if self.popup.is_some() => {
                    self.popup = None;
                }

                Event::MouseWheel { delta, .. } if self.popup.is_some() => {
                    self.scroll_popup(w, top, delta)
                }
                Event::Character(ch) => {
                    let local = self.playback.playing_locally();
                    if !self.help
                        && let Some(chat) = self.playback.chat_ui()
                    {
                        // WM_CHAR follows WM_KEYDOWN. Enter belongs to the worm
                        // until the player starts editing a command with '/'.
                        if local && ch == '\r' && !chat.editing() {
                            continue;
                        }
                        chat.input(ch);
                        if chat.editing() {
                            self.release_keys();
                        }
                    }
                }
                Event::Key(_, _)
                    if !self.help && self.playback.chat_ui().is_some_and(|c| c.editing()) => {}

                Event::Open(path)
                    if path.is_dir()
                        || path.extension().is_some_and(|e| {
                            e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("toml")
                        }) =>
                {
                    self.programs.start(path, &self.language);
                }
                Event::Open(path) => return Break(Some(path)),
                Event::MouseWheel {
                    client_position: (_, y),
                    ..
                } if y >= top && !self.playback.pointer_locked() => {}
                Event::Key(chord, repeated) => {
                    if let Some(path) = self.input(chord, repeated, window, root) {
                        return Break(Some(path));
                    }
                }
                Event::MouseWheel { chord, delta, .. } => {
                    if self.help {
                        self.editor
                            .scroll(&self.bindings, &self.language, (w, top), delta > 0);
                    } else {
                        match self
                            .bindings
                            .resolve(chord, self.playback.playing_locally())
                            .map(|(action, _)| action)
                        {
                            Some(action @ (Command::ZoomIn | Command::ZoomOut)) => {
                                let direction = if action == Command::ZoomIn { 1 } else { -1 };
                                let anchor = (w / 2, top / 2);
                                self.playback.zoom(direction, anchor);
                            }
                            _ => {
                                if let Some(path) = self.input(chord, false, window, root) {
                                    return Break(Some(path));
                                }
                            }
                        }
                    }
                }

                Event::Down(chord, x, y) => {
                    if let Some(path) =
                        self.mouse_down(window, root, pointer, (w, top), chord, (x, y))
                    {
                        return Break(Some(path));
                    }
                }
                Event::Up(chord, x) => self.mouse_up(window, w, chord, x),
                Event::MouseMove(x, y) if !pointer.relative() => self.mouse_move(w, top, x, y),
                Event::MouseMove(..) | Event::Paint => {}
            }
        }
        Continue(())
    }

    fn editor_event(&mut self, event: &Event, w: i32, top: i32) -> bool {
        if self.editor.swap.is_some() {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
            let decision = match *event {
                Event::Key(key, false) if key.key() == VK_ESCAPE => Some(false),
                Event::Key(key, false) if key.key() == VK_RETURN => Some(true),
                Event::Down(key, x, y) if key.primary_button() => {
                    self.editor.swap_hit((w, top), (x, y))
                }
                Event::MouseMove(x, y) => {
                    self.mouse = (x, y);
                    None
                }
                Event::LostFocus | Event::CloseViewer | Event::Open(_) => None,
                _ => return true,
            };
            if let Some(confirm) = decision {
                if let Some((next, _)) = self.editor.swap.take()
                    && confirm
                {
                    self.commit_binding(next);
                }
                return true;
            }
            if !matches!(
                event,
                Event::LostFocus | Event::CloseViewer | Event::Open(_)
            ) {
                return true;
            }
        }
        if let Some((action, slot)) = self.editor.capture {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
            // Defer a modifier until release, so it can also start a chord.
            match *event {
                Event::Key(_, true) | Event::Character(_) => return true,
                Event::Key(key, _) if key.key() == VK_ESCAPE && !key.shift() => {
                    self.editor.cancel();
                    return true;
                }
                Event::Key(key, _) if key.is_modifier() => {
                    self.editor.modifier = Some(key);
                    return true;
                }
                Event::KeyUp(code) => {
                    if let Some(key) = self.editor.modifier
                        && key.key() == code
                    {
                        self.save_binding(action, Some((slot, key)));
                    }
                    return true;
                }
                Event::Key(key, _)
                | Event::Down(key, ..)
                | Event::MouseWheel { chord: key, .. } => {
                    self.save_binding(action, Some((slot, key)));
                    return true;
                }
                _ => {}
            }
        }

        false
    }

    fn scroll_popup(&mut self, w: i32, top: i32, delta: i32) {
        if let Some(menu) = &mut self.popup {
            if let Some(Action::ExtrapolationSlider(_)) =
                menu.hit(w, top, self.mouse.0, self.mouse.1)
            {
                let ms = self.playback.extrapolation_ms();
                let ms = if delta > 0 {
                    (ms + 1).min(ow_viewer::MAX_EXTRAPOLATION_MS)
                } else {
                    ms.saturating_sub(1)
                };
                self.playback.set_extrapolation_ms(ms);
                *menu = controls::Popup::extrapolation(ms);
            } else {
                menu.scroll(delta > 0, top);
            }
        }
    }

    fn mouse_down(
        &mut self,
        window: &mut Window,
        root: &Path,
        pointer: &platform::PointerCapture,
        (w, top): (i32, i32),
        chord: Chord,
        (x, y): (i32, i32),
    ) -> Option<PathBuf> {
        if self.playback.pointer_locked() {
            if chord.primary_button() && self.playback.relative_click() {
                return None;
            }
            if !self.playback.weapon_panel_active()
                && self.bindings.pan(chord, self.playback.playing_locally())
            {
                if self.pan_key.is_none() {
                    self.pan_key = Some(chord.key());
                    self.playback.camera_pan_button(true);
                }
            } else if let Some(path) = self.input(chord, false, window, root) {
                return Some(path);
            }
            return None;
        }
        self.mouse = (x, y);
        if let Some(popup) = self.popup.take() {
            if chord.primary_button()
                && let Some(action) = popup.hit(w, top, x, y).or_else(|| {
                    controls::toolbar_action_at([x, y], w, top, self.playback.playing_locally())
                        .filter(|&a| {
                            matches!(a, Action::GraphicsPackChoice | Action::GraphicsMenu)
                                && !popup.opens_with(a)
                        })
                })
                && let Some(path) = self.command(action, window, root)
            {
                return Some(path);
            }
            return None;
        }
        if y < top {
            if self.help {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RBUTTON;
                if (chord.primary_button() || chord.key() == VK_RBUTTON)
                    && let Some(action) = self.editor.click(
                        &self.bindings,
                        &self.language,
                        (w, top),
                        (x, y),
                        chord.primary_button(),
                    )
                {
                    self.save_binding(action, None);
                }
                return None;
            }
            if self.drag.is_some() {
                return None;
            }
            let chat = self.playback.visible_chat_height(top);
            if chord.primary_button()
                && !self.playback.weapon_panel_contains(x, y)
                && let Some(edge) = self.playback.chat_height(top)
                && (edge - 5..=edge + 4).contains(&y)
            {
                self.drag = Some(PlayerDrag::Chat(y - edge));
            } else if self.playback.weapon_panel_contains(x, y) && chord.primary_button() {
                self.playback.game_pointer(x, y, true);
            } else if chord.primary_button() && (0..w).contains(&x) && y >= chat {
                self.lock_pointer(window, pointer, w, top);
            } else if let Some(path) = self.input(chord, false, window, root) {
                return Some(path);
            }
        } else if !chord.primary_button() {
            if chord.key() == windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RBUTTON
                && !self
                    .bindings
                    .resolve(chord, self.playback.playing_locally())
                    .is_some_and(|(action, _)| action == Command::PinWeaponPanel)
                && controls::toolbar_action_at([x, y], w, top, self.playback.playing_locally())
                    .is_some_and(|action| {
                        matches!(action, Action::GraphicsPackChoice | Action::GraphicsMenu)
                    })
            {
                let consumed = self.programs.reload(&self.language);

                if !consumed && let Some(index) = self.active_graphics_pack_index {
                    self.request_graphics(index, window, true);
                }
            }
        } else if !self.playback.playing_locally() && self.version_badge.timeline_hit(x, y, w, top)
        {
            self.drag = Some(PlayerDrag::Scrub);
        } else if !self.playback.playing_locally() && (top + 26..top + 46).contains(&y) {
            if let Some(at) = controls::Track::new(
                self.playback.timeline(),
                w,
                self.timeline_steps,
                &self.language,
            )
            .event_at(x)
            {
                self.seek_replay_frame(at);
            }
        } else if let Some(action) =
            controls::toolbar_action_at([x, y], w, top, self.playback.playing_locally())
            && let Some(path) = self.command(action, window, root)
        {
            return Some(path);
        }

        None
    }

    fn mouse_up(&mut self, window: &Window, w: i32, chord: Chord, x: i32) {
        self.release_key(chord.key());
        if self.playback.pointer_locked() {
            return;
        }
        if chord.primary_button() && matches!(self.drag, Some(PlayerDrag::Extrapolation)) {
            self.drag = None;
        }
        if chord.primary_button() && matches!(self.drag, Some(PlayerDrag::Volume)) {
            self.set_replay_volume(controls::volume_at(w, x));
            self.drag = None;
        }
        if chord.primary_button() {
            self.volume.save(&self.assets, window, &self.language);
        }
        if chord.primary_button() && matches!(self.drag, Some(PlayerDrag::Chat(_))) {
            self.drag = None;
        } else if chord.primary_button() && matches!(self.drag, Some(PlayerDrag::Scrub)) {
            self.drag = None;
            if x >= self.version_badge.timeline_right(w) {
                self.seek_end();
            } else {
                self.seek_replay_frame(self.version_badge.scrub(x, w, self.timeline_steps));
            }
        }
    }

    fn mouse_move(&mut self, w: i32, top: i32, x: i32, y: i32) {
        self.mouse = (x, y);
        if matches!(self.drag, Some(PlayerDrag::Extrapolation))
            && let Some(menu) = &mut self.popup
        {
            let ms = menu.slider_ms(w, x);
            if ms != self.playback.extrapolation_ms() {
                self.playback.set_extrapolation_ms(ms);
                *menu = controls::Popup::extrapolation(ms);
            }
        }
        if self.popup.is_some() {
            return;
        }
        if matches!(self.drag, Some(PlayerDrag::Volume)) {
            self.set_replay_volume(controls::volume_at(w, x));
        } else if let Some(PlayerDrag::Chat(offset)) = self.drag {
            self.playback.drag_chat(y - offset, top);
        } else if self.playback.weapon_panel_contains(x, y) {
            self.playback.set_inventory_pointer(Some((x, y)));
        } else {
            self.playback.set_inventory_pointer(None);
        }
    }
}
