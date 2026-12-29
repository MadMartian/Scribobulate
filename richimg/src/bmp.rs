//! BMP codec (`image` 0.25.10's `codecs::bmp`), still images only.
//!
//! What the pinned decoder leaves to this module:
//!
//! - It bounds width and a *positive* height at 65 535, but not a negative
//!   (top-down) height. The pixel cap is `crate::check_pixel_cap`, run on the
//!   header before `next_frame` allocates.
//! - It reports an alpha channel wherever the header declares an alpha mask, and
//!   many writers declare one and leave every byte zero. Browsers show such a
//!   file opaque, and so does [`opaque_if_fully_transparent`].
//!
//! It pads every palette to 256 entries (an index past the file's palette is
//! black) and returns an error, never a partial image, for a truncated file.
//! JPEG-, PNG- and CMYK-compressed BMPs, the 16- and 64-byte OS/2 2.x headers
//! and, in its own words, a zero width or height are [`Error::Unsupported`].

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use image::codecs::bmp::BmpDecoder;
use image::{ColorType, ImageDecoder, ImageError};

use crate::codec::Codec;
use crate::error::Error;
use crate::limits::Limits;
use crate::types::{Frame, Info, LoopCount};

const RGB_CHANNELS: usize = 3;
const RGBA_CHANNELS: usize = 4;
const OPAQUE_ALPHA: u8 = 255;

pub(crate) struct BmpCodec {
    bytes: Arc<[u8]>,
    info: Info,
    limits: Limits,
}

/// Reads the headers and at most a 256-entry palette; allocates no pixels.
pub(crate) fn probe(bytes: &[u8]) -> Result<Info, Error> {
    let (width, height) = header(bytes)?.dimensions();
    Ok(Info {
        width,
        height,
        animated: false,
        frame_count: Some(1),
        loop_count: LoopCount::Finite(1),
    })
}

pub(crate) fn open(bytes: Arc<[u8]>, limits: &Limits) -> Result<Box<dyn Codec>, Error> {
    let info = probe(&bytes)?;
    Ok(Box::new(BmpCodec {
        bytes,
        info,
        limits: *limits,
    }))
}

fn header(bytes: &[u8]) -> Result<BmpDecoder<Cursor<&[u8]>>, Error> {
    BmpDecoder::new(Cursor::new(bytes)).map_err(map_error)
}

fn map_error(err: ImageError) -> Error {
    match err {
        ImageError::Unsupported(_) => Error::Unsupported,
        ImageError::Limits(_) => Error::TooLarge,
        _ => Error::Malformed,
    }
}

/// Decode into one RGBA8 buffer. An RGB source is read into the front of it and
/// widened in place, so the peak is the frame itself, not the frame and a copy.
fn decode_rgba(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let decoder = header(bytes)?;
    let (width, height) = decoder.dimensions();
    let channels = match decoder.color_type() {
        ColorType::Rgb8 => RGB_CHANNELS,
        ColorType::Rgba8 => RGBA_CHANNELS,
        _ => return Err(Error::Unsupported),
    };
    let pixels =
        usize::try_from(u64::from(width) * u64::from(height)).map_err(|_| Error::TooLarge)?;
    let rgba_len = pixels.checked_mul(RGBA_CHANNELS).ok_or(Error::TooLarge)?;
    let mut buf = Vec::new();
    buf.try_reserve_exact(rgba_len)
        .map_err(|_| Error::TooLarge)?;
    buf.resize(rgba_len, 0);
    decoder
        .read_image(&mut buf[..pixels * channels])
        .map_err(map_error)?;
    if channels == RGB_CHANNELS {
        widen_rgb_in_place(&mut buf, pixels);
    } else {
        opaque_if_fully_transparent(&mut buf);
    }
    Ok(buf)
}

/// Spread `pixels` RGB triples at the front of `buf` into RGBA, back to front so
/// no source byte is overwritten before it is read.
fn widen_rgb_in_place(buf: &mut [u8], pixels: usize) {
    for i in (0..pixels).rev() {
        let from = i * RGB_CHANNELS;
        let to = i * RGBA_CHANNELS;
        buf.copy_within(from..from + RGB_CHANNELS, to);
        buf[to + RGB_CHANNELS] = OPAQUE_ALPHA;
    }
}

fn opaque_if_fully_transparent(rgba: &mut [u8]) {
    if rgba
        .chunks_exact(RGBA_CHANNELS)
        .all(|px| px[RGB_CHANNELS] == 0)
    {
        for px in rgba.chunks_exact_mut(RGBA_CHANNELS) {
            px[RGB_CHANNELS] = OPAQUE_ALPHA;
        }
    }
}

impl Codec for BmpCodec {
    fn info(&self) -> &Info {
        &self.info
    }

    fn next_frame(&mut self) -> Result<Frame, Error> {
        Ok(Frame {
            width: self.info.width,
            height: self.info.height,
            rgba: decode_rgba(&self.bytes)?,
            delay: self.limits.effective_delay(Duration::ZERO),
            index: 0,
        })
    }

    fn rewind(&mut self) {}
}
