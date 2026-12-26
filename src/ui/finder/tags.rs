//! Local Finder tags. The file itself, its alternate streams and its timestamps are never changed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use super::{Entry, Finder, t};
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::{Canvas, Rect, Rgba};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Grey,
}

impl Tag {
    pub const ALL: [Tag; 7] = [Self::Red, Self::Orange, Self::Yellow, Self::Green, Self::Blue, Self::Purple, Self::Grey];

    pub fn title(self) -> &'static str {
        match self {
            Self::Red => t("Красная", "Red"),
            Self::Orange => t("Оранжевая", "Orange"),
            Self::Yellow => t("Жёлтая", "Yellow"),
            Self::Green => t("Зелёная", "Green"),
            Self::Blue => t("Синяя", "Blue"),
            Self::Purple => t("Фиолетовая", "Purple"),
            Self::Grey => t("Серая", "Gray"),
        }
    }

    pub fn bit(self) -> u8 {
        1 << (self as u8)
    }

    pub(super) fn colour(self) -> Rgba {
        Rgba::hex([0xff534a, 0xff9f28, 0xffd532, 0x37c963, 0x3287ff, 0xb273e6, 0x999ba1][self as usize])
    }

    pub(super) fn dot(self) -> Arc<Bitmap> {
        static DOTS: LazyLock<[Arc<Bitmap>; 7]> = LazyLock::new(|| Tag::ALL.map(|tag| {
            let mut c = Canvas::new(40, 40);
            let r = Rect::new(6.0, 6.0, 28.0, 28.0);
            c.fill(r, 14.0, tag.colour());
            c.stroke(r, 14.0, 1.0, Rgba::BLACK.alpha(0.13));
            Arc::new(Bitmap::from_canvas(c))
        }));
        DOTS[self as usize].clone()
    }
}

/// A creation time from the directory listing helps tell a new file from an old one of the same name.
/// Unlike a last-write time it normally stays the same when a document is edited or renamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mark {
    created: u64,
    bits: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags(HashMap<PathBuf, Mark>);

impl Tags {
    pub fn bits(&self, file: &Entry) -> u8 {
        if self.0.is_empty() {
            return 0;
        }
        self.0.get(&file.path).filter(|m| m.created == file.created).map_or(0, |m| m.bits)
    }

    /// The check marks in the menu show what all selected files share.
    pub(super) fn selection(&self, files: &[Arc<Entry>]) -> (u8, bool) {
        if self.0.is_empty() || files.is_empty() {
            return (0, false);
        }
        let (mut common, mut any) = (0x7f, false);
        for f in files {
            let bits = self.bits(f);
            common &= bits;
            any |= bits != 0;
            if any && common == 0 {
                break;
            }
        }
        (common, any)
    }

    /// A mixed selection is given a colour first. Only the next click takes it away.
    pub fn toggle(&mut self, files: &[Arc<Entry>], tag: Option<Tag>) -> bool {
        let bit = tag.map_or(0, Tag::bit);
        let remove = bit != 0 && files.iter().all(|e| self.bits(e) & bit != 0);
        let mut changed = false;
        for e in files {
            let old = self.bits(e);
            let bits = if bit == 0 { 0 } else if remove { old & !bit } else { old | bit };
            if old == bits {
                continue;
            }
            if bits == 0 {
                self.0.remove(&e.path);
            } else {
                self.0.insert(e.path.clone(), Mark { created: e.created, bits });
            }
            changed = true;
        }
        changed
    }

    /// One UTF-8 line per item. Invalid or relative paths are ignored.
    pub fn parse(text: &str) -> Self {
        let mut tags = Self::default();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let mut fields = line.splitn(3, '\t');
            let (Some(bits), Some(created), Some(path)) = (fields.next(), fields.next(), fields.next()) else { continue };
            let (Ok(bits @ 1..=127), Ok(created)) = (bits.parse::<u8>(), created.parse::<u64>()) else { continue };
            let p = Path::new(path);
            if p.is_absolute() && p.file_name().is_some() && !path.chars().any(char::is_control) {
                tags.0.insert(p.into(), Mark { created, bits });
            }
        }
        tags
    }

    pub fn text(&self) -> String {
        use std::fmt::Write;
        let mut rows: Vec<_> = self.0.iter().collect();
        rows.sort_unstable_by(|a, b| a.0.as_os_str().cmp(b.0.as_os_str()));
        let mut text = String::new();
        for (path, mark) in rows {
            let Some(name) = path.to_str().filter(|n| !n.chars().any(char::is_control)) else { continue };
            let _ = writeln!(text, "{}\t{}\t{}", mark.bits, mark.created, name);
        }
        text
    }

    /// Reapply only the colours that changed in this Finder to the current
    /// profile. Another instance may have marked even the very same document.
    pub fn merge_edits(&mut self, old: &Self, new: &Self) {
        for (path, was) in &old.0 {
            if !new.0.contains_key(path)
                && let Some(live) = self.0.get_mut(path).filter(|m| m.created == was.created)
            {
                live.bits &= !was.bits;
                if live.bits == 0 { self.0.remove(path); }
            }
        }
        for (path, now) in &new.0 {
            let was = old.0.get(path).filter(|m| m.created == now.created).map_or(0, |m| m.bits);
            let changed = was ^ now.bits;
            if changed == 0 { continue; }
            let live = match self.0.get(path) {
                Some(m) if m.created == now.created => m.bits,
                // A stale edit of a replaced file cannot change its successor.
                Some(_) if was != 0 => continue,
                _ => 0,
            };
            let bits = (live & !changed) | (now.bits & changed);
            if bits == 0 {
                self.0.remove(path);
            } else {
                self.0.insert(path.clone(), Mark { created: now.created, bits });
            }
        }
    }

    /// Follow the names that Windows actually chose, including all descendants of a moved folder.
    /// A bulk move is indexed once instead of comparing every tag with every file.
    pub fn follow(tags: &mut Arc<Self>, favorites: &mut [PathBuf], paths: &[(PathBuf, PathBuf)]) -> (bool, bool) {
        if paths.is_empty() || tags.0.is_empty() && favorites.is_empty() {
            return (false, false);
        }
        let index = moves(paths);
        let moved = |path: &Path| moved(&index, path);
        let edits: Vec<_> = tags.0.keys().filter_map(|path| moved(path).map(|to| (path.clone(), to))).collect();
        let changed = !edits.is_empty();
        if changed {
            let tags = &mut Arc::make_mut(tags).0;
            let renamed: Vec<_> = edits.into_iter().filter_map(|(from, to)| Some((to, tags.remove(&from)?))).collect();
            tags.extend(renamed);
        }
        let mut pins = false;
        for path in favorites {
            if let Some(to) = moved(path) {
                *path = to;
                pins = true;
            }
        }
        (changed, pins)
    }
}

pub(super) fn moves(paths: &[(PathBuf, PathBuf)]) -> HashMap<&Path, &Path> {
    paths.iter().map(|(from, to)| (from.as_path(), to.as_path())).collect()
}

pub(super) fn moved(index: &HashMap<&Path, &Path>, path: &Path) -> Option<PathBuf> {
    for ancestor in path.ancestors() {
        if let Some(to) = index.get(ancestor) {
            let rest = path.strip_prefix(ancestor).ok()?;
            return Some(if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) });
        }
    }
    None
}

impl Finder {
    pub fn set_tags(&mut self, tags: Arc<Tags>) {
        if !Arc::ptr_eq(&self.tags, &tags) {
            self.tags = tags;
            self.menu_revision = self.menu_revision.wrapping_add(1);
            self.dirty.main = true;
        }
    }
}
