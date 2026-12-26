//! Full screen: when an edge of the display brings the menu bar or the Dock back, who is left alone there, how a window
//! grows to all of the display, and the places a window can be put in.
//!
//! The numbers come from recordings of macOS 26; the tests hold the points that were measured on them.

use super::motion::{Ramp, Spring};
use super::split::Side;
use crate::gfx::canvas::Rect;

/// How long the pointer has to stay at an edge before something comes. On the frames the strip at the top follows it
/// after two pictures at most (scene 98), and the Dock after an eighth of a second at least (scene 193). At the top it is
/// a little longer here: programs for Windows have buttons of their own up there.
pub const TOP_WAIT: f32 = 0.08;
pub const BOTTOM_WAIT: f32 = 0.16;

/// What the pointer does at one edge.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    /// It is in the outermost pixels.
    pub touched: bool,
    /// It is on what the edge has brought.
    pub over: bool,
    /// A menu of that is open, or something on it is held: it stays whatever the pointer does.
    pub used: bool,
    /// A button of the mouse is held: something in the window is being pulled to the edge.
    pub pulling: bool,
}

/// One edge of a display that something fills.
#[derive(Clone, Copy, Debug)]
pub struct Edge {
    wait: f32,
    held: f32,
    /// The pointer has been elsewhere since the last time. Without that a program that is asked to fill the display with
    /// the pointer at the edge would get the bar back at once.
    armed: bool,
    open: bool,
}

impl Edge {
    pub fn new(wait: f32) -> Edge {
        Edge { wait, held: 0.0, armed: false, open: false }
    }

    /// For something else that fills the display now.
    pub fn shut(&mut self) {
        *self = Edge::new(self.wait);
    }

    /// What belongs to it was called in another way and is there now.
    pub fn open(&mut self) {
        *self = Edge { open: true, ..Edge::new(self.wait) };
    }

    /// Whether what belongs to the edge is to be seen now. `may` is asked once, when the pointer has waited long enough.
    pub fn step(&mut self, s: Seen, dt: f32, may: impl FnOnce() -> bool) -> bool {
        if self.open {
            // It goes at once, as in scenes 131 and 196.
            self.open = s.touched || s.over || s.used;
            self.armed = !s.touched;
        } else if !s.touched {
            (self.held, self.armed) = (0.0, true);
        } else if s.pulling || !self.armed {
            self.held = 0.0;
        } else {
            self.held += dt;
            if self.held >= self.wait {
                (self.held, self.armed) = (0.0, false);
                self.open = may();
            }
        }
        self.open
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The pointer is waiting: soon there will be something to see.
    pub fn waits(&self) -> bool {
        self.held > 0.0
    }
}

/// How long the bar takes to lose its ground when the window behind it leaves full screen.
const CLEAR: f32 = 0.2;

/// How much of a ground of its own the menu bar has. Over the desktop it has none, and it must not change while it can
/// be seen: only a bar that is out of sight gets or loses it at once.
#[derive(Clone, Copy, Debug)]
pub struct Ground(Ramp);

impl Default for Ground {
    fn default() -> Ground {
        Ground(Ramp::at(0.0))
    }
}

impl Ground {
    /// `full` is whether something fills the display, `hidden` whether the bar is out of sight.
    pub fn step(&mut self, full: bool, hidden: bool, dt: f32) -> f32 {
        if hidden {
            self.0 = Ramp::at(if full { 1.0 } else { 0.0 });
        } else if !full {
            self.0.step(false, CLEAR, dt);
        }
        self.0.value()
    }
}

/// What Windows can say of a program that fills the display, and of the pointer over it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Guest {
    /// Windows has it in its own list of games, a store for games has installed it, or nothing can be found out.
    pub game: bool,
    /// It has the display for itself alone, past the desktop.
    pub alone: bool,
    /// The user has told Windows that something is being presented.
    pub presents: bool,
    pub pointer_hidden: bool,
    /// The pointer cannot leave a part of the desktop.
    pub pointer_confined: bool,
    /// The pointer is a picture of the program's own. Programs show those of Windows, games nearly never.
    pub pointer_own: bool,
}

impl Guest {
    /// One sign is enough: a bar in a game does more harm than one that is missing over a film.
    pub fn is_left_alone(&self) -> bool {
        *self != Guest::default()
    }
}

/// How a window gets to another place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// To all of the display or back from there.
    Full,
    /// Next to others, or into the room between the bar and the Dock.
    Tile,
}

/// Frequency of the spring that takes a window to full screen and back, in radians a second. Three recordings agree on
/// it: scenes 97, 99, 100 and 127.
const GROW: f32 = 16.0;
/// How long a window takes to a place next to others (scene 93, and the finder of "window10").
const SETTLE: f32 = 0.33;
/// Springs rest when they are nearer than a part of one: this makes that less than half a pixel.
const UNIT: f32 = 500.0;

/// A window on its way. Every edge moves by itself, so that another target on the way is no jump.
#[derive(Clone, Debug)]
pub struct Flight {
    way: Way,
    from: [f32; 4],
    to: [f32; 4],
    edges: [Spring; 4],
    time: Ramp,
}

fn edges_of(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.right(), r.bottom()]
}

impl Flight {
    pub fn new(from: Rect, to: Rect, way: Way) -> Flight {
        let from = edges_of(from);
        Flight { way, from, to: edges_of(to), edges: from.map(|v| Spring::at(v / UNIT)), time: Ramp::at(0.0) }
    }

    /// Somewhere else, from where it is now and with the speed that it has.
    pub fn turn(&mut self, to: Rect, way: Way) {
        let here = edges_of(self.rect());
        if (self.way, way) != (Way::Full, Way::Full) {
            self.edges = here.map(|v| Spring::at(v / UNIT));
        }
        (self.from, self.to, self.way, self.time) = (here, edges_of(to), way, Ramp::at(0.0));
    }

    /// Returns whether it is still under way.
    pub fn step(&mut self, dt: f32) -> bool {
        match self.way {
            Way::Tile => self.time.step(true, SETTLE, dt) && self.time.even() < 1.0,
            Way::Full => {
                let response = 2.0 * std::f32::consts::PI / GROW;
                self.edges.iter_mut().zip(self.to).fold(false, |going, (e, to)| going | e.step(to / UNIT, response, dt))
            }
        }
    }

    pub fn rect(&self) -> Rect {
        let v: [f32; 4] = match self.way {
            Way::Tile => std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * self.time.value()),
            Way::Full => self.edges.map(|e| e.value * UNIT),
        };
        Rect::new(v[0], v[1], v[2] - v[0], v[3] - v[1])
    }

    /// Where it ends.
    pub fn goal(&self) -> Rect {
        Rect::new(self.to[0], self.to[1], self.to[2] - self.to[0], self.to[3] - self.to[1])
    }

    pub fn way(&self) -> Way {
        self.way
    }

    /// How much of its way it has behind it, by the edge that has most of it to go.
    pub fn part(&self) -> f32 {
        let here = edges_of(self.rect());
        let left = (0..4).map(|i| ((here[i] - self.to[i]).abs(), (self.from[i] - self.to[i]).abs())).filter(|l| l.1 > 1.0);
        (1.0 - left.map(|l| l.0 / l.1).fold(0.0, f32::max)).clamp(0.0, 1.0)
    }
}

/// A place for a window in the room between the menu bar and the Dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    Fill,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Tile {
    /// The place in whole pixels. The halves meet without a gap, as in "corners1", and what is filled reaches all edges
    /// (scene 94). A window that cannot get so small keeps to the outer corner.
    pub fn rect(self, room: Rect, least: (f32, f32)) -> Rect {
        let (left, right) = (matches!(self, Tile::Left | Tile::TopLeft | Tile::BottomLeft), matches!(self, Tile::Right | Tile::TopRight | Tile::BottomRight));
        let (top, bottom) = (matches!(self, Tile::Top | Tile::TopLeft | Tile::TopRight), matches!(self, Tile::Bottom | Tile::BottomLeft | Tile::BottomRight));
        let share = |from: f32, len: f32, first: bool, last: bool, least: f32| {
            let half = (len * 0.5).round();
            let size = if first { half } else if last { len - half } else { len };
            let size = size.max(least.min(len));
            (if last { from + len - size } else { from }, size)
        };
        let ((x, w), (y, h)) = (share(room.x, room.w, left, right, least.0), share(room.y, room.h, top, bottom, least.1));
        Rect::new(x, y, w, h)
    }
}

/// Several windows of the finder next to each other, the one in front first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Halves,
    /// One half, and two quarters next to it.
    Three,
    Quarters,
}

impl Group {
    pub fn tiles(self) -> &'static [Tile] {
        use Tile::*;
        match self {
            Group::Halves => &[Left, Right],
            Group::Three => &[Left, TopRight, BottomRight],
            Group::Quarters => &[TopLeft, TopRight, BottomLeft, BottomRight],
        }
    }
}

/// What the menu under the green button offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Tile(Tile),
    Group(Group),
    Full,
    /// One half of all of the display, with another window to be chosen for the other half.
    Split(Side),
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 144.0;

    fn at(touched: bool, over: bool) -> Seen {
        Seen { touched, over, ..Seen::default() }
    }

    /// Lets an edge see the same for a while and returns when it opened.
    fn hold(e: &mut Edge, s: Seen, seconds: f32) -> Option<f32> {
        (1..=(seconds / FRAME) as usize).find(|_| e.step(s, FRAME, || true)).map(|i| i as f32 * FRAME)
    }

    #[test]
    fn an_edge_waits_as_long_as_on_the_frames() {
        let mut top = Edge::new(TOP_WAIT);
        top.step(at(false, false), FRAME, || true);
        let t = hold(&mut top, at(true, true), 1.0).unwrap();
        assert!((TOP_WAIT..TOP_WAIT + 2.0 * FRAME).contains(&t), "{t}");
        // Scene 193: the pointer is down there at 0.100 s at the latest, and the first of the Dock is seen at 0.225 s.
        let mut low = Edge::new(BOTTOM_WAIT);
        low.step(at(false, false), FRAME, || true);
        let t = hold(&mut low, at(true, true), 1.0).unwrap();
        assert!((0.125..0.225).contains(&t), "{t}");
    }

    #[test]
    fn a_touch_in_passing_does_nothing() {
        let mut e = Edge::new(BOTTOM_WAIT);
        for _ in 0..20 {
            e.step(at(false, false), FRAME, || true);
            assert_eq!(hold(&mut e, at(true, true), BOTTOM_WAIT * 0.7), None);
        }
        // Nor does a slider that is pulled to the very end.
        e.step(at(false, false), FRAME, || true);
        assert_eq!(hold(&mut e, Seen { pulling: true, ..at(true, true) }, 2.0), None);
    }

    #[test]
    fn what_came_goes_at_once_but_not_with_a_menu_open() {
        let mut e = Edge::new(TOP_WAIT);
        e.step(at(false, false), FRAME, || true);
        hold(&mut e, at(true, true), 0.2);
        assert!(e.is_open() && e.step(at(false, true), FRAME, || true), "on the bar it stays");
        assert!(e.step(Seen { used: true, ..Seen::default() }, 5.0, || true), "a menu keeps it");
        assert!(!e.step(at(false, false), FRAME, || true));
    }

    #[test]
    fn whoever_wants_to_be_left_alone_is_asked_once() {
        let mut e = Edge::new(TOP_WAIT);
        e.step(at(false, false), FRAME, || true);
        let mut asked = 0;
        for _ in 0..200 {
            assert!(!e.step(at(true, true), FRAME, || {
                asked += 1;
                false
            }));
        }
        assert_eq!(asked, 1);
        assert!(!e.waits(), "nothing is drawn for it any more");
        // Going away and coming back is another try.
        e.step(at(false, false), FRAME, || true);
        assert!(hold(&mut e, at(true, true), 1.0).is_some());
    }

    #[test]
    fn a_pointer_that_was_there_before_brings_nothing() {
        let mut e = Edge::new(TOP_WAIT);
        assert_eq!(hold(&mut e, at(true, true), 3.0), None);
        e.step(at(false, false), FRAME, || true);
        assert!(hold(&mut e, at(true, true), 1.0).is_some());
        e.shut();
        assert!(!e.is_open());
        assert_eq!(hold(&mut e, at(true, true), 3.0), None);
    }

    #[test]
    fn the_ground_of_the_bar_never_changes_in_a_flash() {
        let mut g = Ground::default();
        // It leaves the desktop as it was there, and comes back over a film with a ground.
        assert_eq!(g.step(true, false, FRAME), 0.0);
        assert_eq!(g.step(true, true, FRAME), 1.0);
        assert_eq!(g.step(true, false, FRAME), 1.0);
        // The film ends with the bar in sight: the ground goes softly.
        let first = g.step(false, false, FRAME);
        assert!(first < 1.0 && first > 0.95, "{first}");
        assert_eq!(g.step(false, false, 1.0), 0.0);
        // It ends without the bar: that comes back without a ground.
        g.step(true, true, FRAME);
        assert_eq!(g.step(false, true, FRAME), 0.0);
    }

    #[test]
    fn one_sign_of_a_game_is_enough() {
        let film = Guest::default();
        assert!(!film.is_left_alone());
        let signs = [
            Guest { game: true, ..film },
            Guest { alone: true, ..film },
            Guest { presents: true, ..film },
            Guest { pointer_hidden: true, ..film },
            Guest { pointer_confined: true, ..film },
            Guest { pointer_own: true, ..film },
        ];
        assert!(signs.iter().all(Guest::is_left_alone));
    }

    /// The part of the way of an edge that a flight has made after `t` seconds.
    fn flown(way: Way, t: f32) -> f32 {
        let (home, all) = (Rect::new(360.0, 156.0, 570.0, 428.0), Rect::new(0.0, 0.0, 1200.0, 750.0));
        let mut f = Flight::new(home, all, way);
        (0..(t * 2000.0).round() as usize).for_each(|_| {
            f.step(1.0 / 2000.0);
        });
        (f.rect().right() - home.right()) / (all.right() - home.right())
    }

    #[test]
    fn a_window_grows_to_full_screen_as_on_the_mac() {
        // The right edge in scene 99, sixty pictures a second, from the first one in which it has moved.
        let grows = [(257, 0.326), (258, 0.441), (259, 0.533), (260, 0.604), (261, 0.663), (262, 0.711), (264, 0.793), (266, 0.852), (268, 0.893), (270, 0.930), (272, 0.952), (276, 0.989), (280, 1.0)];
        // And back again in scene 100.
        let shrinks = [(396, 0.285), (397, 0.404), (398, 0.507), (399, 0.570), (400, 0.633), (401, 0.693), (402, 0.730), (404, 0.807), (406, 0.856), (408, 0.900), (410, 0.933), (412, 0.959), (416, 0.989), (420, 1.0)];
        // Scenes 97 and 127, by the same edge.
        let others: [(&[(f32, f32)], f32); 2] = [
            (&[(1.908, 0.38), (1.941, 0.57), (1.975, 0.685), (2.008, 0.77), (2.041, 0.836), (2.091, 0.897), (2.150, 0.95), (2.200, 0.976)], 1.825),
            (&[(9.133, 0.517), (9.200, 0.746), (9.283, 0.886), (9.517, 1.0)], 9.024),
        ];
        let frames = |all: &[(i32, f32)], start: f32| all.iter().map(|(f, p)| ((*f as f32 - start) / 60.0, *p)).collect::<Vec<_>>();
        let mut all = frames(&grows, 252.7);
        all.extend(frames(&shrinks, 392.0));
        all.extend(others.iter().flat_map(|(points, start)| points.iter().map(move |(t, p)| (t - start, *p))));
        for (t, part) in all {
            let own = flown(Way::Full, t);
            assert!((own - part).abs() < 0.045, "{t}: {own} and not {part}");
        }
    }

    #[test]
    fn a_window_finds_its_place_as_on_the_mac() {
        // The left edge in scene 93, a hundred and twenty pictures a second.
        let fills = [(1493, 0.104), (1497, 0.163), (1499, 0.229), (1502, 0.305), (1504, 0.392), (1506, 0.474), (1508, 0.529), (1510, 0.605), (1512, 0.681), (1514, 0.741), (1516, 0.806), (1518, 0.866), (1520, 0.905), (1522, 0.948), (1524, 0.986), (1528, 0.997)];
        for (f, part) in fills {
            let own = flown(Way::Tile, (f as f32 - 1486.6).max(0.0) / 120.0);
            assert!((own - part).abs() < 0.04, "{f}: {own} and not {part}");
        }
        // The finder that goes to the right half in "window10": four pictures, a fifteenth of a second apart.
        for (i, part) in [0.39, 0.758, 0.962].into_iter().enumerate() {
            let own = flown(Way::Tile, 0.149 + i as f32 / 15.0);
            assert!((own - part).abs() < 0.04, "{i}: {own} and not {part}");
        }
    }

    #[test]
    fn another_target_on_the_way_is_no_jump() {
        let (home, all) = (Rect::new(300.0, 200.0, 900.0, 600.0), Rect::new(0.0, 0.0, 3840.0, 2160.0));
        let mut f = Flight::new(home, all, Way::Full);
        (0..12).for_each(|_| {
            f.step(FRAME);
        });
        let (there, before) = (f.rect(), {
            let r = f.rect();
            f.step(FRAME);
            f.rect().w - r.w
        });
        let here = f.rect();
        assert!(before > 0.0 && here.w > there.w);
        f.turn(home, Way::Full);
        assert_eq!(f.rect(), here);
        f.step(FRAME);
        assert!(f.rect().w > here.w, "it still has the speed it had");
        let steps = (0..1000).take_while(|_| f.step(FRAME)).count();
        assert!(f.rect() == home && f.part() == 1.0 && steps < 160, "{steps}");
        // To a place next to others on the way out of full screen.
        let mut f = Flight::new(all, home, Way::Full);
        (0..12).for_each(|_| {
            f.step(FRAME);
        });
        let here = f.rect();
        f.turn(Tile::Left.rect(all, (0.0, 0.0)), Way::Tile);
        assert!((f.rect().x - here.x).abs() < 0.01 && f.part() < 0.001);
        while f.step(FRAME) {}
        assert_eq!(f.rect(), Rect::new(0.0, 0.0, 1920.0, 2160.0));
    }

    #[test]
    fn places_share_the_room_without_a_gap() {
        let room = Rect::new(0.0, 39.0, 3841.0, 2005.0);
        for g in [Group::Halves, Group::Three, Group::Quarters] {
            let all: Vec<Rect> = g.tiles().iter().map(|t| t.rect(room, (0.0, 0.0))).collect();
            assert_eq!(all.iter().map(|r| r.w * r.h).sum::<f32>(), room.w * room.h, "{g:?}");
            assert!(all.iter().flat_map(|r| [r.x, r.y, r.w, r.h]).all(|v| v == v.round()));
        }
        assert_eq!(Tile::Fill.rect(room, (0.0, 0.0)), room);
        let (top, low) = (Tile::Top.rect(room, (0.0, 0.0)), Tile::Bottom.rect(room, (0.0, 0.0)));
        assert_eq!((top.w, top.bottom(), low.bottom()), (room.w, low.y, room.bottom()));
        // On a small display a window keeps its smallest size and stays at the edge it was sent to.
        let small = Tile::BottomRight.rect(Rect::new(0.0, 30.0, 1100.0, 500.0), (720.0, 450.0));
        assert_eq!(small, Rect::new(380.0, 80.0, 720.0, 450.0));
        assert_eq!(Tile::Top.rect(Rect::new(0.0, 30.0, 1100.0, 400.0), (720.0, 450.0)).h, 400.0, "never larger than the room");
    }
}
