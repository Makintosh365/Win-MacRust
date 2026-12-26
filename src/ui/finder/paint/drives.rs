//! The drive overview shares the Finder scene, clipping, type and scroll bar.
//! No file icons or thumbnails need to be fetched to draw it.

use super::*;

impl Finder {
    pub(super) fn paint_drives(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, col: &Colours) {
        let (body, cards, k) = (self.body(), self.cards(), b.k);
        let x = cards.left - body.x;
        let y = cards.top + 26.0;
        if y >= body.y - 12.0 && y <= body.bottom() {
            let title = t("Устройства и диски", "Devices and drives");
            let room = (body.w - 2.0 * x) * k;
            let size = if body.w < 240.0 { 14.0 } else { 17.0 };
            b.say(c, text, title, size, Weight::SemiBold, x * k, y * k, room, col.ink);
            if body.w > 354.0 && cards.count > 0 {
                let name = computer::drive_count(cards.count);
                let label = b.labels.fit(text, &name, 12.0 * k, Weight::Regular, 100.0 * k);
                c.words(&label, (body.w - x) * k - label.width, y * k, col.soft);
            }
        }
        if cards.count == 0 {
            let label = if self.drives.is_some() {
                t("Диски не найдены", "No drives found")
            } else {
                t("Поиск дисков…", "Looking for drives…")
            };
            let line = b.labels.fit(text, label, 14.0 * k, Weight::Regular, (body.w - 20.0) * k);
            c.words(&line, (body.w * k - line.width) * 0.5, body.cy() * k, col.soft);
        }
        for (i, drive) in self.drives().iter().enumerate() {
            let r = cards.card(i);
            if r.bottom() < body.y - 1.0 { continue; }
            if r.y > body.bottom() { break; }
            self.paint_drive(b, c, text, col, drive, r.shift(-body.x, 0.0));
        }
        let track = self.track(0).shift(-body.x, 0.0).scale(k);
        self.paint_bar(b, c, &self.current().scroll, body.h, self.scroll_most(0), track);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_drive(&self, b: &mut Cache, c: &mut Scene, text: &mut Text, col: &Colours, drive: &Drive, r: Rect) {
        let (k, dark) = (b.k, self.dark);
        let chosen = self.current().lead.as_deref() == Some(drive.path()) || self.takes() == Some(drive.path());
        let hover = matches!(self.pointer.over, Some(Spot::Drive(i)) if self.drives().get(i).is_some_and(|d| d.path() == drive.path()));
        let blue = Rgba::hex(if dark { 0x479cff } else { 0x1675ed });
        let alert = Rgba::hex(if dark { 0xff766c } else { 0xd33832 });
        let shade = if dark { Rgba::WHITE } else { Rgba::BLACK };
        let plate = if chosen && self.active { blue.alpha(if dark { 0.18 } else { 0.085 }) }
            else if hover || chosen { col.place } else { shade.alpha(if dark { 0.045 } else { 0.021 }) };
        c.pill(r.scale(k), 14.0 * k, plate, &mut b.corners);
        let edge = if chosen && self.active { blue } else if hover { shade.alpha(0.2) } else { col.line };
        c.stroke(r.scale(k), 14.0 * k, if chosen { 1.5 * k } else { line_width(k) }, edge);

        let compact = r.w < 246.0;
        let inset = if compact { 10.0 } else { 16.0 };
        let (x, right) = (r.x + inset, r.right() - inset);
        let width = right - x;
        let used = drive.space.used();
        let low = used.is_some_and(|p| p >= 0.9);
        let tint = match drive.kind {
            DriveKind::Removable => Rgba::hex(if dark { 0x3bd7ba } else { 0x008675 }),
            DriveKind::Network => Rgba::hex(if dark { 0xb099ff } else { 0x7253cd }),
            DriveKind::Optical => Rgba::hex(if dark { 0xc3c7d0 } else { 0x606574 }),
            _ => blue,
        };
        let side = if compact { 30.0 } else { 38.0 };
        let icon = Rect::new(x, r.y + 34.0 - side * 0.5, side, side).scale(k);
        c.pill(icon, side * 0.29 * k, tint.alpha(if dark { 0.16 } else { 0.10 }), &mut b.corners);
        c.sign(drive.kind.sign(), icon.cx(), icon.cy(), if compact { k } else { 1.24 * k }, tint);
        let start = x + side + if compact { 8.0 } else { 11.0 };
        let single = drive.label.is_empty() && drive.filesystem.is_empty();
        let (title_y, info_y) = (r.y + if single { 34.0 } else { 24.0 }, r.y + 44.0);
        let size = if compact { 13.0 } else { 14.0 };
        let suffix = format!(" ({}:)", drive.letter());
        let letter = b.labels.fit(text, &suffix, size * k, Weight::SemiBold, 54.0 * k);
        let label = b.labels.fit(text, drive.name(), size * k, Weight::SemiBold, ((right - start) * k - letter.width).max(0.0));
        c.words(&label, start * k, title_y * k, col.ink);
        c.words(&letter, start * k + label.width, title_y * k, col.ink);
        let info = match (drive.label.is_empty(), drive.filesystem.is_empty()) {
            (false, false) => format!("{} · {}", drive.kind.description(), drive.filesystem),
            (false, true) => drive.kind.description().into(),
            (true, false) => drive.filesystem.clone(),
            (true, true) => String::new(),
        };
        b.say(c, text, &info, 12.0, Weight::Regular, start * k, info_y * k, (right - start) * k, col.soft);
        let caption = drive.space.caption();
        if let Some(part) = used {
            let bar = Rect::new(x, r.y + 66.0, width, 6.0).scale(k);
            c.pill(bar, 3.0 * k, col.line, &mut b.corners);
            if part > 0.0 {
                let filled = Rect::new(bar.x, bar.y, (bar.w * part as f32).max(1.0), bar.h);
                c.pill(filled, 3.0 * k, if low { alert } else { blue }, &mut b.corners);
            }
            let pct = format!("{} {}", t("Занято", "Used"), drive.space.percentage());
            let pct = b.labels.fit(text, &pct, 11.5 * k, Weight::SemiBold, width * k);
            let caption = b.labels.fit(text, &caption, 12.0 * k, Weight::Regular, width * k);
            let ink = if low { alert } else { col.soft };
            if compact {
                if let Space::Ready { free, total } = drive.space {
                    let line = format!("{} {}", computer::capacity(free.min(total)), t("свободно", "free"));
                    b.say(c, text, &line, 12.0, Weight::Regular, x * k, (r.y + 91.0) * k, width * k, col.ink);
                    let total = format!("{} {}", t("Всего", "Total"), computer::capacity(total));
                    let tw = b.say(c, text, &total, 12.0, Weight::Regular, x * k, (r.y + 112.0) * k, width * k, col.soft);
                    let value = b.labels.fit(text, &drive.space.percentage(), 11.5 * k, Weight::SemiBold, width * k);
                    if tw + value.width + 6.0 * k <= width * k {
                        c.words(&value, right * k - value.width, (r.y + 112.0) * k, ink);
                    }
                }
            } else {
                c.words(&caption, x * k, (r.y + 90.0) * k, col.ink);
                if caption.width + pct.width + 10.0 * k < width * k {
                    c.words(&pct, right * k - pct.width, (r.y + 90.0) * k, ink);
                } else {
                    let value = b.labels.fit(text, &drive.space.percentage(), 11.5 * k, Weight::SemiBold, width * k);
                    if caption.width + value.width + 6.0 * k <= width * k {
                        c.words(&value, right * k - value.width, (r.y + 90.0) * k, ink);
                    }
                }
            }
        } else {
            let cy = r.bottom() - 28.0;
            let dot = Rect::new(x, cy - 3.0, 6.0, 6.0);
            let colour = match drive.space {
                Space::Reading => blue,
                Space::Empty | Space::Unknown => col.faint,
                _ => Rgba::hex(if dark { 0xffb345 } else { 0xcb7700 }),
            };
            c.pill(dot.scale(k), 3.0 * k, colour, &mut b.corners);
            b.say(c, text, &caption, 12.5, Weight::Regular, (x + 13.0) * k, cy * k, (width - 13.0) * k, col.soft);
        }
    }
}
