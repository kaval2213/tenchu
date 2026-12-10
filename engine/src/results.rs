//! The stage's and the training's results: the stage's tally and rank over the results' background
//! until ×, △ or Start; ENDING's: yamijou's, fading in and out, until × or Start.

use std::io;

use glam::{IVec2, Vec2};

use crate::data::Data;
use crate::edition::Video;
use crate::effect::Blend;
use crate::event::{Rank, Tally};
use crate::hud::Sprite;
use crate::human::ai::{rcos, rsin};
use crate::human::item;
use crate::pad::{PAD_CROSS, PAD_START, PAD_TRIANGLE, pressed};
use crate::save::{BEST_RANK, BONUS_ITEMS, RECORDS, Save, TrainingRecord};
use crate::sound::{self, Sound};
use crate::stage::Stage;
use crate::tim::{self, Tim};
use crate::vol::invalid;

mod jp;

/// By `Save::language`.
const BACKGROUNDS: [&str; 3] = ["rs_eng.tim", "rs_fre.tim", "rs_ita.tim"];
const US_BACKGROUND: &str = "result.tim";
const TRAINING_BACKGROUNDS: [&str; 3] = ["trn_eng.tim", "trn_fre.tim", "trn_ita.tim"];
const US_TRAINING_BACKGROUND: &str = "training.tim";
/// ENDING's.
const ENDING_BACKGROUNDS: [&str; 3] = ["rs_e_eng.tim", "rs_e_fre.tim", "rs_e_ita.tim"];
const US_ENDING_BACKGROUND: &str = "result_e.tim";
/// The fade's step a tick.
const FADE_STEP: i16 = 4;
/// 0 to 9, then the minus, each `DIGIT_WIDTH` texels.
const DIGITS: &str = "number.tim";
const DIGIT_WIDTH: i32 = 12;
const MINUS: i32 = 10;
const COLON: i32 = 11;
const SLASH: i32 = 12;
/// The ranks' letters, by the rank, then the characters' portraits.
const LETTERS: [&str; 3] = ["Ranks_e.Arc", "Ranks_f.Arc", "Ranks_i.Arc"];
const US_LETTERS: &str = "Ranks.Arc";
/// Rikimaru's, then Ayame's.
const PORTRAIT: usize = 5;
/// `Results::images`.
const BACKGROUND_IMAGE: u8 = 0;
const DIGITS_IMAGE: u8 = 1;
const BONUS_IMAGE: u8 = 2;
/// Then the letter of each rank.
const LETTER_IMAGES: u8 = 3;
/// The rank letter's middle on y, `[PAL, NTSC]` ([`Video::of`]).
const LETTER_Y: [i32; 2] = [80, 82];
const PORTRAIT_IMAGE: u8 = LETTER_IMAGES + PORTRAIT as u8;
/// Of `save::RECORDS`.
const SHOWN_RECORDS: usize = 3;

/// What the player picked on the results (or the briefing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// × — the next stage (the briefing's stage).
    Next,
    /// Start — the same stage again.
    Retry,
    /// △ (× of the training).
    Menu,
}

/// An opaque textured quad of any shape: `corners` — canvas pixels from the canvas's middle (top
/// left, top right, bottom left, bottom right), `uv` — 0..1 (left, top, right, bottom).
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    pub image: u8,
    pub corners: [Vec2; 4],
    pub uv: [f32; 4],
}

impl Patch {
    /// `image` (`tim`) whole, its middle at the canvas's.
    pub(crate) fn full(image: u8, tim: &Tim) -> Self {
        let (w, h) = (tim.width as f32 / 2.0, tim.height as f32 / 2.0);
        Self {
            image,
            corners: [(-w, -h), (w, -h), (-w, h), (w, h)].map(Vec2::from),
            uv: [0.0, 0.0, 1.0, 1.0],
        }
    }
}

/// A screen fade's level of full black (and full brightness of a colour).
pub(crate) const FULL: i16 = 128;

/// How much of the screen a fade at `level` (0..=`FULL`) blacks out.
pub(crate) fn fade_share(level: i16) -> f32 {
    f32::from(level) / f32::from(FULL)
}

/// A screen of the menu or between stages, ticked until the player picks what comes next.
pub trait Screen {
    type Pick;
    /// A tick with the buttons `cur`: the pick at a press, not a hold.
    fn frame(&mut self, cur: u16) -> Option<Self::Pick>;
    /// Under the sprites.
    fn patches(&self) -> Vec<Patch> {
        Vec::new()
    }
    /// The screen, back to front, at canvas pixels from the canvas's middle.
    fn sprites(&self) -> Vec<Sprite>;
    /// The share of white subtracted over the patches and the sprites; below 0 — added.
    fn fade(&self) -> f32 {
        0.0
    }
    /// Over the fade, back to front.
    fn top(&self) -> Vec<Sprite> {
        Vec::new()
    }
    /// Points half as wide: patches and sprites are on 640 × 256 over the canvas.
    fn wide(&self) -> bool {
        false
    }
    /// What `Sprite::image` indexes.
    fn images(&self) -> &[Tim];
    /// The images whose palette changed since the last call.
    fn repainted(&mut self) -> Vec<u8> {
        Vec::new()
    }
    /// Its music: the window takes the commands.
    fn sound(&mut self) -> &mut Sound;
    /// △ goes back now: the keyboard's Esc gives it.
    fn backs(&self) -> bool {
        false
    }
}

/// The results of `save`'s `last` stage of `data`'s edition: [`Results::new`] or Japan's.
pub fn screen(
    data: &Data,
    save: &Save,
    new: Option<usize>,
    images: &[Tim],
) -> io::Result<Box<dyn Screen<Pick = Next>>> {
    Ok(match data.edition().japan() {
        true => Box::new(jp::Results::new(data, save)?),
        false => Box::new(Results::new(data, save, new, images)?),
    })
}

/// ENDING's results of `save`'s `last` stage, the last one; `held` — the buttons at the movie's
/// end.
pub fn ending(data: &Data, save: &Save, held: u16) -> io::Result<Box<dyn Screen<Pick = Next>>> {
    Ok(match data.edition().japan() {
        true => Box::new(jp::Results::new(data, save)?),
        false => Box::new(Results::ending(data, save, held)?),
    })
}

pub struct Results {
    /// The background, the digits, the bonus item's image, the ranks' letters, the portrait;
    /// `Sprite::image` indexes them.
    pub images: Vec<Tim>,
    /// `Save::last`.
    record: Tally,
    /// The stage's end, frames.
    time: u32,
    rank: Rank,
    /// Of the layout's record.
    best: Rank,
    /// Frames, which the letter's and the item's shimmer follow.
    frame: u32,
    prev: u16,
    kind: Kind,
    sound: Sound,
    /// The edition's: `time` and the records' are of its ticks.
    video: Video,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Stage,
    /// The training's: the records with this one among them, at `new` if it made it in.
    Training {
        records: [TrainingRecord; RECORDS],
        new: Option<usize>,
    },
    Ending(Fade),
}

/// The ending's fade: `level` of `FULL` black, to 0, then back once picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fade {
    level: i16,
    pick: Option<Next>,
}

impl Results {
    /// Of `save`'s `last` stage (the training's, `no` 0, show its records) in its language; `new` —
    /// the place `Save::record` gave it among the training's records; `images` — `Game::images`.
    pub fn new(data: &Data, save: &Save, new: Option<usize>, images: &[Tim]) -> io::Result<Self> {
        let (backgrounds, kind) = match save.stage == Stage::Tanren {
            true => (
                (TRAINING_BACKGROUNDS, US_TRAINING_BACKGROUND),
                Kind::Training {
                    records: save.training,
                    new,
                },
            ),
            false => ((BACKGROUNDS, US_BACKGROUND), Kind::Stage),
        };
        let (eu, us) = backgrounds;
        let background = data.edition().by_language(save.language, eu, us);
        let bonus = &images[usize::from(item::image(
            BONUS_ITEMS[save.stage as usize],
            data.edition(),
        ))];
        Self::load(data, save, background, bonus.clone(), kind)
    }

    /// ENDING's results of `save`'s `last` stage, the last one; `held` — the buttons at the movie's
    /// end.
    pub fn ending(data: &Data, save: &Save, held: u16) -> io::Result<Self> {
        let mut vol = data.vol()?;
        // Yamijou's bonus item, as the stage's results would show.
        let bonus = item::image(BONUS_ITEMS[save.stage as usize], data.edition());
        let bonus = tim::image_index(&mut vol)?.swap_remove(usize::from(bonus));
        let fade = Fade {
            level: FULL,
            pick: None,
        };
        let background =
            (data.edition()).by_language(save.language, ENDING_BACKGROUNDS, US_ENDING_BACKGROUND);
        let mut results = Self::load(data, save, background, bonus, Kind::Ending(fade))?;
        // The buttons of the movie's last pad read.
        results.prev = held;
        Ok(results)
    }

    fn load(
        data: &Data,
        save: &Save,
        background: &str,
        bonus: Tim,
        kind: Kind,
    ) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let stage = save.stage;
        let mut read = |name: &str| -> io::Result<Vec<u8>> { vol.read(&format!(r"DEMO\{name}")) };
        let parse =
            |path: &str, data: &[u8]| Tim::parse(data).map_err(|e| invalid(format!("{path}: {e}")));
        let mut sound = Sound::xa_only(data)?;
        sound.play_music(sound::MUSIC_RESULTS, true);
        let (record, time) = (save.last.tally, save.last.time);
        let rank = record.rank(stage);
        let mut all = vec![
            parse(background, &read(background)?)?,
            parse(DIGITS, &read(DIGITS)?)?,
            bonus,
        ];
        let letters = data
            .edition()
            .by_language(save.language, LETTERS, US_LETTERS);
        let letters = format!(r"DEMO\{letters}");
        all.extend(tim::arc_images(&mut vol, &letters, PORTRAIT + 2)?);
        let layout = save.layout.expect("the stage's load picked the layout");
        let best = save.records[save.chara][stage as usize][layout]
            .tally
            .rank(stage);
        Ok(Self {
            images: all,
            record,
            time,
            rank,
            best,
            frame: time,
            prev: u16::MAX,
            kind,
            sound,
            video: data.edition().video(),
        })
    }
}

impl Screen for Results {
    type Pick = Next;

    fn frame(&mut self, cur: u16) -> Option<Next> {
        if let Kind::Ending(fade) = &mut self.kind {
            self.frame += 2;
            return fade.frame(cur, &mut self.prev);
        }
        let pressed = pressed(cur, &mut self.prev);
        let training = matches!(self.kind, Kind::Training { .. });
        if pressed & PAD_CROSS != 0 {
            return Some(if training { Next::Menu } else { Next::Next });
        }
        if (pressed & PAD_TRIANGLE != 0) && !training {
            return Some(Next::Menu);
        }
        if pressed & PAD_START != 0 {
            return Some(Next::Retry);
        }
        // Two 50 Hz frames a tick.
        self.frame += 2;
        None
    }

    fn sprites(&self) -> Vec<Sprite> {
        if let Kind::Training { records, new } = &self.kind {
            return self.training_sprites(records, *new);
        }
        let (r, rank, best) = (&self.record, self.rank, self.best);
        let mut sprites = vec![Sprite::new(BACKGROUND_IMAGE, IVec2::ZERO, Blend::Opaque)];
        sprites.extend(time(self.time, self.video.hz(), 97, -99, false));
        for (n, x, y) in [
            (r.stealth_kills, 10, -55),
            (r.enemies - r.bosses, 40, -55),
            (rank.stealth, 82, -55),
            (best.stealth, 127, -55),
            (r.alert_kills, 10, -27),
            (r.enemies, 40, -27),
            (rank.alert, 82, -27),
            (best.alert, 127, -27),
            (r.detections, 28, 3),
            (rank.detections, 82, 3),
            (best.detections, 127, 3),
            (r.civilian_kills, 28, 32),
            (rank.civilian, 82, 32),
            (best.civilian, 127, 32),
            (rank.sum, 82, 62),
            (best.sum, 127, 62),
        ] {
            sprites.extend(number(DIGITS_IMAGE, n, x, y));
        }
        let turn = self.turn();
        let ending = matches!(self.kind, Kind::Ending(_));
        let letter_x = if ending { -29 } else { -25 };
        sprites.push(Sprite {
            pivot: Some(IVec2::ZERO),
            color: [(rsin(turn) * 127 / 4096 + 127) as u8; 3],
            ..Sprite::new(
                LETTER_IMAGES + rank.rank as u8,
                IVec2::new(letter_x, self.video.of(LETTER_Y)),
                Blend::Add,
            )
        });
        match ending {
            // The top left at (−128, 65); `>> 12`, not `/ 4096`.
            true if rank.rank == BEST_RANK => sprites.push(Sprite {
                pivot: Some(IVec2::ZERO),
                color: [(((rcos(turn) * 80) >> 12) + 127) as u8; 3],
                ..Sprite::new(BONUS_IMAGE, IVec2::new(-128, 65), Blend::Opaque)
            }),
            true => {}
            false => sprites.extend(self.bonus(IVec2::new(-120, 76))),
        }
        sprites
    }

    fn fade(&self) -> f32 {
        match self.kind {
            Kind::Ending(fade) => fade_share(fade.level),
            _ => 0.0,
        }
    }

    fn images(&self) -> &[Tim] {
        &self.images
    }

    fn sound(&mut self) -> &mut Sound {
        &mut self.sound
    }

    /// The training's results go back to the menu with ×, the ending's with × or Start.
    fn backs(&self) -> bool {
        self.kind == Kind::Stage
    }
}

impl Fade {
    /// The ending's tick: the fade in, × or Start at a press, the fade out, then the pick.
    fn frame(&mut self, cur: u16, prev: &mut u16) -> Option<Next> {
        match self.pick {
            None if self.level > 0 => self.level = (self.level - FADE_STEP).max(0),
            None => {
                let pressed = pressed(cur, prev);
                let cross = pressed & PAD_CROSS != 0;
                let start = pressed & PAD_START != 0;
                // Both at once: `state` steps twice, past the fade out.
                if cross && start {
                    return Some(Next::Retry);
                }
                self.pick = (cross || start).then_some(match start {
                    true => Next::Retry,
                    false => Next::Menu,
                });
            }
            Some(pick) => {
                self.level = (self.level + FADE_STEP).min(FULL);
                if self.level == FULL {
                    return Some(pick);
                }
            }
        }
        None
    }
}

impl Results {
    /// The training's: the tally, then the first records, the new one's portrait shimmering.
    fn training_sprites(
        &self,
        records: &[TrainingRecord; RECORDS],
        new: Option<usize>,
    ) -> Vec<Sprite> {
        let (r, rank) = (&self.record, self.rank);
        let mut sprites = vec![Sprite::new(BACKGROUND_IMAGE, IVec2::ZERO, Blend::Opaque)];
        sprites.extend(self.bonus(IVec2::new(138, -14)));
        for (i, record) in records[..SHOWN_RECORDS].iter().enumerate() {
            let y = i as i32 * 22 + 22;
            let shade = match new == Some(i) {
                true => (rsin(self.turn()) * 60 / 4096 + 100) as u8,
                false => 128,
            };
            sprites.push(Sprite {
                pivot: Some(IVec2::ZERO),
                color: [shade; 3],
                ..Sprite::new(
                    PORTRAIT_IMAGE + record.chara as u8,
                    IVec2::new(-121, y),
                    Blend::Opaque,
                )
            });
            sprites.push(Sprite {
                pivot: Some(IVec2::ZERO),
                scale: Vec2::splat(0xB33 as f32 / 4096.0),
                color: [127; 3],
                ..Sprite::new(
                    LETTER_IMAGES + record.rank as u8,
                    IVec2::new(-47, y),
                    Blend::Add,
                )
            });
        }
        sprites.extend(time(self.time, self.video.hz(), 70, -101, true));
        for (n, x, y) in [
            (r.stealth_kills, 22, -71),
            (r.enemies - r.bosses, 47, -71),
            (rank.stealth, 102, -71),
            (r.alert_kills, 22, -53),
            (r.enemies, 47, -53),
            (rank.alert, 102, -53),
            (r.detections, 35, -35),
            (rank.detections, 102, -35),
            (rank.sum, 102, -15),
        ] {
            sprites.extend(number(DIGITS_IMAGE, n, x, y));
        }
        sprites.push(digit(DIGITS_IMAGE, SLASH, IVec2::new(31, -71)));
        sprites.push(digit(DIGITS_IMAGE, SLASH, IVec2::new(31, -53)));
        for (i, record) in records[..SHOWN_RECORDS].iter().enumerate() {
            let y = i as i32 * 22 + 24;
            sprites.extend(number(DIGITS_IMAGE, i as i16 + 1, -143, y));
            sprites.extend(time(record.time, self.video.hz(), 121, y, true));
        }
        sprites
    }

    /// The shimmer's angle: a turn in 90 frames.
    fn turn(&self) -> i32 {
        (self.frame as i32).wrapping_mul(4096) / 90
    }

    /// The bonus item at the best rank, its middle at `at`.
    fn bonus(&self, at: IVec2) -> Option<Sprite> {
        (self.rank.rank == BEST_RANK).then(|| Sprite {
            color: [(rcos(self.turn()) * 80 / 4096 + 127) as u8; 3],
            ..Sprite::new(BONUS_IMAGE, at, Blend::Opaque)
        })
    }
}

/// Digit `d` of `number.tim` (`image`) with its top left at `at`.
fn digit(image: u8, d: i32, at: IVec2) -> Sprite {
    Sprite {
        u: d * DIGIT_WIDTH,
        w: Some(DIGIT_WIDTH),
        pivot: Some(IVec2::ZERO),
        ..Sprite::new(image, at, Blend::Add)
    }
}

/// `s` added on 1, 4 copies a point off diagonally subtracted on 2 — as `(slot, sprite)`.
pub(crate) fn outlined(s: Sprite) -> [(u8, Sprite); 5] {
    let off = |x, y| {
        let at = s.at + IVec2::new(x, y);
        (
            2,
            Sprite {
                at,
                blend: Blend::Subtract,
                ..s.clone()
            },
        )
    };
    let first = (
        1,
        Sprite {
            blend: Blend::Add,
            ..s.clone()
        },
    );
    [first, off(1, 1), off(1, -1), off(-1, -1), off(-1, 1)]
}

/// `n` in the digits of `image` from its last digit at (`x`, `y`) leftwards, the minus left of the
/// first.
pub(crate) fn number(image: u8, n: i16, x: i32, y: i32) -> Vec<Sprite> {
    let mut at = IVec2::new(x, y);
    let mut v = i32::from(n).abs();
    let mut digits = Vec::new();
    loop {
        digits.push(digit(image, v % 10, at));
        at.x -= DIGIT_WIDTH;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    if n < 0 {
        digits.push(digit(image, MINUS, at));
    }
    digits
}

/// `frames` (of `hz` a second) as minutes, then the tens and the ones of seconds, the colon
/// 22 left of x.
fn time(frames: u32, hz: u32, x: i32, y: i32, colon: bool) -> Vec<Sprite> {
    let t = (frames / hz) as i32;
    let mut digits = number(DIGITS_IMAGE, (t / 60) as i16, x - 32, y);
    digits.extend(number(DIGITS_IMAGE, (t % 60 / 10) as i16, x - 12, y));
    digits.extend(number(DIGITS_IMAGE, (t % 10) as i16, x, y));
    if colon {
        digits.push(digit(DIGITS_IMAGE, COLON, IVec2::new(x - 22, y)));
    }
    digits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(sprites: &[Sprite]) -> Vec<(i32, i32)> {
        sprites
            .iter()
            .map(|s| (s.u / DIGIT_WIDTH, s.at.x))
            .collect()
    }

    /// Digits from the last leftwards 12 apart, the minus after them; 0 is a digit.
    #[test]
    fn numbers_lie_leftwards_from_the_last_digit() {
        assert_eq!(
            places(&number(DIGITS_IMAGE, 305, 82, -55)),
            [(5, 82), (0, 70), (3, 58)]
        );
        assert_eq!(
            places(&number(DIGITS_IMAGE, -20, 82, 3)),
            [(0, 82), (2, 70), (MINUS, 58)]
        );
        assert_eq!(places(&number(DIGITS_IMAGE, 0, 10, 32)), [(0, 10)]);
        assert!(
            number(DIGITS_IMAGE, 7, 10, 32)
                .iter()
                .all(|s| (s.at.y == 32) && (s.w == Some(12)))
        );
    }

    /// 0:05:07 at 25 frames a second: minutes at x − 32, tens of seconds at x − 12, ones at x;
    /// 12:34 — two digits of minutes from x − 32 leftwards.
    #[test]
    fn the_time_lies_by_its_digits() {
        assert_eq!(
            places(&time(307 * 25 + 24, 25, 97, -99, false)),
            [(5, 65), (0, 85), (7, 97)]
        );
        assert_eq!(
            places(&time((12 * 60 + 34) * 25, 25, 97, -99, true)),
            [(2, 65), (1, 53), (3, 85), (4, 97), (COLON, 75)]
        );
    }

    /// akindo's start: no kills, no detections — the best rank, its bonus item shimmering against
    /// the letter; a pick at a press, a hold does nothing.
    #[test]
    fn the_results_pick_at_a_press_and_shimmer() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        if data.edition().japan() {
            return;
        }
        let game = crate::Game::new(&data, &crate::save::tests::save(Stage::Akindo, 2), 0).unwrap();
        let mut save = Save::default();
        save.record(data.edition(), &game.shared.tally, 0);
        let new = || Results::new(&data, &save, None, &game.images).unwrap();
        let mut results = new();
        assert!(results.backs());
        assert_eq!(results.rank.rank, BEST_RANK);
        assert_eq!(results.best, results.rank);
        assert_eq!(results.images.len(), 10);
        let shimmer = |r: &Results| {
            let s = r.sprites();
            (s[s.len() - 2].color[0], s[s.len() - 1].color[0])
        };
        // `sin(0) · 127 / 4096 + 127`, `cos(0) · 80 / 4096 + 127`; a quarter of 90 frames on — the
        // other way.
        assert_eq!(shimmer(&results), (127, 207));
        assert_eq!(results.frame(PAD_CROSS | PAD_TRIANGLE), None);
        results.frame(0);
        assert_eq!(results.frame(PAD_CROSS | PAD_TRIANGLE), Some(Next::Next));
        let mut results = new();
        results.prev = 0;
        results.frame = 22;
        assert_eq!(shimmer(&results), (253, 129));
        assert_eq!(results.frame(PAD_START), Some(Next::Retry));
        results.prev = PAD_TRIANGLE;
        assert_eq!(results.frame(PAD_TRIANGLE), None);
        assert_eq!(results.frame, 24);
        assert_eq!(results.frame(0), None);
        assert_eq!(results.frame(PAD_TRIANGLE), Some(Next::Menu));
    }

    /// Yamijou's ending at the best rank: the numbers where the stage's results put them, the
    /// letter at x −29, the bonus item by its top left; 32 ticks of fade in, × held from the movie
    /// is no press, then 32 of fade out to the menu; Start is the stage again, both at once — at
    /// once.
    #[test]
    fn the_ending_results_fade_in_and_out() {
        if crate::data::tests::no_data() {
            return;
        }
        let yamijou = Stage::Yamijou;
        let mut save = crate::save::tests::save(yamijou, 0);
        let data = crate::data::tests::data();
        if data.edition().japan() {
            return;
        }
        let game = crate::Game::new(&data, &save, 0).unwrap();
        save.record(data.edition(), &game.shared.tally, 0);
        let new = |held| Results::ending(&data, &save, held).unwrap();
        let mut results = new(PAD_CROSS);
        assert!(!results.backs(), "△ does nothing on the ending's results");
        assert_eq!(results.rank.rank, BEST_RANK);
        let bonus = item::image(BONUS_ITEMS[yamijou as usize], data.edition());
        assert_eq!(bonus, 0x26);
        assert_eq!(
            results.images[usize::from(BONUS_IMAGE)].rgba(),
            game.images[usize::from(bonus)].rgba()
        );
        let sprites = results.sprites();
        let stage = Results::new(&data, &save, None, &game.images)
            .unwrap()
            .sprites();
        assert_eq!(sprites.len(), stage.len());
        assert_eq!(sprites[..sprites.len() - 2], stage[..stage.len() - 2]);
        let [letter, bonus] = &sprites[sprites.len() - 2..] else {
            unreachable!()
        };
        assert_eq!(
            (letter.at, bonus.at),
            (
                IVec2::new(-29, data.edition().video().pick(80, 82)),
                IVec2::new(-128, 65)
            )
        );
        assert_eq!((bonus.pivot, bonus.color[0]), (Some(IVec2::ZERO), 207));
        assert_eq!(results.fade(), 1.0);
        for _ in 0..32 {
            assert_eq!(results.frame(PAD_CROSS), None);
        }
        assert_eq!(results.fade(), 0.0);
        assert_eq!(results.frame(PAD_CROSS), None);
        assert_eq!(results.frame(0), None);
        assert_eq!(results.frame(PAD_TRIANGLE), None);
        assert_eq!(results.frame(PAD_CROSS), None);
        for _ in 0..31 {
            assert_eq!(results.frame(0), None);
        }
        assert_eq!(results.frame(0), Some(Next::Menu));
        assert_eq!(results.fade(), 1.0);
        let mut results = new(0);
        for _ in 0..32 {
            results.frame(0);
        }
        assert_eq!(results.frame(PAD_START), None);
        assert_eq!((0..32).find_map(|_| results.frame(0)), Some(Next::Retry));
        let mut results = new(0);
        for _ in 0..32 {
            results.frame(0);
        }
        assert_eq!(results.frame(PAD_START | PAD_CROSS), Some(Next::Retry));
    }

    /// No kills and 20 detections in Ayame's French training — rank 0: a record under the empty
    /// ones' 59:59 comes first with her portrait, its number, time and colon where the training's
    /// results put them, a faster one before it; one not under them makes no row. × is the menu, △
    /// nothing.
    #[test]
    fn the_training_shows_its_records() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        if data.edition().japan() {
            return;
        }
        let save = Save {
            chara: crate::save::AYAME,
            language: 1,
            ..crate::save::tests::save(Stage::Tanren, 0)
        };
        let mut save = save;
        let game = crate::Game::new(&data, &save, 0).unwrap();
        let tally = Tally {
            detections: 20,
            enemies: 1,
            ..Tally::default()
        };
        let hz = data.edition().video().hz();
        let empty = TrainingRecord {
            time: crate::save::EMPTY_RECORD * hz,
            ..TrainingRecord::default()
        };
        let new = save.record(data.edition(), &tally, empty.time);
        let results = Results::new(&data, &save, new, &game.images).unwrap();
        assert_eq!(
            results.kind,
            Kind::Training {
                records: [empty; RECORDS],
                new: None,
            }
        );
        assert!(!results.backs(), "△ does nothing on the training's results");
        let time = 4 * hz;
        let new = save.record(data.edition(), &tally, time);
        let mut results = Results::new(&data, &save, new, &game.images).unwrap();
        let first = TrainingRecord {
            time,
            rank: 0,
            chara: crate::save::AYAME,
        };
        assert!(
            (results.sprites().iter()).any(|s| (s.image == PORTRAIT_IMAGE + 1) && (s.at.y == 22))
        );
        assert_eq!(
            results.kind,
            Kind::Training {
                records: [first, empty, empty, empty, empty],
                new: Some(0),
            }
        );
        let row: Vec<_> = (results.sprites().into_iter())
            .filter(|s| (s.image == DIGITS_IMAGE) && (s.at.y == 24))
            .collect();
        assert_eq!(
            places(&row),
            [(1, -143), (0, 89), (0, 109), (4, 121), (COLON, 99)]
        );
        assert_eq!(results.frame(PAD_TRIANGLE), None);
        assert_eq!(results.frame(PAD_CROSS), Some(Next::Menu));
        assert_eq!(results.frame(PAD_START), Some(Next::Retry));
        let new = save.record(data.edition(), &tally, 50);
        assert_eq!(new, Some(0));
        assert_eq!(
            save.training[..3],
            [TrainingRecord { time: 50, ..first }, first, empty]
        );
    }
}
