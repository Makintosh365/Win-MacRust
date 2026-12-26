//! Icons, small pictures of what is in a file, and all that the preview shows. Getting them takes Windows a while, so
//! each kind of request has one worker shared by all windows. A slow shell handler must not block scrolling.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Storage::EnhancedStorage::{PKEY_Image_Dimensions, PKEY_Media_Duration};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, IBindCtx};
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR};

use super::super::apps;
use super::reader::{SAMPLES, is_picture, stamp, today};
use crate::gfx::bitmap::{Bitmap, clip};
use crate::gfx::canvas::{Canvas, Rect, Rgba};
use crate::gfx::text::Text;
use crate::ui::finder::entry::Icon;
use crate::ui::finder::{Preview, Program, art};
use crate::ui::sign::Sign;
use crate::ui::t;

/// The window that wants to know is named with every question, as they all share these threads.
pub enum Ask {
    Icons(isize, Vec<Icon>),
    Preview(isize, PathBuf),
    /// The programs for files with an ending.
    Programs(isize, String),
}

pub enum Tell {
    Icon(isize, u64, Icon, Arc<Bitmap>),
    Preview(isize, u64, Box<Preview>),
    Programs(isize, Vec<Program>, String),
}

/// The longer side of a small picture and of a large one, in pixels. An icon is 64 points large, so this is enough up to
/// a scale of 250 %.
const SMALL: i32 = 160;
const LARGE: i32 = 1600;

/// Only the latest visible set for each window matters. Keeping it on the sending side
/// also bounds the queue if a Shell extension is slow or a drive is asleep.
type Queue<T> = VecDeque<(isize, u64, VecDeque<T>)>;

struct Work<T> {
    pending: Mutex<Option<Queue<T>>>,
    wake: Condvar,
}

impl<T> Work<T> {
    fn new() -> Arc<Self> {
        Arc::new(Self { pending: Mutex::new(Some(VecDeque::new())), wake: Condvar::new() })
    }

    /// One serial per batch, so even an in-flight reply to a reused HWND or a replaced
    /// file with the same name cannot overwrite the current picture.
    fn set(&self, window: isize, batch: impl Into<VecDeque<T>>) -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let batch = batch.into();
        let mut guard = self.pending.lock().unwrap();
        let Some(queue) = guard.as_mut() else { return serial };
        let old = queue.iter().position(|(id, ..)| *id == window);
        if batch.is_empty() {
            if let Some(i) = old {
                queue.remove(i);
            }
        } else if let Some(i) = old {
            queue[i] = (window, serial, batch);
        } else {
            queue.push_back((window, serial, batch));
            self.wake.notify_one();
        }
        serial
    }

    fn next(&self) -> Option<(isize, u64, T)> {
        let mut guard = self.pending.lock().unwrap();
        loop {
            let queue = guard.as_mut()?;
            if let Some((id, serial, mut batch)) = queue.pop_front() {
                let item = batch.pop_front().expect("nonempty batch");
                // Do one thumbnail from each window in turn.
                if !batch.is_empty() {
                    queue.push_back((id, serial, batch));
                }
                return Some((id, serial, item));
            }
            guard = self.wake.wait(guard).unwrap();
        }
    }

    fn stop(&self) {
        *self.pending.lock().unwrap() = None;
        self.wake.notify_one();
    }
}

impl<T: Send + 'static> Work<T> {
    fn run<F: FnMut(isize, u64, T) -> bool>(make: impl FnOnce() -> F + Send + 'static) -> Arc<Self> {
        let work = Self::new();
        let take = work.clone();
        std::thread::spawn(move || {
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            let mut answer = make();
            while let Some((window, serial, item)) = take.next() {
                if !answer(window, serial, item) {
                    break;
                }
            }
            drop(answer);
            if com {
                unsafe { CoUninitialize() };
            }
        });
        work
    }
}

pub struct Pictures {
    icons: Arc<Work<Icon>>,
    previews: Arc<Work<PathBuf>>,
    programs: Arc<Work<String>>,
}

impl Pictures {
    pub fn start(tell: impl Fn(Tell) -> bool + Send + Clone + 'static) -> Pictures {
        let (other, menu) = (tell.clone(), tell.clone());
        let icons = Work::<Icon>::run(move || {
            let mut text = Text::new();
            move |w, serial, icon| {
                let b = picture_for(&icon, &mut text);
                tell(Tell::Icon(w, serial, icon, Arc::new(b)))
            }
        });
        let previews = Work::run(move || move |w, serial, path: PathBuf| other(Tell::Preview(w, serial, Box::new(preview_of(&path)))));
        let programs = Work::run(move || move |w, _, ending: String| menu(Tell::Programs(w, programs_for(&ending), ending)));
        Pictures { icons, previews, programs }
    }

    pub fn ask(&self, a: Ask) -> u64 {
        match a {
            Ask::Icons(w, all) => self.icons.set(w, all),
            Ask::Preview(w, path) => self.previews.set(w, [path]),
            Ask::Programs(w, ending) => self.programs.set(w, [ending]),
        }
    }

    pub fn forget(&self, w: isize) {
        self.icons.set(w, []);
        self.previews.set(w, []);
        self.programs.set(w, []);
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.icons.stop();
        self.previews.stop();
        self.programs.stop();
    }
}

fn ending_of(p: &Path) -> String {
    p.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
}

/// Reading a placeholder with the Shell can bring the entire file down from cloud storage.
pub(crate) fn available(attributes: u32) -> bool {
    attributes & (FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0) == 0
}

fn local(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| available(m.file_attributes()) && !m.is_symlink())
}

fn picture_for(icon: &Icon, text: &mut Text) -> Bitmap {
    match icon {
        Icon::Folder(s) => art::folder(*s, 0.0),
        Icon::Opening(s, i) => art::folder(*s, *i as f32 / (art::LEAVES - 1) as f32),
        Icon::Disk => art::disk(),
        Icon::Kind(ending) => {
            let sample = SAMPLES.lock().ok().and_then(|s| s.get(ending).cloned());
            sample.filter(|p| local(p)).and_then(|p| apps::icon_of(&p.to_string_lossy())).unwrap_or_else(|| art::paper(ending, text))
        }
        Icon::Own(path) => {
            let ending = ending_of(path);
            if !local(path) {
                return art::paper(&ending, text);
            }
            let photo = is_picture(&ending).then(|| thumbnail(path, SMALL, true)).flatten().map(framed);
            photo.or_else(|| apps::icon_of(&path.to_string_lossy())).unwrap_or_else(|| art::paper(&ending, text))
        }
    }
}

/// What stands for a file in the Dock, larger than in a window. A folder comes with the sign that is on it, if it has one;
/// with `inside` a file is looked into.
pub fn portrait(path: &Path, folder: Option<Option<Sign>>, inside: bool, text: &mut Text) -> Bitmap {
    if let Some(sign) = folder {
        return art::folder(sign, 0.0);
    }
    let ending = ending_of(path);
    if !inside {
        return art::paper(&ending, text);
    }
    let photo = is_picture(&ending).then(|| thumbnail(path, 256, true)).flatten().map(framed);
    photo.or_else(|| apps::icon_of(&path.to_string_lossy())).unwrap_or_else(|| art::paper(&ending, text))
}

/// A picture of what is in a file; with `only` nothing if Windows has none and would give the icon instead.
fn thumbnail(path: &Path, side: i32, only: bool) -> Option<Bitmap> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None::<&IBindCtx>).ok()?;
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let how = if only { SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT } else { SIIGBF_RESIZETOFIT };
        let bitmap = factory.GetImage(SIZE { cx: side, cy: side }, how).ok()?;
        let picture = apps::picture_of(bitmap);
        let _ = DeleteObject(bitmap.into());
        let b = picture?;
        let l = b.full();
        // Photographs come without any opacity: then all of it is there.
        if l.px.iter().all(|p| p[3] == 0) {
            return Some(Bitmap::new(l.w, l.h, l.px.iter().map(|p| [p[0], p[1], p[2], 255]).collect()));
        }
        Some(b)
    }
}

/// With slightly rounded corners and a thin line around it, as the Mac shows pictures. One with clear parts stays as it is.
fn framed(b: Bitmap) -> Bitmap {
    let l = b.full();
    if l.px.iter().any(|p| p[3] < 250) {
        return b;
    }
    let mut c = Canvas { w: l.w as i32, h: l.h as i32, px: l.px.clone() };
    let r = Rect::new(0.0, 0.0, l.w as f32, l.h as f32);
    let radius = l.w.max(l.h) as f32 * 0.035;
    c.stroke(r, radius, 2.0, Rgba::BLACK.alpha(0.16));
    clip(&mut c, r, radius);
    Bitmap::from_canvas(c)
}

/// Files that are text whatever Windows thinks of them.
fn is_text(ending: &str) -> bool {
    matches!(
        ending,
        "txt" | "md" | "log" | "json" | "xml" | "csv" | "ini" | "cfg" | "conf" | "toml" | "yml" | "yaml" | "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "html" | "css" | "c" | "h" | "cpp" | "hpp" | "cs" | "java" | "kt" | "go" | "rb" | "php" | "sql" | "sh" | "ps1" | "bat" | "cmd" | "srt" | "lua" | "gitignore" | "lock"
    )
}

fn preview_of(path: &Path) -> Preview {
    let ending = ending_of(path);
    let mut p = Preview { path: path.into(), app: app_for(&ending), ..Preview::default() };
    // Something that is only in the cloud is not fetched just because it was chosen.
    let Ok(m) = std::fs::symlink_metadata(path) else { return p };
    let here = available(m.file_attributes()) && !m.is_symlink();
    if here && !m.is_dir() && is_text(&ending) {
        p.lines = first_lines(path);
    }
    if here && !m.is_dir() && p.lines.is_empty() && is_picture(&ending) {
        p.picture = thumbnail(path, LARGE, true).map(Arc::new);
        p.photo = p.picture.is_some();
    }
    if p.picture.is_none() && here {
        p.picture = if m.is_dir() { Some(art::folder(None, 0.0)) } else { apps::icon_of(&path.to_string_lossy()) }.map(Arc::new);
    }
    {
        let now = today();
        let mut fact = |ru, en, v: String| p.facts.push((t(ru, en).to_string(), v));
        fact("Создан", "Created", stamp(m.creation_time()).text(now));
        fact("Изменён", "Modified", stamp(m.last_write_time()).text(now));
        fact("Открыт", "Last opened", stamp(m.last_access_time()).text(now));
    }
    if here && !m.is_dir() && let Some((name, value)) = extent(path) {
        p.facts.push((name.into(), value));
    }
    p
}

/// How large a picture is, or how long a film.
fn extent(path: &Path) -> Option<(&'static str, String)> {
    unsafe {
        let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None::<&IBindCtx>).ok()?;
        if let Some(size) = item.GetString(&PKEY_Image_Dimensions).ok().and_then(apps::taken) {
            // Windows puts marks for the direction of writing around it.
            let size: String = size.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').collect();
            return Some((t("Размеры", "Dimensions"), size.replace(" x ", " × ")));
        }
        let seconds = item.GetUInt64(&PKEY_Media_Duration).ok()? / 10_000_000;
        let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
        Some((t("Длительность", "Duration"), if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }))
    }
}

/// The name of the program that opens files with this ending.
fn app_for(ending: &str) -> Option<String> {
    if ending.is_empty() {
        return None;
    }
    let mut buf = [0u16; 200];
    let mut len = buf.len() as u32;
    let what = HSTRING::from(format!(".{ending}"));
    let got = unsafe { AssocQueryStringW(ASSOCF_NOTRUNCATE | ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_FRIENDLYAPPNAME, &what, PCWSTR::null(), Some(PWSTR(buf.as_mut_ptr())), &mut len) };
    let name = String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1).min(buf.len())]);
    (got.is_ok() && !name.trim().is_empty()).then_some(name)
}

/// What Windows offers for files with an ending, one by one until `f` has had enough.
fn each_handler(ending: &str, mut f: impl FnMut(&str, &IAssocHandler) -> bool) -> windows::core::Result<()> {
    unsafe {
        let all = SHAssocEnumHandlers(&HSTRING::from(format!(".{ending}")), ASSOC_FILTER_RECOMMENDED)?;
        let mut one = [None];
        while all.Next(&mut one, None).is_ok() {
            let Some(h) = one[0].take() else { break };
            if h.GetName().ok().and_then(apps::taken).is_some_and(|id| f(&id, &h)) {
                break;
            }
        }
    }
    Ok(())
}

/// The programs that open files with this ending, with the one that does it by itself first.
fn programs_for(ending: &str) -> Vec<Program> {
    /// More would only be a long menu.
    const MOST: usize = 12;
    let mut all: Vec<Program> = Vec::new();
    let _ = each_handler(ending, |id, h| {
        let name = unsafe { h.GetUIName() }.ok().and_then(apps::taken).unwrap_or_else(|| apps::name_of(id));
        // The same program may have put itself on the list twice.
        if !all.iter().any(|p| p.id.eq_ignore_ascii_case(id) || p.name == name) {
            let icon = apps::icon_of(&apps::shell_name(id)).map(Arc::new);
            all.push(Program { id: id.into(), name, icon });
        }
        all.len() >= MOST
    });
    let usual = app_for(ending);
    if let Some(i) = usual.and_then(|n| all.iter().position(|p| p.name == n)) {
        let first = all.remove(i);
        all.insert(0, first);
    }
    all
}

/// Opens files in one of these programs.
pub fn open_in(files: &[PathBuf], id: &str) {
    let Some(ending) = files.first().map(|f| ending_of(f)) else { return };
    let _ = each_handler(&ending, |own, h| {
        let hit = own.eq_ignore_ascii_case(id);
        if let Some(data) = super::clip::data_of(files).filter(|_| hit) {
            let _ = unsafe { h.Invoke(&data) };
        }
        hit
    });
}

fn first_lines(path: &Path) -> Vec<String> {
    let mut bytes = Vec::new();
    let Ok(file) = File::open(path) else { return Vec::new() };
    if file.take(48 * 1024).read_to_end(&mut bytes).is_err() || bytes.is_empty() {
        return Vec::new();
    }
    let text = decode(&bytes);
    // A file with zeros in it is no text, whatever its name says.
    if text.contains('\0') { Vec::new() } else { text.lines().take(400).map(str::to_string).collect() }
}

/// Text in UTF-8, in UTF-16, or in what programs used in Russia before that.
fn decode(bytes: &[u8]) -> String {
    let wide = |of: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].as_chunks().0.iter().map(|b| of(*b)).collect::<Vec<_>>());
    match bytes {
        [0xff, 0xfe, ..] => return wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => return wide(u16::from_be_bytes),
        _ => {}
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_string(),
        // The last letter may have been cut in the middle.
        Err(e) if bytes.len() - e.valid_up_to() < 4 => String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned(),
        Err(_) => bytes.iter().map(|b| from_1251(*b)).collect(),
    }
}

fn from_1251(b: u8) -> char {
    match b {
        0..0x80 => b as char,
        0xc0.. => char::from_u32(0x410 + (b - 0xc0) as u32).unwrap_or('?'),
        0xa8 => 'Ё',
        0xb8 => 'ё',
        0xab => '«',
        0xbb => '»',
        0xb9 => '№',
        0x96 => '–',
        0x97 => '—',
        0x85 => '…',
        0xa0 => ' ',
        _ => '·',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_window_gets_its_last_preview() {
        let work = Work::new();
        let old = work.set(7, ["old"]);
        work.set(2, ["first"]);
        work.set(7, ["new"]);
        let last = work.set(7, ["final"]);
        assert_ne!(old, last);
        assert_eq!(work.next(), Some((7, last, "final")));
        let next = work.set(7, ["final"]);
        assert_ne!(last, next, "even if the file name is the same");
        let second = work.set(2, ["second"]);
        assert_eq!(work.next(), Some((2, second, "second")));
        assert_eq!(work.next(), Some((7, next, "final")));
        work.stop();
        assert_eq!(work.next(), None);
    }

    #[test]
    fn new_thumbnail_batches_replace_offscreen_files_and_closed_windows_leave_the_queue() {
        let work = Work::new();
        let mut a = work.set(10, vec![1, 2, 3, 4]);
        let b = work.set(11, [5, 6]);
        assert_eq!(work.next(), Some((10, a, 1)));
        for i in 0..5000 {
            a = work.set(10, [i, 42]);
        }
        assert_eq!(work.pending.lock().unwrap().as_ref().unwrap().len(), 2);
        assert_eq!(work.next(), Some((11, b, 5)));
        work.set(11, []);
        assert_eq!(work.next(), Some((10, a, 4999)));
        assert_eq!(work.next(), Some((10, a, 42)));
        work.set(10, [99]);
        work.stop();
        work.set(11, [100]);
        assert_eq!(work.next(), None);
    }

    #[test]
    fn browsing_never_requests_content_from_placeholders() {
        assert!(available(0x20));
        for flag in [FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS] {
            assert!(!available(flag.0 | 0x20));
        }
    }

    #[test]
    fn old_and_new_text_can_be_read() {
        assert_eq!(decode("Привет, ёж".as_bytes()), "Привет, ёж");
        assert_eq!(decode(&[0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2, 0x2c, 0x20, 0xb8, 0xe6]), "Привет, ёж");
        let wide: Vec<u8> = [0xff, 0xfe].into_iter().chain("Привет".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode(&wide), "Привет");
        // Cut within a letter.
        assert_eq!(decode(&"Привет".as_bytes()[..11]), "Приве");
    }

    #[test]
    fn windows_knows_programs_for_text() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let all = programs_for("txt");
        assert!(!all.is_empty() && all.iter().all(|p| !p.name.is_empty() && !p.id.is_empty()));
        if let Some(usual) = app_for("txt").filter(|n| all.iter().any(|p| p.name == *n)) {
            assert_eq!(all[0].name, usual);
        }
        assert!(programs_for("нет-такого-вида").len() <= 12);
    }

    #[test]
    fn a_picture_gets_round_corners_and_an_icon_stays() {
        let photo = framed(Bitmap::new(200, 100, vec![[90, 90, 90, 255]; 20000]));
        assert_eq!((photo.full().px[0][3], photo.full().px[50 * 200 + 100]), (0, [90, 90, 90, 255]));
        let clear = framed(Bitmap::new(20, 20, vec![[9, 9, 9, 100]; 400]));
        assert_eq!(clear.full().px[0], [9, 9, 9, 100]);
    }

    #[test]
    fn a_preview_tells_what_is_in_the_file() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("orchard-test-{}-preview", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (text, photo) = (dir.join("а.txt"), dir.join("б.png"));
        std::fs::write(&text, "раз\nдва\n").unwrap();
        image::save_buffer(&photo, &[200u8; 64 * 48 * 3], 64, 48, image::ColorType::Rgb8).unwrap();
        let (a, b) = (preview_of(&text), preview_of(&photo));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((a.lines, a.photo, a.facts.len()), (vec!["раз".to_string(), "два".into()], false, 3));
        // On a system without any pictures of files only the icon is there.
        assert!(b.picture.is_some());
        if b.photo {
            let l = b.picture.as_ref().unwrap().full();
            assert!((l.w as f32 / l.h as f32 - 64.0 / 48.0).abs() < 0.05, "{}x{}", l.w, l.h);
            assert_eq!(b.facts.last().unwrap().1, "64 × 48");
        }
    }
}
