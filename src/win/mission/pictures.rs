//! What is alive on the strip: windows on the small pictures of the desktops, and what is carried. Windows draws it on a
//! window without a surface of its own, so that all the rest of the strip is seen through it.

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use super::{Source, Thumb, View, pixels, put_under};
use crate::gfx::bitmap::Bitmap;
use crate::gfx::canvas::Canvas;
use crate::ui::mission::{Image, Live};

const CLASS: PCWSTR = w!("OrchardPictures");

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // The mouse is for the stage below.
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

pub struct Pictures {
    hwnd: HWND,
    view: View,
    paper: Option<Source>,
    shade: Option<Source>,
    /// The lowest first, each as it was asked for.
    all: Vec<(Image, Option<Thumb>)>,
}

impl Pictures {
    pub fn new(view: View, above: HWND) -> Option<Pictures> {
        unsafe {
            let instance = GetModuleHandleW(None).ok()?;
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: CLASS, ..Default::default() });
            let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
            let (a, (w, h)) = (view.area, view.size());
            let hwnd = CreateWindowExW(ex, CLASS, w!("Orchard Overview"), WS_POPUP, a.left, a.top, w, h, None, None, Some(instance.into()), None).ok()?;
            let _ = ShowWindow(hwnd, SW_SHOWNA);
            put_under(hwnd, above);
            let mut black = Canvas::new(8, 8);
            black.px.fill([0, 0, 0, 255]);
            Some(Pictures { hwnd, view, paper: None, shade: Source::new(&black), all: Vec::new() })
        }
    }

    pub fn set_paper(&mut self, p: &Bitmap) {
        let l = p.full();
        self.paper = Source::new(&Canvas { w: l.w as i32, h: l.h as i32, px: l.px.clone() });
    }

    /// It lies right under another window from now on.
    pub fn level(&self, above: HWND) {
        put_under(self.hwnd, above);
    }

    fn thumb(&self, what: Image) -> Option<Thumb> {
        let source = match what {
            Image::Paper(_) => self.paper.as_ref()?.id(),
            Image::Shade(_) => self.shade.as_ref()?.id(),
            Image::Window(_, w) | Image::Carried(w) => w,
        };
        Thumb::new(self.hwnd, source)
    }

    pub fn show(&mut self, lives: &[Live]) {
        let same = self.all.iter().zip(lives).take_while(|(a, b)| a.0 == b.what).count();
        // What was registered last lies on top: from the first one on that has changed all are made anew. The old ones go
        // only when those are there.
        let old = self.all.split_off(same);
        let new: Vec<_> = lives[same..].iter().map(|l| (l.what, self.thumb(l.what))).collect();
        self.all.extend(new);
        for ((_, thumb), l) in self.all.iter().zip(lives) {
            if let Some(t) = thumb {
                t.put_within(pixels(l.rect, self.view.k), pixels(l.clip, self.view.k), l.solid);
            }
        }
        drop(old);
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.all.clear();
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}
