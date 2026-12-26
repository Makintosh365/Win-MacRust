//! Orchard's own icons side by side, and the program's icon with its transparency:
//! `cargo run --profile quick --example icons -- icons.png logo.png orchard.ico`
use image::{ExtendedColorType, RgbaImage, codecs::ico::{IcoEncoder, IcoFrame}, imageops::{FilterType, resize}};
use orchard::{gfx::{bitmap::Bitmap, canvas::*}, ui::art};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut c = Canvas::new(1200, 280);
    c.gradient(Rect::new(-90.0, -90.0, 1400.0, 500.0), 0.0, Rgba::hex(0x6aa5e8), Rgba::hex(0xd98ab0));
    let all = [art::files(), art::apps(false), art::trash(false), art::trash(true), art::unknown(false), art::logo()];
    for (i, b) in all.iter().enumerate() {
        c.image(Rect::new(10.0 + i as f32 * 200.0, 10.0, 190.0, 190.0), b, 1.0, 0.0);
        c.image(Rect::new(70.0 + i as f32 * 200.0, 210.0, 56.0, 56.0), b, 1.0, 0.0);
    }
    let rgb: Vec<u8> = c.px.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    image::save_buffer(args.first().map_or("icons.png", |a| a), &rgb, 1200, 280, image::ColorType::Rgb8).unwrap();

    let Some(file) = args.get(1) else { return };
    let icon = &all[5];
    icon_rgba(icon, 256).save(file).unwrap();
    if let Some(file) = args.get(2) {
        // Common taskbar and title-bar sizes at 100–200% scaling, plus Explorer's large icons.
        let frames = [256, 128, 96, 64, 48, 40, 32, 28, 24, 20, 16].map(|size| {
            let pixels = icon_rgba(icon, size);
            IcoFrame::as_png(&pixels, size, size, ExtendedColorType::Rgba8).unwrap()
        });
        let mut data = Vec::new();
        IcoEncoder::new(&mut data).encode_images(&frames).unwrap();
        std::fs::write(file, data).unwrap();
    }
}

/// Filter premultiplied colours. Only convert back to straight RGBA after
/// resampling to keep the edge of the tile clean on a bright background.
fn icon_rgba(icon: &Bitmap, size: u32) -> RgbaImage {
    let level = icon.full();
    let source = RgbaImage::from_fn(level.w as u32, level.h as u32, |x, y| {
        let [b, g, r, a] = level.px[y as usize * level.w + x as usize];
        image::Rgba([r, g, b, a])
    });
    let mut image = if size == source.width() { source } else { resize(&source, size, size, FilterType::CatmullRom) };
    for pixel in image.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let straight = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
        pixel.0 = [straight(r), straight(g), straight(b), a];
    }
    image
}
