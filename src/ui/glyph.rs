//! The small one-colour signs of the menu bar and Control Center, drawn from outlines so that they are crisp at any scaling.

use tiny_skia::{FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use crate::gfx::canvas::{Canvas, Rgba};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glyph {
    /// The M at the left of the menu bar.
    Logo,
    Search,
    Controls,
    /// Signal from 0 to 3; `None` is switched off or not connected.
    Wifi(Option<u8>),
    /// Wi-Fi with the same signal, but no way into the internet.
    WifiLost(u8),
    /// A network over a cable, and whether it leads into the internet.
    Wired(bool),
    /// No network at all.
    Unwired,
    /// Loudness from 0 to 3; `None` is muted.
    Volume(Option<u8>),
    /// Charge from 0 to 1, and whether it is charging.
    Battery(f32, bool),
    Check,
    Chevron,
    Bluetooth,
    /// A thing that calls out to what is near it.
    Share,
    Moon,
    /// Light and dark halves.
    Contrast,
    /// A camera in a frame.
    Shot,
    /// All windows at a glance.
    Overview,
    /// One window, and small ones waiting next to it.
    Stage,
    /// A picture that goes to another screen.
    Cast,
    Sun,
    /// The speaker of `Volume` without its waves.
    Speaker,
    Loudspeaker,
    Headphones,
    Screen,
    Note,
    Previous,
    Play,
    Pause,
    Next,
    Plus,
    /// All programs: nine little tiles.
    Apps,
    Folder,
    /// Four tiles, for things that are sorted into groups.
    Grid,
    Gear,
    Page,
    Equals,
}

impl Glyph {
    /// Width and height in points.
    pub fn size(self) -> (f32, f32) {
        match self {
            Glyph::Logo => (16.0, 16.0 * super::art::MARK_ASPECT),
            Glyph::Search => (15.0, 15.0),
            Glyph::Controls => (17.0, 15.0),
            Glyph::Wifi(_) => (18.0, 14.0),
            Glyph::WifiLost(_) => (20.0, 14.0),
            Glyph::Wired(_) | Glyph::Unwired => (21.0, 14.0),
            Glyph::Volume(_) => (19.0, 14.0),
            Glyph::Battery(..) => (26.0, 12.0),
            Glyph::Check => (10.0, 10.0),
            Glyph::Chevron => (7.0, 12.0),
            Glyph::Bluetooth => (12.0, 19.0),
            Glyph::Share => (22.0, 16.0),
            Glyph::Moon => (17.0, 17.0),
            Glyph::Contrast => (18.0, 18.0),
            Glyph::Shot => (24.0, 20.0),
            Glyph::Overview => (25.0, 18.0),
            Glyph::Stage => (22.0, 16.0),
            Glyph::Cast => (24.0, 20.0),
            Glyph::Sun => (16.0, 16.0),
            Glyph::Speaker => (8.0, 14.0),
            Glyph::Loudspeaker => (13.0, 18.0),
            Glyph::Headphones => (18.0, 17.0),
            Glyph::Screen => (20.0, 17.0),
            Glyph::Note => (14.0, 17.0),
            Glyph::Previous | Glyph::Next => (22.0, 13.0),
            Glyph::Play => (15.0, 18.0),
            Glyph::Pause => (14.0, 17.0),
            Glyph::Plus => (20.0, 20.0),
            Glyph::Apps => (20.0, 20.0),
            Glyph::Folder => (24.0, 20.0),
            Glyph::Grid => (20.0, 20.0),
            Glyph::Gear => (20.0, 20.0),
            Glyph::Page => (16.0, 20.0),
            Glyph::Equals => (16.0, 12.0),
        }
    }

    pub fn draw(self, c: &mut Canvas, cx: f32, cy: f32, k: f32, color: Rgba) {
        let (w, h) = self.size();
        let (pw, ph) = ((w * k).ceil() as u32 + 2, (h * k).ceil() as u32 + 2);
        let Some(mut map) = Pixmap::new(pw, ph) else { return };
        let mut pen = Pen { map: &mut map, at: Transform::from_scale(k, k).post_translate(1.0, 1.0), alpha: 1.0 };
        self.outline(&mut pen);
        let mask: Vec<u8> = map.pixels().iter().map(|p| p.alpha()).collect();
        c.mask((cx - w * k * 0.5).round() as i32 - 1, (cy - h * k * 0.5).round() as i32 - 1, pw as usize, &mask, color);
    }

    fn outline(self, p: &mut Pen) {
        match self {
            Glyph::Logo => p.fill(|b| super::art::monogram(b, 0.0, 0.0, self.size().0)),
            Glyph::Search => {
                p.ring(6.2, 6.2, 4.9, 1.6);
                p.line(1.9, true, |b| {
                    b.move_to(10.0, 10.0);
                    b.line_to(13.7, 13.7);
                });
            }
            Glyph::Controls => {
                // Two switches: the upper one off, the lower one on.
                p.line(1.35, false, |b| capsule(b, 0.8, 0.9, 15.4, 5.6));
                p.disc(3.7, 3.7, 1.75);
                p.fill(|b| {
                    capsule(b, 0.2, 8.3, 16.6, 6.6);
                    b.push_circle(13.3, 11.6, 1.95);
                });
            }
            Glyph::Wifi(level) => waves(p, level),
            Glyph::WifiLost(level) => {
                waves(p, Some(level));
                // The mark stands where the waves go to the right, with some room around it.
                p.erase(|b| upright(b, 15.7, 3.6, 14.4, 5.4));
                p.fill(|b| upright(b, 15.7, 4.6, 10.4, 1.9));
                p.disc(15.7, 12.5, 1.15);
            }
            Glyph::Wired(online) => {
                brackets(p);
                if online {
                    p.fill(|b| [6.9, 10.5, 14.1].iter().for_each(|x| b.push_circle(*x, 7.0, 1.15)));
                } else {
                    p.fill(|b| upright(b, 10.5, 2.4, 8.4, 1.9));
                    p.disc(10.5, 10.9, 1.15);
                }
            }
            Glyph::Unwired => {
                brackets(p);
                p.fill(|b| [6.9, 10.5, 14.1].iter().for_each(|x| b.push_circle(*x, 7.0, 1.15)));
                // Struck through, with a clear line on both sides of the stroke.
                p.erase(|b| slash(b, 2.3));
                p.fill(|b| slash(b, 0.75));
            }
            Glyph::Speaker => p.fill(speaker),
            Glyph::Volume(level) => {
                p.fill(speaker);
                match level {
                    None => p.line(1.4, true, |b| {
                        b.move_to(11.0, 4.4);
                        b.line_to(16.2, 9.6);
                        b.move_to(16.2, 4.4);
                        b.line_to(11.0, 9.6);
                    }),
                    Some(l) => {
                        for i in 1..=3u8 {
                            p.alpha = if l >= i { 1.0 } else { 0.32 };
                            p.line(1.45, true, |b| side_arc(b, 7.6, 7.0, 0.6 + 2.9 * i as f32));
                        }
                        p.alpha = 1.0;
                    }
                }
            }
            Glyph::Battery(charge, charging) => {
                p.alpha = 0.42;
                p.line(1.1, false, |b| round_rect(b, 0.6, 0.6, 21.8, 10.8, 3.6));
                p.fill(|b| {
                    b.move_to(23.7, 4.1);
                    b.quad_to(25.5, 4.6, 25.5, 6.0);
                    b.quad_to(25.5, 7.4, 23.7, 7.9);
                    b.close();
                });
                p.alpha = 1.0;
                let w = (18.6 * charge.clamp(0.0, 1.0)).max(1.6);
                p.fill(|b| round_rect(b, 2.2, 2.2, w, 7.6, 2.2f32.min(w * 0.5)));
                if charging {
                    p.erase(|b| bolt(b, 1.35));
                    p.fill(|b| bolt(b, 1.0));
                }
            }
            Glyph::Check => p.line(1.6, true, |b| {
                b.move_to(1.6, 5.4);
                b.line_to(4.0, 8.0);
                b.line_to(8.6, 1.8);
            }),
            Glyph::Chevron => p.line(1.7, true, |b| {
                b.move_to(1.3, 1.6);
                b.line_to(5.6, 6.0);
                b.line_to(1.3, 10.4);
            }),
            Glyph::Bluetooth => p.line(1.55, true, |b| {
                b.move_to(1.6, 5.4);
                b.line_to(10.0, 13.6);
                b.line_to(5.8, 17.6);
                b.line_to(5.8, 1.4);
                b.line_to(10.0, 5.4);
                b.line_to(1.6, 13.6);
            }),
            Glyph::Share => {
                p.disc(11.0, 8.0, 2.5);
                for (r, a) in [(5.8, 1.0), (9.6, 0.75)] {
                    p.alpha = a;
                    p.line(1.6, true, |b| side_arc(b, 11.0, 8.0, r));
                    p.line(1.6, true, |b| {
                        for i in 0..=20 {
                            let a = (138.0 + 84.0 * i as f32 / 20.0f32).to_radians();
                            let (x, y) = (11.0 + r * a.cos(), 8.0 + r * a.sin());
                            if i == 0 { b.move_to(x, y) } else { b.line_to(x, y) }
                        }
                    });
                }
                p.alpha = 1.0;
            }
            Glyph::Moon => {
                p.disc(8.2, 8.8, 7.4);
                p.erase(|b| b.push_circle(12.0, 5.0, 6.6));
            }
            Glyph::Contrast => {
                p.ring(9.0, 9.0, 7.6, 1.7);
                p.fill(|b| {
                    for i in 0..=24 {
                        let a = (-90.0 + 180.0 * i as f32 / 24.0f32).to_radians();
                        let (x, y) = (9.0 + 4.6 * a.cos(), 9.0 + 4.6 * a.sin());
                        if i == 0 { b.move_to(x, y) } else { b.line_to(x, y) }
                    }
                    b.close();
                });
            }
            Glyph::Shot => {
                p.alpha = 0.72;
                p.line(1.6, true, |b| {
                    for (x, y, dx, dy) in [(1.2, 1.2, 1.0, 1.0), (22.8, 1.2, -1.0, 1.0), (1.2, 18.8, 1.0, -1.0), (22.8, 18.8, -1.0, -1.0)] {
                        b.move_to(x, y + 4.4 * dy);
                        b.line_to(x, y);
                        b.line_to(x + 4.4 * dx, y);
                    }
                });
                p.alpha = 1.0;
                p.fill(|b| {
                    round_rect(b, 5.6, 6.4, 12.8, 8.8, 2.2);
                });
                p.fill(|b| round_rect(b, 9.6, 4.8, 4.8, 3.0, 1.2));
                p.erase(|b| b.push_circle(12.0, 10.8, 2.9));
                p.disc(12.0, 10.8, 1.8);
            }
            Glyph::Overview => {
                p.line(1.6, false, |b| {
                    round_rect(b, 1.0, 1.0, 13.0, 16.0, 3.0);
                    round_rect(b, 16.8, 1.0, 7.2, 6.8, 2.2);
                    round_rect(b, 16.8, 10.2, 7.2, 6.8, 2.2);
                });
            }
            Glyph::Stage => {
                p.line(1.6, false, |b| round_rect(b, 7.4, 1.0, 13.6, 14.0, 3.2));
                p.fill(|b| [1.2, 6.2, 11.2].iter().for_each(|y| round_rect(b, 0.6, *y, 3.6, 3.6, 1.1)));
            }
            Glyph::Cast => {
                p.line(1.6, true, |b| {
                    b.move_to(7.2, 14.6);
                    b.line_to(4.0, 14.6);
                    b.quad_to(1.2, 14.6, 1.2, 11.8);
                    b.line_to(1.2, 4.0);
                    b.quad_to(1.2, 1.2, 4.0, 1.2);
                    b.line_to(20.0, 1.2);
                    b.quad_to(22.8, 1.2, 22.8, 4.0);
                    b.line_to(22.8, 11.8);
                    b.quad_to(22.8, 14.6, 20.0, 14.6);
                    b.line_to(16.8, 14.6);
                    // the arrow into it
                    b.move_to(12.0, 18.8);
                    b.line_to(12.0, 7.0);
                    b.move_to(8.4, 10.4);
                    b.line_to(12.0, 6.8);
                    b.line_to(15.6, 10.4);
                });
            }
            Glyph::Sun => {
                p.disc(8.0, 8.0, 3.5);
                p.line(1.5, true, |b| {
                    for i in 0..8 {
                        let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                        b.move_to(8.0 + 5.7 * c, 8.0 + 5.7 * s);
                        b.line_to(8.0 + 7.1 * c, 8.0 + 7.1 * s);
                    }
                });
            }
            Glyph::Loudspeaker => {
                p.fill(|b| round_rect(b, 0.8, 0.6, 11.4, 16.8, 2.8));
                p.erase(|b| {
                    b.push_circle(6.5, 4.8, 1.7);
                    b.push_circle(6.5, 11.4, 3.5);
                });
                p.disc(6.5, 11.4, 1.6);
            }
            Glyph::Headphones => {
                p.line(1.7, false, |b| {
                    for i in 0..=24 {
                        let a = (-180.0 + 180.0 * i as f32 / 24.0f32).to_radians();
                        let (x, y) = (9.0 + 7.4 * a.cos(), 9.0 + 7.6 * a.sin());
                        if i == 0 { b.move_to(x, y) } else { b.line_to(x, y) }
                    }
                    b.line_to(16.4, 11.0);
                    b.move_to(1.6, 9.0);
                    b.line_to(1.6, 11.0);
                });
                p.fill(|b| {
                    round_rect(b, 0.7, 9.2, 4.6, 7.2, 2.0);
                    round_rect(b, 12.7, 9.2, 4.6, 7.2, 2.0);
                });
            }
            Glyph::Screen => {
                p.line(1.6, false, |b| round_rect(b, 1.0, 1.0, 18.0, 11.6, 2.6));
                p.line(1.6, true, |b| {
                    b.move_to(6.4, 15.8);
                    b.line_to(13.6, 15.8);
                });
            }
            Glyph::Note => {
                p.disc(3.4, 13.6, 2.7);
                p.disc(10.8, 11.8, 2.7);
                p.line(1.6, false, |b| {
                    b.move_to(5.4, 13.6);
                    b.line_to(5.4, 3.4);
                    b.line_to(12.8, 1.6);
                    b.line_to(12.8, 11.8);
                });
                p.line(2.6, false, |b| {
                    b.move_to(5.4, 4.4);
                    b.line_to(12.8, 2.6);
                });
            }
            Glyph::Plus => p.line(2.2, false, |b| {
                b.move_to(10.0, 0.4);
                b.line_to(10.0, 19.6);
                b.move_to(0.4, 10.0);
                b.line_to(19.6, 10.0);
            }),
            Glyph::Play => p.fill(|b| wedge(b, 1.4, 0.8, 12.8, 16.4)),
            Glyph::Pause => p.fill(|b| {
                round_rect(b, 1.4, 0.8, 4.2, 15.4, 1.5);
                round_rect(b, 8.4, 0.8, 4.2, 15.4, 1.5);
            }),
            Glyph::Next => p.fill(|b| {
                wedge(b, 0.8, 1.0, 10.0, 11.0);
                wedge(b, 11.0, 1.0, 10.0, 11.0);
            }),
            Glyph::Previous => p.fill(|b| {
                wedge(b, 21.2, 1.0, -10.0, 11.0);
                wedge(b, 11.0, 1.0, -10.0, 11.0);
            }),
            Glyph::Apps => p.fill(|b| {
                for i in 0..9 {
                    round_rect(b, 1.0 + 6.75 * (i % 3) as f32, 1.0 + 6.75 * (i / 3) as f32, 4.5, 4.5, 1.4);
                }
            }),
            Glyph::Folder => {
                p.line(1.6, true, |b| {
                    b.move_to(1.2, 15.6);
                    b.line_to(1.2, 4.2);
                    b.quad_to(1.2, 1.4, 4.0, 1.4);
                    b.line_to(7.6, 1.4);
                    b.quad_to(8.8, 1.4, 9.6, 2.3);
                    b.quad_to(10.4, 3.2, 11.6, 3.2);
                    b.line_to(20.0, 3.2);
                    b.quad_to(22.8, 3.2, 22.8, 6.0);
                    b.line_to(22.8, 15.6);
                    b.quad_to(22.8, 18.4, 20.0, 18.4);
                    b.line_to(4.0, 18.4);
                    b.quad_to(1.2, 18.4, 1.2, 15.6);
                    b.close();
                    b.move_to(1.6, 7.6);
                    b.line_to(22.4, 7.6);
                });
            }
            Glyph::Grid => p.line(1.6, false, |b| {
                for (x, y) in [(1.0, 1.0), (11.4, 1.0), (1.0, 11.4), (11.4, 11.4)] {
                    round_rect(b, x, y, 7.6, 7.6, 2.0);
                }
            }),
            Glyph::Gear => {
                p.line(3.2, false, |b| {
                    for i in 0..8 {
                        let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                        b.move_to(10.0 + 6.0 * c, 10.0 + 6.0 * s);
                        b.line_to(10.0 + 9.2 * c, 10.0 + 9.2 * s);
                    }
                });
                p.disc(10.0, 10.0, 7.2);
                p.erase(|b| b.push_circle(10.0, 10.0, 3.1));
            }
            Glyph::Page => {
                p.line(1.6, true, |b| {
                    b.move_to(9.6, 1.2);
                    b.line_to(4.0, 1.2);
                    b.quad_to(1.4, 1.2, 1.4, 3.8);
                    b.line_to(1.4, 16.2);
                    b.quad_to(1.4, 18.8, 4.0, 18.8);
                    b.line_to(12.0, 18.8);
                    b.quad_to(14.6, 18.8, 14.6, 16.2);
                    b.line_to(14.6, 6.2);
                    b.close();
                    b.move_to(9.6, 1.4);
                    b.line_to(9.6, 6.2);
                    b.line_to(14.4, 6.2);
                });
            }
            Glyph::Equals => p.line(2.2, true, |b| {
                for y in [3.0, 9.0] {
                    b.move_to(2.0, y);
                    b.line_to(14.0, y);
                }
            }),
        }
    }
}

struct Pen<'a> {
    map: &'a mut Pixmap,
    at: Transform,
    alpha: f32,
}

impl Pen<'_> {
    fn paint(&self) -> Paint<'static> {
        let mut p = Paint { anti_alias: true, ..Default::default() };
        p.set_color(tiny_skia::Color::from_rgba(0.0, 0.0, 0.0, self.alpha).unwrap_or(tiny_skia::Color::BLACK));
        p
    }

    fn path(f: impl FnOnce(&mut PathBuilder)) -> Option<Path> {
        let mut b = PathBuilder::new();
        f(&mut b);
        b.finish()
    }

    fn fill(&mut self, f: impl FnOnce(&mut PathBuilder)) {
        if let Some(p) = Self::path(f) {
            self.map.fill_path(&p, &self.paint(), FillRule::EvenOdd, self.at, None);
        }
    }

    fn erase(&mut self, f: impl FnOnce(&mut PathBuilder)) {
        if let Some(p) = Self::path(f) {
            let paint = Paint { blend_mode: tiny_skia::BlendMode::Clear, ..self.paint() };
            self.map.fill_path(&p, &paint, FillRule::Winding, self.at, None);
        }
    }

    fn line(&mut self, width: f32, round: bool, f: impl FnOnce(&mut PathBuilder)) {
        let stroke = Stroke {
            width,
            line_cap: if round { LineCap::Round } else { LineCap::Butt },
            line_join: LineJoin::Round,
            ..Default::default()
        };
        if let Some(p) = Self::path(f) {
            self.map.stroke_path(&p, &self.paint(), &stroke, self.at, None);
        }
    }

    fn disc(&mut self, x: f32, y: f32, r: f32) {
        self.fill(|b| b.push_circle(x, y, r));
    }

    fn ring(&mut self, x: f32, y: f32, r: f32, width: f32) {
        self.line(width, false, |b| b.push_circle(x, y, r));
    }
}

/// The upper quarter of a circle, from the left to the right.
fn arc(b: &mut PathBuilder, cx: f32, cy: f32, r: f32, start: bool) {
    for i in 0..=24 {
        let a = (-135.0 + 90.0 * i as f32 / 24.0f32).to_radians();
        let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
        if i == 0 && start { b.move_to(x, y) } else { b.line_to(x, y) }
    }
}

/// A sound wave: a piece of a circle on the right side.
fn side_arc(b: &mut PathBuilder, cx: f32, cy: f32, r: f32) {
    for i in 0..=20 {
        let a = (-42.0 + 84.0 * i as f32 / 20.0f32).to_radians();
        let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
        if i == 0 { b.move_to(x, y) } else { b.line_to(x, y) }
    }
}

/// The sign of Wi-Fi: as many of its parts are solid as there is signal.
fn waves(p: &mut Pen, level: Option<u8>) {
    let (cx, cy) = (9.0, 12.4);
    for i in 0..3u8 {
        p.alpha = if level.is_some_and(|l| l >= i) { 1.0 } else { 0.32 };
        if i == 0 {
            p.fill(|b| {
                b.move_to(cx, cy);
                arc(b, cx, cy, 3.4, false);
                b.close();
            });
        } else {
            p.line(2.05, false, |b| arc(b, cx, cy, 2.4 + 3.5 * i as f32, true));
        }
    }
    p.alpha = 1.0;
}

/// What stands on both sides in the sign of a cable, as high as the waves of Wi-Fi.
fn brackets(p: &mut Pen) {
    p.line(1.6, true, |b| {
        b.move_to(4.9, 2.4);
        b.line_to(1.1, 7.0);
        b.line_to(4.9, 11.6);
        b.move_to(16.1, 2.4);
        b.line_to(19.9, 7.0);
        b.line_to(16.1, 11.6);
    });
}

/// A stroke from the upper left to the lower right, `half` as wide on both sides.
fn slash(b: &mut PathBuilder, half: f32) {
    let (dx, dy) = (0.68 * half, 0.73 * half);
    b.move_to(4.2 + dx, 0.6 - dy);
    b.line_to(16.8 + dx, 13.4 - dy);
    b.line_to(16.8 - dx, 13.4 + dy);
    b.line_to(4.2 - dx, 0.6 + dy);
    b.close();
}

/// An upright line with round ends at `x`, from `y0` to `y1`.
fn upright(b: &mut PathBuilder, x: f32, y0: f32, y1: f32, w: f32) {
    round_rect(b, x - w * 0.5, y0, w, y1 - y0, w * 0.5);
}

fn speaker(b: &mut PathBuilder) {
    b.move_to(0.6, 4.9);
    b.line_to(3.2, 4.9);
    b.line_to(6.9, 1.5);
    b.quad_to(7.7, 1.0, 7.7, 2.0);
    b.line_to(7.7, 12.0);
    b.quad_to(7.7, 13.0, 6.9, 12.5);
    b.line_to(3.2, 9.1);
    b.line_to(0.6, 9.1);
    b.quad_to(0.1, 9.1, 0.1, 8.5);
    b.line_to(0.1, 5.5);
    b.quad_to(0.1, 4.9, 0.6, 4.9);
    b.close();
}

/// A triangle with rounded corners that points to the right, or to the left with a negative width.
fn wedge(b: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32) {
    let (r, tip) = (0.12, (x + w, y + h * 0.5));
    b.move_to(x, y + h * r);
    b.quad_to(x, y, x + w * r, y + h * r * 0.5);
    b.line_to(tip.0 - w * r, tip.1 - h * r * 0.5);
    b.quad_to(tip.0, tip.1, tip.0 - w * r, tip.1 + h * r * 0.5);
    b.line_to(x + w * r, y + h - h * r * 0.5);
    b.quad_to(x, y + h, x, y + h - h * r);
    b.close();
}

fn round_rect(b: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let c = r * 0.448;
    let (x1, y1) = (x + w, y + h);
    b.move_to(x + r, y);
    b.line_to(x1 - r, y);
    b.cubic_to(x1 - c, y, x1, y + c, x1, y + r);
    b.line_to(x1, y1 - r);
    b.cubic_to(x1, y1 - c, x1 - c, y1, x1 - r, y1);
    b.line_to(x + r, y1);
    b.cubic_to(x + c, y1, x, y1 - c, x, y1 - r);
    b.line_to(x, y + r);
    b.cubic_to(x, y + c, x + c, y, x + r, y);
    b.close();
}

fn capsule(b: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32) {
    round_rect(b, x, y, w, h, h * 0.5);
}

fn bolt(b: &mut PathBuilder, k: f32) {
    let (cx, cy) = (11.5, 6.0);
    let points = [(1.3, -6.0), (-3.4, 0.8), (-0.3, 0.8), (-1.3, 6.0), (3.4, -0.9), (0.3, -0.9)];
    for (i, (x, y)) in points.iter().enumerate() {
        let (x, y) = (cx + x * k, cy + y * k.min(1.0));
        if i == 0 { b.move_to(x, y) } else { b.line_to(x, y) }
    }
    b.close();
}
