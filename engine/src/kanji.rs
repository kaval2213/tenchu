//! Japan's Shift-JIS glyphs (the BIOS font's), drawn from Shinonome 16 into `kanji.bin`.

static GLYPHS: &[u8] = include_bytes!("kanji.bin");

/// The runs of codes the BIOS font holds: signs and kana, JIS level 1.
const RANGES: [(u16, u16); 2] = [(0x8140, 0x84be), (0x889f, 0x9872)];
/// Trails a lead byte has: 0x40..=0xFC without 0x7F.
const TRAILS: usize = 188;
pub const ROWS: usize = 15;
/// The glyphs, by their slots: the codes of the runs in order.
pub const COUNT: usize = GLYPHS.len() / (ROWS * 2);
/// The signs of a scene's line at most.
const LINE: usize = 16;

/// `sjis`'s 15 rows of 16 dots, the high bit leftmost; a code of these runs the font lacks is
/// blank.
pub fn glyph(sjis: u16) -> Option<[u16; ROWS]> {
    slot(sjis).map(rows)
}

/// The glyph's place among all of them; none out of the runs.
pub fn slot(sjis: u16) -> Option<usize> {
    let mut slot = 0;
    for (first, last) in RANGES {
        if (first..=last).contains(&sjis) {
            return Some(slot + (position(sjis)? - position(first)?));
        }
        slot += position(last)? - position(first)? + 1;
    }
    None
}

/// The rows of the glyph at `slot` (below [`COUNT`]).
pub fn rows(slot: usize) -> [u16; ROWS] {
    let bytes = &GLYPHS[slot * ROWS * 2..][..ROWS * 2];
    std::array::from_fn(|y| u16::from_be_bytes([bytes[y * 2], bytes[y * 2 + 1]]))
}

/// The slots of a scene's line, side by side — of its first 16 codes (by twos), those with a glyph.
pub fn line(text: &[u8]) -> Vec<usize> {
    (text.chunks(2).take(LINE))
        .filter_map(|pair| {
            slot(u16::from_be_bytes([
                pair[0],
                pair.get(1).copied().unwrap_or(0),
            ]))
        })
        .collect()
}

/// The code's place among all with a valid trail from lead 0x81.
fn position(sjis: u16) -> Option<usize> {
    let [lead, trail] = sjis.to_be_bytes();
    let trail = match trail {
        0x40..=0x7e => trail - 0x40,
        0x80..=0xfc => trail - 0x41,
        _ => return None,
    };
    Some(usize::from(lead - 0x81) * TRAILS + usize::from(trail))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edition::Edition;

    #[test]
    fn codes_outside_the_runs_have_none() {
        for sjis in [
            0x813f, 0x817f, 0x81fd, 0x84bf, 0x8740, 0x889e, 0x9873, 0x0041,
        ] {
            assert_eq!(glyph(sjis), None, "{sjis:#x}");
        }
        assert_eq!(glyph(0x8140), Some([0; ROWS]), "the space");
        assert!(inked(0x84be) && inked(0x9872), "the runs' last codes");
        assert_eq!(
            GLYPHS.len(),
            3655 * ROWS * 2,
            "690 signs and kana, 2965 of level 1"
        );
    }

    /// A line's codes without a glyph take no place; past 16 codes the line is cut.
    #[test]
    fn a_line_holds_16_signs_with_glyphs() {
        let ten = slot(0x9356).unwrap();
        assert_eq!(
            line(&[0x93, 0x56, 0x00, 0x41, 0x93, 0x56, 0x93]),
            [ten, ten]
        );
        assert_eq!(line(&[0x93, 0x56].repeat(20)).len(), 16);
    }

    /// 天 (0x9356): the font's blank top row is the one dropped, its top bar of 15 dots stays.
    #[test]
    fn ten_keeps_its_top_bar() {
        assert_eq!(glyph(0x9356).unwrap()[0], 0x7fff);
    }

    /// A glyph of dots, or the space.
    fn inked(sjis: u16) -> bool {
        glyph(sjis).is_some_and(|g| (sjis == 0x8140) || (g != [0; ROWS]))
    }

    /// The lines of every scene of Japan's `ANIM\STAGE<n><c>.CAD`, by twos as the original reads
    /// them.
    #[test]
    fn every_scene_line_has_its_glyphs() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = crate::vol::tests::vol();
        if !matches!(vol.edition(), Edition::Jp | Edition::Jp1) {
            return;
        }
        let video = vol.edition().video();
        let mut signs = 0;
        for n in 0..=9 {
            for c in ['R', 'A'] {
                let path = format!(r"ANIM\STAGE{n}{c}.CAD");
                let scenes = crate::cad::Scenes::parse(&vol.read(&path).unwrap(), video).unwrap();
                for command in &scenes.list {
                    if let crate::cad::Command::Text(line) = command {
                        for pair in line.chunks(2) {
                            let sjis = u16::from_be_bytes([pair[0], pair[1]]);
                            assert!(inked(sjis), "{path}: {sjis:#x}");
                            signs += 1;
                        }
                    }
                }
            }
        }
        assert!(signs > 0);
    }

    /// The 68 signs of the memory card's messages.
    #[test]
    fn every_card_message_sign_has_a_glyph() {
        const SIGNS: [u16; 68] = [
            0x8140, 0x815b, 0x815e, 0x82a2, 0x82a6, 0x82a9, 0x82aa, 0x82ab, 0x82ad, 0x82b1, 0x82b3,
            0x82b5, 0x82b7, 0x82b9, 0x82bd, 0x82c4, 0x82c5, 0x82c6, 0x82c8, 0x82c9, 0x82cc, 0x82cd,
            0x82dc, 0x82dd, 0x82e6, 0x82e8, 0x82e9, 0x82ea, 0x82eb, 0x82f0, 0x82f1, 0x8346, 0x8348,
            0x834a, 0x834e, 0x8351, 0x835a, 0x835e, 0x8360, 0x8362, 0x8366, 0x8367, 0x8368, 0x8374,
            0x8375, 0x837d, 0x8380, 0x8381, 0x8382, 0x838a, 0x88c8, 0x89ba, 0x89f3, 0x8aae, 0x8bf3,
            0x8d9e, 0x8db7, 0x8f91, 0x8fe3, 0x914f, 0x91ab, 0x9286, 0x93c7, 0x94b2, 0x96b3, 0x9765,
            0x97b9, 0x97ca,
        ];
        for sjis in SIGNS {
            assert!(inked(sjis), "{sjis:#x}");
        }
    }
}
