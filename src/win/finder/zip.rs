//! Archives. The .NET that comes with Windows writes and reads them, in a hidden PowerShell: its names are in Unicode,
//! while `tar.exe` breaks down on some and the Explorer refuses them. What is made lies in the folder for temporary files
//! until it is finished; from there Windows moves it into its place, like everything else.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::ui::t;

/// The first line of the list is the archive, the second the folder the names are seen from, the third how many names
/// there are. Then come these and all links that are left out.
const PACK: &str = r#"
$l = [IO.File]::ReadAllLines($env:ORCHARD_LIST)
$z = [IO.Compression.ZipFile]::Open($l[0], 'Create', [Text.Encoding]::UTF8)
$n = [int]$l[2] + 3
$links = New-Object 'Collections.Generic.HashSet[string]'
for ($i = $n; $i -lt $l.Length; $i++) { [void]$links.Add($l[$i]) }
function Put($path, $name) {
  if ([IO.Directory]::Exists($path)) {
    if ($links.Contains($path)) { return }
    $in = @([IO.Directory]::GetFileSystemEntries($path))
    if ($in.Count -eq 0) { [void]$z.CreateEntry($name + '/') }
    foreach ($p in $in) { Put $p ($name + '/' + [IO.Path]::GetFileName($p)) }
  } else {
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z, $path, $name, 'Optimal')
  }
}
try { for ($i = 3; $i -lt $n; $i++) { Put ([IO.Path]::Combine($l[1], $l[$i])) $l[$i] } } finally { $z.Dispose() }
"#;

/// The archive and the folder for what is in it. Names in archives of the Explorer are in the old letters of the system.
const UNPACK: &str = r#"
$l = [IO.File]::ReadAllLines($env:ORCHARD_LIST)
$old = [Text.Encoding]::GetEncoding([Globalization.CultureInfo]::CurrentCulture.TextInfo.OEMCodePage)
[IO.Compression.ZipFile]::ExtractToDirectory($l[0], $l[1], $old)
"#;

/// A new folder that goes with everything in it.
struct Draft(PathBuf);

impl Draft {
    fn new() -> std::io::Result<Draft> {
        static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("orchard-zip-{}-{n}", std::process::id()));
        std::fs::create_dir(&dir)?;
        Ok(Draft(dir))
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        // Made above and filled only by us.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(script: &str, draft: &Draft, lines: &[String]) -> Result<(), String> {
    let failed = |why: String| format!("{} {why}", t("Архив не получился.", "The archive could not be handled."));
    let list = draft.0.join("list.txt");
    std::fs::write(&list, lines.join("\r\n")).map_err(|e| failed(e.to_string()))?;
    let root = PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into()));
    let head = "$ErrorActionPreference = 'Stop'\n[Console]::OutputEncoding = [Text.Encoding]::UTF8\ntry {\nAdd-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem\n";
    // The innermost reason says the most.
    let tail = "\n} catch { $e = $_.Exception; while ($e.InnerException) { $e = $e.InnerException }; [Console]::Out.Write($e.Message); exit 1 }";
    let out = Command::new(root.join("System32\\WindowsPowerShell\\v1.0\\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", &format!("{head}{script}{tail}")])
        // The names go through a file and not through the words of the command, where they could mean something.
        .env("ORCHARD_LIST", &list)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .map_err(|e| failed(e.to_string()))?;
    let _ = std::fs::remove_file(&list);
    if out.status.success() { Ok(()) } else { Err(failed(String::from_utf8_lossy(&out.stdout).trim().to_string())) }
}

/// The folders in these that are only links to others: with what is behind them an archive might never end. A folder that a
/// cloud looks after has the same mark on it, but is one like any other: left out it would be missing without a word.
fn links_in(files: &[PathBuf]) -> Vec<String> {
    let mut links = Vec::new();
    let mut todo = files.to_vec();
    while let Some(p) = todo.pop() {
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.is_symlink() => links.push(p.to_string_lossy().into_owned()),
            Ok(m) if m.is_dir() => todo.extend(std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path())),
            _ => {}
        }
    }
    links
}

/// Packs files that are in one folder, and hands the archive over before it goes.
pub fn pack<T>(files: &[PathBuf], then: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    let draft = Draft::new().map_err(|e| e.to_string())?;
    let archive = draft.0.join("new.zip");
    let folder = files.first().and_then(|f| f.parent()).ok_or("")?;
    let names: Vec<String> = files.iter().filter_map(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
    let head = [archive.to_string_lossy().into_owned(), folder.to_string_lossy().into_owned(), names.len().to_string()];
    let lines: Vec<String> = head.into_iter().chain(names).chain(links_in(files)).collect();
    run(PACK, &draft, &lines)?;
    then(&archive)
}

/// Unpacks an archive and hands over what was in it: one thing as it is, several in a folder called `name`.
pub fn unpack<T>(archive: &Path, name: &str, then: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    let draft = Draft::new().map_err(|e| e.to_string())?;
    let into = draft.0.join("in").join(name);
    std::fs::create_dir_all(&into).map_err(|e| e.to_string())?;
    run(UNPACK, &draft, &[archive, &into].map(|p| p.to_string_lossy().into_owned()))?;
    mark(archive, &into);
    let mut top = std::fs::read_dir(&into).map_err(|e| e.to_string())?.flatten().map(|e| e.path());
    match (top.next(), top.next()) {
        (Some(one), None) => then(&one),
        _ => then(&into),
    }
}

/// Windows warns of programs from the internet by a note that lies next to the file. The files of an archive get the one
/// of the archive, as they do from the Explorer.
fn mark(archive: &Path, folder: &Path) {
    let note = |p: &Path| {
        let mut s = p.as_os_str().to_os_string();
        s.push(":Zone.Identifier");
        PathBuf::from(s)
    };
    let Ok(text) = std::fs::read(note(archive)) else { return };
    let mut todo = vec![folder.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                todo.push(e.path());
            } else {
                let _ = std::fs::write(note(&e.path()), &text);
            }
        }
    }
}
