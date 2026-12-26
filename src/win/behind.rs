//! What is really behind the Dock: its glass shows the windows that pass there, as they move.
//!
//! The Dock itself must not be on those pictures, so while it looks at a window it is left out of every picture of the
//! screen, also of the user's own screenshots. That is why it looks only while there is a window behind it; the
//! wallpaper alone is known already.

use std::cell::Cell;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmFlush, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, Result};

use super::{apps, beat, window};
use crate::gfx::glass::{Backdrop, Pane};
use crate::ui::dock::Panes;

/// How long nothing has to be behind the Dock before it stops looking: a window that is dragged in and out must not
/// switch that all the time.
const PATIENCE: Duration = Duration::from_millis(600);
/// The way to the graphics card is kept for the next window for this long.
const KEEP: Duration = Duration::from_secs(30);

/// A rectangle in pixels: left, top, right, bottom.
pub type Area = (i32, i32, i32, i32);

/// Where the Dock is and how its glass is made. The areas are counted from the corner of its display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// What Windows calls the display, and where that begins on the desktop.
    pub display: isize,
    pub origin: (i32, i32),
    /// The plate: a window that covers some of it is behind the glass.
    pub plate: Area,
    /// The part of the screen that the glass of the plate can show, and the one where the names appear.
    pub seen: Area,
    pub names: Area,
    pub dark: bool,
    /// The radius of the blur in pixels.
    pub blur: f32,
}

/// The same area of a display as a part of the desktop.
fn on_desktop(a: Area, (x, y): (i32, i32)) -> Area {
    (a.0 + x, a.1 + y, a.2 + x, a.3 + y)
}

pub enum Ask {
    /// The Dock is here now, or nowhere.
    Place(Option<Place>),
    /// A name is about to appear: how does it look behind it?
    Name,
}

pub enum Seen {
    /// New glass for the plate; `None` when there is only the wallpaper.
    Plate(Option<Pane>),
    Name(Pane),
}

/// The way to the thread that looks.
pub struct Eye {
    ask: Sender<Ask>,
    thread: u32,
}

impl Eye {
    pub fn send(&self, a: Ask) {
        if self.ask.send(a).is_ok() {
            let _ = unsafe { PostThreadMessageW(self.thread, WM_NULL, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// Starts the thread. `dock` is the window of the Dock.
pub fn start(dock: isize, tell: impl Fn(Seen) -> bool + Send + 'static) -> Option<Eye> {
    let (ask, asked) = channel();
    let (ready, started) = channel();
    let _ = std::thread::Builder::new().name("behind".into()).spawn(move || {
        unsafe {
            // The main program is aware of the pixels of each display, but only this makes sure of it for the thread.
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            // The queue has to be there before anybody posts to it.
            let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
            for (a, b) in [
                (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
                (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
                (EVENT_OBJECT_DESTROY, EVENT_OBJECT_REORDER),
                (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
                (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            ] {
                SetWinEventHook(a, b, None, Some(moved), 0, 0, WINEVENT_OUTOFCONTEXT);
            }
            let _ = ready.send(GetCurrentThreadId());
        }
        Watcher { dock, tell, place: None, card: None, view: None, left: None, hidden: false, retry: None, last: Vec::new() }.run(asked);
    });
    Some(Eye { ask, thread: started.recv().ok()? })
}

thread_local! {
    /// Whether a window has moved since the last look.
    static MOVED: Cell<bool> = const { Cell::new(true) };
}

unsafe extern "system" fn moved(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    // The pointer and the text cursor move all the time and are no windows. The Dock and all that belongs to it is never
    // behind it, but Orchard's own finder can be. Nor is a window that is moved while nobody sees it.
    let unseen = || event == EVENT_OBJECT_LOCATIONCHANGE && !unsafe { IsWindowVisible(h) }.as_bool();
    if object == OBJID_WINDOW.0 && child == 0 && unsafe { GetAncestor(h, GA_ROOT) } == h && !unseen() && apps::class_of(h) != "OrchardLayer" {
        MOVED.set(true);
    }
}

fn touch(a: Area, b: Area) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// Whether a window lies behind the Dock at `plate`: those in front of it do not count.
fn is_covered(dock: HWND, plate: Area) -> bool {
    unsafe {
        let mut next = GetWindow(dock, GW_HWNDNEXT);
        let mut count = 0;
        while let Ok(h) = next {
            count += 1;
            if h.is_invalid() || count > 5000 {
                break;
            }
            if hides_the_wallpaper(h) && touch(frame_of(h), plate) {
                return true;
            }
            next = GetWindow(h, GW_HWNDNEXT);
        }
    }
    false
}

fn frame_of(h: HWND) -> Area {
    let mut r = RECT::default();
    unsafe {
        // Without the invisible border around it, by which it can be resized.
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).is_err() {
            let _ = GetWindowRect(h, &mut r);
        }
    }
    (r.left, r.top, r.right, r.bottom)
}

pub fn hides_the_wallpaper(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return false;
        }
        // Overlays of games and recorders lie over the whole screen and show nothing.
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        let (mut alpha, mut how) = (255u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS::default());
        let faded = ex.contains(WS_EX_LAYERED) && GetLayeredWindowAttributes(h, None, Some(&mut alpha), Some(&mut how)).is_ok() && how.contains(LWA_ALPHA) && alpha == 0;
        if ex.contains(WS_EX_TRANSPARENT) || faded {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        cloaked == 0 && !matches!(apps::class_of(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "OrchardLayer")
    }
}

struct Watcher<T> {
    dock: isize,
    tell: T,
    place: Option<Place>,
    /// The graphics card, and the pictures of the display of the Dock that it hands out.
    card: Option<Card>,
    view: Option<View>,
    /// Since when nothing is behind the Dock any more.
    left: Option<Instant>,
    /// Whether the Dock is left out of pictures.
    hidden: bool,
    /// Not before then after something went wrong.
    retry: Option<Instant>,
    /// The last picture that was used.
    last: Vec<[u8; 4]>,
}

impl<T: Fn(Seen) -> bool> Watcher<T> {
    fn run(mut self, asked: Receiver<Ask>) {
        let mut covered = false;
        let mut looked = Instant::now() - KEEP;
        loop {
            let mut m = MSG::default();
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&m) };
            }
            loop {
                match asked.try_recv() {
                    Ok(Ask::Place(p)) => {
                        // Pictures come only when something changes: a new view begins with the one that is there.
                        let what = |p: Option<Place>| p.map(|p| (p.display, p.seen, p.dark));
                        if what(p) != what(self.place) {
                            (self.view, self.last) = (None, Vec::new());
                        }
                        // The other display may be connected to another card.
                        self.card.take_if(|c| p.is_some_and(|p| p.display != c.display));
                        self.place = p;
                        MOVED.set(true);
                    }
                    Ok(Ask::Name) => {
                        if !self.look_at_name() {
                            return;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            // A window that is dragged tells of every step; one look for every picture is plenty.
            let soon = Duration::from_millis(6).saturating_sub(looked.elapsed());
            if soon.is_zero() && MOVED.replace(false) {
                looked = Instant::now();
                covered = self.place.is_some_and(|p| is_covered(HWND(self.dock as *mut _), on_desktop(p.plate, p.origin)));
            }
            if covered {
                self.left = None;
            } else if self.view.is_some() || self.hidden {
                self.left.get_or_insert_with(Instant::now);
            }
            if !self.follow(covered) {
                return;
            }
            if self.view.is_none() {
                let wait = match (MOVED.get(), self.hidden || covered, &self.card) {
                    (true, ..) => soon.as_millis() as u32 + 1,
                    (_, true, _) => 100,
                    (_, _, Some(_)) => 5000,
                    _ => INFINITE,
                };
                unsafe { MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            }
        }
    }

    /// Looks, begins to look or stops, whichever is due. Returns `false` when nobody listens any more.
    fn follow(&mut self, covered: bool) -> bool {
        let over = self.left.is_some_and(|t| t.elapsed() > PATIENCE);
        if over || self.place.is_none() {
            self.left = None;
            if self.view.take().is_some() || self.hidden {
                self.last = Vec::new();
                if !(self.tell)(Seen::Plate(None)) {
                    return false;
                }
                self.leave_out(false);
            }
        }
        if self.card.as_ref().is_some_and(|c| self.view.is_none() && !covered && c.used.elapsed() > KEEP) {
            self.card = None;
        }
        if covered && self.view.is_none() && self.retry.is_none_or(|t| Instant::now() > t) {
            self.retry = None;
            if self.begin().is_err() {
                return self.give_up();
            }
        }
        let (Some(view), Some(card), Some(place)) = (&mut self.view, &mut self.card, self.place) else { return true };
        card.used = Instant::now();
        match view.next(card, place.seen) {
            Ok(Some(px)) if px != self.last => {
                let (w, h) = (place.seen.2 - place.seen.0, place.seen.3 - place.seen.1);
                let back = Backdrop::new(w as usize, h as usize, &px, place.blur);
                self.last = px;
                (self.tell)(Seen::Plate(Some(Panes::plate(&back, place.dark).placed(place.seen.0 as f32, place.seen.1 as f32))))
            }
            Ok(_) => true,
            Err(_) => self.give_up(),
        }
    }

    /// The display has changed, a game has it for itself, or this is a remote session: the wallpaper has to do for now.
    fn give_up(&mut self) -> bool {
        (self.view, self.card, self.last) = (None, None, Vec::new());
        self.retry = Some(Instant::now() + Duration::from_millis(700));
        let heard = (self.tell)(Seen::Plate(None));
        self.leave_out(false);
        heard
    }

    fn begin(&mut self) -> Result<()> {
        if !self.leave_out(true) {
            return Err(E_FAIL.into());
        }
        if self.card.is_none() {
            self.card = Some(Card::new(self.place.ok_or(E_FAIL)?.display)?);
        }
        // The Dock is still on the picture that is on the screen now.
        let _ = unsafe { DwmFlush().and_then(|_| DwmFlush()) };
        self.view = self.card.as_ref().map(View::new).transpose()?;
        Ok(())
    }

    fn leave_out(&mut self, on: bool) -> bool {
        if self.hidden == on {
            return true;
        }
        if !on {
            // First the Dock has to be drawn with the wallpaper again.
            let _ = unsafe { DwmFlush().and_then(|_| DwmFlush()) };
        }
        let done = unsafe { SetWindowDisplayAffinity(HWND(self.dock as *mut _), if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) }.is_ok();
        self.hidden = on && done;
        done
    }

    fn look_at_name(&self) -> bool {
        let Some(p) = self.place else { return true };
        let (w, h) = (p.names.2 - p.names.0, p.names.3 - p.names.1);
        if w <= 0 || h <= 0 {
            return true;
        }
        let px = window::capture(p.names.0 + p.origin.0, p.names.1 + p.origin.1, w, h);
        let back = Backdrop::new(w as usize, h as usize, &px, p.blur);
        (self.tell)(Seen::Name(Panes::label(&back, p.dark).placed(p.names.0 as f32, p.names.1 as f32)))
    }
}

struct Card {
    display: isize,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: IDXGIOutput1,
    used: Instant,
}

impl Card {
    fn new(display: isize) -> Result<Card> {
        unsafe {
            let output: IDXGIOutput1 = beat::output_of(display).ok_or(E_FAIL)?.cast()?;
            let adapter: IDXGIAdapter = output.GetParent()?;
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            Ok(Card { display, device: device.ok_or(E_FAIL)?, context: context.ok_or(E_FAIL)?, output, used: Instant::now() })
        }
    }
}

struct View {
    pictures: IDXGIOutputDuplication,
    /// A copy that the processor can read, and its size.
    copy: Option<(ID3D11Texture2D, (u32, u32))>,
    seen: Option<Area>,
}

impl View {
    fn new(card: &Card) -> Result<View> {
        unsafe {
            let pictures = card.output.DuplicateOutput(&card.device)?;
            let d = pictures.GetDesc();
            // A display that stands on its side hands out its pictures lying.
            let upright = matches!(d.Rotation, DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED);
            if !upright || d.ModeDesc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                return Err(E_NOTIMPL.into());
            }
            Ok(View { pictures, copy: None, seen: None })
        }
    }

    /// Waits up to a tenth of a second for something to change and returns what is in `area` then.
    fn next(&mut self, card: &Card, area: Area) -> Result<Option<Vec<[u8; 4]>>> {
        unsafe {
            let (mut info, mut picture) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match self.pictures.AcquireNextFrame(100, &mut info, &mut picture) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
                r => r?,
            }
            let new = self.seen != Some(area) || info.LastPresentTime != 0 && self.changed(&info, area);
            let px = match picture {
                Some(p) if new => self.read(card, &p.cast()?, area).map(Some),
                _ => Ok(None),
            };
            self.pictures.ReleaseFrame()?;
            if px.is_ok() && new {
                self.seen = Some(area);
            }
            px
        }
    }

    /// Whether the new picture differs from the one before in `area`.
    unsafe fn changed(&self, info: &DXGI_OUTDUPL_FRAME_INFO, area: Area) -> bool {
        let inside = |r: &RECT| touch((r.left, r.top, r.right, r.bottom), area);
        let size = info.TotalMetadataBufferSize as usize;
        unsafe {
            let mut need = 0;
            let mut moves = vec![DXGI_OUTDUPL_MOVE_RECT::default(); size / size_of::<DXGI_OUTDUPL_MOVE_RECT>() + 1];
            if self.pictures.GetFrameMoveRects((moves.len() * size_of::<DXGI_OUTDUPL_MOVE_RECT>()) as u32, moves.as_mut_ptr(), &mut need).is_err() {
                return true;
            }
            if moves[..need as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>()].iter().any(|m| inside(&m.DestinationRect)) {
                return true;
            }
            let mut dirty = vec![RECT::default(); size / size_of::<RECT>() + 1];
            if self.pictures.GetFrameDirtyRects((dirty.len() * size_of::<RECT>()) as u32, dirty.as_mut_ptr(), &mut need).is_err() {
                return true;
            }
            dirty[..need as usize / size_of::<RECT>()].iter().any(inside)
        }
    }

    unsafe fn read(&mut self, card: &Card, picture: &ID3D11Texture2D, area: Area) -> Result<Vec<[u8; 4]>> {
        let (w, h) = ((area.2 - area.0) as u32, (area.3 - area.1) as u32);
        unsafe {
            if self.copy.as_ref().is_none_or(|c| c.1 != (w, h)) {
                let d = D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..Default::default()
                };
                let mut t = None;
                card.device.CreateTexture2D(&d, None, Some(&mut t))?;
                self.copy = Some((t.ok_or(E_FAIL)?, (w, h)));
            }
            let copy = &self.copy.as_ref().ok_or(E_FAIL)?.0;
            let from = D3D11_BOX { left: area.0 as u32, top: area.1 as u32, front: 0, right: area.2 as u32, bottom: area.3 as u32, back: 1 };
            card.context.CopySubresourceRegion(copy, 0, 0, 0, 0, picture, 0, Some(&from));
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            card.context.Map(copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut px = Vec::with_capacity((w * h) as usize);
            for y in 0..h as usize {
                // Every row of the copy holds `w` pixels of four bytes, however long the rows are apart.
                px.extend_from_slice(std::slice::from_raw_parts(m.pData.cast::<u8>().add(y * m.RowPitch as usize).cast::<[u8; 4]>(), w as usize));
            }
            card.context.Unmap(copy, 0);
            Ok(px)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_overlaps_is_behind() {
        let dock = (100, 900, 500, 1000);
        assert!(touch((0, 0, 101, 901), dock) && touch((200, 950, 210, 960), dock));
        assert!(!touch((0, 0, 1000, 900), dock) && !touch((500, 0, 900, 2000), dock));
        // The same Dock on a display to the left: what is right of the main edge is not behind it.
        let there = on_desktop(dock, (-1920, 300));
        assert!(touch((-1500, 1250, -1400, 1400), there) && !touch((200, 950, 210, 960), there));
    }

    /// Prints how quickly pictures of the lower part of every display come: run it with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn how_quickly_it_sees() {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        for d in super::super::displays::list(true) {
            let card = Card::new(d.id).unwrap();
            let mut view = View::new(&card).unwrap();
            println!("{d:?}");
            for _ in 0..15 {
                let t = Instant::now();
                let px = view.next(&card, (500, d.size.1 - 180, 1940, d.size.1)).unwrap();
                let got = t.elapsed();
                if let Some(px) = px {
                    let t = Instant::now();
                    let back = Backdrop::new(1440, 180, &px, 16.5);
                    let pane = Panes::plate(&back, true);
                    println!("picture after {got:?}, glass in {:?}", t.elapsed());
                    drop(pane);
                }
            }
        }
    }
}
