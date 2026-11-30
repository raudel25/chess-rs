//! Renders the application icon (assets/icon.svg) to the PNG sizes used by macOS and Linux.
//! cargo run --release --example make_icon

use resvg::{tiny_skia, usvg};

const SIZES: [u32; 7] = [16, 32, 64, 128, 256, 512, 1024];

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let svg = std::fs::read(root.join("icon.svg")).expect("assets/icon.svg exists");
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default()).expect("valid SVG");
    let out = root.join("icon");
    std::fs::create_dir_all(&out).expect("can create assets/icon");

    for size in SIZES {
        let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("non-zero size");
        let scale = size as f32 / tree.size().width();
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
        let path = out.join(format!("icon_{size}.png"));
        pixmap.save_png(&path).expect("can write the PNG");
        println!("{}", path.display());
    }
}
