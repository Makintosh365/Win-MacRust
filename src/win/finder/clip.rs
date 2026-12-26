//! What goes between the finder and other programs: the clipboard, files that are carried over, and the windows of
//! Windows about a file.

use std::cell::{Cell, RefCell};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IBindCtx, IDataObject, IPersistFile, STGM_READ, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_NULL};
use windows::core::{HSTRING, Interface, PCWSTR, Ref, Result, w};

use super::super::apps;
use super::com::{Answers, Object, object};

/// Opens the clipboard and closes it again when this goes away.
pub struct Clipboard;

impl Clipboard {
    pub fn open(owner: isize) -> Option<Clipboard> {
        // Another program may just be using it.
        (0..5).find_map(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            unsafe { OpenClipboard(Some(HWND(owner as *mut _))) }.ok()
        })?;
        Some(Clipboard)
    }

    /// Returns whether it is there now.
    pub fn put(&self, format: u32, bytes: &[u8]) -> bool {
        unsafe {
            let Ok(m) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return false };
            let to = GlobalLock(m);
            if to.is_null() {
                return false;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to.cast(), bytes.len());
            let _ = GlobalUnlock(m);
            // From here on the memory belongs to Windows.
            SetClipboardData(format, Some(HANDLE(m.0))).is_ok()
        }
    }

    fn get<T>(&self, format: u32, read: impl FnOnce(HGLOBAL, *const u8, usize) -> T) -> Option<T> {
        unsafe {
            let m = HGLOBAL(GetClipboardData(format).ok()?.0);
            let from = GlobalLock(m);
            if from.is_null() {
                return None;
            }
            let answer = read(m, from.cast(), GlobalSize(m));
            let _ = GlobalUnlock(m);
            Some(answer)
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

/// Under this name programs say whether files are to be copied or moved.
fn effect_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
}

/// The list of files as Windows hands it from program to program.
fn drop_list(files: &[PathBuf]) -> Vec<u8> {
    let head = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, fWide: true.into(), ..Default::default() };
    // The structure is plain numbers.
    let head = unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of::<DROPFILES>()) };
    let names = files.iter().flat_map(|f| f.as_os_str().encode_wide().chain([0])).chain([0]);
    head.iter().copied().chain(names.flat_map(u16::to_le_bytes)).collect()
}

/// The names as they stand in the memory.
fn names_in(h: HDROP) -> Option<Vec<PathBuf>> {
    let m = HGLOBAL(h.0);
    // Windows says how long the memory is, and nothing is read beyond that.
    let bytes = unsafe {
        let from = GlobalLock(m).cast::<u8>();
        if from.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts(from, GlobalSize(m)).to_vec();
        let _ = GlobalUnlock(m);
        all
    };
    if bytes.len() < size_of::<DROPFILES>() {
        return None;
    }
    let head = unsafe { bytes.as_ptr().cast::<DROPFILES>().read_unaligned() };
    if !{ head.fWide }.as_bool() {
        return None;
    }
    let units: Vec<u16> = bytes.get(head.pFiles as usize..)?.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
    Some(units.split(|u| *u == 0).take_while(|n| !n.is_empty()).map(|n| PathBuf::from(std::ffi::OsString::from_wide(n))).collect())
}

pub fn files_in(h: HDROP) -> Vec<PathBuf> {
    // For every single name Windows counts from the first one on: ten thousand files took it more than a second, and
    // meanwhile nobody else gets at the clipboard.
    if let Some(all) = names_in(h) {
        return all;
    }
    unsafe {
        (0..DragQueryFileW(h, u32::MAX, None))
            .map(|i| {
                let mut name = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
                let n = DragQueryFileW(h, i, Some(&mut name)) as usize;
                PathBuf::from(std::ffi::OsString::from_wide(&name[..n]))
            })
            .collect()
    }
}

/// Returns whether they are on the clipboard now: another program may be busy with it.
pub fn copy_files(owner: isize, files: &[PathBuf], moving: bool) -> bool {
    let Some(c) = Clipboard::open(owner) else { return false };
    let _ = unsafe { EmptyClipboard() };
    let there = c.put(CF_HDROP.0 as u32, &drop_list(files));
    let effect = if moving { DROPEFFECT_MOVE } else { DROPEFFECT_COPY | DROPEFFECT_LINK };
    c.put(effect_format(), &effect.0.to_le_bytes());
    there
}

/// The same for a text.
pub fn copy_text(owner: isize, text: &str) -> bool {
    let Some(c) = Clipboard::open(owner) else { return false };
    let _ = unsafe { EmptyClipboard() };
    c.put(CF_UNICODETEXT.0 as u32, &text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>())
}

pub fn text(owner: isize) -> Option<String> {
    let c = Clipboard::open(owner)?;
    c.get(CF_UNICODETEXT.0 as u32, |_, p, n| {
        // Windows makes sure that the memory is that long.
        let units: Vec<u16> = unsafe { std::slice::from_raw_parts(p, n) }.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0).collect();
        String::from_utf16_lossy(&units)
    })
}

/// The files on the clipboard, and whether they are to be moved.
pub fn files(owner: isize) -> (Vec<PathBuf>, bool) {
    if unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32) }.is_err() {
        return (Vec::new(), false);
    }
    let Some(c) = Clipboard::open(owner) else { return (Vec::new(), false) };
    let files = c.get(CF_HDROP.0 as u32, |m, _, _| files_in(HDROP(m.0))).unwrap_or_default();
    let effect = c.get(effect_format(), |_, p, n| if n >= 4 { unsafe { p.cast::<u32>().read_unaligned() } } else { 0 }).unwrap_or(0);
    (files, effect & DROPEFFECT_MOVE.0 != 0 && effect & DROPEFFECT_COPY.0 == 0)
}

/// After files were moved from the clipboard there is nothing left to paste.
pub fn clear(owner: isize) {
    if let Some(_c) = Clipboard::open(owner) {
        let _ = unsafe { EmptyClipboard() };
    }
}

// ---- carrying

/// The operation shown by the cursor and accepted by the source at the time of release.
/// A later frame must never turn a copy or a pin into a move to the Trash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Copy,
    Move,
    Trash,
    Open,
    Pin,
}

impl Delivery {
    pub fn transfer(moving: bool) -> Self {
        if moving { Self::Move } else { Self::Copy }
    }

    fn words(self) -> &'static str {
        use crate::ui::t;
        match self {
            Self::Open => t("Открыть", "Open"),
            Self::Pin => t("Закрепить в Dock", "Keep in Dock"),
            _ => "",
        }
    }

    fn accept(self, keys: MODIFIERKEYS_FLAGS, allowed: DROPEFFECT) -> Option<(Self, DROPEFFECT)> {
        let action = match self {
            Self::Copy | Self::Move if keys.contains(MK_CONTROL) => Self::Copy,
            Self::Copy | Self::Move if keys.contains(MK_SHIFT) => Self::Move,
            other => other,
        };
        let effect = match action {
            Self::Open | Self::Pin => [DROPEFFECT_LINK, DROPEFFECT_COPY, DROPEFFECT_MOVE].into_iter().find(|e| allowed.contains(*e))?,
            Self::Trash | Self::Move => DROPEFFECT_MOVE,
            Self::Copy => DROPEFFECT_COPY,
        };
        allowed.contains(effect).then_some((action, effect))
    }
}

/// What files from outside do over a window. Points are pixels of the screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Carried {
    Over { files: Arc<[PathBuf]>, x: i32, y: i32, copy: bool },
    Away,
    Dropped { files: Arc<[PathBuf]>, x: i32, y: i32, action: Delivery },
}

thread_local! {
    static CARRIED: RefCell<Vec<(isize, Carried)>> = const { RefCell::new(Vec::new()) };
    /// What a window would do with what is over it: the answer has to be given before the window is asked.
    static TAKES: Cell<Option<(isize, Delivery)>> = const { Cell::new(None) };
    /// The shell temporarily runs our message loop. It can call back into another Finder
    /// window, so give this thread ownership of the desk for the duration of the drag.
    static MEANWHILE: RefCell<Option<(Box<super::Desk>, Instant)>> = const { RefCell::new(None) };
}

pub(super) fn while_carried(desk: super::Desk, work: impl FnOnce()) -> super::Desk {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            drop(MEANWHILE.take());
        }
    }
    MEANWHILE.with_borrow_mut(|slot| {
        assert!(slot.is_none());
        *slot = Some((Box::new(desk), Instant::now()));
    });
    let _reset = Reset;
    work();
    *MEANWHILE.take().expect("only this drag owns the desk").0
}

/// A nested COM call may arrive during a repaint. Its event stays queued until the next pass.
fn answer_now() {
    MEANWHILE.with(|active| {
        if let Ok(mut current) = active.try_borrow_mut()
            && let Some((desk, last)) = &mut *current
        {
            let dt = last.elapsed().as_secs_f32().clamp(0.001, 0.05);
            *last = Instant::now();
            desk.answer_carried(dt);
        }
    });
}

pub fn take_carried() -> Vec<(isize, Carried)> {
    CARRIED.with_borrow_mut(std::mem::take)
}

/// Says what would happen now: `None` when nothing here takes the files, else whether they would be moved.
pub fn set_takes(window: isize, moving: Option<bool>) {
    set_delivery(window, moving.map(Delivery::transfer));
}

pub fn set_delivery(window: isize, offer: Option<Delivery>) {
    TAKES.set(offer.map(|action| (window, action)));
}

/// Writes the words next to the pointer, or with nothing lets Windows find its own again.
fn describe(data: &IDataObject, words: &str) {
    let mut d = DROPDESCRIPTION { r#type: if words.is_empty() { DROPIMAGE_INVALID } else { DROPIMAGE_LINK }, ..Default::default() };
    let mut text = [0u16; 260];
    words.encode_utf16().take(259).zip(&mut text).for_each(|(u, t)| *t = u);
    d.szMessage = text;
    unsafe {
        let Ok(m) = GlobalAlloc(GMEM_MOVEABLE, size_of::<DROPDESCRIPTION>()) else { return };
        let to = GlobalLock(m);
        if to.is_null() {
            let _ = GlobalFree(Some(m));
            return;
        }
        to.cast::<DROPDESCRIPTION>().write_unaligned(d);
        let _ = GlobalUnlock(m);
        let format = FORMATETC { cfFormat: RegisterClipboardFormatW(w!("DropDescription")) as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
        let medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: m }, ..Default::default() };
        // The other program owns the memory once it has taken it; not every one wants to know.
        if data.SetData(&format, &medium, true).is_err() {
            let _ = GlobalFree(Some(m));
        }
    }
}

/// The words that `describe` has left.
#[cfg(test)]
pub fn described(data: &IDataObject) -> Option<String> {
    let format = FORMATETC { cfFormat: unsafe { RegisterClipboardFormatW(w!("DropDescription")) } as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    unsafe {
        let mut m = data.GetData(&format).ok()?;
        let d = GlobalLock(m.u.hGlobal).cast::<DROPDESCRIPTION>().read_unaligned();
        let _ = GlobalUnlock(m.u.hGlobal);
        ReleaseStgMedium(&mut m);
        let text = d.szMessage;
        Some(String::from_utf16_lossy(&text[..text.iter().position(|c| *c == 0)?]))
    }
}

/// Tells Windows what a window takes.
struct Target {
    window: isize,
    /// Programs from the start menu of Windows are welcome too, which are no files.
    programs: bool,
    files: RefCell<Arc<[PathBuf]>>,
    /// Shows the picture of what is carried: over a window that does not ask for it there would be none.
    picture: Option<IDropTargetHelper>,
    /// What is carried, and the words that are next to the pointer now.
    data: RefCell<Option<IDataObject>>,
    said: Cell<&'static str>,
}

impl Target {
    fn say(&self, words: &'static str) {
        if self.said.replace(words) != words
            && let Some(d) = &*self.data.borrow()
        {
            describe(d, words);
        }
    }

    fn over(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT, dropped: bool) {
        let files = self.files.borrow().clone();
        let copy = keys.contains(MK_CONTROL);
        let (x, y) = (at.x, at.y);
        let empty = files.is_empty();
        if !dropped {
            self.tell(Carried::Over { files: files.clone(), x, y, copy });
            answer_now();
        }
        let allowed = unsafe { *effect };
        let accepted = TAKES.get().filter(|(id, _)| !empty && *id == self.window)
            .and_then(|(_, offer)| offer.accept(keys, allowed));
        let answer = accepted.map_or(DROPEFFECT_NONE, |(_, effect)| effect);
        self.say(accepted.filter(|_| !dropped).map_or("", |(action, _)| action.words()));
        // Orchard performs its own moves. Never ask the source to delete its copy as well.
        unsafe { *effect = if dropped && accepted.is_some() { DROPEFFECT_COPY & allowed } else { answer } };
        if dropped {
            self.tell(match accepted {
                Some((action, _)) => Carried::Dropped { files, x, y, action },
                None => Carried::Away,
            });
        }
    }

    fn tell(&self, what: Carried) {
        let wake = CARRIED.with_borrow_mut(|c| {
            // Mouse movement can be much faster than the display. Keep the last position,
            // never combining different deliveries or crossing a leave/drop boundary.
            if let Some((window, last)) = c.last_mut()
                && *window == self.window
                && let (Carried::Over { files: a, .. }, Carried::Over { files: b, .. }) = (&*last, &what)
                && Arc::ptr_eq(a, b)
            {
                *last = what;
                return false;
            }
            c.push((self.window, what));
            true
        });
        if !wake { return; }
        // While files are carried there are no messages of the mouse: without this the thread might sleep on.
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut _)), WM_NULL, WPARAM(0), LPARAM(0)) };
    }
}

impl Answers for Target {
    type Face = IDropTarget;
    fn table() -> &'static IDropTarget_Vtbl {
        const { &IDropTarget_Vtbl::new::<Object<Target>, 0>() }
    }
}

impl IDropTarget_Impl for Object<Target> {
    fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let mut files = data.as_ref().map_or(Vec::new(), files_of);
        if files.is_empty() && self.own.programs {
            files = data.as_ref().map_or(Vec::new(), programs_of);
        }
        set_delivery(self.own.window, None);
        *self.own.files.borrow_mut() = files.into();
        *self.own.data.borrow_mut() = data.as_ref().cloned();
        self.own.over(keys, at, effect, false);
        if let Some(p) = &self.own.picture {
            let _ = unsafe { p.DragEnter(HWND(self.own.window as *mut _), data.as_ref(), &POINT { x: at.x, y: at.y }, *effect) };
        }
        Ok(())
    }
    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.own.over(keys, at, effect, false);
        if let Some(p) = &self.own.picture {
            let _ = unsafe { p.DragOver(&POINT { x: at.x, y: at.y }, *effect) };
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.own.say("");
        self.own.files.take();
        self.own.data.take();
        set_takes(self.own.window, None);
        self.own.tell(Carried::Away);
        if let Some(p) = &self.own.picture {
            let _ = unsafe { p.DragLeave() };
        }
        Ok(())
    }
    fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.own.over(keys, at, effect, true);
        if let Some(p) = &self.own.picture {
            let _ = unsafe { p.Drop(data.as_ref(), &POINT { x: at.x, y: at.y }, *effect) };
        }
        self.own.files.take();
        self.own.data.take();
        set_takes(self.own.window, None);
        Ok(())
    }
}

fn files_of(data: &IDataObject) -> Vec<PathBuf> {
    let format = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    unsafe {
        let Ok(mut m) = data.GetData(&format) else { return Vec::new() };
        let files = files_in(HDROP(m.u.hGlobal.0));
        ReleaseStgMedium(&mut m);
        files
    }
}

/// The programs that are carried from the start menu, by the names they have there (`apps::in_start_menu`).
fn programs_of(data: &IDataObject) -> Vec<PathBuf> {
    unsafe {
        let (all, menu) = (SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(data), SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None));
        let (Ok(all), Ok(menu)) = (all, menu) else { return Vec::new() };
        let one = |i: u32| {
            let item = all.GetItemAt(i).ok()?;
            // Such a name does not say where it is from: the folder that it is in does.
            let own = item.GetParent().and_then(|p| p.Compare(&menu, SICHINT_CANONICAL.0 as u32)).is_ok_and(|order| order == 0);
            let name = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok().and_then(apps::taken)?;
            own.then(|| apps::in_start_menu(&name))
        };
        (0..all.GetCount().unwrap_or(0).min(100)).filter_map(one).collect()
    }
}

/// What Windows talks to while something is over a window.
pub fn target(window: HWND) -> IDropTarget {
    target_for(window, false)
}

fn target_for(window: HWND, programs: bool) -> IDropTarget {
    let picture = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
    object(Target { window: window.0 as isize, programs, files: RefCell::default(), picture, data: RefCell::default(), said: Cell::new("") })
}

pub fn accept(window: HWND) {
    let _ = unsafe { RegisterDragDrop(window, &target(window)) };
}

/// The same for the Dock, which takes programs as well.
pub fn accept_programs(window: HWND) {
    let _ = unsafe { RegisterDragDrop(window, &target_for(window, true)) };
}

pub fn refuse(window: HWND) {
    let _ = unsafe { RevokeDragDrop(window) };
}

/// The shell's list of files, for programs that are given them.
pub fn data_of(files: &[PathBuf]) -> Option<IDataObject> {
    unsafe {
        let ids: Vec<*mut ITEMIDLIST> = files.iter().map(|f| ILCreateFromPathW(&HSTRING::from(f.as_os_str()))).filter(|p| !p.is_null()).collect();
        let parts: Vec<*const ITEMIDLIST> = ids.iter().map(|p| p.cast_const()).collect();
        let data = SHCreateShellItemArrayFromIDLists(&parts).and_then(|a| a.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject));
        ids.iter().for_each(|p| ILFree(Some(*p)));
        data.ok()
    }
}

/// Hands files over to other programs while the button is still held. Returns once they are put down or taken back.
pub fn carry_out(window: HWND, files: &[PathBuf]) {
    if let Some(data) = data_of(files) {
        let _ = unsafe { SHDoDragDrop(Some(window), &data, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) };
    }
}

// ---- windows of Windows

pub fn open(owner: isize, file: &Path) {
    let (name, folder) = (HSTRING::from(file.as_os_str()), HSTRING::from(file.parent().unwrap_or(file).as_os_str()));
    unsafe { ShellExecuteW(Some(HWND(owner as *mut _)), PCWSTR::null(), &name, PCWSTR::null(), &folder, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
}

/// The folder a shortcut leads to, if it is one to a folder.
pub fn folder_behind(link: &Path) -> Option<PathBuf> {
    original(link).filter(|p| p.is_dir())
}

/// Resolve the target without launching it or running a shortcut's arguments.
pub fn original(link: &Path) -> Option<PathBuf> {
    if !link.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
        return None;
    }
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shortcut.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link.as_os_str()), STGM_READ).ok()?;
        let mut name = vec![0u16; 32768];
        shortcut.GetPath(&mut name, std::ptr::null_mut(), 0).ok()?;
        let name = &name[..name.iter().position(|c| *c == 0)?];
        (!name.is_empty()).then(|| PathBuf::from(std::ffi::OsString::from_wide(name)))
    }
}

pub fn open_with(owner: isize, file: &Path) {
    let name = HSTRING::from(file.as_os_str());
    let info = OPENASINFO { pcszFile: PCWSTR(name.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC };
    let _ = unsafe { SHOpenWithDialog(Some(HWND(owner as *mut _)), &info) };
}

/// The properties of files, in the window Windows has for that. Belongs on a thread that lives on for a while.
pub fn show_info(files: &[PathBuf]) {
    unsafe {
        if let [one] = files {
            let _ = SHObjectProperties(None, SHOP_FILEPATH, &HSTRING::from(one.as_os_str()), PCWSTR::null());
        } else if let Some(data) = data_of(files) {
            let _ = SHMultiFileProperties(&data, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_permitted_drop_is_delivered_and_modifiers_belong_to_that_event() {
        let all = DROPEFFECT_MOVE | DROPEFFECT_COPY | DROPEFFECT_LINK;
        let none = MODIFIERKEYS_FLAGS(0);
        assert_eq!(Delivery::Move.accept(MK_CONTROL, all), Some((Delivery::Copy, DROPEFFECT_COPY)));
        assert_eq!(Delivery::Copy.accept(MK_SHIFT, all), Some((Delivery::Move, DROPEFFECT_MOVE)));
        assert_eq!(Delivery::Copy.accept(MK_SHIFT, DROPEFFECT_COPY), None);
        assert_eq!(Delivery::Trash.accept(MK_CONTROL, DROPEFFECT_COPY), None);
        assert_eq!(Delivery::Trash.accept(none, all), Some((Delivery::Trash, DROPEFFECT_MOVE)));
        assert_eq!(Delivery::Pin.accept(MK_CONTROL, all), Some((Delivery::Pin, DROPEFFECT_LINK)));
        assert_eq!(Delivery::Open.accept(none, DROPEFFECT_NONE), None);
    }

    #[test]
    fn a_list_of_files_reads_as_it_was_written() {
        // Through memory only: the clipboard of the user is left alone.
        let files = [PathBuf::from("C:\\Папка\\а.txt"), PathBuf::from("D:\\b.png")];
        let bytes = drop_list(&files);
        let back = unsafe {
            let m = GlobalAlloc(GMEM_FIXED, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), m.0.cast(), bytes.len());
            let back = files_in(HDROP(m.0));
            let _ = GlobalFree(Some(m));
            back
        };
        assert_eq!(back, files);
    }

    #[test]
    fn ten_thousand_files_are_read_in_no_time() {
        let files: Vec<PathBuf> = (0..10_000).map(|i| format!("C:\\Users\\someone\\Pictures\\Photos of the summer\\IMG_{i:05}.jpg").into()).collect();
        let bytes = drop_list(&files);
        let m = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }.unwrap();
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(m).cast(), bytes.len());
            let _ = GlobalUnlock(m);
        }
        let t = std::time::Instant::now();
        let back = files_in(HDROP(m.0));
        let took = t.elapsed();
        let _ = unsafe { GlobalFree(Some(m)) };
        println!("{took:?}");
        assert!(back == files && took < std::time::Duration::from_millis(200), "{took:?}");
    }

    #[test]
    fn programs_of_the_start_menu_are_known_by_their_names() {
        let _ = unsafe { OleInitialize(None) };
        // The settings are on every Windows. Nothing is started: they are only looked at, as something that is carried.
        let app = "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
        let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{app}")), None::<&IBindCtx>) }.unwrap();
        let data: IDataObject = unsafe { item.BindToHandler(None::<&IBindCtx>, &BHID_DataObject) }.unwrap();
        assert!(files_of(&data).is_empty(), "it is no file");
        let carried = programs_of(&data);
        assert_eq!(carried.iter().map(|p| p.to_string_lossy().to_lowercase()).collect::<Vec<_>>(), [format!("shell:appsfolder\\{app}")]);
        let pin = apps::program_in(&carried[0]).unwrap();
        assert!(pin.id.eq_ignore_ascii_case(app) && !pin.name.is_empty() && apps::is_no_file(&carried[0]));
        // A file on the disk is none of these.
        let me = data_of(&[std::env::current_exe().unwrap()]).unwrap();
        assert!(programs_of(&me).is_empty() && !apps::is_no_file(Path::new("C:\\a.lnk")));
    }

    #[test]
    fn other_programs_get_the_files_that_are_carried() {
        let _ = unsafe { OleInitialize(None) };
        let me = std::env::current_exe().unwrap();
        let data = data_of(std::slice::from_ref(&me)).unwrap();
        assert_eq!(files_of(&data).iter().map(|f| f.to_string_lossy().to_lowercase()).collect::<Vec<_>>(), [me.to_string_lossy().to_lowercase()]);
    }
}
