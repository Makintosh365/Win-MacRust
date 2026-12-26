//! What the menu of a program in the Dock has to find out first, on a thread of its own: the files it had open lately,
//! and whether it starts when the user signs in.
//!
//! The files come from the lists that Windows itself shows in the menus of its taskbar. A program that keeps none gets
//! those of the last files of the user that it would open. If the user has turned these lists off, there is nothing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Foundation::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::*;
use windows::core::{GUID, HSTRING, Interface, PCWSTR, PWSTR};

use super::apps::{self, taken};

/// So many files a menu shows at most, as on a Mac.
pub const FILES: usize = 10;
/// So many of the last files of the user are looked through for programs that keep no list.
const LOOKED: usize = 150;
/// The names of programs in the start menu and those last files are asked for again after this long.
const STALE: Duration = Duration::from_secs(300);
const STALE_FILES: Duration = Duration::from_secs(20);

/// Whether a program starts when the user signs in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Login {
    #[default]
    No,
    /// Through a shortcut in the folder for that, which can be taken away again.
    Yes,
    /// By other means, which the program has set up itself: only the settings of Windows turn that off.
    Elsewhere,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub files: Vec<PathBuf>,
    pub login: Login,
}

#[derive(Debug, PartialEq)]
pub enum Ask {
    /// The pointer is on this program.
    Look(String),
    /// Start it at every sign-in from now on, or not any more: its id, its name and what the Dock opens for it.
    Login { id: String, name: String, target: String, on: bool },
}

pub fn start(tell: impl Fn(String, Found) -> bool + Send + 'static) -> Sender<Ask> {
    let (ask, asked) = channel();
    std::thread::Builder::new()
        .name("recent".into())
        .spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Looker::default().run(&asked, tell);
        })
        .ok();
    ask
}

#[derive(Default)]
struct Looker {
    /// The names under which Windows knows the programs of the start menu, by their files.
    names: Option<(Instant, HashMap<String, Vec<String>>)>,
    last: Option<(Instant, Vec<PathBuf>)>,
    /// What opens files with these endings.
    openers: HashMap<String, Option<String>>,
}

impl Looker {
    fn run(mut self, asked: &Receiver<Ask>, tell: impl Fn(String, Found) -> bool) {
        // The first look takes a second or two: it is done before anybody asks, once Orchard itself has started.
        let mut next = asked.recv_timeout(Duration::from_secs(5));
        if next == Err(RecvTimeoutError::Timeout) {
            self.names_of("");
            self.opened_by("");
            next = asked.recv().map_err(|_| RecvTimeoutError::Disconnected);
        }
        while let Ok(first) = std::mem::replace(&mut next, Err(RecvTimeoutError::Timeout)).or_else(|_| asked.recv()) {
            let mut look = None;
            // A pointer that runs along the Dock asks about every program on its way: only the last one matters.
            for a in std::iter::once(first).chain(asked.try_iter()) {
                match a {
                    Ask::Look(id) => look = Some(id),
                    Ask::Login { id, name, target, on } => {
                        if let Some(folder) = folder(&FOLDERID_Startup) {
                            set_login(&folder, &id, &name, &target, on, &to_bin);
                        }
                        look = Some(id);
                    }
                }
            }
            if let Some(id) = look {
                let found = Found { files: self.files(&id), login: login(&id) };
                if !tell(id, found) {
                    return;
                }
            }
        }
    }

    fn files(&mut self, id: &str) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = self.names_of(id).iter().flat_map(|n| listed(n)).collect();
        if all.is_empty() {
            all = self.opened_by(id);
        }
        let mut seen: Vec<PathBuf> = Vec::new();
        for f in all {
            if seen.len() < FILES && !seen.contains(&f) && is_near(&f) && f.is_file() {
                seen.push(f);
            }
        }
        seen
    }

    /// The names under which a program may have its list.
    fn names_of(&mut self, id: &str) -> Vec<String> {
        if apps::is_packaged(id) {
            return vec![id.into()];
        }
        if self.names.as_ref().is_none_or(|n| n.0.elapsed() > STALE) {
            self.names = Some((Instant::now(), start_menu()));
        }
        let mut all = self.names.as_ref().and_then(|n| n.1.get(id)).cloned().unwrap_or_default();
        for name in own_names(id) {
            if !all.iter().any(|a| a.eq_ignore_ascii_case(&name)) {
                all.push(name);
            }
        }
        all
    }

    /// The last files of the user that this program would open.
    fn opened_by(&mut self, id: &str) -> Vec<PathBuf> {
        if self.last.as_ref().is_none_or(|l| l.0.elapsed() > STALE_FILES) {
            self.last = Some((Instant::now(), folder(&FOLDERID_Recent).map_or(Vec::new(), |f| last_files(&f))));
        }
        let Some((_, last)) = &self.last else { return Vec::new() };
        let mut all = Vec::new();
        for f in last {
            let Some(ending) = f.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())) else { continue };
            if self.openers.entry(ending.clone()).or_insert_with(|| opener(&ending)).as_deref() == Some(id) {
                all.push(f.clone());
            }
        }
        all
    }
}

fn folder(id: &GUID) -> Option<PathBuf> {
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok().and_then(taken).map(PathBuf::from)
}

/// Whether a file is on a disk of this computer: one on a server that is gone would hold everything up.
fn is_near(file: &Path) -> bool {
    const REMOTE: u32 = 4;
    let name = file.to_string_lossy();
    let disk = name.get(..3).filter(|d| d.ends_with(":\\"));
    disk.is_some_and(|d| unsafe { GetDriveTypeW(&HSTRING::from(d)) } != REMOTE)
}

fn start_menu() -> HashMap<String, Vec<String>> {
    let mut all: HashMap<String, Vec<String>> = HashMap::new();
    let mut read = || -> windows::core::Result<()> {
        unsafe {
            let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            loop {
                let (mut one, mut n) = ([None], 0);
                if list.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                    return Ok(());
                }
                let [Some(item)] = one else { return Ok(()) };
                let name = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok().and_then(taken);
                let file = item.cast::<IShellItem2>().ok().and_then(|i| i.GetString(&PKEY_Link_TargetParsingPath).ok()).and_then(taken);
                if let (Some(name), Some(file)) = (name, file) {
                    all.entry(file.to_lowercase()).or_default().push(name);
                }
            }
        }
    };
    let _ = read();
    all
}

/// The names Windows gives a program that has none of its own: its path, with the best known folders by their numbers.
fn own_names(id: &str) -> Vec<String> {
    let known = [FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86, FOLDERID_System, FOLDERID_SystemX86, FOLDERID_Windows, FOLDERID_UserProgramFiles];
    let inside = known.iter().find_map(|k| {
        let rest = id.strip_prefix(&folder(k)?.to_string_lossy().to_lowercase())?;
        rest.starts_with('\\').then(|| format!("{{{k:?}}}{rest}"))
    });
    inside.into_iter().chain([id.to_string()]).collect()
}

/// The files on the list that a program has under this name, the last one first.
fn listed(name: &str) -> Vec<PathBuf> {
    let read = || -> windows::core::Result<Vec<PathBuf>> {
        unsafe {
            let lists: IApplicationDocumentLists = CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER)?;
            lists.SetAppID(&HSTRING::from(name))?;
            let all: IObjectArray = lists.GetList(ADLT_RECENT, 2 * FILES as u32)?;
            let mut files = Vec::new();
            for i in 0..all.GetCount()? {
                if let Ok(item) = all.GetAt::<IShellItem>(i) {
                    files.extend(item.GetDisplayName(SIGDN_FILESYSPATH).ok().and_then(taken));
                } else if let Ok(link) = all.GetAt::<IShellLinkW>(i) {
                    let mut path = [0u16; 1024];
                    if link.GetPath(&mut path, std::ptr::null_mut(), 0).is_ok() {
                        files.push(text_in(&path));
                    }
                }
            }
            Ok(files.into_iter().filter(|f| !f.is_empty()).map(PathBuf::from).collect())
        }
    };
    read().unwrap_or_default()
}

fn text_in(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())])
}

/// What the shortcuts in a folder lead to, the newest one first.
fn last_files(folder: &Path) -> Vec<PathBuf> {
    let mut links: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| is_link(&e.path()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    links.sort_by_key(|l| std::cmp::Reverse(l.0));
    links.iter().take(LOOKED).filter_map(|l| apps::path_in(&l.1)).map(PathBuf::from).collect()
}

fn is_link(file: &Path) -> bool {
    file.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
}

/// The program that opens files with this ending, as the Dock knows it.
fn opener(ending: &str) -> Option<String> {
    let ask = |what: ASSOCSTR| {
        let (mut buf, mut n) = ([0u16; 1024], 1024);
        let ok = unsafe { AssocQueryStringW(ASSOCF_NONE, what, &HSTRING::from(ending), PCWSTR::null(), Some(PWSTR(buf.as_mut_ptr())), &mut n) }.is_ok();
        ok.then(|| text_in(&buf)).filter(|t| !t.is_empty())
    };
    ask(ASSOCSTR_APPID).filter(|a| apps::is_packaged(a)).or_else(|| ask(ASSOCSTR_EXECUTABLE).map(|e| e.to_lowercase()))
}

// ---- at every sign-in

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
/// Where Windows notes what the user has turned off in its settings.
const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved";

/// The names and texts of all values of a key.
fn values(root: HKEY, path: &str) -> Vec<(String, String)> {
    let mut all = Vec::new();
    let mut key = HKEY::default();
    unsafe {
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key).is_err() {
            return all;
        }
        for i in 0..500 {
            let (mut name, mut data) = ([0u16; 512], [0u16; 2048]);
            let (mut name_len, mut size) = (name.len() as u32, size_of_val(&data) as u32);
            let r = RegEnumValueW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, None, Some(data.as_mut_ptr().cast()), Some(&mut size));
            if r == ERROR_NO_MORE_ITEMS {
                break;
            }
            if r.is_ok() {
                all.push((String::from_utf16_lossy(&name[..name_len as usize]), text_in(&data)));
            }
        }
        let _ = RegCloseKey(key);
    }
    all
}

/// Whether the user has turned this off in the settings of Windows, which leaves the entry itself where it is.
fn is_off(root: HKEY, kind: &str, name: &str) -> bool {
    let (mut data, mut size) = ([0u8; 12], 12);
    let path = HSTRING::from(format!("{APPROVED}\\{kind}"));
    let read = unsafe { RegGetValueW(root, &path, &HSTRING::from(name), RRF_RT_REG_BINARY, None, Some(data.as_mut_ptr().cast()), Some(&mut size)) };
    // Nothing says what these bytes mean; whoever reads them sees that the first one is odd for what is off.
    read.is_ok() && data[0] & 1 == 1
}

/// Whether a command line starts this program.
fn starts(line: &str, id: &str) -> bool {
    let line = line.to_lowercase();
    let line = line.trim_start().trim_start_matches('"');
    let itself = line.strip_prefix(id).is_some_and(|rest| rest.is_empty() || rest.starts_with(['"', ' ']));
    let updater = || line.find("update.exe").and_then(|i| apps::updated(&line[..i + "update.exe".len()], &line[i..]));
    itself || updater().is_some_and(|p| p.to_lowercase() == id)
}

/// The shortcuts in a folder that lead to a program.
fn links_to(folder: &Path, id: &str) -> Vec<PathBuf> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    all.filter(|p| is_link(p) && apps::program_in(p).is_some_and(|q| q.id == id)).collect()
}

fn login(id: &str) -> Login {
    let named = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let on = |f: &GUID, root: HKEY| folder(f).is_some_and(|f| links_to(&f, id).iter().any(|l| !is_off(root, "StartupFolder", &named(l))));
    if on(&FOLDERID_Startup, HKEY_CURRENT_USER) {
        return Login::Yes;
    }
    let run = |root: HKEY| values(root, RUN).iter().any(|(name, line)| starts(line, id) && !is_off(root, "Run", name));
    if run(HKEY_CURRENT_USER) || run(HKEY_LOCAL_MACHINE) || on(&FOLDERID_CommonStartup, HKEY_LOCAL_MACHINE) { Login::Elsewhere } else { Login::No }
}

/// Where the user finds them again, in the bin and with "undo" in the finder.
fn to_bin(links: Vec<PathBuf>) {
    super::finder::work(0, crate::ui::finder::Job::Trash(links));
}

/// Puts a shortcut to a program into the folder, or takes all of them away that lead there with `remove`. Not each of them
/// was made here: the user may have written down in one what the program is to open.
fn set_login(folder: &Path, id: &str, name: &str, target: &str, on: bool, remove: &dyn Fn(Vec<PathBuf>)) {
    let old = links_to(folder, id);
    if !on {
        if !old.is_empty() {
            remove(old);
        }
        return;
    }
    let link = old.first().cloned().unwrap_or_else(|| {
        let name: String = name.chars().filter(|c| !"\\/:*?\"<>|".contains(*c) && !c.is_control()).collect();
        folder.join(format!("{}.lnk", if name.trim().is_empty() { apps::stem(id) } else { name.trim().into() }))
    });
    if old.is_empty() {
        // A shortcut in the Dock may say more than the program alone: how to start it.
        let copied = is_link(Path::new(target)) && std::fs::copy(target, &link).is_ok();
        if !copied && write_link(&link, id).is_err() {
            return;
        }
    }
    // It may still be noted as turned off from an earlier time.
    let name = link.file_name().map(HSTRING::from).unwrap_or_default();
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(format!("{APPROVED}\\StartupFolder")), &name) };
}

fn write_link(link: &Path, id: &str) -> windows::core::Result<()> {
    unsafe {
        let new: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        if apps::is_packaged(id) {
            let mut list = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(apps::shell_name(id)), None, &mut list, 0, None)?;
            let set = new.SetIDList(list);
            ILFree(Some(list));
            set?;
        } else {
            new.SetPath(&HSTRING::from(id))?;
            if let Some(folder) = Path::new(id).parent() {
                let _ = new.SetWorkingDirectory(&HSTRING::from(folder.as_os_str()));
            }
        }
        new.cast::<IPersistFile>()?.Save(&HSTRING::from(link.as_os_str()), true)
    }
}

/// The page of Windows about what starts by itself.
pub const PAGE: &str = "ms-settings:startupapps";

#[cfg(test)]
mod tests {
    use super::*;

    struct Yard(PathBuf);

    impl Yard {
        fn new(name: &str) -> Yard {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let p = std::env::temp_dir().join(format!("orchard-test-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            Yard(p.canonicalize().unwrap().to_string_lossy().trim_start_matches("\\\\?\\").into())
        }
    }

    impl Drop for Yard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_command_line_is_known_by_its_program() {
        let id = "c:\\program files\\чат\\chat.exe";
        for line in ["\"C:\\Program Files\\Чат\\Chat.exe\" --hidden", "C:\\Program Files\\Чат\\chat.exe", " c:\\program files\\чат\\chat.exe /start"] {
            assert!(starts(line, id), "{line}");
        }
        for line in ["", "\"C:\\Program Files\\Чат\\Chat.exe.bak\"", "C:\\Program Files\\Чат\\chat.exe2", "rundll32 c:\\program files\\чат\\chat.exe"] {
            assert!(!starts(line, id), "{line}");
        }
    }

    #[test]
    fn a_program_is_put_into_the_folder_and_taken_out_again() {
        let y = Yard::new("recent-login");
        let (folder, exe) = (y.0.join("Автозагрузка"), y.0.join("Игра.exe"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&exe, "не программа").unwrap();
        std::fs::write(folder.join("заметка.txt"), "остаётся").unwrap();
        let id = exe.to_string_lossy().to_lowercase();
        assert!(links_to(&folder, &id).is_empty());
        // Nothing is lost when it is taken out again: here it only goes elsewhere, else into the bin.
        let away = y.0.join("Убранное");
        std::fs::create_dir_all(&away).unwrap();
        let remove = |links: Vec<PathBuf>| links.iter().for_each(|l| std::fs::rename(l, away.join(l.file_name().unwrap())).unwrap());
        set_login(&folder, &id, "Игра: «та»?", &exe.to_string_lossy(), true, &remove);
        // Once more changes nothing.
        set_login(&folder, &id, "Другое имя", &exe.to_string_lossy(), true, &remove);
        assert_eq!(links_to(&folder, &id), [folder.join("Игра «та».lnk")]);
        // A shortcut in the Dock is taken as it is.
        let own = y.0.join("Своя.lnk");
        std::fs::copy(folder.join("Игра «та».lnk"), &own).unwrap();
        set_login(&folder, &id, "Игра", "", false, &remove);
        assert!(links_to(&folder, &id).is_empty() && away.join("Игра «та».lnk").exists() && folder.join("заметка.txt").exists() && exe.exists());
        set_login(&folder, &id, "Игра", &own.to_string_lossy(), true, &remove);
        assert_eq!(std::fs::read(folder.join("Игра.lnk")).unwrap(), std::fs::read(&own).unwrap());
    }

    #[test]
    fn the_last_files_are_those_behind_the_newest_shortcuts() {
        let y = Yard::new("recent-files");
        let links = y.0.join("Недавние");
        std::fs::create_dir_all(&links).unwrap();
        for (i, name) in ["а.txt", "б.txt", "в.txt"].iter().enumerate() {
            let file = y.0.join(name);
            std::fs::write(&file, name).unwrap();
            write_link(&links.join(format!("{i}.lnk")), &file.to_string_lossy()).unwrap();
            std::thread::sleep(Duration::from_millis(30));
        }
        std::fs::write(links.join("desktop.ini"), "").unwrap();
        let names: Vec<String> = last_files(&links).iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["в.txt", "б.txt", "а.txt"]);
        assert!(is_near(&y.0) && !is_near(Path::new("\\\\server\\папка\\а.txt")) && !is_near(Path::new("shell:AppsFolder")));
    }

    #[test]
    fn a_program_without_a_name_goes_by_its_path() {
        let windows = folder(&FOLDERID_System).unwrap().to_string_lossy().to_lowercase();
        let names = own_names(&format!("{windows}\\mspaint.exe"));
        assert_eq!(names[0].to_lowercase(), "{1ac14e77-02e7-4e5d-b744-2eb1ae5198b7}\\mspaint.exe");
        assert_eq!(own_names("d:\\игры\\игра.exe"), ["d:\\игры\\игра.exe"]);
    }

    /// How many files there are for the programs that are open, and how long it takes to find them. Nothing else is said:
    /// `cargo test --profile quick --lib -- --ignored --nocapture what_programs_had_open`
    #[test]
    #[ignore = "depends on the computer"]
    fn what_programs_had_open() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let mut l = Looker::default();
        for app in apps::running(&[]) {
            let t = Instant::now();
            let names = l.names_of(&app.id);
            let listed: usize = names.iter().map(|n| listed(n).len()).sum();
            let files = l.files(&app.id).len();
            println!("{}: {} names, {listed} on their lists, {files} files, starts at sign-in: {:?}, {:?}", apps::stem(&app.id), names.len(), login(&app.id), t.elapsed());
        }
        println!("the last files of the user: {}", l.last.map_or(0, |l| l.1.len()));
    }
}
