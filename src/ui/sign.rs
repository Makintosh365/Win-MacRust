//! Thin one-colour signs for the file manager and for menus. Each is a few outlines written down as text, so that a new
//! one is a line and not a function.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use tiny_skia::{BlendMode, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use crate::gfx::canvas::{Canvas, Pixels, Rgba};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sign {
    // places
    Home,
    Desktop,
    Computer,
    Optical,
    Refresh,
    Document,
    Download,
    Picture,
    Music,
    Film,
    Drive,
    Stick,
    Trash,
    Apps,
    Cloud,
    // the bar with the buttons
    Back,
    Forward,
    Grid,
    List,
    Columns,
    Gallery,
    Groups,
    Down,
    /// Out of here, into a window of the finder.
    Leave,
    UpDown,
    More,
    Rest,
    Search,
    Clear,
    Side,
    // rows
    Opens,
    Rising,
    Falling,
    // commands
    Plus,
    Archive,
    NewWindow,
    NewFolder,
    Open,
    Close,
    Info,
    Pencil,
    Twins,
    Alias,
    Eye,
    Undo,
    Redo,
    Scissors,
    Copy,
    Paste,
    All,
    Link,
    Up,
    Folder,
    Hidden,
    // the tiles of Control Center and what its panels list
    Dial,
    Timer,
    Lock,
    Leaf,
    Zzz,
    Dusk,
    Bell,
    Record,
    Mic,
    Calculator,
    Note,
    Pulse,
    /// The sun of a dark display: points instead of rays.
    Dim,
    Minus,
    Mouse,
    Keyboard,
    Phone,
    Gamepad,
    // the buttons of a window
    Shut,
    Shrink,
    Spread,
    /// The way back from full screen.
    Gather,
    /// Full screen, in the menu under the green button.
    Split,
}

pub(super) enum Do {
    Line(f32),
    Fill,
    Cut,
}
use Do::*;

/// Width and height in points, and what is drawn. In an outline `M L Q C Z` are the usual ones, `O` is a circle (middle
/// and radius) and `R` a rounded rectangle (corner, size and radius).
pub(super) type Drawing = (f32, f32, &'static [(Do, &'static str)]);

impl Sign {
    fn drawing(self) -> Drawing {
        match self {
            Sign::Home => (18.0, 17.0, &[(Line(1.35), "M 1.2 8.6 L 9 1.6 L 16.8 8.6 M 3.4 7 L 3.4 14.4 Q 3.4 15.6 4.6 15.6 L 13.4 15.6 Q 14.6 15.6 14.6 14.4 L 14.6 7 M 14.2 6 L 14.2 2.8"), (Fill, "R 7 9.8 4 6 0.6")]),
            Sign::Computer => (19.0, 17.0, &[(Line(1.35), "R 1 1 17 11.6 2 M 9.5 12.6 L 9.5 15.8 M 5.9 15.8 L 13.1 15.8")]),
            Sign::Optical => (18.0, 18.0, &[(Line(1.35), "O 9 9 7.9 O 9 9 2.2 M 4.1 7.2 Q 4.9 5 7.2 4.1 M 13.9 10.8 Q 13.1 13 10.8 13.9")]),
            Sign::Refresh => (18.0, 18.0, &[(Line(1.55), "M 15.7 6.7 Q 14 2 9 2 Q 2 2 2 9 Q 2 16 9 16 Q 14 16 15.6 11.5 M 15.8 2.3 L 15.8 6.9 L 11.2 6.9")]),
            Sign::Desktop => (19.0, 15.0, &[(Line(1.35), "R 0.9 0.9 17.2 13.2 2.6 M 1.2 4.2 L 17.8 4.2"), (Fill, "R 4.6 9.4 9.8 2.2 0.7")]),
            Sign::Document => (14.0, 18.0, &[(Line(1.35), "M 8 1 L 3 1 Q 1 1 1 3 L 1 15 Q 1 17 3 17 L 11 17 Q 13 17 13 15 L 13 6 L 8 1 L 8 4.6 Q 8 6 9.4 6 L 13 6")]),
            Sign::Download => (17.0, 17.0, &[(Line(1.35), "O 8.5 8.5 7.6 M 8.5 4.6 L 8.5 12 M 5.6 9.3 L 8.5 12.2 L 11.4 9.3")]),
            Sign::Picture => (19.0, 15.0, &[(Line(1.35), "R 0.9 0.9 17.2 13.2 2.6"), (Fill, "O 5.8 5.2 1.6 M 2.6 12.6 L 2.6 11.4 L 5.8 8.8 L 7.6 10.2 L 12.2 6.2 L 16.4 10 L 16.4 12.6 Z")]),
            Sign::Music => (15.0, 17.0, &[(Fill, "O 3.2 14 2.5 O 11.4 12.2 2.5"), (Line(1.35), "M 5.1 14 L 5.1 3.4 L 13.3 1.6 L 13.3 12.2"), (Line(2.6), "M 5.7 4.4 L 12.7 2.9")]),
            Sign::Film => (19.0, 15.0, &[(Line(1.35), "R 0.9 0.9 17.2 13.2 2 M 5 1 L 5 14 M 14 1 L 14 14 M 5 7.5 L 14 7.5 M 1 4.2 L 5 4.2 M 1 7.5 L 5 7.5 M 1 10.8 L 5 10.8 M 14 4.2 L 18 4.2 M 14 7.5 L 18 7.5 M 14 10.8 L 18 10.8")]),
            Sign::Drive => (19.0, 14.0, &[(Line(1.35), "M 4.6 1 L 14.4 1 Q 15.6 1 16 2.2 L 18 8.4 L 18 11 Q 18 13 16 13 L 3 13 Q 1 13 1 11 L 1 8.4 L 3 2.2 Q 3.4 1 4.6 1 M 1.4 8 L 17.6 8"), (Fill, "O 14.8 10.5 0.95")]),
            Sign::Stick => (12.0, 17.0, &[(Line(1.35), "R 1.2 5.6 9.6 10.4 2.2 M 3.2 5.4 L 3.2 1.8 Q 3.2 1 4 1 L 8 1 Q 8.8 1 8.8 1.8 L 8.8 5.4")]),
            Sign::Trash => (16.0, 18.0, &[(Line(1.3), "M 1 3.6 L 15 3.6 M 5.2 3.4 L 5.2 2.2 Q 5.2 1 6.4 1 L 9.6 1 Q 10.8 1 10.8 2.2 L 10.8 3.4 M 2.6 3.8 L 3.3 15.2 Q 3.4 17 5.2 17 L 10.8 17 Q 12.6 17 12.7 15.2 L 13.4 3.8 M 5.7 6.6 L 6 14 M 8 6.6 L 8 14 M 10.3 6.6 L 10 14")]),
            Sign::Apps => (16.0, 16.0, &[(Line(1.35), "R 1 1 5.8 5.8 1.7 R 9.2 1 5.8 5.8 1.7 R 1 9.2 5.8 5.8 1.7 R 9.2 9.2 5.8 5.8 1.7")]),
            Sign::Cloud => (20.0, 14.0, &[(Line(1.35), "M 5 13 Q 1 13 1 9.6 Q 1 6.6 4.2 6.2 Q 5 1 10 1 Q 14 1 15 4.8 Q 19 5 19 9 Q 19 13 15 13 Z")]),
            Sign::Back => (9.0, 15.0, &[(Line(1.9), "M 7.4 1.4 L 1.6 7.5 L 7.4 13.6")]),
            Sign::Forward => (9.0, 15.0, &[(Line(1.9), "M 1.6 1.4 L 7.4 7.5 L 1.6 13.6")]),
            Sign::Grid => (15.0, 15.0, &[(Line(1.4), "R 0.8 0.8 5.4 5.4 1.3 R 8.8 0.8 5.4 5.4 1.3 R 0.8 8.8 5.4 5.4 1.3 R 8.8 8.8 5.4 5.4 1.3")]),
            Sign::List => (17.0, 13.0, &[(Line(1.45), "M 5 1.6 L 16 1.6 M 5 6.5 L 16 6.5 M 5 11.4 L 16 11.4"), (Fill, "O 1.5 1.6 1.05 O 1.5 6.5 1.05 O 1.5 11.4 1.05")]),
            Sign::Columns => (18.0, 15.0, &[(Line(1.4), "R 0.8 0.8 16.4 13.4 2.6 M 6.3 1 L 6.3 14 M 11.7 1 L 11.7 14")]),
            Sign::Gallery => (18.0, 15.0, &[(Line(1.35), "R 0.9 0.9 16.2 9.0 2.0"), (Fill, "R 0.4 12.0 4.7 2.6 0.65 R 6.65 12.0 4.7 2.6 0.65 R 12.9 12.0 4.7 2.6 0.65")]),
            Sign::Groups => (18.0, 16.0, &[(Line(1.2), "R 0.7 0.7 3.8 3.4 0.8 R 7.1 0.7 3.8 3.4 0.8 R 13.5 0.7 3.8 3.4 0.8 M 0.6 6.9 L 17.4 6.9 M 0.6 9.1 L 17.4 9.1 R 0.7 11.9 3.8 3.4 0.8 R 7.1 11.9 3.8 3.4 0.8 R 13.5 11.9 3.8 3.4 0.8")]),
            Sign::Down => (9.0, 6.0, &[(Line(1.5), "M 1.4 1.4 L 4.5 4.5 L 7.6 1.4")]),
            Sign::Leave => (24.0, 22.0, &[(Fill, "M 1.2 21 Q 0.4 21.2 0.5 20 Q 1.2 7.6 13 6.8 L 13 1.6 Q 13 0 14.3 1.1 L 23 9 Q 24 10 23 11 L 14.3 18.9 Q 13 20 13 18.4 L 13 13.4 Q 5.2 13.2 2.4 20 Q 2 20.9 1.2 21 Z")]),
            Sign::UpDown => (8.0, 12.0, &[(Line(1.5), "M 1.2 4.2 L 4 1.4 L 6.8 4.2 M 1.2 7.8 L 4 10.6 L 6.8 7.8")]),
            Sign::More => (17.0, 5.0, &[(Fill, "O 2.3 2.5 1.6 O 8.5 2.5 1.6 O 14.7 2.5 1.6")]),
            Sign::Rest => (14.0, 12.0, &[(Line(1.7), "M 1.6 1.4 L 6.2 6 L 1.6 10.6 M 7.8 1.4 L 12.4 6 L 7.8 10.6")]),
            Sign::Search => (17.0, 17.0, &[(Line(1.75), "O 7 7 5.6 M 11.2 11.2 L 15.6 15.6")]),
            Sign::Clear => (14.0, 14.0, &[(Fill, "O 7 7 6.6"), (Cut, "M 4.1 5 L 5 4.1 L 7 6.1 L 9 4.1 L 9.9 5 L 7.9 7 L 9.9 9 L 9 9.9 L 7 7.9 L 5 9.9 L 4.1 9 L 6.1 7 Z")]),
            Sign::Side => (19.0, 15.0, &[(Line(1.4), "R 0.8 0.8 17.4 13.4 2.8 M 6.6 1 L 6.6 14"), (Line(1.1), "M 2.8 4.2 L 4.6 4.2 M 2.8 6.6 L 4.6 6.6 M 2.8 9 L 4.6 9")]),
            Sign::Opens => (6.0, 10.0, &[(Line(1.5), "M 1.2 1.3 L 4.8 5 L 1.2 8.7")]),
            Sign::Rising => (9.0, 6.0, &[(Line(1.3), "M 1.4 4.5 L 4.5 1.4 L 7.6 4.5")]),
            Sign::Falling => (9.0, 6.0, &[(Line(1.3), "M 1.4 1.4 L 4.5 4.5 L 7.6 1.4")]),
            Sign::Plus => (12.0, 12.0, &[(Line(1.4), "M 6 1 L 6 11 M 1 6 L 11 6")]),
            Sign::Archive => (12.0, 15.0, &[(Line(1.2), "R 0.8 0.8 10.4 13.4 2.2"), (Fill, "R 4.5 2.2 1.6 1.2 0.2 R 6 3.8 1.6 1.2 0.2 R 4.5 5.4 1.6 1.2 0.2 R 6 7 1.6 1.2 0.2 R 4.6 9 2.8 3.2 0.9")]),
            Sign::NewWindow => (15.0, 12.0, &[(Line(1.2), "R 0.7 0.7 13.6 10.6 2.2 M 7.5 3.4 L 7.5 8.6 M 4.9 6 L 10.1 6")]),
            Sign::NewFolder => (17.0, 13.0, &[(Line(1.2), "M 9.4 3.2 L 7.2 3.2 L 5.8 1.6 L 2.4 1.6 Q 0.8 1.6 0.8 3.2 L 0.8 10.6 Q 0.8 12.2 2.4 12.2 L 12.6 12.2 Q 14.2 12.2 14.2 10.6 L 14.2 8.4 M 0.8 5.4 L 9.4 5.4 M 13.4 0.9 L 13.4 5.9 M 10.9 3.4 L 15.9 3.4")]),
            Sign::Open => (13.0, 13.0, &[(Line(1.2), "R 0.8 0.8 11.4 11.4 2.4 M 4.2 8.8 L 8.6 4.4 M 5.2 4.2 L 8.8 4.2 L 8.8 7.8")]),
            Sign::Close => (11.0, 11.0, &[(Line(1.3), "M 1.4 1.4 L 9.6 9.6 M 9.6 1.4 L 1.4 9.6")]),
            Sign::Info => (14.0, 14.0, &[(Line(1.2), "O 7 7 6.2 M 5.8 6.4 L 7.1 6.4 L 7.1 10.2 M 5.6 10.2 L 8.6 10.2"), (Fill, "O 7 3.9 0.9")]),
            Sign::Pencil => (14.0, 13.0, &[(Line(1.2), "M 1.2 12 L 2 9.4 L 10 1.6 Q 10.8 0.9 11.6 1.6 Q 12.4 2.4 11.7 3.2 L 3.8 11.1 Z")]),
            Sign::Twins => (15.0, 15.0, &[(Line(1.2), "M 3.6 11 L 2.6 11 Q 0.8 11 0.8 9.2 L 0.8 2.6 Q 0.8 0.8 2.6 0.8 L 9.2 0.8 Q 11 0.8 11 2.6 L 11 3.6 R 4 4 10.2 10.2 1.9 M 9.1 6.6 L 9.1 11.6 M 6.6 9.1 L 11.6 9.1")]),
            Sign::Alias => (15.0, 14.0, &[(Line(1.2), "R 2.6 0.8 11.6 10 2 M 0.9 13.2 Q 1.2 8 6.6 7.6 M 4.4 5.2 L 7 7.6 L 4.6 10.2")]),
            Sign::Eye => (18.0, 12.0, &[(Line(1.3), "M 0.9 6 Q 4.4 1 9 1 Q 13.6 1 17.1 6 Q 13.6 11 9 11 Q 4.4 11 0.9 6"), (Fill, "O 9 6 2.6")]),
            Sign::Undo => (15.0, 12.0, &[(Line(1.3), "M 4.4 1 L 1.2 4.2 L 4.4 7.4 M 1.4 4.2 L 9.6 4.2 Q 13.6 4.2 13.6 7.7 Q 13.6 11.2 9.6 11.2 L 6.6 11.2")]),
            Sign::Redo => (15.0, 12.0, &[(Line(1.3), "M 10.6 1 L 13.8 4.2 L 10.6 7.4 M 13.6 4.2 L 5.4 4.2 Q 1.4 4.2 1.4 7.7 Q 1.4 11.2 5.4 11.2 L 8.4 11.2")]),
            Sign::Scissors => (16.0, 13.0, &[(Line(1.2), "O 2.9 2.9 2 O 2.9 10.1 2 M 4.7 3.9 L 15 9.6 M 4.7 9.1 L 15 3.4")]),
            Sign::Copy => (13.0, 15.0, &[(Line(1.2), "M 3.4 11.2 L 2.6 11.2 Q 0.8 11.2 0.8 9.4 L 0.8 2.6 Q 0.8 0.8 2.6 0.8 L 6.4 0.8 Q 8.2 0.8 8.2 2.6 L 8.2 3.2 R 4 3.6 8.2 10.6 1.8")]),
            Sign::Paste => (13.0, 15.0, &[(Line(1.2), "R 0.8 2.2 11.4 12 2"), (Fill, "R 3.8 0.6 5.4 3.4 1.2"), (Line(1.1), "M 3.6 7.4 L 9.4 7.4 M 3.6 10.2 L 7.6 10.2")]),
            Sign::All => (16.0, 13.0, &[(Line(1.2), "M 3.4 0.8 L 2.6 0.8 Q 0.8 0.8 0.8 2.6 L 0.8 3.6 M 12.6 0.8 L 13.4 0.8 Q 15.2 0.8 15.2 2.6 L 15.2 3.6 M 3.4 12.2 L 2.6 12.2 Q 0.8 12.2 0.8 10.4 L 0.8 9.4 M 12.6 12.2 L 13.4 12.2 Q 15.2 12.2 15.2 10.4 L 15.2 9.4 M 5.8 9.6 L 8 3.4 L 10.2 9.6 M 6.6 7.6 L 9.4 7.6")]),
            Sign::Link => (16.0, 9.0, &[(Line(1.3), "M 6.8 1.2 L 4.2 1.2 Q 0.9 1.2 0.9 4.5 Q 0.9 7.8 4.2 7.8 L 6.8 7.8 M 9.2 1.2 L 11.8 1.2 Q 15.1 1.2 15.1 4.5 Q 15.1 7.8 11.8 7.8 L 9.2 7.8 M 5 4.5 L 11 4.5")]),
            Sign::Up => (12.0, 14.0, &[(Line(1.3), "M 6 13 L 6 1.4 M 1.4 6 L 6 1.4 L 10.6 6")]),
            Sign::Folder => (17.0, 13.0, &[(Line(1.3), "M 2.6 1 L 6 1 L 7.4 2.6 L 14.4 2.6 Q 16.1 2.6 16.1 4.3 L 16.1 10.4 Q 16.1 12.1 14.4 12.1 L 2.6 12.1 Q 0.9 12.1 0.9 10.4 L 0.9 2.7 Q 0.9 1 2.6 1 M 1 5 L 16 5")]),
            Sign::Hidden => (18.0, 13.0, &[(Line(1.3), "M 0.9 6.5 Q 4.4 1.5 9 1.5 Q 13.6 1.5 17.1 6.5 Q 13.6 11.5 9 11.5 Q 4.4 11.5 0.9 6.5 M 2.6 12.4 L 15.4 0.8")]),
            Sign::Dial => (18.0, 18.0, &[(Line(1.5), "O 9 9 7.9 M 9 4.4 L 9 9 L 12 11")]),
            Sign::Timer => (18.0, 18.0, &[(Line(1.6), "M 9 1.2 C 13.3 1.2 16.8 4.7 16.8 9 C 16.8 13.3 13.3 16.8 9 16.8 C 4.7 16.8 1.2 13.3 1.2 9 C 1.2 6.9 2 5 3.4 3.6 M 9 1.2 L 9 4 M 5.8 5.8 L 9 9"), (Fill, "O 9 9 1.5")]),
            Sign::Lock => (14.0, 18.0, &[(Line(1.6), "M 3.6 8 L 3.6 5 C 3.6 2.8 5 1.2 7 1.2 C 9 1.2 10.4 2.8 10.4 5 L 10.4 8"), (Fill, "R 1 7.6 12 9.6 2.2")]),
            Sign::Leaf => (18.0, 17.0, &[(Line(1.5), "M 1.2 15.8 C 3 12 6 9 11 7.2 M 3.8 12.6 C 1.6 6.6 6.4 1.4 16.8 1.2 C 17 11 12 15.8 3.8 12.6")]),
            Sign::Zzz => (17.0, 17.0, &[(Line(1.7), "M 1.4 8.6 L 7.4 8.6 L 1.4 15.6 L 7.4 15.6 M 9.6 1.4 L 15.4 1.4 L 9.6 8 L 15.4 8")]),
            Sign::Dusk => (19.0, 19.0, &[(Line(1.5), "O 9.5 9.5 4.2 M 9.5 0.9 L 9.5 2.6 M 9.5 16.4 L 9.5 18.1 M 0.9 9.5 L 2.6 9.5 M 16.4 9.5 L 18.1 9.5 M 3.4 3.4 L 4.6 4.6 M 14.4 14.4 L 15.6 15.6 M 15.6 3.4 L 14.4 4.6 M 4.6 14.4 L 3.4 15.6"), (Fill, "M 9.5 5.3 C 11.8 5.3 13.7 7.2 13.7 9.5 C 13.7 11.8 11.8 13.7 9.5 13.7 Z")]),
            Sign::Bell => (17.0, 18.0, &[(Line(1.5), "M 1.4 13.4 C 3.2 11.8 3.4 10.4 3.4 7.6 C 3.4 4.2 5.4 1.8 8.5 1.8 C 11.6 1.8 13.6 4.2 13.6 7.6 C 13.6 10.4 13.8 11.8 15.6 13.4 Z"), (Fill, "M 6.4 15.2 L 10.6 15.2 Q 10.2 17.2 8.5 17.2 Q 6.8 17.2 6.4 15.2 Z")]),
            Sign::Record => (18.0, 18.0, &[(Line(1.6), "O 9 9 7.9"), (Fill, "O 9 9 4.6")]),
            Sign::Mic => (14.0, 19.0, &[(Fill, "R 4 0.8 6 10.6 3"), (Line(1.5), "M 1.4 8.4 C 1.4 12 3.8 14.2 7 14.2 C 10.2 14.2 12.6 12 12.6 8.4 M 7 14.2 L 7 17.6 M 4 17.8 L 10 17.8")]),
            Sign::Calculator => (15.0, 19.0, &[(Line(1.5), "R 1 1 13 17 2.6"), (Fill, "R 3.6 3.6 7.8 3.4 0.8 O 4.6 10 1.05 O 7.5 10 1.05 O 10.4 10 1.05 O 4.6 14 1.05 O 7.5 14 1.05 O 10.4 14 1.05")]),
            Sign::Note => (17.0, 18.0, &[(Line(1.5), "M 9 1.6 L 3.4 1.6 Q 1 1.6 1 4 L 1 14.6 Q 1 17 3.4 17 L 12.6 17 Q 15 17 15 14.6 L 15 9.4 M 7 10.8 L 7.4 8.6 L 13.8 2.2 Q 14.6 1.4 15.4 2.2 Q 16.2 3 15.4 3.8 L 9 10.2 Z")]),
            Sign::Pulse => (20.0, 16.0, &[(Line(1.5), "R 1 1 18 14 2.8 M 3.6 8.4 L 6.4 8.4 L 8.4 4.4 L 11.4 11.8 L 13.2 8.4 L 16.4 8.4")]),
            Sign::Dim => (13.0, 13.0, &[(Fill, "O 6.5 6.5 3.1 O 6.5 0.95 0.75 O 6.5 12.05 0.75 O 0.95 6.5 0.75 O 12.05 6.5 0.75 O 2.6 2.6 0.75 O 10.4 10.4 0.75 O 10.4 2.6 0.75 O 2.6 10.4 0.75")]),
            Sign::Minus => (12.0, 3.0, &[(Line(1.6), "M 1.4 1.5 L 10.6 1.5")]),
            Sign::Mouse => (12.0, 18.0, &[(Line(1.5), "R 1 1 10 16 5 M 6 4.2 L 6 6.8")]),
            Sign::Keyboard => (21.0, 14.0, &[(Line(1.5), "R 1 1 19 12 2.6 M 6.6 9.8 L 14.4 9.8"), (Fill, "O 4.6 4.6 0.9 O 7.55 4.6 0.9 O 10.5 4.6 0.9 O 13.45 4.6 0.9 O 16.4 4.6 0.9 O 6 7.2 0.9 O 9 7.2 0.9 O 12 7.2 0.9 O 15 7.2 0.9")]),
            Sign::Phone => (12.0, 19.0, &[(Line(1.5), "R 1 1 10 17 2.6 M 4.8 15.4 L 7.2 15.4")]),
            Sign::Gamepad => (21.0, 14.0, &[(Line(1.5), "M 6.4 1.4 L 14.6 1.4 C 17.8 1.4 20 6.6 19.8 10.6 C 19.6 13.6 16.8 13.4 15.2 11.2 L 14 9.8 L 7 9.8 L 5.8 11.2 C 4.2 13.4 1.4 13.6 1.2 10.6 C 1 6.6 3.2 1.4 6.4 1.4 Z M 7 3.8 L 7 7.2 M 5.3 5.5 L 8.7 5.5"), (Fill, "O 13 6.4 0.95 O 15 4.4 0.95")]),
            Sign::Shut => (8.0, 8.0, &[(Line(1.35), "M 1.2 1.2 L 6.8 6.8 M 6.8 1.2 L 1.2 6.8")]),
            Sign::Shrink => (9.0, 3.0, &[(Line(1.4), "M 1 1.5 L 8 1.5")]),
            Sign::Spread => (8.0, 8.0, &[(Fill, "M 1 5.8 L 1 1.6 Q 1 1 1.6 1 L 5.8 1 Z M 7 2.2 L 7 6.4 Q 7 7 6.4 7 L 2.2 7 Z")]),
            Sign::Gather => (10.4, 10.4, &[(Fill, "M 4.9 0.3 L 4.9 4.5 Q 4.9 4.9 4.5 4.9 L 0.3 4.9 Z M 5.5 10.1 L 5.5 5.9 Q 5.5 5.5 5.9 5.5 L 10.1 5.5 Z")]),
            Sign::Split => (13.0, 10.4, &[(Line(1.2), "R 0.6 0.6 11.8 9.2 1.5 M 6.5 0.8 L 6.5 9.6")]),
        }
    }

    /// Its picture for `k` pixels to a point.
    pub fn mask(self, k: f32) -> Arc<Mask> {
        thread_local! {
            // A list has the same sign on every row, and working out an outline takes far longer than filling through it.
            static MADE: RefCell<HashMap<(Sign, u32), Arc<Mask>>> = RefCell::default();
        }
        MADE.with_borrow_mut(|all| {
            if all.len() > 600 {
                all.clear();
            }
            all.entry((self, k.to_bits())).or_insert_with(|| Arc::new(make(self, k))).clone()
        })
    }

    /// Draws it with its middle at `cx`, `cy`, `k` pixels to a point.
    pub fn draw(self, c: &mut Canvas<impl Pixels>, cx: f32, cy: f32, k: f32, color: Rgba) {
        let m = self.mask(k);
        c.mask((cx - m.size.0 * 0.5).round() as i32 - 1, (cy - m.size.1 * 0.5).round() as i32 - 1, m.w, &m.cover, color);
    }
}

/// How much of every pixel something covers, whatever its colour.
#[derive(Debug)]
pub struct Mask {
    /// Of the sign itself, in pixels; the picture is a pixel larger on every side.
    pub size: (f32, f32),
    pub w: usize,
    pub cover: Vec<u8>,
}

fn make(sign: Sign, k: f32) -> Mask {
    trace(sign.drawing(), k)
}

/// The picture of any drawing, `k` pixels to a point.
pub(super) fn trace((w, h, parts): Drawing, k: f32) -> Mask {
    let size = (w * k, h * k);
    let (pw, ph) = (size.0.ceil() as u32 + 2, size.1.ceil() as u32 + 2);
    let Some(mut map) = Pixmap::new(pw, ph) else { return Mask { size, w: 0, cover: Vec::new() } };
    let at = Transform::from_scale(k, k).post_translate(1.0, 1.0);
    let ink = Paint { anti_alias: true, ..Default::default() };
    for (how, text) in parts {
        let Some(path) = outline(text) else { continue };
        match how {
            Line(width) => {
                let s = Stroke { width: *width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
                map.stroke_path(&path, &ink, &s, at, None);
            }
            Fill => map.fill_path(&path, &ink, FillRule::Winding, at, None),
            Cut => map.fill_path(&path, &Paint { blend_mode: BlendMode::Clear, ..ink.clone() }, FillRule::Winding, at, None),
        }
    }
    Mask { size, w: pw as usize, cover: map.pixels().iter().map(|p| p.alpha()).collect() }
}

fn outline(text: &str) -> Option<Path> {
    let mut b = PathBuilder::new();
    let mut words = text.split_ascii_whitespace();
    while let Some(what) = words.next() {
        let mut n = || words.next().and_then(|w| w.parse::<f32>().ok());
        match what {
            "M" => b.move_to(n()?, n()?),
            "L" => b.line_to(n()?, n()?),
            "Q" => b.quad_to(n()?, n()?, n()?, n()?),
            "C" => b.cubic_to(n()?, n()?, n()?, n()?, n()?, n()?),
            "O" => b.push_circle(n()?, n()?, n()?),
            "R" => rounded(&mut b, n()?, n()?, n()?, n()?, n()?),
            "Z" => b.close(),
            _ => return None,
        }
    }
    b.finish()
}

fn rounded(b: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let (x1, y1, c) = (x + w, y + h, r * 0.448);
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

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Sign; 59] = [
        Sign::Computer, Sign::Optical, Sign::Refresh,
        Sign::Home, Sign::Desktop, Sign::Document, Sign::Download, Sign::Picture, Sign::Music, Sign::Film, Sign::Drive, Sign::Stick, Sign::Trash, Sign::Apps, Sign::Cloud, Sign::Back,
        Sign::Forward, Sign::Grid, Sign::List, Sign::Columns, Sign::Gallery, Sign::Groups, Sign::Down, Sign::Leave, Sign::UpDown, Sign::More, Sign::Rest, Sign::Search, Sign::Clear, Sign::Side, Sign::Opens,
        Sign::Rising, Sign::Falling, Sign::NewWindow, Sign::NewFolder, Sign::Open, Sign::Close, Sign::Info, Sign::Pencil, Sign::Twins, Sign::Alias, Sign::Eye, Sign::Undo, Sign::Redo,
        Sign::Scissors, Sign::Copy, Sign::Paste, Sign::All, Sign::Link, Sign::Up, Sign::Folder, Sign::Hidden, Sign::Shut, Sign::Shrink,
        Sign::Spread, Sign::Gather, Sign::Split, Sign::Plus, Sign::Archive,
    ];

    const TILES: [Sign; 18] = [
        Sign::Dial, Sign::Timer, Sign::Lock, Sign::Leaf, Sign::Zzz, Sign::Dusk, Sign::Bell, Sign::Record, Sign::Mic, Sign::Calculator, Sign::Note, Sign::Pulse, Sign::Dim, Sign::Minus, Sign::Mouse, Sign::Keyboard,
        Sign::Phone, Sign::Gamepad,
    ];

    #[test]
    fn every_sign_can_be_read_and_stays_in_its_box() {
        for s in ALL.into_iter().chain(TILES) {
            let (w, h, parts) = s.drawing();
            for (_, text) in parts {
                let b = outline(text).unwrap_or_else(|| panic!("{s:?}: {text}")).bounds();
                assert!(b.left() >= 0.0 && b.top() >= 0.0 && b.right() <= w && b.bottom() <= h, "{s:?} {b:?}");
            }
            let m = make(s, 2.0);
            assert!(m.cover.iter().any(|a| *a > 200), "{s:?} is empty");
        }
    }
}
