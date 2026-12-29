//! TDD 2.23l: every ordinary BMP layout decodes to the pixels it declares, and a
//! hostile one is a typed error.

use richimg::{first_frame, probe, sniff, Animation, Error, Format, Frame, Limits, LoopCount};
use std::sync::Arc;

#[path = "support/bmp.rs"]
mod files;

use files::{core, Bmp, RLE4, RLE8, V4_HEADER, V5_HEADER};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const PALETTE: [[u8; 3]; 4] = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]];
const MASKS_565: [u32; 4] = [0xF800, 0x07E0, 0x001F, 0];
const MASKS_8888: [u32; 4] = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000];

fn decode(bytes: &[u8]) -> Frame {
    first_frame(bytes, &Limits::default()).expect("the file decodes")
}

fn pixels(bytes: &[u8]) -> Vec<[u8; 4]> {
    decode(bytes)
        .rgba
        .chunks_exact(4)
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect()
}

fn error(bytes: &[u8]) -> Error {
    first_frame(bytes, &Limits::default()).expect_err("the file is refused")
}

fn le16(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn le32(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// 24-bit, bottom-up, two rows of three pixels each padded to 12 bytes:
/// red green blue above white black red.
fn rgb24() -> Vec<u8> {
    let bottom = [255, 255, 255, 0, 0, 0, 0, 0, 255, 0, 0, 0];
    let top = [0, 0, 255, 0, 255, 0, 255, 0, 0, 0, 0, 0];
    Bmp::new(3, 2, 24, [bottom, top].concat()).bytes()
}

#[test]
fn a_bmp_is_one_still_frame() {
    let bytes = rgb24();
    assert_eq!(sniff(&bytes), Some(Format::Bmp));
    let info = probe(&bytes, &Limits::default()).expect("the header reads");
    assert_eq!((info.width, info.height), (3, 2));
    assert!(!info.animated);
    assert_eq!(info.frame_count, Some(1));
    assert_eq!(info.loop_count, LoopCount::Finite(1));
    let mut animation =
        Animation::new(Arc::from(bytes.as_slice()), &Limits::default()).expect("opens");
    let first = animation.next_frame().expect("decodes");
    animation.rewind();
    assert_eq!(animation.next_frame().expect("decodes again"), first);
}

#[test]
fn a_24_bit_file_reads_bottom_up_past_the_row_padding() {
    assert_eq!(pixels(&rgb24()), [RED, GREEN, BLUE, WHITE, BLACK, RED]);
}

#[test]
fn a_negative_height_reads_top_down() {
    let data = vec![0, 0, 255, 0, 0, 255, 0, 0];
    let one_wide = Bmp::new(1, -2, 24, data).bytes();
    assert_eq!(pixels(&one_wide), [RED, GREEN]);
    let data32 = le32(&[0x00FF_0000, 0x0000_00FF]);
    assert_eq!(pixels(&Bmp::new(1, -2, 32, data32).bytes()), [RED, BLUE]);
}

#[test]
fn a_1_bit_file_reads_its_palette() {
    // Ten pixels: 0101010101, two bytes, padded to four.
    let file = Bmp::new(10, 1, 1, vec![0b0101_0101, 0b0100_0000, 0, 0])
        .palette(&PALETTE[..2])
        .bytes();
    let expected: Vec<_> = (0..10).map(|i| [RED, GREEN][i % 2]).collect();
    assert_eq!(pixels(&file), expected);
}

#[test]
fn a_4_bit_file_reads_its_palette() {
    let file = Bmp::new(3, 1, 4, vec![0x01, 0x20, 0, 0])
        .palette(&PALETTE)
        .bytes();
    assert_eq!(pixels(&file), [RED, GREEN, BLUE]);
}

#[test]
fn an_8_bit_file_reads_its_palette_and_an_index_past_it_is_black() {
    let file = Bmp::new(4, 1, 8, vec![3, 2, 4, 255])
        .palette(&PALETTE)
        .bytes();
    assert_eq!(pixels(&file), [WHITE, BLUE, BLACK, BLACK]);
}

#[test]
fn a_16_bit_file_without_masks_is_555() {
    let file = Bmp::new(
        3,
        1,
        16,
        [le16(&[0x7C00, 0x03E0, 0x001F]), vec![0; 2]].concat(),
    )
    .bytes();
    assert_eq!(pixels(&file), [RED, GREEN, BLUE]);
}

#[test]
fn a_16_bit_file_reads_its_masks() {
    let data = [le16(&[0xF800, 0x07E0, 0x001F]), vec![0; 2]].concat();
    let file = Bmp::new(3, 1, 16, data).masks(MASKS_565).bytes();
    assert_eq!(pixels(&file), [RED, GREEN, BLUE]);
    // An order no shortcut in the decoder recognises.
    let swapped = le16(&[0x001F, 0xF800]);
    let file = Bmp::new(2, 1, 16, swapped)
        .masks([0x001F, 0x07E0, 0xF800, 0])
        .bytes();
    assert_eq!(pixels(&file), [RED, BLUE]);
}

#[test]
fn a_32_bit_file_without_masks_is_opaque_whatever_its_fourth_byte_says() {
    let file = Bmp::new(2, 1, 32, le32(&[0x00FF_0000, 0x7F00_FF00])).bytes();
    assert_eq!(pixels(&file), [RED, GREEN]);
}

#[test]
fn a_32_bit_file_reads_its_masks() {
    let file = Bmp::new(2, 1, 32, le32(&[0x0000_00FF, 0x00FF_0000]))
        .masks([0x0000_00FF, 0x0000_FF00, 0x00FF_0000, 0])
        .bytes();
    assert_eq!(pixels(&file), [RED, BLUE]);
}

#[test]
fn v4_and_v5_headers_keep_the_alpha_they_declare() {
    for header in [V4_HEADER, V5_HEADER] {
        let file = Bmp::new(2, 1, 32, le32(&[0x80FF_0000, 0x0000_FF00]))
            .masks(MASKS_8888)
            .header_size(header)
            .bytes();
        assert_eq!(
            pixels(&file),
            [[255, 0, 0, 128], [0, 255, 0, 0]],
            "{header}"
        );
    }
}

#[test]
fn an_alpha_channel_that_is_zero_everywhere_shows_opaque() {
    for header in [V4_HEADER, V5_HEADER] {
        let file = Bmp::new(2, 1, 32, le32(&[0x00FF_0000, 0x0000_FF00]))
            .masks(MASKS_8888)
            .header_size(header)
            .bytes();
        assert_eq!(pixels(&file), [RED, GREEN], "{header}");
    }
    // 1555, the 16-bit layout with an alpha bit.
    let file = Bmp::new(2, 1, 16, le16(&[0x7C00, 0x001F]))
        .masks([0x7C00, 0x03E0, 0x001F, 0x8000])
        .header_size(V4_HEADER)
        .bytes();
    assert_eq!(pixels(&file), [RED, BLUE]);
}

#[test]
fn an_os2_core_header_file_reads() {
    let true_colour = core(1, 2, 24, &[], &[0, 0, 255, 0, 0, 255, 0, 0]);
    assert_eq!(pixels(&true_colour), [GREEN, RED]);
    let indexed = core(2, 1, 8, &PALETTE, &[2, 1, 0, 0]);
    assert_eq!(pixels(&indexed), [BLUE, GREEN]);
}

#[test]
fn an_rle8_file_reads_runs_literals_and_skips() {
    let data = vec![
        3, 0, // bottom row: three reds
        1, 1, // and a green
        0, 0, // end of row
        0, 3, 1, 2, 3, 0, // literal green blue white, padded
        0, 2, 0, 0, // delta of nothing
        1, 0, // red
        0, 1, // end of file
    ];
    let file = Bmp::new(4, 2, 8, data)
        .palette(&PALETTE)
        .compression(RLE8)
        .bytes();
    assert_eq!(
        pixels(&file),
        [GREEN, BLUE, WHITE, RED, RED, RED, RED, GREEN]
    );
}

#[test]
fn an_rle4_file_reads_runs_and_literals() {
    let data = vec![
        4, 0x01, // red green red green
        0, 0, // end of row
        0, 4, 0x23, 0x10, // literal blue white green red
        0, 1,
    ];
    let file = Bmp::new(4, 2, 4, data)
        .palette(&PALETTE)
        .compression(RLE4)
        .bytes();
    assert_eq!(
        pixels(&file),
        [BLUE, WHITE, GREEN, RED, RED, GREEN, RED, GREEN]
    );
}

#[test]
fn every_truncation_is_an_error() {
    let rle = Bmp::new(4, 1, 8, vec![4, 0, 0, 1])
        .palette(&PALETTE)
        .compression(RLE8)
        .bytes();
    let bitfields = Bmp::new(2, 1, 32, le32(&[0, 0]))
        .masks(MASKS_8888)
        .header_size(V5_HEADER)
        .bytes();
    for whole in [rgb24(), rle, bitfields, core(1, 1, 24, &[], &[0; 4])] {
        decode(&whole);
        for len in 2..whole.len() {
            assert_eq!(error(&whole[..len]), Error::Malformed, "cut to {len}");
        }
    }
}

#[test]
fn a_zero_size_is_refused() {
    for (w, h) in [(0, 1), (1, 0), (0, 0)] {
        let file = Bmp::new(w, h, 24, vec![0; 4]).bytes();
        assert_eq!(error(&file), Error::Unsupported, "{w}x{h}");
    }
    assert_eq!(error(&core(0, 1, 24, &[], &[])), Error::Unsupported);
}

/// A positive size past 65 535 is the decoder's own refusal; a top-down height
/// is not bounded by it, so the pixel cap is what refuses that one.
#[test]
fn absurd_dimensions_are_refused() {
    for (w, h) in [(i32::MAX, 1), (1, i32::MAX), (-1, 1), (1, i32::MIN)] {
        let file = Bmp::new(w, h, 24, vec![0; 4]).bytes();
        assert_eq!(error(&file), Error::Malformed, "{w}x{h}");
    }
    for (w, h) in [(65_535, -65_535), (1, i32::MIN + 1), (65_535, 65_535)] {
        let file = Bmp::new(w, h, 24, vec![0; 4]).bytes();
        assert_eq!(error(&file), Error::TooLarge, "{w}x{h}");
    }
}

#[test]
fn offsets_past_the_end_or_into_the_header_never_panic() {
    let whole = rgb24();
    let with_offset = |offset: u32| {
        let mut file = whole.clone();
        file[10..14].copy_from_slice(&offset.to_le_bytes());
        file
    };
    for offset in [whole.len() as u32, 1 << 30, u32::MAX] {
        assert_eq!(error(&with_offset(offset)), Error::Malformed, "{offset}");
    }
    // Pixels overlapping the headers are read as whatever bytes are there.
    for offset in [0, 2, 14] {
        assert_eq!(decode(&with_offset(offset)).rgba.len(), 24, "{offset}");
    }
}

#[test]
fn bad_palettes_and_rle_streams_are_errors() {
    let mut oversized = Bmp::new(1, 1, 4, vec![0; 4]).palette(&PALETTE);
    oversized.colors_used = u32::MAX;
    assert_eq!(error(&oversized.bytes()), Error::Malformed);
    for data in [
        vec![0, 2, 0, 200, 0, 1],                 // a skip past the last row
        vec![0, 2, 200, 0, 0, 1],                 // a skip past the end of the row
        vec![0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], // a literal longer than the row
    ] {
        let file = Bmp::new(2, 2, 8, data.clone())
            .palette(&PALETTE)
            .compression(RLE8)
            .bytes();
        assert_eq!(error(&file), Error::Malformed, "{data:?}");
    }
}

#[test]
fn an_unimplemented_variant_is_unsupported() {
    for compression in [4, 5] {
        let file = Bmp::new(1, 1, 24, vec![0; 4])
            .compression(compression)
            .bytes();
        assert_eq!(error(&file), Error::Unsupported);
    }
    let os2_v2 = Bmp::new(1, 1, 24, vec![0; 4]).header_size(64).bytes();
    assert_eq!(error(&os2_v2), Error::Unsupported);
}

/// Every single-byte change to a file of each layout ends in a frame or a typed
/// error, never a panic the guard had to catch.
#[test]
fn no_single_byte_change_panics_the_decoder() {
    let limits = Limits {
        max_pixels: 1 << 16,
        ..Limits::default()
    };
    let seeds = [
        rgb24(),
        Bmp::new(8, 2, 1, vec![0xAA, 0, 0, 0, 0x55, 0, 0, 0])
            .palette(&PALETTE[..2])
            .bytes(),
        Bmp::new(
            4,
            2,
            4,
            vec![4, 1, 0, 0, 0, 2, 1, 1, 0, 3, 0x12, 0x30, 0, 1],
        )
        .palette(&PALETTE)
        .compression(RLE4)
        .bytes(),
        Bmp::new(4, 2, 8, vec![4, 1, 0, 0, 0, 3, 1, 2, 3, 0, 0, 1])
            .palette(&PALETTE)
            .compression(RLE8)
            .bytes(),
        Bmp::new(2, 1, 16, le16(&[1, 2]))
            .masks(MASKS_565)
            .header_size(V4_HEADER)
            .bytes(),
        Bmp::new(2, 1, 32, le32(&[1, 2]))
            .masks(MASKS_8888)
            .header_size(V5_HEADER)
            .bytes(),
        core(2, 1, 4, &PALETTE, &[0x12, 0, 0, 0]),
    ];
    for seed in seeds {
        for at in 2..seed.len() {
            for value in [0, 1, 2, 3, 4, 8, 16, 32, 0x7F, 0x80, 0xFF] {
                let mut file = seed.clone();
                file[at] = value;
                let outcome = first_frame(&file, &limits);
                assert_ne!(
                    outcome.err(),
                    Some(Error::DecoderPanicked),
                    "byte {at} = {value}"
                );
            }
        }
    }
}

/// Files a writer other than this test's builder made
/// (`fixtures/bmp/README` says which).
#[test]
fn pictures_saved_by_dotnet_show_their_corner_colours() {
    for (name, corners) in [
        ("dotnet-1bit", [BLACK, BLACK, BLACK, WHITE]),
        ("dotnet-8bit", [RED, GREEN, BLUE, WHITE]),
        ("dotnet-24bit", [RED, GREEN, BLUE, WHITE]),
        ("dotnet-32bit", [RED, GREEN, BLUE, WHITE]),
    ] {
        let path = format!(
            "{}/tests/fixtures/bmp/{name}.bmp",
            env!("CARGO_MANIFEST_DIR")
        );
        let frame = decode(&std::fs::read(path).expect("the fixture is committed"));
        assert_eq!((frame.width, frame.height), (13, 7), "{name}");
        let at = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * 13 + x) * 4;
            frame.rgba[i..i + 4].try_into().expect("four bytes")
        };
        // Top left, top right, bottom left, bottom right.
        assert_eq!(
            [at(0, 0), at(12, 0), at(0, 6), at(12, 6)],
            corners,
            "{name}"
        );
    }
}
