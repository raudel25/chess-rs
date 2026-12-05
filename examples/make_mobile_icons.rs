//! Renders the mobile app icons from `mobile/icon/*.svg`: every iOS size (opaque, as the App Store
//! requires) and the Android launcher icons, legacy and adaptive.
//! cargo run --release --example make_mobile_icons

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use resvg::{tiny_skia, usvg};

/// iOS icons: file name and pixel size (`AppIcon.appiconset/Contents.json`).
const IOS: [(&str, u32); 15] = [
    ("Icon-App-20x20@1x.png", 20),
    ("Icon-App-20x20@2x.png", 40),
    ("Icon-App-20x20@3x.png", 60),
    ("Icon-App-29x29@1x.png", 29),
    ("Icon-App-29x29@2x.png", 58),
    ("Icon-App-29x29@3x.png", 87),
    ("Icon-App-40x40@1x.png", 40),
    ("Icon-App-40x40@2x.png", 80),
    ("Icon-App-40x40@3x.png", 120),
    ("Icon-App-60x60@2x.png", 120),
    ("Icon-App-60x60@3x.png", 180),
    ("Icon-App-76x76@1x.png", 76),
    ("Icon-App-76x76@2x.png", 152),
    ("Icon-App-83.5x83.5@2x.png", 167),
    ("Icon-App-1024x1024@1x.png", 1024),
];

/// Android densities and the size of a 48dp legacy icon in each.
const ANDROID: [(&str, u32); 5] = [("mdpi", 48), ("hdpi", 72), ("xhdpi", 96), ("xxhdpi", 144), ("xxxhdpi", 192)];

fn load(path: &Path) -> usvg::Tree {
    let svg = std::fs::read(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    usvg::Tree::from_data(&svg, &usvg::Options::default()).expect("valid SVG")
}

fn render(tree: &usvg::Tree, size: u32) -> tiny_skia::Pixmap {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("non-zero size");
    let scale = size as f32 / tree.size().width();
    resvg::render(tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap
}

/// Saves without an alpha channel (the icons are fully opaque).
fn save_rgb(pixmap: &tiny_skia::Pixmap, path: &Path) {
    let rgb: Vec<u8> = pixmap.data().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let file = BufWriter::new(File::create(path).expect("can write the PNG"));
    let mut encoder = png::Encoder::new(file, pixmap.width(), pixmap.height());
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().and_then(|mut w| w.write_image_data(&rgb)).expect("can encode the PNG");
    println!("{}", path.display());
}

fn save_rgba(pixmap: &tiny_skia::Pixmap, path: &Path) {
    pixmap.save_png(path).expect("can write the PNG");
    println!("{}", path.display());
}

fn main() {
    let mobile = Path::new(env!("CARGO_MANIFEST_DIR")).join("mobile");
    let icon = load(&mobile.join("icon/icon.svg"));
    let background = load(&mobile.join("icon/background.svg"));
    let foreground = load(&mobile.join("icon/foreground.svg"));

    let ios = mobile.join("ios/Runner/Assets.xcassets/AppIcon.appiconset");
    for (name, size) in IOS {
        save_rgb(&render(&icon, size), &ios.join(name));
    }

    let res = mobile.join("android/app/src/main/res");
    for (density, size) in ANDROID {
        let dir = res.join(format!("mipmap-{density}"));
        std::fs::create_dir_all(&dir).expect("can create the mipmap folder");
        save_rgb(&render(&icon, size), &dir.join("ic_launcher.png"));
        // adaptive layers are 108dp: 2.25 times the 48dp legacy icon
        let layer = size * 9 / 4;
        save_rgb(&render(&background, layer), &dir.join("ic_launcher_background.png"));
        save_rgba(&render(&foreground, layer), &dir.join("ic_launcher_foreground.png"));
    }
}
