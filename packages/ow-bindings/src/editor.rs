// SPDX-License-Identifier: 0BSD
use super::{
    Binding, BindingError, Bindings, Chord, Command, Command::*, Language, display_binding,
};

const GROUPS: &[(&str, &[Command])] = &[
    (
        "controls.main",
        &[
            MoveLeft,
            MoveRight,
            AimUp,
            AimDown,
            Jump,
            VerticalJump,
            Fire,
            NextWorm,
            LockFacing,
            WeaponGroup,
            Utilities,
        ],
    ),
    (
        "controls.transport",
        &[
            TakeOver,
            PlayPause,
            NextTurn,
            Back,
            Forward,
            FrameBack,
            FrameForward,
            ReplayStart,
            ReplayEnd,
            Bookmark,
            Restart,
            ClearBookmark,
            PauseStep,
        ],
    ),
    (
        "controls.extra",
        &[
            ReplayShot,
            FuseOrHerd,
            BounceMin,
            BounceMax,
            Thought,
            WeaponPanel,
            PinWeaponPanel,
        ],
    ),
    (
        "controls.rates",
        &[
            SpeedUp,
            SpeedDown,
            Speed,
            SpeedFast,
            SpeedSlow,
            SpeedVerySlow,
        ],
    ),
    (
        "controls.camera",
        &[
            UnlockPointer,
            Pan,
            ZoomIn,
            ZoomOut,
            CenterWorm,
            LockWorm,
            CameraFollow,
            CameraLock,
            CursorFast,
        ],
    ),
    (
        "controls.interface",
        &[
            Hud,
            Background,
            WormInfo,
            WormInfoOpacity,
            TeamStatusAutohide,
            ExtraInfo,
            Interpolation,
            Graphics,
            Fullscreen,
            Help,
        ],
    ),
    (
        "controls.chat",
        &[
            ChatShow,
            ChatHide,
            ChatTogglePlayer,
            ChatShrink,
            ChatGrow,
            ChatLock,
            ChatUnlock,
        ],
    ),
    (
        "controls.files",
        &[Open, SaveMap, ImportGraphics, Mapshot, Screenshot, Minimize],
    ),
];

/// The two slots before the exchange, in the order selected by the user.
pub struct SwapPreview {
    pub actions: [String; 2],
    pub keys: [String; 2],
}

impl Bindings {
    /// Stage a complete, validated edit. Hosts must confirm a swap before saving.
    pub fn prepare_edit(
        &self,
        action: Command,
        local: bool,
        change: Option<(usize, Chord)>,
        lang: &Language,
    ) -> Result<(Self, Option<SwapPreview>), BindingError> {
        let conflict = match self.rebind(action, local, change) {
            Ok(next) => return Ok((next, None)),
            Err(err @ BindingError::Conflict { .. }) => err,
            Err(err) => return Err(err),
        };
        let Some((index, wanted)) = change else {
            return Err(conflict);
        };
        // The first pass already checked the target slot and key type.
        let target = self
            .entries
            .iter()
            .find(|e| e.action == action && e.active(local))
            .unwrap();
        let original = target.chords[index];
        let mut owners = self.entries.iter().filter_map(|other| {
            if other.action == CursorFast
                || ![false, true]
                    .into_iter()
                    .any(|mode| target.active(mode) && other.active(mode))
            {
                return None;
            }
            other
                .chords
                .iter()
                .position(|&c| c == wanted)
                .map(|i| (other, i))
        });
        let Some((other, slot)) = owners.next() else {
            return Err(conflict);
        };
        // A shared command may collide with two independent mode-specific slots.
        if owners.next().is_some() {
            return Err(conflict);
        }
        let mut slots = target.chords.clone();
        let source = if std::ptr::eq(target, other) {
            slots.swap(index, slot);
            Self::patch_keys(&self.source, target, &Self::slot_tokens(slots))
        } else {
            slots[index] = wanted;
            let source = Self::patch_keys(&self.source, target, &Self::slot_tokens(slots));
            let mut swapped = other.chords.clone();
            swapped[slot] = original;
            Self::patch_keys(&source, other, &Self::slot_tokens(swapped))
        };
        // Validate both scopes together, including restrictions on mouse buttons.
        let next = Self::from_source(Some(&source))?;
        let label = |entry: &Binding, i: usize| {
            let id = if entry.action == Interpolation {
                "controls.interpolation".to_owned()
            } else {
                entry.action.description_key()
            };
            let mut name = lang.text(&id).to_owned();
            if entry.chords.len() > 1 {
                name = format!("#{} · {name}", i + 1);
            }
            if !entry.active(local) {
                let mode = lang.text(if local {
                    "controls.replay"
                } else {
                    "controls.gameplay"
                });
                name = format!("{mode} · {name}");
            }
            name
        };
        Ok((
            next,
            Some(SwapPreview {
                actions: [label(target, index), label(other, slot)],
                keys: [original, wanted].map(|key| display_binding(&key.token(), lang)),
            }),
        ))
    }

    /// Both hosts use the same group order. The browser hides unsupported commands.
    pub fn grouped(
        &self,
        local: bool,
    ) -> impl Iterator<Item = (&'static str, Command, &str, usize)> {
        GROUPS.iter().flat_map(move |&(group, actions)| {
            actions.iter().filter_map(move |&action| {
                let entry = self
                    .entries
                    .iter()
                    .find(|e| e.action == action && e.active(local))?;
                Some((group, action, entry.keys.as_str(), entry.chords.len()))
            })
        })
    }
}

impl BindingError {
    pub fn editor_message(&self, action: Command, lang: &Language) -> String {
        match *self {
            Self::Conflict { first, second } => {
                let other = if first == action.key() { second } else { first };
                let id = match Command::parse(other) {
                    Some(Interpolation) => "controls.interpolation".to_owned(),
                    Some(cmd) => cmd.description_key(),
                    None => return self.localized(lang),
                };
                lang.message("controls.assigned", &[("action", lang.text(&id))])
            }
            Self::EventType { .. } => lang.text("controls.unsupported").into(),
            _ => self.localized(lang),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(name: &str) -> Chord {
        Chord::from_browser_code(name, false, false, false, false).unwrap()
    }

    #[test]
    fn swap_is_staged_and_reloads_both_slots() {
        let bindings =
            Bindings::from_source(Some("# custom\r\n[play]\r\nmove_left = A\r\n")).unwrap();
        let (next, swap) = bindings
            .prepare_edit(MoveLeft, true, Some((0, key("Space"))), Language::english())
            .unwrap();
        assert_eq!(swap.unwrap().keys, ["A", "Space"]);
        assert_eq!(bindings.resolve(key("Space"), true), Some((Fire, 0)));
        assert_eq!(bindings.resolve(key("KeyA"), true), Some((MoveLeft, 0)));
        let saved = Bindings::from_source(Some(next.source())).unwrap();
        assert_eq!(saved.resolve(key("Space"), true), Some((MoveLeft, 0)));
        assert_eq!(saved.resolve(key("KeyA"), true), Some((Fire, 0)));
        assert_eq!(saved.resolve(key("Space"), false), Some((NextTurn, 0)));
        assert!(next.source().starts_with("# custom\r\n"));
    }

    #[test]
    fn indexed_swap_changes_only_the_two_positions() {
        let b = Bindings::from_source(None).unwrap();
        let (next, swap) = b
            .prepare_edit(WeaponGroup, true, Some((2, key("F5"))), Language::english())
            .unwrap();
        assert!(swap.is_some());
        assert_eq!(next.resolve(key("F3"), true), Some((WeaponGroup, 4)));
        assert_eq!(next.resolve(key("F5"), true), Some((WeaponGroup, 2)));
        assert_eq!(next.resolve(key("F4"), true), Some((WeaponGroup, 3)));
        let (next, swap) = next
            .prepare_edit(Fire, true, Some((0, key("F3"))), Language::english())
            .unwrap();
        assert!(swap.is_some());
        assert_eq!(next.resolve(key("Space"), true), Some((WeaponGroup, 4)));
        assert_eq!(next.resolve(key("F3"), true), Some((Fire, 0)));
    }

    #[test]
    fn incompatible_or_ambiguous_swap_is_never_offered() {
        let b = Bindings::from_source(None).unwrap();
        let lang = Language::english();
        assert!(
            b.prepare_edit(MoveLeft, true, Some((0, key("PointerMiddle"))), lang)
                .is_err()
        );
        assert!(
            b.prepare_edit(ChatShow, true, Some((0, key("Space"))), lang)
                .is_err()
        );
        assert!(
            b.prepare_edit(MoveLeft, true, Some((0, key("KeyA"))), lang)
                .unwrap()
                .1
                .is_none()
        );
    }
}
