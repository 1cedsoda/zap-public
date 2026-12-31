//! PNG and JPEG files as brightness, what is transparent on white, upright as the camera held it.

use std::io::Cursor;

use zap_geom::drawing::{DrawingError, Format};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use super::{MAX_PIXELS, Picture};

const WHITE: u8 = 255;

pub(super) fn format(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(b"\x89PNG") {
        Some(Format::Png)
    } else if bytes.starts_with(b"\xff\xd8") {
        Some(Format::Jpeg)
    } else {
        None
    }
}

/// With `invert` dark and bright change places, before white is laid under what is transparent.
pub(super) fn picture(bytes: &[u8], format: Format, invert: bool) -> Result<Picture, DrawingError> {
    let turned = |grey: u8| if invert { WHITE - grey } else { grey };
    match format {
        Format::Jpeg => jpeg(bytes, turned),
        _ => png(bytes, turned),
    }
}

fn unreadable(error: &dyn core::fmt::Display) -> DrawingError {
    DrawingError::unreadable(format!("the picture cannot be read: {error}"))
}

fn counted(width: usize, height: usize) -> Result<usize, DrawingError> {
    let pixels = width.saturating_mul(height);
    if pixels == 0 {
        return Err(unreadable(&"it has no pixels"));
    }
    if pixels > MAX_PIXELS {
        let most = MAX_PIXELS / 1_000_000;
        let what = format!("the picture has more than {most} million pixels; make it smaller");
        return Err(DrawingError::too_large(what));
    }
    Ok(pixels)
}

/// The weights of ITU-R BT.601, those that JPEG has in its files.
fn luma(red: u8, green: u8, blue: u8) -> u8 {
    let sum = 299 * u32::from(red) + 587 * u32::from(green) + 114 * u32::from(blue);
    u8::try_from((sum + 500) / 1000).unwrap_or(WHITE)
}

fn over_white(grey: u8, alpha: u8) -> u8 {
    let (grey, alpha, white) = (u32::from(grey), u32::from(alpha), u32::from(WHITE));
    u8::try_from((grey * alpha + white * (white - alpha) + white / 2) / white).unwrap_or(WHITE)
}

fn png(bytes: &[u8], turned: impl Fn(u8) -> u8) -> Result<Picture, DrawingError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| unreadable(&e))?;
    let (width, height) = reader.info().size();
    let (width, height) = (width as usize, height as usize);
    let pixels = counted(width, height)?;
    let size = reader.output_buffer_size().unwrap_or(usize::MAX);
    if size > pixels * 4 {
        return Err(unreadable(&"its rows are too long"));
    }
    let mut data = vec![0; size];
    let info = reader.next_frame(&mut data).map_err(|e| unreadable(&e))?;
    let grey: Vec<u8> = match info.color_type {
        png::ColorType::Grayscale => data.iter().map(|g| turned(*g)).collect(),
        png::ColorType::GrayscaleAlpha => {
            let pixels = data.as_chunks().0.iter();
            pixels.map(|&[g, a]| over_white(turned(g), a)).collect()
        }
        png::ColorType::Rgb => {
            let pixels = data.as_chunks().0.iter();
            pixels.map(|&[r, g, b]| turned(luma(r, g, b))).collect()
        }
        png::ColorType::Rgba => {
            let pixels = data.as_chunks().0.iter();
            pixels
                .map(|&[r, g, b, a]| over_white(turned(luma(r, g, b)), a))
                .collect()
        }
        png::ColorType::Indexed => return Err(unreadable(&"its palette is missing")),
    };
    // An animation may begin with a smaller frame.
    if grey.len() != pixels {
        return Err(unreadable(&"its first frame does not fill it"));
    }
    Ok(Picture { width, height, grey })
}

fn jpeg(bytes: &[u8], turned: impl Fn(u8) -> u8) -> Result<Picture, DrawingError> {
    // The code for AVX2 and NEON need not round as the plain one does.
    let options = DecoderOptions::default().set_use_unsafe(false);
    let mut headers = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    headers.decode_headers().map_err(|e| unreadable(&e))?;
    let (width, height) = headers.dimensions().unwrap_or_default();
    let pixels = counted(width, height)?;
    let is_luma = matches!(
        headers.input_colorspace(),
        Some(ColorSpace::Luma | ColorSpace::YCbCr)
    );
    let turn = headers.exif().and_then(|exif| orientation(exif)).unwrap_or(1);

    let space = if is_luma {
        ColorSpace::Luma
    } else {
        ColorSpace::RGB
    };
    let options = options.jpeg_set_out_colorspace(space);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let data = decoder.decode().map_err(|e| unreadable(&e))?;
    let grey: Vec<u8> = if is_luma {
        data.iter().map(|g| turned(*g)).collect()
    } else {
        let pixels = data.as_chunks().0.iter();
        pixels.map(|&[r, g, b]| turned(luma(r, g, b))).collect()
    };
    if grey.len() != pixels {
        return Err(unreadable(&"it has another size than it says"));
    }
    Ok(upright(Picture { width, height, grey }, turn))
}

/// The orientation in EXIF data, 1 to 8.
fn orientation(exif: &[u8]) -> Option<u16> {
    const ORIENTATION: u16 = 0x0112;
    let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let little = exif.starts_with(b"II");
    let short = |at: usize| -> Option<u16> {
        let two = *exif.get(at..)?.first_chunk::<2>()?;
        Some(if little {
            u16::from_le_bytes(two)
        } else {
            u16::from_be_bytes(two)
        })
    };
    let (low, high) = if little { (4, 6) } else { (6, 4) };
    let entries = usize::from(short(high)?) << 16 | usize::from(short(low)?);
    let count = usize::from(short(entries)?);
    let mut each = (0..count).map(|i| entries + 2 + 12 * i);
    let found = each.find(|at| short(*at) == Some(ORIENTATION))?;
    short(found + 8)
}

/// Turns a picture as its EXIF `orientation` says: which sides its first row and first column are of the one to see.
fn upright(picture: Picture, orientation: u16) -> Picture {
    let (w, h) = (picture.width, picture.height);
    let (width, height) = if matches!(orientation, 5..=8) {
        (h, w)
    } else {
        (w, h)
    };
    let from = |x: usize, y: usize| match orientation {
        2 => (w - 1 - x, y),
        3 => (w - 1 - x, h - 1 - y),
        4 => (x, h - 1 - y),
        5 => (y, x),
        6 => (y, h - 1 - x),
        7 => (w - 1 - y, h - 1 - x),
        8 => (w - 1 - y, x),
        _ => (x, y),
    };
    if !matches!(orientation, 2..=8) {
        return picture;
    }
    let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let grey = places.map(|(x, y)| {
        let (x, y) = from(x, y);
        picture.grey[y * w + x]
    });
    Picture {
        width,
        height,
        grey: grey.collect(),
    }
}
