//! What was copied last, for Spotlight. It is kept in memory only and is gone with Orchard; nothing is ever written down.
//! What a program marks as secret, as those for passwords do, is not even read. All of this is off unless the user wants
//! it (`clipboard_history`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use super::finder::clip;
use crate::ui::deeds::when::counted;
use crate::ui::spotlight::Clip;
use crate::ui::{is_russian, stack, t};

/// So many are kept, and no more than so many letters of all of them together.
const MOST: usize = 50;
const LETTERS: usize = 4 << 20;
/// A text longer than this is a file that somebody has copied whole.
const LONGEST: usize = 1 << 20;

/// With these programs say that what they have copied is nobody else's business.
const SECRET: [&str; 2] = ["ExcludeClipboardContentFromMonitorProcessing", "Clipboard Viewer Ignore"];
/// And with this one, a number that is zero, that it is not for a history.
const HISTORY: &str = "CanIncludeInClipboardHistory";

#[derive(Clone, Debug, PartialEq)]
enum Copied {
    Text(String),
    Files(Vec<PathBuf>),
}

impl Copied {
    fn size(&self) -> usize {
        match self {
            Copied::Text(s) => s.len(),
            Copied::Files(f) => f.iter().map(|p| p.as_os_str().len()).sum(),
        }
    }
}

#[derive(Default)]
struct Store {
    /// The latest one first, each with its number.
    all: Vec<(u64, Copied)>,
    last: u64,
}

impl Store {
    /// What was there already moves to the front. What is larger than all the room there is would only push out the rest.
    fn add(&mut self, new: Copied) {
        if new.size() > LETTERS {
            return;
        }
        self.all.retain(|a| a.1 != new);
        self.last += 1;
        self.all.insert(0, (self.last, new));
        self.all.truncate(MOST);
        let mut sum = 0;
        self.all.retain(|a| {
            sum += a.1.size();
            sum <= LETTERS
        });
    }

    fn shown(&self) -> Vec<Clip> {
        self.all.iter().map(|(id, c)| show(*id, c)).collect()
    }
}

fn show(id: u64, copied: &Copied) -> Clip {
    match copied {
        Copied::Text(s) => {
            let line: String = s.split_whitespace().take(60).collect::<Vec<_>>().join(" ").chars().take(200).collect();
            let n = s.chars().count() as u32;
            let letters = counted(n, if is_russian() { ["знак", "знака", "знаков"] } else { ["letter", "letters", ""] });
            Clip { id, text: line, note: format!("{} • {letters}", t("Текст", "Text")), files: false }
        }
        Copied::Files(all) => {
            let names: Vec<String> = all.iter().take(4).map(|p| stack::name_of(p)).collect();
            let number = counted(all.len() as u32, if is_russian() { ["файл", "файла", "файлов"] } else { ["file", "files", ""] });
            let folder = all.first().and_then(|p| p.parent()).map_or(String::new(), |p| format!(" • {}", p.display()));
            Clip { id, text: names.join(", "), note: format!("{number}{folder}"), files: true }
        }
    }
}

/// Whether what is on the clipboard may be remembered. `has` says whether it is there in a format, `number` what that says.
fn may_be_kept(has: impl Fn(&str) -> bool, number: impl Fn(&str) -> Option<u32>) -> bool {
    !SECRET.iter().any(|s| has(s)) && !(has(HISTORY) && number(HISTORY) != Some(1))
}

fn format(name: &str) -> u32 {
    unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) }
}

/// Reads what is on the clipboard now, if anybody may. Its owner may still have it open: then it is tried again.
fn read(window: HWND) -> Option<Copied> {
    let open = |i: i32| {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        unsafe { OpenClipboard(Some(window)).is_ok() }
    };
    if !(0..8).any(open) {
        return None;
    }
    // Everything is asked while nobody else can put something else there.
    let bytes = |format: u32, most: usize| unsafe {
        let m = HGLOBAL(GetClipboardData(format).ok()?.0);
        let from = GlobalLock(m).cast::<u8>();
        if from.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts(from, GlobalSize(m).min(most)).to_vec();
        let _ = GlobalUnlock(m);
        Some(all)
    };
    let has = |f: u32| unsafe { IsClipboardFormatAvailable(f) }.is_ok();
    let number = |name: &str| Some(u32::from_le_bytes(bytes(format(name), 4)?.try_into().ok()?));
    let (mut found, mut text) = (None, None);
    if may_be_kept(|name| has(format(name)), number) {
        if has(CF_HDROP.0 as u32) {
            let m = unsafe { GetClipboardData(CF_HDROP.0 as u32) };
            found = m.ok().map(|m| clip::files_in(windows::Win32::UI::Shell::HDROP(m.0))).filter(|f| !f.is_empty()).map(Copied::Files);
        } else if has(CF_UNICODETEXT.0 as u32) {
            text = bytes(CF_UNICODETEXT.0 as u32, 2 * LONGEST + 2);
        }
    }
    // Others wait for it: the letters can be looked at afterwards.
    let _ = unsafe { CloseClipboard() };
    found.or_else(|| {
        let units: Vec<u16> = text?.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0).collect();
        // Half of a text would be worse than none.
        (units.len() <= LONGEST).then(|| String::from_utf16_lossy(&units)).filter(|s| !s.trim().is_empty()).map(Copied::Text)
    })
}

thread_local! {
    static KEEPER: std::cell::OnceCell<(Arc<Mutex<Store>>, Arc<AtomicU64>)> = const { std::cell::OnceCell::new() };
}

unsafe extern "system" fn proc(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match message {
        WM_CLIPBOARDUPDATE => {
            if let Some(new) = read(window) {
                KEEPER.with(|k| {
                    if let Some((store, version)) = k.get()
                        && let Ok(mut s) = store.lock()
                    {
                        s.add(new);
                        version.fetch_add(1, SeqCst);
                    }
                });
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = RemoveClipboardFormatListener(window);
                let _ = DestroyWindow(window);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wp, lp) },
    }
}

/// Listens to the clipboard for as long as it exists, on a thread that sleeps while nothing is copied.
pub struct Clips {
    window: isize,
    store: Arc<Mutex<Store>>,
    /// Goes up with everything new.
    version: Arc<AtomicU64>,
}

impl Clips {
    pub fn start() -> Option<Clips> {
        let (store, version) = (Arc::<Mutex<Store>>::default(), Arc::<AtomicU64>::default());
        let (tell, told) = channel();
        let kept = (store.clone(), version.clone());
        std::thread::Builder::new()
            .name("clips".into())
            .spawn(move || unsafe {
                KEEPER.with(|k| drop(k.set(kept)));
                let instance: HINSTANCE = GetModuleHandleW(None).map(|h| h.into()).unwrap_or_default();
                let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: w!("OrchardClips"), ..Default::default() };
                RegisterClassW(&class);
                let window = CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, w!("Orchard Clipboard"), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance), None).ok();
                let window = window.filter(|w| AddClipboardFormatListener(*w).is_ok());
                let _ = tell.send(window.map(|w| w.0 as isize));
                if window.is_none() {
                    return;
                }
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
            })
            .ok()?;
        Some(Clips { window: told.recv().ok()??, store, version })
    }

    pub fn version(&self) -> u64 {
        self.version.load(SeqCst)
    }

    pub fn shown(&self) -> Vec<Clip> {
        self.store.lock().map(|s| s.shown()).unwrap_or_default()
    }

    /// Puts one of them on the clipboard again. `false` when that did not work: then something else is on it.
    pub fn put_back(&self, id: u64) -> bool {
        let Some(copied) = self.store.lock().ok().and_then(|s| s.all.iter().find(|a| a.0 == id).map(|a| a.1.clone())) else { return false };
        match copied {
            Copied::Text(s) => clip::copy_text(self.window, &s),
            Copied::Files(f) => clip::copy_files(self.window, &f, false),
        }
    }
}

impl Drop for Clips {
    fn drop(&mut self) {
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Ok(mut s) = self.store.lock() {
            s.all = Vec::new();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn what_is_marked_as_secret_is_never_kept() {
        let kept = |formats: &[&str], number: Option<u32>| may_be_kept(|f| formats.contains(&f), |_| number);
        assert!(kept(&[], None) && kept(&["Rich Text Format"], None));
        assert!(!kept(&["ExcludeClipboardContentFromMonitorProcessing"], None) && !kept(&["Clipboard Viewer Ignore"], None));
        assert!(!kept(&[HISTORY], Some(0)) && kept(&[HISTORY], Some(1)));
        // One that says something but not what it is, is not trusted.
        assert!(!kept(&[HISTORY], None));
    }

    #[test]
    fn the_latest_is_first_and_only_there_once() {
        let mut s = Store::default();
        for word in ["а", "б", "а", "в"] {
            s.add(Copied::Text(word.into()));
        }
        assert_eq!(s.shown().iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["в", "а", "б"]);
        (0..200).for_each(|i| s.add(Copied::Text(format!("слово {i}"))));
        assert_eq!((s.all.len(), s.shown()[0].text.as_str()), (MOST, "слово 199"));
        // A few huge ones push the older ones out.
        (0..6).for_each(|i| s.add(Copied::Text(format!("{i}").repeat(LONGEST - 1))));
        assert!(s.all.iter().map(|a| a.1.size()).sum::<usize>() <= LETTERS && s.all.len() < 6);
    }

    #[test]
    fn something_huge_does_not_push_everything_else_out() {
        let mut s = Store::default();
        s.add(Copied::Text("нужное".into()));
        let folder = "C:\\папка с длинным названием\\".repeat(4);
        s.add(Copied::Files((0..40_000).map(|i| format!("{folder}{i}.jpg").into()).collect()));
        assert_eq!(s.shown().iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["нужное"]);
    }

    /// `cargo test --profile quick --lib -- --ignored --nocapture how_long_a_full_history_takes`
    #[test]
    #[ignore]
    fn how_long_a_full_history_takes() {
        let mut s = Store::default();
        (0..MOST).for_each(|i| s.add(Copied::Text(format!("{i} {}", "слово и дело ".repeat(LETTERS / MOST / 25)))));
        let t = std::time::Instant::now();
        (0..20).for_each(|_| assert_eq!(s.shown().len(), MOST));
        println!("{} texts of {} bytes: {:.2} ms", s.all.len(), s.all[0].1.size(), t.elapsed().as_secs_f64() * 50.0);
    }

    #[test]
    fn a_row_says_what_was_copied() {
        let c = show(1, &Copied::Text("  первая\r\n\tстрока ".into()));
        assert_eq!((c.text.as_str(), c.note.as_str()), ("первая строка", "Текст • 18 знаков"));
        let c = show(2, &Copied::Files(vec!["C:\\а\\б.txt".into(), "C:\\а\\в.txt".into()]));
        assert_eq!((c.text.as_str(), c.note.as_str(), c.files), ("б.txt, в.txt", "2 файла • C:\\а", true));
        assert!(show(3, &Copied::Text("ы".repeat(5000))).text.chars().count() == 200);
    }

    /// Every window station has a clipboard of its own. This takes one in which there is no user, and runs itself once
    /// more in there: what the user has copied is neither read nor changed.
    #[test]
    fn what_is_copied_is_remembered_unless_it_is_secret() {
        out_of_sight("win::clips::tests::what_is_copied_is_remembered_unless_it_is_secret", copy_things);
    }

    /// Does something in a window station without a user: nobody sees its windows, and none of them takes the keyboard.
    /// `name` is the whole name of the test that wants this and does nothing else.
    pub fn out_of_sight(name: &str, what: impl FnOnce()) {
        const LEVEL: &str = "ORCHARD_TEST_STATION";
        match std::env::var(LEVEL).as_deref() {
            Err(_) => {
                let out = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([name, "--exact", "--nocapture"])
                    .env(LEVEL, "make")
                    .env("ORCHARD_PARENT_STATION", station_name())
                    .output().unwrap();
                assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            }
            Ok("make") => make_a_station(LEVEL, name),
            Ok(_) => {
                assert_private_station();
                what();
            }
        }
    }

    fn make_a_station(level: &str, name: &str) {
        use windows::Win32::System::StationsAndDesktops::*;
        use windows::Win32::System::Threading::*;
        use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
        use windows::core::PWSTR;
        // This process has only this one test, so nobody else is moved along with it.
        unsafe { std::env::set_var(level, "use") };
        unsafe {
            // An unnamed station is derived from the logon ID. In a runner service it can
            // alias the parent's station. A named, create-only station avoids sharing it.
            let station = if interactive() {
                CreateWindowStationW(None, 0, 0x37f, None)
            } else {
                let unique = HSTRING::from(format!("OrchardTest-{}", std::process::id()));
                CreateWindowStationW(&unique, 1, 0x37f, None)
            }.unwrap();
            SetProcessWindowStation(station).unwrap();
            assert_private_station();
            let desktop = CreateDesktopW(w!("orchard"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1ff, None).unwrap();
            let mut place: Vec<u16> = format!("{}\\orchard\0", station_name()).encode_utf16().collect();
            let mut line: Vec<u16> = format!("\"{}\" {name} --exact --nocapture\0", std::env::current_exe().unwrap().display()).encode_utf16().collect();
            // What it says is to be seen as well.
            let (out, err) = (GetStdHandle(STD_OUTPUT_HANDLE).unwrap(), GetStdHandle(STD_ERROR_HANDLE).unwrap());
            for h in [out, err] {
                let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT);
            }
            let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(place.as_mut_ptr()), dwFlags: STARTF_USESTDHANDLES, hStdOutput: out, hStdError: err, ..Default::default() };
            let mut made = PROCESS_INFORMATION::default();
            CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, true, PROCESS_CREATION_FLAGS(0), None, None, &start, &mut made).unwrap();
            assert_eq!(WaitForSingleObject(made.hProcess, 30_000), WAIT_OBJECT_0);
            let mut code = 1;
            GetExitCodeProcess(made.hProcess, &mut code).unwrap();
            let _ = (CloseHandle(made.hProcess), CloseHandle(made.hThread), CloseDesktop(desktop));
            assert_eq!(code, 0, "what happened in there is above");
        }
    }

    pub(crate) fn interactive() -> bool {
        station_name().eq_ignore_ascii_case("winsta0")
    }

    fn assert_private_station() {
        let outside = std::env::var("ORCHARD_PARENT_STATION").unwrap();
        let name = station_name();
        assert!(!name.eq_ignore_ascii_case("winsta0") && !name.eq_ignore_ascii_case(&outside),
            "refusing to access a shared clipboard");
    }

    fn station_name() -> String {
        use windows::Win32::System::StationsAndDesktops::*;
        let mut told = [0u16; 128];
        unsafe { GetUserObjectInformationW(HANDLE(GetProcessWindowStation().unwrap().0), UOI_NAME, Some(told.as_mut_ptr().cast()), size_of_val(&told) as u32, None) }.unwrap();
        let name = String::from_utf16_lossy(&told[..told.iter().position(|c| *c == 0).unwrap()]);
        assert!(!name.is_empty());
        name
    }

    fn copy_things() {
        // Two empty clipboards can have identical sequence numbers. Verify isolation by station.
        assert_private_station();
        let own = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap().0 as isize;
        let clips = Clips::start().unwrap();
        let mut seen = 0;
        // Waits for something new, or makes sure that there is nothing.
        let mut news = |want: bool| {
            for _ in 0..if want { 200 } else { 25 } {
                std::thread::sleep(std::time::Duration::from_millis(10));
                if clips.version() != seen {
                    seen = clips.version();
                    return assert!(want, "it was kept: {:?}", clips.shown().first());
                }
            }
            assert!(!want, "nothing was heard");
        };
        clip::copy_text(own, "первое");
        news(true);
        // A text with a mark next to it, as programs for passwords copy it.
        let marked = |text: &str, mark: &str, value: u32| {
            let c = clip::Clipboard::open(own).unwrap();
            let _ = unsafe { EmptyClipboard() };
            c.put(CF_UNICODETEXT.0 as u32, &text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
            c.put(format(mark), &value.to_le_bytes());
        };
        for secret in SECRET {
            marked("пароль", secret, 0);
            news(false);
        }
        marked("пароль", HISTORY, 0);
        news(false);
        marked("можно", HISTORY, 1);
        news(true);
        clip::copy_files(own, &["C:\\а\\б.txt".into()], false);
        news(true);
        let texts = |c: &Clips| c.shown().into_iter().map(|c| c.text).collect::<Vec<_>>();
        assert_eq!(texts(&clips), ["б.txt", "можно", "первое"]);
        // What is taken again is on the clipboard then, and moves to the front.
        let id = clips.shown()[2].id;
        assert!(clips.put_back(id) && !clips.put_back(999));
        news(true);
        assert_eq!((texts(&clips), clip::text(own).as_deref()), (vec!["первое".to_string(), "б.txt".into(), "можно".into()], Some("первое")));
        // Another program is busy with the clipboard: nothing is pasted then, least of all what is on it.
        let (held, go_on) = (channel(), channel::<()>());
        let busy = std::thread::spawn(move || {
            let c = clip::Clipboard::open(0).unwrap();
            held.0.send(()).unwrap();
            let _ = go_on.1.recv();
            drop(c);
        });
        held.1.recv().unwrap();
        assert!(!clips.put_back(clips.shown()[1].id), "it was not put there");
        drop(go_on.0);
        busy.join().unwrap();
        // And one that has to write down first what was copied from it, and hangs.
        let (there, hangs) = (channel(), std::time::Duration::from_secs(4));
        let lazy = std::thread::spawn(move || {
            let own = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap();
            let c = clip::Clipboard::open(own.0 as isize).unwrap();
            let _ = unsafe { EmptyClipboard() };
            // For the listener this one is none of its business.
            c.put(format(SECRET[0]), &[1]);
            let _ = unsafe { SetClipboardData(CF_UNICODETEXT.0 as u32, None) };
            drop(c);
            there.0.send(()).unwrap();
            std::thread::sleep(hangs);
        });
        there.1.recv().unwrap();
        let t = std::time::Instant::now();
        assert_eq!(super::super::spotlight::clipboard(), None);
        assert!(t.elapsed() < hangs / 4, "the thread that draws has waited for {:?}", t.elapsed());
        lazy.join().unwrap();
        let store = clips.store.clone();
        drop(clips);
        clip::clear(own);
        assert!(store.lock().unwrap().all.is_empty(), "nothing is left of it");
    }
}
