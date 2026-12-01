//! TMD models: object 0, as the original links a part to it, in the form
//! its unlit renderer draws it.

use std::io;

use crate::effect::Blend;
use crate::tim::{le16, le32};
use crate::vol::invalid;

/// Primitive flag: light source calculation off. The original's unlit renderer ends the object at
/// the first primitive without it.
const LIGHT_OFF: u8 = 1;
const GOURAUD: u8 = 0x10;
const QUAD: u8 = 0x08;
const TEXTURED: u8 = 0x04;
const TRANSLUCENT: u8 = 0x02;

pub struct Mesh {
    /// In data units.
    pub vertices: Vec<[f32; 3]>,
    pub polygons: Vec<Polygon>,
}

pub struct Polygon {
    pub quad: bool,
    /// Indices into `Mesh::vertices`; a quad in `POLY_*4` order (corner 3 is opposite corner 0);
    /// the fourth is 0 in a triangle.
    pub vertices: [u16; 4],
    /// Per corner; a flat polygon repeats its one colour. 0x80 is 1.0, as in the GPU's texture
    /// modulation.
    pub colors: [[u8; 3]; 4],
    pub uv: [[u8; 2]; 4],
    pub texture: Option<Texture>,
    /// ABE bit of the mode. The original's unlit renderer ignores it: its packets are always
    /// opaque.
    pub translucent: bool,
}

impl Polygon {
    /// With ABE — the mode of its TSB (untextured: B / 2 + F / 2, the draw mode is not its own),
    /// whatever draws it; without — opaque.
    pub fn blend(&self) -> Blend {
        if !self.translucent {
            return Blend::Opaque;
        }
        match self.texture.map(|t| (t.tpage >> 5) & 3) {
            None | Some(0) => Blend::Half,
            Some(1) => Blend::Add,
            Some(2) => Blend::Subtract,
            _ => Blend::Quarter,
        }
    }
}

/// Where the texture is in VRAM, as stored: matched to TIMs by the renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Texture {
    /// CBA: CLUT position, `x / 16` in bits 0–5, `y` in bits 6–14.
    pub clut: u16,
    /// TSB: texture page, colour depth and semi-transparency mode.
    pub tpage: u16,
}

impl Mesh {
    /// Parses the TMD file at `data[0]`. Offsets are from the object table, as on disc (`flags` 0).
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        Self::parse_as(data, false)
    }

    /// As the original's lit renderer draws it under the game's lights: a flat lit primitive
    /// (`lit`) takes the ambient light alone (`AMBIENT`) — the light along x is across the normals
    /// up of the only one drawn so, Japan's shadow.
    pub fn parse_lit(data: &[u8]) -> io::Result<Self> {
        Self::parse_as(data, true)
    }

    fn parse_as(data: &[u8], lit: bool) -> io::Result<Self> {
        let table = 12;
        let field = |i: usize| Ok::<_, io::Error>(le32(data, table + 4 * i)? as usize);
        let (vert_top, vert_num, prim_top, prim_num) = (field(0)?, field(1)?, field(4)?, field(5)?);
        let vertices = (0..vert_num)
            .map(|i| {
                let at = table + vert_top + 8 * i;
                let c = |k: usize| Ok::<_, io::Error>(f32::from(le16(data, at + 2 * k)? as i16));
                Ok([c(0)?, c(1)?, c(2)?])
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mut polygons = Vec::new();
        let mut at = table + prim_top;
        for _ in 0..prim_num {
            let header = data
                .get(at..at + 4)
                .ok_or_else(|| invalid("truncated TMD"))?;
            let (ilen, flag, mode) = (header[1], header[2], header[3]);
            let shaded = flag & LIGHT_OFF == 0;
            if shaded && !lit {
                break;
            }
            if shaded && (mode & GOURAUD != 0) {
                return Err(invalid(format!("TMD primitive {mode:#x}: lit Gouraud")));
            }
            let polygon = primitive(data, at, mode, shaded, vertices.len())?;
            // A lit one: no colour if textured, its normal before the vertices.
            let colors = if shaded && polygon.texture.is_some() {
                0
            } else {
                color_num(mode)
            };
            let indices = (corners(mode) + usize::from(shaded)).div_ceil(2);
            let words = 1 + polygon.texture.map_or(0, |_| corners(mode)) + colors + indices;
            if usize::from(ilen) + 1 != words {
                return Err(invalid(format!(
                    "TMD primitive {mode:#x}: ilen {ilen}, expected {}",
                    words - 1
                )));
            }
            polygons.push(polygon);
            at += 4 * words;
        }
        Ok(Self { vertices, polygons })
    }
}

fn corners(mode: u8) -> usize {
    if mode & QUAD != 0 { 4 } else { 3 }
}

fn color_num(mode: u8) -> usize {
    if mode & GOURAUD != 0 {
        corners(mode)
    } else {
        1
    }
}

/// The game's ambient light on the material colour 0x80.
const AMBIENT: u8 = 0x40;

/// Primitive words after the header: UV (if textured), colours, vertex indices; a flat lit one
/// (`shaded`) — its material colour if untextured, the normal's index before the vertices'.
fn primitive(
    data: &[u8],
    at: usize,
    mode: u8,
    shaded: bool,
    vertex_num: usize,
) -> io::Result<Polygon> {
    let n = corners(mode);
    let word = |i: usize| {
        data.get(at + 4 * i..at + 4 * i + 4)
            .ok_or_else(|| invalid("truncated TMD"))
    };
    let mut next = 1;
    let mut uv = [[0; 2]; 4];
    let mut texture = None;
    if mode & TEXTURED != 0 {
        for (i, corner) in uv.iter_mut().take(n).enumerate() {
            let w = word(next + i)?;
            *corner = [w[0], w[1]];
        }
        texture = Some(Texture {
            clut: le16(data, at + 4 * next + 2)?,
            tpage: le16(data, at + 4 * next + 6)?,
        });
        next += n;
    }
    let mut colors = [[0; 3]; 4];
    if shaded && texture.is_some() {
        colors[..n].fill([AMBIENT; 3]);
    } else {
        for (i, color) in colors.iter_mut().take(n).enumerate() {
            let w = word(next + i.min(color_num(mode) - 1))?;
            *color = match shaded {
                true => [w[0], w[1], w[2]].map(|c| c / 2),
                false => [w[0], w[1], w[2]],
            };
        }
        next += color_num(mode);
    }
    let mut vertices = [0; 4];
    for (i, v) in vertices.iter_mut().take(n).enumerate() {
        *v = le16(data, at + 4 * next + 2 * (i + usize::from(shaded)))?;
        if usize::from(*v) >= vertex_num {
            return Err(invalid(format!("TMD vertex {v} of {vertex_num}")));
        }
    }
    Ok(Polygon {
        quad: n == 4,
        vertices,
        colors,
        uv,
        texture,
        translucent: mode & TRANSLUCENT != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edition::Edition;
    use crate::tim;
    use crate::vol::tests::{files, vol};

    const TMD_ID: [u8; 4] = [0x41, 0, 0, 0];

    /// Every TMD on the disc: `(name, file)`. Model archives (`.MAD`): +4 `u16` part count, from +8
    /// records of 0x10 bytes, +0xC of each — TMD offset from +8.
    fn every_tmd() -> Vec<(String, Vec<u8>)> {
        let mut vol = vol();
        let mut tmds = Vec::new();
        for path in files(&vol) {
            let data = vol.read(&path).unwrap();
            let entries: Vec<&[u8]> = if path.ends_with(".TMD") {
                vec![&data]
            } else if path.ends_with(".MAD") {
                let parts = usize::from(le16(&data, 4).unwrap());
                (0..parts)
                    .map(|i| &data[8 + le32(&data, 8 + 16 * i + 12).unwrap() as usize..])
                    .collect()
            } else if path.ends_with("MODELS.ARC") {
                tim::arc(&data).unwrap()
            } else {
                continue;
            };
            for (i, entry) in entries.into_iter().enumerate() {
                if entry.starts_with(&TMD_ID) {
                    tmds.push((format!("{path} #{i}"), entry.to_vec()));
                }
            }
        }
        tmds
    }

    #[test]
    fn every_tmd_parses_to_its_unlit_primitives() {
        if crate::data::tests::no_data() {
            return;
        }
        let tmds = every_tmd();
        let expected = match vol().edition() {
            Edition::Eu | Edition::Us => 4162,
            Edition::Jp | Edition::Jp1 => 3339,
        };
        assert_eq!(tmds.len(), expected);
        for (name, data) in tmds {
            let mesh = Mesh::parse(&data).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(
                mesh.vertices.len(),
                le32(&data, 16).unwrap() as usize,
                "{name}"
            );
            // The only lit primitives on the disc: the unlit renderer stops there.
            let lit = match vol().edition() {
                Edition::Eu | Edition::Us => &[
                    (r"HUMAN\ANI.MAD #13", 10),
                    (r"STAGE\TANREN_MV\MAP.MAD #0", 1050),
                ][..],
                Edition::Jp | Edition::Jp1 => &[
                    (r"IMAGE\MODELS.ARC #25", 0),
                    (r"STAGE\CAVE\MAP.MAD #214", 47),
                    (r"STAGE\CAVE\MAP.MAD #220", 15),
                    (r"STAGE\CAVE\MAP.MAD #224", 34),
                    (r"STAGE\CAVE\MAP.MAD #230", 22),
                    (r"STAGE\CAVE\MAP.MAD #266", 95),
                    (r"STAGE\CAVE\MAP.MAD #270", 64),
                    (r"STAGE\CAVE\MAP.MAD #274", 29),
                ],
            };
            let expected = (lit.iter().find(|(lit, _)| *lit == name))
                .map_or_else(|| le32(&data, 32).unwrap() as usize, |&(_, n)| n);
            assert_eq!(mesh.polygons.len(), expected, "{name}");
        }
    }

    /// The shadow subtracts (TSB mode 2 with ABE), the blood pool has no ABE (TSB mode 1).
    #[test]
    fn the_shadow_subtracts_and_the_pool_is_opaque() {
        if crate::data::tests::no_data() {
            return;
        }
        let arc = vol().read(r"IMAGE\models.arc").unwrap();
        let arc = tim::arc(&arc).unwrap();
        // Japan's has no blood pool, its shadow is lit: the ambient light halves it.
        let jp = vol().edition().japan();
        let shadow = Mesh::parse_lit(arc[0x19]).unwrap();
        assert_eq!(shadow.polygons.len(), 4);
        let color = if jp { AMBIENT } else { 0x80 };
        assert!(shadow.polygons.iter().all(|p| p.blend() == Blend::Subtract));
        assert!(shadow.polygons.iter().all(|p| p.colors[0] == [color; 3]));
        if !jp {
            let pool = Mesh::parse(arc[0x1F]).unwrap();
            assert!(!pool.polygons.is_empty());
            assert!(pool.polygons.iter().all(|p| p.blend() == Blend::Opaque));
        }
    }

    fn first_polygon(path: &str) -> Polygon {
        let mesh = Mesh::parse(&vol().read(path).unwrap()).unwrap();
        mesh.polygons.into_iter().next().unwrap()
    }

    #[test]
    fn reads_gouraud_triangle() {
        if crate::data::tests::no_data() {
            return;
        }
        let p = first_polygon(r"HUMAN\WEAPON\KATANA.TMD");
        assert!(!p.quad && !p.translucent && p.texture.is_none());
        assert_eq!(p.vertices[..3], [7, 8, 9]);
        assert_eq!(p.colors[..3], [[0x96; 3], [0x32; 3], [0x32; 3]]);
    }

    #[test]
    fn reads_textured_gouraud_quad() {
        if crate::data::tests::no_data() {
            return;
        }
        // Japan's disc has no AKINA.TMD.
        let (path, vertices, uv, colors, texture) = match vol().edition() {
            Edition::Eu | Edition::Us => (
                r"HUMAN\WEAPON\AKINA.TMD",
                [8, 9, 0xf, 0x12],
                [[0xa0, 0x20]; 4],
                [[0; 3]; 4],
                (0x7b24, 0x19),
            ),
            Edition::Jp | Edition::Jp1 => (
                r"HUMAN\WEAPON\BOU.TMD",
                [2, 3, 1, 4],
                [[142, 2], [149, 0], [145, 5], [155, 2]],
                [[34, 32, 29]; 4],
                (0x7891, 0xe),
            ),
        };
        let p = first_polygon(path);
        assert!(p.quad && !p.translucent);
        assert_eq!(p.vertices, vertices);
        assert_eq!(p.uv, uv);
        assert_eq!(p.colors, colors);
        let (clut, tpage) = texture;
        assert_eq!(p.texture, Some(Texture { clut, tpage }));
    }
}
