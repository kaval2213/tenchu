//! TIM images and the packs that hold them: `.TPD` and `.ARC`.

use std::io;

use crate::edition::Edition;
use crate::vol::{Vol, invalid};

const HAS_CLUT: u32 = 8;

/// Alpha of a decoded pixel: colour 0x0000 is never drawn; the STP bit marks pixels that
/// semi-transparent primitives blend.
pub const TRANSPARENT: u8 = 0;
pub const STP: u8 = 0x80;
pub const OPAQUE: u8 = 0xff;

#[derive(Clone)]
pub struct Tim {
    /// Where the original loads the image into VRAM, in 16-bit units: sprites address it by `u, v`
    /// from here.
    pub x: u16,
    pub y: u16,
    /// In pixels.
    pub width: usize,
    pub height: usize,
    pub pixels: Pixels,
}

#[derive(Clone)]
pub enum Pixels {
    /// 4- or 8-bit indices, one byte per pixel.
    Indexed {
        bits: u8,
        indices: Vec<u8>,
        clut: Clut,
    },
    /// 15-bit colour + STP bit, as stored.
    Direct(Vec<u16>),
}

/// Palettes of an indexed TIM: `colors.len() / width` rows, loaded at `x, y` in VRAM.
#[derive(Clone)]
pub struct Clut {
    pub x: u16,
    pub y: u16,
    pub width: usize,
    pub colors: Vec<u16>,
}

impl Tim {
    /// Parses a TIM that starts at `data[0]`; bytes after it are ignored, as the original reads
    /// only what the header says.
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        let flags = le32(data, 4)?;
        let (clut, image) = if flags & HAS_CLUT != 0 {
            (Some(block(data, 8)?), 8 + le32(data, 8)? as usize)
        } else {
            (None, 8)
        };
        let ([x, y, w, h], data) = block(data, image)?;
        let (width, height) = (usize::from(w), usize::from(h));
        let pixels = match flags & 7 {
            bits @ (0 | 1) => {
                let Some(([cx, cy, cw, _], colors)) = clut else {
                    return Err(invalid("indexed TIM without CLUT"));
                };
                let (bits, indices) = if bits == 0 {
                    (4, data.iter().flat_map(|b| [b & 0xf, b >> 4]).collect())
                } else {
                    (8, data.to_vec())
                };
                let clut = Clut {
                    x: cx,
                    y: cy,
                    width: cw.into(),
                    colors: le16s(colors),
                };
                Pixels::Indexed {
                    bits,
                    indices,
                    clut,
                }
            }
            2 => Pixels::Direct(le16s(data)),
            mode => return Err(invalid(format!("unsupported TIM mode {mode}"))),
        };
        let mut tim = Self {
            x,
            y,
            width,
            height,
            pixels,
        };
        tim.width *= tim.per_unit();
        Ok(tim)
    }

    /// Pixels per 16-bit VRAM unit.
    pub fn per_unit(&self) -> usize {
        match &self.pixels {
            Pixels::Indexed { bits, .. } => 16 / usize::from(*bits),
            Pixels::Direct(_) => 1,
        }
    }

    /// The left edge in pixels.
    pub fn left(&self) -> usize {
        usize::from(self.x) * self.per_unit()
    }

    /// RGBA8 rows top to bottom; an indexed image takes its colours from its first CLUT row.
    pub fn rgba(&self) -> Vec<[u8; 4]> {
        match &self.pixels {
            Pixels::Indexed { clut, .. } => self.rgba_with(&clut.colors),
            Pixels::Direct(_) => self.rgba_with(&[]),
        }
    }

    /// RGBA8 rows top to bottom; an indexed image takes its colours from `palette`, which may be
    /// another TIM's CLUT.
    pub fn rgba_with(&self, palette: &[u16]) -> Vec<[u8; 4]> {
        match &self.pixels {
            Pixels::Indexed { indices, .. } => indices
                .iter()
                .map(|&i| rgba(palette.get(usize::from(i)).copied().unwrap_or(0)))
                .collect(),
            Pixels::Direct(colors) => colors.iter().map(|&c| rgba(c)).collect(),
        }
    }
}

fn rgba(color: u16) -> [u8; 4] {
    let channel = |shift: u16| {
        let c = ((color >> shift) & 0x1f) as u8;
        (c << 3) | (c >> 2)
    };
    let alpha = match color {
        0 => TRANSPARENT,
        c if c & 0x8000 != 0 => STP,
        _ => OPAQUE,
    };
    [channel(0), channel(5), channel(10), alpha]
}

/// `.TPD`: +4 `u32` count, from +8 offsets of the TIMs relative to +8.
pub fn tpd(data: &[u8]) -> io::Result<Vec<&[u8]>> {
    let count = le32(data, 4)? as usize;
    entries(data, 8, count)
}

/// `.ARC`: +0 `s16` count, +2 `s16` 0, from +4 offsets of the files (TIM, TMD) relative to +4.
pub fn arc(data: &[u8]) -> io::Result<Vec<&[u8]>> {
    let count = le16(data, 0)? as i16;
    entries(data, 4, count.max(0) as usize)
}

/// The first `n` TIM of the `.ARC` at `path`.
pub(crate) fn arc_images(vol: &mut Vol, path: &str, n: usize) -> io::Result<Vec<Tim>> {
    let data = vol.read(path)?;
    let entries = arc(&data)?;
    if entries.len() < n {
        return Err(invalid(format!("{path}: {} images", entries.len())));
    }
    (entries[..n].iter())
        .map(|entry| Tim::parse(entry).map_err(|e| invalid(format!("{path}: {e}"))))
        .collect()
}

/// The `IMAGE_NUM` images of `IMAGE\Images_P.Arc` (USA's `images.arc`, Japan's 52 of `images.tpd`),
/// the effects' sprites.
pub(crate) fn image_index(vol: &mut Vol) -> io::Result<Vec<Tim>> {
    match vol.edition() {
        Edition::Eu => arc_images(vol, r"IMAGE\Images_P.Arc", crate::IMAGE_NUM),
        Edition::Us => arc_images(vol, r"IMAGE\images.arc", crate::IMAGE_NUM),
        Edition::Jp | Edition::Jp1 => {
            let path = r"IMAGE\images.tpd";
            let data = vol.read(path)?;
            let entries = tpd(&data)?;
            let images = (entries.get(..JP_IMAGE_NUM))
                .ok_or_else(|| invalid(format!("{path}: {} images", entries.len())))?;
            (images.iter())
                .map(|entry| Tim::parse(entry).map_err(|e| invalid(format!("{path}: {e}"))))
                .collect()
        }
    }
}

pub(crate) const JP_IMAGE_NUM: usize = 52;

/// Each entry runs to the next one's start, the last to the end of the data.
fn entries(data: &[u8], base: usize, count: usize) -> io::Result<Vec<&[u8]>> {
    let starts = (0..count)
        .map(|i| Ok(base + le32(data, base + 4 * i)? as usize))
        .collect::<io::Result<Vec<_>>>()?;
    let ends = starts.iter().skip(1).copied().chain([data.len()]);
    starts
        .iter()
        .zip(ends)
        .enumerate()
        .map(|(i, (&start, end))| {
            data.get(start..end)
                .ok_or_else(|| invalid(format!("bad offset of pack entry {i}")))
        })
        .collect()
}

/// TIM block at `at`: `u32` length, `x, y, w, h` (`u16`, `w` in 16-bit units), then `w * h` 16-bit
/// units.
fn block(data: &[u8], at: usize) -> io::Result<([u16; 4], &[u8])> {
    let [x, y, w, h] = [
        le16(data, at + 4)?,
        le16(data, at + 6)?,
        le16(data, at + 8)?,
        le16(data, at + 10)?,
    ];
    let start = at + 12;
    let len = 2 * usize::from(w) * usize::from(h);
    let pixels = data
        .get(start..start + len)
        .ok_or_else(|| invalid("truncated TIM"))?;
    Ok(([x, y, w, h], pixels))
}

pub(crate) fn le16(data: &[u8], at: usize) -> io::Result<u16> {
    data.get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| invalid("truncated data"))
}

pub(crate) fn le32(data: &[u8], at: usize) -> io::Result<u32> {
    data.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| invalid("truncated data"))
}

fn le16s(data: &[u8]) -> Vec<u16> {
    data.as_chunks::<2>()
        .0
        .iter()
        .map(|&b| u16::from_le_bytes(b))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// USA's `images.arc` is EU's; its `Images_P.Arc` has image 21 in other colours.
    #[test]
    fn the_image_index_is_the_editions_file() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let images = image_index(&mut vol).unwrap();
        let p = arc_images(&mut vol, r"IMAGE\Images_P.Arc", crate::IMAGE_NUM);
        match vol.edition() {
            Edition::Eu => assert_eq!(images[21].rgba(), p.unwrap()[21].rgba()),
            Edition::Us => assert_ne!(images[21].rgba(), p.unwrap()[21].rgba()),
            Edition::Jp | Edition::Jp1 => assert_eq!(images.len(), JP_IMAGE_NUM),
        }
    }
    use crate::vol::tests::{files, vol};

    const TIM_ID: [u8; 4] = [0x10, 0, 0, 0];

    /// Bytes the header describes: what the original reads.
    fn size(tim: &Tim) -> usize {
        match &tim.pixels {
            Pixels::Indexed {
                bits,
                indices,
                clut,
            } => 8 + 12 + 2 * clut.colors.len() + 12 + indices.len() * usize::from(*bits) / 8,
            Pixels::Direct(colors) => 8 + 12 + 2 * colors.len(),
        }
    }

    fn check(name: &str, data: &[u8]) {
        let tim = Tim::parse(data).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(size(&tim), data.len(), "{name}");
        assert_eq!(tim.rgba().len(), tim.width * tim.height, "{name}");
    }

    #[test]
    fn every_tim_parses() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let (mut single, mut in_tpd, mut in_arc) = (0, 0, 0);
        for path in files(&vol) {
            let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
            if !["TIM", "TPD", "ARC"].contains(&ext) {
                continue;
            }
            let data = vol.read(&path).unwrap();
            let (entries, count) = match ext {
                "TIM" => (vec![data.as_slice()], &mut single),
                "TPD" => (tpd(&data).unwrap(), &mut in_tpd),
                _ => (arc(&data).unwrap(), &mut in_arc),
            };
            for (i, entry) in entries.into_iter().enumerate() {
                if !entry.starts_with(&TIM_ID) {
                    continue;
                }
                // Stray bytes follow these TIMs in their packs.
                let entry = match (path.as_str(), i) {
                    (r"STAGE\BUKEYA\TIM.TPD", 66) => &entry[..entry.len() - 16],
                    (r"DEMO\OPEN04.ARC", 2)
                        if matches!(vol.edition(), Edition::Jp | Edition::Jp1) =>
                    {
                        &entry[..entry.len() - 2]
                    }
                    _ => entry,
                };
                check(&format!("{path} #{i}"), entry);
                *count += 1;
            }
        }
        let expected = match vol.edition() {
            Edition::Eu => (124, 2287, 560),
            Edition::Us => (112, 2287, 560),
            Edition::Jp | Edition::Jp1 => (56, 2320, 54),
        };
        assert_eq!((single, in_tpd, in_arc), expected);
    }

    #[test]
    fn decodes_4_bit_low_nibble_first() {
        #[rustfmt::skip]
        let data = [
            0x10, 0, 0, 0, 8, 0, 0, 0,
            12 + 8, 0, 0, 0, 0, 0, 0, 1, 4, 0, 1, 0, // CLUT 4×1 at (0, 256)
            0x00, 0x00, 0x1f, 0x00, 0x00, 0x80, 0xe0, 0x03,
            12 + 2, 0, 0, 0, 0, 2, 0, 0, 1, 0, 1, 0, // 4 pixels at (512, 0)
            0x10, 0x32,
        ];
        let tim = Tim::parse(&data).unwrap();
        assert_eq!((tim.x, tim.y, tim.width, tim.height), (512, 0, 4, 1));
        assert_eq!(
            tim.rgba(),
            [
                [0, 0, 0, TRANSPARENT],
                [0xff, 0, 0, OPAQUE],
                [0, 0, 0, STP],
                [0, 0xff, 0, OPAQUE],
            ]
        );
    }

    #[test]
    fn truncated_tim_is_an_error() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = vol().read(r"DEMO\LOADING.TIM").unwrap();
        let error = Tim::parse(&data[..data.len() - 1]).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
