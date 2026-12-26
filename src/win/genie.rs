//! Windows of other programs that fly into the Dock when they are minimized, and out of it again.
//!
//! The windows themselves are left alone. What flies is a picture, drawn in front of the screen, and all that is ever
//! asked of a window is to be minimized or restored, as its own button does. The one thing that is set on it is that
//! Windows does not play its own animation meanwhile. Whatever goes wrong, the window is where Windows puts it.
//!
//! The picture comes from Windows, which keeps the last one of every minimized window for previews. It is put into a
//! window of ours that nobody sees, and that is photographed (`portrait`). So no other window is in the way, and it does
//! not matter for how long the window has been away.
//!
//! In: Windows says that a window is being minimized only once its own animation has begun, and before that it has
//! turned pale already: many windows lose all of their colour together with the focus. So the photograph is taken when
//! the pointer comes near the buttons of the window (`watch`), or when the Dock or a menu asks for it. A window that is
//! put away by other means, with keys for example, goes as Windows does it.
//!
//! Out: the same photograph flies back, and once it has arrived the window is restored behind it.
//!
//! Neither change may be seen. A picture that is only drawn when the window goes comes one picture of the display too
//! late, and everything flickers. So it is drawn before, but cut off. It is shown when there is a new one with the button
//! pressed on it, or else in the moment in which the button is let go: then the window turns pale and goes under it. If there is no photograph yet, the live copy that
//! Windows has (`Still`) stands in for it. The shadow comes a moment later, when the one of the window goes. When the
//! window comes back it has its own shadow again: ours is cut off in the same moment, and our picture melts away over it.
//!
//! All of this lies where the window itself lies: in front of ordinary windows, but behind everything that is always on
//! top (`Keeper::level`), or else that would vanish for as long.

mod stretch;

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Direct3D11::{D3D11_BOX, ID3D11Device, ID3D11Multithread, ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{ClientToScreen, CreateRoundRectRgn, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, SetWindowRgn};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE, WaitForSingleObjectEx};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, GetSystemMetricsForDpi, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Interface, PCWSTR, Result, w};

use super::warp::{Look, Painter, Picture};
use super::{actions, apps, beat, corner, trace};
use crate::gfx::canvas::Rect;
use crate::ui::genie::{Effect, Flight, Shape, Target};
use crate::ui::side::{Side, Turn};

/// How long after the mouse button is let go a window may still be minimized by that.
const PATIENCE: Duration = Duration::from_millis(300);
/// A picture that is not there by then is not waited for, and neither is a window that does not come back.
const TOO_LATE: Duration = Duration::from_millis(600);
/// How much memory of the graphics card the photographs of minimized windows may take up. A window that fills a display of
/// 4K needs 44 MB.
const BUDGET: usize = 260 << 20;
/// A photograph from before the button was pressed is good for this long.
const FRESH: Duration = Duration::from_millis(2500);
/// How often a new one is taken while the pointer stays near the buttons.
const AGAIN: Duration = Duration::from_millis(1000);
/// By then a program that has just been started shows its window.
const SETTLED: Duration = Duration::from_secs(8);
/// How dark the shadow of the window in front is, and that of a dark window. All others have only this part of it. A window
/// that is minimized is one of those for a moment before it goes.
const SHADOW: f32 = 0.33;
const DEEP: f32 = 0.69;
const PALE: f32 = 0.577;
/// For how long our picture stays in front of a window that is back, and how long it takes to melt away then. At first
/// the window may show anything.
const SETTLE: f32 = 0.05;
/// A window through which the wallpaper shines gets its colour back that slowly after it has come to the front.
const COLOUR: f32 = 0.36;
/// For how long one picture stays under another until it is surely on the screen, and how long that one then takes to
/// melt away. The title of a window that is being minimized is paler than on the photograph.
const OVERLAP: f32 = 0.02;
const BLEND: f32 = 0.04;
const MELT: f32 = 0.09;

pub enum Ask {
    /// Where the icons of the programs are, in pixels of the screen, the edge of the Dock from which windows go in, and at
    /// which side of the display it stands. Without icons the Dock is not on the screen. While it hides, they lie outside.
    Dock(Vec<(String, Rect)>, f32, Side),
    Miniature(super::mini::Request),
    /// From now on windows go in another way.
    Effect(Effect),
    /// Bring these windows to the front, the first one on top.
    Restore(Vec<isize>),
    Minimize(Vec<isize>),
    /// The button that minimizes this window went down: everything is made ready. If the button itself stays in sight above
    /// that, the picture hides the window by the time it is let go.
    Ready(isize, bool),
    /// A window gets another place: what is seen of it now, and what will be. See `stretch`.
    Stretch(isize, RECT, RECT),
    /// For trying things out: leave all windows but this one alone, and take it that the pointer came near the
    /// buttons of one, that the mouse button went down on the one to minimize it, and that it was let go.
    Only(isize),
    /// A minimized window will not come back to where it was.
    Forget(isize),
    Hover(isize),
    Press(isize),
    Release,
    /// For trying things out too: whether the mouse button is held.
    Pretend(bool),
    Quit,
}

/// The way to the thread that lets windows fly. When this goes, everything is left as Windows has it.
pub struct Genie {
    hand: Hand,
    work: Option<JoinHandle<()>>,
}

/// The same way for other threads.
#[derive(Clone)]
pub struct Hand {
    ask: Sender<Ask>,
    thread: u32,
}

impl Hand {
    /// `false` when nobody is there any more to do it.
    pub fn send(&self, a: Ask) -> bool {
        let heard = self.ask.send(a).is_ok();
        wake(self.thread);
        heard
    }
}

impl Genie {
    /// Starts the thread. The windows fly behind those of `front`: the Dock and the menu bar.
    pub fn start(effect: Effect, front: Vec<isize>) -> Option<Genie> {
        let (ask, asked) = channel();
        let (ready, started) = channel();
        let work = std::thread::Builder::new().name("genie".into()).spawn(move || {
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                // The queue has to be there before anybody posts to it.
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                let _ = ready.send(GetCurrentThreadId());
            }
            // Nobody waits for the graphics card. Without one that can do this Windows does it as it always does.
            match Keeper::new(effect, front) {
                Ok(keeper) => keeper.run(asked),
                Err(_) => asked.iter().take_while(|a| !matches!(a, Ask::Quit)).for_each(|a| match a {
                    Ask::Stretch(id, ..) => super::snap::veiled(id, false),
                    Ask::Restore(windows) => actions::activate(&windows),
                    Ask::Minimize(windows) => actions::minimize(&windows),
                    _ => {}
                }),
            }
        }).ok()?;
        Some(Genie { hand: Hand { ask, thread: started.recv().ok()? }, work: Some(work) })
    }

    /// `false` when nobody is there any more to do it.
    pub fn send(&self, a: Ask) -> bool {
        self.hand.send(a)
    }

    pub fn hand(&self) -> Hand {
        self.hand.clone()
    }
}

impl Drop for Genie {
    fn drop(&mut self) {
        self.send(Ask::Quit);
        if let Some(w) = self.work.take() {
            let _ = w.join();
        }
    }
}

/// The program of a window, as the Dock knows it.
pub fn program_of(id: isize) -> Option<String> {
    apps::id_of(hwnd(id))
}

pub(super) fn wake(thread: u32) {
    let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
}

thread_local! {
    static EVENTS: RefCell<Vec<(u32, isize)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn happened(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && child == 0 {
        EVENTS.with(|e| {
            if let Ok(mut e) = e.try_borrow_mut() {
                e.push((event, h.0 as isize));
            }
        });
    }
}

pub(super) unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

pub(super) const CLASS: PCWSTR = w!("OrchardGenie");

fn hwnd(id: isize) -> HWND {
    HWND(id as *mut _)
}

fn is_empty(r: RECT) -> bool {
    r.left >= r.right || r.top >= r.bottom
}

fn rect(r: RECT) -> Rect {
    Rect::new(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}

/// Lets Windows play its own animations for a window, or not. Fails for programs that run as administrator.
pub(super) fn let_windows_animate(id: isize, on: bool) -> bool {
    let off = BOOL::from(!on);
    unsafe { DwmSetWindowAttribute(hwnd(id), DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const off).cast(), 4).is_ok() }
}

fn has<T: Default>(h: HWND, what: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut t = T::default();
    unsafe { DwmGetWindowAttribute(h, what, (&raw mut t).cast(), size_of::<T>() as u32).ok()? };
    Some(t)
}

/// The part of a window that is seen: without the invisible border by which it can be resized.
pub(super) fn frame_of(id: isize) -> Option<RECT> {
    // While a window is minimized it is far away from everything.
    has::<RECT>(hwnd(id), DWMWA_EXTENDED_FRAME_BOUNDS).filter(|r| r.left > -30000 && !is_empty(*r) && !unsafe { IsIconic(hwnd(id)) }.as_bool())
}

/// The display on which most of a rectangle lies.
fn display_of(r: RECT) -> Option<MONITORINFO> {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut m) }.as_bool().then_some(m)
}

/// Whether the user wants windows to move at all.
pub fn is_wanted() -> bool {
    let mut info = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, iMinAnimate: 1 };
    let mut inside = BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETANIMATION, info.cbSize, Some((&raw mut info).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut inside).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    info.iMinAnimate != 0 && inside.as_bool()
}

/// Whether a window at `frame` on `display` is an ordinary one that may be shown.
fn may_fly(id: isize, frame: RECT, display: RECT) -> bool {
    let h = hwnd(id);
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32);
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        if GetAncestor(h, GA_ROOT) != h || !IsWindowVisible(h).as_bool() || !style.contains(WS_MINIMIZEBOX) || ex.contains(WS_EX_TOOLWINDOW) {
            return false;
        }
        // What must not be on pictures of the screen stays away from here too.
        let mut hidden = 0;
        let secret = GetWindowDisplayAffinity(h, &mut hidden).is_ok() && hidden != 0;
        // A game or a film: there is no Dock then, and it may have the display for itself. A display without a taskbar is
        // filled by ordinary windows too.
        let whole = !IsZoomed(h).as_bool() && frame.left <= display.left && frame.top <= display.top && frame.right >= display.right && frame.bottom >= display.bottom;
        !secret && !whole && has::<u32>(h, DWMWA_CLOAKED).unwrap_or(0) == 0 && frame.right - frame.left > 40 && frame.bottom - frame.top > 40
    }
}

pub(super) fn look_of(id: isize) -> Look {
    let h = hwnd(id);
    let k = (unsafe { GetDpiForWindow(h) }.max(96)) as f32 / 96.0;
    // Orchard's own finder draws its shadow itself, and its corners are clear in the picture already.
    if is_finder(h) {
        let (blur, drop, strength) = crate::ui::finder::SHADOW;
        return Look { radius: 0.0, strength, reach: blur * k, drop: drop * k, grow: blur * 0.5 * k, strip: 0.0 };
    }
    // Windows cuts the corners only off windows that stand free.
    let free = unsafe { !IsZoomed(h).as_bool() && !IsWindowArranged(h).as_bool() };
    // The shadow is the one that Windows gives the window in front, as measured on the screen.
    let dark = has::<BOOL>(h, DWMWA_USE_IMMERSIVE_DARK_MODE).is_some_and(|d| d.as_bool());
    Look { radius: if free { 8.0 * k } else { 0.0 }, strength: if dark { DEEP } else { SHADOW }, reach: 45.0 * k, drop: 21.0 * k, grow: 0.0, strip: 0.0 }
}

fn pointer() -> POINT {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

/// Whether a picture shows a window that is as large as this.
fn is_as_large(picture: (u32, u32), frame: RECT) -> bool {
    (picture.0 as i32).abs_diff(frame.right - frame.left) < 25 && (picture.1 as i32).abs_diff(frame.bottom - frame.top) < 25
}

/// Whether a window on this display can fly to an icon: it is there, or right behind the edge while the Dock hides. Then
/// it may lie on the next display, but the edge from which windows go in is still that of its own.
fn is_within_reach(display: Rect, icon: Rect, edge: f32, side: Side) -> bool {
    let turn = Turn::plain(side);
    let (d, i, e) = (turn.lay_rect(display), turn.lay_rect(icon), turn.lay((edge, edge)).1);
    (d.x..d.right()).contains(&i.cx()) && (d.y..d.bottom() + 2.5 * i.h).contains(&i.cy()) && e > d.y + 1.0 && e <= d.bottom() + 0.5
}

/// Whether it is a window of Orchard's own finder.
fn is_finder(h: HWND) -> bool {
    apps::class_of(h) == "OrchardFinder"
}

/// Whether the wallpaper shines through a window. Those of the frameworks of Windows do not say so themselves.
pub(super) fn is_tinted(h: HWND) -> bool {
    let kind = has::<i32>(h, DWMWA_SYSTEMBACKDROP_TYPE).unwrap_or(0);
    (2..=4).contains(&kind) || matches!(apps::class_of(h).as_str(), "ApplicationFrameWindow" | "WinUIDesktopWin32WindowClass" | "CabinetWClass")
}

pub(super) fn is_on_top(h: HWND) -> bool {
    WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32).contains(WS_EX_TOPMOST)
}

/// All windows from the first one down.
pub(super) fn in_order() -> impl Iterator<Item = HWND> {
    let first = unsafe { GetTopWindow(None) }.ok();
    // The order may change meanwhile: never round and round.
    std::iter::successors(first, |h| unsafe { GetWindow(*h, GW_HWNDNEXT) }.ok()).take_while(|h| !h.is_invalid()).take(5000)
}

/// Whether an ordinary window lies over this one, although it is the one in front.
fn is_overlapped(id: isize, frame: RECT) -> bool {
    in_order().take_while(|h| h.0 as isize != id).any(|h| unsafe {
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        let own = GetWindow(h, GW_OWNER).is_ok_and(|o| o.0 as isize == id);
        !ex.contains(WS_EX_TOPMOST)
            && !ex.contains(WS_EX_TRANSPARENT)
            && !own
            // The buttons that Orchard has put on it.
            && apps::class_of(h) != "OrchardLayer"
            && has::<u32>(h, DWMWA_CLOAKED).unwrap_or(0) == 0
            && frame_of(h.0 as isize).is_some_and(|f| IsWindowVisible(h).as_bool() && f.left < frame.right && frame.left < f.right && f.top < frame.bottom && frame.top < f.bottom)
    })
}

/// Makes a window of ours that lets the mouse through, right behind `front`. It is always on top too: a window that comes to
/// the front while another one flies must not cover that.
fn pane(area: RECT, front: HWND) -> Result<HWND> {
    unsafe {
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let new = CreateWindowExW(ex, CLASS, w!("Orchard Genie"), WS_POPUP, area.left, area.top, w, h, None, None, Some(GetModuleHandleW(None)?.into()), None)?;
        let _ = SetLayeredWindowAttributes(new, COLORREF(0), 255, LWA_ALPHA);
        let_windows_animate(new.0 as isize, false);
        let _ = SetWindowPos(new, Some(front), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        Ok(new)
    }
}

/// A photograph of a window, and what has to stay for as long as it is used.
pub(super) struct Shot {
    pub(super) texture: ID3D11Texture2D,
    /// The part of it that shows the window.
    pub(super) part: D3D11_BOX,
    _frame: Direct3D11CaptureFrame,
}

/// Photographs a window as Windows shows it in previews, also one that is minimized. That takes about 50 ms.
pub(super) fn portrait(device: &ID3D11Device, of: isize) -> Result<Shot> {
    /// Gone at the end, whatever happens.
    struct Booth(HWND, isize);
    impl Drop for Booth {
        fn drop(&mut self) {
            unsafe {
                let _ = DwmUnregisterThumbnail(self.1);
                let _ = DestroyWindow(self.0);
            }
        }
    }
    unsafe {
        let window = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASS, w!("Orchard Portrait"), WS_POPUP, 0, 0, 1, 1, None, None, Some(GetModuleHandleW(None)?.into()), None)?;
        let mut booth = Booth(window, 0);
        // Not to be seen by anybody from the first moment on. Windows draws it all the same.
        let on = BOOL(1);
        DwmSetWindowAttribute(window, DWMWA_CLOAK, (&raw const on).cast(), 4)?;
        booth.1 = DwmRegisterThumbnail(window, hwnd(of))?;
        let size = DwmQueryThumbnailSourceSize(booth.1)?;
        let all = RECT { left: 0, top: 0, right: size.cx.max(1), bottom: size.cy.max(1) };
        SetWindowPos(window, None, 0, 0, all.right, all.bottom, SWP_NOZORDER | SWP_NOACTIVATE)?;
        let look = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY, rcDestination: all, opacity: 255, fVisible: true.into(), ..Default::default() };
        DwmUpdateThumbnailProperties(booth.1, &look)?;
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);

        let item: GraphicsCaptureItem = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(window)?;
        let camera: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
        let roll = Direct3D11CaptureFramePool::CreateFreeThreaded(&camera, DirectXPixelFormat::B8G8R8A8UIntNormalized, 1, item.Size()?)?;
        let session = roll.CreateCaptureSession(&item)?;
        // Windows 10 cannot leave these out, but nobody sees them there either.
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture()?;
        let began = Instant::now();
        let frame = loop {
            match roll.TryGetNextFrame() {
                Ok(f) => break f,
                Err(e) if began.elapsed() > TOO_LATE => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        let _ = session.Close();
        let texture = frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
        let part = D3D11_BOX { left: 0, top: 0, front: 0, right: size.cx as u32, bottom: size.cy as u32, back: 1 };
        Ok(Shot { texture, part, _frame: frame })
    }
}

/// What Windows shows of another window in previews, right in its place. It is there at once, unlike a photograph: for
/// clicks that are quicker than that. The first time takes Windows a moment too, so the one of the window in front is
/// always kept ready.
struct Still {
    of: isize,
    window: HWND,
    picture: isize,
}

impl Still {
    /// It shows nothing yet.
    fn new(of: isize, front: HWND) -> Result<Still> {
        unsafe {
            let window = pane(RECT { left: 0, top: 0, right: 1, bottom: 1 }, front)?;
            let mut s = Still { of, window, picture: 0 };
            // Windows would round its corners, but give it a shadow too.
            let corners = DWMWCP_DONOTROUND;
            let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const corners).cast(), 4);
            s.picture = DwmRegisterThumbnail(window, hwnd(of))?;
            s.look(1, 1, 0)?;
            appear(window);
            Ok(s)
        }
    }

    fn look(&self, w: i32, h: i32, opacity: u8) -> Result<()> {
        let look = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            rcDestination: RECT { left: 0, top: 0, right: w, bottom: h },
            opacity,
            fVisible: true.into(),
            ..Default::default()
        };
        unsafe { DwmUpdateThumbnailProperties(self.picture, &look) }
    }

    /// Covers the window at `frame` with it.
    fn cover(&self, frame: RECT, radius: f32, front: HWND) {
        let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
        unsafe {
            let _ = SetWindowPos(self.window, Some(front), frame.left, frame.top, w, h, SWP_NOACTIVATE);
            if radius > 0.0 {
                let d = (radius * 2.0).round() as i32;
                SetWindowRgn(self.window, Some(CreateRoundRectRgn(0, 0, w + 1, h + 1, d, d)), false);
            }
        }
        let _ = self.look(w, h, 255);
    }

    fn fade(&self, solid: f32) {
        let _ = unsafe { SetLayeredWindowAttributes(self.window, COLORREF(0), (solid.clamp(0.0, 1.0) * 255.0).round() as u8, LWA_ALPHA) };
    }
}

impl Drop for Still {
    fn drop(&mut self) {
        unsafe {
            let _ = DwmUnregisterThumbnail(self.picture);
            let _ = DestroyWindow(self.window);
        }
    }
}

pub(super) fn appear(window: HWND) {
    let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
}

/// The part of the screen in which one window flies.
pub(super) struct Stage {
    pub(super) window: HWND,
    pub(super) area: RECT,
    pub(super) chain: IDXGISwapChain2,
    pub(super) view: ID3D11RenderTargetView,
    /// Set when Windows has taken the last picture.
    pub(super) ready: HANDLE,
    composer: IDCompositionDevice,
    visual: IDCompositionVisual,
    /// Keeps the picture on the window.
    _target: IDCompositionTarget,
}

impl Stage {
    pub(super) fn new(card: &Card, area: RECT, front: HWND) -> Result<Stage> {
        unsafe {
            let d = DXGI_SWAP_CHAIN_DESC1 {
                Width: (area.right - area.left) as u32,
                Height: (area.bottom - area.top) as u32,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                ..Default::default()
            };
            let chain: IDXGISwapChain2 = card.factory.CreateSwapChainForComposition(&card.painter.device, &d, None)?.cast()?;
            chain.SetMaximumFrameLatency(1)?;
            let mut view = None;
            card.painter.device.CreateRenderTargetView(&chain.GetBuffer::<ID3D11Texture2D>(0)?, None, Some(&mut view))?;
            let view = view.ok_or(E_FAIL)?;
            let window = pane(area, front)?;
            let tree = || -> Result<_> {
                let target = card.composer.CreateTargetForHwnd(window, true)?;
                let visual = card.composer.CreateVisual()?;
                visual.SetContent(&chain)?;
                target.SetRoot(&visual)?;
                card.composer.Commit()?;
                Ok((target, visual))
            };
            match tree() {
                Ok((target, visual)) => Ok(Stage { window, area, ready: chain.GetFrameLatencyWaitableObject(), chain, view, composer: card.composer.clone(), visual, _target: target }),
                Err(e) => {
                    let _ = DestroyWindow(window);
                    Err(e)
                }
            }
        }
    }

    fn show(&self, painter: &mut Painter, shape: &Shape, picture: &Picture, look: &Look) -> Result<()> {
        let a = self.area;
        painter.draw(&self.view, (a.right - a.left, a.bottom - a.top), (a.left, a.top), shape, picture, look)?;
        unsafe { self.chain.Present(1, DXGI_PRESENT(0)).ok() }
    }

    /// Shows only the window at `frame`, without the thin line around it: the window that lies under it has that itself, and
    /// both lines together would be twice as strong.
    fn cut_to(&self, id: isize, frame: RECT, radius: f32) {
        let h = hwnd(id);
        let mut line = has::<u32>(h, DWMWA_VISIBLE_FRAME_BORDER_THICKNESS).unwrap_or(1).min(8) as i32;
        let mut radius = radius;
        if is_finder(h) {
            // Its corners are its own, and clear in the picture. They begin a little further from the corner than an arc.
            let k = unsafe { GetDpiForWindow(h) }.max(96) as f32 / 96.0;
            (line, radius) = (k.ceil() as i32, crate::ui::finder::RADIUS * 1.28 * k);
        }
        let inner = RECT { left: frame.left + line, top: frame.top + line, right: frame.right - line, bottom: frame.bottom - line };
        let _ = self.cut(Some((inner, (radius - line as f32).max(0.0))));
    }

    /// Shows only what lies in a rectangle with round corners, or all of it. Nothing has to be drawn for that.
    fn cut(&self, part: Option<(RECT, f32)>) -> Result<()> {
        unsafe {
            let Some((part, radius)) = part else {
                self.visual.SetClip(None::<&IDCompositionClip>)?;
                return self.composer.Commit();
            };
            let r = rect(part).shift(-self.area.left as f32, -self.area.top as f32);
            let c = self.composer.CreateRectangleClip()?;
            c.SetLeft2(r.x)?;
            c.SetTop2(r.y)?;
            c.SetRight2(r.right())?;
            c.SetBottom2(r.bottom())?;
            use IDCompositionRectangleClip as C;
            for corner in [C::SetTopLeftRadiusX2, C::SetTopLeftRadiusY2, C::SetTopRightRadiusX2, C::SetTopRightRadiusY2] {
                corner(&c, radius)?;
            }
            for corner in [C::SetBottomLeftRadiusX2, C::SetBottomLeftRadiusY2, C::SetBottomRightRadiusX2, C::SetBottomRightRadiusY2] {
                corner(&c, radius)?;
            }
            self.visual.SetClip(&c)?;
            self.composer.Commit()
        }
    }

    /// Puts it right behind `front` again.
    fn raise(&self, front: HWND) {
        let _ = unsafe { SetWindowPos(self.window, Some(front), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }

    /// 1 is solid, 0 is gone.
    fn fade(&self, solid: f32) {
        let _ = unsafe { SetLayeredWindowAttributes(self.window, COLORREF(0), (solid.clamp(0.0, 1.0) * 255.0).round() as u8, LWA_ALPHA) };
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.window);
            let _ = CloseHandle(self.ready);
        }
    }
}

pub(super) struct Card {
    pub(super) painter: Painter,
    factory: IDXGIFactory2,
    composer: IDCompositionDevice,
}

impl Card {
    pub(super) fn new() -> Result<Card> {
        unsafe {
            // The one that the main display is connected to: pictures need not go from one card to another.
            let adapter = beat::main_output().and_then(|o| o.GetParent::<IDXGIAdapter>().ok());
            let painter = Painter::new(adapter.as_ref())?;
            // Windows takes its photographs with it on threads of its own.
            let _ = painter.device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let device: IDXGIDevice = painter.device.cast()?;
            let factory: IDXGIFactory2 = device.GetAdapter()?.GetParent()?;
            Ok(Card { painter, factory, composer: DCompositionCreateDevice(&device)? })
        }
    }
}

enum State {
    /// May be minimized soon. After that time it will not be.
    Ready(Option<Instant>),
    /// Is minimized and comes out as soon as there is a picture.
    Coming,
    Flying(Flight),
    /// The window is being restored behind the picture. Since when, and since when it is back.
    Landed(Instant, Option<Instant>),
}

/// A window that is on its way, or may soon be.
struct Guest {
    id: isize,
    /// Its program, which has the icon.
    program: Option<String>,
    frame: RECT,
    display: RECT,
    look: Look,
    still: Option<Still>,
    picture: Option<Picture>,
    stage: Option<Stage>,
    state: State,
    /// Whether it is minimized already, and whether we are to do that once there is a picture.
    gone: bool,
    asked: bool,
    /// Whether it is certain that the button that was pressed is the one to minimize it.
    sure: bool,
    /// Whether that is one of ours, which stays in sight above the picture: then this may lie there from the start.
    early: bool,
    /// Since when its picture or its live copy lies in front of it.
    covered: Option<Instant>,
    /// How dark its shadow is, while it is in its place and elsewhere.
    rest: f32,
    full: f32,
    /// Where the mouse button went down.
    pressed: POINT,
    /// Since when its picture is drawn.
    drawn: Option<Instant>,
    /// Whether it still has to be brought to the front once it is back.
    quiet: bool,
    /// For how long its picture stays in front of it once it is back.
    settle: f32,
    /// Whether nothing but the window itself is left of its picture.
    trimmed: bool,
    /// Since when it waits for whatever is next.
    since: Instant,
}

/// Where a window is when it is not minimized: once it is, Windows does not say that any more in all cases.
#[derive(Clone, Copy)]
struct Place {
    id: isize,
    frame: RECT,
    look: Look,
}

impl Place {
    fn of(id: isize) -> Option<Place> {
        Some(Place { id, frame: frame_of(id)?, look: look_of(id) })
    }

    /// Where a minimized window will be that has never been in front since we are here.
    fn once_restored(id: isize) -> Option<Place> {
        let h = hwnd(id);
        unsafe {
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            GetWindowPlacement(h, &mut p).ok()?;
            let look = Look { radius: 0.0, ..look_of(id) };
            let r = p.rcNormalPosition;
            let m = display_of(r)?;
            if p.flags.contains(WPF_RESTORETOMAXIMIZED) {
                return Some(Place { id, frame: m.rcWork, look });
            }
            // Of a window at the side of the screen it says only where that was before.
            if IsWindowArranged(h).as_bool() {
                return None;
            }
            // It counts from the corner of the part of the display that is free for windows, and with the invisible border.
            let (x, y) = (m.rcWork.left - m.rcMonitor.left, m.rcWork.top - m.rcMonitor.top);
            let dpi = GetDpiForWindow(h);
            let sized = WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32).contains(WS_THICKFRAME);
            let border = if sized { GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) - 1 } else { 0 };
            let frame = RECT { left: r.left + x + border, top: r.top + y, right: r.right + x - border, bottom: r.bottom + y - border };
            Some(Place { id, frame, look: look_of(id) })
        }
    }
}

/// What will be seen of a minimized window once it is restored.
pub(super) fn frame_once_restored(id: isize) -> Option<RECT> {
    Place::once_restored(id).map(|p| p.frame)
}

/// A window, its photograph, and whether that was the window in front all the while.
type Taken = (isize, Result<Shot>, bool);

struct Keeper {
    effect: Effect,
    /// The windows of Orchard that stay in front.
    above: Vec<isize>,
    card: Card,
    icons: Vec<(String, Rect)>,
    edge: f32,
    side: Side,
    guests: Vec<Guest>,
    /// The window in front, and where those were that are minimized now.
    front: isize,
    place: Option<Place>,
    still: Option<Still>,
    places: Vec<Place>,
    /// Photographs of the window in front and of minimized ones, and when they were taken.
    album: Vec<(isize, Picture, Instant)>,
    /// Which window is being photographed now, and since when.
    shooting: Option<(isize, Instant)>,
    only: Option<isize>,
    /// Whether the mouse button is held, when that is only made up.
    pretend: Option<bool>,
    /// Follows the window in front.
    hook: HWINEVENTHOOK,
    shots: Receiver<Taken>,
    send_shot: Sender<Taken>,
    /// Of the main display, as it is now.
    beat: beat::Beat,
    last: Instant,
    /// Whether the window in front is one that does not tell when its buttons are pressed, and whether the mouse button
    /// is held on them.
    silent: bool,
    held: bool,
    /// When the window in front came there.
    came: Instant,
    /// When it was asked last to minimize a window or to bring one back.
    wished: Instant,
    stretches: Vec<stretch::Stretch>,
    befores: Receiver<stretch::Before>,
    send_before: Sender<stretch::Before>,
}

impl Keeper {
    fn new(effect: Effect, above: Vec<isize>) -> Result<Keeper> {
        let card = Card::new()?;
        unsafe {
            let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: GetModuleHandleW(None)?.into(), lpszClassName: CLASS, ..Default::default() };
            RegisterClassW(&class);
            for (a, b) in [
                (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
                (EVENT_SYSTEM_CAPTURESTART, EVENT_SYSTEM_CAPTURESTART),
                (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            ] {
                // Orchard's own finder flies too.
                SetWinEventHook(a, b, None, Some(happened), 0, 0, WINEVENT_OUTOFCONTEXT);
            }
        }
        let (send_shot, shots) = channel();
        let (send_before, befores) = channel();
        let mut k = Keeper {
            effect,
            above,
            card,
            icons: Vec::new(),
            edge: 0.0,
            side: Side::Bottom,
            guests: Vec::new(),
            front: 0,
            place: None,
            still: None,
            places: Vec::new(),
            album: Vec::new(),
            shooting: None,
            only: None,
            pretend: None,
            hook: HWINEVENTHOOK::default(),
            shots,
            send_shot,
            beat: beat::Beat::new(),
            last: Instant::now(),
            silent: false,
            held: false,
            came: Instant::now(),
            wished: Instant::now(),
            stretches: Vec::new(),
            befores,
            send_before,
        };
        k.come_forward(unsafe { GetForegroundWindow() }.0 as isize);
        Ok(k)
    }

    fn run(mut self, asked: Receiver<Ask>) {
        let mut thumbnails = Vec::new();
        loop {
            let mut m = MSG::default();
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&m) };
            }
            for (event, id) in EVENTS.with_borrow_mut(std::mem::take) {
                self.on(event, id);
            }
            while let Ok(taken) = self.shots.try_recv() {
                self.take_picture(taken);
            }
            while let Ok(before) = self.befores.try_recv() {
                self.take_before(before);
            }
            loop {
                match asked.try_recv() {
                    Ok(Ask::Dock(icons, edge, side)) => (self.icons, self.edge, self.side) = (icons, edge, side),
                    Ok(Ask::Miniature(r)) => thumbnails.push(r),
                    Ok(Ask::Effect(effect)) => self.effect = effect,
                    Ok(Ask::Restore(windows)) => super::stage::pick(&windows).iter().rev().for_each(|w| self.restore(*w)),
                    Ok(Ask::Minimize(windows)) => windows.iter().for_each(|w| self.minimize(*w)),
                    Ok(Ask::Ready(id, above)) if id == self.front => {
                        if Place::of(id).is_some_and(|p| self.prepare(p, false, true))
                            && let Some(g) = self.guest(id)
                        {
                            g.early = above;
                        }
                    }
                    Ok(Ask::Ready(..)) => {}
                    Ok(Ask::Stretch(id, from, to)) => self.stretch(id, from, to),
                    Ok(Ask::Forget(id)) => self.places.retain(|p| p.id != id),
                    Ok(Ask::Only(id)) => {
                        self.come_forward(id);
                        self.only = Some(id);
                    }
                    Ok(Ask::Hover(id)) => self.shoot(id),
                    Ok(Ask::Press(id)) => {
                        self.pretend = Some(true);
                        Place::of(id).map(|p| self.prepare(p, false, true));
                    }
                    Ok(Ask::Release) => self.pretend = Some(false),
                    Ok(Ask::Pretend(held)) => self.pretend = Some(held),
                    Ok(Ask::Quit) | Err(TryRecvError::Disconnected) => return self.end(),
                    Err(TryRecvError::Empty) => break,
                }
            }
            let soon = self.watch();
            if !self.step() {
                // A tiny CPU copy of the cached frame, only when no animation is competing for the GPU.
                for request in thumbnails.drain(..) {
                    if let Some((_, picture, _)) = self.album.iter().find(|p| p.0 == request.window)
                        && unsafe { IsIconic(hwnd(request.window)) }.as_bool()
                        && let Ok(b) = self.card.painter.thumbnail(picture)
                    {
                        request.ready(b);
                    }
                }
                if self.guests.iter().any(|g| matches!(g.state, State::Ready(_))) {
                    // The moment in which the button is let go must not be missed, and Windows wakes nobody that exactly.
                    std::thread::sleep(Duration::from_millis(1));
                } else {
                    let wait = soon.min(if self.guests.is_empty() { INFINITE } else { 10 });
                    unsafe { MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
                }
            }
        }
    }

    fn guest(&mut self, id: isize) -> Option<&mut Guest> {
        self.guests.iter_mut().find(|g| g.id == id)
    }

    /// Leaves everything as Windows has it.
    fn end(&mut self) {
        let all: Vec<isize> = self.guests.iter().map(|g| g.id).collect();
        all.into_iter().for_each(|id| self.give_up(id));
    }

    fn on(&mut self, event: u32, id: isize) {
        if event == EVENT_SYSTEM_FOREGROUND {
            self.is_about_to_go(id);
        }
        if self.only.is_some_and(|o| o != id) {
            return;
        }
        match event {
            EVENT_SYSTEM_FOREGROUND => self.come_forward(id),
            EVENT_OBJECT_LOCATIONCHANGE if id == self.front => {
                self.place = Place::of(id).or(self.place);
                // It was another button, and the window has moved from under its copy.
                if self.guest(id).is_some_and(|g| matches!(g.state, State::Ready(_)) && !g.gone && frame_of(id).is_some_and(|f| f != g.frame)) {
                    self.leave(id);
                }
            }
            EVENT_SYSTEM_CAPTURESTART => {
                let root = unsafe { GetAncestor(hwnd(id), GA_ROOT) };
                if let Some(place) = Place::of(root.0 as isize)
                    && let Some(sure) = is_on_minimize_button(root, place.frame)
                {
                    self.prepare(place, false, sure);
                }
            }
            EVENT_SYSTEM_MINIMIZESTART => self.is_minimized(id),
            // Something else has brought it back, or we have.
            EVENT_SYSTEM_MINIMIZEEND if self.guest(id).is_some_and(|g| matches!(g.state, State::Landed(..))) => self.is_back(id),
            EVENT_SYSTEM_MINIMIZEEND if self.guest(id).is_some_and(|g| g.gone) => self.leave(id),
            _ => {}
        }
    }

    fn is_held(&self) -> bool {
        self.pretend.unwrap_or_else(|| unsafe { GetAsyncKeyState(super::physical(VK_LBUTTON).0 as i32) } < 0)
    }

    /// Looks where the pointer is: near the buttons of the window in front that is photographed. The frame around a
    /// program from the Store also tells nobody that one of its buttons is pressed, so that is looked after here. Returns
    /// after how many milliseconds to look again.
    fn watch(&mut self) -> u32 {
        let Some(place) = self.place.filter(|p| p.id == self.front && self.pretend.is_none() && self.only.is_none_or(|o| o == p.id)) else { return INFINITE };
        if self.still.is_none() {
            // A program that has just been started comes to the front before its window can be seen.
            if self.came.elapsed() > SETTLED {
                return INFINITE;
            }
            self.place = Place::of(self.front).or(self.place);
            self.keep_ready();
            return 150;
        }
        let (h, p) = (hwnd(self.front), pointer());
        let k = unsafe { GetDpiForWindow(h) }.max(96) as f32 / 96.0;
        let away = from_buttons(p, place.frame, k);
        if away > 0.0 {
            self.held = false;
            // The pointer needs longer from there than this.
            return if away < 250.0 { 20 } else { 70 };
        }
        if self.photograph(place.id, AGAIN).is_none() && unsafe { GetAncestor(WindowFromPoint(p), GA_ROOT) } == h {
            self.shoot(place.id);
        }
        let (before, held) = (self.held, self.is_held());
        self.held = held;
        if self.silent
            && self.held
            && !before
            && let Some(sure) = is_on_minimize_button(h, place.frame)
        {
            self.prepare(place, false, sure);
        }
        if self.silent { 4 } else { 20 }
    }

    /// The photograph of a window that is not older than that.
    fn photograph(&self, id: isize, age: Duration) -> Option<Picture> {
        self.album.iter().find(|a| a.0 == id && a.2.elapsed() < age).map(|a| a.1.clone())
    }

    /// Photographs a window, away from everything that moves.
    fn shoot(&mut self, id: isize) {
        if self.shooting.is_some_and(|s| s.0 == id && s.1.elapsed() < TOO_LATE) {
            return;
        }
        self.shooting = Some((id, Instant::now()));
        let (send, thread) = (self.send_shot.clone(), unsafe { GetCurrentThreadId() });
        let device = self.card.painter.device.clone();
        std::thread::spawn(move || {
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let in_front = || unsafe { GetForegroundWindow() } == hwnd(id);
            let before = in_front();
            let shot = portrait(&device, id);
            let _ = send.send((id, shot, before && in_front()));
            wake(thread);
        });
    }

    fn come_forward(&mut self, id: isize) {
        if id == self.front {
            return;
        }
        self.silent = super::apps::class_of(hwnd(id)) == "ApplicationFrameWindow";
        // The next window comes to the front before the one that was there is reported to be minimized.
        self.remember();
        (self.front, self.place, self.came) = (id, Place::of(id), Instant::now());
        // Photographs are kept of minimized windows only.
        self.album.retain(|a| unsafe { IsIconic(hwnd(a.0)) }.as_bool());
        self.still = None;
        self.keep_ready();
        // The program in front is the only one whose windows are followed: all of them would tell far too much.
        unsafe {
            if !self.hook.is_invalid() {
                let _ = UnhookWinEvent(self.hook);
            }
            let mut program = 0;
            GetWindowThreadProcessId(hwnd(id), Some(&mut program));
            let flags = WINEVENT_OUTOFCONTEXT;
            self.hook = if program == 0 { HWINEVENTHOOK::default() } else { SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(happened), program, 0, flags) };
        }
    }

    /// Another window comes to the front: one whose button was pressed is on its way out. It takes one picture of the
    /// display until our shadow is there, and by then its own is gone.
    fn is_about_to_go(&mut self, next: isize) {
        for i in 0..self.guests.len() {
            let g = &self.guests[i];
            if g.id != next && !g.gone && matches!(g.state, State::Ready(_)) {
                self.cover(i, true);
            }
        }
    }

    /// Puts the picture of a window in front of it, or the live copy if there is none yet, with or without a shadow.
    fn cover(&mut self, i: usize, shadow: bool) {
        let level = self.level(self.guests[i].id, false);
        let g = &mut self.guests[i];
        if g.drawn.is_none()
            && g.covered.is_none()
            && let Some(s) = &g.still
        {
            s.cover(g.frame, g.look.radius, level);
        }
        if let Some(s) = g.stage.as_ref().filter(|_| shadow || g.drawn.is_some()) {
            if shadow {
                let _ = s.cut(None);
            } else {
                s.cut_to(g.id, g.frame, g.look.radius);
            }
        }
        g.covered.get_or_insert_with(Instant::now);
    }

    /// Has a copy of the window in front at hand.
    fn keep_ready(&mut self) {
        let place = Place::of(self.front);
        if self.still.is_none() && place.is_some_and(|p| display_of(p.frame).is_some_and(|m| may_fly(p.id, p.frame, m.rcMonitor))) {
            self.still = Still::new(self.front, self.level(self.front, false)).ok();
        }
    }

    /// Keeps in mind where the window in front is.
    fn remember(&mut self) {
        if let Some(p) = self.place {
            self.places.retain(|o| o.id != p.id && unsafe { IsWindow(Some(hwnd(o.id))) }.as_bool());
            self.places.push(p);
        }
    }

    fn is_minimized(&mut self, id: isize) {
        let ready = self.guests.iter().position(|g| g.id == id && matches!(g.state, State::Ready(_)));
        if let Some(i) = ready {
            // First of all: every moment counts.
            self.cover(i, true);
            (self.guests[i].gone, self.guests[i].since) = (true, Instant::now());
            self.set_off(id);
        } else if self.guest(id).is_some_and(|g| matches!(g.state, State::Landed(..))) {
            self.leave(id);
        }
        if id == self.front {
            self.remember();
        }
    }

    /// Gets everything ready for a window to be minimized. Returns whether it will fly.
    fn prepare(&mut self, p: Place, asked: bool, sure: bool) -> bool {
        if let Some(g) = self.guest(p.id) {
            g.asked |= asked;
            return matches!(g.state, State::Ready(_));
        }
        self.invite(p, State::Ready(None), false, asked, sure)
    }

    /// Takes a window under our care, if it may be, and has it photographed.
    fn invite(&mut self, p: Place, state: State, gone: bool, asked: bool, sure: bool) -> bool {
        let Some(display) = display_of(p.frame).map(|m| m.rcMonitor) else { return false };
        if !is_wanted() || !may_fly(p.id, p.frame, display) || !gone && is_overlapped(p.id, p.frame) || !let_windows_animate(p.id, false) {
            return false;
        }
        if self.guests.is_empty() {
            // The displays may have changed since the last one, and the driver may have started anew.
            self.beat = beat::Beat::new();
            self.look_after_card();
        }
        let id = p.id;
        // One that comes back does so with the picture with which it went.
        let picture = self.photograph(id, if gone { Duration::MAX } else { FRESH }).filter(|picture| is_as_large(picture.size(), p.frame));
        let program = apps::id_of(hwnd(id));
        let mut g = Guest { id, program, frame: p.frame, display, look: p.look, picture, still: None, stage: None, state, gone, asked, sure, early: false, covered: None, rest: 0.0, full: p.look.strength, pressed: pointer(), drawn: None, quiet: false, settle: if is_tinted(hwnd(id)) { COLOUR } else { SETTLE }, trimmed: false, since: Instant::now() };
        // A window that fills the screen has no shadow while it is in its place.
        let whole = p.frame.left <= display.left && p.frame.right >= display.right;
        g.rest = if whole { 0.0 } else if gone { p.look.strength } else { p.look.strength * PALE };
        g.look.strength = g.rest;
        if g.picture.is_none() || !gone {
            self.shoot(id);
        }
        // Built while the picture is on its way. Without one nothing is lost.
        g.stage = self.build_stage(&g).ok();
        if let Some(s) = g.stage.as_ref().filter(|_| !gone) {
            if g.picture.is_none() {
                // Under the still picture there is only the shadow at first.
                let nothing = self.card.painter.nothing((p.frame.right - p.frame.left) as u32, (p.frame.bottom - p.frame.top) as u32);
                let _ = s.show(&mut self.card.painter, &Shape::at_rest(rect(g.frame)), &nothing, &g.look);
            }
            // It is there from now on, but nothing of it is seen.
            let _ = s.cut(Some((RECT::default(), 0.0)));
            appear(s.window);
            g.still = self.still.take().filter(|s| s.of == id).or_else(|| Still::new(id, self.level(id, false)).ok());
        }
        let (ready, drawn) = (g.stage.is_some(), g.picture.is_some());
        self.guests.push(g);
        if !ready {
            self.leave(id);
        } else if drawn && !gone {
            self.lay_out(id);
        } else if drawn {
            self.set_off(id);
        }
        ready
    }

    fn build_stage(&self, g: &Guest) -> Result<Stage> {
        let to = self.target(g);
        // The icon may still move while it swells.
        let (room, sway) = ((g.look.reach + g.look.drop + g.look.grow).ceil() as i32 + 1, to.icon.w * 2.0);
        let (r, d) = (rect(g.frame), g.display);
        let mut area = RECT {
            left: (r.x.min(to.icon.x - sway) as i32 - room).max(d.left),
            top: (g.frame.top - room).max(d.top),
            right: (r.right().max(to.icon.right() + sway) as i32 + room).min(d.right),
            bottom: d.bottom,
        };
        if to.side.is_upright() {
            // To the edge at the side, and as high as the window and the icon take it.
            area.top = (r.y.min(to.icon.y - sway) as i32 - room).max(d.top);
            area.bottom = (r.bottom().max(to.icon.bottom() + sway) as i32 + room).min(d.bottom);
            if to.side == Side::Left { area.left = d.left } else { area.right = d.right }
        }
        if is_empty(area) { Err(E_INVALIDARG.into()) } else { Stage::new(&self.card, area, self.level(g.id, g.gone)) }
    }

    fn take_picture(&mut self, (id, shot, in_front): Taken) {
        self.shooting = None;
        // Orchard's own buttons lie on the window and are on no photograph of it.
        let picture = shot.and_then(|s| corner::with_stamp(id, |stamp| self.card.painter.finish(&s.texture, &s.part, stamp))).ok();
        let guest = self.guests.iter().position(|g| g.id == id);
        // Behind others many windows are pale: such a picture is only used if there is no other.
        if let Some(p) = picture.as_ref().filter(|_| in_front && guest.is_none_or(|i| !self.guests[i].gone && self.guests[i].covered.is_none())) {
            self.keep(id, p.clone());
        }
        let Some(i) = guest else { return };
        let g = &mut self.guests[i];
        if g.picture.is_some() && (g.covered.is_some() || g.gone || !in_front) {
            return;
        }
        // Of another size it is not where it is thought to be.
        match picture.filter(|p| is_as_large(p.size(), g.frame)) {
            Some(p) => g.picture = Some(p),
            None if g.picture.is_some() => return,
            None => return self.give_up(id),
        }
        if !matches!(g.state, State::Coming) {
            self.lay_out(id);
            // This one was taken with the button pressed, so nobody sees that it lies over the window from now on.
            if self.guests.get(i).is_some_and(|g| g.id == id && g.sure && !g.gone) {
                self.cover(i, false);
            }
        }
        self.set_off(id);
    }

    fn keep(&mut self, id: isize, new: Picture) {
        self.album.retain(|a| a.0 != id && unsafe { IsWindow(Some(hwnd(a.0))) }.as_bool());
        self.album.push((id, new, Instant::now()));
        while self.album.len() > 1 && self.album.iter().map(|a| a.1.bytes()).sum::<usize>() > BUDGET {
            self.album.remove(0);
        }
    }

    /// Draws the picture of a window that is still there, or just gone, in its place.
    fn lay_out(&mut self, id: isize) {
        let Some(g) = self.guests.iter_mut().find(|g| g.id == id) else { return };
        let rest = Shape::at_rest(rect(g.frame));
        let drawn = match (&g.stage, &g.picture) {
            (Some(s), Some(p)) => {
                s.show(&mut self.card.painter, &rest, p, &g.look).is_ok()
            }
            _ => false,
        };
        g.drawn = Some(Instant::now());
        if !drawn {
            self.give_up(id);
        }
    }

    /// Begins to fly, once there is a picture and the window itself is out of the way.
    fn set_off(&mut self, id: isize) {
        let (effect, wished) = (self.effect, self.wished);
        let Some(g) = self.guest(id).filter(|g| g.gone && g.picture.is_some()) else { return };
        let into = !matches!(g.state, State::Coming);
        if wished.elapsed() < TOO_LATE {
            trace::note(if into { "flight: until it goes in" } else { "flight: until it comes out" }, wished);
        }
        let kept = g.picture.clone().filter(|_| into);
        let mut f = Flight::new(effect, rect(g.frame), into);
        if !into && effect == Effect::Genie {
            // It comes from deep inside of the Dock: what the photograph took is hardly missed there.
            f.step(g.since.elapsed().as_secs_f32().min(0.06));
        }
        g.state = State::Flying(f);
        self.last = Instant::now();
        if let Some(p) = kept {
            self.keep(id, p);
            if is_on_top(hwnd(id)) {
                let level = self.level(id, true);
                self.guest(id).and_then(|g| g.stage.as_ref()).inspect(|s| s.raise(level));
            }
        }
        // One that goes in is on the screen already.
        if !into
            && self.draw(id)
            && let Some(s) = self.guest(id).and_then(|g| g.stage.as_ref())
        {
            appear(s.window);
        }
    }

    /// A window that was restored behind its picture is there: from now on it has a shadow of its own.
    fn is_back(&mut self, id: isize) {
        let front = self.level(id, false);
        if let Some(Guest { state: State::Landed(_, back @ None), stage: Some(s), frame, look, .. }) = self.guest(id) {
            *back = Some(Instant::now());
            // The shadow of the finder is a window too, and comes one picture of the display after it.
            if !is_finder(hwnd(id)) {
                s.cut_to(id, *frame, look.radius);
            }
            s.raise(front);
        }
    }

    /// Draws a window where it is now. Returns whether that went well.
    fn draw(&mut self, id: isize) -> bool {
        let Some(i) = self.guests.iter().position(|g| g.id == id) else { return false };
        let (to, g) = (self.target(&self.guests[i]), &self.guests[i]);
        match (&g.state, &g.stage, &g.picture) {
            (State::Flying(f), Some(s), Some(p)) => s.show(&mut self.card.painter, &f.shape(&to), p, &g.look).is_ok(),
            _ => false,
        }
    }

    fn minimize(&mut self, id: isize) {
        self.wished = Instant::now();
        // One that is coming out turns round.
        if let Some(Guest { state: State::Flying(f), .. }) = self.guest(id) {
            return f.turn(true);
        }
        // Only the window in front flies. The others may be behind something.
        let there = (id == self.front).then(|| Place::of(id)).flatten();
        if !there.is_some_and(|p| self.prepare(p, true, true)) {
            actions::minimize(&[id]);
        }
    }

    fn restore(&mut self, id: isize) {
        self.wished = Instant::now();
        if let Some(g) = self.guest(id).filter(|g| g.rest > 0.0) {
            g.rest = g.full;
        }
        match self.guest(id).map(|g| &mut g.state) {
            Some(State::Flying(f)) => return f.turn(false),
            Some(State::Coming | State::Landed(..)) => return,
            Some(State::Ready(_)) => self.leave(id),
            None => {}
        }
        let away = unsafe { IsIconic(hwnd(id)) }.as_bool();
        let place = away.then(|| self.places.iter().find(|p| p.id == id).copied().or_else(|| Place::once_restored(id))).flatten();
        if !place.is_some_and(|p| self.invite(p, State::Coming, true, false, true)) {
            actions::activate(&[id]);
        }
    }

    /// The window that one of ours has to be right behind which shows `id`. For an ordinary window that is the last one of
    /// those that are always on top, among them the Dock. One that is always on top itself is covered where it lies, but it
    /// flies behind the Dock.
    fn level(&self, id: isize, flies: bool) -> HWND {
        let others = in_order().filter(|h| apps::class_of(*h) != "OrchardGenie");
        if is_on_top(hwnd(id)) {
            let ahead = others.take_while(|h| h.0 as isize != id || flies);
            let dock = |h: &HWND| self.above.contains(&(h.0 as isize));
            return if flies { ahead.filter(dock).last() } else { ahead.last() }.unwrap_or(HWND_TOPMOST);
        }
        let (mut last, mut ordinary) = (HWND_TOPMOST, 0);
        for h in others {
            if is_on_top(h) {
                (last, ordinary) = (h, 0);
            } else {
                ordinary += 1;
            }
            // Windows itself has a few in front of everything that do not say that they are on top.
            if ordinary > 40 {
                break;
            }
        }
        last
    }

    fn target(&self, g: &Guest) -> Target {
        let own = self.icons.iter().find(|i| super::mini::handle(&i.0) == Some(g.id));
        let icon = own.or_else(|| g.program.as_ref().and_then(|p| self.icons.iter().find(|i| i.0 == *p))).map(|i| i.1);
        let d = rect(g.display);
        if let Some(icon) = icon.filter(|i| is_within_reach(d, *i, self.edge, self.side)) {
            return Target { icon, edge: self.edge, side: self.side };
        }
        // Another display, or no icon: out at the lower edge, as near to the icon as that gets.
        let side = d.h * 0.04;
        let x = icon.map_or(d.cx(), |i| i.cx()).clamp(d.x + side, d.right() - side);
        Target { icon: Rect::new(x - side * 0.5, d.bottom() + g.look.reach, side, side), edge: d.bottom(), side: Side::Bottom }
    }

    /// The window is on its own again.
    fn leave(&mut self, id: isize) {
        self.guests.retain(|g| g.id != id);
        let_windows_animate(id, true);
        self.keep_ready();
    }

    /// Something is missing: then without, but what was asked for is done.
    fn give_up(&mut self, id: isize) {
        let Some(g) = self.guests.iter().find(|g| g.id == id) else { return };
        let comes = match &g.state {
            State::Coming => true,
            State::Flying(f) => !f.is_into(),
            State::Landed(..) => g.quiet,
            _ => false,
        };
        let goes = g.asked && !g.gone;
        self.leave(id);
        if comes {
            actions::activate(&[id]);
        } else if goes {
            actions::minimize(&[id]);
        }
    }

    /// Moves everything on by one picture. Returns whether anything moves.
    fn step(&mut self) -> bool {
        let held = self.is_held();
        let (mut late, mut came, mut covered, mut hidden) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut moving, mut landing) = (false, false);
        for (i, g) in self.guests.iter_mut().enumerate() {
            let waited = g.since.elapsed() > TOO_LATE;
            let over = match &mut g.state {
                State::Ready(until) => {
                    let shown = |t: Option<Instant>| t.is_some_and(|t| t.elapsed().as_secs_f32() > OVERLAP);
                    if !g.gone && !g.asked && !held && until.is_none() {
                        *until = Some(Instant::now() + PATIENCE);
                        // Let go somewhere else it does nothing.
                        let (p, room) = (pointer(), g.look.reach.max(40.0) as u32);
                        if g.sure && p.x.abs_diff(g.pressed.x) < room && p.y.abs_diff(g.pressed.y) < room {
                            covered.push(i);
                        }
                    }
                    if g.early && !g.asked && !g.gone && held && g.covered.is_none() && shown(g.drawn) {
                        hidden.push(i);
                    }
                    if g.asked && !g.gone && g.drawn.is_some() {
                        // It may be uncovered in the very moment in which it is drawn: until then nothing is there, and the
                        // window looks as its picture does.
                        if shown(g.covered) && shown(g.drawn) {
                            (g.asked, *until) = (false, Some(Instant::now() + TOO_LATE));
                            trace::note("flight: until the window is told", self.wished);
                            actions::minimize(&[g.id]);
                        } else if g.covered.is_none() {
                            covered.push(i);
                        }
                    }
                    !g.gone && until.is_some_and(|t| Instant::now() > t) || (g.gone || g.asked) && waited
                }
                State::Coming => waited,
                State::Flying(_) => {
                    moving = true;
                    false
                }
                State::Landed(since, back) => {
                    landing = true;
                    if held && back.is_some() {
                        // What is clicked on now has to be seen.
                        g.settle = g.settle.min(back.map_or(0.0, |b| b.elapsed().as_secs_f32()));
                    }
                    let melted = back.map_or(0.0, |b| (b.elapsed().as_secs_f32() - g.settle) / MELT);
                    if g.quiet && back.is_some_and(|b| b.elapsed().as_secs_f32() > SETTLE * 0.6) {
                        g.quiet = false;
                        let _ = unsafe { SetForegroundWindow(hwnd(g.id)) };
                    }
                    if let Some(s) = &g.stage {
                        if !g.trimmed && back.is_some_and(|b| b.elapsed().as_secs_f32() > 0.006) {
                            g.trimmed = true;
                            s.cut_to(g.id, g.frame, g.look.radius);
                        }
                        if melted > 0.0 {
                            s.fade(1.0 - melted);
                        } else if back.is_some() && is_on_top(hwnd(g.id)) {
                            // It has just come in front of its picture.
                            s.raise(HWND_TOPMOST);
                        }
                    }
                    back.is_none() && !unsafe { IsIconic(hwnd(g.id)) }.as_bool() && { came.push(g.id); false }
                        || melted >= 1.0
                        || back.is_none() && since.elapsed() > TOO_LATE
                        // The user has taken hold of it already.
                        || back.is_some() && frame_of(g.id).is_some_and(|f| f.left.abs_diff(g.frame.left) + f.top.abs_diff(g.frame.top) > 12)
                }
            };
            if over {
                late.push(g.id);
            }
        }
        // Its shadow takes a moment to appear. By then the window has lost half of its own, and soon all of it.
        covered.into_iter().for_each(|i| self.cover(i, true));
        hidden.into_iter().for_each(|i: usize| self.cover(i, false));
        came.into_iter().for_each(|id| self.is_back(id));
        late.into_iter().for_each(|id| self.give_up(id));
        if !moving && self.stretches.is_empty() {
            if landing {
                // Not in time with the display: what happens to the window now is answered at once.
                unsafe { MsgWaitForMultipleObjectsEx(None, 4, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            }
            return landing;
        }
        // Next to a quicker display Windows still puts its windows together in time with the main one, on both of them: that
        // was measured, and with any other beat pictures get lost.
        self.beat.wait();
        for s in self.guests.iter().filter_map(|g| g.stage.as_ref()) {
            unsafe { WaitForSingleObjectEx(s.ready, 2, false) };
        }
        if !self.stretches.is_empty() {
            std::thread::sleep(Duration::from_millis(1));
            self.step_stretches();
            if !moving {
                return true;
            }
        }
        // Windows collects the pictures at this very moment too. One that comes a little later is always in time for the
        // next turn, and never one of two.
        std::thread::sleep(Duration::from_millis(2));
        // After a pause the first picture is an ordinary one, not a jump.
        let dt = self.last.elapsed().as_secs_f32().clamp(0.001, 0.05);
        if self.last.elapsed().as_secs_f32() < 0.2 {
            trace::note("flight: between pictures", self.last);
        }
        self.last = Instant::now();
        for i in (0..self.guests.len()).rev() {
            let g = &mut self.guests[i];
            let id = g.id;
            let State::Flying(f) = &mut g.state else { continue };
            if let Some(s) = &g.still {
                // First its picture has to come out from under the still one.
                let melted = g.drawn.map_or(0.0, |t| (t.elapsed().as_secs_f32() - OVERLAP) / BLEND);
                if melted > 0.0 {
                    s.fade(1.0 - melted);
                }
                if melted < 1.0 {
                    continue;
                }
                g.still = None;
            }
            f.step(dt);
            let began = Instant::now();
            g.look.strength = g.full + (g.rest - g.full) * f.near();
            let (there, into) = (f.is_over(), f.is_into());
            let drawn = self.draw(id);
            trace::note("flight: drawing", began);
            if !drawn {
                self.give_up(id);
            } else if there && into {
                self.leave(id);
            } else if there {
                self.guests[i].quiet = comes_back_quietly(id);
                if !self.guests[i].quiet {
                    actions::activate(&[id]);
                }
                self.guests[i].state = State::Landed(Instant::now(), None);
            }
        }
        self.look_after_card();
        true
    }

    /// Takes a new card when the old one is gone: the driver has started anew, and everything that was on it is lost. The
    /// photographs too: drawn with another card they could be anything.
    fn look_after_card(&mut self) {
        if unsafe { self.card.painter.device.GetDeviceRemovedReason() }.is_ok() {
            return;
        }
        self.end();
        std::mem::take(&mut self.stretches).iter().for_each(stretch::Stretch::let_go);
        self.album.clear();
        if let Ok(c) = Card::new() {
            self.card = c;
        }
    }
}

/// Restores a window that is always on top without bringing it to the front yet, and returns whether it has done that: it
/// would come before its picture for a moment, with everything on it still out of place.
fn comes_back_quietly(id: isize) -> bool {
    let h = hwnd(id);
    unsafe {
        let on_top = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32).contains(WS_EX_TOPMOST);
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        // It is not certain that one that filled the screen would do so again.
        let whole = GetWindowPlacement(h, &mut p).is_err() || p.flags.contains(WPF_RESTORETOMAXIMIZED);
        on_top && !whole && ShowWindowAsync(h, SW_SHOWNOACTIVATE).as_bool()
    }
}

/// Whether the mouse button is held on the button with which a window at `frame` is minimized, and whether that is
/// certain.
fn is_on_minimize_button(h: HWND, frame: RECT) -> Option<bool> {
    let (mut p, mut whole, mut client) = (POINT::default(), RECT::default(), POINT::default());
    unsafe {
        if GetAsyncKeyState(super::physical(VK_LBUTTON).0 as i32) >= 0 || GetCursorPos(&mut p).is_err() || GetWindowRect(h, &mut whole).is_err() {
            return None;
        }
        let k = GetDpiForWindow(h) as f32 / 96.0;
        let drawn = has::<RECT>(h, DWMWA_CAPTION_BUTTON_BOUNDS).is_some_and(|b| {
            let (from, to) = minimize_part(b, whole.right - whole.left);
            (from..to).contains(&(p.x - whole.left)) && (0..b.bottom).contains(&(p.y - whole.top))
        });
        // Where Windows draws the title it alone knows where the buttons are: asked by another program, the window names
        // the places that they had before there was Aero.
        let _ = ClientToScreen(h, &mut client);
        if (client.y - frame.top) as f32 > 20.0 * k {
            return drawn.then_some(true);
        }
        match what_is_at(h, p) {
            Some(HTMINBUTTON) => Some(true),
            Some(HTMAXBUTTON | HTCLOSE) | None => None,
            // Discord and others draw their own and do not say which is which. If it is another one, all that is lost is
            // that Windows does not animate what that does.
            Some(HTCLIENT) => (drawn || is_in_button_corner(p, frame, k)).then_some(false),
            Some(_) => drawn.then_some(true),
        }
    }
}

/// The columns of the button to minimize a window, given those of all three in a window `wide` pixels wide. It is the one
/// nearest to the middle of the title, on whichever side they are.
fn minimize_part(b: RECT, wide: i32) -> (i32, i32) {
    let one = (b.right - b.left) / 3;
    if b.left + b.right > wide { (b.left, b.left + one) } else { (b.right - one, b.right) }
}

/// Whether the button to minimize a window may be at `p`: left of the ones to close it and to fill the screen.
fn is_in_button_corner(p: POINT, frame: RECT, k: f32) -> bool {
    let (from_right, down) = ((frame.right - p.x) as f32 / k, (p.y - frame.top) as f32 / k);
    (55.0..150.0).contains(&from_right) && (0.0..44.0).contains(&down)
}

/// How far a point is from the place where windows have their buttons, in points.
fn from_buttons(p: POINT, frame: RECT, k: f32) -> f32 {
    let (from_right, down) = ((frame.right - p.x) as f32 / k, (p.y - frame.top) as f32 / k);
    let out = |v: f32, low: f32, high: f32| (low - v).max(v - high).max(0.0);
    out(from_right, 0.0, 190.0).hypot(out(down, -4.0, 48.0))
}

/// What a window itself says is at a point of the screen.
fn what_is_at(h: HWND, p: POINT) -> Option<u32> {
    let mut answer = 0usize;
    let at = LPARAM(((p.y as i16 as u16 as isize) << 16) | p.x as i16 as u16 as isize);
    // One that hangs does not hold up the others.
    let heard = unsafe { SendMessageTimeoutW(h, WM_NCHITTEST, WPARAM(0), at, SMTO_ABORTIFHUNG, 40, Some(&mut answer)) };
    (heard.0 != 0).then_some(answer as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints whether the windows that are open now could fly. It only asks them: run it with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn what_windows_say() {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let class = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: CLASS, ..Default::default() };
            RegisterClassW(&class);
            let own = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!(""), WS_POPUP, 0, 0, 1, 1, None, None, None, None).unwrap();
            for app in apps::running(&[]) {
                for id in app.windows.iter().map(|w| w.hwnd) {
                    let h = hwnd(id);
                    let size = DwmRegisterThumbnail(own, h).and_then(|t| {
                        let size = DwmQueryThumbnailSourceSize(t);
                        let _ = DwmUnregisterThumbnail(t);
                        size
                    });
                    let name = format!("{} {}", apps::stem(&app.id), apps::class_of(h));
                    let Some(p) = Place::of(id).or_else(|| Place::once_restored(id)) else { println!("{name}: nobody knows where it will be"); continue };
                    let (w, h_) = (p.frame.right - p.frame.left, p.frame.bottom - p.frame.top);
                    let display = display_of(p.frame).unwrap().rcMonitor;
                    // The button is somewhere at the upper right corner.
                    let found: Vec<i32> = (0..w.min(400)).step_by(6).filter(|x| what_is_at(h, POINT { x: p.frame.right - x, y: p.frame.top + 18 }) == Some(HTMINBUTTON)).collect();
                    let mut whole = RECT::default();
                    let mut client = POINT::default();
                    let _ = GetWindowRect(h, &mut whole);
                    let _ = ClientToScreen(h, &mut client);
                    let b = has::<RECT>(h, DWMWA_CAPTION_BUTTON_BOUNDS).unwrap_or_default();
                    println!("{name}: Windows has buttons {}..{} from the right, {} high, title {} high", whole.right - whole.left - b.right, whole.right - whole.left - b.left, b.bottom - b.top, client.y - p.frame.top);
                    println!("{name}: dark {:?}, line {:?}", has::<BOOL>(h, DWMWA_USE_IMMERSIVE_DARK_MODE).map(|b| b.as_bool()), has::<u32>(h, DWMWA_VISIBLE_FRAME_BORDER_THICKNESS));
                    println!("{name}: backdrop {:?}, tinted {}", has::<i32>(h, DWMWA_SYSTEMBACKDROP_TYPE), is_tinted(h));
                    println!(
                        "{name}: {w}x{h_}, its picture {:?}, minimized {}, may fly {}, button {:?}..{:?} from the right",
                        size.map(|s| (s.cx, s.cy)).ok(),
                        IsIconic(h).as_bool(),
                        may_fly(id, p.frame, display),
                        found.first(),
                        found.last()
                    );
                }
            }
            let _ = DestroyWindow(own);
        }
    }

    #[test]
    fn only_windows_on_the_display_of_the_dock_fly_to_its_icons() {
        // The main display, one on its left and one on its right.
        let (main, left, right) = (Rect::new(0.0, 0.0, 3840.0, 2160.0), Rect::new(-2560.0, 0.0, 2560.0, 1440.0), Rect::new(3840.0, 0.0, 2560.0, 1440.0));
        let icon = |x: f32, y: f32| Rect::new(x, y, 84.0, 84.0);
        // Where an icon is while the Dock is there, and while it hides: then the edge is that of the display.
        let cases = [
            (Side::Bottom, icon(1500.0, 2050.0), 2045.0, icon(1500.0, 2180.0), 2160.0),
            (Side::Left, icon(20.0, 900.0), 112.0, icon(-100.0, 900.0), 0.0),
            (Side::Right, icon(3740.0, 900.0), 3728.0, icon(3860.0, 900.0), 3840.0),
        ];
        for (side, there, brink, away, end) in cases {
            assert!(is_within_reach(main, there, brink, side) && is_within_reach(main, away, end, side), "{side:?}");
            for other in [left, right] {
                assert!(!is_within_reach(other, there, brink, side) && !is_within_reach(other, away, end, side), "{side:?} {other:?}");
            }
        }
    }

    #[test]
    fn the_pointer_is_noticed_near_the_buttons() {
        let frame = RECT { left: 100, top: 50, right: 1100, bottom: 700 };
        let from = |x: i32, y: i32| from_buttons(POINT { x, y }, frame, 1.0);
        assert!(from(1090, 60) == 0.0 && from(930, 90) == 0.0 && from(1100, 46) == 0.0);
        assert!((from(810, 60) - 100.0).abs() < 0.5 && (from(1000, 398) - 300.0).abs() < 0.5 && from(200, 600) > 700.0);
        assert!(is_as_large((1000, 650), frame) && !is_as_large((1000, 600), frame));
    }

    #[test]
    fn the_button_to_minimize_is_the_inner_one() {
        // As Windows says it of a window 1100 pixels wide at 150 %, and of the same one with a mirrored title. The user
        // pressed at 903, 905 and 926 to minimize the first one, and at 971 to fill the screen.
        let (from, to) = minimize_part(RECT { left: 870, top: 0, right: 1090, bottom: 44 }, 1100);
        assert!([903, 905, 926].iter().all(|x| (from..to).contains(x)) && !(from..to).contains(&971), "{from} {to}");
        assert_eq!(minimize_part(RECT { left: 10, top: 0, right: 230, bottom: 44 }, 1100), (157, 230));
        assert_eq!(minimize_part(RECT { left: 1090, top: 0, right: 1090, bottom: 44 }, 1100), (1090, 1090), "no buttons, no place");
    }

    #[test]
    fn a_button_that_nobody_names_is_known_by_its_place() {
        // The title bars of Discord with 28 pixels for each button and of Windows itself with 46, at 100 and 150 %.
        let frame = RECT { left: 100, top: 50, right: 1100, bottom: 700 };
        let at = |from_right: i32, down: i32, k: f32| is_in_button_corner(POINT { x: frame.right - from_right, y: frame.top + down }, frame, k);
        assert!(at(70, 12, 1.0) && at(115, 15, 1.0) && at(172, 22, 1.5));
        assert!(!at(14, 12, 1.0) && !at(23, 15, 1.0) && !at(40, 12, 1.0), "the ones to close and to fill the screen");
        assert!(!at(115, 60, 1.0) && !at(500, 12, 1.0), "the rest of the window");
    }
}
