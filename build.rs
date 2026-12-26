//! Renders assets/logo.svg into the executable's icon and the in-app logo.

use std::{env, fs, path::Path};

use resvg::{tiny_skia, usvg};

fn main() {
    println!("cargo:rerun-if-changed=assets/logo.svg");
    println!("cargo:rerun-if-changed=build.rs");
    let out = env::var("OUT_DIR").unwrap();
    let svg = fs::read("assets/logo.svg").unwrap();
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
    let render = |size: u32| {
        let mut pixels = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / tree.size().width();
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixels.as_mut());
        pixels.encode_png().unwrap()
    };
    let images = [16, 20, 24, 32, 40, 48, 64, 256].map(|size| (size, render(size)));

    // ICO: a header, one 16-byte entry per image, then the PNGs themselves.
    let mut ico = vec![0, 0, 1, 0, images.len() as u8, 0];
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, png) in &images {
        let side = (*size % 256) as u8; // 0 means 256
        ico.extend([side, side, 0, 0, 1, 0, 32, 0]);
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += png.len() as u32;
    }
    images.iter().for_each(|(_, png)| ico.extend(png));
    let icon = Path::new(&out).join("icon.ico");
    fs::write(&icon, ico).unwrap();
    // The size the window draws it at: the renderer does not shrink large images smoothly.
    fs::write(Path::new(&out).join("logo.png"), render(64)).unwrap();

    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(icon.to_str().unwrap())
        .set("ProductName", "Digital Wellbeing")
        .set("FileDescription", "Digital Wellbeing")
        .set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
</windowsSettings></application>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
</application></compatibility>
</assembly>"#,
        );
    resource.compile().unwrap();
}
