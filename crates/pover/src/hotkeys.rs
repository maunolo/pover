//! Global hotkeys on a dedicated thread with its own message loop (`RegisterHotKey`).
//!
//! The app decides which keys are bound at any moment (only while the game is focused; digits only while a
//! menu is open) and hands the full set to [`Hotkeys::set`]. Windows refuses a combination another program
//! already owns; those are reported in [`Hotkeys::conflicts`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use pover_core::hotkey::Accelerator;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_USER,
};

use crate::win32::input::{VK_ESCAPE, send_key_tap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    GuidePrev,
    GuideNext,
    TimerPause,
    ToggleHud,
    Omnikey,
    Hideout,
    MacroMenu,
    RegexMenu,
    /// Price check that closes when the mouse moves away / that stays open.
    PriceCheck,
    PriceCheckLocked,
    /// Held: prices over the stash tab.
    StashPrices,
    Escape,
    /// 1–9 while a menu is open.
    MenuDigit(u8),
    MenuUp,
    MenuDown,
    MenuEnter,
    /// The build guide's step card; Q and E while the pointer is on it.
    BuildStep,
    BuildStepPrev,
    BuildStepNext,
}

const MSG_APPLY: u32 = WM_APP + 1;
const MSG_PASS_ESCAPE: u32 = WM_APP + 2;

type Binding = (Accelerator, HotkeyAction);

struct Shared {
    pending: Option<Vec<Binding>>,
    conflicts: Vec<String>,
}

pub struct Hotkeys {
    thread_id: u32,
    shared: Arc<Mutex<Shared>>,
    current: Mutex<Vec<Binding>>,
}

impl Hotkeys {
    /// Starts the hotkey thread. `on_press` runs on that thread for every hotkey press.
    pub fn spawn(on_press: impl Fn(HotkeyAction) + Send + 'static) -> Self {
        let shared = Arc::new(Mutex::new(Shared { pending: None, conflicts: Vec::new() }));
        let (id_tx, id_rx) = mpsc::channel();
        let thread_shared = shared.clone();
        thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || run(thread_shared, id_tx, on_press))
            .expect("hotkey thread");
        let thread_id = id_rx.recv().unwrap_or(0);
        Self { thread_id, shared, current: Mutex::new(Vec::new()) }
    }

    /// Replaces the bound keys. Cheap when nothing changed.
    pub fn set(&self, bindings: Vec<Binding>) {
        let mut current = self.current.lock().unwrap();
        if *current == bindings {
            return;
        }
        *current = bindings.clone();
        self.shared.lock().unwrap().pending = Some(bindings);
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, MSG_APPLY, WPARAM(0), LPARAM(0));
        }
    }

    /// Hotkeys Windows refused (another program owns them), as text.
    pub fn conflicts(&self) -> Vec<String> {
        self.shared.lock().unwrap().conflicts.clone()
    }

    /// Lets one ESC through to the game: unbinds ESC, taps it, binds it again.
    pub fn pass_escape(&self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, MSG_PASS_ESCAPE, WPARAM(0), LPARAM(0));
        }
    }
}

fn modifiers(a: &Accelerator) -> HOT_KEY_MODIFIERS {
    let mut m = MOD_NOREPEAT;
    if a.ctrl {
        m |= MOD_CONTROL;
    }
    if a.alt {
        m |= MOD_ALT;
    }
    if a.shift {
        m |= MOD_SHIFT;
    }
    m
}

/// The same key twice: only the first counts.
fn first_of_each(bindings: Vec<Binding>) -> Vec<Binding> {
    let mut out: Vec<Binding> = Vec::with_capacity(bindings.len());
    for b in bindings {
        if out.iter().all(|(a, _)| *a != b.0) {
            out.push(b);
        }
    }
    out
}

fn run(shared: Arc<Mutex<Shared>>, id_tx: mpsc::Sender<u32>, on_press: impl Fn(HotkeyAction)) {
    let mut msg = MSG::default();
    unsafe {
        // Creates this thread's message queue before anyone posts to it.
        let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
        let _ = id_tx.send(GetCurrentThreadId());
    }
    // Registered id → (accelerator, action).
    let mut bound: HashMap<i32, Binding> = HashMap::new();
    let mut next_id = 1;

    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        match msg.message {
            WM_HOTKEY => {
                if let Some((_, action)) = bound.get(&(msg.wParam.0 as i32)) {
                    on_press(*action);
                }
            }
            MSG_APPLY => {
                let Some(wanted) = shared.lock().unwrap().pending.take() else {
                    continue;
                };
                let mut conflicts = Vec::new();
                // The benchmark's Pover runs beside the player's game: it takes no key.
                #[cfg(debug_assertions)]
                let wanted = if crate::bench::capturing() { Vec::new() } else { wanted };
                let wanted = first_of_each(wanted);
                // Only what changed: a key that stays bound is never let go, not even for a moment (a popup opening
                // binds ESC; a press at that moment went to the game, or came with an id no longer known).
                bound.retain(|id, binding| {
                    let keep = wanted.contains(binding);
                    if !keep {
                        unsafe {
                            let _ = UnregisterHotKey(None, *id);
                        }
                    }
                    keep
                });
                for (acc, action) in wanted {
                    if bound.values().any(|(a, _)| *a == acc) {
                        continue;
                    }
                    let id = next_id;
                    next_id = if next_id >= 0xBFFF { 1 } else { next_id + 1 };
                    match unsafe { RegisterHotKey(None, id, modifiers(&acc), acc.vk) } {
                        Ok(()) => {
                            bound.insert(id, (acc, action));
                        }
                        Err(err) => {
                            log::warn!("hotkey {} refused ({err}): another program may use it", acc.label());
                            conflicts.push(acc.label());
                        }
                    }
                }
                shared.lock().unwrap().conflicts = conflicts;
            }
            MSG_PASS_ESCAPE => {
                let esc = bound
                    .iter()
                    .find(|(_, (a, _))| a.vk == VK_ESCAPE && !a.ctrl && !a.alt && !a.shift)
                    .map(|(id, b)| (*id, *b));
                match esc {
                    Some((id, (acc, _))) => unsafe {
                        let _ = UnregisterHotKey(None, id);
                        send_key_tap(VK_ESCAPE);
                        // Give the injected key time to reach the game before ESC is ours again.
                        thread::sleep(Duration::from_millis(60));
                        if RegisterHotKey(None, id, modifiers(&acc), acc.vk).is_err() {
                            bound.remove(&id);
                        }
                    },
                    None => send_key_tap(VK_ESCAPE),
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_set_twice_keeps_its_first_action() {
        let (f6, f7) = (Accelerator::key(0x75), Accelerator::key(0x76));
        let list = vec![(f6, HotkeyAction::RegexMenu), (f7, HotkeyAction::StashPrices), (f6, HotkeyAction::ToggleHud)];
        assert_eq!(first_of_each(list), [(f6, HotkeyAction::RegexMenu), (f7, HotkeyAction::StashPrices)]);
    }
}
