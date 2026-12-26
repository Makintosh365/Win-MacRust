//! Draws windows in the shapes of `ui::genie` with the graphics card.
//!
//! In these shapes the sides depend on the height alone. So there is no need for a mesh: for every pixel the shader
//! works out which point of the window it shows and how far away the outline is, which gives smooth edges and a shadow
//! for free.

pub mod tilt;

use windows::Win32::Foundation::{E_FAIL, HMODULE};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGIAdapter;
use windows::core::{PCSTR, Result, s};

use crate::gfx::canvas::Canvas;
use crate::ui::genie::Shape;
use crate::ui::side::Side;

const SHADER: &str = "
cbuffer Frame : register(b0) {
    float4 quad;     // what is drawn at all: left, top, right, bottom
    float2 target;   // the size of the target
    float2 ends;     // the upper and the lower edge of the window
    float2 size;     // of the picture, in its own pixels
    float radius;    // of its corners, in its own pixels
    float strength;  // of the shadow
    float reach;     // how far the shadow gets soft
    float drop;      // how far down it falls
    float grow;      // by how much it is larger than the window on every side
    float strip;     // so many rows at the top keep their size, whatever the rest does
    float turn;      // the edge that everything leads to: -1 the left one, 0 the lower one, 1 the right one
    float high;      // how far it is across the target towards that edge
};
Buffer<float2> sides : register(t0);
Texture2D picture : register(t1);
SamplerState even : register(s0);

float4 vs(uint id : SV_VertexID) : SV_Position {
    float2 p = lerp(quad.xy, quad.zw, float2(id & 1, id >> 1));
    return float4(p / target * float2(2, -2) + float2(-1, 1), 0, 1);
}

// The distance to the outline in pixels of the screen, negative inside. Also the place in the picture, and how that
// changes to the right and down.
float outline(float2 at, out float2 uv, out float2 dx, out float2 dy) {
    // At a side all of it is worked out lying, and the answers are turned at the end.
    float2 whole = turn == 0 ? size : size.yx;
    at = turn == 0 ? at : float2(at.y, turn < 0 ? high - at.x : at.x);
    int y = clamp((int)floor(at.y), 1, (int)high - 2);
    float2 here = sides[y], steep = (sides[y + 1] - sides[y - 1]) * 0.5;
    float wide = max(here.y - here.x, 0.01), high = max(ends.y - ends.x, 0.01);
    uv = float2((at.x - here.x) / wide, (at.y - ends.x) / high);
    dx = float2(1 / wide, 0);
    dy = float2(-lerp(steep.x, steep.y, saturate(uv.x)) / wide, 1 / high);
    float2 q = (abs(uv - 0.5) - 0.5) * whole + radius, o = max(q, 0);
    float d = length(o) + min(max(q.x, q.y), 0) - radius;
    float2 n = any(o > 0) ? normalize(o) : q.x > q.y ? float2(1, 0) : float2(0, 1);
    n *= (uv < 0.5 ? -1 : 1) * whole;
    d /= max(length(float2(dot(n, dx), dot(n, dy))), 1e-4);
    if (turn != 0) {
        float2 along = dx, down = dy;
        uv = float2(turn < 0 ? 1 - uv.y : uv.y, uv.x);
        dx = float2(down.y, turn * down.x);
        dy = float2(0, along.x);
    }
    return d;
}

float4 ps(float4 at : SV_Position) : SV_Target {
    float2 uv, dx, dy, a, b, c;
    float inside = saturate(0.5 - outline(at.xy, uv, dx, dy));
    float dark = strength * smoothstep(reach, -reach, outline(at.xy - float2(0, drop), a, b, c) - grow);
    if (strip > 0) {
        // The title: its left half stays at the left, the other one with the buttons at the right.
        float2 wide = 1 / max(float2(dx.x, dy.y), 1e-6), p = uv * wide;
        if (p.y < strip) {
            uv = float2(uv.x < 0.5 ? min(p.x, size.x * 0.5) : max(size.x - (wide.x - p.x), size.x * 0.5), p.y) / size;
            dx = float2(1 / size.x, 0);
            dy = float2(0, 1 / size.y);
        } else {
            float part = (size.y - strip) / max(wide.y - strip, 1);
            uv.y = (strip + (p.y - strip) * part) / size.y;
            dy.y = part / size.y;
        }
    }
    // The thin line that Windows draws around windows lets some of what is behind through.
    float4 seen = picture.SampleGrad(even, uv, dx, dy) * inside;
    return float4(seen.rgb, seen.a + dark * (1 - seen.a));
}
";

#[repr(C)]
#[derive(Clone, Copy)]
struct Frame {
    quad: [f32; 4],
    target: [f32; 2],
    ends: [f32; 2],
    size: [f32; 2],
    radius: f32,
    strength: f32,
    reach: f32,
    drop: f32,
    grow: f32,
    strip: f32,
    turn: f32,
    high: f32,
    /// The graphics card takes such a piece only in whole parts of 16 bytes.
    _rest: [f32; 2],
}

/// The corners and the shadow of a window, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub radius: f32,
    pub strength: f32,
    pub reach: f32,
    pub drop: f32,
    pub grow: f32,
    /// How high its title is, if that is to keep its size while the rest is stretched.
    pub strip: f32,
}

/// A picture of a window that only the graphics card can read.
#[derive(Clone)]
pub struct Picture {
    view: ID3D11ShaderResourceView,
    size: (u32, u32),
}

pub struct Painter {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    vertices: ID3D11VertexShader,
    pixels: ID3D11PixelShader,
    even: ID3D11SamplerState,
    over: ID3D11BlendState,
    frame: ID3D11Buffer,
    /// The sides for every row of the target, and how many rows there is room for.
    sides: Option<(ID3D11Buffer, ID3D11ShaderResourceView, usize)>,
    rows: Vec<[f32; 2]>,
    empty: ID3D11ShaderResourceView,
}

/// One clear pixel.
static NOTHING: [u8; 4] = [0; 4];

/// Calls a function that hands out what it makes through its last argument.
fn made<T>(f: impl FnOnce(Option<*mut Option<T>>) -> Result<()>) -> Result<T> {
    let mut t = None;
    f(Some(&mut t))?;
    t.ok_or(E_FAIL.into())
}

fn compile(source: &str, entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    let mut code = None;
    unsafe {
        D3DCompile(source.as_ptr().cast(), source.len(), PCSTR::null(), None, None, entry, target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, None)?;
        let code: ID3DBlob = code.ok_or(E_FAIL)?;
        // The blob holds this many bytes for as long as it lives.
        Ok(std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()).to_vec())
    }
}

/// Fills a buffer that the processor writes anew every time.
unsafe fn write<T: Copy>(context: &ID3D11DeviceContext, buffer: &ID3D11Buffer, data: &[T]) -> Result<()> {
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe {
        context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), m.pData.cast(), data.len());
        context.Unmap(buffer, 0);
    }
    Ok(())
}

impl Picture {
    /// The memory it takes up, with its smaller copies.
    pub fn bytes(&self) -> usize {
        self.size.0 as usize * self.size.1 as usize * 16 / 3
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }
}

impl Painter {
    /// On the graphics card of a display, or `None` for the one that Windows prefers.
    pub fn new(adapter: Option<&IDXGIAdapter>) -> Result<Painter> {
        Painter::with(adapter, if adapter.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_HARDWARE })
    }

    fn with(adapter: Option<&IDXGIAdapter>, kind: D3D_DRIVER_TYPE) -> Result<Painter> {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(adapter, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.ok_or(E_FAIL)?, context.ok_or(E_FAIL)?);
            let (vs, ps) = (compile(SHADER, s!("vs"), s!("vs_5_0"))?, compile(SHADER, s!("ps"), s!("ps_5_0"))?);
            // The window gets narrow long before it gets low: without this it would be blurred as much as it is narrow.
            let even = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_ANISOTROPIC,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxAnisotropy: 8,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut over = D3D11_BLEND_DESC::default();
            over.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let d = D3D11_TEXTURE2D_DESC {
                Width: 1,
                Height: 1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let zero = D3D11_SUBRESOURCE_DATA { pSysMem: (&raw const NOTHING).cast(), SysMemPitch: 4, SysMemSlicePitch: 0 };
            let clear: ID3D11Texture2D = made(|t| device.CreateTexture2D(&d, Some(&zero), t))?;
            Ok(Painter {
                vertices: made(|t| device.CreateVertexShader(&vs, None, t))?,
                pixels: made(|t| device.CreatePixelShader(&ps, None, t))?,
                even: made(|t| device.CreateSamplerState(&even, t))?,
                over: made(|t| device.CreateBlendState(&over, t))?,
                frame: made(|t| device.CreateBuffer(&changing(size_of::<Frame>(), D3D11_BIND_CONSTANT_BUFFER), None, t))?,
                sides: None,
                rows: Vec::new(),
                empty: made(|t| device.CreateShaderResourceView(&clear, None, t))?,
                device,
                context,
            })
        }
    }

    /// Takes a part of a picture and makes smaller copies of it, so that it stays clean when the window gets small.
    /// `stamp` is something solid that belongs on it, and how far from the right edge and the upper one.
    pub fn finish(&self, raw: &ID3D11Texture2D, part: &D3D11_BOX, stamp: Option<(&Canvas, i32, i32)>) -> Result<Picture> {
        unsafe {
            let size = (part.right.saturating_sub(part.left), part.bottom.saturating_sub(part.top));
            let d = D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                ..Default::default()
            };
            let whole: ID3D11Texture2D = made(|t| self.device.CreateTexture2D(&d, None, t))?;
            let view: ID3D11ShaderResourceView = made(|t| self.device.CreateShaderResourceView(&whole, None, t))?;
            self.context.CopySubresourceRegion(&whole, 0, 0, 0, 0, raw, 0, Some(part));
            if let Some((c, x, y)) = stamp.map(|(c, right, y)| (c, size.0 as i32 - right - c.w, y)).filter(|(c, x, y)| *x >= 0 && *y >= 0 && x + c.w <= size.0 as i32 && y + c.h <= size.1 as i32) {
                let place = D3D11_BOX { left: x as u32, top: y as u32, front: 0, right: (x + c.w) as u32, bottom: (y + c.h) as u32, back: 1 };
                self.context.UpdateSubresource(&whole, 0, Some(&place), c.px.as_ptr().cast(), c.w as u32 * 4, 0);
            }
            self.context.GenerateMips(&view);
            Ok(Picture { view, size })
        }
    }

    /// Read a small, already generated mip level after the animation has settled. The original
    /// stays on the GPU. No new screen capture or full-size CPU copy is made for the Dock.
    pub(super) fn thumbnail(&self, picture: &Picture) -> Result<crate::gfx::bitmap::Bitmap> {
        use windows::core::Interface;
        unsafe {
            let resource = picture.view.GetResource()?;
            let texture: ID3D11Texture2D = resource.cast()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut d);
            if d.Format != DXGI_FORMAT_B8G8R8A8_UNORM || d.ArraySize != 1 || d.Width == 0 || d.Height == 0 {
                return Err(E_FAIL.into());
            }
            let mut level = 0;
            while d.Width.max(d.Height) > 320 && level + 1 < d.MipLevels {
                level += 1;
                d.Width = (d.Width / 2).max(1);
                d.Height = (d.Height / 2).max(1);
            }
            if d.Width.max(d.Height) > 320 {
                return Err(E_FAIL.into());
            }
            let (w, h) = (d.Width as usize, d.Height as usize);
            let d = D3D11_TEXTURE2D_DESC {
                MipLevels: 1, Usage: D3D11_USAGE_STAGING, BindFlags: 0, MiscFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..d
            };
            let copy: ID3D11Texture2D = made(|t| self.device.CreateTexture2D(&d, None, t))?;
            self.context.CopySubresourceRegion(&copy, 0, 0, 0, 0, &texture, level, None);
            let mut px = Vec::with_capacity(w * h);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            for y in 0..h {
                let row = m.pData.cast::<u8>().add(y * m.RowPitch as usize).cast::<[u8; 4]>();
                px.extend_from_slice(std::slice::from_raw_parts(row, w));
            }
            self.context.Unmap(&copy, 0);
            Ok(crate::gfx::bitmap::Bitmap::new(w, h, px))
        }
    }

    /// A picture of this size with nothing on it: what is drawn with that is only a shadow.
    pub fn nothing(&self, w: u32, h: u32) -> Picture {
        Picture { view: self.empty.clone(), size: (w, h) }
    }

    /// A picture from pixels, for one that is drawn as large as it is. Any thread may do that, and it takes its time.
    pub fn upload(device: &ID3D11Device, w: i32, h: i32, px: &[[u8; 4]]) -> Result<Picture> {
        if w <= 0 || h <= 0 || px.len() != (w * h) as usize {
            return Err(E_FAIL.into());
        }
        let d = D3D11_TEXTURE2D_DESC {
            Width: w as u32,
            Height: h as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: px.as_ptr().cast(), SysMemPitch: w as u32 * 4, SysMemSlicePitch: 0 };
        unsafe {
            let texture: ID3D11Texture2D = made(|t| device.CreateTexture2D(&d, Some(&data), t))?;
            Ok(Picture { view: made(|t| device.CreateShaderResourceView(&texture, None, t))?, size: (w as u32, h as u32) })
        }
    }

    /// Clears a target of `size` pixels, whose corner is at `origin` on the screen, and draws a window on it.
    pub fn draw(&mut self, target: &ID3D11RenderTargetView, size: (i32, i32), origin: (i32, i32), shape: &Shape, picture: &Picture, look: &Look) -> Result<()> {
        unsafe { self.context.ClearRenderTargetView(target, &[0.0; 4]) };
        self.draw_over(target, size, origin, shape, picture, look)
    }

    /// The same on top of what is there.
    pub fn draw_over(&mut self, target: &ID3D11RenderTargetView, size: (i32, i32), origin: (i32, i32), shape: &Shape, picture: &Picture, look: &Look) -> Result<()> {
        let (w, h) = (size.0 as f32, size.1 as f32);
        let (ox, oy) = (origin.0 as f32, origin.1 as f32);
        // The target as the shape sees it: how many rows there are towards the edge, and where its corner is.
        let (high, along, down) = match shape.side {
            Side::Left => (size.0, oy, -ox - w),
            Side::Bottom => (size.1, ox, oy),
            Side::Right => (size.0, oy, ox),
        };
        self.rows.clear();
        self.rows.extend((0..high).map(|y| {
            let (a, b) = shape.sides(down + y as f32 + 0.5);
            [a - along, b - along]
        }));
        let r = shape.bounds().shift(-ox, -oy).grow(look.reach + look.drop + look.grow + 1.0);
        let quad = [r.x.max(0.0), r.y.max(0.0), r.right().min(w), r.bottom().min(h)];
        let frame = Frame {
            quad,
            target: [w, h],
            ends: [shape.top - down, shape.bottom - down],
            size: [picture.size.0 as f32, picture.size.1 as f32],
            radius: look.radius,
            strength: look.strength,
            reach: look.reach,
            drop: look.drop,
            grow: look.grow,
            strip: look.strip,
            turn: [-1.0, 0.0, 1.0][shape.side as usize],
            high: high as f32,
            _rest: [0.0; 2],
        };
        unsafe {
            let c = &self.context;
            if quad[0] >= quad[2] || quad[1] >= quad[3] {
                return Ok(());
            }
            if self.sides.as_ref().is_none_or(|s| s.2 < self.rows.len()) {
                let room = self.rows.len();
                let buffer: ID3D11Buffer = made(|t| self.device.CreateBuffer(&changing(room * size_of::<[f32; 2]>(), D3D11_BIND_SHADER_RESOURCE), None, t))?;
                let mut d = D3D11_SHADER_RESOURCE_VIEW_DESC { Format: DXGI_FORMAT_R32G32_FLOAT, ViewDimension: D3D11_SRV_DIMENSION_BUFFER, ..Default::default() };
                d.Anonymous.Buffer.Anonymous2.NumElements = room as u32;
                let view = made(|t| self.device.CreateShaderResourceView(&buffer, Some(&d), t))?;
                self.sides = Some((buffer, view, room));
            }
            let (sides, rows, _) = self.sides.as_ref().ok_or(E_FAIL)?;
            write(c, sides, &self.rows)?;
            write(c, &self.frame, &[frame])?;
            let frame = [Some(self.frame.clone())];
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c.VSSetShader(&self.vertices, None);
            c.VSSetConstantBuffers(0, Some(&frame));
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w, Height: h, MaxDepth: 1.0, ..Default::default() }]));
            c.PSSetShader(&self.pixels, None);
            c.PSSetConstantBuffers(0, Some(&frame));
            c.PSSetShaderResources(0, Some(&[Some(rows.clone()), Some(picture.view.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.even.clone())]));
            c.OMSetBlendState(&self.over, None, u32::MAX);
            c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            c.Draw(4, 0);
            c.OMSetRenderTargets(None, None);
        }
        Ok(())
    }
}

fn changing(bytes: usize, bind: D3D11_BIND_FLAG) -> D3D11_BUFFER_DESC {
    D3D11_BUFFER_DESC { ByteWidth: bytes as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: bind.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::canvas::Rect;
    use crate::ui::genie::{Effect, Flight, Target};
    use std::time::Instant;

    const PLAIN: Look = Look { radius: 0.0, strength: 0.0, reach: 1.0, drop: 0.0, grow: 0.0, strip: 0.0 };

    /// Something to draw on without any window or display.
    pub(super) fn target(p: &Painter, size: (i32, i32)) -> (ID3D11Texture2D, ID3D11RenderTargetView) {
        let d = D3D11_TEXTURE2D_DESC {
            Width: size.0 as u32,
            Height: size.1 as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        unsafe {
            let t: ID3D11Texture2D = made(|t| p.device.CreateTexture2D(&d, None, t)).unwrap();
            let view = made(|v| p.device.CreateRenderTargetView(&t, None, v)).unwrap();
            (t, view)
        }
    }

    /// Reads back what is on it.
    pub(super) fn read(p: &Painter, t: &ID3D11Texture2D, size: (i32, i32)) -> Vec<[u8; 4]> {
        unsafe {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            t.GetDesc(&mut d);
            let d = D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..d };
            let copy: ID3D11Texture2D = made(|t| p.device.CreateTexture2D(&d, None, t)).unwrap();
            p.context.CopyResource(&copy, t);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            p.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
            let row = |y: i32| std::slice::from_raw_parts(m.pData.cast::<u8>().add(y as usize * m.RowPitch as usize).cast::<[u8; 4]>(), size.0 as usize);
            let px = (0..size.1).flat_map(|y| row(y).to_vec()).collect();
            p.context.Unmap(&copy, 0);
            px
        }
    }

    fn drawn(p: &mut Painter, size: (i32, i32), origin: (i32, i32), shape: &Shape, picture: &Picture, look: &Look) -> Vec<[u8; 4]> {
        let (t, view) = target(p, size);
        p.draw(&view, size, origin, shape, picture, look).unwrap();
        read(p, &t, size)
    }

    /// A picture made of these pixels.
    pub(super) fn picture(p: &Painter, w: i32, h: i32, px: &[[u8; 4]]) -> Picture {
        stamped(p, w, h, px, None)
    }

    fn stamped(p: &Painter, w: i32, h: i32, px: &[[u8; 4]], stamp: Option<(&Canvas, i32, i32)>) -> Picture {
        assert!(px.len() == (w * h) as usize);
        let d = D3D11_TEXTURE2D_DESC {
            Width: w as u32,
            Height: h as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: px.as_ptr().cast(), SysMemPitch: w as u32 * 4, SysMemSlicePitch: 0 };
        let raw: ID3D11Texture2D = unsafe { made(|t| p.device.CreateTexture2D(&d, Some(&data), t)) }.unwrap();
        p.finish(&raw, &D3D11_BOX { left: 0, top: 0, front: 0, right: w as u32, bottom: h as u32, back: 1 }, stamp).unwrap()
    }

    /// A picture whose colours say where in it one is: blue across, green down.
    fn chart(p: &Painter, w: i32, h: i32) -> Picture {
        let px: Vec<[u8; 4]> = (0..w * h).map(|i| [((i % w) * 255 / (w - 1)) as u8, ((i / w) * 255 / (h - 1)) as u8, 255, 255]).collect();
        picture(p, w, h, &px)
    }

    #[test]
    fn the_dock_reads_only_a_small_copy_with_the_right_pitch_and_colours() {
        let p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        for (w, h) in [(1541, 769), (240, 512), (87, 50)] {
            let b = p.thumbnail(&chart(&p, w, h)).unwrap();
            let l = b.full();
            assert!(l.w.max(l.h) <= 320);
            assert!((l.w as f32 / l.h as f32 - w as f32 / h as f32).abs() < 0.04);
            let near = |got: u8, want: u8| assert!(got.abs_diff(want) < 6, "{got} vs {want}");
            near(l.px[l.w - 1][0], 255);
            near(l.px[l.w - 1][1], 0);
            near(l.px[l.w * (l.h - 1)][1], 255);
            assert!(l.px.iter().all(|p| p[2..] == [255, 255]));
        }
    }

    #[test]
    fn every_point_of_the_window_is_where_the_shape_says() {
        // The software card of Windows: it is there on every computer.
        let mut p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        let picture = chart(&p, 580, 404);
        let to = Target { icon: Rect::new(541.0, 489.0, 28.0, 28.0), edge: 485.0, side: Side::Bottom };
        for effect in [Effect::Genie, Effect::Scale] {
            for seconds in [0.0, 0.12, 0.2, 0.3] {
                let mut f = Flight::new(effect, Rect::new(94.0, 20.0, 580.0, 404.0), true);
                f.step(seconds);
                let s = f.shape(&to);
                // The target is a part of the screen, as a real one may be.
                let px = drawn(&mut p, (700, 520), (20, 10), &s, &picture, &PLAIN);
                let mut seen = 0;
                for y in (12..528).step_by(7) {
                    let (l, r) = s.sides(y as f32 + 0.5);
                    for x in (22..718).step_by(5) {
                        let got = px[((y - 10) * 700 + x - 20) as usize];
                        let (u, v) = ((x as f32 + 0.5 - l) / (r - l), s.row(y as f32 + 0.5));
                        // Right at the edge a pixel is only partly covered.
                        let near = 2.5 / (r - l).max(1.0);
                        if u > near && u < 1.0 - near && v > 0.03 && v < 0.97 {
                            seen += 1;
                            assert_eq!((got[2], got[3]), (255, 255), "{effect:?} {seconds} at {x} {y}");
                            // A small window shows many rows and columns of the picture in one pixel.
                            let (du, dv) = (got[0] as f32 / 255.0 - u, got[1] as f32 / 255.0 - v);
                            assert!(du.abs() < 0.02 + 1.0 / (r - l) && dv.abs() < 0.02 + 1.0 / (s.bottom - s.top), "{effect:?} {seconds} at {x} {y}: off by {du} {dv}");
                        } else if u < -near || u > 1.0 + near || v < -0.03 || v > 1.03 {
                            assert_eq!(got, [0; 4], "{effect:?} {seconds} at {x} {y}: nothing is there");
                        }
                    }
                }
                assert!(seen > 5, "{effect:?} {seconds}: {seen}");
            }
        }
    }

    #[test]
    fn a_window_on_its_way_to_a_side_stays_upright() {
        let mut p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        let picture = chart(&p, 404, 300);
        let rest = Rect::new(180.0, 90.0, 404.0, 300.0);
        for side in [Side::Left, Side::Right] {
            // The icon at the edge of a display of 760 × 520, and the target a part of that.
            let (x, edge) = if side == Side::Left { (6.0, 40.0) } else { (726.0, 720.0) };
            let to = Target { icon: Rect::new(x, 300.0, 28.0, 28.0), edge, side };
            for seconds in [0.0, 0.12, 0.2, 0.3] {
                let mut f = Flight::new(Effect::Genie, rest, true);
                f.step(seconds);
                let s = f.shape(&to);
                let px = drawn(&mut p, (740, 500), (10, 8), &s, &picture, &PLAIN);
                let turn = crate::ui::side::Turn::plain(side);
                let mut seen = 0;
                for y in (10..506).step_by(5) {
                    for x in (12..748).step_by(7) {
                        let got = px[((y - 8) * 740 + x - 10) as usize];
                        let (along, down) = turn.lay((x as f32 + 0.5, y as f32 + 0.5));
                        let (a, b) = s.sides(down);
                        let (part, deep) = ((along - a) / (b - a), s.row(down));
                        // From the left to the right in the window, and from its title down.
                        let (u, v) = (if side == Side::Left { 1.0 - deep } else { deep }, part);
                        let near = 2.5 / (b - a).max(1.0);
                        if part > near && part < 1.0 - near && deep > 0.03 && deep < 0.97 {
                            seen += 1;
                            let (du, dv) = (got[0] as f32 / 255.0 - u, got[1] as f32 / 255.0 - v);
                            assert!(du.abs() < 0.02 + 1.0 / (s.bottom - s.top) && dv.abs() < 0.02 + 1.0 / (b - a), "{side:?} {seconds} at {x} {y}: off by {du} {dv}");
                        } else if part < -near || part > 1.0 + near || deep < -0.03 || deep > 1.03 {
                            assert_eq!(got, [0; 4], "{side:?} {seconds} at {x} {y}: nothing is there");
                        }
                    }
                }
                assert!(seen > 5, "{side:?} {seconds}: {seen}");
            }
        }
    }

    #[test]
    fn a_title_keeps_its_size_while_the_rest_is_stretched() {
        let mut p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        // A title of 10 rows with a mark at either end, and a body with a line in the middle.
        let px: Vec<[u8; 4]> = (0..100 * 60).map(|i| (i % 100, i / 100)).map(|(x, y)| match (x, y) {
            (4..8, 3..7) => [0, 0, 255, 255],
            (92..96, 3..7) => [0, 255, 0, 255],
            (_, 0..10) => [50, 50, 50, 255],
            (_, 32..38) => [255, 255, 255, 255],
            _ => [20, 20, 20, 255],
        }).collect();
        let picture = picture(&p, 100, 60, &px);
        for (w, h) in [(300.0, 160.0), (60.0, 40.0)] {
            let s = Shape::at_rest(Rect::new(10.0, 10.0, w, h));
            let got = drawn(&mut p, (320, 180), (0, 0), &s, &picture, &Look { strip: 10.0, ..PLAIN });
            let at = |x: f32, y: f32| got[(10.0 + y) as usize * 320 + (10.0 + x) as usize];
            assert_eq!((at(5.5, 5.0), at(w - 6.5, 5.0)), ([0, 0, 255, 255], [0, 255, 0, 255]), "{w} x {h}");
            assert_eq!((at(12.0, 5.0), at(w * 0.5, 5.0)), ([50, 50, 50, 255], [50, 50, 50, 255]));
            // The line is in the middle of what is below the title.
            assert!(at(w * 0.5, 10.0 + (h - 10.0) * 0.5)[0] > 200 && at(w * 0.5, 10.0 + (h - 10.0) * 0.3)[0] < 60, "{w} x {h}");
        }
    }

    #[test]
    fn a_stamp_is_where_it_belongs_and_nowhere_else() {
        let mut p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        let mut c = Canvas::new(20, 8);
        c.px.fill([1, 2, 200, 255]);
        let px = vec![[90, 90, 90, 255]; 200 * 100];
        let s = Shape::at_rest(Rect::new(0.0, 0.0, 200.0, 100.0));
        // One that does not fit is left out: the window has another size by now.
        for (x, y, fits) in [(30, 40, true), (190, 40, false), (30, 95, false), (-1, 0, false)] {
            let picture = stamped(&p, 200, 100, &px, Some((&c, 200 - 20 - x, y)));
            let got = drawn(&mut p, (200, 100), (0, 0), &s, &picture, &PLAIN);
            let there = (0..200 * 100).filter(|i| got[*i as usize] == [1, 2, 200, 255]).map(|i| (i % 200, i / 200)).collect::<Vec<(i32, i32)>>();
            assert_eq!(there.len(), if fits { 160 } else { 0 });
            assert!(there.iter().all(|(a, b)| (x..x + 20).contains(a) && (y..y + 8).contains(b)));
        }
    }

    #[test]
    fn at_rest_it_is_the_window_itself() {
        let mut p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        let px: Vec<[u8; 4]> = (0..200 * 100u32).map(|i| [(i * 37 % 251) as u8, (i * 101 % 241) as u8, (i % 7 * 36) as u8, 255]).collect();
        let picture = picture(&p, 200, 100, &px);
        let s = Shape::at_rest(Rect::new(30.0, 20.0, 200.0, 100.0));
        let got = drawn(&mut p, (260, 150), (0, 0), &s, &picture, &Look { radius: 12.0, strength: 0.3, reach: 16.0, drop: 4.0, grow: 0.0, strip: 0.0 });
        for y in 0..100 {
            for x in 0..200 {
                let corner = !(12..188).contains(&x) && !(12..88).contains(&y);
                let (a, b) = (got[(y + 20) * 260 + x + 30], px[y * 200 + x]);
                assert!(corner || a == [b[0], b[1], b[2], 255], "{x} {y}: {a:?} and not {b:?}");
            }
        }
        let alpha = |x: usize, y: usize| got[y * 260 + x][3];
        assert!(alpha(30, 20) < 60, "the corner is cut off: {}", alpha(30, 20));
        assert!(alpha(130, 122) > 40 && alpha(130, 122) < 80 && alpha(130, 122) > alpha(130, 132) && alpha(130, 145) == 0, "a shadow that ends");
    }

    #[test]
    fn a_window_without_a_picture_has_a_shadow_all_the_same() {
        let mut p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        let picture = p.nothing(100, 60);
        let look = Look { radius: 12.0, strength: 0.4, reach: 10.0, drop: 0.0, grow: 0.0, strip: 0.0 };
        let got = drawn(&mut p, (160, 120), (0, 0), &Shape::at_rest(Rect::new(30.0, 30.0, 100.0, 60.0)), &picture, &look);
        let alpha = |x: usize, y: usize| got[y * 160 + x][3];
        assert!(alpha(80, 93) > 18 && alpha(80, 93) > alpha(80, 97) && alpha(80, 105) == 0, "{} {}", alpha(80, 93), alpha(80, 97));
    }

    #[test]
    fn what_is_thin_in_the_picture_stays_thin() {
        let mut p = Painter::with(None, D3D_DRIVER_TYPE_WARP).unwrap();
        let picture = picture(&p, 40, 40, &[[20, 40, 60, 100]; 1600]);
        let s = Shape::at_rest(Rect::new(10.0, 10.0, 40.0, 40.0));
        assert_eq!(drawn(&mut p, (60, 60), (0, 0), &s, &picture, &PLAIN)[30 * 60 + 30], [20, 40, 60, 100]);
    }

    /// How long a frame takes on the real graphics card with a display of 4K: run it with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn how_quickly_it_draws() {
        let mut p = Painter::new(None).unwrap();
        let picture = chart(&p, 3840, 1980);
        let to = Target { icon: Rect::new(1500.0, 2050.0, 84.0, 84.0), edge: 2040.0, side: Side::Bottom };
        let mut f = Flight::new(Effect::Genie, Rect::new(0.0, 48.0, 3840.0, 1980.0), true);
        let look = Look { radius: 12.0, strength: 0.3, reach: 40.0, drop: 12.0, grow: 0.0, strip: 0.0 };
        for _ in 0..12 {
            let t = Instant::now();
            let n = 50;
            // Reading back waits for the card; done once for many frames it does not count.
            unsafe {
                let d = D3D11_TEXTURE2D_DESC { Width: 3840, Height: 2160, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32, ..Default::default() };
                let target: ID3D11Texture2D = made(|t| p.device.CreateTexture2D(&d, None, t)).unwrap();
                let view: ID3D11RenderTargetView = made(|v| p.device.CreateRenderTargetView(&target, None, v)).unwrap();
                let done: ID3D11Query = made(|q| p.device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, q)).unwrap();
                let set_up = t.elapsed();
                let t = Instant::now();
                for _ in 0..n {
                    p.draw(&view, (3840, 2160), (0, 0), &f.shape(&to), &picture, &look).unwrap();
                }
                let own = t.elapsed() / n;
                p.context.End(&done);
                p.context.Flush();
                // Not being done yet is no error: only the answer itself tells.
                let mut answer = windows::core::BOOL(0);
                while !answer.as_bool() {
                    p.context.GetData(&done, Some((&raw mut answer).cast()), 4, 0).unwrap();
                    std::hint::spin_loop();
                }
                println!("a frame: {own:?} of the processor, {:?} until it is drawn, target made in {set_up:?}", t.elapsed() / n);
            }
            f.step(0.045);
        }
    }
}
