use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy)]
pub enum AppSignal {
    ToggleVisibility,
    Quit,
}

pub const WINDOW_TITLE: &str = "QuickNotes";

pub struct HotkeyController {
    mods: Arc<AtomicU32>,
    vk: Arc<AtomicU32>,
    dirty: Arc<AtomicBool>,
}

impl HotkeyController {
    pub fn update(&self, mods: u32, vk: u32) {
        self.mods.store(mods, Ordering::SeqCst);
        self.vk.store(vk, Ordering::SeqCst);
        self.dirty.store(true, Ordering::SeqCst);
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::thread;
    use std::time::Duration;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, SW_HIDE, SW_RESTORE, SW_SHOW,
        SW_SHOWNA, SetForegroundWindow, ShowWindow, WM_HOTKEY,
    };

    pub fn toggle_window_native() -> bool {
        let title: Vec<u16> = format!("{WINDOW_TITLE}\0").encode_utf16().collect();
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            if !hwnd.is_null() {
                let visible = IsWindowVisible(hwnd) != 0;
                if visible {
                    ShowWindow(hwnd, SW_HIDE);
                    return false;
                } else {
                    ShowWindow(hwnd, SW_SHOW);
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                    return true;
                }
            }
        }
        true
    }

    pub fn hide_window_native() {
        let title: Vec<u16> = format!("{WINDOW_TITLE}\0").encode_utf16().collect();
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn wake_window_native() {
        let title: Vec<u16> = format!("{WINDOW_TITLE}\0").encode_utf16().collect();
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            if !hwnd.is_null() && IsWindowVisible(hwnd) == 0 {
                ShowWindow(hwnd, SW_SHOWNA);
            }
        }
    }

    fn to_win32_mods(mods: u32) -> u32 {
        let mut m = MOD_NOREPEAT;
        if (mods & 1) != 0 {
            m |= MOD_ALT;
        }
        if (mods & 2) != 0 {
            m |= MOD_CONTROL;
        }
        if (mods & 4) != 0 {
            m |= MOD_SHIFT;
        }
        if (mods & 8) != 0 {
            m |= MOD_WIN;
        }
        m
    }

    pub fn start_global_hotkey_listener(
        initial_mods: u32,
        initial_vk: u32,
        tx: Sender<AppSignal>,
    ) -> HotkeyController {
        let mods = Arc::new(AtomicU32::new(initial_mods));
        let vk = Arc::new(AtomicU32::new(initial_vk));
        let dirty = Arc::new(AtomicBool::new(false));

        let mods_clone = Arc::clone(&mods);
        let vk_clone = Arc::clone(&vk);
        let dirty_clone = Arc::clone(&dirty);

        thread::spawn(move || {
            const HOTKEY_ID: i32 = 1;
            let mut cur_mods = mods_clone.load(Ordering::SeqCst);
            let mut cur_vk = vk_clone.load(Ordering::SeqCst);

            unsafe {
                let _ = RegisterHotKey(
                    std::ptr::null_mut(),
                    HOTKEY_ID,
                    to_win32_mods(cur_mods),
                    cur_vk,
                );
            }

            let mut msg: MSG = unsafe { std::mem::zeroed() };
            loop {
                if dirty_clone.swap(false, Ordering::SeqCst) {
                    cur_mods = mods_clone.load(Ordering::SeqCst);
                    cur_vk = vk_clone.load(Ordering::SeqCst);
                    unsafe {
                        let _ = UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
                        let _ = RegisterHotKey(
                            std::ptr::null_mut(),
                            HOTKEY_ID,
                            to_win32_mods(cur_mods),
                            cur_vk,
                        );
                    }
                }

                unsafe {
                    while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        if msg.message == WM_HOTKEY && msg.wParam as i32 == HOTKEY_ID {
                            toggle_window_native();
                            let _ = tx.send(AppSignal::ToggleVisibility);
                        }
                    }
                }

                thread::sleep(Duration::from_millis(25));
            }
        });

        HotkeyController { mods, vk, dirty }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::*;

    pub fn toggle_window_native() -> bool {
        true
    }

    pub fn hide_window_native() {}

    pub fn wake_window_native() {}

    pub fn start_global_hotkey_listener(
        initial_mods: u32,
        initial_vk: u32,
        _tx: Sender<AppSignal>,
    ) -> HotkeyController {
        HotkeyController {
            mods: Arc::new(AtomicU32::new(initial_mods)),
            vk: Arc::new(AtomicU32::new(initial_vk)),
            dirty: Arc::new(AtomicBool::new(false)),
        }
    }
}

pub use platform::{
    hide_window_native, start_global_hotkey_listener, toggle_window_native, wake_window_native,
};

pub fn format_hotkey(mods: u32, vk: u32) -> String {
    let mut parts = Vec::new();
    if (mods & 2) != 0 {
        parts.push("Ctrl");
    }
    if (mods & 1) != 0 {
        parts.push("Alt");
    }
    if (mods & 4) != 0 {
        parts.push("Shift");
    }
    if (mods & 8) != 0 {
        parts.push("Win");
    }
    let key_name = vk_name(vk);
    parts.push(&key_name);
    parts.join(" + ")
}

pub fn vk_name(vk: u32) -> String {
    match vk {
        0x20 => "Space".to_string(),
        0xC0 => "~ (`)".to_string(),
        0x70..=0x7B => format!("F{}", vk - 0x70 + 1),
        0x30..=0x39 => format!("{}", (vk as u8) as char),
        0x41..=0x5A => format!("{}", (vk as u8) as char),
        _ => format!("Key(0x{:X})", vk),
    }
}

pub fn available_keys() -> &'static [(u32, &'static str)] {
    &[
        (0x51, "Q"),
        (0x57, "W"),
        (0x45, "E"),
        (0x4E, "N"),
        (0x4D, "M"),
        (0x4B, "K"),
        (0x4A, "J"),
        (0x5A, "Z"),
        (0x58, "X"),
        (0x20, "Space"),
        (0xC0, "~ (`)"),
        (0x70, "F1"),
        (0x71, "F2"),
        (0x72, "F3"),
        (0x73, "F4"),
        (0x78, "F9"),
        (0x79, "F10"),
        (0x7A, "F11"),
        (0x7B, "F12"),
    ]
}
