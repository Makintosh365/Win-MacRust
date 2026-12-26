//! The only persistent change is one ordinary shortcut in this user's Startup folder.
//! A different shortcut with the same name is never replaced or removed.

use std::io;
use std::path::{Path, PathBuf};

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
use windows::Win32::UI::Shell::{FOLDERID_Startup, IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface, w};

use super::super::{plain, reader};
use crate::ui::t;
use crate::win::apps;

const NAME: &str = "Orchard Finder.lnk";
const DESCRIPTION: &str = "Orchard Finder (Win+E)";
const MODE: &str = "--finder-service";

fn link() -> io::Result<PathBuf> {
    let dir = reader::known_folder(&FOLDERID_Startup)
        .ok_or_else(|| io::Error::other(t("Не найдена папка автозагрузки.", "The Startup folder is unavailable.")))?;
    Ok(dir.join(NAME))
}

fn owns(path: &Path) -> bool {
    if path.is_symlink() {
        return false;
    }
    let Some((link, target)) = apps::shortcut(path) else { return false };
    let (mut description, mut args) = ([0u16; 256], [0u16; 256]);
    unsafe {
        if link.GetDescription(&mut description).is_err() || link.GetArguments(&mut args).is_err() {
            return false;
        }
    }
    let eq = |v: &[u16], s: &str| v.iter().copied().take_while(|c| *c != 0).eq(s.encode_utf16());
    !target.is_empty() && eq(&description, DESCRIPTION) && eq(&args, MODE)
}

fn save(path: &Path, program: &Path) -> windows::core::Result<()> {
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shortcut.SetPath(&HSTRING::from(program.as_os_str()))?;
        shortcut.SetArguments(w!("--finder-service"))?;
        shortcut.SetDescription(w!("Orchard Finder (Win+E)"))?;
        if let Some(dir) = program.parent() {
            shortcut.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        shortcut.cast::<IPersistFile>()?.Save(&HSTRING::from(path.as_os_str()), true)
    }
}

/// Write the complete link before publishing it. A partly written shortcut must never launch the full desktop.
fn change(path: &Path, program: Option<&Path>) -> io::Result<()> {
    let exists = path.try_exists()?;
    if path.is_symlink() || (exists && !owns(path)) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            t(
                "Ярлык «Orchard Finder» в автозагрузке принадлежит другой программе. Он сохранён.",
                "A different Orchard Finder shortcut is in Startup. It was left untouched.",
            ),
        ));
    }
    let Some(exe) = program else {
        return if exists { std::fs::remove_file(path) } else { Ok(()) };
    };
    if exists && apps::path_in(path).is_some_and(|p| Path::new(&p).as_os_str().eq_ignore_ascii_case(exe.as_os_str())) {
        return Ok(());
    }
    let tmp = path.with_file_name(format!("Orchard Finder.{}.tmp", std::process::id()));
    std::fs::File::create_new(&tmp)?;
    let result = (|| {
        save(&tmp, exe).map_err(io::Error::other)?;
        if !owns(&tmp) || !apps::path_in(&tmp).is_some_and(|p| Path::new(&p).as_os_str().eq_ignore_ascii_case(exe.as_os_str())) {
            return Err(io::Error::other(t("Не удалось проверить ярлык.", "Could not verify the shortcut.")));
        }
        if exists {
            std::fs::rename(&tmp, path)
        } else {
            // MoveFileW won't overwrite another program if it got here first.
            unsafe { windows::Win32::Storage::FileSystem::MoveFileW(&HSTRING::from(tmp.as_os_str()), &HSTRING::from(path.as_os_str())) }
                .map_err(io::Error::other)
        }
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub(super) fn set(on: bool) -> Result<(), String> {
    let update = || -> io::Result<()> {
        let path = link()?;
        let exe = if on { Some(plain(&std::env::current_exe()?)) } else { None };
        change(&path, exe.as_deref())
    };
    update().map_err(|e| format!("{}\n{e}", t("Не удалось изменить автозапуск Finder.", "Could not change Finder startup.")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    #[test]
    fn only_our_own_verified_link_can_be_updated_or_removed() {
        let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("orchard-login-{} Папка", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        // Windows runners often spell TEMP with an 8.3 alias. A shell link returns
        // the expanded path, as does the application's current_exe at startup.
        let dir = plain(&dir.canonicalize().unwrap());
        let link = dir.join(NAME);
        let program = dir.join("новый Finder.exe");
        std::fs::write(&program, b"test").unwrap();
        change(&link, None).unwrap();
        std::fs::write(&link, b"another app").unwrap();
        assert!(change(&link, Some(&program)).is_err());
        assert!(change(&link, None).is_err());
        assert_eq!(std::fs::read(&link).unwrap(), b"another app");
        std::fs::remove_file(&link).unwrap();
        change(&link, Some(&program)).unwrap();
        assert!(owns(&link));
        assert_eq!(Path::new(&apps::path_in(&link).unwrap()), program);
        let first = std::fs::read(&link).unwrap();
        change(&link, Some(&program)).unwrap();
        assert_eq!(std::fs::read(&link).unwrap(), first);
        let newer = dir.join("updated.exe");
        std::fs::write(&newer, b"test").unwrap();
        change(&link, Some(&newer)).unwrap();
        assert_eq!(Path::new(&apps::path_in(&link).unwrap()), newer);
        change(&link, None).unwrap();
        assert!(!link.exists());
        std::fs::remove_file(program).unwrap();
        std::fs::remove_file(newer).unwrap();
        std::fs::remove_dir(dir).unwrap();
        if init.is_ok() {
            unsafe { CoUninitialize() };
        }
    }
}
