//! Keys sent to the game. Every function here runs because of ONE player action (a hotkey or a menu choice)
//! and only while the game is focused: one key press = one action, as GGG requires.

use std::thread::sleep;
use std::time::Duration;

use pover_core::hotkey::Accelerator;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};

pub const VK_SHIFT: u32 = 0x10;
pub const VK_CONTROL: u32 = 0x11;
pub const VK_MENU: u32 = 0x12;
pub const VK_RETURN: u32 = 0x0D;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_CAPITAL: u32 = 0x14;

/// Presses or releases a key, with both the virtual code and the scan code (like a real keyboard).
fn key(vk: u32, up: bool) {
    let scan = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC) } as u16;
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk as u16),
                wScan: scan,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
}

fn down(vk: u32) {
    key(vk, false);
}

fn up(vk: u32) {
    key(vk, true);
}

/// Only reads whether a key is down right now (does not capture or block it).
pub fn is_key_down(vk: u32) -> bool {
    (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
}

/// Whether a key was down when the key message Pover's window is handling came (the window's own view of the
/// keyboard: only reads it). Recording a hotkey in Settings uses it, while Pover is in front.
pub fn was_key_down(vk: u32) -> bool {
    (unsafe { GetKeyState(vk as i32) } as u16 & 0x8000) != 0
}

/// Releases the modifiers of the hotkey that triggered us, so the game does not see Alt+Enter or Ctrl+Alt+V.
fn release_modifiers(held: Option<&Accelerator>) {
    if let Some(a) = held {
        if a.ctrl {
            up(VK_CONTROL);
        }
        if a.alt {
            up(VK_MENU);
        }
        if a.shift {
            up(VK_SHIFT);
        }
    }
}

/// Omnikey and price check: ONE Ctrl+Alt+C to copy the item under the cursor (advanced text). Blocks for ~75 ms:
/// call it off the UI thread. The release is spaced out because the game sometimes ignores an instant release.
///
/// Ctrl and Alt the player is still holding (the hotkey's own, Ctrl+Alt+D or Alt+E) are left alone: pressing and
/// releasing them here told Windows they were up while the player held them, so the next press of the hotkey's key
/// (another item, the modifiers still held) reached the game as a bare D or E and the check did nothing. Shift is
/// let go (Ctrl+Alt+Shift+C is not the game's copy).
pub fn send_advanced_copy() {
    let mut held_ctrl = is_key_down(VK_CONTROL);
    let mut held_alt = is_key_down(VK_MENU);
    if is_key_down(VK_SHIFT) {
        up(VK_SHIFT);
    }
    if !held_ctrl {
        down(VK_CONTROL);
        sleep(Duration::from_millis(8));
    }
    if !held_alt {
        down(VK_MENU);
        sleep(Duration::from_millis(8));
    }
    // The player let go of a modifier meanwhile (a quick tap of the hotkey): the copy needs both, so press it here.
    if held_ctrl && !is_key_down(VK_CONTROL) {
        down(VK_CONTROL);
        held_ctrl = false;
    }
    if held_alt && !is_key_down(VK_MENU) {
        down(VK_MENU);
        held_alt = false;
    }
    down(b'C' as u32);
    // Longer than a frame at 60 fps: a game that looks at the keys once a frame sees it.
    sleep(Duration::from_millis(25));
    up(b'C' as u32);
    sleep(Duration::from_millis(20));
    if !held_alt {
        up(VK_MENU);
        sleep(Duration::from_millis(10));
    }
    if !held_ctrl {
        up(VK_CONTROL);
    }
    log::debug!("copy keys sent (Ctrl held: {held_ctrl}, Alt held: {held_alt})");
}

/// Chat macro: Enter, Ctrl+V, Enter. Opens the chat, pastes the command we put in the clipboard and sends it.
pub fn send_chat_paste(held: Option<&Accelerator>) {
    release_modifiers(held);
    down(VK_RETURN);
    up(VK_RETURN);
    down(VK_CONTROL);
    down(b'V' as u32);
    up(b'V' as u32);
    up(VK_CONTROL);
    down(VK_RETURN);
    up(VK_RETURN);
}

/// Ctrl + one key (Ctrl+F then Ctrl+V in the stash/vendor search after a quick-regex choice).
pub fn send_ctrl_tap(vk: u32) {
    down(VK_CONTROL);
    down(vk);
    up(vk);
    up(VK_CONTROL);
}

/// Forwards one key the player pressed (a short ESC tap goes to the game as a normal ESC).
pub fn send_key_tap(vk: u32) {
    down(vk);
    up(vk);
}
