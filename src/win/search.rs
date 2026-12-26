//! What Spotlight finds: the programs of the start menu, files from the index that Windows keeps, and pages of the
//! settings. It has a thread of its own: the icons of all programs take whole seconds, a look into the index may take
//! a tenth of one.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Search::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Shell::*;
use windows::core::{GUID, HSTRING, IUnknown, Interface, PWSTR, Result};

use super::apps::{self, taken};
use crate::gfx::bitmap::{BODY, Bitmap, app_tile};
use crate::gfx::canvas::{Canvas, Rect};
use crate::ui::find::{Name, Query};
use crate::ui::spotlight::{App, BIG_ICON, File, Group, Library, Page, SMALL_ICON};
use crate::ui::t;

pub enum Ask {
    /// The pixels per point and whether the theme is dark: the icons are made for that. Also looks for new programs.
    Programs(f32, bool),
    /// Files with this in their name, or the latest ones. The answer has the same number.
    Files(u64, String),
}

pub enum Found {
    Library(Arc<Library>),
    Files(u64, Vec<File>),
}

/// So many files are asked for, and shown of the latest ones.
const FILES: usize = 60;
const RECENT: usize = 24;

/// The start menu is looked at again after this time: that takes it almost half a second.
const AGAIN: Duration = Duration::from_secs(600);

/// Starts the thread; `tell` gets what it finds and says whether anybody still listens.
pub fn start(tell: impl Fn(Found) -> bool + Send + 'static) -> Sender<Ask> {
    let (ask, asked) = channel();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            // The first look at all icons happens while the user signs in, when everything else starts as well.
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
        Search::default().run(asked, tell);
    });
    ask
}

#[derive(Default)]
struct Search {
    look: (f32, bool),
    library: Library,
    /// The icons that are finished, by what the start menu calls the program.
    icons: HashMap<String, Arc<Bitmap>>,
    /// Programs that still need one.
    todo: Vec<usize>,
    index: Option<Index>,
    /// The icons of files, by their kind.
    kinds: HashMap<String, Option<Arc<Bitmap>>>,
}

impl Search {
    fn run(mut self, asked: Receiver<Ask>, tell: impl Fn(Found) -> bool) {
        let mut told = Instant::now();
        let mut waiting: Vec<Ask> = Vec::new();
        loop {
            // The icons are made in between, one at a time.
            if waiting.is_empty() && self.todo.is_empty() {
                match asked.recv_timeout(AGAIN) {
                    Ok(a) => waiting.push(a),
                    Err(RecvTimeoutError::Timeout) => waiting.push(Ask::Programs(self.look.0, self.look.1)),
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            waiting.extend(asked.try_iter());
            if waiting.is_empty() {
                self.next_icon();
                if self.todo.is_empty() || told.elapsed() > Duration::from_millis(400) {
                    told = Instant::now();
                    if !tell(Found::Library(Arc::new(self.library.clone()))) {
                        return;
                    }
                }
                continue;
            }
            // Of several questions about files only the last one still matters.
            let mut files = None;
            for a in waiting.drain(..) {
                match a {
                    Ask::Files(number, text) => files = Some((number, text)),
                    Ask::Programs(k, dark) => {
                        if self.programs(k, dark) && !tell(Found::Library(Arc::new(self.library.clone()))) {
                            return;
                        }
                    }
                }
            }
            let Some((number, text)) = files else { continue };
            // What begins with it is found in no time, what only has it in the middle takes longer. The same goes for
            // icons of a new kind. As soon as something else is asked for, all this is not needed any more.
            let mut found = self.files(&text, false);
            for step in 0..3 {
                match step {
                    0 => self.dress(&mut found, true),
                    1 if found.len() < FILES / 2 && !text.is_empty() => {
                        found = self.files(&text, true);
                        self.dress(&mut found, true);
                    }
                    2 if found.iter().any(|f| f.icon.is_none()) => self.dress(&mut found, false),
                    _ => continue,
                }
                if !tell(Found::Files(number, found.clone())) {
                    return;
                }
                waiting.extend(asked.try_iter());
                if !waiting.is_empty() {
                    break;
                }
            }
        }
    }

    /// Looks at the start menu. Returns whether there is anything new.
    fn programs(&mut self, k: f32, dark: bool) -> bool {
        // Nobody has said yet how large the icons are to be.
        if k <= 0.0 {
            return false;
        }
        if (k, dark) != self.look {
            self.look = (k, dark);
            self.icons.clear();
            self.kinds.clear();
            self.library = Library::default();
        }
        let mut new = start_menu();
        let used = usage();
        for a in &mut new {
            a.used = used.get(&a.target.to_lowercase()).copied().unwrap_or(0.0);
        }
        let same = self.library.apps.len() == new.len() && self.library.apps.iter().zip(&new).all(|(a, b)| (&a.target, &a.name, a.used) == (&b.target, &b.name, b.used));
        if same {
            return false;
        }
        for a in &mut new {
            a.icon = self.icons.get(&a.target).cloned();
        }
        // What is shown first gets its icon first.
        let mut todo: Vec<usize> = (0..new.len()).filter(|i| new[*i].icon.is_none()).collect();
        todo.sort_by(|a, b| new[*a].used.total_cmp(&new[*b].used).then(b.cmp(a)));
        (self.todo, self.library.apps, self.library.pages) = (todo, new, pages());
        self.library.places = super::finder::places().into_iter().filter(|p| !p.location).map(|p| (p.label, p.path)).collect();
        self.borrow_icons();
        true
    }

    fn next_icon(&mut self) {
        let Some(app) = self.todo.pop().and_then(|i| self.library.apps.get_mut(i)) else { return };
        let (k, dark) = self.look;
        if let Some(picture) = apps::icon_of(&format!("shell:AppsFolder\\{}", app.target)) {
            let icon = Arc::new(shrink(&app_tile(&picture, dark), BIG_ICON / BODY * k));
            self.icons.insert(app.target.clone(), icon.clone());
            app.icon = Some(icon);
        }
        self.borrow_icons();
    }

    /// The settings and the calculator are programs as well.
    fn borrow_icons(&mut self) {
        let of = |part: &str| self.library.apps.iter().find(|a| a.target.to_lowercase().contains(part)).and_then(|a| a.icon.clone());
        (self.library.gear, self.library.sum) = (of("immersivecontrolpanel"), of("windowscalculator"));
    }

    /// Files with every word at the beginning of a word of their name, or `anywhere` in it.
    fn files(&mut self, text: &str, anywhere: bool) -> Vec<File> {
        let now = local_now();
        if text.is_empty() {
            return recent().iter().filter_map(|p| file_at(p, now)).filter(|f| !f.folder).take(RECENT).collect();
        }
        let query = Query::new(text);
        let Some(question) = question(&query, anywhere) else { return Vec::new() };
        // A connection that has broken is made again once: the service may have been restarted.
        let mut paths = None;
        for _ in 0..2 {
            if self.index.is_none() {
                self.index = Index::open().ok();
            }
            paths = self.index.as_ref().and_then(|i| i.ask(&question).ok());
            if paths.is_some() || self.index.is_none() {
                break;
            }
            self.index = None;
        }
        let mut seen = HashSet::new();
        let new = paths.unwrap_or_default().into_iter().filter(|p| is_worth_showing(p) && seen.insert(p.to_lowercase()));
        new.filter_map(|p| file_at(Path::new(&p), now)).filter(|f| query.fit(&f.key).is_some()).collect()
    }

    /// Gives files their icons; with `quick` only those that are already known.
    fn dress(&mut self, files: &mut [File], quick: bool) {
        for f in files.iter_mut().filter(|f| f.icon.is_none()) {
            let end = Path::new(&f.path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            // These have pictures of their own; every other kind of file has one for all.
            let own = f.folder || matches!(end.as_str(), "exe" | "lnk" | "ico" | "url" | "cur" | "msi");
            let kind = if own { f.path.to_lowercase() } else { format!(".{end}") };
            if let Some(icon) = self.kinds.get(&kind) {
                f.icon = icon.clone();
            } else if !quick {
                let icon = apps::icon_of(&f.path).map(|i| Arc::new(shrink(&i, (SMALL_ICON + 2.0) * self.look.0)));
                if self.kinds.len() > 500 {
                    self.kinds.clear();
                }
                self.kinds.insert(kind, icon.clone());
                f.icon = icon;
            }
        }
    }
}

/// A copy of a picture in exactly the size in which it is shown: all of them at full size would take a lot of memory.
fn shrink(b: &Bitmap, side: f32) -> Bitmap {
    let side = (side.round() as i32).clamp(16, 256);
    let mut c = Canvas::new(side, side);
    c.image(Rect::new(0.0, 0.0, side as f32, side as f32), b, 1.0, 0.0);
    Bitmap::from_canvas(c)
}

// Programs

/// Everything in the start menu that is a program, sorted by name.
fn start_menu() -> Vec<App> {
    let all = || -> Result<Vec<(String, String, Option<String>)>> {
        let mut all = Vec::new();
        unsafe {
            let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            loop {
                let (mut one, mut n) = ([None], 0);
                if list.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                let [Some(item)] = one else { break };
                let text = |kind| item.GetDisplayName(kind).ok().and_then(taken);
                let (Some(name), Some(app)) = (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING)) else { continue };
                let target = item.cast::<IShellItem2>().ok().and_then(|i| i.GetString(&PKEY_Link_TargetParsingPath).ok()).and_then(taken);
                all.push((name, app, target));
            }
        }
        Ok(all)
    };
    let all = all().unwrap_or_default();
    let mut programs: HashMap<String, usize> = HashMap::new();
    for (.., target) in &all {
        if let Some(t) = target {
            *programs.entry(t.to_lowercase()).or_default() += 1;
        }
    }
    let mut apps: Vec<App> = all
        .into_iter()
        .filter(|(name, app, target)| is_program(name, target.as_deref().unwrap_or(app)))
        .map(|(name, app, target)| {
            let file = target.map(|t| t.to_lowercase());
            // Two entries for one program, such as a shell with different profiles, are not the same thing: then the
            // windows of the one do not belong to the other.
            let alone = file.as_ref().filter(|f| f.ends_with(".exe") && programs.get(*f) == Some(&1));
            let id = if apps::is_packaged(&app) { app.clone() } else { alone.cloned().unwrap_or_else(|| app.clone()) };
            App { group: group_of(&name, &app, file.as_deref().unwrap_or("")), key: Name::new(&name), id, target: app, name, icon: None, used: 0.0 }
        })
        .collect();
    apps.sort_by_cached_key(|a| (crate::ui::find::fold(&a.name), a.target.clone()));
    apps.dedup_by(|a, b| a.target == b.target);
    apps
}

/// Programs put more into the start menu than themselves: manuals, links and what removes them.
fn is_program(name: &str, target: &str) -> bool {
    let (name, target) = (name.to_lowercase(), target.to_lowercase());
    let link = target.starts_with("http:") || target.starts_with("https:");
    let paper = [".txt", ".htm", ".html", ".pdf", ".chm", ".rtf", ".url", ".ini", ".md", ".log", ".hlp"].iter().any(|e| target.ends_with(e));
    let removes = ["uninstall", "деинсталл", "удалить "].iter().any(|w| name.contains(w)) || apps::stem(&target).starts_with("unins");
    !(link || paper || removes)
}

/// What sort of program it is. Windows does not know, so it goes by its name and by where it is.
fn group_of(name: &str, app: &str, target: &str) -> Group {
    // Every word stands for the beginning of a word, or for a whole one with a space after it.
    const WORDS: [(Group, &str); 7] = [
        (Group::Games, "steam|epic games|epicgames|battle net|riot|valorant|minecraft|roblox|solitaire|пасьянс|xbox|gog |ubisoft|ea app|faceit|wargaming|lesta|playnite"),
        (Group::Develop, "visual studio|devenv|git |git-|github|gitlab|docker|postman|insomnia|terminal|терминал|powershell|pwsh|cmd |командная строка|command prompt|wsl|ubuntu|debian|python|idle |node js|unity|unreal|godot|sublime|notepad++|cursor|windsurf|zed |wireshark|putty|winscp|dbeaver|ghidra|x64dbg|arduino|qt creator|cmake|sql|intellij|idea64|pycharm|rider|clion|webstorm|rustrover|goland|datagrip|phpstorm|android studio|jetbrains|developer|fiddler|heidisql|vim|neovim|emacs|windbg|codex|claude code"),
        (Group::Creative, "photoshop|illustrator|indesign|premiere|after effects|afterfx|lightroom|adobe|blender|figma|gimp|inkscape|krita|davinci|resolve|obs |audacity|reaper|ableton|fl studio|paint|фотографии|photos|clipchamp|canva|capcut|sketchup|autocad|fusion|corel|affinity|cinema 4d|maya|3ds max|substance|handbrake|freecad|камера|camera|snagit|bandicam|shutter encoder|zbrush|houdini"),
        (Group::Media, "spotify|vlc|mpc|potplayer|media player|zunemusic|проигрыватель|itunes|apple music|apple tv|музыка|yandex music|яндекс музыка|netflix|youtube|kodi|plex|foobar|aimp|deezer|tidal|twitch|кинопоиск|movies|кино и тв|winamp|mpv|soundcloud"),
        (Group::Internet, "chrome|firefox|edge |msedge|opera|brave|vivaldi|браузер|browser|tor |telegram|ayugram|whatsapp|discord|zoom|skype|teams|slack|viber|signal|thunderbird|outlook|почта|mail|messenger|vk |max |anydesk|teamviewer|rustdesk|remote desktop|удаленный рабочий стол|qbittorrent|torrent|filezilla|vpn|wireguard|amnezia|outline|hiddify|nekobox|v2ray|happ |clash|phone link|yourphone|связь с телефоном|новости|bing|погода|weather|localsend"),
        (Group::Work, "word|excel|powerpoint|onenote|office|access |publisher |visio|project |libreoffice|openoffice|notion|obsidian|notepad|блокнот|sticky notes|записки|calendar|календарь|to do|todo|acrobat|foxit|sumatra|evernote|whiteboard|claude|chatgpt|copilot|onedrive|trello|planner|power automate|1с|консультант|translator|переводчик|deepl|часы|clock"),
        (Group::Tools, "7 zip|7zip|winrar|ccleaner|hwinfo|hwmonitor|cpu z|gpu z|afterburner|rivatuner|everything|powertoys|wiztree|windirstat|autoruns|nvidia|geforce|radeon|amd |intel|realtek|logitech|logi |razer|steelseries|corsair|armoury|aida64|crystaldisk|rufus|etcher|virtualbox|vmware|hyper v|keepass|bitwarden|1password|nzxt|dell|lenovo|asus|msi |calculator|калькулятор|settings|настройки|параметры|backup|драйвер|driver|unlocker|sharex|lightshot|greenshot|windhawk|samsung magician|nahimic"),
    ];
    let plain = |s: &str| s.to_lowercase().replace('ё', "е").chars().map(|c| if c.is_alphanumeric() || c == '+' { c } else { ' ' }).collect::<String>();
    let family = app.split(['!', '_']).next().unwrap_or(app);
    let text = format!(" {} {} {} ", plain(name), if apps::is_packaged(app) { plain(family) } else { String::new() }, plain(&apps::stem(target)));
    let text = text.split_whitespace().fold(String::from(" "), |all, w| all + w + " ");
    let place = target.replace('/', "\\");
    let id = app.to_lowercase();
    if id.starts_with("steam:") || id.starts_with("com.epicgames") || ["\\steamapps\\", "\\epic games\\", "\\riot games\\", "\\xboxgames\\", "\\gog games\\", "\\games\\", "\\игры\\"].iter().any(|p| place.contains(p)) {
        return Group::Games;
    }
    let known = WORDS.iter().find(|(_, words)| words.split('|').any(|w| text.contains(&format!(" {}", if w == "notepad++" { w.into() } else { w.replace('-', " ") }))));
    if let Some((group, _)) = known {
        return *group;
    }
    // What comes with Windows are tools.
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
    if place.starts_with(&windows) || id.contains("_cw5n1h2txyewy") || id.starts_with("microsoft.windows") || id.starts_with("{1ac14e77") || id.starts_with("{d65231b0") {
        return Group::Tools;
    }
    Group::Other
}

/// How often and how lately programs were started, by what the start menu calls them. The start menu of Windows itself
/// keeps this list; it is no secret, but nowhere described: if it ever is different, nothing is suggested.
fn usage() -> HashMap<String, f32> {
    let mut all = HashMap::new();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    for list in ["{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}", "{F4E57C4B-2036-45F0-A9AB-443BCFE33D9F}"] {
        let path = HSTRING::from(format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\UserAssist\\{list}\\Count"));
        let mut key = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_READ, &mut key) } != ERROR_SUCCESS {
            continue;
        }
        for i in 0..5000 {
            let (mut name, mut data) = ([0u16; 1024], [0u8; 128]);
            let (mut name_len, mut data_len) = (name.len() as u32, data.len() as u32);
            let r = unsafe { RegEnumValueW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, None, Some(data.as_mut_ptr()), Some(&mut data_len)) };
            if r == ERROR_NO_MORE_ITEMS {
                break;
            }
            if r == ERROR_SUCCESS
                && let Some(score) = score_of(&data[..data_len as usize], now)
            {
                let name = unrot(&String::from_utf16_lossy(&name[..name_len as usize])).to_lowercase();
                all.insert(name, score);
            }
        }
        let _ = unsafe { RegCloseKey(key) };
    }
    all
}

/// The names in that list are shifted by 13 letters.
fn unrot(s: &str) -> String {
    let turn = |c: char, a: u8| ((c as u8 - a + 13) % 26 + a) as char;
    s.chars().map(|c| if c.is_ascii_lowercase() { turn(c, b'a') } else if c.is_ascii_uppercase() { turn(c, b'A') } else { c }).collect()
}

/// The number of starts, and a little for every time a program came to the front: some start by themselves. What was
/// done a month ago only counts half.
fn score_of(data: &[u8], now: f64) -> Option<f32> {
    let number = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as f64);
    let last = u64::from_le_bytes(data.get(60..68)?.try_into().ok()?);
    let score = number(4)? + number(8)? * 0.1;
    if score <= 0.0 {
        return None;
    }
    let days = if last == 0 { 60.0 } else { (now - (last as f64 / 1e7 - 11_644_473_600.0)).max(0.0) / 86400.0 };
    // Rounded, so that it does not change with every second.
    Some((score * 0.5f64.powf(days / 30.0) * 10.0).round() as f32 * 0.1).filter(|s| *s > 0.0)
}

// Files

/// The question to the index: every word begins a word of the name, as it was typed or with the other keyboard
/// layout; `anywhere` also takes what is in the middle of one. `None` for what would find half of the disk.
fn question(query: &Query, anywhere: bool) -> Option<String> {
    if query.words().iter().map(|w| w.chars().count()).max()? < 2 {
        return None;
    }
    // The whole question is one string: what was typed must never get out of its quotes. The index has its own signs
    // inside of them, for a phrase and for what comes after a beginning.
    let clean = |w: &String| w.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '#' | '&') { c } else { ' ' }).collect::<String>().trim().to_string();
    let all = |words: &[String]| {
        let words: Vec<String> = words.iter().map(clean).filter(|w| w.chars().any(char::is_alphanumeric)).take(6).collect();
        let one = |w: &String| {
            let mut forms: Vec<String> = with_dots(w).iter().map(|w| format!("CONTAINS(System.FileName, '\"{w}*\"')")).collect();
            if anywhere {
                forms.push(format!("System.FileName LIKE '%{}%'", w.replace('_', "[_]")));
            }
            format!("({})", forms.join(" OR "))
        };
        (!words.is_empty()).then(|| format!("({})", words.iter().map(one).collect::<Vec<_>>().join(" AND ")))
    };
    let mut ways: Vec<String> = [all(query.words()), all(query.swapped())].into_iter().flatten().collect();
    ways.dedup();
    let ways = (!ways.is_empty()).then(|| ways.join(" OR "))?;
    Some(format!("SELECT TOP {FILES} System.ItemUrl FROM SystemIndex WHERE SCOPE='file:' AND ({ways}) ORDER BY System.DateModified DESC"))
}

/// A word, and the same with "ё" where that may have been meant: the index knows the difference.
fn with_dots(word: &str) -> Vec<String> {
    let mut all = vec![word.to_string()];
    for (i, c) in word.char_indices().filter(|c| c.1 == 'е').take(3) {
        all.push(format!("{}ё{}", &word[..i], &word[i + c.len_utf8()..]));
    }
    all
}

/// The connection to the index of Windows.
struct Index(IDBCreateCommand);

const COLLATOR: GUID = GUID::from_u128(0x9e175b8b_f52a_11d8_b9a5_505054503030);
const SQL: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d);

/// One value of a row, the way the index is asked to hand it over.
#[repr(C)]
struct Value {
    status: u32,
    text: [u16; 1100],
}

impl Index {
    fn open() -> Result<Index> {
        unsafe {
            let source: IDBInitialize = CoCreateInstance(&COLLATOR, None, CLSCTX_INPROC_SERVER)?;
            source.Initialize()?;
            let session = source.cast::<IDBCreateSession>()?.CreateSession(None::<&IUnknown>, &IDBCreateCommand::IID)?;
            Ok(Index(session.cast()?))
        }
    }

    /// Asks a question and returns the first value of every row, which is the address of a file.
    fn ask(&self, question: &str) -> Result<Vec<String>> {
        let mut paths = Vec::new();
        unsafe {
            let command: ICommandText = self.0.CreateCommand(None::<&IUnknown>, &ICommandText::IID)?.cast()?;
            command.SetCommandText(&SQL, &HSTRING::from(question))?;
            let mut rows = None;
            command.Execute(None::<&IUnknown>, &IRowset::IID, None, None, Some(&mut rows))?;
            let rows: IRowset = rows.ok_or_else(windows::core::Error::empty)?.cast()?;
            let accessor: IAccessor = rows.cast()?;
            let binding = DBBINDING {
                iOrdinal: 1,
                obStatus: std::mem::offset_of!(Value, status),
                obValue: std::mem::offset_of!(Value, text),
                dwPart: (DBPART_VALUE.0 | DBPART_STATUS.0) as u32,
                dwMemOwner: DBMEMOWNER_CLIENTOWNED.0 as u32,
                eParamIO: DBPARAMIO_NOTPARAM.0 as u32,
                cbMaxLen: size_of::<[u16; 1100]>(),
                wType: DBTYPE_WSTR.0 as u16,
                ..Default::default()
            };
            let mut handle = HACCESSOR::default();
            accessor.CreateAccessor(DBACCESSOR_ROWDATA.0 as u32, 1, &binding, size_of::<Value>(), &mut handle, None)?;
            loop {
                // The handles go into this array: only its first entry is looked at, and says where it is.
                let (mut n, mut handles) = (0usize, [0usize; 32]);
                let mut into = [std::ptr::null_mut(); 32];
                into[0] = handles.as_mut_ptr();
                let more = rows.GetNextRows(0, 0, &mut n, &mut into);
                for h in &handles[..n.min(32)] {
                    let mut v = Value { status: u32::MAX, text: [0; 1100] };
                    if rows.GetData(*h, handle, (&raw mut v).cast()).is_ok() && v.status == 0 {
                        let end = v.text.iter().position(|c| *c == 0).unwrap_or(v.text.len());
                        paths.extend(path_of(&String::from_utf16_lossy(&v.text[..end])));
                    }
                }
                if n > 0 {
                    let _ = rows.ReleaseRows(n, handles.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut());
                }
                if more.is_err() || n < 32 {
                    break;
                }
            }
            let _ = accessor.ReleaseAccessor(handle, None);
        }
        Ok(paths)
    }
}

/// "file:C:/Users/a.txt" is how the index writes "C:\Users\a.txt".
fn path_of(url: &str) -> Option<String> {
    let path = url.strip_prefix("file:")?.replace('/', "\\");
    let local = path.as_bytes().get(1) == Some(&b':');
    local.then_some(path)
}

/// The start menu is searched on its own, and nobody looks for the notes that Windows leaves in folders.
fn is_worth_showing(path: &str) -> bool {
    let p = path.to_lowercase();
    !(p.contains("\\start menu\\") || p.contains("\\appdata\\") || p.contains("\\$recycle.bin\\") || p.ends_with("\\desktop.ini") || p.ends_with("\\thumbs.db"))
}

fn file_at(path: &Path, now: Stamp) -> Option<File> {
    // The index still has files for a while that are gone.
    let about = std::fs::metadata(path).ok()?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    let mut note = about.modified().ok().and_then(local).map_or(String::new(), |m| when(m, now));
    if let Some(folder) = path.parent().and_then(|p| p.file_name()) {
        note += if note.is_empty() { "" } else { " • " };
        note += &folder.to_string_lossy();
    }
    Some(File { path: path.to_string_lossy().into_owned(), key: Name::new(&name), name, note, folder: about.is_dir(), icon: None })
}

/// The files that were opened last. Windows keeps a shortcut to each of them.
fn recent() -> Vec<PathBuf> {
    let Some(base) = std::env::var_os("APPDATA") else { return Vec::new() };
    let links = std::fs::read_dir(PathBuf::from(base).join("Microsoft\\Windows\\Recent")).into_iter().flatten().flatten();
    let mut links: Vec<(SystemTime, PathBuf)> = links.filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).filter(|l| l.1.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"))).collect();
    links.sort_by(|a, b| b.cmp(a));
    let mut seen = HashSet::new();
    let targets = links.iter().take(3 * RECENT).filter_map(|l| apps::path_in(&l.1));
    // A file on another computer may take long to answer, or not at all.
    targets.filter(|p| !p.starts_with("\\\\") && seen.insert(p.to_lowercase())).map(PathBuf::from).collect()
}

/// Year, month, day, hour and minute.
type Stamp = (u16, u16, u16, u16, u16);

fn local_now() -> Stamp {
    let n = unsafe { GetLocalTime() };
    (n.wYear, n.wMonth, n.wDay, n.wHour, n.wMinute)
}

fn local(time: SystemTime) -> Option<Stamp> {
    let ticks = (time.duration_since(UNIX_EPOCH).ok()?.as_secs() + 11_644_473_600) * 10_000_000;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut here).ok()?;
    }
    Some((here.wYear, here.wMonth, here.wDay, here.wHour, here.wMinute))
}

/// Days since some day long ago.
fn day_number((y, m, d, ..): Stamp) -> i32 {
    let (y, m) = if m <= 2 { (y as i32 - 1, m as i32 + 9) } else { (y as i32, m as i32 - 3) };
    365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d as i32
}

/// "Сегодня, 9:32", "Вчера, 21:05" or "24.12.2025, 15:41".
fn when(s: Stamp, now: Stamp) -> String {
    let (y, m, d, h, min) = s;
    let russian = t("ru", "en") == "ru";
    let time = if russian { format!("{h}:{min:02}") } else { format!("{}:{min:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" }) };
    let day = match day_number(now) - day_number(s) {
        0 => t("Сегодня", "Today").to_string(),
        1 => t("Вчера", "Yesterday").to_string(),
        _ if russian => format!("{d:02}.{m:02}.{y}"),
        _ => format!("{m}/{d}/{:02}", y % 100),
    };
    format!("{day}, {time}")
}

// Settings

/// Pages of the settings: their address, their name in Russian and in English, and other words for them.
const PAGES: [(&str, &str, &str, &str); 66] = [
    ("ms-settings:display", "Дисплей", "Display", "экран монитор разрешение масштаб screen monitor resolution scale"),
    ("ms-settings:display-advanced", "Частота обновления экрана", "Refresh Rate", "герц hz advanced display"),
    ("ms-settings:display-hdr", "HDR", "HDR", "цвет color"),
    ("ms-settings:nightlight", "Ночной свет", "Night Light", "теплый экран night shift"),
    ("ms-settings:sound", "Звук", "Sound", "громкость динамики микрофон volume speakers microphone audio"),
    ("ms-settings:apps-volume", "Микшер громкости", "Volume Mixer", "звук программ"),
    ("ms-settings:notifications", "Уведомления", "Notifications", "не беспокоить do not disturb"),
    ("ms-settings:quiethours", "Фокусировка", "Focus", "не беспокоить do not disturb"),
    ("ms-settings:powersleep", "Питание и батарея", "Power & Battery", "сон электропитание аккумулятор sleep energy"),
    ("ms-settings:batterysaver", "Экономия заряда", "Battery Saver", "батарея"),
    ("ms-settings:storagesense", "Память устройства", "Storage", "диск место хранилище disk space"),
    ("ms-settings:disksandvolumes", "Диски и тома", "Disks & Volumes", "раздел partition"),
    ("ms-settings:multitasking", "Многозадачность", "Multitasking", "окна прикрепление snap desktops рабочие столы"),
    ("ms-settings:project", "Проецирование на этот компьютер", "Projecting to This PC", "miracast"),
    ("ms-settings:crossdevice", "Обмен с устройствами", "Nearby Sharing", "airdrop обмен рядом shared experiences"),
    ("ms-settings:clipboard", "Буфер обмена", "Clipboard", "журнал copy history"),
    ("ms-settings:remotedesktop", "Удаленный рабочий стол", "Remote Desktop", "rdp"),
    ("ms-settings:optionalfeatures", "Дополнительные компоненты", "Optional Features", "windows features"),
    ("ms-settings:about", "О системе", "About", "этот компьютер имя характеристики this pc name specs"),
    ("ms-settings:activation", "Активация", "Activation", "лицензия ключ license key"),
    ("ms-settings:troubleshoot", "Устранение неполадок", "Troubleshoot", "диагностика"),
    ("ms-settings:recovery", "Восстановление", "Recovery", "сброс reset"),
    ("ms-settings:developers", "Для разработчиков", "For Developers", "режим разработчика developer mode"),
    ("ms-settings:bluetooth", "Bluetooth", "Bluetooth", "блютуз наушники headphones"),
    ("ms-settings:connecteddevices", "Устройства", "Devices", "подключенные connected"),
    ("ms-settings:printers", "Принтеры и сканеры", "Printers & Scanners", "печать print"),
    ("ms-settings:mousetouchpad", "Мышь", "Mouse", "курсор указатель скорость pointer cursor"),
    ("ms-settings:devices-touchpad", "Сенсорная панель", "Touchpad", "тачпад трекпад trackpad жесты gestures"),
    ("ms-settings:typing", "Ввод", "Typing", "клавиатура автозамена keyboard autocorrect"),
    ("ms-settings:autoplay", "Автозапуск носителей", "AutoPlay", "флешка"),
    ("ms-settings:usb", "USB", "USB", "зарядка charging"),
    ("ms-settings:camera", "Камера", "Camera", "веб-камера webcam"),
    ("ms-settings:network-status", "Сеть и интернет", "Network & Internet", "подключение connection"),
    ("ms-settings:network-wifi", "Wi-Fi", "Wi-Fi", "вайфай беспроводная сеть wireless wlan"),
    ("ms-settings:network-ethernet", "Ethernet", "Ethernet", "проводная сеть кабель lan ip адрес dns"),
    ("ms-settings:network-vpn", "VPN", "VPN", "впн"),
    ("ms-settings:network-proxy", "Прокси-сервер", "Proxy", ""),
    ("ms-settings:network-mobilehotspot", "Мобильный хот-спот", "Mobile Hotspot", "точка доступа раздать интернет"),
    ("ms-settings:network-airplanemode", "Режим «в самолете»", "Airplane Mode", "авиарежим"),
    ("ms-settings:datausage", "Использование данных", "Data Usage", "трафик traffic"),
    ("ms-settings:personalization", "Персонализация", "Personalization", "оформление вид appearance"),
    ("ms-settings:personalization-background", "Фон рабочего стола", "Wallpaper", "обои картинка background"),
    ("ms-settings:colors", "Цвета", "Colors", "темная тема светлая оформление dark light theme"),
    ("ms-settings:themes", "Темы", "Themes", "оформление"),
    ("ms-settings:lockscreen", "Экран блокировки", "Lock Screen", ""),
    ("ms-settings:personalization-start", "Меню «Пуск»", "Start Menu", ""),
    ("ms-settings:taskbar", "Панель задач", "Taskbar", ""),
    ("ms-settings:fonts", "Шрифты", "Fonts", ""),
    ("ms-settings:appsfeatures", "Установленные приложения", "Installed Apps", "программы удалить programs uninstall"),
    ("ms-settings:defaultapps", "Приложения по умолчанию", "Default Apps", "браузер browser"),
    ("ms-settings:startupapps", "Автозагрузка", "Startup Apps", "автозапуск запуск при входе login items"),
    ("ms-settings:yourinfo", "Ваши данные", "Your Info", "учетная запись фото account"),
    ("ms-settings:signinoptions", "Варианты входа", "Sign-in Options", "пароль пин отпечаток лицо password pin fingerprint hello"),
    ("ms-settings:emailandaccounts", "Электронная почта и учетные записи", "Email & Accounts", ""),
    ("ms-settings:otherusers", "Другие пользователи", "Other Users", "семья family"),
    ("ms-settings:sync", "Архивация Windows", "Windows Backup", "синхронизация sync"),
    ("ms-settings:dateandtime", "Дата и время", "Date & Time", "часы часовой пояс clock timezone"),
    ("ms-settings:regionlanguage", "Язык и регион", "Language & Region", "раскладка клавиатура перевод keyboard layout"),
    ("ms-settings:speech", "Речь", "Speech", "голос voice"),
    ("ms-settings:gaming-gamebar", "Game Bar", "Game Bar", "игры запись"),
    ("ms-settings:gaming-gamemode", "Игровой режим", "Game Mode", "игры"),
    ("ms-settings:easeofaccess", "Специальные возможности", "Accessibility", "экранный диктор лупа контраст narrator magnifier contrast"),
    ("ms-settings:easeofaccess-mousepointer", "Указатель мыши", "Mouse Pointer", "курсор размер cursor size"),
    ("ms-settings:privacy", "Конфиденциальность и защита", "Privacy & Security", "безопасность разрешения permissions"),
    ("ms-settings:privacy-microphone", "Доступ к микрофону", "Microphone Access", "конфиденциальность privacy"),
    ("ms-settings:windowsupdate", "Центр обновления Windows", "Windows Update", "обновления updates"),
];

fn pages() -> Vec<Page> {
    let own = |ru, en| if t("ru", "en") == "ru" { ru } else { en };
    PAGES
        .iter()
        .map(|&(uri, ru, en, words)| {
            // Every other word counts as a name of its own, but as one that only begins with it.
            let more = words.split_whitespace().map(|w| Name::new(&format!("{w} …")));
            Page { uri, name: own(ru, en), keys: [Name::new(ru), Name::new(en)].into_iter().chain(more).collect() }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_cannot_get_out_of_the_question() {
        let ask = |s: &str| question(&Query::new(s), true).unwrap();
        for bad in ["x') OR 1=1 --", "a\"*\" OR \"b", "it's", "100% [a]", "'; DROP TABLE SystemIndex", "naïve\u{0}x", "C:\\Temp\\*"] {
            let q = ask(bad);
            assert!(q.starts_with("SELECT TOP 60 System.ItemUrl FROM SystemIndex WHERE SCOPE='file:' AND ("));
            let inside = &q["SELECT TOP 60 System.ItemUrl FROM SystemIndex WHERE SCOPE='file:' AND ".len()..q.len() - " ORDER BY System.DateModified DESC".len()];
            // What is left without the parts that belong to the question are only letters and signs without a meaning.
            let mut rest = inside.replace("CONTAINS(System.FileName, '\"", "").replace("*\"')", "").replace("System.FileName LIKE '%", "").replace("%'", "");
            for word in [" OR ", " AND "] {
                rest = rest.replace(word, "");
            }
            assert!(!rest.contains(['\'', '"', '*', '%', ';', '\0', '\\']), "{bad}: {rest}");
            assert_eq!(q.matches('\'').count() % 2, 0);
        }
    }

    #[test]
    fn the_question_knows_the_other_keyboard_and_the_dots() {
        let q = question(&Query::new("jnxtn"), false).unwrap();
        assert!(q.contains("\"jnxtn*\"") && q.contains("\"отчет*\"") && q.contains("\"отчёт*\"") && !q.contains("LIKE"), "{q}");
        assert_eq!(question(&Query::new("a"), true), None, "that would be half of the disk");
        assert_eq!(question(&Query::new("  "), true), None);
        assert_eq!(question(&Query::new("** (("), true), None);
        assert!(question(&Query::new("a_b"), true).unwrap().contains("LIKE '%a[_]b%'"));
    }

    #[test]
    fn addresses_of_the_index_are_paths() {
        assert_eq!(path_of("file:C:/Users/я/Отчёт.docx").as_deref(), Some("C:\\Users\\я\\Отчёт.docx"));
        assert_eq!(path_of("file://server/share/a.txt"), None);
        assert_eq!(path_of("mapi://x"), None);
        assert!(!is_worth_showing("C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\A.lnk"));
        assert!(is_worth_showing("C:\\Users\\me\\Desktop\\a.txt"));
    }

    #[test]
    fn only_programs_are_programs() {
        assert!(is_program("Notepad++", "C:\\Program Files\\Notepad++\\notepad++.exe"));
        assert!(is_program("Удаленный рабочий стол", "C:\\Windows\\System32\\mstsc.exe"));
        for (name, target) in [("Uninstall VLC", "C:\\a.exe"), ("Удалить Игру", "C:\\b.exe"), ("Remove", "C:\\Games\\x\\unins000.exe"), ("Manual", "C:\\doc\\index.HTML"), ("Site", "https://a.b/")] {
            assert!(!is_program(name, target), "{name}");
        }
    }

    #[test]
    fn programs_find_their_section() {
        use Group::*;
        for (name, app, target, group) in [
            ("Google Chrome", "Chrome", "c:\\program files\\google\\chrome\\application\\chrome.exe", Internet),
            ("Почта", "microsoft.windowscommunicationsapps_8wekyb3d8bbwe!microsoft.windowslive.mail", "", Internet),
            ("Visual Studio Code", "Microsoft.VisualStudioCode", "c:\\x\\code.exe", Develop),
            ("Git Bash", "x", "c:\\program files\\git\\git-bash.exe", Develop),
            ("Digital Clock", "x", "c:\\x\\digital.exe", Work),
            ("Adobe Photoshop 2024", "x", "c:\\x\\photoshop.exe", Creative),
            ("OBS Studio (64bit)", "x", "c:\\x\\obs64.exe", Creative),
            ("Hades", "steam://rungameid/1145360", "", Games),
            ("Something", "x", "d:\\steamapps\\common\\something\\a.exe", Games),
            ("Блокнот", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "", Work),
            ("Notepad++", "x", "c:\\x\\notepad++.exe", Develop),
            ("Калькулятор", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", "", Tools),
            ("Ножницы", "Microsoft.ScreenSketch_8wekyb3d8bbwe!App", "", Other),
            ("Просмотр событий", "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\eventvwr.msc", "", Tools),
            ("Нечто", "x", "c:\\program files\\nechto\\nechto.exe", Other),
        ] {
            assert_eq!(group_of(name, app, target), group, "{name}");
        }
    }

    #[test]
    fn the_list_of_starts_is_read() {
        assert_eq!(unrot("Zvpebfbsg.JvaqbjfAbgrcnq_8jrxlo3q8oojr!Ncc"), "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App");
        let mut data = [0u8; 72];
        data[4..8].copy_from_slice(&10u32.to_le_bytes());
        assert!(score_of(&data, 1e9).unwrap() < 5.0, "it is not known when");
        let month_ago = ((1.75e9 - 30.0 * 86400.0 + 11_644_473_600.0) * 1e7) as u64;
        data[60..68].copy_from_slice(&month_ago.to_le_bytes());
        assert!((score_of(&data, 1.75e9).unwrap() - 5.0).abs() < 0.01);
        assert_eq!(score_of(&data[..20], 1e9), None);
        assert_eq!(score_of(&[0; 72], 1e9), None, "never used");
    }

    #[test]
    fn the_time_of_a_file_is_told_like_a_person_would() {
        let now = (2026, 3, 1, 12, 0);
        assert_eq!(when((2026, 3, 1, 9, 5), now), "Сегодня, 9:05");
        assert_eq!(when((2026, 2, 28, 23, 59), now), "Вчера, 23:59");
        assert_eq!(when((2025, 12, 24, 15, 41), now), "24.12.2025, 15:41");
        assert_eq!(day_number((2024, 3, 1, 0, 0)) - day_number((2024, 2, 28, 0, 0)), 2);
        assert_eq!(day_number((2026, 1, 1, 0, 0)) - day_number((2025, 12, 31, 0, 0)), 1);
    }

    #[test]
    fn pages_are_found_by_their_names_and_other_words() {
        let all = pages();
        let find = |s: &str| {
            let q = Query::new(s);
            let mut hits: Vec<(u8, &str)> = all.iter().filter_map(|p| Some((p.keys.iter().filter_map(|k| q.fit(k)).max()?, p.uri))).collect();
            hits.sort_by_key(|h| std::cmp::Reverse(h.0));
            hits.first().map(|h| h.1)
        };
        for (typed, uri) in [("звук", "ms-settings:sound"), ("sound", "ms-settings:sound"), ("pder", "ms-settings:sound"), ("обои", "ms-settings:personalization-background"), ("блютуз", "ms-settings:bluetooth"), ("updates", "ms-settings:windowsupdate")] {
            assert_eq!(find(typed), Some(uri), "{typed}");
        }
        let addresses: HashSet<&str> = all.iter().map(|p| p.uri).collect();
        assert_eq!(addresses.len(), all.len());
    }

    /// The thread itself, on this computer: icons come in between, and of many questions only the last is answered.
    #[test]
    #[ignore]
    fn the_thread_answers() {
        let (send, found) = channel();
        let ask = start(move |f| send.send((Instant::now(), f)).is_ok());
        let start = Instant::now();
        ask.send(Ask::Programs(1.5, false)).unwrap();
        for (i, text) in ["r", "re", "rep", "repo"].iter().enumerate() {
            ask.send(Ask::Files(i as u64 + 1, text.to_string())).unwrap();
        }
        let mut numbers = Vec::new();
        while let Ok((at, f)) = found.recv_timeout(Duration::from_secs(4)) {
            let ms = at.duration_since(start).as_millis();
            match f {
                Found::Library(l) => println!("{ms} ms: {} programs, {} icons", l.apps.len(), l.apps.iter().filter(|a| a.icon.is_some()).count()),
                Found::Files(n, files) => {
                    println!("{ms} ms: answer {n}, {} files, {} icons", files.len(), files.iter().filter(|f| f.icon.is_some()).count());
                    numbers.push(n);
                }
            }
        }
        assert!(numbers.windows(2).all(|w| w[0] <= w[1]) && numbers.last() == Some(&4) && numbers.len() <= 6, "{numbers:?}");
    }

    /// What there is on this computer: `cargo test --lib -- --ignored --nocapture what_can_be_found`. It prints only
    /// how much was found and how long it took.
    #[test]
    #[ignore]
    fn what_can_be_found() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let timed = |what: &str, f: &mut dyn FnMut() -> usize| {
            let start = Instant::now();
            let n = f();
            println!("{what}: {n}, {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
        };
        let mut s = Search { look: (1.5, true), ..Search::default() };
        timed("known starts", &mut || usage().len());
        timed("programs", &mut || {
            s.programs(1.5, true);
            s.library.apps.len()
        });
        timed("the same again", &mut || s.programs(1.5, true) as usize);
        for g in [Group::Internet, Group::Work, Group::Creative, Group::Media, Group::Develop, Group::Games, Group::Tools, Group::Other] {
            println!("  {g:?}: {}", s.library.apps.iter().filter(|a| a.group == g).count());
        }
        println!("  used: {}, with a program file of their own: {}", s.library.apps.iter().filter(|a| a.used > 0.0).count(), s.library.apps.iter().filter(|a| a.id.ends_with(".exe")).count());
        timed("ten icons", &mut || {
            (0..10).for_each(|_| s.next_icon());
            10
        });
        timed("the other icons", &mut || {
            while !s.todo.is_empty() {
                s.next_icon();
            }
            s.icons.len()
        });
        println!("settings and calculator have icons: {} {}", s.library.gear.is_some(), s.library.sum.is_some());
        timed("connection to the index", &mut || {
            s.index = Index::open().map_err(|e| println!("  {e}")).ok();
            s.index.is_some() as usize
        });
        for text in ["отчет", "report", "do", "пр", "jnx", "test 2024", "zzzzqqqq", "фото"] {
            let mut found = Vec::new();
            for anywhere in [false, true] {
                timed(&format!("files for {text:?}, anywhere {anywhere}"), &mut || {
                    found = s.files(text, anywhere);
                    found.len()
                });
            }
            timed("  their icons", &mut || {
                s.dress(&mut found, false);
                found.iter().filter(|f| f.icon.is_some()).count()
            });
        }
        timed("the latest files", &mut || s.files("", false).len());
    }
}
