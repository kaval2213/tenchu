//! A map with the stage's picture and name, its layouts' ranks and a marker flying to its place;
//! ↑ ↓ pick the stage, ← → the layout (once a code opens them), × confirms, △ goes back. The
//! screen is 640 × 256 (`Screen::wide`).

pub mod jp;

use std::io;

use glam::IVec2;

use crate::data::Data;
use crate::edition::Edition;
use crate::effect::Blend;
use crate::hud::Sprite;
use crate::menu::{MUSIC, SE_NAMES};
use crate::pad::{
    PAD_CIRCLE, PAD_CROSS, PAD_DOWN, PAD_L1, PAD_L2, PAD_LEFT, PAD_R1, PAD_R2, PAD_RIGHT,
    PAD_SQUARE, PAD_TRIANGLE, PAD_UP,
};
use crate::pause;
use crate::results::{FULL, Patch, Screen, fade_share};
use crate::save::{Flags, Save};
use crate::sound::{self, SE_MENU_LAYOUT, Sound};
use crate::stage::{LAYOUT_NUM, Stage};
use crate::tim::{self, Tim};

/// By `Save::language`.
const ARCS: [&str; 3] = [
    r"DEMO\score\Selstg_e.Arc",
    r"DEMO\score\Selstg_f.Arc",
    r"DEMO\score\Selstg_i.Arc",
];
const US_ARC: &str = r"DEMO\score\SelectStg.Arc";
const IMAGES: usize = 36;
const BACKGROUND_IMAGE: u8 = 0;
/// Without the layouts, with them (`Flags::LAYOUTS`).
const BAR_IMAGES: [u8; 2] = [2, 1];
/// Plus the stage's number.
const PICTURE_IMAGES: u8 = 2;
const NAME_IMAGES: u8 = 12;
/// Minus the rank.
const RANK_IMAGES: u8 = 27;
const MARKER_IMAGE: u8 = 28;
/// A layout without a record.
const EMPTY_IMAGE: u8 = 29;
/// Plus the best rank.
const BEST_IMAGES: u8 = 31;
/// No rank: `BEST_IMAGES` − 1.
const NO_BEST_IMAGE: u8 = BEST_IMAGES - 1;
/// The stages on the list, by their number in the game.
const STAGE_NOS: usize = 10;
/// By the stage's number − 1: where the marker flies.
const MARKER_AT: [IVec2; STAGE_NOS] = [
    IVec2::new(-10, -50),
    IVec2::new(-65, -20),
    IVec2::new(150, -20),
    IVec2::new(150, -80),
    IVec2::new(-105, -40),
    IVec2::new(-200, -35),
    IVec2::new(-140, -5),
    IVec2::new(240, -65),
    IVec2::new(-155, -70),
    IVec2::new(-90, -105),
];
/// Where it flies from.
const MARKER_FROM: [IVec2; STAGE_NOS] = [
    IVec2::new(30, -250),
    IVec2::new(-25, -220),
    IVec2::new(190, -220),
    IVec2::new(190, -280),
    IVec2::new(-65, -240),
    IVec2::new(-160, -235),
    IVec2::new(-100, -205),
    IVec2::new(280, -265),
    IVec2::new(-115, -270),
    IVec2::new(-50, -305),
];
/// The first stage's marker starts a bit off its `MARKER_FROM`.
const MARKER_START: IVec2 = IVec2::new(35, -250);
/// The bar: 37 cells 16 wide from x −299; the first 3 slide in from 197 while the rest open from
/// cell 34.
const BAR_AT: IVec2 = IVec2::new(-299, 30);
const BAR_CELL: i32 = 16;
const BAR_CELLS: i32 = 37;
const BAR_FROM: i32 = 197;
const BAR_SLIDING: i32 = 3;
const OPENING_FROM: i32 = 34;
/// Presses count from this frame; `[PAL, NTSC]` ([`Video::of`]).
const OPEN_AT: [u32; 2] = [12, 15];
const FADE_STEP: [i16; 2] = [9, 8];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Code {
    AllStages,
    VoiceJ,
    Layouts,
}

/// The buttons held at each press, the newest first.
const CODES: [(Code, &[u16]); 3] = [
    (
        Code::AllStages,
        &pause::code(Edition::Eu, PAD_R1, PAD_RIGHT),
    ),
    (Code::VoiceJ, &pause::code(Edition::Eu, PAD_L1, PAD_DOWN)),
    (Code::Layouts, &pause::code(Edition::Eu, PAD_L2, PAD_LEFT)),
];
const US_CODES: [(Code, &[u16]); 3] = [
    (
        Code::AllStages,
        &pause::code(Edition::Us, PAD_R2, PAD_SQUARE),
    ),
    (Code::VoiceJ, &pause::code(Edition::Us, PAD_L1, PAD_CIRCLE)),
    (Code::Layouts, &pause::code(Edition::Us, PAD_R1, PAD_CROSS)),
];

fn codes(edition: Edition) -> &'static [(Code, &'static [u16])] {
    match edition {
        Edition::Us => &US_CODES,
        Edition::Eu | Edition::Jp | Edition::Jp1 => &CODES,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    FadeIn,
    Menu,
    FadeOut,
}

/// What `StageSelect` ends with.
#[derive(Debug)]
pub struct Pick {
    /// With the codes entered and, unless `back`, the stage and the layout picked.
    pub save: Save,
    /// △: back to the character select.
    pub back: bool,
}

pub struct StageSelect {
    edition: Edition,
    images: Vec<Tim>,
    save: Save,
    /// By the stage's number − 1 and the layout: its record's rank, `None` — no record.
    ranks: [[Option<i16>; LAYOUT_NUM]; STAGE_NOS],
    state: State,
    level: i16,
    /// Ticks since the fade in ended.
    frame: u32,
    /// The stage's number in the game.
    no: usize,
    layout: usize,
    /// The buttons of the last menu tick.
    pad: u16,
    /// The last presses, the last first.
    keys: [u16; 12],
    /// The bar is in.
    open: bool,
    /// The sliding cells' left.
    bar_x: i32,
    /// The first opened cell.
    intro: i32,
    marker: IVec2,
    marker_level: u8,
    back: bool,
    /// What the last tick drew over the background.
    drawn: Vec<Sprite>,
    sound: Sound,
}

fn stage_by_no(edition: Edition, no: usize) -> Stage {
    (u8::try_from(no).ok())
        .and_then(|no| Stage::by_no(edition, no))
        .expect("stages 0..=10 are all there")
}

impl StageSelect {
    /// For `save`'s character in its language.
    pub fn new(data: &Data, save: &Save) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let images = tim::arc_images(
            &mut vol,
            data.edition().by_language(save.language, ARCS, US_ARC),
            IMAGES,
        )?;
        let records = &save.records[save.chara];
        let ranks = std::array::from_fn(|i| {
            let stage = stage_by_no(data.edition(), i + 1);
            records[stage as usize].map(|r| {
                ((r.tally.bosses + r.tally.enemies) != 0).then(|| r.tally.rank(stage).rank)
            })
        });
        let mut sound = sound::menu_sound(data, &mut vol, save)?;
        sound.play_music(MUSIC, true);
        Ok(Self {
            edition: data.edition(),
            images,
            save: save.clone(),
            ranks,
            state: State::FadeIn,
            level: FULL,
            frame: 0,
            no: 1,
            layout: 0,
            pad: 0,
            keys: [0; 12],
            open: false,
            bar_x: BAR_FROM,
            intro: OPENING_FROM,
            marker: MARKER_START,
            marker_level: 0x80,
            back: false,
            drawn: Vec::new(),
            sound,
        })
    }

    fn layouts(&self) -> bool {
        self.save.flags.contains(Flags::LAYOUTS)
    }

    /// The menu with the buttons `pad`: `true` — picked or back.
    fn menu(&mut self, pad: u16) -> bool {
        let press = (self.pad ^ pad) & pad;
        self.pad = pad;
        if (press == 0) || !self.open {
            return false;
        }
        let chara = self.save.chara;
        if let Some(code) = pause::complete(codes(self.edition), pad, &mut self.keys) {
            match code {
                Code::AllStages => self.save.stages_cleared[chara] = STAGE_NOS as u8,
                Code::VoiceJ => self.save.flags.insert(Flags::VOICE_J),
                Code::Layouts => self.save.flags.insert(Flags::LAYOUTS),
            }
            self.sound.key_on(SE_NAMES[chara], sound::LOUD);
        }
        let shown = self.no;
        let last = STAGE_NOS.min(usize::from(self.save.stages_cleared[chara]) + 1);
        let mut done = false;
        match pad {
            PAD_UP if self.no > 1 => {
                self.no -= 1;
                self.sound.key_on(sound::SE_MENU_CURSOR, sound::LOUD);
            }
            PAD_DOWN if self.no < last => {
                self.no += 1;
                self.sound.key_on(sound::SE_MENU_CURSOR, sound::LOUD);
            }
            PAD_LEFT if self.layout > 0 => {
                self.layout -= 1;
                if self.layouts() {
                    self.sound.key_on(SE_MENU_LAYOUT, sound::LOUD);
                }
            }
            PAD_RIGHT if self.layout < LAYOUT_NUM - 1 => {
                self.layout += 1;
                if self.layouts() {
                    self.sound.key_on(SE_MENU_LAYOUT, sound::LOUD);
                }
            }
            PAD_CROSS => {
                self.sound.key_on(sound::SE_MENU_OK, sound::LOUD);
                self.save.stage = stage_by_no(self.edition, self.no);
                self.save.layout = self.layouts().then_some(self.layout);
                done = true;
            }
            PAD_TRIANGLE => {
                self.sound.key_on(sound::SE_MENU_OK, sound::LOUD);
                self.back = true;
                done = true;
            }
            _ => {}
        }
        if shown != self.no {
            self.marker = MARKER_FROM[self.no - 1];
        }
        done
    }

    /// The bar sliding in, the marker flying; the sprites back to front.
    fn draw(&mut self) -> Vec<Sprite> {
        match self.frame {
            1 => {}
            f if (2..self.edition.video().of(OPEN_AT)).contains(&f) => {
                self.bar_x = (self.bar_x - 80).max(BAR_AT.x);
                self.intro = (self.intro - 5).max(BAR_SLIDING);
            }
            _ => self.open = true,
        }
        let top_left = |image: u8, u: i32, w: i32, at: IVec2| Sprite {
            u,
            w: Some(w),
            pivot: Some(IVec2::ZERO),
            ..Sprite::new(image, at, Blend::Opaque)
        };
        let i = self.no - 1;
        // Slot 5, as sorted.
        let mut front = Vec::new();
        if self.intro < 6 {
            // Each picture loads where the first one was: its width and middle hold.
            let first = &self.images[usize::from(PICTURE_IMAGES) + 1];
            let (w, h) = (first.width as i32, first.height as i32);
            front.push(Sprite {
                w: Some(w),
                pivot: Some(IVec2::new(w / 2, h / 2)),
                ..Sprite::new(
                    PICTURE_IMAGES + self.no as u8,
                    IVec2::new(-190, 65),
                    Blend::Opaque,
                )
            });
        }
        let name = NAME_IMAGES + self.no as u8;
        let names = [
            top_left(name, 0, 256, IVec2::new(-116, 40)),
            top_left(name, 256, 136, IVec2::new(140, 40)),
        ];
        let names_from = match self.intro {
            ..16 => 0,
            16..20 => 1,
            _ => 2,
        };
        front.extend_from_slice(&names[names_from..]);
        let slots_from = match self.intro {
            ..18 => 0,
            18..23 => 1,
            23..28 => 2,
            _ => 3,
        };
        if self.layouts() {
            for (j, rank) in self.ranks[i].iter().enumerate().skip(slots_from) {
                let x = j as i32 * 120 - 42;
                let blend = if j == self.layout {
                    Blend::Opaque
                } else {
                    Blend::Quarter
                };
                front.push(match *rank {
                    Some(rank) => Sprite::new(RANK_IMAGES - rank as u8, IVec2::new(x, 77), blend),
                    None => Sprite::new(EMPTY_IMAGE, IVec2::new(x, 75), blend),
                });
            }
        } else if slots_from == 0 {
            let image = match self.ranks[i].into_iter().flatten().max() {
                Some(rank) => BEST_IMAGES + rank as u8,
                None => NO_BEST_IMAGE,
            };
            front.push(Sprite::new(image, IVec2::new(78, 73), Blend::Opaque));
        }
        let bar = BAR_IMAGES[usize::from(self.layouts())];
        let opened = BAR_CELL * self.intro;
        let bar_y = BAR_AT.y;
        // Slot 8, drawn from the last sorted: the opened cells, then the sliding ones.
        let middle = [
            top_left(
                bar,
                opened,
                BAR_CELL * BAR_CELLS - opened,
                BAR_AT + IVec2::new(opened, 0),
            ),
            top_left(
                bar,
                0,
                BAR_CELL * BAR_SLIDING,
                IVec2::new(self.bar_x, bar_y),
            ),
        ];
        let c = self.marker_level + 16;
        self.marker_level = if c < 209 { c } else { 80 };
        let to = MARKER_AT[i];
        if self.marker.x != to.x {
            self.marker.x = (self.marker.x - 10).max(to.x);
            self.marker.y = (self.marker.y + 50).min(to.y);
            if self.marker.x == to.x {
                self.sound.key_on(sound::SE_MENU_SLIDE, sound::LOUD);
            }
        }
        // A blend mode without blending on: opaque.
        let marker = Sprite {
            color: [self.marker_level; 3],
            ..Sprite::new(MARKER_IMAGE, self.marker, Blend::Opaque)
        };
        let mut sprites = vec![marker];
        sprites.extend(middle);
        sprites.extend(front.into_iter().rev());
        sprites
    }
}

impl Screen for StageSelect {
    type Pick = Pick;

    /// A tick: at least two fields since the last.
    fn frame(&mut self, cur: u16) -> Option<Pick> {
        self.frame += 1;
        self.drawn.clear();
        match self.state {
            State::FadeIn => {
                self.level -= self.edition.video().of(FADE_STEP);
                if self.level <= 0 {
                    self.state = State::Menu;
                    self.level = 0;
                    self.frame = 0;
                }
            }
            State::Menu => {
                if self.menu(cur) {
                    self.state = State::FadeOut;
                }
                self.drawn = self.draw();
            }
            State::FadeOut => {
                self.level = (self.level + self.edition.video().of(FADE_STEP)).min(FULL);
                self.drawn = self.draw();
                if self.level == FULL {
                    self.sound.xa_stop();
                    return Some(Pick {
                        save: std::mem::take(&mut self.save),
                        back: self.back,
                    });
                }
            }
        }
        None
    }

    /// 5 cells 128 × 256: the whole map.
    fn patches(&self) -> Vec<Patch> {
        vec![Patch::full(
            BACKGROUND_IMAGE,
            &self.images[usize::from(BACKGROUND_IMAGE)],
        )]
    }

    fn sprites(&self) -> Vec<Sprite> {
        self.drawn.clone()
    }

    fn fade(&self) -> f32 {
        fade_share(self.level)
    }

    fn wide(&self) -> bool {
        true
    }

    fn images(&self) -> &[Tim] {
        &self.images
    }

    fn sound(&mut self) -> &mut Sound {
        &mut self.sound
    }

    fn backs(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Tally;
    use crate::save::{AYAME, StageRecord};
    use crate::sound::Command;

    fn select(save: &Save) -> StageSelect {
        StageSelect::new(&crate::data::tests::data(), save).unwrap()
    }

    /// The bar in, presses taken.
    fn opened(save: &Save) -> StageSelect {
        let mut s = select(save);
        while !s.open {
            assert!(s.frame(0).is_none());
        }
        s
    }

    fn press(s: &mut StageSelect, pad: u16) {
        assert!(s.frame(pad).is_none());
        assert!(s.frame(0).is_none());
    }

    fn enter(s: &mut StageSelect, code: Code) {
        let (_, keys) = codes(s.edition).iter().find(|c| c.0 == code).unwrap();
        type_in(s, keys);
    }

    /// `keys`, the newest first, each pressed and let go to the buttons held through.
    fn type_in(s: &mut StageSelect, keys: &[u16]) {
        let held = keys.iter().fold(!0, |held, key| held & key);
        s.frame(held);
        for &key in keys.iter().rev() {
            s.frame(key);
            s.frame(held);
        }
        s.frame(0);
    }

    fn finish(s: &mut StageSelect) -> Pick {
        (0..FULL / s.edition.video().of(FADE_STEP) + 1)
            .find_map(|_| s.frame(0))
            .unwrap()
    }

    fn images(s: &StageSelect) -> Vec<u8> {
        s.drawn.iter().map(|s| s.image).collect()
    }

    fn last_key_on(s: &StageSelect, id: i16) -> bool {
        let tone = s.sound.bank.tone(id).cloned();
        matches!(s.sound.commands.last(), Some(Command::KeyOn { samples, .. }) if *samples == tone)
    }

    #[test]
    fn the_fade_in_then_the_bar_slides_in_before_the_input() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let save = Save {
            stages_cleared: [10, 0],
            ..Save::default()
        };
        let mut s = select(&save);
        let mut fades = Vec::new();
        while s.state == State::FadeIn {
            s.frame(PAD_DOWN);
            assert!(s.drawn.is_empty(), "only the map under the fade");
            fades.push(s.level);
        }
        let step = s.edition.video().of(FADE_STEP);
        assert_eq!(
            fades.len(),
            usize::try_from((FULL + step - 1) / step).unwrap()
        );
        assert_eq!(fades.last(), Some(&0));
        let mut ticks = 0;
        while !s.open {
            s.frame(PAD_DOWN);
            ticks += 1;
            let [_, opened, sliding] = &s.drawn[..3] else {
                panic!();
            };
            assert_eq!(
                sliding.at.x + sliding.w.unwrap(),
                opened.at.x,
                "the sliding cells meet the opening ones, tick {ticks}"
            );
        }
        assert_eq!(ticks, s.edition.video().of(OPEN_AT));
        assert_eq!((s.bar_x, s.intro), (BAR_AT.x, BAR_SLIDING));
        assert_eq!(
            images(&s)[3..],
            [
                BEST_IMAGES - 1,
                NAME_IMAGES + 1,
                NAME_IMAGES + 1,
                PICTURE_IMAGES + 1
            ]
        );
        assert_eq!(s.no, 1, "↓ held from the fade in is no press");
        press(&mut s, 0);
        press(&mut s, PAD_DOWN);
        assert_eq!(s.no, 2);
    }

    #[test]
    fn the_list_ends_after_the_stages_cleared() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let save = Save {
            stages_cleared: [2, 0],
            ..Save::default()
        };
        let mut s = opened(&save);
        assert_eq!(s.marker, MARKER_AT[0], "in before the bar");
        for _ in 0..5 {
            press(&mut s, PAD_DOWN);
        }
        assert_eq!(s.no, 3);
        press(&mut s, PAD_UP);
        assert!(last_key_on(&s, sound::SE_MENU_CURSOR));
        while s.marker != MARKER_AT[1] {
            s.frame(0);
        }
        assert!(last_key_on(&s, sound::SE_MENU_SLIDE), "the marker is in");
        press(&mut s, PAD_RIGHT);
        press(&mut s, PAD_CROSS);
        let pick = finish(&mut s);
        assert!(!pick.back);
        assert_eq!(pick.save.stage, Stage::Jouka);
        assert_eq!(pick.save.layout, None, "no layouts without the code");
        assert!(matches!(s.sound.commands.last(), Some(Command::XaStop)));
    }

    #[test]
    fn the_codes_open_all_stages_japanese_speech_and_the_layouts() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let save = Save {
            chara: AYAME,
            ..Save::default()
        };
        let mut s = opened(&save);
        let other = match s.edition {
            Edition::Us => Edition::Eu,
            Edition::Eu | Edition::Jp | Edition::Jp1 => Edition::Us,
        };
        type_in(&mut s, codes(other)[0].1);
        assert_eq!(s.save.stages_cleared, [0, 0], "the other edition's code");
        enter(&mut s, Code::AllStages);
        assert_eq!(s.save.stages_cleared, [0, 10]);
        assert!(last_key_on(&s, SE_NAMES[AYAME]));
        for _ in 0..12 {
            press(&mut s, PAD_DOWN);
        }
        assert_eq!(s.no, 10);
        enter(&mut s, Code::VoiceJ);
        assert_eq!(s.save.flags, Flags::VOICE_J);
        assert!(images(&s).contains(&BAR_IMAGES[0]));
        enter(&mut s, Code::Layouts);
        assert_eq!(s.save.flags, Flags::VOICE_J | Flags::LAYOUTS);
        assert!(images(&s).contains(&BAR_IMAGES[1]));
        for _ in 0..3 {
            press(&mut s, PAD_RIGHT);
        }
        press(&mut s, PAD_LEFT);
        assert!(last_key_on(&s, SE_MENU_LAYOUT));
        press(&mut s, PAD_CROSS);
        let pick = finish(&mut s);
        assert_eq!(
            (pick.save.stage, pick.save.layout),
            (Stage::Yamijou, Some(1))
        );
    }

    #[test]
    fn triangle_goes_back_with_the_codes_kept() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let mut s = opened(&Save::default());
        enter(&mut s, Code::VoiceJ);
        press(&mut s, PAD_TRIANGLE);
        let pick = finish(&mut s);
        assert!(pick.back);
        assert_eq!(
            (pick.save.flags, pick.save.stage),
            (Flags::VOICE_J, Stage::Akindo)
        );
    }

    #[test]
    fn the_slots_show_the_records_ranks() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let tally = Tally {
            stealth_kills: 10,
            bosses: 1,
            enemies: 12,
            ..Tally::default()
        };
        let akindo = Stage::Akindo;
        let rank = tally.rank(akindo).rank;
        let mut save = Save::default();
        save.records[0][akindo as usize][1] = StageRecord { tally, time: 100 };
        let mut s = opened(&save);
        assert_eq!(images(&s)[3], (i16::from(BEST_IMAGES) + rank) as u8);
        enter(&mut s, Code::Layouts);
        let slots: Vec<_> = (s.drawn[3..6].iter().rev())
            .map(|s| (s.image, s.blend))
            .collect();
        assert_eq!(
            slots,
            [
                (EMPTY_IMAGE, Blend::Opaque),
                (RANK_IMAGES - rank as u8, Blend::Quarter),
                (EMPTY_IMAGE, Blend::Quarter),
            ]
        );
    }
}
