//! TDD 2.23l: a BMP in a document is shown, on every platform, without a
//! gdk-pixbuf BMP loader.

use gtk::gdk::prelude::{TextureExt, TextureExtManual};
use gtk::prelude::*;

use super::build::build_render_products;

/// A 32-bit 2×1 BMP, red then blue, under a V4 header that declares an alpha
/// mask and leaves every alpha byte zero. gdk-pixbuf 2.42 reads it as fully
/// transparent, so showing it opaque also says which decoder ran.
fn red_blue_bmp() -> Vec<u8> {
    const OFFSET: u32 = 14 + 108;
    let mut file = b"BM".to_vec();
    // File size, reserved, pixel offset; header size, width, height.
    for field in [OFFSET + 8, 0, OFFSET, 108, 2, 1] {
        file.extend(field.to_le_bytes());
    }
    file.extend(1u16.to_le_bytes()); // planes
    file.extend(32u16.to_le_bytes()); // bits per pixel
                                      // BI_BITFIELDS, image size, resolution, colour counts, then the masks.
    for field in [3u32, 8, 0, 0, 0, 0, 0x00FF_0000, 0xFF00, 0xFF, 0xFF00_0000] {
        file.extend(field.to_le_bytes());
    }
    file.resize(OFFSET as usize, 0);
    for pixel in [0x00FF_0000u32, 0x0000_00FF] {
        file.extend(pixel.to_le_bytes());
    }
    file
}

#[gtktest::test]
fn a_document_shows_its_bmp() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("pic.bmp"), red_blue_bmp()).unwrap();
    let products = build_render_products("![](pic.bmp)", Some(dir.path()), 1.0, false);
    let [(widget, _, _)] = &products.install.widgets.image_bounded[..] else {
        panic!("one picture is anchored for the BMP");
    };
    let texture = widget
        .downcast_ref::<gtk::Picture>()
        .and_then(|p| p.paintable())
        .and_downcast::<gtk::gdk::Texture>()
        .expect("a still texture, not an animation");
    assert_eq!((texture.width(), texture.height()), (2, 1));
    let mut shown = [0u8; 8];
    texture.download(&mut shown, 8);
    // `download` answers in the host's ARGB32 words.
    let words: Vec<u32> = shown
        .chunks_exact(4)
        .map(|p| u32::from_ne_bytes([p[0], p[1], p[2], p[3]]))
        .collect();
    assert_eq!(words, [0xFFFF_0000, 0xFF00_00FF]);
}

#[gtktest::test]
fn a_truncated_bmp_shows_the_broken_marker() {
    let dir = tempfile::tempdir().unwrap();
    let whole = red_blue_bmp();
    std::fs::write(dir.path().join("cut.bmp"), &whole[..whole.len() - 4]).unwrap();
    let products = build_render_products("![](cut.bmp)", Some(dir.path()), 1.0, false);
    assert!(products.install.widgets.image_bounded.is_empty());
    let [(_, widget)] = &products.anchored[..] else {
        panic!("one placeholder is anchored");
    };
    assert!(widget.downcast_ref::<gtk::Image>().is_some());
}
