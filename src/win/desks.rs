//! The desktops of Windows. It documents next to nothing about them: on which one a window is, and that is all. The list
//! with their names is in the registry, and keys lead from one to the next.
//!
//! The shell has interfaces that can do the rest. They are not documented and differ from build to build, once even under
//! the same number. So they are only used after they have been looked at from outside: Windows itself has a description of
//! every call for the way into the other process, and that has to say what is expected, call by call. What they answer has
//! to agree with the registry too. Where that fails everything goes on without them, with the keys.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, s, w};

const DESKTOPS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops";

// ---- what the registry says

/// Binary data or text from the registry of the user.
fn read(path: &str, name: &str) -> Option<Vec<u8>> {
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    let kinds = RRF_RT_REG_BINARY | RRF_RT_REG_SZ;
    let mut size = 0u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &path, &name, kinds, None, None, Some(&mut size)).ok().ok()?;
        let mut data = vec![0u8; size as usize];
        RegGetValueW(HKEY_CURRENT_USER, &path, &name, kinds, None, Some(data.as_mut_ptr().cast()), Some(&mut size)).ok().ok()?;
        data.truncate(size as usize);
        Some(data)
    }
}

/// Text as the registry holds it, up to its end mark.
fn wide(data: &[u8]) -> String {
    let all: Vec<u16> = data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&all)
}

/// The ids of desktops, which lie one after the other.
fn guids(data: &[u8]) -> Vec<GUID> {
    let id = |c: &[u8; 16]| GUID {
        data1: u32::from_le_bytes([c[0], c[1], c[2], c[3]]),
        data2: u16::from_le_bytes([c[4], c[5]]),
        data3: u16::from_le_bytes([c[6], c[7]]),
        data4: [c[8], c[9], c[10], c[11], c[12], c[13], c[14], c[15]],
    };
    data.as_chunks::<16>().0.iter().map(id).collect()
}

/// All desktops from left to right. There are none as long as there has never been a second one.
fn listed() -> Vec<GUID> {
    guids(&read(DESKTOPS, "VirtualDesktopIDs").unwrap_or_default())
}

/// The one that is shown, as far as the registry knows.
fn shown() -> Option<GUID> {
    let mut session = 0;
    let _ = unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
    let older = format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\SessionInfo\\{session}\\VirtualDesktops");
    let id = read(DESKTOPS, "CurrentVirtualDesktop").or_else(|| read(&older, "CurrentVirtualDesktop"))?;
    guids(&id).first().copied()
}

fn detail(id: &GUID, what: &str) -> Option<String> {
    read(&format!("{DESKTOPS}\\Desktops\\{{{id:?}}}"), what).map(|n| wide(&n)).filter(|n| !n.trim().is_empty())
}

/// The name the user has given to a desktop.
pub fn name_of(id: &GUID) -> Option<String> {
    detail(id, "Name")
}

/// Whether two desktops have the same picture on them, as far as is known.
pub fn look_alike(a: &GUID, b: &GUID) -> bool {
    detail(a, "Wallpaper").zip(detail(b, "Wallpaper")).is_none_or(|(a, b)| a == b)
}

/// The desktops there are and the one that is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct List {
    /// Empty if there has never been a second one and the shell does not tell either.
    pub ids: Vec<GUID>,
    pub current: usize,
}

impl List {
    pub fn len(&self) -> usize {
        self.ids.len().max(1)
    }

    pub fn place_of(&self, id: &GUID) -> Option<usize> {
        self.ids.iter().position(|i| i == id)
    }
}

// ---- which desktop a window is on: this much is documented

/// Belongs to one thread, which has to have started COM.
pub struct Desks {
    manager: Option<IVirtualDesktopManager>,
    shell: Option<Shell>,
}

impl Desks {
    pub fn new() -> Desks {
        Desks { manager: unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) }.ok(), shell: Shell::connect() }
    }

    pub fn of(&self, window: isize) -> Option<GUID> {
        self.manager.as_ref().and_then(|m| unsafe { m.GetWindowDesktopId(HWND(window as *mut _)) }.ok()).filter(|g| *g != GUID::zeroed())
    }

    /// `seen` are windows that can be seen now: they are on the desktop that is shown. Without one the registry has to do.
    pub fn list(&self, seen: &[isize]) -> List {
        let mut ids = listed();
        if let (true, Some(s)) = (ids.is_empty(), &self.shell) {
            ids = s.ids().unwrap_or_default();
        }
        let shown = seen.iter().take(3).find_map(|w| self.of(*w)).or_else(shown);
        let current = shown.and_then(|s| ids.iter().position(|i| *i == s)).unwrap_or(0);
        List { ids, current }
    }

    /// Whether desktops can be removed, moved and given windows, and not only made and walked along.
    pub fn is_able(&self) -> bool {
        self.shell.is_some()
    }

    /// Shows another desktop at once. `false` when only the keys can do it.
    pub fn go(&self, id: &GUID) -> bool {
        self.shell.as_ref().is_some_and(|s| s.with(id, |d| s.call_1(SWITCH, d)))
    }

    /// A new desktop at the right end.
    pub fn add(&self) -> Option<GUID> {
        self.shell.as_ref()?.add()
    }

    /// Its windows go to another one.
    pub fn remove(&self, id: &GUID, heir: &GUID) -> bool {
        id != heir && self.shell.as_ref().is_some_and(|s| s.with(id, |d| s.with(heir, |h| s.call_2(s.at.remove, d, h.as_raw() as usize))))
    }

    pub fn shift(&self, id: &GUID, to: usize) -> bool {
        self.shell.as_ref().is_some_and(|s| to < s.count() && s.with(id, |d| s.call_2(s.at.shift, d, to)))
    }

    pub fn send(&self, window: isize, id: &GUID) -> bool {
        self.shell.as_ref().is_some_and(|s| s.view(window).is_some_and(|v| s.with(id, |d| s.call_2(SEND, &v, d.as_raw() as usize))))
    }
}

// ---- the interfaces that are not documented

const SHELL: GUID = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
const INTERNAL: GUID = GUID::from_u128(0xC5E0CDCA_7B6E_41B2_9FC4_D93975CC467B);
/// Of build 22631.3085 and later. Between two builds one more call was put into the middle, under the same number.
const IID_INTERNAL: GUID = GUID::from_u128(0x53F5CA0B_158F_4124_900C_057158060B27);
const IID_DESKTOP: GUID = GUID::from_u128(0x3F07F4BE_B107_441A_AF0F_39D82529072C);
const IID_VIEWS: GUID = GUID::from_u128(0x1841C6D7_4F9D_42C0_AF41_8747538F10E5);

/// Calls by their number; the first three are those of every object.
const COUNT: usize = 3;
const SEND: usize = 4;
const CURRENT: usize = 6;
const LIST: usize = 7;
const SWITCH: usize = 9;
const DESKTOP_ID: usize = 4;
const VIEW_OF: usize = 6;

/// The numbers of the calls that are not the same everywhere.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Calls {
    add: usize,
    shift: usize,
    remove: usize,
}

/// What is known of one parameter: whether it goes in or comes out, or is a plain number that goes in, and what kind of
/// thing it is. The same number is the same kind within one library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    In(u16),
    Out(u16),
    Number,
}

/// Reads the memory of this process where it may not be there: then it is `None` and not a crash.
fn peek<T: Copy + Default>(at: *const u8) -> Option<T> {
    let mut t = T::default();
    let mut n = 0;
    unsafe { ReadProcessMemory(GetCurrentProcess(), at.cast(), (&raw mut t).cast(), size_of::<T>(), Some(&mut n)) }.ok()?;
    (n == size_of::<T>()).then_some(t)
}

/// Calls to another process go through a library of Windows that has a description of every interface, for the way there
/// and back. This finds the one of an interface and reads what goes in and what comes out of each of its calls, from the
/// third on. How it is put down is in the headers of the SDK: `ProxyFileInfo` and `CInterfaceStubHeader` in rpcproxy.h,
/// `MIDL_SERVER_INFO` in rpcndr.h. `None` when anything is not as described there.
fn described(library: PCWSTR, iid: &GUID) -> Option<Vec<Vec<Way>>> {
    let word = |at: *const u8, i: usize| peek::<*const u8>(at.wrapping_add(size_of::<usize>() * i));
    let (mut files, mut id): (*const u8, *const u8) = (std::ptr::null(), std::ptr::null());
    unsafe {
        let m = LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let tell: unsafe extern "system" fn(*mut *const u8, *mut *const u8) = std::mem::transmute(GetProcAddress(m, s!("GetProxyDllInfo"))?);
        tell(&mut files, &mut id);
        // It has to be the library that Windows really uses for this interface.
        if peek::<GUID>(id)? != CoGetPSClsid(iid).ok()? {
            return None;
        }
    }
    let file = |i: usize| word(files, i).filter(|f| !f.is_null());
    for f in (0..2000).map_while(file) {
        let stubs = word(f, 1)?;
        for i in 0..peek::<u16>(f.wrapping_add(5 * size_of::<usize>()))? as usize {
            let stub = word(stubs, i)?;
            if peek::<GUID>(word(stub, 0)?)? == *iid {
                let (info, count) = (word(stub, 1)?, peek::<u32>(stub.wrapping_add(2 * size_of::<usize>()))? as usize);
                let (text, places) = (word(info, 2)?, word(info, 3)?);
                return (3..count.min(64)).map(|n| ways(text.wrapping_add(peek::<u16>(places.wrapping_add(2 * n))? as usize), n)).collect();
            }
        }
    }
    None
}

/// Reads the description of one call. That is documented under "The -Oif procedure header" and "-Oif parameter
/// descriptors" in the documentation of RPC.
fn ways(at: *const u8, number: usize) -> Option<Vec<Way>> {
    const AUTO_HANDLE: u8 = 0x33;
    let byte = |i: usize| peek::<u8>(at.wrapping_add(i));
    let short = |i: usize| peek::<u16>(at.wrapping_add(i));
    let flags = byte(1)?;
    // Of an object, with a list of its parameters, and the handle that all objects have.
    if byte(0)? != AUTO_HANDLE || flags & 0x04 == 0 || flags & 0x40 == 0 {
        return None;
    }
    let mut i = if flags & 0x08 != 0 { 6 } else { 2 };
    if short(i)? as usize != number {
        return None;
    }
    // The number and the size of the stack, then twice two bytes for buffers.
    i += 8;
    let (more, count) = (byte(i)?, byte(i + 1)? as usize);
    i += 2;
    if more & 0x40 != 0 {
        i += byte(i)? as usize;
    }
    if count == 0 || count > 12 {
        return None;
    }
    let all: Option<Vec<(u16, u16)>> = (0..count).map(|p| Some((short(i + 6 * p)?, short(i + 6 * p + 4)?))).collect();
    let mut all = all?;
    // The last one is the answer whether it went well.
    if all.pop()?.0 & 0x20 == 0 {
        return None;
    }
    all.into_iter()
        .map(|(a, kind)| match (a & 0x08 != 0, a & 0x10 != 0) {
            (true, false) if a & 0x40 != 0 && a & 0x100 == 0 => Some(Way::Number),
            (true, false) => Some(Way::In(kind)),
            (false, true) => Some(Way::Out(kind)),
            _ => None,
        })
        .collect()
}

/// Finds the calls by what goes in and comes out. Up to the one that shows a desktop all builds agree; the newer ones have
/// one more before that which makes a new one.
fn calls(all: &[Vec<Way>]) -> Option<Calls> {
    use Way::*;
    let one = |number: usize| all.get(number - COUNT).map(Vec::as_slice);
    let (&[In(view), In(desk)], &[Out(given)], &[Out(list)], &[Out(count)]) = (one(SEND)?, one(CURRENT)?, one(LIST)?, one(COUNT)?) else { return None };
    let begins = matches!(one(5)?, [In(v), Out(c)] if *v == view && *c == count) && one(8)? == [In(desk), Number, Out(given)] && one(SWITCH)? == [In(desk)];
    let different = view != desk && given != list && given != desk;
    let add = if one(10)? == [In(desk)] { 11 } else { 10 };
    // Make one, move it, remove it, find it by its id, and what is left out when it is shown.
    let then = one(add)? == [Out(given)] && one(add + 1)? == [In(desk), Number] && one(add + 2)? == [In(desk), In(desk)];
    let last = matches!(one(add + 3)?, [In(id), Out(d)] if *d == given && *id != desk && *id != view) && one(add + 4)? == [In(desk), Out(list), Out(list)];
    (begins && different && then && last).then_some(Calls { add, shift: add + 1, remove: add + 2 })
}

/// Looks at all the interfaces once. Nothing is called for that.
fn checked() -> Option<Calls> {
    static CALLS: OnceLock<Option<Calls>> = OnceLock::new();
    *CALLS.get_or_init(|| {
        let internal = described(w!("ActXPrxy.dll"), &IID_INTERNAL)?;
        let at = calls(&internal)?;
        // An id comes out of a desktop that is of the same kind as the one by which it can be found.
        let of_desktop = described(w!("ActXPrxy.dll"), &IID_DESKTOP)?;
        let (&[Way::In(id), _], &[Way::Out(own)]) = (internal[at.remove + 1 - COUNT].as_slice(), of_desktop.get(DESKTOP_ID - 3)?.as_slice()) else { return None };
        // Three calls for lists, and one that has a window for something else than a list.
        let of_views = described(w!("OneCoreUAPCommonProxyStub.dll"), &IID_VIEWS)?;
        let (&[Way::Out(list)], &[Way::Out(same)], &[_, Way::Out(third)], &[Way::In(_), Way::Out(view)]) = (of_views.first()?.as_slice(), of_views.get(1)?.as_slice(), of_views.get(2)?.as_slice(), of_views.get(VIEW_OF - 3)?.as_slice()) else { return None };
        (id == own && list == same && list == third && view != list).then_some(at)
    })
}

struct Shell {
    internal: IUnknown,
    views: IUnknown,
    at: Calls,
}

impl Shell {
    fn connect() -> Option<Shell> {
        let at = checked()?;
        let (internal, views): (IUnknown, IUnknown);
        unsafe {
            let shell: IServiceProvider = CoCreateInstance(&SHELL, None, CLSCTX_LOCAL_SERVER).ok()?;
            let ask = |service: &GUID, iid: &GUID| {
                let mut p: *mut c_void = std::ptr::null_mut();
                (shell.vtable().QueryService)(shell.as_raw(), service, iid, &mut p).ok().ok()?;
                (!p.is_null()).then(|| IUnknown::from_raw(p))
            };
            internal = ask(&INTERNAL, &IID_INTERNAL)?;
            views = ask(&IID_VIEWS, &IID_VIEWS)?;
        }
        let s = Shell { internal, views, at };
        s.agrees().then_some(s)
    }

    /// Whether what it says is what the registry says. Nothing is changed by asking.
    fn agrees(&self) -> bool {
        let (Some(ids), listed) = (self.ids(), listed()) else { return false };
        let now = self.current().and_then(|d| self.id(&d));
        let known = if listed.is_empty() { ids.len() == 1 } else { ids == listed };
        known && self.count() == ids.len() && now.is_some_and(|n| ids.contains(&n)) && shown().is_none_or(|s| Some(s) == now)
    }

    /// The address of a call.
    unsafe fn call(object: &IUnknown, number: usize) -> *const c_void {
        unsafe { *(*(object.as_raw() as *const *const *const c_void)).add(number) }
    }

    fn count(&self) -> usize {
        let mut n = 0u32;
        // Every call was found to have these parameters before it is used for the first time.
        let f: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT = unsafe { std::mem::transmute(Shell::call(&self.internal, COUNT)) };
        if unsafe { f(self.internal.as_raw(), &mut n) }.is_ok() { n as usize } else { 0 }
    }

    /// A call that only gives something back.
    fn get(&self, number: usize) -> Option<IUnknown> {
        let mut p: *mut c_void = std::ptr::null_mut();
        let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT = unsafe { std::mem::transmute(Shell::call(&self.internal, number)) };
        unsafe { f(self.internal.as_raw(), &mut p).ok().ok()? };
        (!p.is_null()).then(|| unsafe { IUnknown::from_raw(p) })
    }

    fn call_1(&self, number: usize, a: &IUnknown) -> bool {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT = unsafe { std::mem::transmute(Shell::call(&self.internal, number)) };
        unsafe { f(self.internal.as_raw(), a.as_raw()) }.is_ok()
    }

    fn call_2(&self, number: usize, a: &IUnknown, b: usize) -> bool {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void, usize) -> HRESULT = unsafe { std::mem::transmute(Shell::call(&self.internal, number)) };
        unsafe { f(self.internal.as_raw(), a.as_raw(), b) }.is_ok()
    }

    fn current(&self) -> Option<IUnknown> {
        self.get(CURRENT)
    }

    fn all(&self) -> Option<Vec<IUnknown>> {
        let list: IObjectArray = self.get(LIST)?.cast().ok()?;
        let desktop = |i: u32| {
            let mut p: *mut c_void = std::ptr::null_mut();
            unsafe { (list.vtable().GetAt)(list.as_raw(), i, &IID_DESKTOP, &mut p).ok().ok()? };
            (!p.is_null()).then(|| unsafe { IUnknown::from_raw(p) })
        };
        (0..unsafe { list.GetCount() }.ok()?.min(200)).map(desktop).collect()
    }

    /// From left to right.
    fn ids(&self) -> Option<Vec<GUID>> {
        self.all()?.iter().map(|d| self.id(d)).collect()
    }

    fn id(&self, desktop: &IUnknown) -> Option<GUID> {
        let mut id = GUID::zeroed();
        let f: unsafe extern "system" fn(*mut c_void, *mut GUID) -> HRESULT = unsafe { std::mem::transmute(Shell::call(desktop, DESKTOP_ID)) };
        unsafe { f(desktop.as_raw(), &mut id).ok().ok()? };
        (id != GUID::zeroed()).then_some(id)
    }

    /// Calls `f` with the desktop that has this id.
    fn with(&self, id: &GUID, f: impl FnOnce(&IUnknown) -> bool) -> bool {
        self.all().unwrap_or_default().iter().find(|d| self.id(d).as_ref() == Some(id)).is_some_and(f)
    }

    fn add(&self) -> Option<GUID> {
        self.id(&self.get(self.at.add)?)
    }

    /// What the shell has for a window.
    fn view(&self, window: isize) -> Option<IUnknown> {
        let mut p: *mut c_void = std::ptr::null_mut();
        let f: unsafe extern "system" fn(*mut c_void, HWND, *mut *mut c_void) -> HRESULT = unsafe { std::mem::transmute(Shell::call(&self.views, VIEW_OF)) };
        unsafe { f(self.views.as_raw(), HWND(window as *mut _), &mut p).ok().ok()? };
        (!p.is_null()).then(|| unsafe { IUnknown::from_raw(p) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktops_are_read_as_the_registry_holds_them() {
        let one = [0x33, 0x22, 0x11, 0x00, 0x55, 0x44, 0x77, 0x66, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff];
        let two: Vec<u8> = one.iter().copied().chain([0; 16]).chain([1, 2, 3]).collect();
        let ids = guids(&two);
        assert_eq!(ids.len(), 2, "half an id is none");
        assert_eq!(format!("{{{:?}}}", ids[0]), "{00112233-4455-6677-8899-AABBCCDDEEFF}");
        let name: Vec<u8> = "Проект\0…".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(wide(&name), "Проект");
    }

    #[test]
    fn the_calls_are_found_in_both_known_builds_and_in_no_other() {
        use Way::*;
        // As this Windows has them: 2 is what the shell has for a window, 0x56 a desktop, 0x68 one that is given back.
        let begins = [vec![Out(8)], vec![In(2), In(0x56)], vec![In(2), Out(8)], vec![Out(0x68)], vec![Out(0x6c)], vec![In(0x56), Number, Out(0x68)], vec![In(0x56)]];
        let then = [vec![Out(0x68)], vec![In(0x56), Number], vec![In(0x56), In(0x56)], vec![In(0x22), Out(0x68)], vec![In(0x56), Out(0x6c), Out(0x6c)]];
        let older: Vec<Vec<Way>> = begins.iter().chain(&then).cloned().collect();
        let newer: Vec<Vec<Way>> = begins.iter().chain([&vec![In(0x56)]]).chain(&then).cloned().collect();
        assert_eq!(calls(&older), Some(Calls { add: 10, shift: 11, remove: 12 }));
        assert_eq!(calls(&newer), Some(Calls { add: 11, shift: 12, remove: 13 }));
        for i in 0..newer.len() {
            let mut other = newer.clone();
            other.remove(i);
            assert!(i == 6 || i == 7 || calls(&other).is_none(), "without {i}");
            let mut other = newer.clone();
            other.insert(i, vec![In(0x56), In(2)]);
            assert_eq!(calls(&other), None, "one more at {i}");
            let mut other = newer.clone();
            other[i][0] = In(0x77);
            // What an id looks like is only known from the desktops themselves: see `checked`.
            assert!(i == 11 || calls(&other).is_none(), "something else at {i}");
        }
        assert_eq!(calls(&newer[..9]), None);
        assert_eq!(calls(&[]), None);
    }

    #[test]
    fn memory_that_is_not_there_is_no_crash() {
        assert_eq!(peek::<u32>(std::ptr::null()), None);
        assert_eq!(peek::<u64>(std::ptr::without_provenance(0x10)), None);
        let there = 77u32;
        assert_eq!(peek::<u32>((&raw const there).cast()), Some(77));
    }

    /// What can be done with the desktops of this computer. It only asks, and changes nothing:
    /// `cargo test --profile quick --lib -- --ignored --nocapture what_the_shell_says_of_desktops`
    #[test]
    #[ignore = "depends on the computer"]
    fn what_the_shell_says_of_desktops() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let start = std::time::Instant::now();
        let d = Desks::new();
        println!("connected: {} after {:.1} ms", d.is_able(), start.elapsed().as_secs_f32() * 1000.0);
        println!("the registry: {} desktops, {}", listed().len(), if shown().is_some() { "and one that is shown" } else { "none of them shown" });
        if let Some(s) = &d.shell {
            println!("it counts {}, {:?}, and agrees: {}", s.count(), s.at, s.agrees());
        }
        println!("the calls: {:x?}", described(w!("ActXPrxy.dll"), &IID_INTERNAL));
        println!("{:?}", d.list(&[]).current);
    }
}
