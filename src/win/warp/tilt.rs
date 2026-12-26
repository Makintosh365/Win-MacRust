//! Draws windows that are turned about their left edge, as `ui::stage` has them. As in `warp` the shader works out for every
//! pixel which point of the window it shows and how far away the outline is.

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::core::{Result, s};

use super::{Painter, Picture, changing, compile, made, write};
use crate::ui::stage::{Quad, Shade};

const SHADER: &str = "
cbuffer Sheet : register(b0) {
    float4 quad;     // what is drawn at all: left, top, right, bottom
    float2 target;   // the size of the target
    float2 across;   // the left edge, and how wide the sheet would be if nothing got smaller in the distance
    float4 down;     // the height of the eye, the top of the left edge, how high that is, and how much smaller the right one
    float2 size;     // of the window, in its own pixels
    float radius;    // of its corners, in its own pixels
    float strength;  // of the shadow
    float reach;     // how far the shadow gets soft, in pixels of the target
    float drop;      // how far down it falls
    float grow;      // by how much it is larger than the window on every side
    float unused;
    float4 shade;    // how bright it is at the left and at the right, how solid there
};
Texture2D picture : register(t0);
SamplerState even : register(s0);

float4 vs(uint id : SV_VertexID) : SV_Position {
    float2 p = lerp(quad.xy, quad.zw, float2(id & 1, id >> 1));
    return float4(p / target * float2(2, -2) + float2(-1, 1), 0, 1);
}

// The place in the picture that is seen at a point, and how that changes to the right and down.
float2 place(float2 at, out float2 dx, out float2 dy) {
    float x = at.x - across.x, rest = max(across.y - down.w * x, 1e-3), u = x / rest, m = 1 + down.w * u;
    float du = across.y / (rest * rest), v = ((at.y - down.x) * m + down.x - down.y) / down.z;
    dx = float2(du, (at.y - down.x) * down.w * du / down.z);
    dy = float2(0, m / down.z);
    return float2(u, v);
}

// The distance to the outline in pixels of the target, negative inside.
float outline(float2 uv, float2 dx, float2 dy) {
    float2 q = (abs(uv - 0.5) - 0.5) * size + radius, o = max(q, 0);
    float d = length(o) + min(max(q.x, q.y), 0) - radius;
    float2 n = any(o > 0) ? normalize(o) : q.x > q.y ? float2(1, 0) : float2(0, 1);
    n *= (uv < 0.5 ? -1 : 1) * size;
    return d / max(length(float2(dot(n, dx), dot(n, dy))), 1e-4);
}

// The second colour says how much is left of what was there. A sheet takes all of it, although it is not solid itself: the
// display shines through a stack, but no sheet through another one.
float4 ps(float4 at : SV_Position, out float4 rest : SV_Target1) : SV_Target0 {
    float2 dx, dy, a, b;
    float2 uv = place(at.xy, dx, dy), below = place(at.xy - float2(0, drop), a, b);
    float inside = saturate(0.5 - outline(uv, dx, dy));
    float dark = strength > 0 ? strength * smoothstep(reach, -reach, outline(below, a, b) - grow) : 0;
    float part = saturate(uv.x);
    float4 seen = picture.SampleGrad(even, uv, dx, dy) * inside * lerp(shade.z, shade.w, part);
    seen.rgb *= lerp(shade.x, shade.y, part);
    dark *= 1 - inside;
    rest = 1 - (1 - inside) * (1 - dark);
    return float4(seen.rgb, seen.a + dark);
}
";

#[repr(C)]
#[derive(Clone, Copy)]
struct Sheet {
    quad: [f32; 4],
    target: [f32; 2],
    across: [f32; 2],
    down: [f32; 4],
    size: [f32; 2],
    radius: f32,
    strength: f32,
    reach: f32,
    drop: f32,
    grow: f32,
    unused: f32,
    shade: [f32; 4],
}

/// The shadow of a sheet, in pixels of the target.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shadow {
    pub strength: f32,
    pub reach: f32,
    pub drop: f32,
    pub grow: f32,
}

/// Everything about a sheet but its picture. All of it in pixels of the target.
#[derive(Clone, Copy, Debug)]
pub struct Drawn {
    pub quad: Quad,
    pub horizon: f32,
    /// Of the window itself, whatever the picture has left of it, and of its corners at that size.
    pub size: (f32, f32),
    pub radius: f32,
    pub shadow: Shadow,
    pub shade: Shade,
}

pub struct Tilter {
    vertices: ID3D11VertexShader,
    pixels: ID3D11PixelShader,
    sheet: ID3D11Buffer,
    over: ID3D11BlendState,
}

impl Tilter {
    pub fn new(p: &Painter) -> Result<Tilter> {
        let (vs, ps) = (compile(SHADER, s!("vs"), s!("vs_5_0"))?, compile(SHADER, s!("ps"), s!("ps_5_0"))?);
        let mut over = D3D11_BLEND_DESC::default();
        over.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC1_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC1_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        unsafe {
            Ok(Tilter {
                over: made(|t| p.device.CreateBlendState(&over, t))?,
                vertices: made(|t| p.device.CreateVertexShader(&vs, None, t))?,
                pixels: made(|t| p.device.CreatePixelShader(&ps, None, t))?,
                sheet: made(|t| p.device.CreateBuffer(&changing(size_of::<Sheet>(), D3D11_BIND_CONSTANT_BUFFER), None, t))?,
            })
        }
    }

    pub fn clear(&self, p: &Painter, target: &ID3D11RenderTargetView) {
        unsafe { p.context.ClearRenderTargetView(target, &[0.0; 4]) };
    }

    /// Draws a sheet over what is on the target, which is `size` pixels large.
    pub fn draw(&self, p: &Painter, target: &ID3D11RenderTargetView, size: (i32, i32), picture: &Picture, d: &Drawn) -> Result<()> {
        let (w, h) = (size.0 as f32, size.1 as f32);
        let q = &d.quad;
        let room = if d.shadow.strength > 0.0 { d.shadow.reach + d.shadow.drop + d.shadow.grow } else { 0.0 } + 1.0;
        let r = q.bounds().grow(room);
        let quad = [r.x.max(0.0).floor(), r.y.max(0.0).floor(), r.right().min(w).ceil(), r.bottom().min(h).ceil()];
        let (near, far) = (q.near.1 - q.near.0, q.far.1 - q.far.0);
        if quad[0] >= quad[2] || quad[1] >= quad[3] || near < 0.5 || far < 0.5 || q.right - q.left < 0.5 {
            return Ok(());
        }
        let bend = near / far - 1.0;
        let sheet = Sheet {
            quad,
            target: [w, h],
            across: [q.left, (q.right - q.left) * (1.0 + bend)],
            down: [d.horizon, q.near.0, near, bend],
            size: [d.size.0.max(1.0), d.size.1.max(1.0)],
            radius: d.radius.max(0.01),
            strength: d.shadow.strength,
            reach: d.shadow.reach.max(0.5),
            drop: d.shadow.drop,
            grow: d.shadow.grow,
            unused: 0.0,
            shade: [d.shade.bright.0, d.shade.bright.1, d.shade.solid.0, d.shade.solid.1],
        };
        let c = &p.context;
        unsafe {
            write(c, &self.sheet, &[sheet])?;
            let sheet = [Some(self.sheet.clone())];
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c.VSSetShader(&self.vertices, None);
            c.VSSetConstantBuffers(0, Some(&sheet));
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w, Height: h, MaxDepth: 1.0, ..Default::default() }]));
            c.PSSetShader(&self.pixels, None);
            c.PSSetConstantBuffers(0, Some(&sheet));
            c.PSSetShaderResources(0, Some(&[Some(picture.view.clone())]));
            c.PSSetSamplers(0, Some(&[Some(p.even.clone())]));
            c.OMSetBlendState(&self.over, None, u32::MAX);
            c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            c.Draw(4, 0);
            c.OMSetRenderTargets(None, None);
        }
        Ok(())
    }
}

impl Painter {
    /// A picture from pixels that may be drawn smaller than it is.
    pub fn shrinkable(&self, w: i32, h: i32, px: &[[u8; 4]]) -> Result<Picture> {
        let raw = Painter::upload(&self.device, w, h, px)?;
        let texture: ID3D11Texture2D = windows::core::Interface::cast(&unsafe { raw.view.GetResource()? })?;
        self.finish(&texture, &D3D11_BOX { left: 0, top: 0, front: 0, right: w as u32, bottom: h as u32, back: 1 }, None)
    }

    /// The same picture with at most `most` pixels on its longer side: that is enough for a sheet, and takes up far less
    /// room.
    pub fn smaller(&self, p: &Picture, most: u32) -> Result<Picture> {
        let mut level = 0;
        while (p.size.0.max(p.size.1) >> level) > most {
            level += 1;
        }
        let size = ((p.size.0 >> level).max(1), (p.size.1 >> level).max(1));
        unsafe {
            let all: ID3D11Resource = p.view.GetResource()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            windows::core::Interface::cast::<ID3D11Texture2D>(&all)?.GetDesc(&mut d);
            if level == 0 || level >= d.MipLevels {
                return if level == 0 { Ok(p.clone()) } else { Err(E_FAIL.into()) };
            }
            let new = D3D11_TEXTURE2D_DESC { Width: size.0, Height: size.1, MipLevels: d.MipLevels - level, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
            let texture: ID3D11Texture2D = made(|t| self.device.CreateTexture2D(&new, None, t))?;
            for i in 0..new.MipLevels {
                self.context.CopySubresourceRegion(&texture, i, 0, 0, 0, &all, level + i, None);
            }
            Ok(Picture { view: made(|t| self.device.CreateShaderResourceView(&texture, None, t))?, size })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{picture, read, target};
    use super::*;
    use crate::gfx::canvas::Rect;
    use crate::ui::stage::Pose;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    const WHOLE: Shade = Shade { bright: (1.0, 1.0), solid: (1.0, 1.0) };

    fn plain(pose: Pose, horizon: f32, size: (f32, f32)) -> Drawn {
        Drawn { quad: pose.quad(horizon), horizon, size, radius: 0.0, shadow: Shadow::default(), shade: WHOLE }
    }

    fn drawn(p: &Painter, size: (i32, i32), picture: &Picture, d: &Drawn) -> Vec<[u8; 4]> {
        let t = Tilter::new(p).unwrap();
        let (texture, view) = target(p, size);
        t.clear(p, &view);
        t.draw(p, &view, size, picture, d).unwrap();
        read(p, &texture, size)
    }

    #[test]
    fn a_turned_sheet_is_where_its_outline_says() {
        let p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        // Blue across and green down: every pixel says where in the picture it is.
        let px: Vec<[u8; 4]> = (0..400 * 220).map(|i| [((i % 400) * 255 / 399) as u8, ((i / 400) * 255 / 219) as u8, 255, 255]).collect();
        let picture = picture(&p, 400, 220, &px);
        // High above the eye, and below it.
        for mid in [70.0, 330.0] {
            let pose = Pose { cx: 200.0, mid, high: 110.0, wide: 300.0, tilt: 1.0 };
            let d = plain(pose, 200.0, (400.0, 220.0));
            let got = drawn(&p, (420, 400), &picture, &d);
            let mut seen = 0;
            for y in (1..399).step_by(3) {
                for x in (1..419).step_by(3) {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let px = got[y * 420 + x];
                    let part = (fx - d.quad.left) / (d.quad.right - d.quad.left);
                    let at = |a: f32, b: f32| a + (b - a) * part;
                    let (top, bottom) = (at(d.quad.near.0, d.quad.far.0), at(d.quad.near.1, d.quad.far.1));
                    if part > 0.02 && part < 0.98 && fy > top + 2.0 && fy < bottom - 2.0 {
                        seen += 1;
                        assert_eq!((px[2], px[3]), (255, 255), "{x} {y}");
                        // What is far away gets narrower: in the middle of the outline more than half of it is seen.
                        let bend = pose.high / (d.quad.far.1 - d.quad.far.0) - 1.0;
                        let u = part / (1.0 + bend - bend * part);
                        let v = (fy - top) / (bottom - top);
                        assert!((px[0] as f32 / 255.0 - u).abs() < 0.02 && (px[1] as f32 / 255.0 - v).abs() < 0.025, "{x} {y}: {px:?}, {u} {v}");
                    } else if !(-0.02..=1.02).contains(&part) || fy < top - 2.0 || fy > bottom + 2.0 {
                        assert_eq!(px, [0; 4], "{x} {y}: nothing is there");
                    }
                }
            }
            assert!(seen > 1000, "{seen}");
        }
    }

    #[test]
    fn unturned_it_is_the_window_itself() {
        let p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        let px: Vec<[u8; 4]> = (0..200 * 100u32).map(|i| [(i * 37 % 251) as u8, (i * 101 % 241) as u8, (i % 7 * 36) as u8, 255]).collect();
        let picture = picture(&p, 200, 100, &px);
        // In points of 1.5 pixels and back, as it comes.
        let pose = Pose::flat(Rect::new(30.0 / 1.5, 20.0 / 1.5, 200.0 / 1.5, 100.0 / 1.5));
        let q = pose.quad(300.0);
        let k = 1.5;
        let quad = Quad { left: q.left * k, right: q.right * k, near: (q.near.0 * k, q.near.1 * k), far: (q.far.0 * k, q.far.1 * k) };
        let shadow = Shadow { strength: 0.3, reach: 16.0, drop: 4.0, grow: 0.0 };
        let got = drawn(&p, (260, 150), &picture, &Drawn { quad, horizon: 450.0, size: (200.0, 100.0), radius: 12.0, shadow, shade: WHOLE });
        for y in 0..100 {
            for x in 0..200 {
                let corner = !(12..188).contains(&x) && !(12..88).contains(&y);
                assert!(corner || got[(y + 20) * 260 + x + 30] == px[y * 200 + x], "{x} {y}");
            }
        }
        let alpha = |x: usize, y: usize| got[y * 260 + x][3];
        assert!(alpha(30, 20) < 60, "the corner is cut off");
        assert!(alpha(130, 122) > 40 && alpha(130, 122) > alpha(130, 132) && alpha(130, 145) == 0, "a shadow that ends");
    }

    #[test]
    fn a_sheet_gets_darker_and_lets_through_what_is_behind_but_not_its_shadow() {
        let p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        let picture = p.shrinkable(8, 8, &[[255; 4]; 64]).unwrap();
        let shade = Shade { bright: (1.0, 0.5), solid: (0.8, 0.8) };
        let d = Drawn { shade, shadow: Shadow { strength: 0.6, reach: 8.0, drop: 0.0, grow: 0.0 }, ..plain(Pose::flat(Rect::new(20.0, 20.0, 100.0, 50.0)), 0.0, (100.0, 50.0)) };
        let got = drawn(&p, (140, 90), &picture, &d);
        let (left, right) = (got[45 * 140 + 21], got[45 * 140 + 118]);
        assert!(left[3].abs_diff(204) < 3 && right[3].abs_diff(204) < 3, "{left:?} {right:?}");
        assert!(left[0] > 198 && right[0].abs_diff(103) < 5, "{left:?} {right:?}");
        assert!(got[45 * 140 + 16][3] > 20 && got[45 * 140 + 16][0] == 0, "around it there is the shadow");
        // Of another one behind it nothing shines through, but it has the shadow on it.
        let t = Tilter::new(&p).unwrap();
        let (texture, view) = target(&p, (140, 90));
        t.clear(&p, &view);
        t.draw(&p, &view, (140, 90), &picture, &plain(Pose::flat(Rect::new(0.0, 0.0, 70.0, 90.0)), 0.0, (70.0, 90.0))).unwrap();
        t.draw(&p, &view, (140, 90), &picture, &d).unwrap();
        let both = read(&p, &texture, (140, 90));
        assert_eq!(both[45 * 140 + 40], got[45 * 140 + 40]);
        assert!(both[45 * 140 + 16][3] == 255 && both[45 * 140 + 16][0] < 235 && both[45 * 140 + 2] == [255; 4], "{:?}", both[45 * 140 + 16]);
    }

    #[test]
    fn a_smaller_picture_shows_the_same() {
        let p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        let px: Vec<[u8; 4]> = (0..640 * 400).map(|i| if (i % 640) / 80 % 2 == 0 { [255, 255, 255, 255] } else { [0, 0, 0, 255] }).collect();
        let large = picture(&p, 640, 400, &px);
        let small = p.smaller(&large, 200).unwrap();
        assert_eq!((small.size(), p.smaller(&small, 200).unwrap().size()), ((160, 100), (160, 100)));
        let d = plain(Pose::flat(Rect::new(0.0, 0.0, 80.0, 50.0)), 0.0, (640.0, 400.0));
        let (a, b) = (drawn(&p, (80, 50), &large, &d), drawn(&p, (80, 50), &small, &d));
        assert!(a.iter().zip(&b).all(|(a, b)| a[0].abs_diff(b[0]) < 12), "stripes in both");
        assert!(b[25 * 80 + 5][0] > 240 && b[25 * 80 + 15][0] < 15);
    }
}
