// SPDX-License-Identifier: 0BSD
use crate::Viewer;
use ow_bindings::{Bindings, Chord, Command};
use ow_scene::Language;
use ow_viewer::CommandEffect;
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
            UnlockPointer
                | TakeOver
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
                | CenterWorm
                | LockWorm
                | CameraFollow
                | CameraLock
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
                | ReplayShot
        )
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
pub fn camera_pan_binding(code: &str, shift: bool, ctrl: bool, alt: bool, local: bool) -> bool {
    let Some(chord) = Chord::from_browser_code(code, shift, ctrl, alt, false) else {
        return false;
    };
    BINDINGS.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|bindings| bindings.pan(chord, local))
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
                let mode = if action.game_key(index).is_some()
                    || matches!(action, Command::CenterWorm | Command::LockWorm)
                {
                    "hold"
                } else if action.repeatable() {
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
    let lang = language();
    BINDINGS.with(|slot| {
        let mut rows = Vec::new();
        if let Some(bindings) = slot.borrow().as_ref() {
            for (group, action, raw, count) in bindings.grouped(local) {
                if accepted(action) || matches!(action, Command::Pan | Command::CursorFast) {
                    rows.extend([
                        group.to_owned(),
                        action.key().to_owned(),
                        ow_bindings::display_binding(raw, &lang),
                        lang.text(&action.description_key()).to_owned(),
                        count.to_string(),
                    ]);
                }
            }
        }
        rows
    })
}

#[wasm_bindgen]
pub fn binding_slots(id: &str, local: bool) -> Vec<String> {
    BINDINGS.with(|slot| match (slot.borrow().as_ref(), Command::parse(id)) {
        (Some(bindings), Some(action)) => bindings.indexed_hints(action, local, &language()),
        _ => Vec::new(),
    })
}

/// Validated config followed, only for a swap, by two labels and two original
/// keys. The caller must wait for confirmation before installing the config.
#[wasm_bindgen]
pub fn edited_bindings(
    id: &str,
    local: bool,
    index: usize,
    keys: Vec<String>,
) -> Result<Vec<String>, String> {
    let lang = language();
    let invalid = || lang.text("controls.unsupported").to_owned();
    let action = Command::parse(id).ok_or_else(invalid)?;
    // Empty restores defaults. Otherwise the final code is the primary key.
    let change = if let Some((code, modifiers)) = keys.split_last() {
        let held = |name| modifiers.iter().any(|key| key == name);
        let chord = Chord::from_browser_code(
            code,
            held("Shift"),
            held("Control"),
            held("Alt"),
            held("Digit0"),
        )
        .ok_or_else(invalid)?;
        Some((index, chord))
    } else {
        None
    };
    BINDINGS.with(|slot| {
        let bindings = slot.borrow();
        let (next, swap) = bindings
            .as_ref()
            .ok_or_else(invalid)?
            .prepare_edit(action, local, change, &lang)
            .map_err(|error| error.editor_message(action, &lang))?;
        let mut result = vec![next.source().to_owned()];
        if let Some(preview) = swap {
            result.extend(preview.actions);
            result.extend(preview.keys);
        }
        Ok(result)
    })
}

impl Viewer {
    pub(super) fn dispatch(
        &mut self,
        action: Command,
        index: usize,
        seek_step: usize,
        shift: bool,
    ) {
        let effect = self
            .playback
            .dispatch_command(action, index, seek_step, shift);
        match effect {
            CommandEffect::Transport
                if !matches!(action, Command::NextTurn | Command::PauseStep) =>
            {
                self.problem.clear()
            }
            CommandEffect::ModeSwitch if !self.local() => self.problem.clear(),
            _ => {}
        }
    }

    pub(super) fn refresh_presentation(&mut self) {
        let lang = language();
        self.playback.set_language(Arc::clone(&lang));
        self.language = lang;
        let hints = BINDINGS.with(|slot| {
            slot.borrow()
                .as_ref()
                .map(|bindings| bindings.hud_hints(self.local(), &self.language))
        });
        if let Some(hints) = hints {
            self.playback.set_hud_bindings(hints);
        }
    }
}

#[wasm_bindgen]
impl Viewer {
    pub fn refresh_preferences(&mut self) {
        self.release_keys();
        self.refresh_presentation();
    }

    pub fn dispatch_action(
        &mut self,
        id: &str,
        index: usize,
        pressed: bool,
        seek_step: usize,
        shift: bool,
    ) {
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
        if matches!(action, CenterWorm | LockWorm) {
            self.playback.camera_home(pressed, action == LockWorm);
            return;
        }
        if !pressed || !accepted(action) {
            return;
        }
        self.dispatch(action, index, seek_step, shift);
    }
}
