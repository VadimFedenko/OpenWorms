// SPDX-License-Identifier: 0BSD
use crate::Viewer;
use ow_bindings::{Bindings, Chord, Command};
use ow_scene::{HudBindings, Language};
use ow_viewer::SpeedShortcut;
use std::{cell::RefCell, sync::Arc};
use wasm_bindgen::prelude::*;

thread_local! {
    static BINDINGS: RefCell<Option<Bindings>> = const { RefCell::new(None) };
    static LANGUAGE: RefCell<Arc<Language>> = RefCell::new(Arc::new(Language::default()));
}

pub(super) fn language() -> Arc<Language> {
    LANGUAGE.with(|slot| Arc::clone(&slot.borrow()))
}

#[wasm_bindgen]
pub fn set_viewer_language(source: &str) -> Result<(), String> {
    let next = Language::from_source(source).map_err(|error| {
        language().message("web.invalid_language", &[("line", &error.line.to_string())])
    })?;
    LANGUAGE.with(|slot| *slot.borrow_mut() = Arc::new(next));
    Ok(())
}

#[wasm_bindgen]
pub fn set_viewer_bindings(source: Option<String>) -> Result<(), String> {
    let next =
        Bindings::from_source(source.as_deref()).map_err(|error| error.localized(&language()))?;
    BINDINGS.with(|slot| *slot.borrow_mut() = Some(next));
    Ok(())
}

fn accepted(action: Command) -> bool {
    use Command::*;
    action.game_key(0).is_some()
        || matches!(
            action,
            TakeOver
                | NextTurn
                | Bookmark
                | Restart
                | ClearBookmark
                | PauseStep
                | Speed
                | SpeedFast
                | SpeedSlow
                | SpeedVerySlow
                | SpeedUp
                | SpeedDown
                | ExtraInfo
                | ChatTogglePlayer
                | ChatShow
                | ChatHide
                | ChatShrink
                | ChatGrow
                | ChatLock
                | ChatUnlock
                | WeaponPanel
                | PinWeaponPanel
                | FreeCamera
                | CenterWorm
                | WormInfo
                | WormInfoOpacity
                | TeamStatusAutohide
                | PlayPause
                | Back
                | Forward
                | FrameBack
                | FrameForward
                | ReplayStart
                | ReplayEnd
                | Graphics
                | Hud
                | ZoomIn
                | ZoomOut
                | Open
                | Help
                | Exit
                | ReplayShot
        )
}

#[wasm_bindgen]
pub fn camera_modes() -> Vec<String> {
    ow_viewer::CAMERA_MODES
        .into_iter()
        .flat_map(|free| {
            [
                free.to_string(),
                language().text(ow_viewer::camera_name(free)).to_owned(),
                (free == ow_viewer::DEFAULT_FREE_CAMERA).to_string(),
            ]
        })
        .collect()
}

#[wasm_bindgen]
pub fn camera_acceleration(shift: bool, ctrl: bool, alt: bool, buttons: u16) -> i32 {
    let keys = [
        ("ShiftLeft", shift),
        ("ControlLeft", ctrl),
        ("AltLeft", alt),
        ("PointerLeft", buttons & 1 != 0),
        ("PointerRight", buttons & 2 != 0),
        ("PointerMiddle", buttons & 4 != 0),
    ];
    BINDINGS.with(|slot| {
        slot.borrow().as_ref().map_or(1, |bindings| {
            bindings.cursor_multiplier(|key| {
                keys.iter().any(|&(code, down)| {
                    down && Chord::from_browser_code(code, false, false, false, false)
                        .is_some_and(|c| c.key() == key)
                })
            })
        })
    })
}

#[wasm_bindgen]
pub fn camera_pan_binding(free: bool, code: &str, shift: bool, ctrl: bool, alt: bool) -> bool {
    let Some(chord) = Chord::from_browser_code(code, shift, ctrl, alt, false) else {
        return false;
    };
    BINDINGS.with(|slot| {
        slot.borrow().as_ref().is_some_and(|bindings| {
            if free {
                bindings.free_pan(chord)
            } else {
                bindings.pan(chord)
            }
        })
    })
}

#[wasm_bindgen]
pub fn input_action(
    code: &str,
    shift: bool,
    ctrl: bool,
    alt: bool,
    zero: bool,
    local: bool,
) -> Vec<String> {
    let Some(chord) = Chord::from_browser_code(code, shift, ctrl, alt, zero) else {
        return Vec::new();
    };
    BINDINGS.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|b| b.resolve(chord, local))
            .filter(|(action, _)| accepted(*action))
            .map_or_else(Vec::new, |(action, index)| {
                let mode = if action.game_key(index).is_some() {
                    "hold"
                } else if matches!(
                    action,
                    Command::Back
                        | Command::Forward
                        | Command::FrameBack
                        | Command::FrameForward
                        | Command::PauseStep
                        | Command::ChatGrow
                        | Command::ChatShrink
                        | Command::ZoomIn
                        | Command::ZoomOut
                ) {
                    "repeat"
                } else {
                    ""
                };
                vec![action.key().to_owned(), index.to_string(), mode.to_owned()]
            })
    })
}

#[wasm_bindgen]
pub fn input_hints(local: bool) -> Vec<String> {
    let language = language();
    BINDINGS.with(|slot| {
        slot.borrow().as_ref().map_or_else(Vec::new, |bindings| {
            bindings
                .help(local)
                .filter_map(|(id, raw)| {
                    let action = Command::parse(id)?;
                    (accepted(action)
                        || matches!(
                            action,
                            Command::Pan | Command::FreePan | Command::CursorFast
                        ))
                    .then(|| {
                        [
                            id.to_owned(),
                            ow_bindings::display_binding(raw, &language),
                            language.text(&action.description_key()).to_owned(),
                        ]
                    })
                })
                .flatten()
                .collect()
        })
    })
}

impl Viewer {
    pub(super) fn refresh_presentation(&mut self) {
        use Command::*;
        let lang = language();
        self.playback.set_language(Arc::clone(&lang));
        self.language = lang;
        let hints = BINDINGS.with(|slot| {
            slot.borrow().as_ref().map(|bindings| HudBindings {
                chat_show: bindings
                    .display_hint(ChatShow, self.local(), &self.language)
                    .unwrap_or_default(),
                chat_toggle_players: bindings.indexed_hints(
                    ChatTogglePlayer,
                    self.local(),
                    &self.language,
                ),
                weapon_groups: bindings.indexed_hints(WeaponGroup, true, &self.language),
            })
        });
        if let Some(hints) = hints {
            self.playback.set_hud_bindings(hints);
        }
    }

    fn seek_origin(&self) -> usize {
        self.playback
            .target()
            .filter(|&value| value != usize::MAX)
            .unwrap_or(self.position())
    }
}

#[wasm_bindgen]
impl Viewer {
    pub fn refresh_preferences(&mut self) {
        self.release_keys();
        self.refresh_presentation();
    }

    pub fn dispatch_action(&mut self, id: &str, index: usize, pressed: bool, seek_step: usize) {
        use Command::*;
        let Some(action) = Command::parse(id) else {
            return;
        };
        if let Some(key) = action.game_key(index) {
            if self.local() && (!pressed || !self.paused()) {
                self.playback.game_key(key, pressed);
            }
            return;
        }
        if !pressed || !accepted(action) {
            return;
        }
        let at = self.seek_origin();
        match action {
            TakeOver => self.take_over(),
            PlayPause | Exit => self.toggle(),
            NextTurn => self.skip_turn(),
            Bookmark => self.playback.set_bookmark(Some(self.position())),
            ClearBookmark => self.playback.set_bookmark(None),
            Restart => {
                self.problem.clear();
                self.playback.restart_from_bookmark();
            }
            PauseStep => self.playback.pause_step(at),
            Speed | SpeedFast | SpeedSlow | SpeedVerySlow => {
                let mode = match action {
                    Speed => SpeedShortcut::Normal,
                    SpeedFast => SpeedShortcut::Fast,
                    SpeedSlow => SpeedShortcut::Slow,
                    _ => SpeedShortcut::VerySlow,
                };
                self.playback.clock_mut().set_shortcut_rate(index, mode);
                self.pause(false);
            }
            SpeedUp => self.playback.clock_mut().faster(),
            SpeedDown => self.playback.clock_mut().slower(),
            Back => self.seek(at.saturating_sub(seek_step)),
            Forward => self.seek(at.saturating_add(seek_step)),
            FrameBack => {
                self.pause(true);
                self.seek(at.saturating_sub(1));
            }
            FrameForward => {
                self.pause(true);
                self.seek(at.saturating_add(1));
            }
            ReplayStart => self.seek(0),
            ReplayEnd => self.seek_end(),
            ChatShow => self.chat_visible(true, false),
            ChatHide => self.chat_visible(false, false),
            ChatGrow => self.chat_resize(1),
            ChatShrink => self.chat_resize(-1),
            ChatLock => self.chat_visible(true, true),
            ChatUnlock => self.chat_visible(false, true),
            ChatTogglePlayer => self.chat_toggle_player(index),
            WeaponPanel => self.playback.toggle_inventory(),
            PinWeaponPanel => self.playback.toggle_inventory_pin(),
            CenterWorm => self.playback.center_worm(),
            WormInfo => self.cycle_worm_info(),
            WormInfoOpacity => self.playback.toggle_worm_info_opacity(),
            TeamStatusAutohide => self.playback.toggle_team_status_autohide(),
            ExtraInfo => self.playback.toggle_extra_info(),
            Hud => self.playback.toggle_hud(),
            ZoomIn | ZoomOut => {
                let view = self.playback.viewport();
                self.playback.zoom(
                    if action == ZoomIn { 1 } else { -1 },
                    ((view.width / 2) as i32, (view.height / 2) as i32),
                );
            }
            ReplayShot if self.playback.toggle_shot_replay() => self.pause(false),
            _ => {}
        }
    }
}
