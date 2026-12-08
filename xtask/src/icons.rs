//! The app's icons (plan unit M12-01): every size, the Windows `.ico` and
//! the macOS `.icns`, made from one source image.
//!
//! `cargo xtask icons` writes them beside the source; `icons --check`
//! fails if any differs from what the source makes. Nothing here depends
//! on the platform or on floating point: an image is scaled by averaging,
//! in whole numbers, the source pixels each new pixel covers, so the files
//! are the same bytes wherever they are made.

use std::io::Cursor;
use std::path::PathBuf;

/// Where the icons live, relative to the workspace root.
pub const DIR: &str = "apps/desktop/src-tauri/icons";

/// The one image every icon is made from: 1024 × 1024, RGBA.
pub const SOURCE: &str = "source.png";

/// The PNG files Tauri's bundle configuration names, with their sizes.
pub const PNGS: &[(&str, u32)] = &[
    ("32x32.png", 32),
    ("128x128.png", 128),
    ("128x128@2x.png", 256),
    ("icon.png", 512),
];

pub const ICO: &str = "icon.ico";
pub const ICNS: &str = "icon.icns";

/// The sizes in the `.ico`, in the file's order. 32 comes first: it is the
/// one Windows shows where it does not choose by size.
pub const ICO_SIZES: &[u32] = &[32, 16, 24, 48, 64, 256];

/// The images in the `.icns`: each type code with its size in pixels. All
/// are types that hold a PNG.
pub const ICNS_TYPES: &[(&[u8; 4], u32)] = &[
    (b"ic07", 128),
    (b"ic08", 256),
    (b"ic09", 512),
    (b"ic10", 1024),
    (b"ic11", 32),
    (b"ic12", 64),
    (b"ic13", 256),
    (b"ic14", 512),
];

/// A square image: four bytes a pixel, red, green, blue, alpha, not
/// premultiplied, rows from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub size: u32,
    pub pixels: Vec<u8>,
}

/// Reads a square 8-bit RGBA PNG.
pub fn decode(bytes: &[u8]) -> Result<Image, String> {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let mut reader = decoder.read_info().map_err(|e| format!("not a PNG: {e}"))?;
    let (width, height) = {
        let info = reader.info();
        if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
            return Err(format!(
                "the image must be 8-bit RGBA, not {:?} at {:?}",
                info.color_type, info.bit_depth
            ));
        }
        (info.width, info.height)
    };
    if width != height {
        return Err(format!("the image must be square, not {width} × {height}"));
    }
    let mut pixels = vec![0; width as usize * height as usize * 4];
    reader
        .next_frame(&mut pixels)
        .map_err(|e| format!("the PNG could not be read: {e}"))?;
    Ok(Image {
        size: width,
        pixels,
    })
}

/// Writes an image as an 8-bit RGBA PNG.
pub fn encode(image: &Image) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, image.size, image.size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .expect("writing to a Vec cannot fail");
        writer
            .write_image_data(&image.pixels)
            .expect("the pixels are the size the header says");
    }
    bytes
}

/// For each of `to` new pixels along one side, the source pixels it covers
/// and how much of each, in units where a source pixel is `to` wide and a
/// new one `from`: each new pixel's weights add up to `from`.
fn spans(from: u32, to: u32) -> Vec<Vec<(usize, u64)>> {
    let (from, to) = (u64::from(from), u64::from(to));
    (0..to)
        .map(|i| {
            let (start, end) = (i * from, (i + 1) * from);
            (start / to..=(end - 1) / to)
                .map(|k| {
                    let covered = end.min((k + 1) * to) - start.max(k * to);
                    (k as usize, covered)
                })
                .collect()
        })
        .collect()
}

/// `image` at `size` pixels a side: each new pixel is the average of the
/// source pixels it covers, weighted by how much of each it covers and by
/// their alpha, so a transparent pixel lends no colour to an edge. Whole
/// numbers throughout, rounded to nearest.
pub fn resize(image: &Image, size: u32) -> Image {
    if size == image.size {
        return image.clone();
    }
    let side = image.size as usize;
    let spans = spans(image.size, size);
    let whole = u64::from(image.size) * u64::from(image.size);
    let mut pixels = Vec::with_capacity(size as usize * size as usize * 4);
    for rows in &spans {
        for columns in &spans {
            let mut colour = [0u64; 3];
            let mut alpha = 0u64;
            for &(y, across) in rows {
                for &(x, down) in columns {
                    let at = (y * side + x) * 4;
                    let weight = across * down * u64::from(image.pixels[at + 3]);
                    for (sum, value) in colour.iter_mut().zip(&image.pixels[at..at + 3]) {
                        *sum += weight * u64::from(*value);
                    }
                    alpha += weight;
                }
            }
            for sum in colour {
                // Colour is the alpha-weighted mean; with no alpha at all
                // there is no colour to keep.
                pixels.push((sum + alpha / 2).checked_div(alpha).unwrap_or(0) as u8);
            }
            pixels.push(((alpha + whole / 2) / whole) as u8);
        }
    }
    Image { size, pixels }
}

/// One image of an `.ico` as a bitmap: the header, the pixels from the
/// bottom row up as blue, green, red, alpha, then the one-bit mask that
/// marks the fully transparent pixels.
fn ico_bitmap(image: &Image) -> Vec<u8> {
    let size = image.size as usize;
    let mask_row = size.div_ceil(32) * 4;
    let mut out = Vec::with_capacity(40 + size * size * 4 + size * mask_row);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&image.size.to_le_bytes());
    // The height counts the mask too.
    out.extend_from_slice(&(image.size * 2).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((size * size * 4 + size * mask_row) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    for y in (0..size).rev() {
        for x in 0..size {
            let p = &image.pixels[(y * size + x) * 4..][..4];
            out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    for y in (0..size).rev() {
        let mut row = vec![0u8; mask_row];
        for x in 0..size {
            if image.pixels[(y * size + x) * 4 + 3] == 0 {
                row[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend_from_slice(&row);
    }
    out
}

/// The Windows icon: `source` at each of [`ICO_SIZES`]. The 256-pixel
/// image is a PNG, as Windows expects of that size; the smaller ones are
/// bitmaps, which everything that reads an `.ico` understands.
pub fn ico(source: &Image) -> Vec<u8> {
    let images: Vec<(u32, Vec<u8>)> = ICO_SIZES
        .iter()
        .map(|&size| {
            let image = resize(source, size);
            let data = if size >= 256 {
                encode(&image)
            } else {
                ico_bitmap(&image)
            };
            (size, data)
        })
        .collect();
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (size, data) in &images {
        // A side of 256 is written as 0.
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += data.len();
    }
    for (_, data) in &images {
        out.extend_from_slice(data);
    }
    out
}

/// The macOS icon: `source` at each of [`ICNS_TYPES`], every one a PNG.
pub fn icns(source: &Image) -> Vec<u8> {
    let mut body = Vec::new();
    for (code, size) in ICNS_TYPES {
        let data = encode(&resize(source, *size));
        body.extend_from_slice(*code);
        body.extend_from_slice(&((data.len() + 8) as u32).to_be_bytes());
        body.extend_from_slice(&data);
    }
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

/// Every icon file the source image makes: its name and its bytes.
pub fn outputs(source: &[u8]) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    let source = decode(source)?;
    if source.size != 1024 {
        return Err(format!(
            "the source image must be 1024 pixels a side, not {}",
            source.size
        ));
    }
    let mut files: Vec<(&'static str, Vec<u8>)> = PNGS
        .iter()
        .map(|&(name, size)| (name, encode(&resize(&source, size))))
        .collect();
    files.push((ICO, ico(&source)));
    files.push((ICNS, icns(&source)));
    Ok(files)
}

fn dir() -> PathBuf {
    crate::workspace_root().join(DIR)
}

/// The icon files as the source image in the repository makes them.
pub fn from_source() -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    let path = dir().join(SOURCE);
    let source =
        std::fs::read(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    outputs(&source)
}

/// Writes every icon file, or with `check` fails if one is not what the
/// source image makes.
pub fn run(check: bool) -> Result<(), String> {
    let mut stale = Vec::new();
    for (name, bytes) in from_source()? {
        let path = dir().join(name);
        if check {
            if std::fs::read(&path).ok().as_deref() != Some(&bytes[..]) {
                stale.push(name);
            }
        } else {
            std::fs::write(&path, &bytes)
                .map_err(|e| format!("could not write {}: {e}", path.display()))?;
            eprintln!("xtask: wrote {DIR}/{name}");
        }
    }
    if stale.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "not made from {DIR}/{SOURCE}: {}; run `cargo xtask icons`",
            stale.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(size: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Image {
        let mut pixels = Vec::new();
        for y in 0..size {
            for x in 0..size {
                pixels.extend_from_slice(&pixel(x, y));
            }
        }
        Image { size, pixels }
    }

    fn u16_at(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    // Check 1

    #[test]
    fn m12_01_1_every_icon_file_is_what_the_source_image_makes() {
        let made = from_source().unwrap();
        let names: Vec<&str> = made.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            [
                "32x32.png",
                "128x128.png",
                "128x128@2x.png",
                "icon.png",
                "icon.ico",
                "icon.icns"
            ]
        );
        for (name, bytes) in &made {
            let on_disk = std::fs::read(dir().join(name))
                .unwrap_or_else(|e| panic!("{name} is not there: {e}"));
            assert!(
                on_disk == *bytes,
                "{name} is not made from {SOURCE}; run `cargo xtask icons`"
            );
        }
        run(true).unwrap();
        // The source is the size the largest icon needs.
        let source = decode(&std::fs::read(dir().join(SOURCE)).unwrap()).unwrap();
        assert_eq!(source.size, 1024);
    }

    #[test]
    fn m12_01_1_the_pngs_are_the_source_at_their_sizes() {
        let source = decode(&std::fs::read(dir().join(SOURCE)).unwrap()).unwrap();
        for (name, size) in PNGS {
            let read = decode(&std::fs::read(dir().join(name)).unwrap()).unwrap();
            assert_eq!(read.size, *size, "{name}");
            assert_eq!(read, resize(&source, *size), "{name}");
        }
    }

    #[test]
    fn m12_01_1_the_ico_holds_each_size_with_32_first_and_256_as_a_png() {
        let source = decode(&std::fs::read(dir().join(SOURCE)).unwrap()).unwrap();
        let bytes = std::fs::read(dir().join(ICO)).unwrap();
        assert_eq!((u16_at(&bytes, 0), u16_at(&bytes, 2)), (0, 1));
        assert_eq!(usize::from(u16_at(&bytes, 4)), ICO_SIZES.len());
        assert_eq!(ICO_SIZES, [32, 16, 24, 48, 64, 256]);
        let mut end = 6 + 16 * ICO_SIZES.len();
        for (i, &size) in ICO_SIZES.iter().enumerate() {
            let entry = 6 + 16 * i;
            assert_eq!(u32::from(bytes[entry]), size % 256);
            assert_eq!(u32::from(bytes[entry + 1]), size % 256);
            assert_eq!(u16_at(&bytes, entry + 6), 32, "bits a pixel");
            let (length, offset) = (
                u32_at(&bytes, entry + 8) as usize,
                u32_at(&bytes, entry + 12) as usize,
            );
            // The images follow one another with nothing between.
            assert_eq!(offset, end);
            end = offset + length;
            let data = &bytes[offset..end];
            let scaled = resize(&source, size);
            if size == 256 {
                assert_eq!(decode(data).unwrap(), scaled);
            } else {
                assert_eq!(u32_at(data, 0), 40);
                assert_eq!(u32_at(data, 4), size);
                assert_eq!(u32_at(data, 8), size * 2);
                assert_eq!(u16_at(data, 14), 32);
                let mask = (size as usize).div_ceil(32) * 4 * size as usize;
                assert_eq!(data.len(), 40 + (size * size * 4) as usize + mask);
                // The first pixel stored is the bottom-left one, as blue,
                // green, red, alpha.
                let at = ((size - 1) * size * 4) as usize;
                let p = &scaled.pixels[at..at + 4];
                assert_eq!(data[40..44], [p[2], p[1], p[0], p[3]]);
            }
        }
        assert_eq!(end, bytes.len());
    }

    #[test]
    fn m12_01_1_the_icns_holds_a_png_of_the_source_for_each_type() {
        let source = decode(&std::fs::read(dir().join(SOURCE)).unwrap()).unwrap();
        let bytes = std::fs::read(dir().join(ICNS)).unwrap();
        assert_eq!(&bytes[..4], b"icns");
        let length = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
        assert_eq!(length, bytes.len());
        let mut at = 8;
        for (code, size) in ICNS_TYPES {
            assert_eq!(&bytes[at..at + 4], *code);
            let length = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
            let read = decode(&bytes[at + 8..at + length]).unwrap();
            assert_eq!(
                read,
                resize(&source, *size),
                "{}",
                String::from_utf8_lossy(*code)
            );
            at += length;
        }
        assert_eq!(at, bytes.len());
        // Every Retina size macOS asks for is there, up to 1024.
        let sizes: Vec<u32> = ICNS_TYPES.iter().map(|(_, size)| *size).collect();
        for size in [32, 64, 128, 256, 512, 1024] {
            assert!(sizes.contains(&size), "{size}");
        }
    }

    #[test]
    fn m12_01_1_scaling_averages_the_pixels_covered_in_whole_numbers() {
        // Four pixels to one: their mean, rounded to nearest.
        let grey = image(4, |x, y| [(x * 10 + y) as u8, 100, 200, 255]);
        let half = resize(&grey, 2);
        // (0 + 10 + 1 + 11) / 4 = 5.5, which rounds up.
        assert_eq!(half.pixels[..4], [6, 100, 200, 255]);
        // (22 + 32 + 23 + 33) / 4 = 27.5, likewise.
        assert_eq!(half.pixels[12..], [28, 100, 200, 255]);

        // Three pixels to two: each new one is a whole pixel and half the
        // middle one, in both directions.
        let steps = image(3, |x, _| [(x * 90) as u8, 0, 0, 255]);
        let two = resize(&steps, 2);
        // (0 × 2 + 90 × 1) / 3 = 30 and (90 × 1 + 180 × 2) / 3 = 150.
        assert_eq!(two.pixels[..4], [30, 0, 0, 255]);
        assert_eq!(two.pixels[4..8], [150, 0, 0, 255]);
        for row in spans(3, 2) {
            assert_eq!(row.iter().map(|(_, w)| w).sum::<u64>(), 3);
        }
        assert_eq!(spans(3, 2)[0], [(0, 2), (1, 1)]);

        // A transparent pixel lends alpha, not colour: red beside nothing
        // is red at half strength, not a darker red.
        let edge = image(2, |x, _| {
            if x == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        assert_eq!(resize(&edge, 1).pixels, [255, 0, 0, 128]);
        let empty = image(2, |_, _| [9, 9, 9, 0]);
        assert_eq!(resize(&empty, 1).pixels, [0, 0, 0, 0]);
        // The same size is the same image.
        assert_eq!(resize(&grey, 4), grey);
    }

    #[test]
    fn m12_01_1_a_png_written_is_read_back_the_same_and_other_images_are_refused() {
        let picture = image(5, |x, y| {
            [x as u8 * 50, y as u8 * 50, 7, (x + y) as u8 * 30]
        });
        assert_eq!(decode(&encode(&picture)).unwrap(), picture);
        assert!(decode(b"not a png").is_err());
        // A source of another size is refused, not stretched.
        let small = encode(&image(8, |_, _| [1, 2, 3, 255]));
        assert!(outputs(&small).unwrap_err().contains("1024"));
    }
}
