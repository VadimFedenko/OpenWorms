// SPDX-License-Identifier: 0BSD
//! Portable replay and local-play binding syntax and dispatch.
#![forbid(unsafe_code)]
mod editor;
pub use editor::SwapPreview;
use ow_scene::Language;
use std::{collections::HashMap, fmt};

// Canonical physical key codes, aligned with the Windows virtual-key wire values.
const VK_LBUTTON: u16 = 0x01;
const VK_RBUTTON: u16 = 0x02;
const VK_MBUTTON: u16 = 0x04;
const VK_BACK: u16 = 0x08;
const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0d;
const VK_SHIFT: u16 = 0x10;
const VK_CONTROL: u16 = 0x11;
const VK_MENU: u16 = 0x12;
const VK_PAUSE: u16 = 0x13;
const VK_ESCAPE: u16 = 0x1b;
const VK_SPACE: u16 = 0x20;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_INSERT: u16 = 0x2d;
const VK_DELETE: u16 = 0x2e;
const VK_0: u16 = 0x30;
const VK_ADD: u16 = 0x6b;
const VK_SUBTRACT: u16 = 0x6d;
const VK_F1: u16 = 0x70;
const VK_SCROLL: u16 = 0x91;
const VK_OEM_PLUS: u16 = 0xbb;
const VK_OEM_COMMA: u16 = 0xbc;
const VK_OEM_MINUS: u16 = 0xbd;
const VK_OEM_PERIOD: u16 = 0xbe;
const VK_OEM_3: u16 = 0xc0;

const DEFAULT_KEY_BINDINGS: &str = include_str!("../../../apps/desktop/defaults/controls.cfg");
pub const WHEEL_UP: u16 = 0x100;
pub const WHEEL_DOWN: u16 = 0x101;

const SHIFT: u8 = 1;
const CTRL: u8 = 2;
const ALT: u8 = 4;
const ZERO_KEY_MODIFIER: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    key: u16,
    modifiers: u8,
}

impl Chord {
    fn token(self) -> String {
        let key = key_token(self.key);
        let mut parts = Vec::new();
        for (flag, label) in [
            (SHIFT, "Shift"),
            (CTRL, "Ctrl"),
            (ALT, "Alt"),
            (ZERO_KEY_MODIFIER, "0"),
        ] {
            if self.modifiers & flag != 0 {
                parts.push(label);
            }
        }
        parts.push(&key);
        parts.join(" + ")
    }

    pub fn is_modifier(self) -> bool {
        matches!(self.key, VK_SHIFT | VK_CONTROL | VK_MENU | VK_0)
    }

    pub fn key(self) -> u16 {
        self.key
    }

    pub fn shift(self) -> bool {
        self.modifiers & SHIFT != 0
    }

    pub fn primary_button(self) -> bool {
        self.key == VK_LBUTTON
    }

    pub fn from_key(key: u16, shift: bool, ctrl: bool, alt: bool, zero: bool) -> Self {
        let modifiers = [
            (VK_SHIFT, SHIFT, shift),
            (VK_CONTROL, CTRL, ctrl),
            (VK_MENU, ALT, alt),
            (VK_0, ZERO_KEY_MODIFIER, zero),
        ]
        .into_iter()
        .fold(0, |mask, (skip, flag, pressed)| {
            if pressed && key != skip {
                mask | flag
            } else {
                mask
            }
        });
        Self { key, modifiers }
    }

    pub fn from_browser_code(
        code: &str,
        shift: bool,
        ctrl: bool,
        alt: bool,
        zero: bool,
    ) -> Option<Self> {
        let key = match code {
            "ShiftLeft" | "ShiftRight" => VK_SHIFT,
            "ControlLeft" | "ControlRight" => VK_CONTROL,
            "AltLeft" | "AltRight" => VK_MENU,
            "ArrowLeft" => VK_LEFT,
            "ArrowRight" => VK_RIGHT,
            "ArrowUp" => VK_UP,
            "ArrowDown" => VK_DOWN,
            "PageUp" => VK_PRIOR,
            "PageDown" => VK_NEXT,
            "Backquote" => VK_OEM_3,
            "Equal" => VK_OEM_PLUS,
            "NumpadAdd" => VK_ADD,
            "NumpadSubtract" => VK_SUBTRACT,
            "PointerLeft" => VK_LBUTTON,
            "PointerRight" => VK_RBUTTON,
            "PointerMiddle" => VK_MBUTTON,
            "WheelUp" => WHEEL_UP,
            "WheelDown" => WHEEL_DOWN,
            _ => key_code(
                code.strip_prefix("Key")
                    .or_else(|| code.strip_prefix("Digit"))
                    .unwrap_or(code),
            )?,
        };
        Some(Self::from_key(key, shift, ctrl, alt, zero))
    }

    pub fn matches_held(self, down: impl Fn(u16) -> bool) -> bool {
        down(self.key)
            && [
                (VK_SHIFT, SHIFT),
                (VK_CONTROL, CTRL),
                (VK_MENU, ALT),
                (VK_0, ZERO_KEY_MODIFIER),
            ]
            .into_iter()
            .all(|(key, flag)| self.modifiers & flag == 0 || down(key))
    }

    fn pointer_button(self) -> bool {
        (VK_LBUTTON..=VK_MBUTTON).contains(&self.key)
    }
    fn wheel(self) -> bool {
        matches!(self.key, WHEEL_UP | WHEEL_DOWN)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Common,
    Replay,
    Play,
}

macro_rules! commands {
    ($($name:ident => $key:literal),+ $(,)?) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq)]
        pub enum Command { $($name),+ }
        impl Command {
            pub fn parse(key:&str)->Option<Self> {
                match key { $($key=>Some(Self::$name),)+ _=>None }
            }
            pub fn key(self)->&'static str {
                match self { $(Self::$name=>$key,)+ }
            }
        }
    }
}

commands! {
    UnlockPointer => "unlock_pointer",
    TakeOver => "take_over",
    MoveLeft => "move_left",
    MoveRight => "move_right",
    AimUp => "aim_up",
    AimDown => "aim_down",
    LockFacing => "lock_facing",
    ReplayShot => "replay_shot",
    Fire => "fire",
    NextWorm => "select_worm",
    Jump => "jump_forward",
    VerticalJump => "jump_vertical",
    WeaponGroup => "weapon_group",
    Utilities => "utilities",
    Thought => "thought_bubble",
    BounceMin => "bounce_min",
    BounceMax => "bounce_max",
    FuseOrHerd => "fuse_or_herd",
    NextTurn => "next_turn",
    Bookmark => "bookmark",
    Restart => "restart",
    ClearBookmark => "clear_bookmark",
    PauseStep => "pause_step",
    Speed => "speed",
    SpeedFast => "speed_fast",
    SpeedSlow => "speed_slow",
    SpeedVerySlow => "speed_very_slow",
    ExtraInfo => "extra_info",
    ChatTogglePlayer => "chat_toggle_player",
    ChatShow => "chat_show",
    ChatHide => "chat_hide",
    ChatShrink => "chat_shrink",
    ChatGrow => "chat_grow",
    ChatLock => "chat_lock",
    ChatUnlock => "chat_unlock",
    WeaponPanel => "weapon_panel",
    PinWeaponPanel => "pin_weapon_panel",
    CenterWorm => "center_worm",
    LockWorm => "lock_worm",
    CameraFollow => "camera_follow",
    CameraLock => "camera_lock",
    CursorFast => "cursor_fast",
    Screenshot => "screenshot",
    Mapshot => "mapshot",
    Minimize => "minimize",
    Background => "background",
    WormInfo => "worm_info",
    WormInfoOpacity => "worm_info_opacity",
    TeamStatusAutohide => "team_status_autohide",
    PlayPause => "play_pause",
    Back => "back",
    Forward => "forward",
    FrameBack => "frame_back",
    FrameForward => "frame_forward",
    SpeedUp => "speed_up",
    SpeedDown => "speed_down",
    ReplayStart => "replay_start",
    ReplayEnd => "replay_end",
    Graphics => "graphics",
    Interpolation => "interpolation",
    Hud => "hud",
    ZoomIn => "zoom_in",
    ZoomOut => "zoom_out",
    Pan => "pan",
    ImportGraphics => "import_graphics",
    Fullscreen => "fullscreen",
    Open => "open",
    SaveMap => "save_map",
    Help => "help",
}

impl Command {
    pub fn description_key(self) -> String {
        match self {
            Self::Back => "help.action.seek_back",
            Self::Forward => "help.action.seek_forward",
            Self::MoveLeft => "help.action.walk_left",
            Self::MoveRight => "help.action.walk_right",
            Self::LockWorm => "help.action.follow_lock",
            _ => return format!("help.action.{}", self.key()),
        }
        .to_owned()
    }

    pub fn repeatable(self) -> bool {
        use Command::*;
        matches!(
            self,
            Back | Forward
                | FrameBack
                | FrameForward
                | PauseStep
                | ChatGrow
                | ChatShrink
                | ZoomIn
                | ZoomOut
        )
    }

    pub fn game_key(self, index: usize) -> Option<ow_controls::GameKey> {
        use ow_controls::GameKey as K;
        Some(match self {
            Self::MoveLeft => K::Left,
            Self::MoveRight => K::Right,
            Self::AimUp => K::Up,
            Self::AimDown => K::Down,
            Self::Jump => K::Jump,
            Self::VerticalJump => K::VerticalJump,
            Self::LockFacing => K::LockFacing,
            Self::Fire => K::Fire,
            Self::NextWorm => K::NextWorm,
            Self::WeaponGroup => K::WeaponGroup(index as u8 + 1),
            Self::Utilities => K::WeaponGroup(0),
            Self::Thought => K::Thought,
            Self::BounceMin => K::Bounce(false),
            Self::BounceMax => K::Bounce(true),
            Self::FuseOrHerd => K::Number(((index + 1) % 10) as u8),
            _ => return None,
        })
    }
}

struct Binding {
    scope: Scope,
    action: Command,
    keys: String,
    chords: Vec<Chord>,
}

impl Binding {
    fn active(&self, local: bool) -> bool {
        match self.scope {
            Scope::Play => local,
            Scope::Common => true,
            Scope::Replay => {
                !local
                    || matches!(
                        self.action,
                        Command::PlayPause
                            | Command::Graphics
                            | Command::Hud
                            | Command::Interpolation
                            | Command::ImportGraphics
                            | Command::Open
                            | Command::SaveMap
                    )
            }
        }
    }
}

pub struct Bindings {
    source: String,
    entries: Vec<Binding>,
}

// Additional Windows virtual keys available in the desktop editor.
const EXTRA_KEYS: &[(u16, &str)] = &[
    (0x14, "CapsLock"),
    (0x90, "NumLock"),
    (0x6a, "NumpadMultiply"),
    (0x6e, "NumpadDecimal"),
    (0x6f, "NumpadDivide"),
    (0xba, "Semicolon"),
    (0xbf, "Slash"),
    (0xdb, "BracketLeft"),
    (0xdc, "Backslash"),
    (0xdd, "BracketRight"),
    (0xde, "Quote"),
    (0xe2, "IntlBackslash"),
];

fn key_code(name: &str) -> Option<u16> {
    let name = name.trim().to_ascii_lowercase();
    let code = match name.as_str() {
        "shift" => VK_SHIFT,
        "ctrl" => VK_CONTROL,
        "alt" => VK_MENU,
        "space" | "spacebar" => VK_SPACE,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "enter" => VK_RETURN,
        "backspace" => VK_BACK,
        "tab" => VK_TAB,
        "escape" | "esc" => VK_ESCAPE,
        "pause" | "pause/break" => VK_PAUSE,
        "insert" => VK_INSERT,
        "delete" => VK_DELETE,
        "home" => VK_HOME,
        "end" => VK_END,
        "page up" | "pageup" => VK_PRIOR,
        "page down" | "pagedown" => VK_NEXT,
        "scroll lock" | "scrolllock" => VK_SCROLL,
        "grave" => VK_OEM_3,
        "minus" => VK_OEM_MINUS,
        "plus" => VK_OEM_PLUS,
        "numpad plus" => VK_ADD,
        "numpad minus" => VK_SUBTRACT,
        "comma" => VK_OEM_COMMA,
        "period" => VK_OEM_PERIOD,
        "left mouse button" => VK_LBUTTON,
        "right mouse button" => VK_RBUTTON,
        "middle mouse button" => VK_MBUTTON,
        "wheel up" => WHEEL_UP,
        "wheel down" => WHEEL_DOWN,
        _ if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() => {
            name.as_bytes()[0].to_ascii_uppercase() as u16
        }
        _ => {
            if let Some((code, _)) = EXTRA_KEYS
                .iter()
                .find(|(_, token)| token.eq_ignore_ascii_case(&name))
            {
                return Some(*code);
            }
            if let Some(digit) = name.strip_prefix("numpad") {
                let n = digit.parse::<u16>().ok()?;
                return (n <= 9).then(|| 0x60 + n);
            }
            let f = name.strip_prefix('f')?.parse::<u16>().ok()?;
            if !(1..=12).contains(&f) {
                return None;
            }
            VK_F1 + f - 1
        }
    };
    Some(code)
}

fn chords(source: &str) -> Option<Vec<Chord>> {
    let mut parts = source.split('+').map(str::trim).peekable();
    let mut modifiers = 0;
    let key = loop {
        let part = parts.next()?;
        if parts.peek().is_none() {
            break part;
        }
        modifiers |= match part.to_ascii_lowercase().as_str() {
            "shift" => SHIFT,
            "ctrl" => CTRL,
            "alt" => ALT,
            "0" => ZERO_KEY_MODIFIER,
            _ => return None,
        };
    };
    let (first, last) = if let Some((first, last)) = key.split_once('-') {
        let first = key_code(first)?;
        let last = key_code(last)?;
        let same_family = [(0x30, 0x39), (0x41, 0x5a), (VK_F1, VK_F1 + 11)]
            .iter()
            .any(|&(low, high)| first >= low && last <= high);
        if !same_family || first > last || last - first > 11 {
            return None;
        }
        (first, last)
    } else {
        let key = key_code(key)?;
        (key, key)
    };
    Some((first..=last).map(|key| Chord { key, modifiers }).collect())
}

fn alternatives(source: &str) -> Option<Vec<Chord>> {
    let mut result = Vec::new();
    for alternative in source.split('|') {
        result.extend(chords(alternative)?);
    }
    Some(result)
}

#[derive(Debug, PartialEq, Eq)]
pub enum BindingError {
    Syntax {
        line: usize,
    },
    Scope {
        action: &'static str,
    },
    Count {
        action: &'static str,
        count: usize,
    },
    EventType {
        action: &'static str,
    },
    Conflict {
        first: &'static str,
        second: &'static str,
    },
}

impl BindingError {
    pub fn localized(&self, lang: &Language) -> String {
        match *self {
            Self::Syntax { line } => {
                lang.message("controls.syntax", &[("line", &line.to_string())])
            }
            Self::Scope { action } => lang.message("controls.scope", &[("action", action)]),
            Self::Count { action, count } => lang.message(
                "controls.count",
                &[("action", action), ("count", &count.to_string())],
            ),
            Self::EventType { action } => {
                lang.message("controls.event_type", &[("action", action)])
            }
            Self::Conflict { first, second } => {
                lang.message("controls.conflict", &[("first", first), ("second", second)])
            }
        }
    }
}

impl fmt::Display for BindingError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.localized(Language::english()))
    }
}
impl std::error::Error for BindingError {}

impl Bindings {
    fn parse(source: &str) -> Result<Self, BindingError> {
        let mut entries = Vec::<Binding>::new();
        let mut scope = None;
        for (index, line) in source.trim_start_matches('\u{feff}').lines().enumerate() {
            let invalid = || BindingError::Syntax { line: index + 1 };
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            scope = match line {
                "[common]" => Some(Scope::Common),
                "[play]" => Some(Scope::Play),
                "[replay]" => Some(Scope::Replay),
                _ => {
                    let scope = scope.ok_or_else(invalid)?;
                    let (action, keys) = line.split_once('=').ok_or_else(invalid)?;
                    let action = Command::parse(action.trim()).ok_or_else(invalid)?;
                    let keys = keys.trim();
                    let chords = alternatives(keys).ok_or_else(invalid)?;
                    if entries
                        .iter()
                        .any(|entry| entry.scope == scope && entry.action == action)
                    {
                        return Err(invalid());
                    }
                    entries.push(Binding {
                        scope,
                        action,
                        keys: keys.to_owned(),
                        chords,
                    });
                    Some(scope)
                }
            };
        }
        Ok(Self {
            entries,
            source: source.to_owned(),
        })
    }

    pub fn from_source(source: Option<&str>) -> Result<Self, BindingError> {
        let mut defaults = Self::parse(DEFAULT_KEY_BINDINGS)?;
        if let Some(source) = source {
            defaults.source = source.to_owned();
            for entry in Self::parse(source)?.entries {
                let Some(default) = defaults
                    .entries
                    .iter_mut()
                    .find(|default| default.scope == entry.scope && default.action == entry.action)
                else {
                    return Err(BindingError::Scope {
                        action: entry.action.key(),
                    });
                };
                if (matches!(
                    entry.action,
                    Command::WeaponGroup | Command::FuseOrHerd | Command::ChatTogglePlayer
                ) || entry.action.key().starts_with("speed") && default.chords.len() == 9)
                    && entry.chords.len() != default.chords.len()
                {
                    return Err(BindingError::Count {
                        action: entry.action.key(),
                        count: default.chords.len(),
                    });
                }
                *default = entry;
            }
        }
        defaults.validate()?;
        Ok(defaults)
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// Replace one slot, or restore the command's defaults. Keep comments,
    /// other scopes, and partial user configurations intact.
    pub fn rebind(
        &self,
        action: Command,
        local: bool,
        change: Option<(usize, Chord)>,
    ) -> Result<Self, BindingError> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.active(local) && e.action == action)
            .ok_or(BindingError::Scope {
                action: action.key(),
            })?;
        let keys = if let Some((index, chord)) = change {
            if key_token(chord.key).is_empty() || index >= entry.chords.len() {
                return Err(BindingError::EventType {
                    action: action.key(),
                });
            }
            let mut slots = entry.chords.clone();
            slots[index] = chord;
            Self::slot_tokens(slots)
        } else {
            Self::parse(DEFAULT_KEY_BINDINGS)?
                .hint(action, local)
                .unwrap()
                .to_owned()
        };
        let source = Self::patch_keys(&self.source, entry, &keys);
        Self::from_source(Some(&source))
    }

    fn slot_tokens(slots: Vec<Chord>) -> String {
        slots
            .into_iter()
            .map(Chord::token)
            .collect::<Vec<_>>()
            .join(" | ")
    }

    fn patch_keys(original: &str, entry: &Binding, keys: &str) -> String {
        let action = entry.action;
        let section = match entry.scope {
            Scope::Play => "[play]",
            Scope::Replay => "[replay]",
            Scope::Common => "[common]",
        };
        let mut source = original.to_owned();
        let mut active = false;
        let mut start = 0;
        for line in original.split_inclusive('\n') {
            let text = line.trim_start_matches('\u{feff}').trim();
            if text.starts_with('[') {
                active = text == section;
            } else if active
                && let Some((name, value)) = text.split_once('=')
                && name.trim() == action.key()
            {
                let end = start + line.trim_end().len();
                source.replace_range(end - value.trim().len()..end, keys);
                return source;
            }
            start += line.len();
        }
        let nl = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        source.push_str(&format!("{nl}{section}{nl}{} = {keys}{nl}", action.key()));
        source
    }

    fn validate(&self) -> Result<(), BindingError> {
        for local in [false, true] {
            let mut assigned = HashMap::new();
            for entry in self.entries.iter().filter(|e| e.active(local)) {
                let action = entry.action;
                for &chord in &entry.chords {
                    let suitable = match action {
                        Command::Pan => chord.pointer_button(),
                        Command::UnlockPointer
                        | Command::ImportGraphics
                        | Command::Open
                        | Command::Minimize
                        | Command::Screenshot => !chord.pointer_button() && !chord.wheel(),
                        Command::Help
                        | Command::CursorFast
                        | Command::CenterWorm
                        | Command::LockWorm => !chord.wheel(),
                        _ if action.game_key(0).is_some() => {
                            !chord.wheel() && !chord.primary_button()
                        }
                        _ => true,
                    };
                    if !suitable
                        || local
                            && chord.modifiers & ZERO_KEY_MODIFIER != 0
                            && chord.modifiers & (CTRL | ALT) == 0
                    {
                        return Err(BindingError::EventType {
                            action: action.key(),
                        });
                    }
                    // Acceleration is intentionally independent of command dispatch.
                    if action == Command::CursorFast {
                        continue;
                    }
                    if chord.key() == VK_ESCAPE
                        && chord.modifiers == 0
                        && action != Command::UnlockPointer
                    {
                        return Err(BindingError::EventType {
                            action: action.key(),
                        });
                    }
                    if let Some(first) = assigned.insert(chord, action.key()) {
                        return Err(BindingError::Conflict {
                            first,
                            second: action.key(),
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// Resolve a single replay input. The index is the position in a key range.
    pub fn replay(&self, chord: Chord) -> Option<(Command, usize)> {
        self.resolve(chord, false)
    }

    pub fn resolve(&self, mut chord: Chord, local: bool) -> Option<(Command, usize)> {
        if local && chord.modifiers & (CTRL | ALT) == 0 {
            chord.modifiers &= !ZERO_KEY_MODIFIER;
        }
        let lookup = |chord| {
            self.entries
                .iter()
                .filter(|e| e.active(local) && e.action != Command::CursorFast)
                .find_map(|entry| {
                    entry
                        .chords
                        .iter()
                        .position(|&candidate| candidate == chord)
                        .map(|index| (entry.action, index))
                })
        };
        lookup(chord).or_else(|| {
            if chord.shift() {
                chord.modifiers &= !SHIFT;
                lookup(chord).filter(|(action, _)| {
                    matches!(
                        action,
                        Command::CameraFollow
                            | Command::CameraLock
                            | Command::CenterWorm
                            | Command::LockWorm
                            | Command::PinWeaponPanel
                    ) || (local
                        && chord.modifiers == 0
                        && (action.game_key(0).is_some() || *action == Command::WeaponPanel))
                })
            } else {
                None
            }
        })
    }

    pub fn help(&self, local: bool) -> impl Iterator<Item = (&str, &str)> {
        self.entries
            .iter()
            .filter(move |e| e.active(local) && e.scope == Scope::Play)
            .chain(
                self.entries
                    .iter()
                    .filter(move |e| e.active(local) && e.scope != Scope::Play),
            )
            .map(|entry| (entry.action.key(), entry.keys.as_str()))
    }

    pub fn pan(&self, mut chord: Chord, local: bool) -> bool {
        if let Some((action, _)) = self.resolve(chord, local) {
            return action == Command::Pan;
        }
        // Ctrl may still be down from Ctrl+Home when the player starts dragging.
        chord.modifiers &= !CTRL;
        // A held cursor accelerator may also be used while starting a drag.
        if let Some(binding) = self
            .entries
            .iter()
            .find(|entry| entry.action == Command::CursorFast)
        {
            for accelerator in &binding.chords {
                chord.modifiers &= !match accelerator.key {
                    VK_SHIFT => SHIFT,
                    VK_CONTROL => CTRL,
                    VK_MENU => ALT,
                    VK_0 => ZERO_KEY_MODIFIER,
                    _ => 0,
                };
            }
        }
        self.resolve(chord, local)
            .is_some_and(|(action, _)| action == Command::Pan)
    }

    pub fn cursor_multiplier(&self, down: impl Fn(u16) -> bool) -> i32 {
        self.entries
            .iter()
            .find(|e| e.action == Command::CursorFast)
            .map_or(1, |entry| {
                entry
                    .chords
                    .iter()
                    .filter(|chord| chord.matches_held(&down))
                    .fold(1, |factor, _| (factor * 4).min(16))
            })
    }

    pub fn hint(&self, command: Command, local: bool) -> Option<&str> {
        self.entries
            .iter()
            .find(|entry| entry.active(local) && entry.action == command)
            .map(|entry| entry.keys.as_str())
    }

    pub fn hud_hints(&self, local: bool, lang: &Language) -> ow_scene::HudBindings {
        use Command::*;
        ow_scene::HudBindings {
            chat_show: self.display_hint(ChatShow, local, lang).unwrap_or_default(),
            chat_toggle_players: self.indexed_hints(ChatTogglePlayer, local, lang),
            weapon_groups: self.indexed_hints(WeaponGroup, true, lang),
        }
    }

    pub fn indexed_hints(&self, command: Command, local: bool, lang: &Language) -> Vec<String> {
        self.entries
            .iter()
            .find(|entry| entry.active(local) && entry.action == command)
            .map_or_else(Vec::new, |entry| {
                entry
                    .chords
                    .iter()
                    .map(|chord| display_binding(&chord.token(), lang))
                    .collect()
            })
    }

    pub fn display_hint(&self, command: Command, local: bool, lang: &Language) -> Option<String> {
        self.hint(command, local)
            .map(|hint| display_binding(hint, lang))
    }
}

fn key_token(key: u16) -> String {
    if (0x60..=0x69).contains(&key) {
        return format!("Numpad{}", key - 0x60);
    }
    if let Some((_, name)) = EXTRA_KEYS.iter().find(|(code, _)| *code == key) {
        return name.to_string();
    }
    if (VK_F1..VK_F1 + 12).contains(&key) {
        return format!("F{}", key - VK_F1 + 1);
    }
    if let Some(ch) = char::from_u32(u32::from(key))
        && (ch.is_ascii_uppercase() || ch.is_ascii_digit())
    {
        return ch.to_string();
    }
    let names = [
        "Shift",
        "Ctrl",
        "Alt",
        "Space",
        "Left",
        "Right",
        "Up",
        "Down",
        "Enter",
        "Backspace",
        "Tab",
        "Escape",
        "Pause/Break",
        "Insert",
        "Delete",
        "Home",
        "End",
        "Page Up",
        "Page Down",
        "Scroll Lock",
        "Grave",
        "Minus",
        "Plus",
        "Numpad Plus",
        "Numpad Minus",
        "Comma",
        "Period",
        "Left Mouse Button",
        "Middle Mouse Button",
        "Right Mouse Button",
        "Wheel Up",
        "Wheel Down",
    ];
    names
        .into_iter()
        .find(|name| key_code(name) == Some(key))
        .unwrap_or_default()
        .into()
}

pub fn display_binding(binding: &str, lang: &Language) -> String {
    fn label(name: &str, lang: &Language) -> String {
        let name = name.trim();
        let id = match key_code(name) {
            Some(VK_SPACE) => "space",
            Some(VK_LEFT) => "left",
            Some(VK_RIGHT) => "right",
            Some(VK_UP) => "up",
            Some(VK_DOWN) => "down",
            Some(VK_SHIFT) => "shift",
            Some(VK_MENU) => "alt",
            Some(VK_CONTROL) => "ctrl",
            Some(VK_BACK) => "backspace",
            Some(VK_RETURN) => "enter",
            Some(VK_ESCAPE) => "escape",
            Some(VK_TAB) => "tab",
            Some(VK_OEM_PLUS) => "plus",
            Some(VK_OEM_MINUS) => "minus",
            Some(VK_OEM_COMMA) => "comma",
            Some(VK_OEM_PERIOD) => "period",
            Some(VK_PAUSE) => "pause",
            Some(VK_END) => "end",
            Some(VK_HOME) => "home",
            Some(VK_INSERT) => "insert",
            Some(VK_DELETE) => "delete",
            Some(VK_PRIOR) => "page_up",
            Some(VK_NEXT) => "page_down",
            Some(VK_SCROLL) => "scroll_lock",
            Some(VK_OEM_3) => "grave",
            Some(VK_ADD) => "numpad_plus",
            Some(VK_SUBTRACT) => "numpad_minus",
            Some(VK_LBUTTON) => "mouse_left",
            Some(VK_MBUTTON) => "mouse_middle",
            Some(VK_RBUTTON) => "mouse_right",
            Some(WHEEL_UP) => "wheel_up",
            Some(WHEEL_DOWN) => "wheel_down",
            _ => return name.to_owned(),
        };
        let key = format!("control_key.{id}");
        let text = lang.text(&key);
        if text.is_empty() {
            name.to_owned()
        } else {
            text.to_owned()
        }
    }
    binding
        .split('|')
        .map(|alternative| {
            alternative
                .split('+')
                .map(|part| {
                    if let Some((a, b)) = part.split_once('-') {
                        format!("{}–{}", label(a, lang), label(b, lang))
                    } else {
                        label(part, lang)
                    }
                })
                .collect::<Vec<_>>()
                .join(" + ")
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn button_down(key: u16, buttons: u16) -> bool {
        let flag = match key {
            VK_LBUTTON => 1,
            VK_RBUTTON => 2,
            VK_SHIFT => 4,
            VK_CONTROL => 8,
            VK_MBUTTON => 16,
            _ => 0,
        };
        buttons & flag != 0
    }

    #[test]
    fn rebind_preserves_partial_files_and_other_modes() {
        let source = "\u{feff}# notes\r\n[play]\r\nhelp = Ctrl + J\r\n[replay]\r\nhelp = F1\r\n";
        let keys = Bindings::from_source(Some(source)).unwrap();
        let k = Chord::from_key(0x4b, false, true, false, false);
        let keys = keys.rebind(Command::Help, true, Some((0, k))).unwrap();
        assert_eq!(keys.source(), source.replace("Ctrl + J", "Ctrl + K"));
        assert_eq!(keys.resolve(k, true), Some((Command::Help, 0)));
        assert_eq!(keys.hint(Command::Help, false), Some("F1"));
        let keys = keys
            .rebind(Command::WeaponGroup, true, Some((4, k)))
            .err()
            .unwrap();
        assert!(matches!(keys, BindingError::Conflict { .. }));
    }

    #[test]
    fn range_slots_round_trip_without_changing_their_neighbours() {
        let keys = Bindings::from_source(Some("# partial")).unwrap();
        let key = Chord::from_key(0x62, false, false, false, false);
        let changed = keys
            .rebind(Command::WeaponGroup, true, Some((4, key)))
            .unwrap();
        let loaded = Bindings::from_source(Some(changed.source())).unwrap();
        assert_eq!(loaded.resolve(key, true), Some((Command::WeaponGroup, 4)));
        assert_eq!(
            loaded.indexed_hints(Command::WeaponGroup, true, Language::english())[5],
            "F6"
        );
        let reset = loaded.rebind(Command::WeaponGroup, true, None).unwrap();
        assert_eq!(reset.hint(Command::WeaponGroup, true), Some("F1-F12"));
        assert_eq!(reset.resolve(key, true), None);
    }

    #[test]
    fn overlays_work_for_windows_and_browser_physical_keys() {
        let map =
            Bindings::from_source(Some("\u{feff}[replay]\nhelp = Q\n[play]\nfire = C\n")).unwrap();
        let code = |code| Chord::from_browser_code(code, false, false, false, false).unwrap();
        assert_eq!(map.replay(code("KeyQ")), Some((Command::Help, 0)));
        assert_eq!(map.replay(code("F1")), None);
        assert_eq!(map.resolve(code("KeyC"), true), Some((Command::Fire, 0)));
        let names = map.indexed_hints(Command::WeaponGroup, true, Language::english());
        assert_eq!(names, (1..=12).map(|n| format!("F{n}")).collect::<Vec<_>>());
    }

    #[test]
    fn unlock_pointer_uses_the_configured_binding_and_localized_key_label() {
        let defaults = Bindings::from_source(None).unwrap();
        let changed = Bindings::from_source(Some("[common]\nunlock_pointer = U")).unwrap();
        let escape = chords("Escape").unwrap()[0];
        let custom = chords("U").unwrap()[0];
        let language = Language::from_source(
            "control_key.escape=Échap\ntoolbar.pointer_unlock=· Commandes du lecteur",
        )
        .unwrap();
        for local in [false, true] {
            assert_eq!(
                defaults.resolve(escape, local),
                Some((Command::UnlockPointer, 0))
            );
            assert_eq!(
                changed.resolve(custom, local),
                Some((Command::UnlockPointer, 0))
            );
            assert_eq!(changed.resolve(escape, local), None);
            assert_eq!(
                defaults
                    .display_hint(Command::UnlockPointer, local, Language::english())
                    .as_deref(),
                Some("Esc")
            );
            assert_eq!(
                defaults
                    .display_hint(Command::UnlockPointer, local, &language)
                    .as_deref(),
                Some("Échap")
            );
            assert_eq!(
                changed
                    .display_hint(Command::UnlockPointer, local, &language)
                    .as_deref(),
                Some("U")
            );
        }
        assert_eq!(
            language.text("toolbar.pointer_unlock"),
            "· Commandes du lecteur"
        );
    }

    #[test]
    fn invalid_event_classes_and_conflicting_bindings_are_rejected() {
        for (src, action) in [
            ("[replay]\npan = B", "pan"),
            ("[common]\ncursor_fast = Wheel Up", "cursor_fast"),
            ("[play]\nfire = Wheel Up", "fire"),
        ] {
            assert_eq!(
                Bindings::from_source(Some(src)).err(),
                Some(BindingError::EventType { action })
            );
        }
        let repeated = "[replay]\nhelp = P";
        assert!(matches!(
            Bindings::from_source(Some(repeated)),
            Err(BindingError::Conflict { .. })
        ));
        assert!(Bindings::from_source(Some("[game]\nunknown = B")).is_err());
        assert!(Bindings::from_source(Some("[common]\nunknown = B")).is_err());
    }

    #[test]
    fn cursor_speed_uses_the_modifiers_of_each_move() {
        let bindings = Bindings::from_source(None).unwrap();
        for (buttons, factor) in [(0, 1), (4, 4), (16, 4), (20, 16), (21, 16), (1, 1), (0, 1)] {
            assert_eq!(
                bindings.cursor_multiplier(|key| button_down(key, buttons)),
                factor
            );
        }
    }

    #[test]
    fn holding_ctrl_after_home_still_allows_dragging() {
        let bindings = Bindings::from_source(None).unwrap();
        for modifiers in [CTRL, CTRL | SHIFT] {
            let chord = Chord {
                key: VK_LBUTTON,
                modifiers,
            };
            assert!(bindings.pan(chord, false));
            assert!(!bindings.pan(chord, true));
        }
    }

    #[test]
    fn local_defaults_cover_gameplay_and_shared_shortcuts() {
        use Command::*;
        let bindings = Bindings::from_source(None).unwrap();
        for (name, cmd) in [
            ("Shift", LockFacing),
            ("Shift + Right", MoveRight),
            ("Down", AimDown),
            ("Enter", Jump),
            ("Backspace", VerticalJump),
            ("Tab", NextWorm),
            ("Grave", Utilities),
            ("Pause/Break", Screenshot),
            ("Alt + Pause", Mapshot),
            ("Shift + Escape", Minimize),
            ("Insert", Background),
            ("Home", CenterWorm),
            ("Shift + Home", CenterWorm),
            ("Ctrl + Shift + Home", LockWorm),
            ("Shift + Scroll Lock", CameraFollow),
            ("Ctrl + Shift + Scroll Lock", CameraLock),
            ("Ctrl + Home", LockWorm),
            ("Scroll Lock", CameraFollow),
            ("Ctrl + Scroll Lock", CameraLock),
            ("Page Down", ChatShow),
            ("Page Up", ChatHide),
            ("Ctrl + Up", ChatShrink),
            ("Ctrl + Down", ChatGrow),
            ("Ctrl + Page Up", ChatUnlock),
            ("Ctrl + Page Down", ChatLock),
            ("Delete", WormInfo),
            ("Alt + Delete", WormInfoOpacity),
            ("Shift + Delete", TeamStatusAutohide),
            ("T", Thought),
            ("Minus", BounceMin),
            ("Shift + Plus", BounceMax),
        ] {
            assert_eq!(
                bindings.resolve(chords(name).unwrap()[0], true),
                Some((cmd, 0)),
                "{name}"
            );
        }
        for (keys, cmd) in [("F1-F12", WeaponGroup), ("1-9 | 0", FuseOrHerd)] {
            for (i, key) in alternatives(keys).unwrap().into_iter().enumerate() {
                assert_eq!(bindings.resolve(key, true), Some((cmd, i)));
            }
        }
    }

    #[test]
    fn local_keys_replace_transport_and_keep_shared_commands() {
        let bindings = Bindings::from_source(None).unwrap();
        for (name, replay, local, index) in [
            ("Left", Command::Back, Command::MoveLeft, 0),
            ("Up", Command::SpeedUp, Command::AimUp, 0),
            ("Space", Command::NextTurn, Command::Fire, 0),
            ("R", Command::Restart, Command::ReplayShot, 0),
            ("F1", Command::Help, Command::WeaponGroup, 0),
            ("F11", Command::Fullscreen, Command::WeaponGroup, 10),
            ("4", Command::Speed, Command::FuseOrHerd, 3),
            ("Ctrl + P", Command::TakeOver, Command::TakeOver, 0),
            (
                "Right Mouse Button",
                Command::WeaponPanel,
                Command::WeaponPanel,
                0,
            ),
            (
                "Ctrl + Right Mouse Button",
                Command::PinWeaponPanel,
                Command::PinWeaponPanel,
                0,
            ),
        ] {
            let chord = chords(name).unwrap()[0];
            assert_eq!(bindings.replay(chord).unwrap().0, replay);
            assert_eq!(bindings.resolve(chord, true), Some((local, index)));
        }
        for name in ["End", "Ctrl + Left", "S", "Period", "Comma", "M"] {
            assert_eq!(bindings.resolve(chords(name).unwrap()[0], true), None);
        }
        assert_eq!(
            bindings.resolve(chords("Shift + Left").unwrap()[0], true),
            Some((Command::MoveLeft, 0))
        );
    }

    #[test]
    fn left_drag_is_reserved_for_replays() {
        let bindings = Bindings::from_source(None).unwrap();
        for local in [false, true] {
            for (name, expected) in [
                ("Left Mouse Button", !local),
                ("Middle Mouse Button", true),
                ("Ctrl + Middle Mouse Button", true),
                ("Right Mouse Button", false),
            ] {
                let chord = chords(name).unwrap()[0];
                assert_eq!(bindings.pan(chord, local), expected);
            }
        }
        assert_eq!(bindings.cursor_multiplier(|k| k == VK_MBUTTON), 4);
    }
}
