//! The game over's background and lines fading in by frames; × continues the stage, Start or 90
//! seconds go to the menu, both through the fade out.

use std::io;

use glam::IVec2;

use crate::data::Data;
use crate::edition::Video;
use crate::effect::Blend;
use crate::hud::Sprite;
use crate::pad::{PAD_CROSS, PAD_START, pressed};
use crate::results::{FULL, Next, Screen, fade_share};
use crate::save::{AYAME, Save};
use crate::sound::{self, Sound};
use crate::tim::{self, Tim};

mod jp;

/// Then `r` or `a` by the character: the background, then the lines.
const BACKGROUNDS: [&str; 3] = ["Gov_e_", "Gov_f_", "Gov_i_"];
const US_BACKGROUND: &str = "Gover_";
/// The title, then the help.
const SIGNS: [&str; 3] = ["Gov_e.Arc", "Gov_f.Arc", "Gov_i.Arc"];
const US_SIGNS: &str = "Gover.Arc";
/// `Results::images`.
const BACKGROUND_IMAGE: u8 = 0;
const LINE_IMAGES: u8 = 1;
const TITLE_IMAGE: u8 = 4;
const HELP_IMAGE: u8 = 5;
/// Fields from the end of the fade in when each line starts to show, `[PAL, NTSC]` ([`Video::of`]),
/// and its y.
const LINES: [([u32; 2], i32); 3] = [([234, 281], 0), ([292, 351], 20), ([351, 421], 40)];
const TITLE_SINCE: [u32; 2] = [63, 76];
const TITLE_Y: [i32; 2] = [-48, -40];
/// From then the help shows and × continues.
const HELP_SINCE: [u32; 2] = [476, 571];
const HELP_Y: i32 = 95;
/// From then the screen goes to the menu by itself, by `Video::hz` (`90 * FRAME_HZ`).
const TIMEOUT_SECONDS: u32 = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    FadeIn,
    /// The lines fade in by `frame`.
    Text,
    /// × skipped the fading in.
    Shown,
    /// The fade out to the pick.
    Leave(Next),
}

/// The game over of `data`'s edition: [`GameOver::new`] or Japan's.
pub fn screen(data: &Data, save: &Save) -> io::Result<Box<dyn Screen<Pick = Next>>> {
    Ok(match data.edition().japan() {
        true => Box::new(jp::GameOver::new(data, save)?),
        false => Box::new(GameOver::new(data, save)?),
    })
}

pub struct GameOver {
    /// The background, the lines, the title, the help; `Sprite::image` indexes them.
    pub images: Vec<Tim>,
    state: State,
    /// The fade's: the share of white subtracted, by 128.
    level: i16,
    /// Fields since the fade in ended.
    frame: u32,
    prev: u16,
    video: Video,
    sound: Sound,
}

impl GameOver {
    /// In `save`'s language, of its character.
    pub fn new(data: &Data, save: &Save) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let mut images = Vec::new();
        let chara = if save.chara == AYAME { 'a' } else { 'r' };
        let edition = data.edition();
        let background = edition.by_language(save.language, BACKGROUNDS, US_BACKGROUND);
        let background = format!("{background}{chara}.Arc");
        let signs = edition.by_language(save.language, SIGNS, US_SIGNS);
        for (name, count) in [(&*background, 4), (signs, 2)] {
            let path = &format!(r"DEMO\{name}");
            images.extend(tim::arc_images(&mut vol, path, count)?);
        }
        let mut sound = Sound::xa_only(data)?;
        sound.play_music(sound::MUSIC_GAME_OVER, false);
        Ok(Self {
            images,
            state: State::FadeIn,
            level: FULL,
            frame: 0,
            prev: 0,
            video: edition.video(),
            sound,
        })
    }

    /// An iteration of `GameOver`'s loop: a field.
    fn field(&mut self, cur: u16) -> Option<Next> {
        self.frame += 1;
        match self.state {
            State::FadeIn => {
                self.level -= 2;
                if self.level <= 0 {
                    self.level = 0;
                    self.state = State::Text;
                    self.frame = 0;
                }
            }
            State::Text | State::Shown => {
                let pressed = pressed(cur, &mut self.prev);
                if (self.state == State::Text) && (self.frame < self.video.of(HELP_SINCE)) {
                    if pressed & PAD_CROSS != 0 {
                        self.state = State::Shown;
                    }
                    return None;
                }
                if pressed & PAD_CROSS != 0 {
                    self.state = State::Leave(Next::Retry);
                }
                if (pressed & PAD_START != 0) || (self.frame >= TIMEOUT_SECONDS * self.video.hz()) {
                    self.state = State::Leave(Next::Menu);
                }
            }
            State::Leave(next) => {
                self.level += 4;
                if self.level >= FULL {
                    return Some(next);
                }
            }
        }
        None
    }

    /// The brightness of what shows from `since`, if it shows: one more each field up to 128.
    fn shade(&self, since: u32) -> Option<u8> {
        match self.state {
            State::Shown => Some(FULL as u8),
            State::Text if self.frame >= since => Some((self.frame + 1 - since).min(128) as u8),
            _ => None,
        }
    }
}

impl Screen for GameOver {
    type Pick = Next;

    /// A tick with the buttons `cur`: two fields; × continues (`Next::Retry`), Start the menu.
    fn frame(&mut self, cur: u16) -> Option<Next> {
        self.field(cur).or_else(|| self.field(cur))
    }

    fn sprites(&self) -> Vec<Sprite> {
        let sign = |image, (since, y), blend| {
            (self.shade(self.video.of(since))).map(|shade| Sprite {
                color: [shade; 3],
                ..Sprite::new(image, IVec2::new(0, y), blend)
            })
        };
        let lines = LINES.into_iter().enumerate();
        let mut sprites = vec![Sprite::new(BACKGROUND_IMAGE, IVec2::ZERO, Blend::Opaque)];
        sprites.extend(lines.filter_map(|(i, line)| sign(LINE_IMAGES + i as u8, line, Blend::Add)));
        // Opaque at 128 from the start.
        sprites.extend(
            sign(HELP_IMAGE, (HELP_SINCE, HELP_Y), Blend::Opaque).map(|s| Sprite {
                color: [FULL as u8; 3],
                ..s
            }),
        );
        let title_y = self.video.of(TITLE_Y);
        sprites.extend(sign(TITLE_IMAGE, (TITLE_SINCE, title_y), Blend::Add));
        sprites
    }

    /// Only the subtraction: the level never drops under 0, and the addition at 0 adds nothing.
    fn fade(&self) -> f32 {
        fade_share(self.level)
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

    fn shades(g: &GameOver) -> Vec<(u8, u8)> {
        g.sprites().iter().map(|s| (s.image, s.color[0])).collect()
    }

    /// 32 ticks of the fade in (2 a field), the title from field 63 (NTSC 76), the lines from
    /// 234/292/351 (281/…), each one brighter a field; × before the help shows all, the next ×
    /// fades out in 16 ticks (4 a field) to the same stage.
    #[test]
    fn the_lines_fade_in_by_fields_and_cross_continues() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::data().edition().japan() {
            return;
        }
        let mut g = GameOver::new(&crate::data::tests::data(), &Save::default()).unwrap();
        let v = g.video;
        assert_eq!(g.images.len(), 6);
        assert_eq!(g.fade(), 1.0);
        for _ in 0..31 {
            assert_eq!(g.frame(PAD_CROSS), None);
        }
        assert_eq!(g.fade(), 4.0 / 128.0);
        assert_eq!(g.frame(0), None);
        assert_eq!((g.state, g.fade(), g.frame), (State::Text, 0.0, 0));
        // Fields 1..=64: the title from 63 at 1, 2; not yet at NTSC.
        for _ in 0..32 {
            g.frame(0);
        }
        let title = v.pick(vec![(TITLE_IMAGE, 2)], vec![]);
        assert_eq!(shades(&g), [vec![(BACKGROUND_IMAGE, 128)], title].concat());
        // To field 240: the title at 128, the first line from 234 at 7; not yet at NTSC.
        for _ in 0..88 {
            g.frame(0);
        }
        let line = v.pick(vec![(LINE_IMAGES, 7)], vec![]);
        assert_eq!(
            shades(&g),
            [
                vec![(BACKGROUND_IMAGE, 128)],
                line,
                vec![(TITLE_IMAGE, 128)],
            ]
            .concat()
        );
        assert_eq!(g.frame(PAD_CROSS), None);
        assert_eq!(g.state, State::Shown);
        assert_eq!(shades(&g).len(), 6);
        // Held, not pressed again.
        assert_eq!(g.frame(PAD_CROSS), None);
        assert_eq!(g.frame(0), None);
        assert_eq!(g.frame(PAD_CROSS), None);
        assert_eq!(g.state, State::Leave(Next::Retry));
        assert_eq!(shades(&g), [(BACKGROUND_IMAGE, 128)]);
        for _ in 0..15 {
            assert_eq!(g.frame(0), None);
        }
        assert_eq!(g.frame(0), Some(Next::Retry));
    }

    /// Before field 476 (NTSC 571) Start does nothing; from it the help shows and Start goes to the
    /// menu; untouched — at 90 seconds: field 2250 (2700).
    #[test]
    fn start_or_the_timeout_go_to_the_menu() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::data().edition().japan() {
            return;
        }
        let mut g = GameOver::new(&crate::data::tests::data(), &Save::default()).unwrap();
        let help = g.video.pick(476, 571);
        for _ in 0..32 + help / 2 - 1 {
            g.frame(0);
        }
        assert_eq!(g.frame, help / 2 * 2 - 2);
        assert_eq!(g.frame(PAD_START), None);
        assert_eq!(g.state, State::Text);
        assert_eq!(g.frame(0), None);
        assert!(shades(&g).contains(&(HELP_IMAGE, 128)));
        g.frame(PAD_START);
        assert_eq!(g.state, State::Leave(Next::Menu));

        let mut g = GameOver::new(&crate::data::tests::data(), &Save::default()).unwrap();
        let timeout = g.video.pick(2250, 2700);
        for _ in 0..32 + timeout / 2 - 1 {
            g.frame(0);
        }
        assert_eq!((g.frame, g.state), (timeout - 2, State::Text));
        g.frame(0);
        assert_eq!(g.state, State::Leave(Next::Menu));
    }
}
