//! The proportional font: `font.tim`, 16 characters of 12×16 a row, each as wide as MAIN's width
//! table says.

use std::io;

use crate::exe::{Exe, table};
use crate::tim::Tim;
use crate::vol::{Vol, invalid};

const FONT: &str = r"IMAGE\font.tim";
const WIDTHS: usize = 0xe0;
/// Characters `Font::index` reaches: up to 0xFF − 0x60.
const GLYPHS: usize = 0xa0;
const GLYPH_WIDTH: i32 = 12;
const GLYPH_HEIGHT: i32 = 16;
const ROW: usize = 16;
/// The step down at `\n`.
const LINE: i32 = 16;
/// The sprites' grey the texels are multiplied by (of 128).
pub const GREY: u8 = 127;

pub struct Font {
    pub image: Tim,
    widths: [u8; WIDTHS],
}

/// One character on the canvas: left, top, right, bottom; texture coordinates 0..1 in
/// `Font::image`, the same way.
#[derive(Debug, PartialEq)]
pub struct Glyph {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
}

impl Font {
    pub fn new(vol: &mut Vol, exe: &Exe) -> io::Result<Self> {
        let image = vol.parse(FONT, Tim::parse)?;
        let rows = GLYPHS / ROW;
        if (image.width < ROW * GLYPH_WIDTH as usize)
            || (image.height < rows * GLYPH_HEIGHT as usize)
        {
            return Err(invalid(format!(
                "{FONT}: {}×{}, too small for its characters",
                image.width, image.height
            )));
        }
        let widths = exe
            .bytes(table(exe.addrs().font_widths, "font_widths")?, WIDTHS)?
            .try_into()
            .expect("of WIDTHS");
        Ok(Self { image, widths })
    }

    /// From the space on, the accented Latin (0xC0..) right after 0x7F; 0x92 — the apostrophe.
    fn index(c: u8) -> usize {
        let c = if c == 0x92 { b'\'' } else { c };
        usize::from(c)
            - if c >= 0xc0 {
                0x60
            } else if c >= 0x20 {
                0x20
            } else {
                0
            }
    }

    /// Of `s` in canvas pixels.
    pub fn width(&self, s: &[u8]) -> i32 {
        s.iter()
            .map(|&c| i32::from(self.widths[Self::index(c)]))
            .sum()
    }

    /// `s` from (`x`, `y`), `\n` — the next line 16 below; accents above (0xC0..=0xFF but Ç, ç) are
    /// drawn higher, ç lower.
    pub fn print(&self, x: i32, y: i32, s: &[u8]) -> Vec<Glyph> {
        let (w, h) = (self.image.width as f32, self.image.height as f32);
        let (mut cx, mut cy) = (x, y);
        let mut glyphs = Vec::new();
        for &c in s {
            if c == b'\n' {
                (cx, cy) = (x, cy + LINE);
                continue;
            }
            let i = Self::index(c);
            let dy = match c {
                0xc7 => 0,
                0xc0..0xe0 => -4,
                0xe7 => 3,
                0xe0.. => -2,
                _ => 0,
            };
            let (u, v) = (
                (i % ROW) as i32 * GLYPH_WIDTH,
                (i / ROW) as i32 * GLYPH_HEIGHT,
            );
            let (left, top) = (cx, cy + dy);
            glyphs.push(Glyph {
                rect: [left, top, left + GLYPH_WIDTH, top + GLYPH_HEIGHT].map(|v| v as f32),
                uv: [
                    u as f32 / w,
                    v as f32 / h,
                    (u + GLYPH_WIDTH) as f32 / w,
                    (v + GLYPH_HEIGHT) as f32 / h,
                ],
            });
            cx += i32::from(self.widths[i]);
        }
        glyphs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> Font {
        Font::new(
            &mut crate::vol::tests::vol(),
            &crate::exe::tests::main_exe(),
        )
        .unwrap()
    }

    /// "Hé" by the width table: H (10) and é (9), é two higher in the cell of 0x89 (column 9, row
    /// 8); `\n` goes back.
    #[test]
    fn accents_take_their_cells_and_widths() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let font = font();
        assert_eq!(font.width(b"H\xe9"), 19);
        assert_eq!(font.width(b"\x92"), font.width(b"'"));
        let (w, h) = (font.image.width as f32, font.image.height as f32);
        let glyphs = font.print(-5, 100, b"H\xe9\nH");
        assert_eq!(glyphs[1].rect, [5.0, 98.0, 17.0, 114.0]);
        assert_eq!(glyphs[1].uv, [108.0 / w, 128.0 / h, 120.0 / w, 144.0 / h]);
        assert_eq!(glyphs[2].rect, [-5.0, 116.0, 7.0, 132.0]);
    }

    /// Every line of the French scenes of AKINDO: in the font's characters, some of them accented.
    #[test]
    fn french_lines_print() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let font = font();
        let mut vol = crate::vol::tests::vol();
        let cad = vol.read(r"ANIM\FRENCH\STAGE1R.CAD").unwrap();
        let scenes = crate::cad::Scenes::parse(&cad, vol.edition().video()).unwrap();
        let lines: Vec<_> = (scenes.list.iter())
            .filter_map(|c| match c {
                crate::cad::Command::Text(line) if !line.is_empty() => Some(line),
                _ => None,
            })
            .collect();
        assert!(lines.iter().any(|l| l.iter().any(|&c| c >= 0xc0)));
        for line in lines {
            assert!(font.width(line) > 0);
            assert_eq!(font.print(0, 0, line).len(), line.len());
        }
    }
}
