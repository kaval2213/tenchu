//! The stage's background and its text running right in 16-pixel columns, from the fade in to the
//! fade out at × or Start. Japan's is the start of its item select: ○ ends it.

use std::io;

use glam::IVec2;

use crate::data::Data;
use crate::edition::Edition;
use crate::effect::Blend;
use crate::hud::Sprite;
use crate::pad::{PAD_CIRCLE, PAD_CROSS, PAD_SELECT, PAD_START, pressed};
use crate::results::{FULL, Next, Screen};
use crate::save::Save;
use crate::sound::Sound;
use crate::stage::Stage;
use crate::tim::Tim;

/// By language and stage: the music, the delay (fields from the music's start to the text's), the
/// text's speed (256ths of a pixel a field).
const BRIEFINGS: [[(u8, i16, i16); 11]; 3] = [
    [
        (0x10, 125, 116),
        (0x11, 125, 128),
        (0x12, 125, 159),
        (0x13, 75, 150),
        (0x14, 275, 117),
        (0x15, 275, 127),
        (0x16, 200, 99),
        (0x17, 175, 134),
        (0, 0, 0),
        (0x1c, 175, 108),
        (0x1d, 175, 100),
    ],
    [
        (0x1f, 50, 99),
        (0x20, 50, 109),
        (0x21, 50, 139),
        (0x22, 75, 141),
        (0x23, 100, 139),
        (0x24, 145, 138),
        (0x25, 185, 108),
        (0x26, 220, 140),
        (0, 0, 0),
        (0x27, 185, 110),
        (0x28, 40, 92),
    ],
    [
        (0x29, 55, 108),
        (0x2a, 60, 120),
        (0x2b, 75, 148),
        (0x2c, 35, 142),
        (0x2d, 230, 129),
        (0x2e, 230, 132),
        (0x2f, 225, 110),
        (0x30, 115, 126),
        (0, 0, 0),
        (0x31, 160, 103),
        (0x32, 185, 102),
    ],
];
/// USA's one language's, by NTSC fields.
const US_BRIEFINGS: [(u8, i16, i16); 11] = [
    (0x10, 150, 97),
    (0x11, 150, 107),
    (0x12, 150, 133),
    (0x13, 90, 125),
    (0x14, 330, 98),
    (0x15, 330, 106),
    (0x16, 240, 83),
    (0x17, 210, 112),
    (0, 0, 0),
    (0x1c, 210, 90),
    (0x1d, 210, 84),
];
/// Japan's delay (fields from the music's start to the text's) and speed.
const JP_BRIEFINGS: [(i16, i16); 8] = [
    (241, 77),
    (206, 64),
    (10, 66),
    (178, 76),
    (96, 84),
    (330, 72),
    (2, 72),
    (714, 72),
];
/// Japan's music of a stage: its number past the stage's index.
const JP_MUSIC: usize = 16;
/// Japan's sectors of the music left at which the text fades out, but in the cave.
const JP_MUSIC_END: i32 = 151;
/// Japan's fade at the start.
const JP_DARK: i16 = 248;
/// `Briefing::images`.
const BACKGROUND_IMAGE: u8 = 0;
const TEXT_IMAGE: u8 = 1;
const TEXT_Y: i32 = -90;
/// The text's column: 16 pixels of the image, a column every 32 pixels on the screen.
const COLUMN: i32 = 16;
/// The darkening's full black.
const DARK: i16 = 0xFF;
/// The fade's step a field.
const FADE: i16 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Until the fade in ends; then the music starts.
    FadeIn,
    /// Until the music plays.
    Music,
    /// The fields of the delay so far.
    Delay(i16),
    /// The text runs.
    Scroll,
}

pub struct Briefing {
    /// The background, the text; `Sprite::image` indexes them.
    pub images: Vec<Tim>,
    music: usize,
    delay: i16,
    speed: i32,
    state: State,
    /// USA's text fades out once it has run off the screen.
    edition: Edition,
    stage: Stage,
    /// What the darkening subtracts, up to `DARK`.
    dark: i16,
    /// The step of `dark` a field; Japan's fades out while it is `FADE`.
    fade: i16,
    /// The text's right end, 256ths of a pixel.
    scroll: i32,
    /// The right end the last field drew the text at, in pixels.
    drawn: Option<i32>,
    prev: u16,
    sound: Sound,
}

impl Briefing {
    /// Of `save`'s stage in its language; the training has none.
    pub fn new(data: &Data, save: &Save) -> io::Result<Option<Self>> {
        if save.stage == Stage::Tanren {
            return Ok(None);
        }
        let (index, language) = (save.stage.index(data.edition()), save.language);
        let mut vol = data.vol()?;
        let mut images = Vec::new();
        for name in [
            // PAL's backgrounds are their own.
            format!(
                "st{:03}{}.tim",
                index + 1,
                data.edition().video().pick("p", "")
            ),
            format!("mojo{}.tim", index + 1),
        ] {
            let path = format!(r"DEMO\{name}");
            images.push(vol.parse(&path, Tim::parse)?);
        }
        let edition = data.edition();
        let ((music, delay, speed), dark) = match edition.japan() {
            true => {
                let (wait, speed) = JP_BRIEFINGS[index];
                let chara = match save.stage {
                    Stage::Castle | Stage::Yamijou => save.chara * 2,
                    _ => 0,
                };
                ((index + JP_MUSIC + chara, wait, speed), JP_DARK)
            }
            false => {
                let (music, delay, speed) =
                    edition.by_language(language, BRIEFINGS, US_BRIEFINGS)[index];
                ((music.into(), delay, speed), DARK - 1)
            }
        };
        Ok(Some(Self {
            images,
            music,
            delay,
            speed: speed.into(),
            state: State::FadeIn,
            edition,
            stage: save.stage,
            dark,
            fade: -FADE,
            scroll: -160 * 256,
            drawn: None,
            prev: u16::MAX,
            sound: Sound::xa_only(data)?,
        }))
    }

    /// An iteration of `Briefing`'s loop: a 50 Hz field after the music's poll.
    fn field(&mut self, cur: u16) -> Option<Next> {
        if self.edition.japan() {
            return self.field_jp(cur);
        }
        self.sound.xa.field();
        let pressed = pressed(cur, &mut self.prev);
        if pressed & (PAD_START | PAD_CROSS) != 0 {
            self.fade = FADE;
        }
        if cur & (PAD_START | PAD_SELECT) == (PAD_START | PAD_SELECT) {
            return Some(Next::Menu);
        }
        if self.dark >= DARK {
            return Some(Next::Next);
        }
        self.drawn = None;
        match self.state {
            State::FadeIn if self.dark == 0 => {
                self.sound.play_music(self.music, false);
                self.state = State::Music;
            }
            State::FadeIn => {}
            State::Music if self.sound.xa.tell().is_some_and(|t| t > 0) => {
                self.state = State::Delay(0)
            }
            State::Music => {}
            State::Delay(i) if self.delay < i => self.state = State::Scroll,
            State::Delay(i) => self.state = State::Delay(i + 1),
            State::Scroll => {
                let top = self.scroll / 256;
                self.drawn = Some(top);
                if (self.edition == Edition::Us) && (top == self.off_screen()) {
                    self.fade = FADE;
                }
                // The drive no longer reading: the music has ended.
                if self.sound.xa.tell().is_none() {
                    self.fade = FADE;
                }
                self.scroll += self.speed;
            }
        }
        self.dark = (self.dark + self.fade).clamp(0, DARK);
        None
    }

    /// Japan's: from 248 the fade in (○ ends it at once), a field, the music, its position past 0,
    /// `delay` fields (○ fades out, but their end stops that), then the text until ○, its end, the
    /// music's last 151 sectors or, in the cave, its right end at `pw * 8 + 88`; then the fade out.
    fn field_jp(&mut self, cur: u16) -> Option<Next> {
        self.sound.xa.field();
        let circle = pressed(cur, &mut self.prev) & PAD_CIRCLE != 0;
        if cur & (PAD_START | PAD_SELECT) == (PAD_START | PAD_SELECT) {
            return Some(Next::Menu);
        }
        if self.dark >= DARK {
            return Some(Next::Next);
        }
        self.drawn = None;
        let fading = self.fade > 0;
        match self.state {
            State::FadeIn if circle => return Some(Next::Next),
            State::FadeIn if self.dark == 0 => {
                self.sound.play_music(self.music, false);
                self.state = State::Music;
            }
            State::FadeIn => self.dark = (self.dark - FADE).max(0),
            State::Music if self.sound.xa.tell().is_some_and(|t| t > 0) => {
                self.state = State::Delay(0)
            }
            State::Music => {}
            State::Delay(i) => {
                if circle {
                    self.fade = FADE;
                }
                if self.fade > 0 {
                    self.dark = (self.dark + FADE).min(DARK);
                }
                if (self.dark < DARK) && (i + 1 == self.delay) {
                    // Rev 1 keeps ○'s fade into the text.
                    if self.edition != Edition::Jp1 {
                        (self.fade, self.dark) = (-FADE, 0);
                    }
                    self.state = State::Scroll;
                } else {
                    self.state = State::Delay(i + 1);
                }
            }
            State::Scroll => {
                let top = self.scroll >> 8;
                self.drawn = Some(top);
                let width = self.images[usize::from(TEXT_IMAGE)].width as i32;
                let music_end = match self.stage {
                    Stage::Cave => top == width * 2 + 88,
                    _ => self.sound.xa.remain() < JP_MUSIC_END,
                };
                if fading {
                    self.dark = (self.dark + FADE).min(DARK);
                } else if circle || (top == self.off_screen()) || music_end {
                    self.fade = FADE;
                }
                self.scroll += self.speed;
            }
        }
        None
    }

    /// `pw * 8 + 152`: the right end at which the text's left end is past the screen's right fade.
    fn off_screen(&self) -> i32 {
        self.images[usize::from(TEXT_IMAGE)].width as i32 * 2 + 152
    }
}

/// A column's brightness at `x`: it fades in over the screen's left 40 pixels and out over the
/// right ones.
fn shade(x: i32) -> u8 {
    match x {
        ..-160 => 0,
        -160..-120 => ((x + 160) * 3) as u8,
        161.. => 0,
        121..=160 => ((160 - x) * 3) as u8,
        _ => FULL as u8,
    }
}

impl Screen for Briefing {
    type Pick = Next;

    /// A tick with the buttons `cur`: two fields; `Next::Next` plays the stage, Start + Select
    /// `Next::Menu`.
    fn frame(&mut self, cur: u16) -> Option<Next> {
        self.field(cur).or_else(|| self.field(cur))
    }

    fn sprites(&self) -> Vec<Sprite> {
        let mut sprites = vec![Sprite::new(BACKGROUND_IMAGE, IVec2::ZERO, Blend::Opaque)];
        let Some(top) = self.drawn else {
            return sprites;
        };
        let width = self.images[usize::from(TEXT_IMAGE)].width as i32;
        sprites.extend(
            (0..=width - COLUMN)
                .rev()
                .step_by(COLUMN as usize)
                .map(|u| {
                    let x = top - (width - u) * 2;
                    Sprite {
                        u,
                        w: Some(COLUMN),
                        pivot: Some(IVec2::ZERO),
                        color: [shade(x); 3],
                        ..Sprite::new(TEXT_IMAGE, IVec2::new(x - 8, TEXT_Y), Blend::Add)
                    }
                }),
        );
        sprites
    }

    fn fade(&self) -> f32 {
        f32::from(self.dark) / f32::from(DARK)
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
    use crate::sound::{Command, MAX_VOLUME};

    /// EU's or USA's; Japan's are `japan`'s.
    fn akindo() -> Option<Briefing> {
        let data = crate::data::tests::data();
        (!data.edition().japan()).then(|| Briefing::new(&data, &Save::default()).unwrap().unwrap())
    }

    fn columns(b: &Briefing) -> Vec<(i32, i32, u8)> {
        b.sprites()[1..]
            .iter()
            .map(|s| (s.at.x, s.u, s.color[0]))
            .collect()
    }

    /// The fade in's 32 fields, the music from the 33rd, its position past 0 34 fields later, 127
    /// of akindo's delay of 125; then the text's right end runs from −160 by 116/256 a field, its
    /// columns 32 pixels apart, darker at the edges, until the music ends.
    #[test]
    fn the_text_runs_by_the_speed_after_the_delay() {
        if crate::data::tests::no_data() {
            return;
        }
        assert!(
            Briefing::new(
                &crate::data::tests::data(),
                &crate::save::tests::save(Stage::Tanren, 0)
            )
            .unwrap()
            .is_none()
        );
        let Some(mut b) = akindo() else {
            return;
        };
        let edition = crate::data::tests::data().edition();
        let (_, delay, speed) = edition.by_language(0, BRIEFINGS, US_BRIEFINGS)[0];
        assert_eq!((b.delay, b.speed), (delay, i32::from(speed)));
        // The run below is by EU's numbers and end.
        (b.delay, b.speed, b.edition) = (125, 116, Edition::Eu);
        assert_eq!(b.images[1].width, 336);
        for _ in 0..16 {
            assert_eq!(b.frame(0), None);
        }
        assert_eq!((b.dark, b.state), (0, State::FadeIn));
        for _ in 0..17 {
            b.frame(0);
        }
        assert_eq!(b.state, State::Music);
        assert!(matches!(
            b.sound().commands[..],
            [
                Command::Master(MAX_VOLUME),
                Command::XaPlay { looping: false, .. }
            ]
        ));
        b.frame(0);
        assert_eq!(b.state, State::Delay(1));
        for _ in 0..63 {
            b.frame(0);
        }
        assert_eq!((b.state, b.drawn), (State::Scroll, None));
        b.frame(0);
        assert_eq!((b.state, b.drawn), (State::Scroll, Some(-159)));
        assert_eq!(b.sprites().len(), 1 + 21);
        for _ in 0..100 {
            b.frame(0);
        }
        // (−160 · 256 + 201 · 116) / 256.
        assert_eq!(b.drawn, Some(-68));
        assert_eq!(
            columns(&b)[..3],
            [(-108, 320, 128), (-140, 304, 84), (-172, 288, 0)]
        );
        // The head passes the end 24 fields and its sectors' after the music's start, the next poll
        // learns it, then the fade out.
        let music = &b.sound.tracks.music[usize::from(BRIEFINGS[0][0].0)];
        let sectors = music.end - music.start;
        let past = 33 + 24 + sectors * edition.video().fields_hz() / crate::xa::SECTORS_PER_SECOND;
        let mut fields = 2 * (16 + 17 + 1 + 63 + 1 + 100);
        while b.frame(0).is_none() {
            fields += 2;
        }
        assert!(
            (past + 32..past + 32 + 11 + 2).contains(&fields),
            "{past} {fields}"
        );
    }

    /// USA's text fades out when it has run off the screen, the music still playing; EU's goes on
    /// to the music's end.
    #[test]
    fn the_us_text_fades_out_off_the_screen() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut b) = akindo() else {
            return;
        };
        while b.state != State::Scroll {
            b.frame(0);
        }
        b.scroll = b.off_screen() * 256;
        b.field(0);
        assert!(b.sound.xa.tell().is_some());
        let fade = match b.edition {
            Edition::Us => FADE,
            Edition::Eu | Edition::Jp | Edition::Jp1 => -FADE,
        };
        assert_eq!(b.fade, fade);
    }

    fn japan(stage: Stage) -> Option<Briefing> {
        let data = crate::data::tests::data();
        let save = crate::save::tests::save(stage, 0);
        (data.edition().japan()).then(|| Briefing::new(&data, &save).unwrap().unwrap())
    }

    /// Japan's: the fade in's 31 fields from 248, a field, the music, its position past 0, akindo's
    /// 241 fields; then the text's right end runs from −160 by 77/256 a field.
    #[test]
    fn japan_s_text_runs_after_its_wait() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut b) = japan(Stage::Akindo) else {
            return;
        };
        assert_eq!((b.music, b.delay, b.speed), (16, 241, 77));
        for _ in 0..31 {
            assert_eq!(b.field(0), None);
        }
        assert_eq!((b.dark, b.state), (0, State::FadeIn));
        b.field(0);
        assert_eq!(b.state, State::Music);
        assert!(matches!(
            b.sound().commands[..],
            [
                Command::Master(MAX_VOLUME),
                Command::XaPlay { looping: false, .. }
            ]
        ));
        while b.state == State::Music {
            b.field(0);
        }
        for _ in 0..241 {
            assert_eq!(b.drawn, None);
            b.field(0);
        }
        assert_eq!(b.state, State::Scroll);
        b.field(0);
        assert_eq!(b.drawn, Some(-160));
        for _ in 0..100 {
            b.field(0);
        }
        // (−160 · 256 + 100 · 77) >> 8.
        assert_eq!(b.drawn, Some(-130));
        assert!(b.fade < 0, "the music plays on");
    }

    /// ○ in the fade in ends it at once; in the wait it fades out, but the wait's end stops that —
    /// not Rev 1's.
    #[test]
    fn japan_s_circle_skips_or_fades() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut b) = japan(Stage::Akindo) else {
            return;
        };
        assert_eq!(b.field(PAD_CIRCLE), None, "held from before");
        b.field(0);
        assert_eq!(b.field(PAD_CIRCLE), Some(Next::Next));

        let mut b = japan(Stage::Akindo).unwrap();
        (b.state, b.dark) = (State::Delay(b.delay - 3), 0);
        b.field(0);
        b.field(PAD_CIRCLE);
        assert_eq!(b.dark, FADE);
        b.field(0);
        let (dark, fade) = match b.edition {
            Edition::Jp1 => (FADE * 2, FADE),
            _ => (0, -FADE),
        };
        assert_eq!((b.state, b.dark, b.fade), (State::Scroll, dark, fade));
    }

    /// Japan's text fades out at the music's last sectors; in the cave, at its right end
    /// `pw * 8 + 88`.
    #[test]
    fn japan_s_text_ends_by_the_music_but_in_the_cave() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut b) = japan(Stage::Akindo) else {
            return;
        };
        (b.state, b.dark) = (State::Scroll, 0);
        b.field(0);
        assert_eq!(b.fade, FADE, "no music: none of it left");
        for _ in 0..32 {
            assert_eq!(b.field(0), None);
        }
        assert_eq!(b.field(0), Some(Next::Next));

        let mut b = japan(Stage::Cave).unwrap();
        (b.state, b.dark) = (State::Scroll, 0);
        b.field(0);
        assert!(b.fade < 0);
        let width = b.images[usize::from(TEXT_IMAGE)].width as i32;
        b.scroll = (width * 2 + 88) * 256;
        b.field(0);
        assert_eq!(b.fade, FADE);
    }

    /// × fades out in 32 fields to the stage; Start + Select goes to the menu at once.
    #[test]
    fn cross_fades_out_to_the_stage() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut b) = akindo() else {
            return;
        };
        for _ in 0..20 {
            b.frame(0);
        }
        assert_eq!(b.frame(PAD_CROSS), None);
        assert_eq!(b.fade(), 16.0 / 255.0);
        for _ in 0..15 {
            assert_eq!(b.frame(PAD_CROSS), None);
        }
        assert_eq!(b.fade(), 1.0);
        assert_eq!(b.frame(0), Some(Next::Next));

        let mut b = akindo().unwrap();
        assert_eq!(b.frame(PAD_START | PAD_SELECT), Some(Next::Menu));
    }

    /// The × held from the results is no press: only a new one fades out.
    #[test]
    fn held_cross_does_not_skip() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut b) = akindo() else {
            return;
        };
        for _ in 0..20 {
            assert_eq!(b.frame(PAD_CROSS), None);
        }
        assert_eq!(b.fade(), 0.0);
        b.frame(0);
        b.frame(PAD_CROSS);
        assert_eq!(b.fade(), 16.0 / 255.0);
    }
}
