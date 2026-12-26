//! Combinations of keys that work wherever the user is, such as "alt+space".

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// A key and what has to be held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    held: HOT_KEY_MODIFIERS,
    key: u16,
}

pub const ALT_SPACE: Combo = Combo { held: MOD_ALT, key: VK_SPACE.0 };
/// Only while something is open that it closes: nobody else gets it then.
pub const ESCAPE: Combo = Combo { held: HOT_KEY_MODIFIERS(0), key: VK_ESCAPE.0 };
pub const WIN_F3: Combo = Combo { held: MOD_WIN, key: VK_F3.0 };
/// The keys for the volume that keyboards have.
pub const LOUDER: Combo = Combo { held: HOT_KEY_MODIFIERS(0), key: VK_VOLUME_UP.0 };
pub const QUIETER: Combo = Combo { held: HOT_KEY_MODIFIERS(0), key: VK_VOLUME_DOWN.0 };
pub const MUTE: Combo = Combo { held: HOT_KEY_MODIFIERS(0), key: VK_VOLUME_MUTE.0 };

impl Combo {
    /// Reads "ctrl+shift+k", "win+f3" or "alt+space". `None` when it is no combination: a letter alone would be lost to
    /// every other program, so only the function keys may stand by themselves.
    pub fn parse(text: &str) -> Option<Combo> {
        let mut held = HOT_KEY_MODIFIERS(0);
        let mut key = None;
        for part in text.to_lowercase().split('+').map(str::trim) {
            match part {
                "alt" | "option" => held |= MOD_ALT,
                "ctrl" | "control" => held |= MOD_CONTROL,
                "shift" => held |= MOD_SHIFT,
                "win" | "cmd" | "command" | "super" => held |= MOD_WIN,
                _ if key.is_none() => key = Some(key_named(part)?),
                _ => return None,
            }
        }
        let key = key?;
        let alone = (VK_F1.0..=VK_F24.0).contains(&key);
        (alone || held.0 & !MOD_SHIFT.0 != 0).then_some(Combo { held, key })
    }
}

fn key_named(name: &str) -> Option<u16> {
    let mut letters = name.chars();
    if let (Some(c), None) = (letters.next(), letters.next()) {
        return match c {
            'a'..='z' | '0'..='9' => Some(c.to_ascii_uppercase() as u16),
            '`' | 'ё' => Some(VK_OEM_3.0),
            _ => None,
        };
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=24).contains(&n).then(|| VK_F1.0 + n - 1);
    }
    let keys = [
        ("space", VK_SPACE), ("tab", VK_TAB), ("enter", VK_RETURN), ("esc", VK_ESCAPE), ("up", VK_UP), ("down", VK_DOWN), ("left", VK_LEFT), ("right", VK_RIGHT), ("home", VK_HOME), ("end", VK_END),
        ("pageup", VK_PRIOR), ("pagedown", VK_NEXT), ("insert", VK_INSERT), ("delete", VK_DELETE), ("pause", VK_PAUSE), ("пробел", VK_SPACE),
    ];
    keys.iter().find(|k| k.0 == name).map(|k| k.1.0)
}

/// A combination that is ours for as long as this exists. Its window gets `WM_HOTKEY` with the number.
pub struct HotKey {
    window: HWND,
    id: i32,
}

impl HotKey {
    /// `None` when another program already has it.
    pub fn new(window: HWND, id: i32, combo: Combo) -> Option<HotKey> {
        unsafe { RegisterHotKey(Some(window), id, combo.held | MOD_NOREPEAT, combo.key as u32).ok()? };
        Some(HotKey { window, id })
    }

    /// One that goes on for as long as the key is held.
    pub fn repeating(window: HWND, id: i32, combo: Combo) -> Option<HotKey> {
        unsafe { RegisterHotKey(Some(window), id, combo.held, combo.key as u32).ok()? };
        Some(HotKey { window, id })
    }

    pub fn id(&self) -> i32 {
        self.id
    }
}

impl Drop for HotKey {
    fn drop(&mut self) {
        let _ = unsafe { UnregisterHotKey(Some(self.window), self.id) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combinations_are_read_as_people_write_them() {
        assert_eq!(Combo::parse("alt+space"), Some(ALT_SPACE));
        assert_eq!(Combo::parse(" Alt + Пробел "), Some(ALT_SPACE));
        assert_eq!(Combo::parse("Ctrl+Shift+K"), Some(Combo { held: MOD_CONTROL | MOD_SHIFT, key: b'K' as u16 }));
        assert_eq!(Combo::parse("win+f3"), Some(Combo { held: MOD_WIN, key: VK_F3.0 }));
        assert_eq!(Combo::parse("f12"), Some(Combo { held: HOT_KEY_MODIFIERS(0), key: VK_F12.0 }));
        assert_eq!(Combo::parse("ctrl+up"), Some(Combo { held: MOD_CONTROL, key: VK_UP.0 }));
        for bad in ["", "none", "space", "a", "shift+a", "alt", "alt+", "alt+a+b", "ctrl+f25", "ctrl+f0", "alt+hello", "+"] {
            assert_eq!(Combo::parse(bad), None, "{bad}");
        }
    }
}
