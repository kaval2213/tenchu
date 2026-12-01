//! Japan's stage and training results: the stage's tally, its points and the stage's best over
//! `result.tim` (the training's — its records over `result2.tim`), the grade's mark; ○ — the next
//! stage (the training's — the menu), Start — the same again. ENDING's — yamijou's, as a stage's
//! over `result3.tim` (the stage's show none of yamijou); ○ — RESTART, the title.

use std::io;

use glam::IVec2;

use super::{Next, Screen, outlined};
use crate::data::Data;
use crate::effect::Blend;
use crate::event::Tally;
use crate::hud::Sprite;
use crate::human::item;
use crate::options::in_slots;
use crate::pad::{PAD_CIRCLE, PAD_START, pressed};
use crate::save::{BEST_RANK, BONUS_ITEMS, Save};
use crate::sound::{self, Sound};
use crate::stage::Stage;
use crate::tim::{self, JP_IMAGE_NUM, Tim};

/// The HUD's images come first: the bonus item's is among them.
const BACKGROUND_IMAGE: u8 = JP_IMAGE_NUM as u8;
const DIGITS_IMAGE: u8 = BACKGROUND_IMAGE + 1;
const MARKS_IMAGE: u8 = DIGITS_IMAGE + 1;
/// The training's `name.tim`: the characters' names one under another, 16 apart.
const NAMES_IMAGE: u8 = MARKS_IMAGE + 1;
const NAME_HEIGHT: i32 = 16;
/// The digits' frames, big and small: 0 to 9, then the minus, 12 apart from the last digit
/// leftwards.
const DIGIT_STEP: i32 = 12;
const MINUS: i32 = 10;

/// What tells the stage's results from the training's.
struct Look {
    files: &'static [&'static str],
    digit_width: i32,
    /// `dani.tim`'s marks of the grades (`BEST_RANK − rank`) one under another, `mark_step` apart.
    mark_height: i32,
    mark_step: i32,
    /// The top lefts of the grade's mark and the bonus item's (as the HUD draws it, at the best
    /// grade).
    mark_at: IVec2,
    bonus_at: IVec2,
    /// The minutes' and the seconds' last digits.
    time_at: [IVec2; 2],
}

const STAGE: Look = Look {
    files: &[r"DEMO\result.tim", r"DEMO\number.tim", r"DEMO\dani.tim"],
    digit_width: 16,
    mark_height: 22,
    mark_step: 22,
    mark_at: IVec2::new(120 - 160, 194 - 120),
    bonus_at: IVec2::new(128, 96),
    time_at: [IVec2::new(69, -98), IVec2::new(106, -98)],
};

const ENDING: Look = Look {
    files: &[r"DEMO\result3.tim", r"DEMO\number.tim", r"DEMO\dani.tim"],
    ..STAGE
};

const TRAINING: Look = Look {
    files: &[
        r"DEMO\result2.tim",
        r"DEMO\number2.tim",
        r"DEMO\dani2.tim",
        r"DEMO\name.tim",
    ],
    digit_width: 12,
    mark_height: 15,
    mark_step: 16,
    mark_at: IVec2::new(58, 4),
    bonus_at: IVec2::new(128, -14),
    time_at: [IVec2::new(73, -95), IVec2::new(109, -95)],
};

pub(super) struct Results {
    /// The HUD's, the background, the digits, the marks (the training's — and the names);
    /// `Sprite::image` indexes them.
    images: Vec<Tim>,
    /// The same each field.
    sprites: Vec<Sprite>,
    /// ○'s.
    circle: Next,
    prev: u16,
    sound: Sound,
}

impl Results {
    /// Of `save`'s `last` stage and its best (the training's — its records) that `Save::record`
    /// wrote; yamijou's — ENDING's.
    pub(super) fn new(data: &Data, save: &Save) -> io::Result<Self> {
        let edition = data.edition();
        let (r, stage, hz) = (&save.last.tally, save.stage, edition.video().hz());
        let training = stage == Stage::Tanren;
        let look = match stage {
            Stage::Tanren => &TRAINING,
            Stage::Yamijou => &ENDING,
            _ => &STAGE,
        };
        let mut vol = data.vol()?;
        let mut images = tim::image_index(&mut vol)?;
        for path in look.files {
            images.push(vol.parse(path, Tim::parse)?);
        }
        let mut sound = Sound::xa_only(data)?;
        sound.play_music(sound::MUSIC_RESULTS, true);
        let rank = r.rank_in(edition, stage);
        let number = |n: i16, x, y| number(n, IVec2::new(x, y), look.digit_width);
        let mark = |grade: i16, at| Sprite {
            v: i32::from(grade) * look.mark_step,
            h: Some(look.mark_height),
            pivot: Some(IVec2::ZERO),
            ..Sprite::new(MARKS_IMAGE, at, Blend::Add)
        };
        let minutes = |t: u32| (t / (60 * hz)) as i16;
        let seconds = |t: u32| (t % (60 * hz) / hz) as i16;
        let t = save.last.time.min(60 * 60 * hz - 1);
        let mut drawn = Vec::new();
        for (n, at) in [(minutes(t), look.time_at[0]), (seconds(t), look.time_at[1])] {
            drawn.extend(number(n, at.x, at.y));
        }
        let numbers = match training {
            true => vec![
                (r.stealth_kills, -60, -57),
                (r.alert_kills, -60, -39),
                (r.enemies - r.bosses, -22, -57),
                (r.enemies, -22, -39),
                (r.detections, -22, -19),
                (rank.stealth, 37, -57),
                (rank.alert, 37, -39),
                (rank.detections, 37, -19),
                (rank.sum, -7, 6),
            ],
            false => {
                let best = save.bests[stage.index(edition)];
                let best_detections = Tally {
                    detections: best.detections,
                    ..Tally::default()
                };
                vec![
                    (r.stealth_kills, -43, -48),
                    (r.alert_kills, -43, -26),
                    (r.enemies - r.bosses, -5, -48),
                    (r.enemies, -5, -26),
                    (r.detections, -5, -4),
                    (r.civilian_kills, -5, 18),
                    (rank.stealth, 56, -48),
                    (rank.alert, 56, -26),
                    (rank.detections, 56, -4),
                    (rank.civilian, 56, 18),
                    (rank.sum, 56, 45),
                    (best.stealth_score, 116, -48),
                    (best.alert_score.into(), 116, -26),
                    (best_detections.rank_in(edition, stage).detections, 116, -4),
                    (-i16::from(best.civilian_kills) * 30, 116, 18),
                    (best.score, 116, 45),
                ]
            }
        };
        for (n, x, y) in numbers {
            drawn.extend(number(n, x, y));
        }
        let grade = BEST_RANK - rank.rank;
        drawn.push((1, mark(grade, look.mark_at)));
        if training {
            for (y, record) in (22..).step_by(15).zip(&save.training) {
                drawn.extend(number(minutes(record.time), 73, y + 2));
                drawn.extend(number(seconds(record.time), 118, y + 2));
                let name = Sprite {
                    v: record.chara as i32 * NAME_HEIGHT,
                    h: Some(NAME_HEIGHT),
                    pivot: Some(IVec2::ZERO),
                    ..Sprite::new(NAMES_IMAGE, IVec2::new(-40, y), Blend::Add)
                };
                drawn.push((1, name));
                drawn.push((1, mark(BEST_RANK - record.rank, IVec2::new(-3, y + 1))));
            }
        }
        if grade == 0 {
            let bonus = item::image(BONUS_ITEMS[stage as usize], edition);
            drawn.push((0, Sprite::new(bonus, look.bonus_at, Blend::Opaque)));
        }
        let mut sprites = vec![Sprite::new(BACKGROUND_IMAGE, IVec2::ZERO, Blend::Opaque)];
        sprites.extend(in_slots(drawn));
        Ok(Self {
            images,
            sprites,
            circle: if training { Next::Menu } else { Next::Next },
            prev: u16::MAX,
            sound,
        })
    }
}

impl Screen for Results {
    type Pick = Next;

    /// A tick: two fields, the second with no press; ○ before Start.
    fn frame(&mut self, cur: u16) -> Option<Next> {
        let trig = pressed(cur, &mut self.prev);
        if trig & PAD_CIRCLE != 0 {
            return Some(self.circle);
        }
        (trig & PAD_START != 0).then_some(Next::Retry)
    }

    fn sprites(&self) -> Vec<Sprite> {
        self.sprites.clone()
    }

    fn images(&self) -> &[Tim] {
        &self.images
    }

    fn sound(&mut self) -> &mut Sound {
        &mut self.sound
    }
}

/// `n` outlined from its last digit's top left at `at` leftwards, the minus left of the first; the
/// small digits are of `width` 12.
fn number(n: i16, mut at: IVec2, width: i32) -> Vec<(u8, Sprite)> {
    let digit = |d: i32, at| Sprite {
        u: d * width,
        w: Some(width),
        pivot: Some(IVec2::ZERO),
        ..Sprite::new(DIGITS_IMAGE, at, Blend::Add)
    };
    let mut v = i32::from(n).abs();
    let mut drawn = Vec::new();
    loop {
        drawn.extend(outlined(digit(v % 10, at)));
        at.x -= DIGIT_STEP;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    if n < 0 {
        drawn.extend(outlined(digit(MINUS, at)));
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::human::item::ItemKind;

    /// Of a digit: its frame and its top left.
    fn places(drawn: &[(u8, Sprite)]) -> Vec<(i32, i32)> {
        (drawn.iter())
            .filter(|(slot, _)| *slot == 1)
            .map(|(_, s)| (s.u / STAGE.digit_width, s.at.x))
            .collect()
    }

    #[test]
    fn numbers_are_outlined_12_apart() {
        assert_eq!(
            places(&number(-305, IVec2::new(56, 18), 16)),
            [(5, 56), (0, 44), (3, 32), (MINUS, 20)]
        );
        let zero = number(0, IVec2::new(56, 18), 16);
        assert_eq!(zero.len(), 5);
        assert_eq!(zero[1].1.at, IVec2::new(57, 19));
    }

    /// No enemies, no detections on jouka: 400, the best grade with jouka's bonus item; held
    /// buttons are no press, ○ is the next stage, Start the same again.
    #[test]
    fn japan_s_results_show_the_best_grade_and_pick_at_a_press() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        let edition = data.edition();
        if !edition.japan() {
            return;
        }
        let mut save = Save::new(edition);
        (save.stage, save.layout) = (Stage::Jouka, Some(0));
        save.record(edition, &Tally::default(), 95 * 30);
        let mut results = Results::new(&data, &save).unwrap();
        assert_eq!(results.images.len(), JP_IMAGE_NUM + 3);
        let sprites = results.sprites();
        let mark = sprites.iter().find(|s| s.image == MARKS_IMAGE).unwrap();
        assert_eq!((mark.v, mark.at), (0, STAGE.mark_at));
        let bonus = item::image(BONUS_ITEMS[Stage::Jouka as usize], edition);
        assert!(
            sprites
                .iter()
                .any(|s| (s.image == bonus) && (s.at == STAGE.bonus_at))
        );
        let minutes = sprites
            .iter()
            .find(|s| (s.image == DIGITS_IMAGE) && (s.at == IVec2::new(69, -98)));
        assert_eq!(minutes.map(|s| s.u), Some(STAGE.digit_width));
        assert_eq!(results.frame(PAD_CIRCLE | PAD_START), None);
        assert_eq!(results.frame(0), None);
        assert_eq!(results.frame(PAD_CIRCLE | PAD_START), Some(Next::Next));
        assert_eq!(results.frame(0), None);
        assert_eq!(results.frame(PAD_START), Some(Next::Retry));
    }

    /// Yamijou's are ENDING's: over `result3.tim`, with its best that `Save::record` wrote, manebue
    /// at the best grade; ○ — on.
    #[test]
    fn japan_s_ending_shows_yamijou_s_best() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        let edition = data.edition();
        if !edition.japan() {
            return;
        }
        let mut save = Save::new(edition);
        (save.stage, save.layout) = (Stage::Yamijou, Some(0));
        save.record(edition, &Tally::default(), 95 * 30);
        let mut results = Results::new(&data, &save).unwrap();
        let background = (data.vol().unwrap())
            .parse(r"DEMO\result3.tim", Tim::parse)
            .unwrap();
        assert_eq!(
            results.images[usize::from(BACKGROUND_IMAGE)].rgba(),
            background.rgba()
        );
        let sprites = results.sprites();
        let at = |image, x, y| {
            (sprites.iter())
                .find(|s| (s.image == image) && (s.at == IVec2::new(x, y)))
                .map(|s| s.u)
        };
        assert_eq!(
            at(DIGITS_IMAGE, 116 - 2 * DIGIT_STEP, 45),
            Some(4 * 16),
            "the best's 400"
        );
        let manebue = item::image(ItemKind::Manebue, edition);
        assert_eq!(at(manebue, STAGE.bonus_at.x, STAGE.bonus_at.y), Some(0));
        assert_eq!(results.frame(PAD_CIRCLE), None);
        assert_eq!(results.frame(0), None);
        assert_eq!(results.frame(PAD_CIRCLE), Some(Next::Next));
    }

    /// Rank 3 in Rikimaru's training at 1:05 and a half: its record goes in whole seconds before
    /// the empty ones' and before an equal one (EU's — after it), with his name and its mark; ○ is
    /// the menu, Start the same again.
    #[test]
    fn japan_s_training_shows_its_records() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        let edition = data.edition();
        if !edition.japan() {
            return;
        }
        let mut save = Save::new(edition);
        (save.stage, save.layout) = (Stage::Tanren, Some(0));
        let tally = Tally {
            stealth_kills: 5,
            detections: 1,
            civilian_kills: 9,
            ..Tally::default()
        };
        let time = 65 * 30 + 15;
        assert_eq!(save.record(edition, &tally, time), Some(0));
        assert_eq!(save.record(edition, &tally, 65 * 30), Some(0));
        assert_eq!(
            save.training[..3]
                .iter()
                .map(|r| (r.time, r.rank, r.chara))
                .collect::<Vec<_>>(),
            [(65 * 30, 3, 0), (65 * 30, 3, 0), (3599 * 30, 0, 0)]
        );
        let mut results = Results::new(&data, &save).unwrap();
        assert_eq!(results.images.len(), JP_IMAGE_NUM + 4);
        let sprites = results.sprites();
        let mark = sprites
            .iter()
            .find(|s| (s.image == MARKS_IMAGE) && (s.at == TRAINING.mark_at));
        assert_eq!(
            mark.map(|s| s.v),
            Some(16),
            "100 + 300 − 40, no civilians: grade 1"
        );
        let at = |image, x, y| {
            (sprites.iter())
                .find(|s| (s.image == image) && (s.at == IVec2::new(x, y)))
                .map(|s| s.v + s.u)
        };
        assert_eq!(
            at(DIGITS_IMAGE, 73, 24),
            Some(12),
            "the first record's minute"
        );
        assert_eq!(
            at(DIGITS_IMAGE, 118, 24),
            Some(5 * 12),
            "its seconds' last digit"
        );
        assert_eq!(
            at(NAMES_IMAGE, -40, 67),
            Some(NAME_HEIGHT),
            "the fourth: Ayame's"
        );
        assert_eq!(at(MARKS_IMAGE, -3, 23), Some(16));
        assert_eq!(results.frame(PAD_CIRCLE), None);
        assert_eq!(results.frame(0), None);
        assert_eq!(results.frame(PAD_CIRCLE), Some(Next::Menu));
        assert_eq!(results.frame(0), None);
        assert_eq!(results.frame(PAD_START), Some(Next::Retry));
    }
}
