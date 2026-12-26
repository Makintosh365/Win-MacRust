//! All Finder windows share the same drive list. Looking up a label or
//! available bytes on a network drive can block for minutes. Never do that
//! on a window thread, the folder reader, or the graphics worker pool.

use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_NO_MEDIA_IN_DRIVE, ERROR_NOT_READY};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows::core::HSTRING;

use crate::ui::finder::{Drive, DriveKind, Space};

const INTERVAL: Duration = Duration::from_secs(12);
const SLOW: Duration = Duration::from_secs(4);
const COALESCE: Duration = Duration::from_millis(300);

/// Only a bitmap of the process's DOS devices. Does not open any volume.
fn letters(mask: u32) -> impl Iterator<Item = char> {
    (0..26u8).filter(move |i| mask & (1 << i) != 0).map(|i| (b'A' + i) as char)
}

fn pending(letter: char) -> Drive {
    Drive::new(letter, DriveKind::Other, "", "", Space::Reading)
}

pub(super) fn roots() -> impl Iterator<Item = Drive> {
    letters(unsafe { GetLogicalDrives() }).map(pending)
}

fn string(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&x| x == 0).unwrap_or(buf.len())])
}

fn probe(letter: char) -> Drive {
    // This method runs on a dedicated, one-shot thread. Do not change the
    // process-wide error mode or let empty card readers put up a dialog.
    let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, None) };
    let root = HSTRING::from(format!("{letter}:\\"));
    let kind = match unsafe { GetDriveTypeW(&root) } {
        2 => DriveKind::Removable,
        3 => DriveKind::Local,
        4 => DriveKind::Network,
        5 => DriveKind::Optical,
        6 => DriveKind::Ram,
        _ => DriveKind::Other,
    };
    let (mut free, mut total) = (0, 0);
    let room = unsafe { GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None) };
    let (mut label, mut fs) = ([0u16; 261], [0u16; 261]);
    let info = unsafe { GetVolumeInformationW(&root, Some(&mut label), None, None, None, Some(&mut fs)) };
    let space = match room {
        Ok(()) => Space::measured(free, total),
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Space::Denied,
        Err(e) if e.code() == ERROR_NO_MEDIA_IN_DRIVE.to_hresult()
            || matches!(kind, DriveKind::Removable | DriveKind::Optical) && e.code() == ERROR_NOT_READY.to_hresult() => Space::Empty,
        Err(_) if info.is_ok() => Space::Unknown,
        Err(_) => Space::Offline,
    };
    if info.is_ok() {
        Drive::new(letter, kind, &string(&label), &string(&fs), space)
    } else {
        Drive::new(letter, kind, "", "", space)
    }
}

/// At most one outstanding OS call per letter, even across a burst of F5s.
/// A drive removed and then replaced cannot inherit the old drive's result.
struct Request {
    started: Instant,
    stale: bool,
}

#[derive(Default)]
pub(super) struct Inventory {
    snapshot: Option<Arc<[Drive]>>,
    pending: [Option<Request>; 26],
    last: Option<Instant>,
    visible: bool,
    requested: bool,
    changed: bool,
    dirty: bool,
}

fn index(letter: char) -> usize {
    (letter as u8 - b'A') as usize
}

impl Inventory {
    pub fn snapshot(&self) -> Option<Arc<[Drive]>> {
        self.snapshot.clone()
    }

    pub fn refresh(&mut self) {
        self.requested = true;
    }

    pub fn device_changed(&mut self) {
        for request in self.pending.iter_mut().flatten() {
            request.stale = true;
        }
        self.changed = true;
    }

    /// The window pump already wakes at low frequency when idle. Do not add a
    /// timer, and only refresh usage periodically while the page is visible.
    fn due(&mut self, now: Instant, visible: bool) -> bool {
        let age = self.last.map_or(Duration::MAX, |t| now.duration_since(t));
        if visible && !self.visible { self.requested = true; }
        self.visible = visible;
        (self.changed || self.requested) && age >= COALESCE || visible && age >= INTERVAL || self.last.is_none()
    }

    pub fn poll(&mut self, visible: bool, tell: impl Fn(Drive) + Clone + Send + 'static) -> Option<Arc<[Drive]>> {
        let now = Instant::now();
        if self.due(now, visible) {
            let mask = unsafe { GetLogicalDrives() };
            self.scan(mask, now, |letter| {
                let tell = tell.clone();
                std::thread::Builder::new().name(format!("drive-{letter}")).spawn(move || tell(probe(letter))).is_ok()
            });
        }
        if visible { self.timeouts(now); }
        if std::mem::take(&mut self.dirty) { self.snapshot() } else { None }
    }

    fn scan(&mut self, mask: u32, now: Instant, mut start: impl FnMut(char) -> bool) {
        self.last = Some(now);
        self.requested = false;
        // A zero return from GetLogicalDrives is an API error. Keep known
        // letters and recover on the next refresh instead of losing selection.
        if mask == 0 && self.snapshot.is_some() {
            self.changed = false;
            return;
        }
        for (i, request) in self.pending.iter_mut().enumerate() {
            if let Some(q) = request {
                q.stale |= mask & (1 << i) == 0;
            }
        }
        self.changed = false;
        let old = self.snapshot.as_deref().unwrap_or_default();
        let mut next = Vec::with_capacity(mask.count_ones() as usize);
        for letter in letters(mask) {
            let mut drive = old.iter().find(|d| d.letter() == letter).cloned().unwrap_or_else(|| pending(letter));
            let slot = &mut self.pending[index(letter)];
            if slot.is_none() {
                if start(letter) {
                    *slot = Some(Request { started: now, stale: false });
                } else {
                    drive.space = Space::Offline;
                }
            }
            next.push(drive);
        }
        if self.snapshot.as_deref() != Some(&next) {
            self.snapshot = Some(next.into());
            self.dirty = true;
        }
    }

    pub fn answered(&mut self, drive: Drive) {
        let letter = drive.letter();
        let Some(request) = self.pending[index(letter)].take() else { return };
        let Some(all) = &mut self.snapshot else { return };
        let Some(i) = all.iter().position(|d| d.letter() == letter) else { return };
        if request.stale {
            self.requested = true;
        } else if all[i] != drive {
            Arc::make_mut(all)[i] = drive;
            self.dirty = true;
        }
    }

    fn timeouts(&mut self, now: Instant) {
        let Some(all) = &mut self.snapshot else { return };
        for i in 0..all.len() {
            let Some(request) = &self.pending[index(all[i].letter())] else { continue };
            if all[i].space != Space::Slow && now.duration_since(request.started) >= SLOW {
                Arc::make_mut(all)[i].space = Space::Slow;
                self.dirty = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(drives: &str) -> u32 {
        drives.chars().fold(0, |m, l| m | 1 << index(l))
    }

    fn ready(l: char) -> Drive {
        Drive::new(l, DriveKind::Local, "", "NTFS", Space::measured(10, 100))
    }

    #[test]
    fn list_all_letters_including_empty_and_mapped_drives() {
        let mut inventory = Inventory::default();
        let now = Instant::now();
        inventory.scan(mask("AZCF"), now, |l| l != 'F');
        let snapshot = inventory.snapshot().unwrap();
        assert_eq!(snapshot.iter().map(Drive::letter).collect::<String>(), "ACFZ");
        assert_eq!(snapshot[0].space, Space::Reading);
        assert_eq!(snapshot[2].space, Space::Offline);
        inventory.answered(ready('C'));
        inventory.answered(Drive::new('A', DriveKind::Removable, "", "", Space::Empty));
        inventory.answered(Drive::new('Z', DriveKind::Network, "", "", Space::Offline));
        let next = inventory.snapshot().unwrap();
        assert_eq!(next[0].space, Space::Empty);
        assert_eq!(next[1], ready('C'));
        assert_eq!(next[3].kind, DriveKind::Network);
        assert_eq!(snapshot[0].space, Space::Reading, "previous snapshot is immutable");
    }

    #[test]
    fn a_slow_disk_does_not_hold_up_others_and_never_queues_more_probes() {
        let mut inv = Inventory::default();
        let now = Instant::now();
        let mut requested = String::new();
        inv.scan(mask("CZ"), now, |l| { requested.push(l); true });
        inv.answered(ready('C'));
        inv.timeouts(now + SLOW);
        let all = inv.snapshot().unwrap();
        assert_eq!((all[0].space, all[1].space), (ready('C').space, Space::Slow));
        for n in 1..=12 {
            inv.scan(mask("CZ"), now + INTERVAL * n, |l| { requested.push(l); true });
            inv.answered(ready('C'));
        }
        assert_eq!(requested.chars().filter(|l| *l == 'Z').count(), 1);
        assert_eq!(requested.chars().filter(|l| *l == 'C').count(), 13);
        inv.answered(ready('Z'));
        assert_eq!(inv.snapshot().unwrap()[1].space, ready('Z').space);
    }

    #[test]
    fn a_reused_letter_cannot_receive_an_ejected_disks_answers() {
        let mut inv = Inventory::default();
        let now = Instant::now();
        inv.scan(mask("CD"), now, |_| true);
        inv.answered(ready('C'));
        inv.scan(mask("C"), now, |_| true);
        assert_eq!(inv.snapshot().unwrap().len(), 1);
        inv.scan(mask("CD"), now, |_| panic!("request still running"));
        inv.answered(ready('D'));
        assert_eq!(inv.snapshot().unwrap()[1].space, Space::Reading);
        assert!(inv.due(now + COALESCE, false));
        inv.scan(mask("CD"), now + COALESCE, |l| l == 'D');
        inv.answered(Drive::new('D', DriveKind::Removable, "Новый", "exFAT", Space::measured(50, 100)));
        assert_eq!(inv.snapshot().unwrap()[1].label, "Новый");
        inv.scan(0, now + SLOW, |_| false);
        assert_eq!(inv.snapshot().unwrap()[1].label, "Новый");
    }

    #[test]
    fn late_volume_reply_after_a_device_notification_does_not_replace_the_new_medium() {
        let mut inv = Inventory::default();
        let now = Instant::now();
        inv.scan(mask("F"), now, |_| true);
        inv.device_changed();
        inv.answered(ready('F'));
        assert_eq!(inv.snapshot().unwrap()[0].space, Space::Reading);
        inv.scan(mask("F"), now + COALESCE, |_| true);
        inv.answered(Drive::new('F', DriveKind::Optical, "", "", Space::Empty));
        assert_eq!(inv.snapshot().unwrap()[0].space, Space::Empty);
    }

    #[test]
    fn no_background_poll_without_visible_computer_but_device_changes_and_f5_recheck() {
        let mut inv = Inventory::default();
        let now = Instant::now();
        assert!(inv.due(now, false));
        inv.scan(mask("C"), now, |_| true);
        inv.answered(ready('C'));
        assert!(!inv.due(now + INTERVAL * 20, false));
        assert!(inv.due(now + INTERVAL * 21, true));
        let later = now + INTERVAL * 21;
        inv.scan(mask("C"), later, |_| true);
        inv.answered(ready('C'));
        assert!(!inv.due(later + SLOW, true));
        assert!(inv.due(later + INTERVAL, true));
        inv.scan(mask("C"), later + INTERVAL, |_| true);
        inv.refresh();
        assert!(!inv.due(later + INTERVAL, true));
        assert!(inv.due(later + INTERVAL + COALESCE, true));
        inv.scan(mask("C"), later + INTERVAL + COALESCE, |_| true);
        inv.device_changed();
        assert!(!inv.due(later + INTERVAL + COALESCE, false));
        assert!(inv.due(later + INTERVAL + 2 * COALESCE, false));
    }
}
