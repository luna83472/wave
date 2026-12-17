//! Makes the purple/black gradient variant of the logo:  cargo run --example recolor
use image::{imageops::FilterType, Rgba, RgbaImage};

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn main() {
    let src = image::open("assets/logo.png").expect("logo.png").to_rgba8();
    let (w, h) = src.dimensions();
    println!("size {w}x{h}, corner pixel {:?}, centre pixel {:?}", src.get_pixel(2, 2), src.get_pixel(w / 2, h / 2));

    // Light parts (the white in the original): bright violet -> deep purple.
    let (l1, l2) = ([0.82, 0.55, 1.00], [0.36, 0.13, 0.78]);
    // Dark parts (the black): near-black with a faint purple tint.
    let (d1, d2) = ([0.07, 0.03, 0.13], [0.02, 0.01, 0.05]);

    let mut out = RgbaImage::new(w, h);
    for (x, y, p) in src.enumerate_pixels() {
        let t = (x as f32 / w as f32 * 0.5 + y as f32 / h as f32 * 0.5).clamp(0.0, 1.0);
        let lum = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0;
        let c = lerp(lerp(d1, d2, t), lerp(l1, l2, t), lum);
        out.put_pixel(x, y, Rgba([(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8, p[3]]));
    }
    out.save("assets/logo-purple.png").unwrap();

    // Multi-size .ico, same recipe as make_ico.
    use image::codecs::ico::{IcoEncoder, IcoFrame};
    use image::ExtendedColorType;
    let frames: Vec<IcoFrame> = [16u32, 24, 32, 48, 64, 128, 256]
        .iter()
        .map(|&s| {
            let r = image::imageops::resize(&out, s, s, FilterType::Lanczos3);
            IcoFrame::as_png(r.as_raw(), s, s, ExtendedColorType::Rgba8).unwrap()
        })
        .collect();
    IcoEncoder::new(std::fs::File::create("assets/wave-purple.ico").unwrap()).encode_images(&frames).unwrap();
}
