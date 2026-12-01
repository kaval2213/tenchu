//! Model textures: the TIM and palette a TMD polygon samples, found as the GPU finds them in VRAM.

use crate::tim::{Clut, Pixels, Tim};
use crate::tmd::{Mesh, Polygon};

/// Texels a texture page spans each way: what a polygon's u, v reach from it.
const PAGE: usize = 256;
/// TSB bits that name a page: its x, y and colour depth; the rest is blending.
const PAGE_BITS: u16 = 0x19f;

/// What a polygon samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Image {
    /// Index of the TIM in `Textures`.
    Tim(usize),
    /// A whole page: its TSB's page and colour depth bits.
    Page(u16),
}

/// An image of `Textures` with a palette: one RGBA image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureKey {
    pub image: Image,
    /// The TIM whose CLUT holds the palette, and the palette's first colour in it.
    pub palette: Option<(usize, usize)>,
}

pub struct Textures {
    tims: Vec<Tim>,
    scrolling: Vec<usize>,
}

impl Textures {
    /// `tims` in load order, as the original puts them into VRAM: a later one covers an earlier
    /// one; the last `scrolling` — those of the stage's scrolls, in `Effects::scrolls` order.
    pub fn new(tims: Vec<Tim>, scrolling: Vec<usize>) -> Self {
        Self { tims, scrolling }
    }

    /// Which of the scrolls (`Effects::scrolls`) moves `key`'s image.
    pub fn scroll(&self, key: TextureKey) -> Option<usize> {
        match key.image {
            Image::Tim(i) => self.scrolling.iter().position(|&s| s == i),
            Image::Page(_) => None,
        }
    }

    /// The image `polygon` samples and its corners' uv in it, 0..1; `None` — untextured, or nothing
    /// loaded on its page. A polygon across several TIMs, or partly where none is, samples its
    /// whole page, as the GPU does; transparent where nothing is loaded. Its corners at both ends
    /// of the page (u apart by more than half of it: Echigoya's face) meet
    /// across the edge: u past 1 there, for a sampler that repeats.
    pub fn resolve(&self, polygon: &Polygon) -> Option<(TextureKey, [[f32; 2]; 4])> {
        let texture = polygon.texture?;
        let (page_x, page_y, per_unit) = page(texture.tpage);
        let corners = &polygon.uv[..if polygon.quad { 4 } else { 3 }];
        let mut texels: Vec<(usize, usize)> = corners
            .iter()
            .map(|&[u, v]| (page_x + usize::from(u), page_y + usize::from(v)))
            .collect();
        let within = |tim: &Tim| {
            let (left, top) = (tim.left(), usize::from(tim.y));
            (tim.per_unit() == per_unit)
                && texels.iter().all(|&(x, y)| {
                    // The far edge too: some map images are a row short of the texels their
                    // polygons name.
                    (left..=left + tim.width).contains(&x) && (top..=top + tim.height).contains(&y)
                })
        };
        let (image, (left, top), (width, height)) = match self.tims.iter().rposition(within) {
            Some(i) => {
                let tim = &self.tims[i];
                (
                    Image::Tim(i),
                    (tim.left(), usize::from(tim.y)),
                    (tim.width, tim.height),
                )
            }
            None => {
                self.on_page(texture.tpage).next()?;
                let us = corners.iter().map(|&[u, _]| usize::from(u));
                if us.clone().max()? - us.min()? > PAGE / 2 {
                    for (x, _) in &mut texels {
                        if *x < page_x + PAGE / 2 {
                            *x += PAGE;
                        }
                    }
                }
                (
                    Image::Page(texture.tpage & PAGE_BITS),
                    (page_x, page_y),
                    (PAGE, PAGE),
                )
            }
        };
        let palette = match per_unit {
            1 => None,
            _ => Some(self.palette(texture.clut)?),
        };
        let mut uv = [[0.0; 2]; 4];
        for (corner, &(x, y)) in uv.iter_mut().zip(&texels) {
            *corner = [
                (x - left) as f32 / width as f32,
                (y - top) as f32 / height as f32,
            ];
        }
        Some((TextureKey { image, palette }, uv))
    }

    /// `key` is a whole page: its polygon spans several TIMs or partly none.
    pub fn whole_page(&self, key: TextureKey) -> bool {
        matches!(key.image, Image::Page(_))
    }

    /// The TIMs of `tpage`'s colour depth with texels on it, in load order.
    fn on_page(&self, tpage: u16) -> impl Iterator<Item = &Tim> {
        let (page_x, page_y, per_unit) = page(tpage);
        self.tims.iter().filter(move |tim| {
            let (left, top) = (tim.left(), usize::from(tim.y));
            (tim.per_unit() == per_unit)
                && (left < page_x + PAGE)
                && (left + tim.width > page_x)
                && (top < page_y + PAGE)
                && (top + tim.height > page_y)
        })
    }

    /// Index of the first textured polygon of `mesh` with nothing loaded on its page.
    pub fn missing(&self, mesh: &Mesh) -> Option<usize> {
        mesh.polygons
            .iter()
            .position(|p| (p.texture.is_some()) && (self.resolve(p).is_none()))
    }

    /// CBA: x = bits 0–5 · 16, y = bits 6–14 (16-bit units) — in the CLUT of any TIM loaded there.
    fn palette(&self, cba: u16) -> Option<(usize, usize)> {
        let (x, y) = (usize::from(cba & 0x3f) * 16, usize::from(cba >> 6));
        self.tims.iter().enumerate().rev().find_map(|(i, tim)| {
            let clut = clut(tim)?;
            let (left, top) = (usize::from(clut.x), usize::from(clut.y));
            let rows = clut.colors.len() / clut.width;
            ((left..left + clut.width).contains(&x) && (top..top + rows).contains(&y))
                .then(|| (i, (y - top) * clut.width + x - left))
        })
    }

    /// Width, height and RGBA8 rows of `key`'s image; a page's — its TIMs in load order, a later
    /// one over an earlier one, transparent where none is.
    pub fn image(&self, key: TextureKey) -> (usize, usize, Vec<[u8; 4]>) {
        let palette = key
            .palette
            .and_then(|(i, at)| clut(&self.tims[i]).map(|c| &c.colors[at..]))
            .unwrap_or_default();
        let tpage = match key.image {
            Image::Tim(i) => {
                let tim = &self.tims[i];
                return (tim.width, tim.height, tim.rgba_with(palette));
            }
            Image::Page(tpage) => tpage,
        };
        let (page_x, page_y, _) = page(tpage);
        let mut rgba = vec![[0; 4]; PAGE * PAGE];
        for tim in self.on_page(tpage) {
            let (left, top) = (tim.left(), usize::from(tim.y));
            for (i, texel) in tim.rgba_with(palette).into_iter().enumerate() {
                let (x, y) = (left + i % tim.width, top + i / tim.width);
                if ((page_x..page_x + PAGE).contains(&x)) && ((page_y..page_y + PAGE).contains(&y))
                {
                    rgba[(y - page_y) * PAGE + x - page_x] = texel;
                }
            }
        }
        (PAGE, PAGE, rgba)
    }
}

fn clut(tim: &Tim) -> Option<&Clut> {
    match &tim.pixels {
        Pixels::Indexed { clut, .. } => Some(clut),
        Pixels::Direct(_) => None,
    }
}

/// TSB: the page's left and top in texels (x = bits 0–3 · 64, y = bit 4 · 256 in 16-bit units),
/// texels per unit by the colour depth in bits 7–8.
fn page(tpage: u16) -> (usize, usize, usize) {
    let per_unit = match (tpage >> 7) & 3 {
        0 => 4,
        1 => 2,
        _ => 1,
    };
    (
        usize::from(tpage & 0xf) * 64 * per_unit,
        usize::from((tpage >> 4) & 1) * 256,
        per_unit,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edition::Edition;
    use crate::model::Model;
    use crate::tim;
    use crate::vol::tests::vol;

    const HUMAN: &str = r"HUMAN\";

    fn character(name: &str) -> (Model, Textures) {
        let mut vol = vol();
        let model = Model::parse(&vol.read(&format!("{HUMAN}{name}.MAD")).unwrap()).unwrap();
        let pack = vol.read(&format!("{HUMAN}{name}.TPD")).unwrap();
        let tims = tim::tpd(&pack)
            .unwrap()
            .into_iter()
            .map(|data| Tim::parse(data).unwrap())
            .collect();
        (model, Textures::new(tims, Vec::new()))
    }

    fn textured(model: &Model) -> impl Iterator<Item = &Polygon> {
        model
            .parts
            .iter()
            .flat_map(|part| &part.mesh.polygons)
            .filter(|p| p.texture.is_some())
    }

    #[test]
    fn characters_find_their_textures_in_their_pack() {
        if crate::data::tests::no_data() {
            return;
        }
        let empty = Textures::new(Vec::new(), Vec::new());
        for name in ["RIKIMARU", "AYAME"] {
            let (model, textures) = character(name);
            for polygon in textured(&model) {
                let (key, uv) = textures
                    .resolve(polygon)
                    .unwrap_or_else(|| panic!("{name}: {:?}", polygon.texture));
                assert!(key.palette.is_some(), "{name}");
                assert!(
                    uv.as_flattened().iter().all(|c| (0.0..1.0).contains(c)),
                    "{name}"
                );
                assert!(empty.resolve(polygon).is_none());
            }
        }
    }

    /// Echigoya's face on AKINDO: its left half from images at the right end of page 7 (u 240..255,
    /// its corners on the middle line at u 0 — the page's far edge), its right half from two images
    /// one over the other at the page's left. Those polygons sample the whole page, where each
    /// image lies as in VRAM, and meet across its edge; the others — one image. Japan's: 4 polygons
    /// on pages 15 and 23, none across the edge.
    #[test]
    fn a_polygon_across_images_samples_its_page() {
        if crate::data::tests::no_data() {
            return;
        }
        let stage = crate::stage::Map::load(&mut vol(), crate::stage::Stage::Akindo, 0).unwrap();
        let textures = &stage.textures;
        let model = Model::parse(&vol().read(&format!("{HUMAN}ECHIGOYA.MAD")).unwrap()).unwrap();
        let pages: Vec<_> = textured(&model)
            .map(|p| (p, textures.resolve(p).expect("resolves")))
            .filter(|&(_, (key, _))| textures.whole_page(key))
            .collect();
        if let Edition::Jp | Edition::Jp1 = vol().edition() {
            assert_eq!(pages.len(), 4);
            assert!(pages.iter().all(|(p, (_, uv))| {
                [15, 23].contains(&p.texture.unwrap().tpage)
                    && uv.as_flattened().iter().all(|c| (0.0..1.0).contains(c))
            }));
            return;
        }
        assert!(pages.iter().all(|(p, _)| p.texture.unwrap().tpage == 7));
        let us = |first: [u8; 2]| {
            let (p, (_, uv)) = pages.iter().find(|(p, _)| p.uv[0] == first).unwrap();
            uv[..if p.quad { 4 } else { 3 }]
                .iter()
                .map(|&[u, _]| u * 256.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(us([240, 28]), [240.0, 256.0, 243.0, 256.0]);
        assert_eq!(us([15, 28]), [271.0, 256.0, 255.0]);
        let &(_, (key, uv)) = pages.iter().find(|(p, _)| p.uv[0] == [240, 28]).unwrap();
        assert_eq!(uv[0], [240.0 / 256.0, 28.0 / 256.0]);
        let (width, height, page) = textures.image(key);
        assert_eq!((width, height), (PAGE, PAGE));
        // The last image loaded at (508, 0) units: u 240, v 0 on page 7 (448, 0).
        let tim = (textures.tims.iter())
            .rfind(|t| (t.x, t.y) == (508, 0))
            .unwrap();
        let (_, _, own) = textures.image(TextureKey {
            image: Image::Tim(
                textures
                    .tims
                    .iter()
                    .rposition(|t| std::ptr::eq(t, tim))
                    .unwrap(),
            ),
            palette: key.palette,
        });
        for y in 0..tim.height {
            assert_eq!(
                page[y * PAGE + 240..y * PAGE + 256],
                own[y * tim.width..(y + 1) * tim.width]
            );
        }
    }

    // CBA 0x7A5A: CLUT (416, 489) — TIM 14 of the pack, image (508, 272) 4×16 units = 16×16 texels
    // on page 0x17 (448, 256); Japan's 0x7F96: CLUT (352, 510) — TIM 14, image (448, 320) 8×32
    // units = 32×32 texels.
    #[test]
    fn palette_and_image_by_cba_and_tsb() {
        if crate::data::tests::no_data() {
            return;
        }
        let (cba, size) = match vol().edition() {
            Edition::Eu | Edition::Us => (0x7a5a, 16),
            Edition::Jp | Edition::Jp1 => (0x7f96, 32),
        };
        let (model, textures) = character("RIKIMARU");
        let polygon = textured(&model)
            .find(|p| p.texture.unwrap().clut == cba)
            .unwrap();
        let (key, _) = textures.resolve(polygon).unwrap();
        assert_eq!(
            key,
            TextureKey {
                image: Image::Tim(14),
                palette: Some((14, 0)),
            }
        );
        let (width, height, rgba) = textures.image(key);
        assert_eq!((width, height, rgba.len()), (size, size, size * size));
    }
}
