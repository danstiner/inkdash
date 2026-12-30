//! A picture made ready for the device: scaled to fit, dithered to the panel's 16 greys, packed
//! at 4 bits a pixel and compressed.

use std::io::Cursor;

use image::imageops::{self, FilterType};
use protocol::PICTURE_PIXELS_MAX;

/// The most bytes decoding may allocate: a picture of some 20 million pixels in colour. A
/// larger one is refused.
const DECODE_MAX: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub width: u16,
    pub height: u16,
    /// As [`protocol::Picture::pixels`].
    pub pixels: Vec<u8>,
}

/// How a picture takes its room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// As large as fits, with its shape kept.
    Whole,
    /// As wide as the room, whose width is a multiple of 4, and the foot of one too tall for
    /// it cut off.
    Width,
}

/// The largest size of a `width` by `height` shape inside `room`, down to multiples of 4 as
/// the panel's columns are.
fn fitted((width, height): (u32, u32), room: (u16, u16)) -> (u32, u32) {
    let (w, h) = (u64::from(width.max(1)), u64::from(height.max(1)));
    let (room_w, room_h) = (u64::from(room.0), u64::from(room.1));
    let (w, h) = if w * room_h > h * room_w {
        (room_w, h * room_w / w)
    } else {
        (w * room_h / h, room_h)
    };
    ((w as u32 / 4 * 4).max(4), (h as u32 / 4 * 4).max(4))
}

/// Makes a JPEG, PNG or WebP picture ready for `room`. Transparency is paper.
pub fn prepare(encoded: &[u8], room: (u16, u16), fit: Fit) -> Result<Prepared, String> {
    let failed = |e: image::ImageError| e.to_string();
    let mut reader = image::ImageReader::new(Cursor::new(encoded))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(DECODE_MAX);
    reader.limits(limits);
    let decoded = reader.decode().map_err(failed)?;
    let grey = if decoded.color().has_alpha() {
        let rgba = decoded.into_rgba8();
        image::GrayImage::from_fn(rgba.width(), rgba.height(), |x, y| {
            let [r, g, b, a] = rgba.get_pixel(x, y).0.map(u32::from);
            let over_paper = |c: u32| (c * a + 255 * (255 - a)) / 255;
            let grey = (77 * over_paper(r) + 150 * over_paper(g) + 29 * over_paper(b)) / 256;
            image::Luma([grey as u8])
        })
    } else {
        decoded.into_luma8()
    };
    let mut grey = grey;
    let (width, height) = match fit {
        Fit::Whole => fitted(grey.dimensions(), room),
        Fit::Width => {
            let (w, h) = (u64::from(grey.width().max(1)), u64::from(grey.height()));
            let (room_w, room_h) = (u64::from(room.0), u64::from(room.1));
            let height = ((h * room_w / w).min(room_h) / 4 * 4).max(4);
            // The rows of the source that scale to that height.
            let rows = (height * w).div_ceil(room_w).clamp(1, h.max(1)) as u32;
            grey = imageops::crop_imm(&grey, 0, 0, grey.width(), rows).to_image();
            (u32::from(room.0), height as u32)
        }
    };
    let scaled = imageops::resize(&grey, width, height, FilterType::Lanczos3);
    let pixels = miniz_oxide::deflate::compress_to_vec_zlib(&packed(&scaled, width as usize), 9);
    if pixels.len() > PICTURE_PIXELS_MAX {
        return Err(format!(
            "{} bytes made ready: too many to send",
            pixels.len()
        ));
    }
    Ok(Prepared {
        width: width as u16,
        height: height as u16,
        pixels,
    })
}

/// The grey rows as levels 0 (black) to 15 (white), two to a byte with the first in the high
/// half, each pixel's rounding error passed on to its neighbours (Floyd-Steinberg) so that an
/// area keeps its tone. `width` is even.
fn packed(grey: &[u8], width: usize) -> Vec<u8> {
    // A level is 17 greys. Errors are kept in sixteenths of a grey, a pixel to each side of
    // the row.
    let mut packed = Vec::with_capacity(grey.len() / 2);
    let mut below = vec![0i32; width + 2];
    for row in grey.chunks_exact(width) {
        let mut here = std::mem::replace(&mut below, vec![0; width + 2]);
        for x in 0..width {
            let want = i32::from(row[x]) * 16 + here[x + 1];
            let level = ((want + 8 * 17) / (16 * 17)).clamp(0, 15);
            let error = want - level * 17 * 16;
            here[x + 2] += error * 7 / 16;
            below[x] += error * 3 / 16;
            below[x + 1] += error * 5 / 16;
            below[x + 2] += error / 16;
            match x % 2 {
                0 => packed.push((level as u8) << 4),
                _ => *packed.last_mut().expect("an even pixel came first") |= level as u8,
            }
        }
    }
    packed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_fitted_and_its_tone_survives_the_dither() {
        // Dark at the top to light at the foot, 300 x 600, as a PNG.
        let source =
            image::GrayImage::from_fn(300, 600, |_, y| image::Luma([(y * 255 / 599) as u8]));
        let mut png = Vec::new();
        source
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let made = prepare(&png, (504, 756), Fit::Whole).unwrap();
        assert_eq!((made.width, made.height), (376, 756));
        let rows = miniz_oxide::inflate::decompress_to_vec_zlib(&made.pixels).unwrap();
        assert_eq!(rows.len(), 376 / 2 * 756);
        let tone = |row: usize| -> u32 {
            let bytes = &rows[row * 188..][..188];
            bytes
                .iter()
                .map(|b| u32::from(b >> 4) + u32::from(b & 15))
                .sum::<u32>()
                * 17
                / 376
        };
        // A row's mean is its grey, within a level; one level alone would be 17 off or more.
        for (row, grey) in [(0, 0), (189, 64), (378, 128), (567, 191), (755, 255)] {
            assert!(
                tone(row).abs_diff(grey) <= 6,
                "row {row}: {} for {grey}",
                tone(row)
            );
        }
        assert!(prepare(b"not a picture", (504, 756), Fit::Whole).is_err());
    }
}
