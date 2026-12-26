//! Battery, Wi-Fi, sound, the wallpaper and the colours of Windows.

use std::path::PathBuf;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{COLOR_DESKTOP, GetSysColor};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::gfx::glass::Backdrop;
use crate::ui::displays::Display;

pub fn battery() -> Option<(f32, bool)> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    // 128 is "no battery", 255 "unknown"
    if s.BatteryFlag & 128 != 0 || s.BatteryLifePercent > 100 {
        return None;
    }
    Some((s.BatteryLifePercent as f32 / 100.0, s.ACLineStatus == 1))
}

/// `None` without an adapter, `Some(None)` when it is not connected, else the signal from 0 to 2.
pub fn wifi() -> Option<Option<u8>> {
    connections(|c| {
        let q = c.wlanSignalQuality;
        if q > 60 { 2 } else if q > 30 { 1 } else { 0 }
    })
}

/// The name of the wireless network.
pub fn network() -> Option<String> {
    connections(|c| {
        let name = &c.dot11Ssid;
        String::from_utf8_lossy(&name.ucSSID[..(name.uSSIDLength as usize).min(name.ucSSID.len())]).into_owned()
    })
    .flatten()
}

fn connections<T>(about: impl Fn(&WLAN_ASSOCIATION_ATTRIBUTES) -> T) -> Option<Option<T>> {
    unsafe {
        let (mut version, mut client) = (0, HANDLE::default());
        if WlanOpenHandle(2, None, &mut version, &mut client) != 0 {
            return None;
        }
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        let mut found = None;
        if WlanEnumInterfaces(client, None, &mut list) == 0 && !list.is_null() {
            let all = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), (*list).dwNumberOfItems as usize);
            for i in all {
                found = found.or(Some(None));
                let (mut size, mut data) = (0, std::ptr::null_mut());
                let answer = WlanQueryInterface(client, &i.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None);
                if answer == 0 && !data.is_null() {
                    let c = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                    if c.isState == wlan_interface_state_connected {
                        found = Some(Some(about(&c.wlanAssociationAttributes)));
                    }
                    WlanFreeMemory(data);
                }
            }
            WlanFreeMemory(list as *const _);
        }
        WlanCloseHandle(client, None);
        found
    }
}

fn speaker() -> windows::core::Result<IAudioEndpointVolume> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        all.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)
    }
}

/// `None` without an output, `Some(None)` when it is muted, else the loudness from 0 to 3.
pub fn volume() -> Option<Option<u8>> {
    let s = speaker().ok()?;
    unsafe {
        let level = s.GetMasterVolumeLevelScalar().ok()?;
        let muted = s.GetMute().is_ok_and(|m| m.as_bool());
        Some(if muted || level < 0.005 { None } else { Some((level * 3.0).ceil().clamp(1.0, 3.0) as u8) })
    }
}

/// The loudness from 0 to 1, which is 0 also when it is muted. `None` without an output.
pub fn sound() -> Option<f32> {
    let s = speaker().ok()?;
    unsafe { if s.GetMute().is_ok_and(|m| m.as_bool()) { Some(0.0) } else { s.GetMasterVolumeLevelScalar().ok() } }
}

pub fn set_sound(to: f32) {
    if let Ok(s) = speaker() {
        unsafe {
            let _ = s.SetMasterVolumeLevelScalar(to.clamp(0.0, 1.0), std::ptr::null());
            let _ = s.SetMute(to <= 0.0, std::ptr::null());
        }
    }
}

/// Takes the sound away or brings it back, as loud as it was.
pub fn set_mute(on: bool) {
    if let Ok(s) = speaker() {
        let _ = unsafe { s.SetMute(on, std::ptr::null()) };
    }
}

pub fn change_volume(notches: i32) {
    if let Ok(s) = speaker() {
        unsafe {
            if let Ok(level) = s.GetMasterVolumeLevelScalar() {
                let _ = s.SetMasterVolumeLevelScalar((level + notches as f32 / 16.0).clamp(0.0, 1.0), std::ptr::null());
                if notches > 0 {
                    let _ = s.SetMute(false, std::ptr::null());
                }
            }
        }
    }
}

/// Changes the loudness by a part of the whole and returns what it is now. Whoever makes it louder wants to hear it.
pub fn louder(by: f32) -> Option<f32> {
    let s = speaker().ok()?;
    unsafe {
        let to = (s.GetMasterVolumeLevelScalar().ok()? + by).clamp(0.0, 1.0);
        let _ = s.SetMasterVolumeLevelScalar(to, std::ptr::null());
        if by > 0.0 {
            let _ = s.SetMute(false, std::ptr::null());
        }
    }
    sound()
}

pub fn mute() -> Option<f32> {
    let s = speaker().ok()?;
    unsafe {
        let _ = s.SetMute(!s.GetMute().ok()?.as_bool(), std::ptr::null());
    }
    sound()
}

fn listener() -> windows::core::Result<IAudioEndpointVolume> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        all.GetDefaultAudioEndpoint(eCapture, eConsole)?.Activate(CLSCTX_ALL, None)
    }
}

/// Whether the microphone hears anything; `None` without one.
pub fn microphone() -> Option<bool> {
    unsafe { listener().ok()?.GetMute().ok().map(|m| !m.as_bool()) }
}

pub fn set_microphone(on: bool) {
    if let Ok(m) = listener() {
        let _ = unsafe { m.SetMute(!on, std::ptr::null()) };
    }
}

pub fn saves_battery() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && s.SystemStatusFlag == 1
}

/// Whether Windows makes the display warmer now. That is not described anywhere, so it is only read and never written:
/// switching it leads to the settings. `None` when it looks other than expected.
pub fn night_light() -> Option<bool> {
    let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current\\default$windows.data.bluelightreduction.bluelightreductionstate\\windows.data.bluelightreduction.bluelightreductionstate");
    let (mut data, mut size) = ([0u8; 128], 128u32);
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, path, w!("Data"), RRF_RT_REG_BINARY, None, Some(data.as_mut_ptr().cast()), Some(&mut size)) };
    if found.is_ok() { is_warm(&data[..size as usize]) } else { None }
}

fn is_warm(data: &[u8]) -> Option<bool> {
    let known = data.starts_with(&[0x43, 0x42, 1, 0]) && data.get(15..18) == Some(&[0x2a, 0x2b, 0x0e]);
    match data.get(18).filter(|_| known)? {
        0x15 => Some(true),
        0x13 => Some(false),
        _ => None,
    }
}

fn setting(path: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, path, name, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
    found.is_ok().then_some(value)
}

const THEME: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

pub fn dark() -> bool {
    setting(THEME, w!("AppsUseLightTheme")) == Some(0)
}

/// Changes the colours of Windows and of all programs that follow it.
pub fn set_dark(on: bool) {
    let light = u32::from(!on);
    for name in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
        let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, THEME, name, REG_DWORD.0, Some((&raw const light).cast()), 4) };
    }
    // Every window is told, one after the other: some take their time.
    std::thread::spawn(|| unsafe {
        let what = w!("ImmersiveColorSet");
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.0 as isize), SMTO_ABORTIFHUNG, 500, None);
    });
}

/// Who may send something to this computer from nearby, in words; `None` is nobody.
pub fn shares_with() -> Option<String> {
    use crate::ui::t;
    match setting(w!("Software\\Microsoft\\Windows\\CurrentVersion\\CDP"), w!("NearShareChannelUserAuthzPolicy"))? {
        1 => Some(t("Мои устройства", "My Devices").into()),
        2 => Some(t("Все рядом", "Everyone Nearby").into()),
        _ => None,
    }
}

/// The pictures on the displays that begin at these places. Every display may have one of its own, and a slide show
/// changes them one after the other: what Windows names as the wallpaper is only the last one that changed, on whichever
/// display.
fn pictures(places: &[(i32, i32)]) -> Option<Vec<Option<PathBuf>>> {
    unsafe {
        let all: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).ok()?;
        let mut found = vec![None; places.len()];
        for i in 0..all.GetMonitorDevicePathCount().ok()? {
            let Ok(id) = all.GetMonitorDevicePathAt(i) else { continue };
            // Displays that are gone are still listed, but have no place.
            let there = all.GetMonitorRECT(PCWSTR(id.0)).ok().filter(|r| r.right > r.left);
            if let Some(n) = there.and_then(|r| places.iter().position(|p| *p == (r.left, r.top))) {
                found[n] = all.GetWallpaper(PCWSTR(id.0)).ok().and_then(super::apps::taken).map(PathBuf::from);
            }
            CoTaskMemFree(Some(id.0 as *const _));
        }
        Some(found)
    }
}

/// The picture on the display that begins at a place, and when it was last changed.
pub fn wallpaper_at(place: (i32, i32)) -> (Option<PathBuf>, String) {
    wallpapers(&[place]).remove(0)
}

/// The same for several displays.
pub fn wallpaper_files(all: &[Display]) -> Vec<(Option<PathBuf>, String)> {
    wallpapers(&all.iter().map(|d| d.origin).collect::<Vec<_>>())
}

/// The pictures and when they were last changed: a new one has another key.
fn wallpapers(places: &[(i32, i32)]) -> Vec<(Option<PathBuf>, String)> {
    let mut buf = [0u16; 520];
    let ok = unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, buf.len() as u32, Some(buf.as_mut_ptr().cast()), Default::default()) };
    let name = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
    // Windows' own copy is there also for formats and slide shows that cannot be read from the original.
    let copy = std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Microsoft\\Windows\\Themes\\TranscodedWallpaper"));
    let set = ok.is_ok() && !name.is_empty();
    let own = pictures(places).unwrap_or_else(|| vec![None; places.len()]);
    let key = |own: Option<PathBuf>| {
        let file = [own, Some(PathBuf::from(&name)), copy.clone()].into_iter().flatten().find(|f| set && f.is_file());
        let time = file.as_ref().and_then(|f| f.metadata().ok()).and_then(|m| m.modified().ok());
        (file.clone(), format!("{file:?} {time:?} {}", unsafe { GetSysColor(COLOR_DESKTOP) }))
    };
    own.into_iter().map(key).collect()
}

/// The blurred wallpaper behind the glass, for a screen of `w` by `h` pixels at `k` pixels per point.
pub fn wallpaper(file: Option<&PathBuf>, w: u32, h: u32, k: f32) -> Backdrop {
    let small = 4;
    let read = |f: &PathBuf| image::ImageReader::open(f).ok()?.with_guessed_format().ok()?.decode().ok();
    let Some(picture) = file.and_then(read) else {
        let c = unsafe { GetSysColor(COLOR_DESKTOP) };
        return Backdrop::flat([(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    };
    let (sw, sh) = ((w / small).max(1), (h / small).max(1));
    let p = picture.resize_to_fill(sw, sh, image::imageops::FilterType::Triangle).to_rgb8();
    let px: Vec<[u8; 4]> = p.pixels().map(|p| [p[2], p[1], p[0], 255]).collect();
    Backdrop::new(p.width() as usize, p.height() as usize, &px, 11.0 * k / small as f32).enlarged(small as f32)
}

const RUN: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

/// Whether Orchard starts when the user signs in.
pub fn starts_with_windows() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Orchard"), RRF_RT_REG_SZ, None, None, None).is_ok() }
}

pub fn set_starts_with_windows(on: bool) {
    unsafe {
        if on {
            if let Ok(me) = std::env::current_exe() {
                let value = HSTRING::from(format!("\"{}\"", me.display()));
                let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Orchard"), REG_SZ.0, Some(value.as_ptr().cast()), (value.len() as u32 + 1) * 2);
            }
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Orchard"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_night_light_is_read_only_where_it_looks_as_expected() {
        let mut data = [0x43, 0x42, 1, 0, 0x0a, 2, 1, 0, 0x2a, 6, 0xe0, 0x80, 0xa9, 0xcf, 6, 0x2a, 0x2b, 0x0e, 0x13, 0x43, 0x42, 1, 0, 0xd0];
        assert_eq!(is_warm(&data), Some(false));
        data[18] = 0x15;
        assert_eq!(is_warm(&data), Some(true));
        data[18] = 7;
        assert_eq!(is_warm(&data), None);
        assert_eq!((is_warm(&[]), is_warm(&data[..18]), is_warm(&[0x15; 40])), (None, None, None));
    }
}
