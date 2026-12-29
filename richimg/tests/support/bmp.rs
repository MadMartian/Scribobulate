//! BMP files built in code. Included with `#[path = "support/bmp.rs"] mod files;`.
#![allow(dead_code)] // each test file uses a different subset of these helpers

pub const FILE_HEADER: usize = 14;
pub const INFO_HEADER: u32 = 40;
pub const V4_HEADER: u32 = 108;
pub const V5_HEADER: u32 = 124;

pub const RGB: u32 = 0;
pub const RLE8: u32 = 1;
pub const RLE4: u32 = 2;
pub const BITFIELDS: u32 = 3;

/// A BMP with a Windows-style (`BITMAPINFOHEADER` or later) header.
#[derive(Clone)]
pub struct Bmp {
    pub header_size: u32,
    pub width: i32,
    pub height: i32,
    pub bits: u16,
    pub compression: u32,
    /// Red, green, blue, alpha. Written for [`BITFIELDS`] and for V4/V5 headers.
    pub masks: [u32; 4],
    pub colors_used: u32,
    /// Palette entries as RGB.
    pub palette: Vec<[u8; 3]>,
    /// The pixel array exactly as the file holds it: rows padded to four bytes,
    /// bottom row first unless `height` is negative.
    pub data: Vec<u8>,
}

impl Bmp {
    pub fn new(width: i32, height: i32, bits: u16, data: Vec<u8>) -> Self {
        Bmp {
            header_size: INFO_HEADER,
            width,
            height,
            bits,
            compression: RGB,
            masks: [0; 4],
            colors_used: 0,
            palette: Vec::new(),
            data,
        }
    }

    pub fn palette(mut self, palette: &[[u8; 3]]) -> Self {
        self.colors_used = palette.len() as u32;
        self.palette = palette.to_vec();
        self
    }

    pub fn compression(mut self, compression: u32) -> Self {
        self.compression = compression;
        self
    }

    pub fn masks(mut self, masks: [u32; 4]) -> Self {
        self.compression = BITFIELDS;
        self.masks = masks;
        self
    }

    pub fn header_size(mut self, header_size: u32) -> Self {
        self.header_size = header_size;
        self
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut dib = Vec::new();
        dib.extend(self.header_size.to_le_bytes());
        dib.extend(self.width.to_le_bytes());
        dib.extend(self.height.to_le_bytes());
        dib.extend(1u16.to_le_bytes());
        dib.extend(self.bits.to_le_bytes());
        dib.extend(self.compression.to_le_bytes());
        dib.extend((self.data.len() as u32).to_le_bytes());
        dib.extend([0u8; 8]); // resolution
        dib.extend(self.colors_used.to_le_bytes());
        dib.extend([0u8; 4]); // important colours
        if self.header_size >= V4_HEADER {
            for mask in self.masks {
                dib.extend(mask.to_le_bytes());
            }
            dib.resize(self.header_size as usize, 0);
        } else if self.compression == BITFIELDS {
            // After a 40-byte header come three masks and no alpha mask.
            for mask in &self.masks[..3] {
                dib.extend(mask.to_le_bytes());
            }
        }
        for [r, g, b] in &self.palette {
            dib.extend([*b, *g, *r, 0]);
        }
        with_file_header(dib, &self.data)
    }
}

/// An OS/2 1.x (`BITMAPCOREHEADER`) file: 16-bit sizes and three-byte palette
/// entries.
pub fn core(width: u16, height: u16, bits: u16, palette: &[[u8; 3]], data: &[u8]) -> Vec<u8> {
    let mut dib = Vec::new();
    dib.extend(12u32.to_le_bytes());
    for field in [width, height, 1, bits] {
        dib.extend(field.to_le_bytes());
    }
    if !palette.is_empty() {
        for index in 0..1usize << bits {
            let [r, g, b] = palette.get(index).copied().unwrap_or_default();
            dib.extend([b, g, r]);
        }
    }
    with_file_header(dib, data)
}

fn with_file_header(dib: Vec<u8>, data: &[u8]) -> Vec<u8> {
    let offset = FILE_HEADER + dib.len();
    let mut file = b"BM".to_vec();
    file.extend(((offset + data.len()) as u32).to_le_bytes());
    file.extend([0u8; 4]);
    file.extend((offset as u32).to_le_bytes());
    file.extend(dib);
    file.extend(data);
    file
}
