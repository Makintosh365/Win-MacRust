//! The three buttons of a window: red closes it, yellow puts it into the Dock, green gives it more room. The finder has
//! them on its own windows, and the menu bar for the window in front, whatever program it belongs to.

use super::sign::Sign;
use crate::gfx::canvas::Rgba;

/// What can be done with a window now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lights {
    pub close: bool,
    pub minimize: bool,
    pub zoom: bool,
    /// It fills the display: the green one leads back from there.
    pub full: bool,
}

impl Lights {
    pub fn alive(self, i: usize) -> bool {
        [self.close, self.minimize, self.zoom][i]
    }
}

pub const COLOURS: [u32; 3] = [0xff5158, 0xfbbf05, 0x2dbd4d];

/// A button is dark while it is held down: the red one falls from 253 to 185 (scene 147).
pub const HELD: f32 = 0.27;

/// The sign that shows as soon as the pointer is on any of them.
pub fn sign(i: usize, full: bool) -> Sign {
    [Sign::Shut, Sign::Shrink, if full { Sign::Gather } else { Sign::Spread }][i]
}

pub fn colour(i: usize, held: bool) -> Rgba {
    let c = Rgba::hex(COLOURS[i]);
    if held { c.mix(Rgba::BLACK, HELD) } else { c }
}
