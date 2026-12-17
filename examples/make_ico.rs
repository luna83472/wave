//! Regenerates assets/wave.ico from assets/logo.png:  cargo run --example make_ico
use image::{codecs::ico::{IcoEncoder, IcoFrame}, imageops::FilterType, ExtendedColorType};

fn main() {
    let src = image::open("assets/logo.png").expect("logo.png").to_rgba8();
    let frames: Vec<IcoFrame> = [16u32, 24, 32, 48, 64, 128, 256]
        .iter()
        .map(|&s| {
            let r = image::imageops::resize(&src, s, s, FilterType::Lanczos3);
            IcoFrame::as_png(r.as_raw(), s, s, ExtendedColorType::Rgba8).unwrap()
        })
        .collect();
    let f = std::fs::File::create("assets/wave.ico").unwrap();
    IcoEncoder::new(f).encode_images(&frames).unwrap();
}
