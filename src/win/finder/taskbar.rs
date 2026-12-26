//! A pinned Finder button must launch Finder, never the entire Orchard desktop.
//! The properties belong to this window only. Windows creates a shortcut only if the user pins it.

use windows::Win32::Foundation::{HWND, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand, PKEY_AppUserModel_RelaunchDisplayNameResource,
    PKEY_AppUserModel_RelaunchIconResource,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PVCHF_DEFAULT, PropVariantChangeType};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::{ITaskbarList2, TaskbarList};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};

const KEYS: [PROPERTYKEY; 4] = [
    PKEY_AppUserModel_RelaunchCommand,
    PKEY_AppUserModel_RelaunchDisplayNameResource,
    PKEY_AppUserModel_RelaunchIconResource,
    PKEY_AppUserModel_ID,
];
const ID: &str = "Orchard.Desktop.Finder";

pub(super) struct Relaunch(IPropertyStore);

impl Relaunch {
    pub fn finder(window: HWND) -> Option<Self> {
        let path = super::plain(&std::env::current_exe().ok()?);
        let exe = path.to_str()?;
        let command = format!(r#""{exe}" --finder shell:MyComputerFolder"#);
        let icon = format!("{exe},-1");
        let store = Self(unsafe { SHGetPropertyStoreForWindow(window) }.ok()?);
        // Set the explicit identity last, when all the information for the pinned shortcut is ready.
        for (key, value) in KEYS.iter().zip([command.as_str(), "Orchard Finder", &icon, ID]) {
            let mut pv = PROPVARIANT::default();
            unsafe {
                PropVariantChangeType(&mut pv, &PROPVARIANT::from(value), PVCHF_DEFAULT, VT_LPWSTR).ok()?;
                store.0.SetValue(key, &pv).ok()?;
            }
        }
        Some(store)
    }
}

impl Drop for Relaunch {
    fn drop(&mut self) {
        for key in KEYS.iter().rev() {
            let _ = unsafe { self.0.SetValue(key, &PROPVARIANT::default()) };
        }
    }
}

/// Layered windows aren't always recognized as full screen by Explorer.
/// Only the active Finder covers the taskbar. Nothing changes for other apps or monitors.
pub(super) struct Fullscreen(ITaskbarList2, HWND);

impl Fullscreen {
    pub fn enter(window: HWND) -> Option<Self> {
        unsafe {
            let bar: ITaskbarList2 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok()?;
            bar.HrInit().ok()?;
            bar.MarkFullscreenWindow(window, true).ok()?;
            Some(Self(bar, window))
        }
    }
}

impl Drop for Fullscreen {
    fn drop(&mut self) {
        let _ = unsafe { self.0.MarkFullscreenWindow(self.1, false) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Ole::OleInitialize;

    #[test]
    fn pinning_a_window_reopens_only_finder_and_releases_the_properties() {
        let _ = unsafe { OleInitialize(None) };
        super::super::frame::register();
        let sheet = super::super::frame::Sheet::window().unwrap();
        let pins = Relaunch::finder(sheet.hwnd).unwrap();
        let read = |key| unsafe { pins.0.GetValue(key).unwrap().to_string() };
        let exe = super::super::plain(&std::env::current_exe().unwrap());
        assert_eq!(read(&KEYS[0]), format!(r#""{}" --finder shell:MyComputerFolder"#, exe.display()));
        assert_eq!(read(&KEYS[1]), "Orchard Finder");
        assert_eq!(read(&KEYS[2]), format!("{},-1", exe.display()));
        assert_eq!(read(&KEYS[3]), ID);
        let store = pins.0.clone();
        drop(pins);
        assert!(KEYS.iter().all(|key| unsafe { store.GetValue(key).unwrap().is_empty() }));
    }
}
