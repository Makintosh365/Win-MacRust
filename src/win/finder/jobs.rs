//! Work on files. Windows does all of it through `IFileOperation`, with its own questions and its own window for what
//! takes longer, where it can be stopped. Nothing is ever removed past the bin and nothing is written over in silence.

use std::collections::{HashSet, VecDeque};
use std::ffi::OsStr;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM, GetDriveTypeW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, MOVE_FILE_FLAGS, MoveFileExW};
use windows::Win32::System::Com::{CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, IBindCtx, IPersistFile};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::core::{HRESULT, HSTRING, Interface, PCWSTR, Ref, Result};

use super::com::{Answers, Object, object};
use crate::ui::finder::{Job, Report};
use crate::ui::t;

/// A disk in the computer. Others have no bin.
const DRIVE_FIXED: u32 = 3;

/// The shell's own way to name a thing, kept as plain bytes, because what lies in the bin is not found by its old path.
/// When it is fetched from there Windows leaves a note of a few bytes behind, as it does after its own "undo"; the bin
/// does not show those.
#[derive(Clone, Debug, PartialEq)]
pub struct Id(Vec<u8>);

impl Id {
    fn of(item: &IShellItem) -> Option<Id> {
        unsafe {
            let list = SHGetIDListFromObject(item).ok()?;
            let size = ILGetSize(Some(list)) as usize;
            // The list is `size` bytes long and stays where it is until it is freed below.
            let bytes = std::slice::from_raw_parts(list.cast::<u8>(), size).to_vec();
            ILFree(Some(list));
            Some(Id(bytes))
        }
    }

    fn item(&self) -> Result<IShellItem> {
        // The bytes are a copy of a list that the shell made itself, end mark included.
        unsafe { SHCreateItemFromIDList(self.0.as_ptr().cast::<ITEMIDLIST>()) }
    }
}

/// Something that was done and can be taken back.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// These are new.
    Made(Vec<PathBuf>),
    /// From where to where.
    Moved(Vec<(PathBuf, PathBuf)>),
    /// These went into the bin.
    Binned(Vec<(PathBuf, Id)>),
    /// One after the other.
    Several(Vec<Change>),
}

/// What the finder can take back and do again, each with a name for the menu.
#[derive(Default)]
pub struct Diary {
    pub done: Vec<(String, Arc<Change>)>,
    pub undone: Vec<(String, Arc<Change>)>,
    /// Let the Finder follow successful renames and moves, including those from
    /// the Dock and undo/redo. Share the actual paths instead of cloning whole batches.
    pub moved: VecDeque<Arc<Change>>,
}

impl Diary {
    fn record(&mut self, change: Change) -> Arc<Change> {
        let c = Arc::new(change);
        if matches!(c.as_ref(), Change::Moved(_) | Change::Several(_)) {
            if self.moved.len() >= 100 {
                self.moved.pop_front();
            }
            self.moved.push_back(c.clone());
        }
        c
    }
}

/// What a step of Windows came to.
enum Step {
    Made(PathBuf),
    Moved(PathBuf, PathBuf),
    Binned(PathBuf, Id),
    /// It would not have gone into the bin but would have been lost, so it was stopped.
    Kept(PathBuf),
}

fn path_of(item: &IShellItem) -> Option<PathBuf> {
    unsafe { item.GetDisplayName(SIGDN_FILESYSPATH).ok().and_then(super::super::apps::taken).map(PathBuf::from) }
}

/// Hears of what Windows does, item by item.
pub trait Listener: 'static {
    fn moved(&self, _from: Option<&IShellItem>, _to: Option<&IShellItem>) {}
    fn made(&self, _new: Option<&IShellItem>) {}
    fn binned(&self, _from: Option<&IShellItem>, _bin: Option<&IShellItem>) {}
    /// Whether something may be removed; `binned` says that it would go into the bin and not be lost.
    fn may_remove(&self, _item: Option<&IShellItem>, _binned: bool) -> bool {
        false
    }
}

impl<L: Listener> Answers for L {
    type Face = IFileOperationProgressSink;
    fn table() -> &'static IFileOperationProgressSink_Vtbl {
        const { &IFileOperationProgressSink_Vtbl::new::<Object<L>, 0>() }
    }
}

impl<L: Listener> IFileOperationProgressSink_Impl for Object<L> {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, item: Ref<IShellItem>, _: &PCWSTR, how: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if how.is_ok() {
            self.own.moved(item.as_ref(), new.as_ref());
        }
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, how: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if how.is_ok() {
            self.own.moved(item.as_ref(), new.as_ref());
        }
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, how: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if how.is_ok() {
            self.own.made(new.as_ref());
        }
        Ok(())
    }
    fn PreDeleteItem(&self, flags: u32, item: Ref<IShellItem>) -> Result<()> {
        // This answer is what stops Windows.
        if self.own.may_remove(item.as_ref(), flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 != 0) { Ok(()) } else { Err(E_ABORT.into()) }
    }
    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, how: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if how.is_ok() {
            self.own.binned(item.as_ref(), new.as_ref());
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, how: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if how.is_ok() {
            self.own.made(new.as_ref());
        }
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// Writes down the steps of one operation.
struct Notes(Arc<Mutex<Vec<Step>>>);

impl Notes {
    fn note(&self, s: Option<Step>) {
        if let (Some(s), Ok(mut all)) = (s, self.0.lock()) {
            all.push(s);
        }
    }
}

impl Listener for Notes {
    fn moved(&self, from: Option<&IShellItem>, to: Option<&IShellItem>) {
        if let Some(to) = to.and_then(path_of) {
            // From the bin there is no path to come from.
            self.note(Some(match from.and_then(path_of) {
                Some(from) => Step::Moved(from, to),
                None => Step::Made(to),
            }));
        }
    }
    fn made(&self, new: Option<&IShellItem>) {
        self.note(new.and_then(path_of).map(Step::Made));
    }
    fn binned(&self, from: Option<&IShellItem>, bin: Option<&IShellItem>) {
        self.note(from.and_then(path_of).zip(bin.and_then(Id::of)).map(|(from, bin)| Step::Binned(from, bin)));
    }
    fn may_remove(&self, item: Option<&IShellItem>, binned: bool) -> bool {
        if !binned {
            self.note(item.and_then(path_of).map(Step::Kept));
        }
        binned
    }
}

fn item(path: &Path) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None::<&IBindCtx>) }
}

/// The window the questions of Windows belong to, and whether it may ask any: the tests cannot answer.
#[derive(Clone, Copy)]
pub struct Desk {
    pub owner: isize,
    pub silent: bool,
}

/// Fills in and runs one operation. `Err` when Windows would not even begin; what it did up to a stop is in the steps.
fn operate(desk: Desk, extra: FILEOPERATION_FLAGS, fill: impl FnOnce(&IFileOperation) -> Result<()>) -> Result<Vec<Step>> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let mut flags = FOF_ALLOWUNDO | FOFX_ADDUNDORECORD | FOFX_SHOWELEVATIONPROMPT | extra;
        // A test never shows anything, whatever happens: its window would take the keyboard from whoever works here.
        if desk.silent || is_a_test() {
            flags = FILEOPERATION_FLAGS(flags.0 & !(FOF_WANTNUKEWARNING | FOFX_SHOWELEVATIONPROMPT).0) | FOF_NO_UI;
        } else {
            op.SetOwnerWindow(HWND(desk.owner as *mut _))?;
        }
        op.SetOperationFlags(flags)?;
        let steps = Arc::new(Mutex::new(Vec::new()));
        let sink = object(Notes(steps.clone()));
        let cookie = op.Advise(&sink)?;
        fill(&op)?;
        // An error here is a stop by the user or by us, or something Windows has told the user about already.
        let _ = op.PerformOperations();
        let _ = op.Unadvise(cookie);
        let done = steps.lock().map(|mut s| std::mem::take(&mut *s)).unwrap_or_default();
        Ok(done)
    }
}

#[cfg(not(test))]
fn is_a_test() -> bool {
    false
}

/// One of them wants to see the questions: it runs where there is no user.
#[cfg(test)]
fn is_a_test() -> bool {
    !tests::ASKS.load(std::sync::atomic::Ordering::SeqCst)
}

/// So many things at one place of a disk are moved before anybody misses a window that shows how far it is.
const FEW: usize = 100;

/// The disk that something is on, or the folder at which another one was hung in.
fn disk_of(path: &Path) -> Option<Vec<u16>> {
    let mut root = vec![0u16; 1024];
    unsafe { GetVolumePathNameW(&HSTRING::from(path.as_os_str()), &mut root) }.ok()?;
    root.truncate(root.iter().position(|c| *c == 0)?);
    Some(root)
}

/// The window that shows how far it is comes after about a second and takes the keyboard. That second also passes when
/// the Explorer is busy: before it does anything Windows tells the Explorer, and waits for its answer. For what is only
/// written down in another folder there is no such window. Questions are asked all the same.
fn within_a_disk(files: &[PathBuf], into: &Path) -> FILEOPERATION_FLAGS {
    let disk = disk_of(into);
    let near = files.len() <= FEW && disk.is_some() && files.iter().all(|f| f.parent().and_then(disk_of) == disk);
    if near { FOF_SILENT } else { FILEOPERATION_FLAGS(0) }
}

/// Gives something another name in its folder, in one step and without waiting for the Explorer, which is only told of it
/// (seen in `IFileOperation`: 9.6 seconds, while many files changed). Whatever is out of the ordinary is left to that:
/// a name that is taken, a file in use or without permission, folders that Windows gives names of its own, a page from the
/// internet that takes the folder with its pictures along.
fn renamed(from: &Path, name: &OsStr) -> Option<PathBuf> {
    let (folder, new, old) = (from.parent()?, name.to_string_lossy(), from.file_name()?.to_string_lossy().to_lowercase());
    let about = std::fs::symlink_metadata(from).ok()?;
    let special = about.is_dir() && about.file_attributes() & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_SYSTEM).0 != 0;
    let page = [".htm", ".html", "_files", ".files"].iter().any(|e| old.ends_with(e));
    // At the end of a name Windows leaves these out.
    if special || page || new.is_empty() || new.ends_with(['.', ' ']) {
        return None;
    }
    let to = folder.join(name);
    let (a, b) = (HSTRING::from(from.as_os_str()), HSTRING::from(to.as_os_str()));
    unsafe {
        // Without any flag nothing is written over and nothing goes to another disk.
        MoveFileExW(&a, &b, MOVE_FILE_FLAGS(0)).ok()?;
        SHChangeNotify(if about.is_dir() { SHCNE_RENAMEFOLDER } else { SHCNE_RENAMEITEM }, SHCNF_PATHW, Some(a.as_ptr().cast()), Some(b.as_ptr().cast()));
    }
    Some(to)
}

/// The same for a folder that is made.
fn made(folder: &Path) -> bool {
    let there = std::fs::create_dir(folder).is_ok();
    if there {
        unsafe { SHChangeNotify(SHCNE_MKDIR, SHCNF_PATHW, Some(HSTRING::from(folder.as_os_str()).as_ptr().cast()), None) };
    }
    there
}

/// Whether Windows would really keep what is thrown away here, and if not, why.
pub fn bin_trouble(path: &Path) -> Option<&'static str> {
    let root: PathBuf = path.ancestors().last()?.into();
    let root = HSTRING::from(root.as_os_str());
    let none = t("На этом диске нет Корзины, поэтому Finder ничего на нём не удаляет.", "This disk has no Trash, so Finder does not remove anything from it.");
    unsafe {
        if GetDriveTypeW(&root) != DRIVE_FIXED {
            return Some(none);
        }
        let mut name = [0u16; 64];
        GetVolumeNameForVolumeMountPointW(&root, &mut name).ok()?;
        let name = String::from_utf16_lossy(&name);
        let id = &name[name.find('{')?..=name.find('}')?];
        let key = HSTRING::from(format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\BitBucket\\Volume\\{id}"));
        let read = |what: &str| {
            let (mut value, mut size) = (0u32, 4u32);
            let ok = RegGetValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(what), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size));
            ok.is_ok().then_some(value)
        };
        if read("NukeOnDelete") == Some(1) {
            return Some(t("Корзина на этом диске выключена в Windows, поэтому Finder ничего не удаляет.", "The Trash of this disk is turned off in Windows, so Finder does not remove anything."));
        }
        // What does not fit into the bin would be lost at once.
        let most = read("MaxCapacity")? as u64 * 1024 * 1024;
        (size_of_all(path, most) > most).then(|| t("Это больше, чем помещается в Корзину, поэтому Finder этого не удаляет.", "This is larger than the Trash can hold, so Finder does not remove it."))
    }
}

/// The size of everything in a folder; it stops counting beyond `most`.
fn size_of_all(path: &Path, most: u64) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(path) else { return 0 };
    if !m.is_dir() {
        return m.len();
    }
    let mut sum = 0;
    let mut todo = vec![path.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() { todo.push(e.path()) } else { sum += m.len() }
        }
        if sum > most {
            break;
        }
    }
    sum
}

/// A name that is still free: "Папка", "Папка 2" and so on.
pub fn free_name(folder: &Path, stem: &str, ending: &str) -> String {
    let name = |i: usize| if i < 2 { format!("{stem}{ending}") } else { format!("{stem} {i}{ending}") };
    (1..).map(name).find(|n| std::fs::symlink_metadata(folder.join(n)).is_err()).unwrap_or_default()
}

fn parts_of(path: &Path) -> (String, String) {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let at = if path.is_dir() { name.len() } else { crate::ui::finder::entry::stem_len(&name) };
    (name[..at].to_string(), name[at..].to_string())
}

fn trouble(e: windows::core::Error) -> String {
    let word = e.message();
    if word.trim().is_empty() { format!("{} {:08X}", t("Ошибка Windows", "Windows error"), e.code().0) } else { word }
}

/// Does a job. Returns what came of it for the window; the diary knows how to take it back.
pub fn run(job: Job, desk: Desk, diary: &Mutex<Diary>) -> Report {
    let mut report = Report::default();
    let done = match job {
        Job::Undo | Job::Redo => {
            let undo = job == Job::Undo;
            let last = diary.lock().ok().and_then(|mut d| if undo { d.done.pop() } else { d.undone.pop() });
            let Some((name, change)) = last else { return report };
            match take_back(&change, desk) {
                Ok(back) => {
                    report.made = found_in(&back);
                    if !is_empty(&back)
                        && let Ok(mut d) = diary.lock()
                    {
                        let back = d.record(back);
                        (if undo { &mut d.undone } else { &mut d.done }).push((name, back));
                    }
                }
                Err(why) => report.trouble = Some(why),
            }
            return report;
        }
        Job::NewFolder { into, name, with } => {
            report.name_it = true;
            new_folder(&into, &name, &with, desk).map(|c| (t("создание папки", "New Folder"), c))
        }
        Job::Rename { path, name } => rename(&path, &name, desk).map(|c| (t("переименование", "Rename"), c)),
        Job::Trash(files) => trash(&files, desk).map(|c| (t("перемещение в Корзину", "Move to Trash"), c)),
        Job::Copy { files, into } => copy(&files, &into, desk).map(|c| (t("копирование", "Copy"), c)),
        Job::Move { files, into } => shift(&files, &into, desk).map(|c| (t("перемещение", "Move"), c)),
        Job::Twin(files) => twins(&files, desk).map(|c| (t("дублирование", "Duplicate"), c)),
        Job::Alias(files) => aliases(&files, desk).map(|c| (t("создание ярлыка", "Make Alias"), c)),
        Job::Pack(files) => pack(&files, desk).map(|c| (t("сжатие", "Compress"), c)),
        Job::Unpack(file) => unpack(&file, desk).map(|c| (t("распаковку", "Expand"), c)),
    };
    match done {
        Ok((name, change)) => {
            report.made = found_in(&change);
            if !is_empty(&change)
                && let Ok(mut d) = diary.lock()
            {
                let change = d.record(change);
                d.done.push((name.into(), change));
                d.undone.clear();
                // Nobody goes back further than this.
                let extra = d.done.len().saturating_sub(100);
                d.done.drain(..extra);
            }
        }
        Err(why) => report.trouble = Some(why),
    }
    report
}

fn is_empty(c: &Change) -> bool {
    match c {
        Change::Made(v) => v.is_empty(),
        Change::Moved(v) => v.is_empty(),
        Change::Binned(v) => v.is_empty(),
        Change::Several(v) => v.iter().all(is_empty),
    }
}

/// Where things are now because of a change.
fn found_in(c: &Change) -> Vec<PathBuf> {
    match c {
        Change::Made(v) => v.clone(),
        Change::Moved(v) => v.iter().map(|m| m.1.clone()).collect(),
        Change::Binned(_) => Vec::new(),
        // What came first holds the rest.
        Change::Several(v) => v.first().map(found_in).unwrap_or_default(),
    }
}

type Outcome = std::result::Result<Change, String>;

fn new_folder(into: &Path, name: &str, with: &[PathBuf], desk: Desk) -> Outcome {
    let name = free_name(into, name, "");
    let new = into.join(&name);
    let made: Vec<PathBuf> = if made(&new) {
        vec![new]
    } else {
        let steps = operate(desk, FILEOPERATION_FLAGS(0), |op| unsafe { op.NewItem(&item(into)?, FILE_ATTRIBUTE_DIRECTORY.0, &HSTRING::from(&name), PCWSTR::null(), None::<&IFileOperationProgressSink>) }).map_err(trouble)?;
        steps.into_iter().filter_map(|s| if let Step::Made(p) = s { Some(p) } else { None }).collect()
    };
    match made.first().filter(|_| !with.is_empty()).cloned() {
        Some(folder) => Ok(Change::Several(vec![Change::Made(made), shift(with, &folder, desk)?])),
        None => Ok(Change::Made(made)),
    }
}

fn rename(path: &Path, name: &str, desk: Desk) -> Outcome {
    if let Some(c) = name.chars().find(|c| "<>:\"/\\|?*".contains(*c) || c.is_control()) {
        return Err(format!("{} «{c}».", t("В имени не может быть знака", "A name cannot contain")));
    }
    if let Some(to) = renamed(path, OsStr::new(name)) {
        return Ok(Change::Moved(vec![(path.into(), to)]));
    }
    let steps = operate(desk, FOF_SILENT, |op| unsafe { op.RenameItem(&item(path)?, &HSTRING::from(name), None::<&IFileOperationProgressSink>) }).map_err(trouble)?;
    Ok(Change::Moved(moves(steps, &[path.to_path_buf()], &HashSet::new())))
}

fn trash(files: &[PathBuf], desk: Desk) -> Outcome {
    if let Some(why) = files.iter().find_map(|f| bin_trouble(f)) {
        return Err(why.into());
    }
    // One after the other: the key may have been pressed once more while Windows is still at it, and what is gone by then
    // is no trouble.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock();
    let gone = |f: &Path| std::fs::symlink_metadata(f).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    let files: Vec<PathBuf> = files.iter().filter(|f| !gone(f)).cloned().collect();
    if files.is_empty() {
        return Ok(Change::Binned(Vec::new()));
    }
    // The bin is there to take things back, so nobody is asked first. Should Windows find that something does not fit in
    // there after all, it may say so, but the sink still stops it.
    let few = files.len() <= FEW && !files.iter().any(|f| f.is_dir());
    let steps = operate(desk, FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | if few { FOF_SILENT } else { FILEOPERATION_FLAGS(0) }, |op| {
        files.iter().try_for_each(|f| unsafe { op.DeleteItem(&item(f)?, None::<&IFileOperationProgressSink>) })
    })
    .map_err(trouble)?;
    let mut gone = Vec::new();
    for s in steps {
        match s {
            Step::Binned(from, bin) => gone.push((from, bin)),
            Step::Kept(p) => return Err(format!("«{}» {}", p.file_name().unwrap_or(OsStr::new("")).to_string_lossy(), t("нельзя переместить в Корзину, поэтому Finder ничего не удалил.", "cannot be moved to the Trash, so Finder has not removed it."))),
            _ => {}
        }
    }
    Ok(Change::Binned(gone))
}

/// What was at the place already: if it was written over, taking back would not bring it back, so that is not offered.
fn taken_places(files: &[PathBuf], into: &Path) -> HashSet<PathBuf> {
    files.iter().filter_map(|f| f.file_name()).map(|n| into.join(n)).filter(|p| std::fs::symlink_metadata(p).is_ok()).collect()
}

fn moves(steps: Vec<Step>, asked: &[PathBuf], taken: &HashSet<PathBuf>) -> Vec<(PathBuf, PathBuf)> {
    steps.into_iter().filter_map(|s| if let Step::Moved(a, b) = s { Some((a, b)) } else { None }).filter(|(a, b)| asked.contains(a) && !taken.contains(b)).collect()
}

fn shift(files: &[PathBuf], into: &Path, desk: Desk) -> Outcome {
    let files: Vec<PathBuf> = files.iter().filter(|f| f.parent() != Some(into)).cloned().collect();
    if files.is_empty() {
        return Ok(Change::Moved(Vec::new()));
    }
    let taken = taken_places(&files, into);
    let steps = operate(desk, within_a_disk(&files, into), |op| {
        let folder = item(into)?;
        files.iter().try_for_each(|f| unsafe { op.MoveItem(&item(f)?, &folder, PCWSTR::null(), None::<&IFileOperationProgressSink>) })
    })
    .map_err(trouble)?;
    Ok(Change::Moved(moves(steps, &files, &taken)))
}

fn copy(files: &[PathBuf], into: &Path, desk: Desk) -> Outcome {
    // Next to the original a copy needs a name of its own.
    let (here, away): (Vec<PathBuf>, Vec<PathBuf>) = files.iter().cloned().partition(|f| f.parent() == Some(into));
    let mut all = Vec::new();
    if !here.is_empty() {
        all.push(twins(&here, desk)?);
    }
    if !away.is_empty() {
        let taken = taken_places(&away, into);
        let steps = operate(desk, FILEOPERATION_FLAGS(0), |op| {
            let folder = item(into)?;
            away.iter().try_for_each(|f| unsafe { op.CopyItem(&item(f)?, &folder, PCWSTR::null(), None::<&IFileOperationProgressSink>) })
        })
        .map_err(trouble)?;
        all.push(Change::Made(steps.into_iter().filter_map(|s| if let Step::Made(p) = s { Some(p) } else { None }).filter(|p| p.parent() == Some(into) && !taken.contains(p)).collect()));
    }
    Ok(if all.len() == 1 { all.remove(0) } else { Change::Several(all) })
}

fn twins(files: &[PathBuf], desk: Desk) -> Outcome {
    let mut made = Vec::new();
    for f in files {
        let Some(folder) = f.parent() else { continue };
        let (stem, ending) = parts_of(f);
        let name = free_name(folder, &format!("{stem} {}", t("копия", "copy")), &ending);
        let steps = operate(desk, FILEOPERATION_FLAGS(0), |op| unsafe { op.CopyItem(&item(f)?, &item(folder)?, &HSTRING::from(&name), None::<&IFileOperationProgressSink>) }).map_err(trouble)?;
        made.extend(steps.into_iter().filter_map(|s| if let Step::Made(p) = s { Some(p) } else { None }).filter(|p| p.parent() == Some(folder)));
    }
    Ok(Change::Made(made))
}

/// Shortcuts next to the files. They are written to the folder for temporary files and moved here by Windows, as
/// everything else.
fn aliases(files: &[PathBuf], desk: Desk) -> Outcome {
    let mut made = Vec::new();
    for f in files {
        let Some(folder) = f.parent() else { continue };
        let (stem, _) = parts_of(f);
        let name = free_name(folder, &format!("{stem} — {}", t("ярлык", "alias")), ".lnk");
        let draft = std::env::temp_dir().join(format!("orchard-{}-{name}", std::process::id()));
        let steps = unsafe {
            let write = || -> Result<()> {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.SetPath(&HSTRING::from(f.as_os_str()))?;
                link.SetWorkingDirectory(&HSTRING::from(folder.as_os_str()))?;
                link.cast::<IPersistFile>()?.Save(&HSTRING::from(draft.as_os_str()), true)
            };
            write().and_then(|_| operate(desk, FOF_RENAMEONCOLLISION, |op| op.MoveItem(&item(&draft)?, &item(folder)?, &HSTRING::from(&name), None::<&IFileOperationProgressSink>)))
        };
        // Whatever happened, no draft is left behind.
        let _ = std::fs::remove_file(&draft);
        made.extend(steps.map_err(trouble)?.into_iter().filter_map(|s| if let Step::Moved(_, p) = s { Some(p) } else { None }));
    }
    Ok(Change::Made(made))
}

/// Moves something that was made elsewhere next to `by`, under a name that is still free.
fn bring(draft: &Path, by: &Path, (stem, ending): (&str, &str), desk: Desk) -> Outcome {
    let folder = by.parent().ok_or("")?;
    let name = free_name(folder, stem, ending);
    let steps = operate(desk, FOF_RENAMEONCOLLISION, |op| unsafe { op.MoveItem(&item(draft)?, &item(folder)?, &HSTRING::from(&name), None::<&IFileOperationProgressSink>) }).map_err(trouble)?;
    // A whole folder that goes to another disk is reported with all that is in it.
    Ok(Change::Made(steps.into_iter().filter_map(|s| if let Step::Moved(a, b) = s { Some((a, b)) } else { None }).filter(|(_, b)| b.parent() == Some(folder)).map(|m| m.1).collect()))
}

fn pack(files: &[PathBuf], desk: Desk) -> Outcome {
    let stem = match files {
        [one] => one.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        _ => t("Архив", "Archive").into(),
    };
    super::zip::pack(files, |draft| bring(draft, &files[0], (&stem, ".zip"), desk))
}

fn unpack(archive: &Path, desk: Desk) -> Outcome {
    let (stem, _) = parts_of(archive);
    super::zip::unpack(archive, &stem, |draft| {
        let (stem, ending) = parts_of(draft);
        bring(draft, archive, (&stem, &ending), desk)
    })
}

/// Takes a change back; the answer is the change that brings it here again.
fn take_back(c: &Change, desk: Desk) -> Outcome {
    match c {
        Change::Made(files) => trash(files, desk),
        Change::Moved(all) => {
            if let [(from, to)] = all.as_slice()
                && from.parent() == to.parent()
                && let Some(back) = from.file_name().and_then(|n| renamed(to, n))
            {
                return Ok(Change::Moved(vec![(to.clone(), back)]));
            }
            let steps = operate(desk, FILEOPERATION_FLAGS(0), |op| {
                for (from, to) in all.iter().rev() {
                    let (Some(folder), Some(name)) = (from.parent(), from.file_name()) else { continue };
                    unsafe {
                        if to.parent() == Some(folder) {
                            op.RenameItem(&item(to)?, &HSTRING::from(name), None::<&IFileOperationProgressSink>)?;
                        } else {
                            op.MoveItem(&item(to)?, &item(folder)?, &HSTRING::from(name), None::<&IFileOperationProgressSink>)?;
                        }
                    }
                }
                Ok(())
            })
            .map_err(trouble)?;
            let asked: Vec<PathBuf> = all.iter().map(|m| m.1.clone()).collect();
            Ok(Change::Moved(moves(steps, &asked, &HashSet::new())))
        }
        Change::Binned(all) => {
            let steps = operate(desk, FILEOPERATION_FLAGS(0), |op| {
                for (from, bin) in all {
                    let (Some(folder), Some(name)) = (from.parent(), from.file_name()) else { continue };
                    unsafe { op.MoveItem(&bin.item()?, &item(folder)?, &HSTRING::from(name), None::<&IFileOperationProgressSink>)? };
                }
                Ok(())
            })
            .map_err(|_| t("Этого больше нет в Корзине.", "This is not in the Trash any more.").to_string())?;
            // Only what has really come back: there may be something else at its place now, which is not ours to remove.
            let back = steps.into_iter().filter_map(|s| if let Step::Made(p) | Step::Moved(_, p) = s { Some(p) } else { None });
            Ok(Change::Made(back.filter(|p| all.iter().any(|b| b.0.parent() == p.parent())).collect()))
        }
        Change::Several(all) => all.iter().rev().map(|c| take_back(c, desk)).collect::<std::result::Result<Vec<_>, _>>().map(Change::Several),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::time::{Duration, Instant};
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    const DESK: Desk = Desk { owner: 0, silent: true };

    /// Windows may ask its questions, for there is nobody who would see them.
    pub static ASKS: AtomicBool = AtomicBool::new(false);

    /// Listens and does nothing.
    #[allow(dead_code)]
    pub struct Idle(pub Rc<()>);

    impl Listener for Idle {}

    /// A folder of its own for one test, away from everything that belongs to the user.
    struct Yard(PathBuf);

    impl Yard {
        fn new(name: &str) -> Yard {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let p = std::env::temp_dir().join(format!("orchard-test-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            // Windows gives names of its own back, not the short ones that may be in the way to the folder.
            Yard(PathBuf::from(p.canonicalize().unwrap().to_string_lossy().trim_start_matches("\\\\?\\")))
        }
        fn file(&self, name: &str, text: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            p
        }
        fn names(&self) -> Vec<String> {
            let mut all: Vec<String> = std::fs::read_dir(&self.0).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            all.sort();
            all
        }
    }

    impl Drop for Yard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn does(job: Job, d: &Mutex<Diary>) -> Report {
        let r = run(job, DESK, d);
        assert_eq!(r.trouble, None);
        r
    }

    #[test]
    fn a_new_folder_never_takes_the_place_of_another() {
        let (y, d) = (Yard::new("folder"), Mutex::default());
        for want in ["Новая папка", "Новая папка 2", "Новая папка 3"] {
            let r = does(Job::NewFolder { into: y.0.clone(), name: "Новая папка".into(), with: vec![] }, &d);
            assert_eq!((r.made, r.name_it), (vec![y.0.join(want)], true));
        }
        let (a, b) = (y.file("а.txt", "1"), y.file("б.txt", "2"));
        let r = does(Job::NewFolder { into: y.0.clone(), name: "Вместе".into(), with: vec![a.clone(), b] }, &d);
        assert_eq!(r.made, [y.0.join("Вместе")]);
        assert!(!a.exists() && y.0.join("Вместе\\а.txt").exists());
        does(Job::Undo, &d);
        assert!(a.exists() && !y.0.join("Вместе").exists());
        // Out of the bin again, so that the test leaves nothing in there.
        does(Job::Redo, &d);
        assert!(y.0.join("Вместе").exists());
    }

    #[test]
    fn a_name_can_be_changed_and_changed_back() {
        let (y, d) = (Yard::new("rename"), Mutex::default());
        let old = y.file("draft.txt", "текст");
        let r = does(Job::Rename { path: old.clone(), name: "итог.txt".into() }, &d);
        assert_eq!((r.made, y.names()), (vec![y.0.join("итог.txt")], vec!["итог.txt".to_string()]));
        does(Job::Undo, &d);
        assert_eq!(y.names(), ["draft.txt"]);
        does(Job::Redo, &d);
        assert_eq!(y.names(), ["итог.txt"]);
        let r = run(Job::Rename { path: y.0.join("итог.txt"), name: "а/б".into() }, DESK, &d);
        assert!(r.trouble.is_some() && y.names() == ["итог.txt"]);
    }

    #[test]
    fn a_new_name_never_takes_the_place_of_another_file() {
        let y = Yard::new("rename-taken");
        let (a, b) = (y.file("а.txt", "1"), y.file("б.txt", "2"));
        // All of these are left to Windows, which asks: the name is taken, nobody may have such a name, a page and its
        // pictures belong together, and a folder that is marked has a name of its own.
        assert!(renamed(&a, OsStr::new("б.txt")).is_none() && renamed(&a, OsStr::new("Б.TXT")).is_none());
        for name in ["", "в.", "в ", "нет\\в.txt"] {
            assert!(renamed(&a, OsStr::new(name)).is_none(), "{name:?}");
        }
        let (page, folder) = (y.file("Страница.html", ""), y.0.join("Страница_files"));
        std::fs::create_dir(&folder).unwrap();
        assert!(renamed(&page, OsStr::new("в.html")).is_none() && renamed(&folder, OsStr::new("в")).is_none() && renamed(&y.0.join("нет"), OsStr::new("в")).is_none());
        assert_eq!((std::fs::read_to_string(&a).unwrap(), std::fs::read_to_string(&b).unwrap(), y.names().len()), ("1".into(), "2".into(), 4));
        // Only other letters, large ones: that is the same file.
        assert_eq!(renamed(&a, OsStr::new("А.txt")), Some(y.0.join("А.txt")));
        assert!(y.names().contains(&"А.txt".to_string()));
        assert!(!made(&folder) && !made(&b) && made(&y.0.join("Новая")));
    }

    #[test]
    fn only_long_work_shows_how_far_it_is() {
        let y = Yard::new("quiet");
        let (f, into) = (y.file("а.txt", ""), y.0.join("Папка"));
        std::fs::create_dir(&into).unwrap();
        assert_eq!(within_a_disk(std::slice::from_ref(&f), &into), FOF_SILENT);
        assert_eq!(within_a_disk(&vec![f.clone(); FEW + 1], &into), FILEOPERATION_FLAGS(0), "many");
        let other = ('A'..='Z').map(|c| PathBuf::from(format!("{c}:\\"))).find(|d| d.is_dir() && disk_of(d) != disk_of(&f));
        if let Some(d) = other {
            assert_eq!(within_a_disk(&[f, d.join("б.txt")], &into), FILEOPERATION_FLAGS(0), "from another disk it is copied");
        }
    }

    /// Without the window that shows how far it is Windows still asks before it writes over something. That can be seen
    /// where there is no user.
    #[test]
    fn a_question_comes_without_that_window_too() {
        crate::win::clips::tests::out_of_sight("win::finder::jobs::tests::a_question_comes_without_that_window_too", || {
            use windows::Win32::UI::WindowsAndMessaging::*;
            unsafe extern "system" fn find(h: HWND, to: LPARAM) -> windows::core::BOOL {
                let mut pid = 0;
                unsafe {
                    GetWindowThreadProcessId(h, Some(&mut pid));
                    // None is "visible" in there, not even an ordinary message.
                    if pid == std::process::id() && crate::win::apps::class_of(h) == "#32770" {
                        (*(to.0 as *mut Vec<isize>)).push(h.0 as isize);
                    }
                }
                TRUE
            }
            ASKS.store(true, SeqCst);
            let y = Yard::new("asks");
            let (f, into) = (y.file("а.txt", "новое"), y.0.join("Папка"));
            let old = y.file("Папка\\а.txt", "старое");
            let (files, there) = (vec![f.clone()], into.clone());
            let work = std::thread::spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                assert_eq!(within_a_disk(&files, &there), FOF_SILENT);
                run(Job::Move { files, into: there }, Desk { owner: 0, silent: false }, &Mutex::default());
            });
            let (start, mut asked) = (Instant::now(), 0);
            while !work.is_finished() {
                assert!(start.elapsed() < Duration::from_secs(20), "it waits for an answer that nobody can give");
                std::thread::sleep(Duration::from_millis(50));
                let mut all: Vec<isize> = Vec::new();
                let _ = unsafe { EnumWindows(Some(find), LPARAM(&raw mut all as isize)) };
                for h in all {
                    asked += 1;
                    let _ = unsafe { PostMessageW(Some(HWND(h as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
            }
            work.join().unwrap();
            assert!(asked > 0, "it asks");
            assert_eq!((std::fs::read_to_string(&f).unwrap(), std::fs::read_to_string(&old).unwrap()), ("новое".into(), "старое".into()));
        });
    }

    #[test]
    fn copies_stand_next_to_the_original() {
        let (y, d) = (Yard::new("twin"), Mutex::default());
        let f = y.file("отчёт.docx", "1");
        does(Job::Twin(vec![f.clone()]), &d);
        // Copied into the folder it is in already: the same, and not a question about replacing it by itself.
        does(Job::Copy { files: vec![f.clone()], into: y.0.clone() }, &d);
        assert_eq!(y.names(), ["отчёт копия 2.docx", "отчёт копия.docx", "отчёт.docx"]);
        does(Job::Alias(vec![f]), &d);
        assert!(y.names().contains(&"отчёт — ярлык.lnk".to_string()), "{:?}", y.names());
    }

    #[test]
    fn an_archive_is_made_and_taken_apart() {
        let (y, d) = (Yard::new("zip"), Mutex::default());
        // Names that other packers of Windows cannot write.
        let folder = y.0.join("Папка — ёж 🦔");
        y.file("Папка — ёж 🦔\\внутри\\отчёт.txt", "тот самый");
        std::fs::create_dir(folder.join("пусто")).unwrap();
        // A link back to the folder it is in would never end.
        let round = std::process::Command::new("cmd").args(["/c", "mklink", "/j", "кругом", "."]).current_dir(&folder).output().unwrap();
        assert!(round.status.success() && folder.join("кругом\\кругом\\пусто").is_dir());
        let note = y.file("письмо.txt", "привет");
        let r = does(Job::Pack(vec![folder.clone()]), &d);
        assert_eq!(r.made, [y.0.join("Папка — ёж 🦔.zip")]);
        // The folder is there still, so what comes out gets another name.
        std::fs::write(format!("{}:Zone.Identifier", r.made[0].display()), "[ZoneTransfer]\r\nZoneId=3").unwrap();
        let r = does(Job::Unpack(r.made[0].clone()), &d);
        let out = y.0.join("Папка — ёж 🦔 2");
        assert_eq!(r.made, std::slice::from_ref(&out));
        assert_eq!(std::fs::read_to_string(out.join("внутри\\отчёт.txt")).unwrap(), "тот самый");
        assert!(out.join("пусто").is_dir() && !out.join("кругом").exists());
        assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", out.join("внутри\\отчёт.txt").display())).unwrap().contains("ZoneId=3"), "Windows still knows that it is from the internet");
        does(Job::Undo, &d);
        assert!(!out.exists());
        // Out of the bin again, so that the test leaves nothing in there.
        does(Job::Redo, &d);
        assert!(out.join("пусто").is_dir());
        // Several files become one archive, and come out in one folder.
        let r = does(Job::Pack(vec![folder, note]), &d);
        assert_eq!(r.made, [y.0.join("Архив.zip")]);
        let r = does(Job::Unpack(r.made[0].clone()), &d);
        assert_eq!(r.made, [y.0.join("Архив")]);
        assert_eq!(std::fs::read_to_string(y.0.join("Архив\\письмо.txt")).unwrap(), "привет");
        // What is no archive says so and leaves nothing behind.
        let before = y.names();
        let r = run(Job::Unpack(y.file("не архив.zip", "просто текст")), DESK, &d);
        assert!(r.trouble.is_some_and(|t| t.len() > 60) && y.names().len() == before.len() + 1);
    }

    #[test]
    fn files_move_and_come_back() {
        let (y, d) = (Yard::new("move"), Mutex::default());
        let (f, into) = (y.file("а.txt", "1"), y.0.join("Папка"));
        y.file("Папка\\б.txt", "2");
        does(Job::Move { files: vec![f.clone()], into: into.clone() }, &d);
        assert!(!f.exists() && into.join("а.txt").exists());
        does(Job::Undo, &d);
        assert!(f.exists() && !into.join("а.txt").exists());
        // A whole folder with what is in it, as a copy.
        let other = y.0.join("Другая");
        std::fs::create_dir(&other).unwrap();
        let r = does(Job::Copy { files: vec![into.clone()], into: other.clone() }, &d);
        assert_eq!(r.made, [other.join("Папка")]);
        assert!(other.join("Папка\\б.txt").exists() && into.exists());
    }

    #[test]
    fn files_go_to_another_disk_and_come_back() {
        let y = Yard::new("far");
        // The folder this was built in is often on another disk than the one for temporary files.
        let far = std::env::current_exe().unwrap().parent().unwrap().join(format!("orchard-test-{}-far", std::process::id()));
        if disk_of(&far) == disk_of(&y.0) {
            return eprintln!("there is only one disk");
        }
        std::fs::create_dir_all(&far).unwrap();
        let far = Yard(far);
        let d = Mutex::default();
        let (f, folder) = (y.file("а.txt", "1"), y.0.join("Папка"));
        y.file("Папка\\внутри\\б.txt", "2");
        let r = does(Job::Move { files: vec![f.clone(), folder.clone()], into: far.0.clone() }, &d);
        assert_eq!(r.made, [far.0.join("а.txt"), far.0.join("Папка")]);
        assert_eq!((y.names().len(), std::fs::read_to_string(far.0.join("Папка\\внутри\\б.txt")).unwrap()), (0, "2".into()));
        does(Job::Undo, &d);
        assert_eq!((far.names().len(), std::fs::read_to_string(folder.join("внутри\\б.txt")).unwrap(), f.exists()), (0, "2".into(), true));
    }

    #[test]
    fn what_was_put_in_the_place_of_a_removed_file_is_not_taken_for_it() {
        let (y, d) = (Yard::new("bin-place"), Mutex::default());
        let f = y.file("а.txt", "старое");
        if bin_trouble(&f).is_some() {
            return eprintln!("no bin on this disk");
        }
        does(Job::Trash(vec![f.clone()]), &d);
        let removed = d.lock().unwrap().done[0].1.clone();
        // The user has made another one with this name since, and Windows cannot put the old one there.
        std::fs::create_dir(&f).unwrap();
        std::fs::write(f.join("новое.txt"), "новое").unwrap();
        run(Job::Undo, DESK, &d);
        assert!(d.lock().unwrap().undone.is_empty());
        run(Job::Redo, DESK, &d);
        assert!(f.join("новое.txt").exists(), "to do it again is not to remove what is new");
        // Out of the bin again, so that the test leaves nothing in there.
        std::fs::remove_dir_all(&f).unwrap();
        assert_eq!(take_back(&removed, DESK), Ok(Change::Made(vec![f.clone()])));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "старое");
    }

    #[test]
    fn what_is_removed_lies_in_the_bin() {
        let (y, d) = (Yard::new("bin"), Mutex::default());
        let f = y.file("важное.txt", "не потерять");
        y.file("Папка\\внутри.txt", "и это тоже");
        if bin_trouble(&f).is_some() {
            return eprintln!("no bin on this disk");
        }
        does(Job::Trash(vec![f.clone(), y.0.join("Папка")]), &d);
        assert!(y.names().is_empty());
        assert!(matches!(d.lock().unwrap().done[0].1.as_ref(), Change::Binned(v) if v.len() == 2), "both are in the bin and can be fetched");
        does(Job::Undo, &d);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "не потерять");
        assert_eq!(std::fs::read_to_string(y.0.join("Папка\\внутри.txt")).unwrap(), "и это тоже");
    }

    #[test]
    fn what_is_thrown_away_twice_is_no_trouble() {
        let (y, d) = (Yard::new("bin-twice"), Mutex::default());
        let f = y.file("а.txt", "1");
        if bin_trouble(&f).is_some() {
            return eprintln!("no bin on this disk");
        }
        // The key was pressed once more while Windows was still at it.
        let trash = || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            run(Job::Trash(vec![f.clone()]), DESK, &d).trouble
        };
        let both = std::thread::scope(|s| [s.spawn(trash), s.spawn(trash)].map(|t| t.join().unwrap()));
        assert_eq!((both, y.names().len(), d.lock().unwrap().done.len()), ([None, None], 0, 1));
        // Or right after that, before the window had heard of it.
        assert_eq!((trash(), d.lock().unwrap().done.len()), (None, 1));
        does(Job::Undo, &d);
        assert!(f.exists());
    }

    #[test]
    fn without_a_bin_nothing_is_removed() {
        // A share on the network has none; this one does not even exist.
        assert!(bin_trouble(Path::new("\\\\localhost\\нет\\файл.txt")).is_some());
        let d = Mutex::default();
        let r = run(Job::Trash(vec!["\\\\localhost\\нет\\файл.txt".into()]), DESK, &d);
        assert!(r.trouble.is_some() && d.lock().unwrap().done.is_empty());
    }

    #[test]
    fn the_name_of_a_copy_keeps_its_ending() {
        let y = Yard::new("names");
        y.file("a.txt", "");
        assert_eq!(free_name(&y.0, "a", ".txt"), "a 2.txt");
        assert_eq!(free_name(&y.0, "b", ".txt"), "b.txt");
        assert_eq!(parts_of(&y.0.join("a.txt")), ("a".into(), ".txt".into()));
    }
}
