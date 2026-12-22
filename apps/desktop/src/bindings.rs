// SPDX-License-Identifier: 0BSD
pub use ow_bindings::{Bindings, Chord, Command, WHEEL_DOWN, WHEEL_UP};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

pub fn current_chord(key: u16) -> Chord {
    let held = |key| unsafe { GetKeyState(key as i32) < 0 };
    Chord::from_key(
        key,
        held(VK_SHIFT),
        held(VK_CONTROL),
        held(VK_MENU),
        held(VK_0),
    )
}

pub fn cursor_multiplier(bindings: &Bindings, buttons: u16) -> i32 {
    bindings.cursor_multiplier(|key| match key {
        VK_LBUTTON => buttons & 0x01 != 0,
        VK_RBUTTON => buttons & 0x02 != 0,
        VK_SHIFT => buttons & 0x04 != 0,
        VK_CONTROL => buttons & 0x08 != 0,
        VK_MBUTTON => buttons & 0x10 != 0,
        key if key <= 0xff => unsafe { GetKeyState(key as i32) < 0 },
        _ => false,
    })
}
