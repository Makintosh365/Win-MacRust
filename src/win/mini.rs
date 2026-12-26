//! Optional individual minimized windows between the folders and the Trash. Keep the order
//! in which they entered the Dock, even when the foreground program changes.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use super::worker::{self, News, Snapshot};
use super::{Desk, genie};
use crate::gfx::bitmap::Bitmap;
use crate::ui::dock::{Grip, Kind, Tile, miniature};

const PREFIX: &str = "orchard:window:";

pub fn is_key(key: &str) -> bool {
    key.starts_with(PREFIX)
}

/// Only for locating the target during an animation. Commands must check the full key in Host.
pub fn handle(key: &str) -> Option<isize> {
    key.strip_prefix(PREFIX)?.split_once(':')?.0.parse().ok()
}

struct Entry {
    window: isize,
    program: String,
    tile: Tile,
}

#[derive(Default)]
pub struct Host {
    entries: Vec<Entry>,
    serial: u64,
}

/// Only the effects thread touches the GPU. Its reply is discarded if the window was
/// restored or closed in the meantime, even when Windows reuses the same handle.
pub struct Request {
    pub window: isize,
    key: String,
    badge: Option<Arc<Bitmap>>,
    tell: isize,
    post: Sender<News>,
}

impl Request {
    pub fn ready(self, picture: Bitmap) {
        let icon = Arc::new(miniature(Some(&picture), self.badge.as_deref()));
        worker::send_news(&self.post, self.tell, News::Miniature(self.key, icon));
    }
}

impl Host {
    pub fn tiles(&self) -> impl Iterator<Item = Tile> + '_ {
        self.entries.iter().map(|e| e.tile.clone())
    }

    pub fn window(&self, key: &str) -> Option<isize> {
        self.entries.iter().find(|e| e.tile.key == key).map(|e| e.window)
    }

    pub fn receive(&mut self, key: &str, icon: Arc<Bitmap>) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|e| e.tile.key == key) else { return false };
        entry.tile.icon = Some(icon);
        true
    }

    fn sync(&mut self, seen: &Snapshot, enabled: bool, mut ask: impl FnMut(isize, &str, Option<Arc<Bitmap>>)) -> bool {
        let before = self.entries.len();
        if !enabled {
            self.entries.clear();
            return before > 0;
        }
        let hidden = || seen.apps.iter().flat_map(|app| app.windows.iter().filter(|w| w.minimized).map(move |w| (app, w)));
        // Keep the order of the surviving slots. A scan of all windows per slot
        // made showing the desktop quadratic in the number of minimized windows.
        let mut pending = HashMap::new();
        for (app, w) in hidden() {
            let name = if w.title.is_empty() {
                seen.looks.get(&app.id).map_or(app.id.as_str(), |l| l.name.as_str())
            } else {
                w.title.as_str()
            };
            pending.insert(w.hwnd, (app.id.as_str(), name));
        }
        let mut changed = false;
        self.entries.retain_mut(|e| {
            let Some(&(program, name)) = pending.get(&e.window) else { return false };
            if program != e.program {
                return false;
            }
            pending.remove(&e.window);
            if e.tile.name != name {
                e.tile.name = name.to_string();
                changed = true;
            }
            true
        });
        changed |= self.entries.len() != before;
        if pending.is_empty() {
            return changed;
        }
        // Minimized windows of one application share a placeholder until their images arrive.
        let mut frames = HashMap::new();
        for (app, w) in hidden() {
            let Some((_, name)) = pending.remove(&w.hwnd) else { continue };
            self.serial = self.serial.wrapping_add(1);
            let key = format!("{PREFIX}{}:{}", w.hwnd, self.serial);
            let badge = seen.looks.get(&app.id).and_then(|l| l.icon.clone());
            let icon = frames.entry(app.id.as_str()).or_insert_with(|| Arc::new(miniature(None, badge.as_deref()))).clone();
            ask(w.hwnd, &key, badge);
            let tile = Tile { key, name: name.to_string(), kind: Kind::Miniature, icon: Some(icon), running: false, count: 0, grip: Grip::Fixed };
            self.entries.push(Entry { window: w.hwnd, program: app.id.clone(), tile });
            changed = true;
        }
        changed
    }
}

impl Desk {
    pub(super) fn check_minis(&mut self) -> bool {
        self.minis.sync(&self.snapshot, self.settings.dock_windows, |window, key, badge| {
            if let Some(effects) = &self.genie {
                let request = Request { window, key: key.to_string(), badge, tell: self.dock_layer.id(), post: self.post.clone() };
                effects.send(genie::Ask::Miniature(request));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::apps::{Running, Window};

    #[test]
    fn a_minimized_group_shares_one_placeholder_and_survives_reordering_and_handle_reuse() {
        let mut host = Host::default();
        let mut s = Snapshot::default();
        let windows = (1..=1000).map(|hwnd| Window { hwnd, title: hwnd.to_string(), minimized: true }).collect();
        s.apps.push(Running { id: "app.exe".into(), windows });
        let mut requests = 0;
        assert!(host.sync(&s, true, |_, _, _| requests += 1));
        assert_eq!(requests, 1000);
        let first = host.entries[0].tile.icon.as_ref().unwrap();
        assert!(host.entries.iter().all(|e| Arc::ptr_eq(first, e.tile.icon.as_ref().unwrap())));
        let key = host.entries[0].tile.key.clone();
        s.apps[0].windows.reverse();
        s.apps[0].windows[0].title = "Renamed".into();
        assert!(host.sync(&s, true, |_, _, _| unreachable!()));
        assert_eq!(host.entries.last().unwrap().tile.name, "Renamed");
        assert_eq!(host.window(&key), Some(1));
        let reused = s.apps[0].windows.pop().unwrap();
        s.apps.push(Running { id: "another.exe".into(), windows: vec![reused] });
        assert!(host.sync(&s, true, |id, _, _| assert_eq!(id, 1)));
        assert_eq!(host.window(&key), None);
        assert_eq!(host.entries.len(), 1000);
        assert_eq!(host.entries[0].window, 2);
    }

    #[test]
    fn only_minimized_windows_get_slots_and_a_late_image_cannot_replace_a_new_one() {
        let mut host = Host::default();
        let mut s = Snapshot::default();
        let window = |hwnd, minimized| Window { hwnd, title: format!("Window {hwnd}"), minimized };
        s.apps.push(Running { id: "app.exe".into(), windows: vec![window(11, true), window(12, false), window(13, true)] });
        let mut asked = Vec::new();
        assert!(!host.sync(&s, false, |_, _, _| unreachable!()));
        assert!(host.sync(&s, true, |w, _, _| asked.push(w)));
        assert_eq!(asked, [11, 13]);
        let key = host.tiles().next().unwrap().key;
        assert_eq!(host.window(&key), Some(11));
        assert_eq!(handle(&key), Some(11));
        s.apps[0].windows.reverse();
        assert!(!host.sync(&s, true, |_, _, _| unreachable!()));
        assert_eq!(host.tiles().next().unwrap().key, key);
        s.apps[0].windows[2].minimized = false;
        assert!(host.sync(&s, true, |_, _, _| unreachable!()));
        assert_eq!(host.window(&key), None);
        s.apps[0].windows[2].minimized = true;
        assert!(host.sync(&s, true, |w, _, _| assert_eq!(w, 11)));
        let new_key = host.tiles().last().unwrap().key;
        assert_ne!(key, new_key);
        let b = Arc::new(miniature(None, None));
        assert!(!host.receive(&key, b.clone()));
        assert!(host.receive(&new_key, b));
        assert!(host.sync(&s, false, |_, _, _| unreachable!()));
        assert_eq!(host.tiles().count(), 0);
    }
}
