//! Which programs there are: the ones with windows, the ones kept in the Dock, their names and icons.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWM_CLOAKED_SHELL, DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{BITMAP, CreateCompatibleDC, DeleteDC, DeleteObject, GetObjectW, HBITMAP};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_FileDescription, PKEY_Link_TargetParsingPath};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::ApplicationInstallationAndServicing::{INSTALLSTATE_LOCAL, MsiGetComponentPathW, MsiGetShortcutTargetW};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PWSTR};

use super::full;
use crate::gfx::bitmap::Bitmap;
use crate::ui::lights::Lights;

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub hwnd: isize,
    pub title: String,
    pub minimized: bool,
}

/// A program: `id` is its exe in small letters, or the id of a packaged app, which always has a "!" in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    pub id: String,
    pub windows: Vec<Window>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub id: String,
    pub name: String,
    /// What to open: a shortcut, an exe or a packaged app.
    pub target: String,
}

pub fn is_packaged(id: &str) -> bool {
    id.contains('!') && !id.contains('\\')
}

/// The name under which the shell knows a program.
pub fn shell_name(id: &str) -> String {
    if is_packaged(id) { format!("shell:AppsFolder\\{id}") } else { id.to_string() }
}

pub fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

fn title_of(h: HWND) -> String {
    let mut buf = [0u16; 300];
    let n = unsafe { GetWindowTextW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

/// Whether a window is one the user would call a window.
fn counts(h: HWND) -> bool {
    is_one(h) && cloaked(h) == 0
}

/// Not zero when a window is there but cannot be seen, for example because it is on another desktop.
fn cloaked(h: HWND) -> u32 {
    let mut cloaked = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) };
    cloaked
}

fn is_one(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() || GetWindowTextLengthW(h) == 0 {
            return false;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        let forced = ex.contains(WS_EX_APPWINDOW);
        let owned = GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        if !forced && (owned || ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOACTIVATE)) {
            return false;
        }
        !matches!(class_of(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow")
    }
}

fn window_app_id(h: HWND) -> Option<String> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let id = store.GetValue(&PKEY_AppUserModel_ID).ok()?.to_string();
        (!id.is_empty()).then_some(id)
    }
}

/// Whether a window is the search of Windows. Its field lies at the bottom of the screen, where the taskbar would be.
pub fn is_search(h: HWND) -> bool {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let named = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(p);
        named && matches!(stem(&String::from_utf16_lossy(&buf[..len as usize])).as_str(), "searchhost" | "searchapp")
    }
}

pub fn id_of(h: HWND) -> Option<String> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    if pid == std::process::id() && class_of(h) == super::finder::CLASS_NAME {
        return Some(super::worker::finder());
    }
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    // The frame of a Store app belongs to a host process: the window itself knows whose it is.
    if class_of(h) == "ApplicationFrameWindow" {
        return window_app_id(h);
    }
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let named = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let mut id = named.ok().map(|_| String::from_utf16_lossy(&buf[..len as usize]).to_lowercase());
        // Packaged apps change their folder with every update, so their id is used instead of the path.
        if id.as_ref().is_some_and(|i| i.contains("\\windowsapps\\") || i.contains("\\systemapps\\")) {
            len = buf.len() as u32;
            if GetApplicationUserModelId(p, &mut len, Some(PWSTR(buf.as_mut_ptr()))).is_ok() && len > 1 {
                id = Some(String::from_utf16_lossy(&buf[..len as usize - 1]));
            }
        }
        let _ = CloseHandle(p);
        id
    }
}

unsafe extern "system" fn collect(h: HWND, all: LPARAM) -> BOOL {
    // EnumWindows calls this only while `running` waits for it: the list outlives the call.
    unsafe { (*(all.0 as *mut Vec<HWND>)).push(h) };
    TRUE
}

/// All windows, the one in front first: the ones that can be seen now, or the ones on other desktops.
pub fn stacked(elsewhere: bool) -> Vec<Window> {
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) };
    all.retain(|&h| is_one(h) && if elsewhere { cloaked(h) == DWM_CLOAKED_SHELL } else { cloaked(h) == 0 });
    all.into_iter().map(|h| Window { hwnd: h.0 as isize, title: title_of(h), minimized: unsafe { IsIconic(h).as_bool() } }).collect()
}

/// Every program with a window, in the order in which they were given.
pub fn running(known: &[String]) -> Vec<Running> {
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) };
    let mut apps: Vec<Running> = Vec::new();
    for h in all.into_iter().filter(|h| counts(*h)) {
        let Some(id) = id_of(h) else { continue };
        let w = Window { hwnd: h.0 as isize, title: title_of(h), minimized: unsafe { IsIconic(h).as_bool() } && !super::stage::keeps(h.0 as isize) };
        match apps.iter_mut().find(|a| a.id == id) {
            Some(a) => a.windows.push(w),
            None => apps.push(Running { id, windows: vec![w] }),
        }
    }
    // The windows come in the order in which they lie on each other: icons must not jump about because of that.
    apps.sort_by_key(|a| known.iter().position(|k| *k == a.id).unwrap_or(usize::MAX));
    apps
}

fn shell_item(name: &str) -> Option<IShellItem2> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(name), None).ok() }
}

/// Whether a program listens to others: those that run as administrator do not.
pub fn listens(pid: u32) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(p, TOKEN_QUERY, &mut token);
        let _ = CloseHandle(p);
        let (mut raised, mut size) = (TOKEN_ELEVATION::default(), 0);
        let known = opened.and_then(|_| GetTokenInformation(token, TokenElevation, Some((&raw mut raised).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut size));
        if !token.is_invalid() {
            let _ = CloseHandle(token);
        }
        known.is_ok() && raised.TokenIsElevated == 0
    }
}

/// What the buttons in the menu bar can do with a window: nothing with the desktop and with what Windows itself puts up.
/// `full` is whether it fills the display.
pub fn lights_of(h: HWND, full: bool) -> Lights {
    let class = class_of(h);
    unsafe {
        if h.is_invalid() || !IsWindowVisible(h).as_bool() || full::is_desktop(&class) || full::is_shell(&class) || class.starts_with("OrchardLayer") {
            return Lights::default();
        }
        if class == super::finder::CLASS_NAME {
            return Lights { close: true, minimize: !full, zoom: true, full };
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if !listens(pid) {
            return Lights::default();
        }
        let style = WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32);
        // A program can take the way out of its own title away. Without such a menu it is asked all the same.
        let state = GetMenuState(GetSystemMenu(h, false), SC_CLOSE, MF_BYCOMMAND);
        let shut = state != u32::MAX && state & (MF_GRAYED.0 | MF_DISABLED.0) != 0;
        Lights { close: !shut, minimize: style.contains(WS_MINIMIZEBOX) && !full, zoom: full || style.contains(WS_THICKFRAME) || style.contains(WS_MAXIMIZEBOX), full }
    }
}

/// The text of a string that the shell has made for us, which is freed.
pub fn taken(s: PWSTR) -> Option<String> {
    unsafe {
        let text = s.to_string().ok();
        CoTaskMemFree(Some(s.0 as *const _));
        text.filter(|t| !t.trim().is_empty())
    }
}

/// The program that an entry of the start menu starts.
pub fn target_of(app: &str) -> Option<String> {
    unsafe { shell_item(&format!("shell:AppsFolder\\{app}"))?.GetString(&PKEY_Link_TargetParsingPath).ok().and_then(taken) }
}

pub fn name_of(id: &str) -> String {
    let item = shell_item(&shell_name(id));
    let name = item.and_then(|i| unsafe {
        if is_packaged(id) { i.GetDisplayName(SIGDN_NORMALDISPLAY).ok().and_then(taken) } else { i.GetString(&PKEY_FileDescription).ok().and_then(taken) }
    });
    name.unwrap_or_else(|| {
        let s = stem(id);
        let mut c = s.chars();
        c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
    })
}

/// "code" for "C:\…\Code.exe", "windowsterminal" for "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".
pub fn stem(id: &str) -> String {
    if is_packaged(id) {
        let family = id.split(['!', '_']).next().unwrap_or(id);
        return family.rsplit('.').next().unwrap_or(family).to_lowercase();
    }
    let file = id.rsplit(['\\', '/']).next().unwrap_or(id);
    file.rsplit_once('.').map_or(file, |f| f.0).to_lowercase()
}

pub(super) fn picture_of(bitmap: HBITMAP) -> Option<Bitmap> {
    let mut info = BITMAP::default();
    unsafe { GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut info).cast())) };
    let (w, h) = (info.bmWidth, info.bmHeight.abs());
    if !(16..=1024).contains(&w) || !(16..=1024).contains(&h) {
        return None;
    }
    let mut px = vec![[0u8; 4]; (w * h) as usize];
    let dc = unsafe { CreateCompatibleDC(None) };
    let read = super::window::read_bitmap(dc, bitmap, w, h, &mut px);
    let _ = unsafe { DeleteDC(dc) };
    read.then(|| Bitmap::new(w as usize, h as usize, px))
}

/// The largest icon the shell has for a file or an app.
pub fn icon_of(name: &str) -> Option<Bitmap> {
    let picture = shell_item(name).and_then(|item| unsafe {
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let bitmap = factory.GetImage(SIZE { cx: 256, cy: 256 }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let picture = picture_of(bitmap);
        let _ = DeleteObject(bitmap.into());
        picture
    });
    picture.filter(|p| p.full().px.iter().any(|p| p[3] > 0)).or_else(|| icon_in(name))
}

/// The icon inside of a program file, for when the shell has none to give.
fn icon_in(file: &str) -> Option<Bitmap> {
    let mut path = [0u16; 260];
    let wide: Vec<u16> = file.encode_utf16().collect();
    path.get_mut(..wide.len()).filter(|_| wide.len() < 260)?.copy_from_slice(&wide);
    for side in [256, 128, 48, 32] {
        let mut icons = [HICON::default()];
        let n = unsafe { PrivateExtractIconsW(&path, 0, side, side, Some(&mut icons), None, 0) };
        if n == 1 && !icons[0].is_invalid() {
            return picture_of_icon(icons[0]);
        }
    }
    None
}

/// Turns an icon into a picture and destroys it.
fn picture_of_icon(icon: HICON) -> Option<Bitmap> {
    unsafe {
        let mut info = ICONINFO::default();
        let known = GetIconInfo(icon, &mut info).is_ok();
        let _ = DestroyIcon(icon);
        if !known {
            return None;
        }
        let (colour, mask) = (picture_of(info.hbmColor), picture_of(info.hbmMask));
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        let colour = colour?;
        let (w, h) = (colour.full().w, colour.full().h);
        let mut px = colour.full().px.clone();
        if px.iter().all(|p| p[3] == 0) {
            // Icons from before there was transparency: the mask is black where the icon is.
            for (i, p) in px.iter_mut().enumerate() {
                p[3] = mask.as_ref().and_then(|m| m.full().px.get(i)).map_or(255, |m| 255 - m[0]);
            }
        }
        // Unlike the shell's pictures these are not multiplied with their opacity yet.
        for p in &mut px {
            let a = p[3] as u32;
            *p = [(p[0] as u32 * a / 255) as u8, (p[1] as u32 * a / 255) as u8, (p[2] as u32 * a / 255) as u8, p[3]];
        }
        Some(Bitmap::new(w, h, px))
    }
}

/// A shortcut and the file it leads to, which is empty when it is none.
pub(super) fn shortcut(link: &Path) -> Option<(IShellLinkW, String)> {
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shortcut.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link.as_os_str()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        let _ = shortcut.GetPath(&mut buf, std::ptr::null_mut(), 0);
        Some((shortcut, String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)])))
    }
}

/// The program behind a shortcut of an installer, which says itself only what it has to install first.
fn installed(link: &Path) -> Option<String> {
    let (mut product, mut feature, mut component) = ([0u16; 39], [0u16; 39], [0u16; 39]);
    let (mut path, mut size) = ([0u16; 1024], 1024);
    let to = |b: &mut [u16]| Some(PWSTR(b.as_mut_ptr()));
    unsafe {
        // Each of these gives back at most the 38 letters of such a number and a zero.
        if MsiGetShortcutTargetW(&HSTRING::from(link.as_os_str()), to(&mut product), to(&mut feature), to(&mut component)) != 0 {
            return None;
        }
        let state = MsiGetComponentPathW(PWSTR(product.as_mut_ptr()), PWSTR(component.as_mut_ptr()), to(&mut path), Some(&mut size));
        (state == INSTALLSTATE_LOCAL).then(|| String::from_utf16_lossy(&path[..(size as usize).min(path.len())]))
    }
}

/// Some programs are started by the one that keeps them up to date: `Update.exe --processStart Chat.exe` next to folders
/// with their versions. This is the program itself, in the newest of these.
pub fn updated(starter: &str, words: &str) -> Option<String> {
    let starter = Path::new(starter);
    if !starter.file_name()?.eq_ignore_ascii_case("update.exe") {
        return None;
    }
    let at = words.to_lowercase().find("--processstart")? + "--processstart".len();
    let name = words.get(at..)?.trim_start_matches([' ', '=']).trim_start_matches('"');
    let name = &name[..name.to_ascii_lowercase().find(".exe")? + 4];
    let version = |p: &Path| p.file_name()?.to_str()?.strip_prefix("app-").map(|v| v.split(['.', '-']).map(|n| n.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>());
    let folders = std::fs::read_dir(starter.parent()?).ok()?.flatten().map(|e| e.path());
    let newest = folders.filter_map(|p| Some((version(&p)?, p.join(name)))).filter(|p| p.1.is_file()).max_by(|a, b| a.0.cmp(&b.0))?;
    Some(newest.1.to_string_lossy().into_owned())
}

/// The same programs move to another folder with every version: their shortcuts know where they are now.
pub fn renew(pins: &mut [Pin]) {
    for p in pins.iter_mut().filter(|p| p.id.contains("\\app-") && p.target.to_lowercase().ends_with(".lnk")) {
        if let Some(now) = program_in(Path::new(&p.target)) {
            p.id = now.id;
        }
    }
}

/// The file that a shortcut leads to.
pub fn path_in(link: &Path) -> Option<String> {
    shortcut(link).map(|s| s.1).filter(|p| !p.is_empty())
}

/// What a shortcut leads to.
fn resolve(link: &Path) -> Option<Pin> {
    let (shortcut, path) = shortcut(link)?;
    unsafe {
        let mut words = [0u16; 1024];
        let _ = shortcut.GetArguments(&mut words);
        let words = String::from_utf16_lossy(&words[..words.iter().position(|&c| c == 0).unwrap_or(0)]);
        let path = installed(link).or_else(|| updated(&path, &words)).unwrap_or(path);
        let id = if path.is_empty() {
            let store: IPropertyStore = shortcut.cast().ok()?;
            Some(store.GetValue(&PKEY_AppUserModel_ID).ok()?.to_string()).filter(|i| is_packaged(i))?
        } else {
            path.to_lowercase()
        };
        let name = link.file_stem()?.to_string_lossy().into_owned();
        Some(Pin { id, name, target: link.to_string_lossy().into_owned() })
    }
}

/// What comes from the start menu of Windows itself is no file: it has a name among the programs there.
const START: &str = "shell:AppsFolder\\";

pub fn in_start_menu(app: &str) -> PathBuf {
    format!("{START}{app}").into()
}

/// Whether something that is carried is only such a name.
pub fn is_no_file(path: &Path) -> bool {
    path.to_string_lossy().starts_with(START)
}

/// The program that a file is or that a shortcut leads to, as the Dock would keep it.
pub fn program_in(file: &Path) -> Option<Pin> {
    if let Some(app) = file.to_string_lossy().strip_prefix(START) {
        let id = if is_packaged(app) { app.to_string() } else { target_of(app)?.to_lowercase() };
        let name = shell_item(&file.to_string_lossy()).and_then(|i| unsafe { i.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()).and_then(taken).unwrap_or_else(|| name_of(&id));
        return Some(Pin { id, name, target: file.to_string_lossy().into_owned() }).filter(|p| is_packaged(&p.id) || p.id.ends_with(".exe"));
    }
    let is = |ending: &str| file.extension().is_some_and(|e| e.eq_ignore_ascii_case(ending));
    if is("exe") {
        let target = file.to_string_lossy().into_owned();
        let id = target.to_lowercase();
        return Some(Pin { name: name_of(&id), id, target });
    }
    // One to a folder or a text is only a file.
    let led = if is("lnk") { resolve(file) } else { None };
    led.filter(|p| is_packaged(&p.id) || p.id.ends_with(".exe"))
}

/// What the user has pinned to the Windows taskbar: the Dock starts out with that.
pub fn taskbar_pins() -> Vec<Pin> {
    let Some(base) = std::env::var_os("APPDATA") else { return Vec::new() };
    let folder = PathBuf::from(base).join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar");
    let mut links: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
    links.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")));
    links.sort();
    let mut pins: Vec<Pin> = Vec::new();
    for p in links.iter().filter_map(|l| resolve(l)) {
        if !pins.iter().any(|q| q.id == p.id) {
            pins.push(p);
        }
    }
    pins
}

/// Whether there is anything in the Recycle Bin.
pub fn trash_is_full() -> bool {
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(None, &mut info).is_ok() && info.i64NumItems > 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_behind_its_updater_is_the_newest_one() {
        let y = std::env::temp_dir().join(format!("orchard-test-{}-updated", std::process::id()));
        for v in ["app-1.0.9", "app-1.0.10", "app-1.0.11", "packages"] {
            std::fs::create_dir_all(y.join(v)).unwrap();
            if v != "app-1.0.11" {
                std::fs::write(y.join(v).join("Chat.exe"), v).unwrap();
            }
        }
        let starter = y.join("Update.exe").to_string_lossy().into_owned();
        for words in ["--processStart Chat.exe", "--processStart \"Chat.exe\" --process-start-args \"--hidden\"", "--processStart=Chat.exe"] {
            assert_eq!(updated(&starter, words), Some(y.join("app-1.0.10").join("Chat.exe").to_string_lossy().into_owned()), "{words}");
        }
        assert_eq!((updated(&starter, "--checkForUpdate"), updated(&starter, "--processStart Other.exe"), updated("C:\\x\\chat.exe", "--processStart Chat.exe")), (None, None, None));
        // A letter that is longer as a small one.
        assert_eq!(updated(&starter, "--processStart İ.exe"), None);
        std::fs::remove_dir_all(y).unwrap();
    }

    #[test]
    fn programs_have_short_names() {
        assert_eq!(stem("c:\\program files\\microsoft vs code\\code.exe"), "code");
        assert_eq!(stem("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"), "windowsterminal");
        assert!(!is_packaged("c:\\odd!name\\app.exe"));
    }
}
