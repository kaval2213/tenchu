//! Japan's game over: the character's background with no lines; ○ continues the stage, Start or
//! 1620 ticks go to the menu, both through the fill to black and two ticks of the loading signs.

use std::io;

use glam::IVec2;

use crate::data::Data;
use crate::effect::Blend;
use crate::hud::Sprite;
use crate::item_select::{FILL_FIELDS, fill_share};
use crate::pad::{PAD_CIRCLE, PAD_START, pressed};
use crate::results::{Next, Screen};
use crate::save::Save;
use crate::sound::{self, Sound};
use crate::tim::Tim;

/// By the character.
const BACKGROUNDS: [&str; 2] = [r"DEMO\GAMEOVE1.TIM", r"DEMO\GAMEOVER.TIM"];
/// The picture and its top left from the canvas's middle (212, 222 and 212, 192 on 320 × 240).
const SIGNS: [(&str, IVec2); 2] = [
    (r"DEMO\loading.tim", IVec2::new(212 - 160, 222 - 120)),
    (r"DEMO\load_ten.tim", IVec2::new(212 - 160, 192 - 120)),
];
const BACKGROUND_IMAGE: u8 = 0;
/// `n` from which the screen goes to the menu by itself.
const TIMEOUT: u32 = 1620;
/// Ticks after the press: the fill to black's fields two a tick, the black one's, then the signs'.
const FILL_TICKS: u8 = FILL_FIELDS / 2;
const SIGNS_FROM: u8 = FILL_TICKS + 2;
const SIGN_TICKS: u8 = 2;

pub(super) struct GameOver {
    /// The background, then the signs.
    images: Vec<Tim>,
    /// `n`: ticks shown.
    ticks: u32,
    /// Ticks since the press, and its pick.
    leaving: Option<(u8, Next)>,
    prev: u16,
    sound: Sound,
}

impl GameOver {
    pub(super) fn new(data: &Data, save: &Save) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let paths = [BACKGROUNDS[save.chara], SIGNS[0].0, SIGNS[1].0];
        let images = (paths.into_iter())
            .map(|path| vol.parse(path, Tim::parse))
            .collect::<io::Result<_>>()?;
        let mut sound = Sound::xa_only(data)?;
        sound.play_music(sound::MUSIC_GAME_OVER, false);
        Ok(Self {
            images,
            ticks: 0,
            leaving: None,
            // `prev` is not set: held at the start is no press.
            prev: u16::MAX,
            sound,
        })
    }
}

impl Screen for GameOver {
    type Pick = Next;

    /// A tick: two fields, the second with no press; ○ before Start.
    fn frame(&mut self, cur: u16) -> Option<Next> {
        if let Some((ticks, next)) = &mut self.leaving {
            *ticks += 1;
            return (*ticks == SIGNS_FROM + SIGN_TICKS).then_some(*next);
        }
        self.ticks += 1;
        let trig = pressed(cur, &mut self.prev);
        let next = if trig & PAD_CIRCLE != 0 {
            Next::Retry
        } else if (trig & PAD_START != 0) || (self.ticks >= TIMEOUT) {
            Next::Menu
        } else {
            return None;
        };
        self.leaving = Some((1, next));
        None
    }

    fn sprites(&self) -> Vec<Sprite> {
        vec![Sprite::new(BACKGROUND_IMAGE, IVec2::ZERO, Blend::Opaque)]
    }

    fn fade(&self) -> f32 {
        self.leaving
            .map_or(0.0, |(ticks, _)| fill_share(ticks.min(FILL_TICKS) * 2))
    }

    fn top(&self) -> Vec<Sprite> {
        match self.leaving {
            Some((ticks, _)) if ticks >= SIGNS_FROM => (SIGNS.iter().zip(1..))
                .map(|(&(_, at), image)| Sprite {
                    pivot: Some(IVec2::ZERO),
                    ..Sprite::new(image, at, Blend::Opaque)
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    fn images(&self) -> &[Tim] {
        &self.images
    }

    fn sound(&mut self) -> &mut Sound {
        &mut self.sound
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::AYAME;

    fn game_over(chara: usize) -> Option<GameOver> {
        let data = crate::data::tests::data();
        let edition = data.edition();
        if !edition.japan() {
            return None;
        }
        let save = Save {
            chara,
            ..Save::new(edition)
        };
        Some(GameOver::new(&data, &save).unwrap())
    }

    /// Held at the start is no press; ○ (with Start) fades to black in 16 ticks, a black tick, two
    /// of the signs, then the same stage.
    #[test]
    fn japan_s_circle_continues_through_the_signs() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut g) = game_over(AYAME) else {
            return;
        };
        assert_eq!((g.images[0].width, g.images[0].height), (320, 240));
        assert_eq!(g.frame(PAD_CIRCLE), None);
        assert_eq!(g.leaving, None);
        assert_eq!(g.frame(0), None);
        assert_eq!(g.frame(PAD_CIRCLE | PAD_START), None);
        assert_eq!(g.fade(), fill_share(2));
        for _ in 0..FILL_TICKS {
            assert_eq!(g.frame(0), None);
            assert!(g.top().is_empty());
        }
        assert_eq!(g.fade(), 1.0);
        assert_eq!(g.frame(0), None);
        let at: Vec<_> = g.top().iter().map(|s| (s.image, s.at)).collect();
        assert_eq!(at, [(1, IVec2::new(52, 102)), (2, IVec2::new(52, 72))]);
        assert_eq!(g.frame(0), None);
        assert_eq!(g.frame(PAD_CIRCLE), Some(Next::Retry));
    }

    /// Start or tick 1620 untouched go to the menu.
    #[test]
    fn japan_s_start_or_the_timeout_go_to_the_menu() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut g) = game_over(0) else {
            return;
        };
        g.frame(0);
        g.frame(PAD_START);
        assert_eq!(g.leaving, Some((1, Next::Menu)));

        let mut g = game_over(0).unwrap();
        for _ in 0..TIMEOUT - 1 {
            assert_eq!(g.frame(0), None);
        }
        assert_eq!(g.leaving, None);
        g.frame(0);
        assert_eq!(g.leaving, Some((1, Next::Menu)));
        for _ in 0..SIGNS_FROM + SIGN_TICKS - 2 {
            assert_eq!(g.frame(0), None);
        }
        assert_eq!(g.frame(0), Some(Next::Menu));
    }
}
