//! "Go to folder": the line with the path becomes a field, and what is typed or pasted there is where the window goes.
//! The Mac opens a panel of its own for this; here the path is already in its place, as in the Explorer.

use super::*;

#[derive(Default)]
pub(super) struct Address {
    pub field: Field,
    pub place: TextPlace,
}

impl Finder {
    pub(super) fn start_address(&mut self) {
        self.commit_rename();
        self.search.focus = false;
        let mut field = if self.on_computer() {
            Field::new(computer_name(), 0)
        } else {
            Field::new(&self.folder().to_string_lossy(), 0)
        };
        field.select_all();
        self.address = Some(Address { field, ..Address::default() });
        self.dirty.all = true;
    }

    pub(super) fn end_address(&mut self) {
        self.dirty.all |= self.address.take().is_some();
    }

    /// Enter was pressed there.
    pub(super) fn follow_address(&mut self) {
        let Some(a) = self.address.take() else { return };
        self.dirty.all = true;
        let text = a.field.text().trim().to_string();
        if computer_address(&text) {
            self.go(Path::new(COMPUTER));
        } else if !text.is_empty() && Path::new(&text) != self.folder() {
            self.acts.push(Act::GoTo(text));
        }
    }

    /// The line with the path. It is there for the field even when it is not shown otherwise.
    pub(super) fn has_path_bar(&self) -> bool {
        self.prefs.path_bar || self.address.is_some()
    }

    /// The line itself, on the window.
    pub(super) fn path_rect(&self) -> Rect {
        let b = self.body();
        Rect::new(b.x, b.bottom(), b.w, if self.has_path_bar() { PATH_BAR } else { 0.0 })
    }
}
