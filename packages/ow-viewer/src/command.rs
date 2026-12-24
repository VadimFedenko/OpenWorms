// SPDX-License-Identifier: 0BSD
use super::{GraphicsPack, Presentation, RoundWorld, SpeedShortcut};
use ow_bindings::Command;

/// Host work left after applying a binding. Held game keys and native window
/// actions are routed separately by the host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandEffect {
    None,
    Transport,
    Speed,
    ShotReview,
    ModeSwitch,
}

impl<
    G: GraphicsPack,
    W: std::ops::DerefMut<Target = RoundWorld>,
    R: std::ops::Deref<Target = ow_formats::Replay>,
> Presentation<G, W, R>
{
    pub fn dispatch_command(
        &mut self,
        action: Command,
        index: usize,
        seek_step: usize,
        shift: bool,
    ) -> CommandEffect {
        use Command::*;
        let at = self.seek_origin();
        match action {
            TakeOver => {
                if self.playing_locally() {
                    self.return_to_replay();
                } else if !self.take_over() {
                    return CommandEffect::None;
                }
                return CommandEffect::ModeSwitch;
            }
            ReplayShot => {
                if self.toggle_shot_replay() {
                    self.clock_mut().pause(false);
                    return CommandEffect::ShotReview;
                }
            }
            PlayPause => self.toggle_playback(),
            NextTurn => self.skip_turn(),
            Bookmark => self.set_bookmark(Some(self.position())),
            ClearBookmark => self.set_bookmark(None),
            Restart => self.restart_from_bookmark(),
            PauseStep => self.pause_step(at),
            Speed | SpeedFast | SpeedSlow | SpeedVerySlow => {
                let mode = match action {
                    Speed => SpeedShortcut::Normal,
                    SpeedFast => SpeedShortcut::Fast,
                    SpeedSlow => SpeedShortcut::Slow,
                    _ => SpeedShortcut::VerySlow,
                };
                self.clock_mut().set_shortcut_rate(index, mode);
                self.clock_mut().pause(false);
            }
            SpeedUp => self.clock_mut().faster(),
            SpeedDown => self.clock_mut().slower(),
            Back => {
                self.request_seek(at.saturating_sub(seek_step));
            }
            Forward => {
                self.request_seek(at.saturating_add(seek_step));
            }
            FrameBack => {
                self.clock_mut().pause(true);
                self.request_seek(at.saturating_sub(1));
            }
            FrameForward => {
                self.clock_mut().pause(true);
                self.request_seek(at.saturating_add(1));
            }
            ReplayStart => {
                self.request_seek(0);
            }
            ReplayEnd => {
                self.request_end();
            }
            ChatShow | ChatHide => self.set_chat_visible(action == ChatShow),
            ChatGrow | ChatShrink => self.resize_chat(if action == ChatGrow { 1 } else { -1 }),
            ChatLock | ChatUnlock => self.lock_chat(action == ChatLock),
            ChatTogglePlayer => {
                if let Some(chat) = self.chat_ui() {
                    chat.toggle(index);
                }
            }
            WeaponPanel | PinWeaponPanel => {
                self.camera_pan_button(false);
                if action == WeaponPanel {
                    self.toggle_inventory();
                } else {
                    self.toggle_inventory_pin();
                }
            }
            CameraFollow | CameraLock => self.camera_follow(action == CameraLock, shift),
            WormInfo => self.cycle_worm_info(),
            WormInfoOpacity => self.toggle_worm_info_opacity(),
            TeamStatusAutohide => self.toggle_team_status_autohide(),
            ExtraInfo => self.toggle_extra_info(),
            Hud => self.toggle_hud(),
            ZoomIn | ZoomOut => {
                let view = self.viewport();
                self.zoom(
                    if action == ZoomIn { 1 } else { -1 },
                    ((view.width / 2) as i32, (view.height / 2) as i32),
                );
            }
            _ => {}
        }
        match action {
            PlayPause | NextTurn | Restart | PauseStep | Back | Forward | FrameBack
            | FrameForward | ReplayStart | ReplayEnd => CommandEffect::Transport,
            Speed | SpeedFast | SpeedSlow | SpeedVerySlow | SpeedUp | SpeedDown => {
                CommandEffect::Speed
            }
            _ => CommandEffect::None,
        }
    }
}
