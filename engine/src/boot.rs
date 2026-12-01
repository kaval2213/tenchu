//! Boot state (SLES): the warning screen fading in and out.

use std::io;

use crate::edition::Edition;
use crate::tim::Tim;
use crate::vol::{Vol, invalid};

pub const WARNING_WIDTH: usize = 640;
pub const WARNING_HEIGHT: usize = 240;
/// The warning shows the TIM from this row.
const WARNING_TOP: usize = 8;

/// The fade loop's passes per tick: every other pass skips the wait, two passes a field at 50 Hz.
const PASSES_PER_TICK: f32 = 4.0;
/// The level of the warning's fade at full white, and its change per pass.
const WHITE: f32 = 128.0;
const STEP: f32 = 2.0;
const FADE_PASSES: f32 = WHITE / STEP;
/// Passes at level 0: the fade leaves the hold once its counter exceeds its wait, 400.
const HOLD_PASSES: f32 = 401.0;

pub struct Boot {
    /// RGBA8, `WARNING_WIDTH` × `WARNING_HEIGHT`, rows top to bottom.
    pub warning: Vec<[u8; 4]>,
}

impl Boot {
    /// `None` — USA's and Japan's: USA's launch starts with the movies, Japan's with its title
    /// (`title::jp`).
    pub fn new(vol: &mut Vol) -> io::Result<Option<Self>> {
        if vol.edition() != Edition::Eu {
            return Ok(None);
        }
        let path = r"DEMO\start\warn.tim";
        let tim = Tim::parse(&vol.read(path)?)?;
        let rows = WARNING_TOP..WARNING_TOP + WARNING_HEIGHT;
        if (tim.width != WARNING_WIDTH) || (tim.height < rows.end) {
            return Err(invalid(format!(
                "{path}: {}×{}, expected {WARNING_WIDTH} wide and {} high",
                tim.width, tim.height, rows.end,
            )));
        }
        let warning = tim.rgba()[rows.start * WARNING_WIDTH..rows.end * WARNING_WIDTH].to_vec();
        Ok(Some(Self { warning }))
    }

    /// Share of white subtracted from the warning (B−F) `time` ticks after Boot starts; `None` once
    /// it is over.
    pub fn fade(time: f32) -> Option<f32> {
        let pass = time * PASSES_PER_TICK;
        let level = if pass < FADE_PASSES {
            WHITE - STEP * pass
        } else if pass < FADE_PASSES + HOLD_PASSES {
            0.0
        } else if pass < 2.0 * FADE_PASSES + HOLD_PASSES {
            STEP * (pass - FADE_PASSES - HOLD_PASSES)
        } else {
            return None;
        };
        Some(level / WHITE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vol::tests::vol;

    /// The fade's levels, pass by pass.
    fn original_levels() -> Vec<i32> {
        let (mut levels, mut level, mut state, mut n) = (Vec::new(), 0x80, 0, 0);
        while state != 3 {
            levels.push(level);
            match state {
                0 => {
                    level -= 2;
                    if level <= 0 {
                        (level, state, n) = (0, 1, 0);
                    }
                }
                1 => {
                    n += 1;
                    if 400 < n {
                        state = 2;
                    }
                }
                _ => {
                    level += 2;
                    if level >= 0x80 {
                        (level, state) = (0x80, 3);
                    }
                }
            }
        }
        levels
    }

    #[test]
    fn fade_follows_original_passes() {
        let levels = original_levels();
        assert_eq!(levels.len(), 529);
        for (pass, &level) in levels.iter().enumerate() {
            let time = pass as f32 / PASSES_PER_TICK;
            assert_eq!(Boot::fade(time), Some(level as f32 / WHITE), "pass {pass}");
        }
        assert_eq!(Boot::fade(levels.len() as f32 / PASSES_PER_TICK), None);
    }

    #[test]
    fn only_eu_has_a_warning() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let warning = Boot::new(&mut vol).unwrap();
        assert_eq!(warning.is_some(), vol.edition() == Edition::Eu);
    }
}
