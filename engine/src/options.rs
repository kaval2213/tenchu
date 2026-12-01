//! The options' hub off the title — its items slide in from the sides, × opens one's screen, △ or
//! Start go back to the title. The items of the output and the controls are in the window's menu
//! instead: the rest close up, 3 to a column.

pub mod jp;

use std::io;
use std::mem;
use std::path::Path;

use glam::{IVec2, Vec2};

use crate::card::{self, Card};
use crate::data::Data;
use crate::edition::{Edition, Video};
use crate::effect::Blend;
use crate::hud::Sprite;
use crate::menu::SE_NAMES;
use crate::pad::{PAD_CROSS, PAD_DOWN, PAD_LEFT, PAD_RIGHT, PAD_START, PAD_TRIANGLE, PAD_UP};
use crate::results::{FULL, Patch, Screen, fade_share};
use crate::save::Save;
use crate::sound::{self, MUSIC_RESULTS, Sound, Vab};
use crate::stage::{LAYOUT_NUM, Stage};
use crate::tim::{self, Tim};
use crate::vol::Vol;

/// By `Save::language`.
const ARCS: [&str; 3] = [
    r"DEMO\menu\menu_e.arc",
    r"DEMO\menu\menu_f.arc",
    r"DEMO\menu\menu_i.arc",
];
const US_ARC: &str = r"DEMO\menu\menu_n.arc";
const IMAGES: usize = 30;
const BACKGROUND_IMAGE: u8 = 0;
/// The headings, one under the other: 6 of the first, 5 of the second.
const HEADING_IMAGES: [(u8, i32); 2] = [(1, 6), (2, 5)];
/// The buttons' hints: of the hub, of the choices.
const HINT_IMAGES: [u8; 2] = [3, 4];
const FRAME_IMAGE: u8 = 5;
const ARROW_IMAGE: u8 = 6;
const ITEM_IMAGE: u8 = 7;
const CURSOR_IMAGE: u8 = 8;
/// The 10 items' labels, one under the other.
const LABEL_IMAGE: u8 = 9;
const LABELS: i32 = 10;
/// The choices, one under the other: easy, hard, stereo, mono, on, off.
const CHOICE_IMAGE: u8 = 13;
const CHOICES: i32 = 6;
/// The memory card's: load, save.
const CARD_IMAGE: u8 = 15;
/// English, French, Italian.
const LANGUAGE_IMAGE: u8 = 14;
const LANGUAGES: i32 = 3;
/// The records' images: the digits (10 rows), the names, the ranks (5 rows), the stages (11 rows),
/// the columns' heading, the rank's frame, the time's colon.
const RECORD_DIGITS: u8 = 22;
const RECORD_NAMES: [u8; 2] = [23, 24];
const RECORD_RANKS: u8 = 25;
const RECORD_STAGES: u8 = 26;
const RECORD_HEAD: u8 = 27;
const RECORD_FRAME: u8 = 28;
const RECORD_COLON: u8 = 29;
/// The records' rows — the training, then by `StageInfo::no`.
const RECORD_ORDER: [Stage; 11] = [
    Stage::Tanren,
    Stage::Akindo,
    Stage::Jouka,
    Stage::Cave,
    Stage::Sekisho,
    Stage::Bukeya,
    Stage::Temple,
    Stage::Jouka2,
    Stage::Cave2,
    Stage::Castle,
    Stage::Yamijou,
];
/// The sound test's images: the rows' labels (music, effect), the screen's name, the digits side by
/// side.
const SOUND_LABELS: u8 = 17;
const SOUND_NAME: u8 = 18;
const SOUND_DIGITS: u8 = 21;
const SOUND_DIGIT_WIDTH: i32 = 14;
/// The labels' y at rest.
const SOUND_ROWS: [i32; 2] = [-24, 24];
/// The music of the numbers from 1; 0 stops the XA.
const SOUND_MUSIC: [usize; 19] = [
    12, 13, 0, 1, 2, 26, 27, 3, 4, 5, 6, 7, 8, 11, 14, 30, 15, 9, 10,
];
/// The first tones of the menu's bank.
const SOUND_EFFECTS: usize = 100;
/// The items left on the screen, by their places: down the left column, then the right one.
const PLACES: [usize; 6] = [0, 1, 4, 7, 8, 9];
const COLUMN: usize = 3;
const ROW_STEP: i32 = 34;
const SLIDE: i16 = 250;
const SLIDE_STEP: i16 = 20;
const FADE_STEP: i16 = 9;
/// Out of the open state: all held.
const UNREAD: u16 = u16::MAX;

/// The choice screens the port has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Difficulty,
    MemCard,
    AutoSave,
    Language,
}

impl Choice {
    /// Of the item, by its label's row.
    fn of(item: usize) -> Option<Self> {
        match item {
            1 => Some(Self::Difficulty),
            7 => Some(Self::MemCard),
            8 => Some(Self::AutoSave),
            9 => Some(Self::Language),
            _ => None,
        }
    }

    /// The heading's image and row.
    fn heading(self) -> (usize, i32) {
        match self {
            Self::Difficulty => (0, 2),
            Self::MemCard => (1, 2),
            Self::AutoSave => (1, 3),
            Self::Language => (1, 4),
        }
    }

    /// The image of the choices, the first one's row and how many.
    fn choices(self) -> (u8, i32, i32, usize) {
        match self {
            Self::Difficulty => (CHOICE_IMAGE, CHOICES, 0, 2),
            Self::MemCard => (CARD_IMAGE, 2, 0, 2),
            Self::AutoSave => (CHOICE_IMAGE, CHOICES, 4, 2),
            Self::Language => (LANGUAGE_IMAGE, LANGUAGES, 0, LANGUAGES as usize),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Main,
    Records,
    SoundTest,
    Choice(Choice),
}

#[derive(Clone, Debug, Default)]
struct Records {
    /// `[chara][row][layout]`: `4 − rank`, the image's row; `None` — no record.
    rank: [[[Option<i32>; LAYOUT_NUM]; RECORD_ORDER.len()]; 2],
    /// `[chara][row]`: the best sum, `None` — none to show (below zero too, as −1 in the original),
    /// and the least time, seconds.
    best: [[(Option<i32>, i32); RECORD_ORDER.len()]; 2],
    chara: usize,
    exit: bool,
}

impl Records {
    /// `hz` — ticks a second of the records' times.
    fn new(save: &Save, hz: u32) -> Self {
        let mut r = Self::default();
        for chara in 0..2 {
            for (row, &stage) in RECORD_ORDER.iter().enumerate() {
                let (mut score, mut time) = (None, None::<i32>);
                for layout in 0..LAYOUT_NUM {
                    let record = &save.records[chara][stage as usize][layout];
                    if (record.tally.bosses + record.tally.enemies) == 0 {
                        continue;
                    }
                    let calc = record.tally.rank(stage);
                    r.rank[chara][row][layout] = Some(4 - i32::from(calc.rank));
                    if calc.sum >= 0 {
                        score = score.max(Some(i32::from(calc.sum)));
                    }
                    let t = record.time as i32;
                    time = Some(time.map_or(t, |time| time.min(t)));
                    if stage == Stage::Tanren {
                        break;
                    }
                }
                r.best[chara][row] = (score, time.map_or(0, |t| t.max(0) / hz as i32));
            }
        }
        r
    }
}

/// `y` — what the slide moves the sound test's sprites by.
#[derive(Clone, Debug, Default)]
struct SoundTest {
    effects: Vec<i16>,
    row: Row,
    numbers: [i32; 2],
    y: i32,
}

/// The sound test's rows, from the top; `SoundTest::numbers` by them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Row {
    #[default]
    Music,
    Effect,
}

impl SoundTest {
    fn new(bank: &Vab) -> Self {
        let effects = (0..=i16::MAX).filter(|&id| bank.tone(id).is_some());
        Self {
            effects: effects.take(SOUND_EFFECTS).collect(),
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    FadeIn,
    Open,
    FadeOut,
}

/// What a page's field asks of the hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Stay,
    /// To `Options::next` through the fade.
    Fade,
    /// To it at once.
    Now,
}

pub struct Options {
    /// By `Save::language`: its images and the menu's bank, but the shown one's, which is in
    /// `sound`.
    languages: Vec<(Vec<Tim>, Vab)>,
    /// The language shown.
    language: usize,
    save: Save,
    state: State,
    level: i16,
    page: Page,
    /// `None` — back to the title.
    next: Option<Page>,
    pad: u16,
    prev: u16,
    records: Records,
    sound_test: SoundTest,
    /// `PLACES` of the edition: USA's hub has no Language.
    places: &'static [usize],
    /// Of `places`.
    place: usize,
    /// The page's.
    slide: i16,
    /// The items' x at their places.
    item_x: [i32; PLACES.len()],
    /// The choice and the choices' y, the frame's; the arrow is at the choice's.
    choice: usize,
    choice_y: [i32; 3],
    frame_y: i32,
    /// What the last field drew over the background.
    drawn: Vec<Sprite>,
    /// The sound of the screen shown: the memory card's has it while it shows.
    sound: Sound,
    /// The memory card's screen by `Save::language`, over the save file.
    cards: Vec<Card>,
    /// The memory card's screen after the choices slid out, until it ends.
    card: Option<card::Mode>,
    /// USA's: the save's auto save, off while the memory card's choices show, until △ leaves them.
    auto_save: Option<bool>,
    /// The records' times are of its ticks, the screen's height is its; USA's memory card,
    /// `auto_save`.
    edition: Edition,
}

impl Options {
    /// The images of each language, the menu's bank, the hub at its first item; the save file at
    /// `save_path`.
    pub fn new(data: &Data, save_path: &Path, save: &Save) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let mut languages = Vec::new();
        for language in 0..data.edition().languages() {
            languages.push((
                menu_images(&mut vol, language)?,
                sound::menu_bank(&mut vol, language)?,
            ));
        }
        let mut sound = Sound::xa_only(data)?;
        sound.bank = mem::take(&mut languages[save.language].1);
        let cards =
            (0..data.edition().languages()).map(|language| Card::load(data, save_path, language));
        Ok(Self {
            languages,
            language: save.language,
            save: save.clone(),
            state: State::FadeIn,
            level: FULL,
            page: Page::Main,
            next: Some(Page::Main),
            pad: UNREAD,
            prev: UNREAD,
            records: Records::default(),
            sound_test: SoundTest::default(),
            places: match data.edition().languages() {
                1 => &PLACES[..PLACES.len() - 1],
                _ => &PLACES,
            },
            place: 0,
            slide: SLIDE,
            item_x: [0; PLACES.len()],
            choice: 0,
            choice_y: [0; 3],
            frame_y: 0,
            drawn: Vec::new(),
            sound,
            cards: cards.collect::<io::Result<_>>()?,
            card: None,
            auto_save: None,
            edition: data.edition(),
        })
    }

    /// The headings' y; the hints' is its negative.
    fn top(&self) -> i32 {
        24 - self.edition.video().half_lines()
    }

    /// The memory card's screen while it shows: over the background, of the images shown's
    /// language.
    pub fn card(&self) -> Option<&Card> {
        (self.card.is_some() && (self.slide == 0)).then(|| &self.cards[self.language])
    }

    /// Of the images shown.
    pub fn language(&self) -> usize {
        self.language
    }

    fn image(&self, image: u8) -> &Tim {
        &self.languages[self.language].0[usize::from(image)]
    }

    /// A row of `rows` of `image`, its middle at `at`.
    fn row(&self, image: u8, rows: i32, row: i32, at: IVec2, blend: Blend) -> Sprite {
        row_of(
            &self.languages[self.language].0,
            image,
            rows,
            row,
            at,
            blend,
        )
    }

    /// A field; at the end the save with the options picked.
    fn field(&mut self, cur: u16) -> Option<Save> {
        (self.prev, self.pad) = match self.state {
            State::Open => (self.pad, cur),
            _ => (UNREAD, UNREAD),
        };
        self.drawn.clear();
        let next = match self.page {
            Page::Main => self.main(),
            Page::Records => self.show_records(),
            Page::SoundTest => self.sound_test(),
            Page::Choice(choice) => self.choose(choice),
        };
        // The state after the switch to the next page.
        let mut switch = None;
        match next {
            Next::Stay => {}
            Next::Fade => self.state = State::FadeOut,
            Next::Now => switch = Some(State::Open),
        }
        if switch.is_none() {
            match self.state {
                State::FadeIn => {
                    self.level -= FADE_STEP;
                    if self.level <= 0 {
                        self.state = State::Open;
                        self.level = 0;
                    }
                }
                State::FadeOut => {
                    self.level += FADE_STEP;
                    if self.level >= FULL {
                        self.level = FULL;
                        switch = Some(State::FadeIn);
                    }
                }
                State::Open => {}
            }
        }
        let state = switch?;
        if self.language != self.save.language {
            let shown = mem::take(&mut self.sound.bank);
            self.languages[self.language].1 = shown;
            self.language = self.save.language;
            self.sound.bank = mem::take(&mut self.languages[self.language].1);
        }
        let Some(page) = self.next else {
            return Some(self.save.clone());
        };
        self.load(page);
        self.state = state;
        None
    }

    /// Opens `page`.
    fn load(&mut self, page: Page) {
        self.page = page;
        self.slide = SLIDE;
        let choice = match page {
            Page::Main => return,
            Page::Records => {
                self.records = Records::new(&self.save, self.edition.video().hz());
                self.sound.play_music(MUSIC_RESULTS, true);
                return;
            }
            Page::SoundTest => {
                self.sound_test = SoundTest::new(&self.sound.bank);
                return;
            }
            Page::Choice(choice) => choice,
        };
        let (.., count) = choice.choices();
        if (choice == Choice::MemCard) && (self.edition == Edition::Us) {
            self.auto_save = Some(mem::take(&mut self.save.auto_save));
        }
        self.choice = match choice {
            Choice::Difficulty => usize::from(self.save.difficulty != 0),
            Choice::MemCard => 0,
            Choice::AutoSave => usize::from(!self.save.auto_save),
            Choice::Language if self.save.language < count => self.save.language,
            Choice::Language => 0,
        };
    }

    /// `y` of the choice `i` of `count` at rest.
    fn choice_at(i: usize, count: usize) -> i32 {
        match count {
            2 if i == 0 => -20,
            2 => 20,
            _ => i as i32 * 28 - 28,
        }
    }

    /// The hub's field.
    fn main(&mut self) -> Next {
        let width = self.image(ITEM_IMAGE).width as i32;
        let center = |place: usize| match place < COLUMN {
            true => width / 2 - 164,
            false => 164 - width / 2,
        };
        let side = |place: usize| if place < COLUMN { -1 } else { 1 };
        if self.slide > 0 {
            self.slide = (self.slide - SLIDE_STEP).max(0);
            for place in 0..PLACES.len() {
                self.item_x[place] = center(place) + side(place) * i32::from(self.slide);
            }
        } else if self.slide < 0 {
            self.slide += SLIDE_STEP;
            if self.slide >= 0 {
                if self.next != Some(Page::Records) {
                    return Next::Now;
                }
                // The fade goes on: the items stay where they were, past the edges.
                self.slide = 0;
                return Next::Stay;
            }
            for place in 0..PLACES.len() {
                self.item_x[place] =
                    center(place) + side(place) * (i32::from(SLIDE) + i32::from(self.slide));
            }
        }
        // Slot 9, the last sorted first: the items from the last, then the hint and the heading.
        let mut back = Vec::new();
        if self.slide == 0 {
            let (image, rows) = HEADING_IMAGES[0];
            back.push(self.row(image, rows, 0, IVec2::new(0, self.top()), Blend::Opaque));
            back.push(Sprite::new(
                HINT_IMAGES[0],
                IVec2::new(0, -self.top()),
                Blend::Opaque,
            ));
        }
        let mut subtracted = Vec::new();
        let mut added = Vec::new();
        for (place, &item) in self.places.iter().enumerate() {
            let at = IVec2::new(
                self.item_x[place],
                (place % COLUMN) as i32 * ROW_STEP - ROW_STEP,
            );
            let chosen = place == self.place;
            let label_at = at + IVec2::new(0, if item < 5 { 2 } else { -2 });
            let label = |color: [u8; 3], blend| Sprite {
                color,
                ..self.row(LABEL_IMAGE, LABELS, item as i32, label_at, blend)
            };
            let under = label([self.edition.video().pick(63, 128); 3], Blend::Subtract);
            if chosen && (self.edition.video() == Video::Pal) {
                subtracted.push(under.clone());
            }
            subtracted.push(under);
            let color = match chosen {
                true => [0xe3, 0x00, 0x10],
                false => [0x22, 0x00, 0x57],
            };
            added.push(label(color, Blend::Add));
            back.push(Sprite {
                scale: if place < COLUMN {
                    Vec2::ONE
                } else {
                    -Vec2::ONE
                },
                ..Sprite::new(
                    ITEM_IMAGE,
                    at,
                    if chosen { Blend::Opaque } else { Blend::Half },
                )
            });
        }
        let at = IVec2::new(
            self.item_x[self.place],
            (self.place % COLUMN) as i32 * ROW_STEP - ROW_STEP,
        );
        back.reverse();
        subtracted.reverse();
        added.reverse();
        self.drawn = back;
        self.drawn.push(Sprite::new(CURSOR_IMAGE, at, Blend::Add));
        self.drawn.extend(subtracted);
        self.drawn.extend(added);
        if (self.prev != 0) || (self.slide != 0) {
            return Next::Stay;
        }
        let pad = self.pad;
        if pad & (PAD_LEFT | PAD_DOWN | PAD_RIGHT | PAD_UP) != 0 {
            let shown = self.place;
            let row = self.place % COLUMN;
            match pad {
                PAD_UP if row > 0 => self.place -= 1,
                PAD_DOWN if row < COLUMN - 1 => self.place += 1,
                PAD_LEFT if self.place >= COLUMN => self.place -= COLUMN,
                PAD_RIGHT if self.place < COLUMN => self.place += COLUMN,
                _ => {}
            }
            self.place = self.place.min(self.places.len() - 1);
            if shown != self.place {
                self.sound.key_on(sound::SE_MENU_CURSOR, sound::LOUD);
            }
        } else if pad & (PAD_START | PAD_CROSS | PAD_TRIANGLE) != 0 {
            let page = match self.places[self.place] {
                0 => Some(Page::Records),
                4 => Some(Page::SoundTest),
                item => Choice::of(item).map(Page::Choice),
            };
            if (pad == PAD_CROSS) && page.is_none() {
                return Next::Stay;
            }
            self.sound.key_on(sound::SE_MENU_OK, sound::LOUD);
            self.slide = -SLIDE;
            match pad {
                PAD_CROSS if page == Some(Page::Records) => {
                    self.next = page;
                    return Next::Fade;
                }
                PAD_CROSS => self.next = page,
                PAD_TRIANGLE | PAD_START => {
                    self.next = None;
                    return Next::Fade;
                }
                _ => {}
            }
        }
        Next::Stay
    }

    /// The records' field.
    fn show_records(&mut self) -> Next {
        let r = &self.records;
        // In the order sorted, with their OT slots.
        let mut sorted = Vec::new();
        for (chara, &image) in RECORD_NAMES.iter().enumerate() {
            let at = IVec2::new(40 + 80 * chara as i32, self.top());
            let blend = if chara == r.chara {
                Blend::Opaque
            } else {
                Blend::Quarter
            };
            sorted.push((9, Sprite::new(image, at, blend)));
        }
        let (heading, rows) = HEADING_IMAGES[0];
        sorted.push((
            9,
            self.row(heading, rows, 1, IVec2::new(-90, self.top()), Blend::Opaque),
        ));
        sorted.push((9, self.hint_right()));
        let digits = |sorted: &mut Vec<(u8, Sprite)>, n: String, mut x: i32, y: i32| {
            for d in n.bytes().rev() {
                let digit = i32::from(d - b'0');
                sorted.push((
                    5,
                    self.row(RECORD_DIGITS, 10, digit, IVec2::new(x, y), Blend::Add),
                ));
                x -= 6;
            }
        };
        let time = |sorted: &mut Vec<(u8, Sprite)>, seconds: i32, y: i32| {
            digits(sorted, format!("{:02}", seconds % 60), 151, y - 63);
            digits(sorted, format!("{}", seconds / 60), 133, y - 63);
            sorted.push((
                3,
                Sprite::new(RECORD_COLON, IVec2::new(139, y - 63), Blend::Add),
            ));
        };
        let rank = |sorted: &mut Vec<(u8, Sprite)>, rank: i32, x: i32, y: i32| {
            sorted.push((
                2,
                self.row(RECORD_RANKS, 5, rank, IVec2::new(x, y - 65), Blend::Opaque),
            ));
            sorted.push((
                3,
                Sprite::new(RECORD_FRAME, IVec2::new(x, y - 64), Blend::Add),
            ));
        };
        let stage = |sorted: &mut Vec<(u8, Sprite)>, row: i32, y: i32| {
            let at = IVec2::new(-132, y - 65);
            sorted.push((3, self.row(RECORD_STAGES, 11, row, at, Blend::Add)));
        };
        let mut n = 0;
        for row in 1..RECORD_ORDER.len() {
            for (layout, &shown) in r.rank[r.chara][row].iter().enumerate() {
                if let Some(shown) = shown {
                    rank(&mut sorted, shown, layout as i32 * 67 - 77, n * 15);
                }
            }
            if let (Some(score), seconds) = r.best[r.chara][row] {
                let y = n * 15;
                digits(&mut sorted, score.to_string(), 116, y - 63);
                n += 1;
                time(&mut sorted, seconds, y);
                stage(&mut sorted, row as i32 - 1, y);
            }
        }
        if let Some(shown) = r.rank[r.chara][0][0] {
            let y = n * 15;
            rank(&mut sorted, shown, -77, y);
            n += 1;
            time(&mut sorted, r.best[r.chara][0].1, y);
            stage(&mut sorted, RECORD_ORDER.len() as i32 - 1, y);
        }
        if n != 0 {
            sorted.push((3, Sprite::new(RECORD_HEAD, IVec2::new(25, -77), Blend::Add)));
        }
        self.drawn = in_slots(sorted);
        if (self.prev != 0) || self.records.exit {
            return Next::Stay;
        }
        let pad = self.pad;
        if pad & (PAD_LEFT | PAD_RIGHT) != 0 {
            let shown = self.records.chara;
            self.records.chara = usize::from(pad != PAD_LEFT);
            if shown != self.records.chara {
                self.sound.key_on(SE_NAMES[self.records.chara], sound::LOUD);
            }
        } else if pad == PAD_TRIANGLE {
            self.records.exit = true;
            self.sound.xa_stop();
            self.sound.key_on(sound::SE_MENU_OK, sound::LOUD);
            self.next = Some(Page::Main);
            return Next::Fade;
        }
        Next::Stay
    }

    /// The sound test's field.
    fn sound_test(&mut self) -> Next {
        if self.slide > 0 {
            self.slide = (self.slide - SLIDE_STEP).max(0);
            self.sound_test.y = -i32::from(self.slide);
        } else if self.slide < 0 {
            self.slide += SLIDE_STEP;
            if self.slide >= 0 {
                return Next::Now;
            }
            self.sound_test.y = -i32::from(self.slide + SLIDE);
        }
        let t = &self.sound_test;
        let mut sorted = Vec::new();
        if self.slide == 0 {
            let (heading, rows) = HEADING_IMAGES[0];
            let at = IVec2::new(0, self.top());
            sorted.push((9, self.row(heading, rows, 5, at, Blend::Opaque)));
            let hint = Sprite::new(HINT_IMAGES[0], IVec2::new(0, -self.top()), Blend::Opaque);
            sorted.push((9, hint));
        }
        let name = Sprite::new(SOUND_NAME, IVec2::new(0, t.y), Blend::Opaque);
        sorted.push((9, name));
        for (row, &y) in SOUND_ROWS.iter().enumerate() {
            let level = if row == t.row as usize { 128 } else { 32 };
            let at = IVec2::new(-25, y + t.y);
            sorted.push((
                8,
                Sprite {
                    color: [level; 3],
                    ..self.row(SOUND_LABELS, 2, row as i32, at, Blend::Subtract)
                },
            ));
        }
        // Two digits 16 apart.
        let h = self.image(SOUND_DIGITS).height as i32;
        for (&y, &n) in SOUND_ROWS.iter().zip(&t.numbers) {
            for (i, digit) in [n / 10, n % 10].into_iter().enumerate() {
                let at = IVec2::new(65 + 16 * i as i32, y + t.y);
                sorted.push((
                    7,
                    Sprite {
                        u: digit * SOUND_DIGIT_WIDTH,
                        w: Some(SOUND_DIGIT_WIDTH),
                        pivot: Some(IVec2::new(SOUND_DIGIT_WIDTH / 2, h / 2)),
                        ..Sprite::new(SOUND_DIGITS, at, Blend::Subtract)
                    },
                ));
            }
        }
        self.drawn = in_slots(sorted);
        if (self.prev != 0) || (self.slide != 0) {
            return Next::Stay;
        }
        let pad = self.pad;
        let t = &mut self.sound_test;
        if pad & (PAD_LEFT | PAD_RIGHT) != 0 {
            let step = if pad == PAD_RIGHT { 1 } else { -1 };
            let count = match t.row {
                Row::Music => SOUND_MUSIC.len() + 1,
                Row::Effect => SOUND_EFFECTS,
            };
            let n = &mut t.numbers[t.row as usize];
            *n = (*n + step).rem_euclid(count as i32);
        } else if pad & (PAD_DOWN | PAD_UP) != 0 {
            let row = match pad {
                PAD_UP => Row::Music,
                PAD_DOWN => Row::Effect,
                _ => t.row,
            };
            if row != t.row {
                t.row = row;
                self.sound.key_on(sound::SE_MENU_CURSOR, sound::LOUD);
            }
        } else if pad == PAD_TRIANGLE {
            self.sound.xa_stop();
            self.sound.key_on(sound::SE_MENU_OK, sound::LOUD);
            self.slide = -SLIDE;
            self.next = Some(Page::Main);
        } else if pad == PAD_CROSS {
            match (t.row, t.numbers[0]) {
                (Row::Effect, _) => self
                    .sound
                    .key_on(t.effects[t.numbers[1] as usize], sound::LOUD),
                (_, 0) => self.sound.xa_stop(),
                (_, n) => self.sound.play_music(SOUND_MUSIC[n as usize - 1], true),
            }
        }
        Next::Stay
    }

    /// The right half of the hub's hint, by the language.
    fn hint_right(&self) -> Sprite {
        let tim = self.image(HINT_IMAGES[0]);
        let (w, h) = (tim.width as i32, tim.height as i32);
        let (cut, pivot) = match self.language {
            1 => (24, w / 2 / 2 - 24),
            2 => (16, w / 2 / 2 - 16),
            _ => (2, w / 2 / 2),
        };
        let width = w / 2 - cut;
        Sprite {
            u: width + 2 * cut,
            w: Some(width),
            pivot: Some(IVec2::new(pivot, h / 2)),
            ..Sprite::new(HINT_IMAGES[0], IVec2::new(0, -self.top()), Blend::Opaque)
        }
    }

    /// A choice's field.
    fn choose(&mut self, choice: Choice) -> Next {
        let (image, rows, first, count) = choice.choices();
        if self.slide > 0 {
            self.slide = (self.slide - SLIDE_STEP).max(0);
            let slide = i32::from(self.slide);
            self.frame_y = -slide;
            for (i, y) in self.choice_y.iter_mut().enumerate().take(count) {
                *y = Self::choice_at(i, count) - slide;
            }
        } else if self.slide < 0 {
            self.slide += SLIDE_STEP;
            if let (0.., Some(mode)) = (self.slide, self.card) {
                self.slide = 0;
                let card = &mut self.cards[self.language];
                card.start(&self.save, mode);
                mem::swap(&mut self.sound, card.sound());
            } else if self.slide >= 0 {
                return Next::Now;
            }
            let slide = i32::from(self.slide);
            self.frame_y = -(slide + i32::from(SLIDE));
            for (i, y) in self.choice_y.iter_mut().enumerate().take(count) {
                *y = Self::choice_at(i, count) - i32::from(SLIDE) - slide;
            }
        }
        if (self.slide == 0) && (self.card.is_some()) {
            let card = &mut self.cards[self.language];
            if card.frame(self.pad).is_some() {
                self.save = card.save().clone();
                mem::swap(&mut self.sound, card.sound());
                self.card = None;
                self.slide = SLIDE;
            }
            return Next::Stay;
        }
        let card = choice == Choice::MemCard;
        // Slot 9, the last sorted first: the frame, the hint (the hub's at the memory card), the
        // heading; slot 8: the choices from the last, then the arrow's shadow; slot 7: the arrow,
        // none at the memory card.
        let mut drawn = vec![Sprite::new(
            FRAME_IMAGE,
            IVec2::new(0, self.frame_y),
            Blend::Opaque,
        )];
        if self.slide == 0 {
            drawn.push(Sprite::new(
                HINT_IMAGES[usize::from(!card)],
                IVec2::new(0, -self.top()),
                Blend::Opaque,
            ));
            let (heading, row) = choice.heading();
            let (heading, rows) = HEADING_IMAGES[heading];
            drawn.push(self.row(heading, rows, row, IVec2::new(0, self.top()), Blend::Opaque));
        }
        for i in (0..count).rev() {
            let level = if i == self.choice { 128 } else { 32 };
            let at = IVec2::new(if card { 0 } else { 15 }, self.choice_y[i]);
            drawn.push(Sprite {
                color: [level; 3],
                ..self.row(image, rows, first + i as i32, at, Blend::Subtract)
            });
        }
        let arrow = |color, blend| Sprite {
            color,
            ..Sprite::new(
                ARROW_IMAGE,
                IVec2::new(-38, self.choice_y[self.choice]),
                blend,
            )
        };
        if !card {
            drawn.push(arrow([0xff; 3], Blend::Subtract));
            drawn.push(arrow([0x8f, 0x08, 0x0a], Blend::Add));
        }
        self.drawn = drawn;
        if (self.prev != 0) || (self.slide != 0) {
            return Next::Stay;
        }
        let pad = self.pad;
        if pad & (PAD_DOWN | PAD_UP) != 0 {
            let shown = self.choice;
            match pad {
                PAD_UP if self.choice > 0 => self.choice -= 1,
                PAD_DOWN if self.choice < count - 1 => self.choice += 1,
                _ => {}
            }
            if shown != self.choice {
                self.sound.key_on(sound::SE_MENU_CURSOR, sound::LOUD);
            }
        } else if pad & (PAD_CROSS | PAD_TRIANGLE) != 0 {
            self.sound.key_on(sound::SE_MENU_OK, sound::LOUD);
            self.slide = -SLIDE;
            self.next = Some(Page::Main);
            if pad == PAD_TRIANGLE {
                if let (Choice::MemCard, Some(on)) = (choice, self.auto_save.take()) {
                    self.save.auto_save = on;
                }
            } else {
                match choice {
                    Choice::Difficulty => self.save.difficulty = self.choice as u8,
                    Choice::MemCard if self.choice == 0 => self.card = Some(card::Mode::Load),
                    Choice::MemCard => self.card = Some(card::Mode::Save),
                    Choice::AutoSave => self.save.auto_save = self.choice == 0,
                    Choice::Language => self.save.language = self.choice,
                }
            }
        }
        Next::Stay
    }
}

/// A row of `rows` of `images[image]`, its middle at `at`.
fn row_of(images: &[Tim], image: u8, rows: i32, row: i32, at: IVec2, blend: Blend) -> Sprite {
    let tim = &images[usize::from(image)];
    let h = tim.height as i32 / rows;
    Sprite {
        v: h * row,
        h: Some(h),
        pivot: Some(IVec2::new(tim.width as i32 / 2, h / 2)),
        ..Sprite::new(image, at, blend)
    }
}

/// The menu's images of `language`.
fn menu_images(vol: &mut Vol, language: usize) -> io::Result<Vec<Tim>> {
    let path = vol.edition().by_language(language, ARCS, US_ARC);
    tim::arc_images(vol, path, IMAGES)
}

/// The language select at a cold start, without the memory card: the languages in English, ↑↓ and
/// ×.
pub struct LangSelect {
    images: Vec<Tim>,
    choice: usize,
    /// A press is a change from none held.
    prev: u16,
    /// Past the loading tick, which draws nothing.
    loaded: bool,
    drawn: Vec<Sprite>,
    sound: Sound,
}

impl LangSelect {
    /// The menu's images and bank in English, as the save is at a cold start.
    pub fn new(data: &Data) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let mut sound = Sound::xa_only(data)?;
        sound.bank = sound::menu_bank(&mut vol, 0)?;
        Ok(Self {
            images: menu_images(&mut vol, 0)?,
            choice: 0,
            // Uninitialised in the original: held, as the hub's `UNREAD`.
            prev: UNREAD,
            loaded: false,
            drawn: Vec::new(),
            sound,
        })
    }
}

impl Screen for LangSelect {
    /// `Save::language`.
    type Pick = usize;

    /// A tick: one step, not two fields.
    fn frame(&mut self, cur: u16) -> Option<usize> {
        let pad = if self.prev == 0 { cur } else { 0 };
        self.prev = cur;
        self.drawn.clear();
        if !mem::replace(&mut self.loaded, true) {
            return None;
        }
        match pad {
            PAD_CROSS => {
                self.sound.key_on(sound::SE_MENU_OK, sound::LOUD);
                return Some(self.choice);
            }
            PAD_UP if self.choice > 0 => {
                self.sound.key_on(sound::SE_MENU_CURSOR, sound::LOUD);
                self.choice -= 1;
            }
            PAD_DOWN if self.choice < LANGUAGES as usize - 1 => {
                self.sound.key_on(sound::SE_MENU_CURSOR, sound::LOUD);
                self.choice += 1;
            }
            _ => {}
        }
        let (heading, rows) = HEADING_IMAGES[1];
        let mut sorted = vec![(
            1,
            row_of(
                &self.images,
                heading,
                rows,
                4,
                IVec2::new(0, -104),
                Blend::Opaque,
            ),
        )];
        // The left part of the hub's hint.
        let hint = &self.images[usize::from(HINT_IMAGES[0])];
        let (w, h) = (hint.width as i32, hint.height as i32);
        sorted.push((
            1,
            Sprite {
                w: Some(w / 2 + 6),
                pivot: Some(IVec2::new(w / 2 / 2, h / 2)),
                ..Sprite::new(HINT_IMAGES[0], IVec2::new(0, 104), Blend::Opaque)
            },
        ));
        sorted.push((2, Sprite::new(FRAME_IMAGE, IVec2::ZERO, Blend::Opaque)));
        for i in 0..LANGUAGES {
            let level = if i as usize == self.choice { 128 } else { 32 };
            let at = IVec2::new(0, i * 26 - 26);
            sorted.push((
                1,
                Sprite {
                    color: [level; 3],
                    ..row_of(
                        &self.images,
                        LANGUAGE_IMAGE,
                        LANGUAGES,
                        i,
                        at,
                        Blend::Subtract,
                    )
                },
            ));
        }
        self.drawn = in_slots(sorted);
        None
    }

    /// No background: black.
    fn sprites(&self) -> Vec<Sprite> {
        self.drawn.clone()
    }

    fn images(&self) -> &[Tim] {
        &self.images
    }

    fn sound(&mut self) -> &mut Sound {
        &mut self.sound
    }
}

/// The sprites by their OT slots in the order sorted: the higher slot drawn first; in a slot, the
/// last sorted.
pub(crate) fn in_slots(mut sorted: Vec<(u8, Sprite)>) -> Vec<Sprite> {
    sorted.reverse();
    sorted.sort_by_key(|&(slot, _)| std::cmp::Reverse(slot));
    sorted.into_iter().map(|(_, sprite)| sprite).collect()
}

impl Screen for Options {
    type Pick = Save;

    /// A tick with the buttons `cur`: two fields.
    fn frame(&mut self, cur: u16) -> Option<Save> {
        self.field(cur).or_else(|| self.field(cur))
    }

    /// The background (slot 10): the whole screen.
    fn patches(&self) -> Vec<Patch> {
        vec![Patch::full(BACKGROUND_IMAGE, self.image(BACKGROUND_IMAGE))]
    }

    fn sprites(&self) -> Vec<Sprite> {
        self.drawn.clone()
    }

    fn fade(&self) -> f32 {
        match self.state {
            State::Open => 0.0,
            State::FadeIn | State::FadeOut => fade_share(self.level),
        }
    }

    /// Of the language shown: another one's after × on a language.
    fn images(&self) -> &[Tim] {
        &self.languages[self.language].0
    }

    /// The memory card's while it shows.
    fn sound(&mut self) -> &mut Sound {
        match self.card() {
            Some(_) => self.cards[self.language].sound(),
            None => &mut self.sound,
        }
    }

    /// The memory card's while it shows.
    fn backs(&self) -> bool {
        self.card().is_none_or(Card::backs)
    }
}

#[cfg(test)]
mod tests;
