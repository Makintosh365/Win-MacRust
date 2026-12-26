//! Stage Manager for `preview`: the strip next to a window and over one, a stack under the pointer, and two groups that change
//! places at the moments of the frames of the recording. On Windows the graphics card draws the sheets (`win/warp/tilt.rs`).

use orchard::gfx::bitmap::{BODY, Bitmap, app_tile};
use orchard::gfx::canvas::{Canvas, Rect, over};
use orchard::gfx::text::Text;
use orchard::ui::bar::{Bar, HEIGHT};
use orchard::ui::stage::{CORNER, Group, IN, Member, Motion, OUT, Pose, Shade, Stack, icons, lay_out, shade};

use super::{SCREEN, icon, save, stamp, window};

const HORIZON: f32 = SCREEN.1 * 0.5;

/// Draws a sheet over `screen`; `ground` is what shines through it.
fn sheet(screen: &mut Canvas, ground: &[[u8; 4]], picture: &Bitmap, pose: &Pose, s: Shade, k: f32) {
    let q = pose.quad(HORIZON);
    let (w, high) = (pose.wide * k, pose.high * k);
    // 1 is as large as a window, and in the strip it is 0.
    let large = ((pose.high / 560.0 - 0.2) / 0.8).clamp(0.0, 1.0);
    let radius = (CORNER + (8.0 - CORNER) * large) * k;
    let near = q.near.1 - q.near.0;
    let bend = near / (q.far.1 - q.far.0) - 1.0;
    let l = picture.level(w);
    let at = |x: f32, y: f32| {
        let part = (x - q.left) / (q.right - q.left);
        let u = part / (1.0 + bend - bend * part).max(0.01);
        (u, ((y - HORIZON) * (1.0 + bend * u) + HORIZON - q.near.0) / near)
    };
    let outline = |(u, v): (f32, f32)| {
        let (x, y) = (((u - 0.5).abs() - 0.5) * w + radius, ((v - 0.5).abs() - 0.5) * high + radius);
        x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - radius
    };
    let (reach, drop, strong) = ((9.0 + 36.0 * large) * k, 3.0 + 18.0 * large, 0.24 + 0.1 * large);
    let b = q.bounds().grow(reach / k + drop).scale(k);
    for y in (b.y as i32).max(0)..(b.bottom() as i32).min(screen.h) {
        for x in (b.x as i32).max(0)..(b.right() as i32).min(screen.w) {
            let (px, py) = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
            let i = (y * screen.w + x) as usize;
            let inside = (0.5 - outline(at(px, py))).clamp(0.0, 1.0);
            let far = ((reach - outline(at(px, py - drop))) / (2.0 * reach)).clamp(0.0, 1.0);
            over(&mut screen.px[i], 0.0, 0.0, 0.0, strong * far * far * (3.0 - 2.0 * far) * (1.0 - inside) * 255.0);
            if inside > 0.0 {
                let mut sum = [0.0f32; 3];
                for n in 0..9 {
                    let (u, v) = at(px + ((n % 3) as f32 - 1.0) / 3.0 / k, py + ((n / 3) as f32 - 1.0) / 3.0 / k);
                    let c = l.px[(v.clamp(0.0, 0.999) * l.h as f32) as usize * l.w + (u.clamp(0.0, 0.999) * l.w as f32) as usize];
                    (0..3).for_each(|n| sum[n] += c[n] as f32 / 9.0);
                }
                let u = at(px, py).0.clamp(0.0, 1.0);
                let mix = |(a, b): (f32, f32)| a + (b - a) * u;
                let (bright, solid) = (mix(s.bright), mix(s.solid));
                let c: [f32; 3] = std::array::from_fn(|n| (sum[n] * bright * solid + ground[i][n] as f32 * (1.0 - solid)) * inside);
                over(&mut screen.px[i], c[0], c[1], c[2], inside * 255.0);
            }
        }
    }
}

struct Scene<'a> {
    pictures: &'a [Bitmap],
    icons: &'a [Bitmap],
    k: f32,
}

impl Scene<'_> {
    /// Windows with the same last digit have the same picture.
    fn picture(&self, id: isize) -> &Bitmap {
        &self.pictures[id as usize % 10]
    }

    fn stack(&self, screen: &mut Canvas, ground: &[[u8; 4]], s: &Stack, lit: f32) {
        for p in s.sheets.iter().rev() {
            sheet(screen, ground, self.picture(p.id), &p.pose.lifted(lit), shade(p.rank, p.pose.tilt, lit), self.k);
        }
        for (program, r) in s.programs.iter().zip(icons(s.sheets.iter().map(|s| s.pose.quad(HORIZON)), s.programs.len())) {
            let side = r.w / BODY;
            let n: usize = program.parse().unwrap();
            screen.image(Rect::new(r.cx() - side * 0.5, r.cy() - side * 0.5 + side / 128.0, side, side).scale(self.k), &self.icons[n], 1.0, 0.0);
        }
    }
}

pub fn pictures(out: &str, tone: &str, paper: &[[u8; 4]], bar: &mut Bar, text: &mut Text, k: f32) {
    let (w, h) = ((SCREEN.0 * k) as i32, (SCREEN.1 * k) as i32);
    let sizes = [(900.0, 560.0), (760.0, 500.0), (1100.0, 640.0), (680.0, 520.0), (1440.0, 780.0)];
    let made: Vec<Bitmap> = sizes.iter().map(|s| window((s.0 * k) as i32, (s.1 * k) as i32, text)).collect();
    let signs: Vec<Bitmap> = (0..6).map(|i| app_tile(&icon(i), tone == "dark")).collect();
    let scene = Scene { pictures: &made, icons: &signs, k };
    // Three windows of one program, one alone, two programs together, and one as large as the display.
    let groups: Vec<Group> = (0..4).map(|id| Group { id, windows: Vec::new(), used: id }).collect();
    let member = |id: isize, program: &'static str| Member { id, program, size: sizes[id as usize % 10] };
    let all = [
        (&groups[0], vec![member(0, "0"), member(10, "0"), member(1, "0")]),
        (&groups[1], vec![member(3, "1")]),
        (&groups[2], vec![member(2, "3"), member(13, "2")]),
        (&groups[3], vec![member(4, "4")]),
    ];
    let area = Rect::new(0.0, HEIGHT, SCREEN.0, SCREEN.1 - HEIGHT - 80.0);
    let mut strip = Canvas::new(w, (HEIGHT * k) as i32);
    bar.paint(&mut strip, text, k);
    let ground = || Canvas { w, h, px: paper.to_vec() };
    let whole = Shade { bright: (1.0, 1.0), solid: (1.0, 1.0) };
    let front = Pose::flat(Rect::new(290.0, 90.0, 1100.0, 640.0));

    let mut screen = ground();
    for s in &lay_out(&all, area, false) {
        scene.stack(&mut screen, paper, s, if s.group == 1 { 1.0 } else { 0.0 });
    }
    sheet(&mut screen, paper, &made[2], &front, whole, k);
    stamp(&mut screen, &strip, 0, 0);
    save(&screen, &format!("{out}/{tone}-stage.png"));

    let mut screen = ground();
    sheet(&mut screen, paper, &made[4], &Pose::flat(Rect::new(0.0, HEIGHT, 1440.0, 780.0)), whole, k);
    let below = screen.px.clone();
    for s in &lay_out(&all[..3], area, true) {
        scene.stack(&mut screen, &below, s, 0.0);
    }
    stamp(&mut screen, &strip, 0, 0);
    save(&screen, &format!("{out}/{tone}-stage-over.png"));

    // The first stack and the window in front change places: 1:17.579 and after, as so many seconds from the click. Six
    // frames at a third of their size.
    let (fw, fh) = (w / 3, h / 3);
    let mut way = Canvas::new(fw * 3, fh * 2);
    let places = [Rect::new(480.0, 190.0, 900.0, 560.0), Rect::new(300.0, 80.0, 900.0, 560.0), Rect::new(420.0, 120.0, 760.0, 500.0)];
    let after = lay_out(&[(&groups[0], vec![member(2, "3")]), all[1].clone(), all[2].clone(), all[3].clone()], area, false);
    let before = lay_out(&all, area, false);
    for (n, t) in [0.039, 0.072, 0.12, 0.172, 0.239, 0.339].into_iter().enumerate() {
        let mut screen = ground();
        for s in &after[1..] {
            scene.stack(&mut screen, paper, s, 0.0);
        }
        let mut m = Motion::at(front);
        m.step(&after[0].sheets[0].pose, &IN, t);
        sheet(&mut screen, paper, &made[2], &m.pose(), shade(0.0, m.pose().tilt, 0.0), k);
        for (s, to) in before[0].sheets.iter().zip(places).rev() {
            let mut m = Motion::at(s.pose.lifted(1.0));
            m.step(&Pose::flat(to), &OUT, t);
            sheet(&mut screen, paper, scene.picture(s.id), &m.pose(), whole, k);
        }
        stamp(&mut screen, &strip, 0, 0);
        let mut small = Canvas::new(fw, fh);
        small.image(Rect::new(0.0, 0.0, fw as f32, fh as f32), &Bitmap::from_canvas(screen), 1.0, 0.0);
        stamp(&mut way, &small, n as i32 % 3 * fw, n as i32 / 3 * fh);
    }
    save(&way, &format!("{out}/{tone}-stage-way.png"));
}
