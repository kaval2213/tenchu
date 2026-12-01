//! The loading sign, shown while the game data loads: RUN's "Now Loading..." or, in Japan, the two
//! pictures MENU draws before it runs GAME.EXE.

use std::io;

use crate::data::{Data, Module};
use crate::edition::Video;
use crate::exe::{Exe, table};
use crate::tim::Tim;
use crate::vol::{context, invalid};

const LOADING_TIM_SIZE: usize = 0x1a8;

pub const LOADING_WIDTH: usize = 72;
pub const LOADING_HEIGHT: usize = 10;
/// Left, top on the canvas, by `Video`.
const LOADING_AT: [[f32; 2]; 2] = [[214.0, 234.0], [214.0, 217.0]];

/// Japan's: the picture and its left, top.
const JP_SIGNS: [(&str, [f32; 2]); 2] = [
    (r"DEMO\loading.tim", [220.0, 220.0]),
    (r"DEMO\load_ten.tim", [220.0, 190.0]),
];

/// The sign adds this to its level (u8) every field before drawing.
const STEP: f32 = 8.0;

pub struct Sign {
    /// Left, top on the canvas.
    pub at: [f32; 2],
    pub width: usize,
    pub height: usize,
    /// RGBA8, rows top to bottom.
    pub image: Vec<[u8; 4]>,
}

pub struct Loading {
    pub signs: Vec<Sign>,
    /// RUN's brightness saw (`level`); Japan's pictures keep 128.
    pub fades: bool,
}

impl Loading {
    /// `data` — the game data directory as the import writes it.
    pub fn new(data: &Data) -> io::Result<Self> {
        if data.edition().japan() {
            let mut vol = data.vol()?;
            let signs = (JP_SIGNS.iter())
                .map(|&(path, at)| {
                    let tim = vol.parse(path, Tim::parse)?;
                    Ok(Sign {
                        at,
                        width: tim.width,
                        height: tim.height,
                        image: tim.rgba(),
                    })
                })
                .collect::<io::Result<_>>()?;
            return Ok(Self {
                signs,
                fades: false,
            });
        }
        let image =
            image(&data.exe(Module::Run)?).map_err(|e| context(&data.exe_path(Module::Run), e))?;
        Ok(Self {
            signs: vec![Sign {
                at: data.edition().video().of(LOADING_AT),
                width: LOADING_WIDTH,
                height: LOADING_HEIGHT,
                image,
            }],
            fades: true,
        })
    }

    /// Texel multiplier (1.0 = 0x80) `time` seconds after the sign appears: its level, a saw from
    /// dark to almost twice the image's brightness every 32 fields of `video`.
    pub fn level(fades: bool, time: f32, video: Video) -> f32 {
        match fades {
            true => (time * video.fields_hz() as f32 * STEP) % 256.0 / 128.0,
            false => 1.0,
        }
    }
}

fn image(exe: &Exe) -> io::Result<Vec<[u8; 4]>> {
    let tim = Tim::parse(exe.bytes(
        table(exe.addrs().loading_tim, "loading_tim")?,
        LOADING_TIM_SIZE,
    )?)?;
    if (tim.width, tim.height) != (LOADING_WIDTH, LOADING_HEIGHT) {
        return Err(invalid(format!(
            "loading_tim: {}×{}, expected {LOADING_WIDTH}×{LOADING_HEIGHT}",
            tim.width, tim.height,
        )));
    }
    Ok(tim.rgba())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::tests::data;
    use crate::vol::tests::vol;

    #[test]
    fn the_sign_is_images_p_s_or_menu_s_pictures() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = data();
        let loading = Loading::new(&data).unwrap();
        if data.edition().japan() {
            let sizes = loading.signs.iter().map(|s| (s.at, s.width, s.height));
            assert_eq!(
                sizes.collect::<Vec<_>>(),
                [([220.0, 220.0], 72, 10), ([220.0, 190.0], 64, 30)],
            );
            assert!(!loading.fades);
            return;
        }
        let [sign] = &loading.signs[..] else {
            panic!("one sign");
        };
        assert_eq!(sign.image.len(), LOADING_WIDTH * LOADING_HEIGHT);
        let arc = vol().read(r"IMAGE\Images_P.Arc").unwrap();
        let entry = crate::tim::arc(&arc).unwrap()[0x2c];
        assert_eq!(entry.len(), LOADING_TIM_SIZE);
        // Only the VRAM places of the image and its CLUT differ.
        assert_eq!(sign.image, Tim::parse(entry).unwrap().rgba());
    }

    #[test]
    fn level_is_a_saw_of_32_vsyncs() {
        assert_eq!(Loading::level(true, 0.0, Video::Pal), 0.0);
        assert!((Loading::level(true, 1.0 / 50.0, Video::Pal) - 8.0 / 128.0).abs() < 1e-4);
        assert!((Loading::level(true, 31.99 / 50.0, Video::Pal) - 2.0).abs() < 0.01);
        assert!(Loading::level(true, 32.0 / 50.0, Video::Pal) < 1e-3);
        assert_eq!(Loading::level(false, 0.3, Video::Ntsc), 1.0);
    }
}
