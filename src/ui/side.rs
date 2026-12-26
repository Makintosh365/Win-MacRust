//! The edges of a display at which the Dock can stand.
//!
//! Everything about the Dock is worked out as if it lay along the lower edge: `x` goes along the row and `y` falls
//! towards the edge. At the other edges the same row is turned, and only here is known how. Pictures and letters stay
//! upright: just their places are turned.

use crate::gfx::canvas::Rect;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    Left,
    #[default]
    Bottom,
    Right,
}

impl Side {
    pub const ALL: [Side; 3] = [Side::Left, Side::Bottom, Side::Right];

    /// Whether the icons stand one above the other.
    pub fn is_upright(self) -> bool {
        self != Side::Bottom
    }

    /// The word for it in the settings.
    pub fn word(self) -> &'static str {
        ["left", "bottom", "right"][self as usize]
    }
}

/// How the row lies on a display.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    pub side: Side,
    /// The size of the display.
    pub screen: (f32, f32),
    /// Where a row at the side begins, below the menu bar.
    pub top: f32,
}

impl Turn {
    /// The same without a display: only the directions count.
    pub fn plain(side: Side) -> Turn {
        Turn { side, screen: (0.0, 0.0), top: 0.0 }
    }

    /// The display as the row sees it: how much room there is along the row, and where the edge is.
    pub fn room(&self) -> (f32, f32) {
        match self.side {
            Side::Bottom => self.screen,
            _ => (self.screen.1 - self.top, self.screen.0),
        }
    }

    /// A point of the display as a point of the row.
    pub fn lay(&self, (x, y): (f32, f32)) -> (f32, f32) {
        match self.side {
            Side::Bottom => (x, y),
            Side::Left => (y - self.top, self.screen.0 - x),
            Side::Right => (y - self.top, x),
        }
    }

    /// And back.
    pub fn stand(&self, (x, y): (f32, f32)) -> (f32, f32) {
        match self.side {
            Side::Bottom => (x, y),
            Side::Left => (self.screen.0 - y, x + self.top),
            Side::Right => (y, x + self.top),
        }
    }

    /// A rectangle of the row on the display.
    pub fn stand_rect(&self, r: Rect) -> Rect {
        match self.side {
            Side::Bottom => r,
            Side::Left => Rect::new(self.screen.0 - r.bottom(), r.x + self.top, r.h, r.w),
            Side::Right => Rect::new(r.y, r.x + self.top, r.h, r.w),
        }
    }

    pub fn lay_rect(&self, r: Rect) -> Rect {
        match self.side {
            Side::Bottom => r,
            Side::Left => Rect::new(r.y - self.top, self.screen.0 - r.right(), r.h, r.w),
            Side::Right => Rect::new(r.y - self.top, r.x, r.h, r.w),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_there_and_back_changes_nothing() {
        for side in Side::ALL {
            let t = Turn { side, screen: (1440.0, 900.0), top: 28.0 };
            let (p, r) = ((130.0, 40.0), Rect::new(130.0, 40.0, 20.0, 7.0));
            assert_eq!((t.stand(t.lay(p)), t.stand_rect(t.lay_rect(r))), (p, r), "{side:?}");
            // The corners of a rectangle are where the points are.
            let (a, b) = (t.stand((r.x, r.y)), t.stand((r.right(), r.bottom())));
            let s = t.stand_rect(r);
            assert_eq!((a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)), (s.x, s.y, s.right(), s.bottom()), "{side:?}");
        }
    }

    #[test]
    fn down_is_towards_the_edge() {
        let at = |side: Side, p| Turn { side, screen: (1440.0, 900.0), top: 28.0 }.lay(p);
        assert_eq!(at(Side::Left, (0.0, 28.0)), (0.0, 1440.0));
        assert_eq!(at(Side::Right, (1440.0, 900.0)), (872.0, 1440.0));
        assert_eq!(at(Side::Bottom, (3.0, 900.0)), (3.0, 900.0));
    }
}
