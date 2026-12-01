//! Japan's settings: of the 7 rows the 4 not in the window's menu one
//! under the other, the sound test and the memory card's screen over the save file (no card to
//! insert or to format, the file is there at once). Two fields a tick.

use std::io;
use std::path::{Path, PathBuf};

use glam::IVec2;

use super::in_slots;
use crate::card::{BOX_SIZE, blue_box, glyphs};
use crate::data::{Data, Module};
use crate::edition::Edition;
use crate::effect::Blend;
use crate::exe;
use crate::hud::Sprite;
use crate::pad::{PAD_CIRCLE, PAD_CROSS, PAD_DOWN, PAD_LEFT, PAD_RIGHT, PAD_UP};
use crate::results::Screen;
use crate::save::{Flags, Save};
use crate::sound::{self, LOUD, SE_MENU_CURSOR, SE_MENU_LAYOUT, SE_MENU_OK, Sound};
use crate::tim::{self, Tim};
use crate::title::jp::{FIELDS_PER_TICK, FLASH_FULL, SCREEN, SQUARE_PATH, clipped, flash, put};

const ARC: &str = r"DEMO\open04.arc";
/// `Options::images`: `open04.arc`'s, then `dummy2.tim`.
const BACKGROUND: u8 = 0;
/// The 7 rows' labels one under the other, of [`LABEL_HEIGHT`]; the screens' headings too.
const LABELS: u8 = 2;
const LABEL_HEIGHT: i32 = 23;
const LABELS_X: i32 = 14;
/// The sound test's rows, of [`TEST_HEIGHT`].
const TEST_ROWS: u8 = 4;
const TEST_HEIGHT: i32 = 24;
const TEST_X: i32 = 26;
/// The values one under the other, of [`VALUE_HEIGHT`]: easy, hard first.
const VALUES: u8 = 6;
const VALUE_HEIGHT: i32 = 16;
/// The difficulty's two values' top lefts.
const DIFFICULTY_AT: [IVec2; 2] = [IVec2::new(152, 22), IVec2::new(224, 22)];
/// The digits side by side, of [`DIGIT_WIDTH`]; the numbers' tens' x, the ones' 12 right.
const DIGITS: u8 = 7;
const DIGIT_WIDTH: i32 = 16;
const DIGITS_X: i32 = 144;
const SQUARE: u8 = 8;
/// The card screen's rows, of [`CARD_HEIGHT`].
const CARD_ROWS: u8 = 5;
const CARD_HEIGHT: i32 = 24;
const CARD_X: i32 = 26;
/// The auto-save's two values' top lefts: on, off.
const AUTO_SAVE_AT: [IVec2; 2] = [IVec2::new(150, 74), IVec2::new(222, 74)];
/// The blue box under the question's yes or no.
const BOX: u8 = SQUARE + 1;
const YES_AT: IVec2 = IVec2::new(184, 198);
const NO_AT: IVec2 = IVec2::new(248, 198);
/// The memory card's messages from here, by their number; in the kanji font's window.
const MESSAGES: u8 = BOX + 1;
const MESSAGE_COUNT: u32 = 22;
const WINDOW: IVec2 = IVec2::new(136, 150);
/// The messages' numbers: [`NO_DATA`] — no such file.
const NO_DATA: u8 = 5;
const READING: u8 = 10;
const WRITING: u8 = 11;
const READ_DONE: u8 = 12;
const WRITE_DONE: u8 = 13;
const READ_FAILED: u8 = 17;
const WRITE_FAILED: u8 = 18;
const OVERWRITE_ASK: u8 = 19;
const CHECKING: u8 = 20;
/// Fields the done messages stay.
const DONE_FIELDS: i32 = 60;
/// The music's numbers (0 — none), the effects'.
const MUSIC_NUMBERS: usize = 17;
const EFFECT_NUMBERS: usize = 100;
/// The first tones of the bank; number 15 plays the last.
const TONES: usize = 101;
const ODD_EFFECT: usize = 15;
/// Fields an effect's arrow is held before it counts on, then every 4th.
const HOLD: i32 = 21;
const ARROWS: u16 = PAD_UP | PAD_RIGHT | PAD_DOWN | PAD_LEFT;

/// The rows left, by their labels' row: サウンドモード, 音量設定 and 振動 are the window's menu's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Difficulty,
    SoundTest,
    Card,
    Exit,
}

const ITEMS: [Item; 4] = [Item::Difficulty, Item::SoundTest, Item::Card, Item::Exit];

impl Item {
    /// Its row in [`LABELS`].
    fn label(self) -> i32 {
        match self {
            Self::Difficulty => 0,
            Self::SoundTest => 3,
            Self::Card => 4,
            Self::Exit => 6,
        }
    }
}

/// The sound test's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TestRow {
    Music,
    Effect,
    Back,
}

const TEST: [TestRow; 3] = [TestRow::Music, TestRow::Effect, TestRow::Back];

/// The card screen's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CardRow {
    AutoSave,
    Load,
    Save,
    Back,
}

const CARD: [CardRow; 4] = [
    CardRow::AutoSave,
    CardRow::Load,
    CardRow::Save,
    CardRow::Back,
];

/// The card's work for the next field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Load,
    /// Is a file there.
    Check,
    Write,
    /// The write a field later.
    WriteNext,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Main,
    SoundTest,
    Card,
}

pub struct Options {
    images: Vec<Tim>,
    save: Save,
    page: Page,
    /// Of [`ITEMS`], [`TEST`].
    item: usize,
    test_row: usize,
    /// By [`TestRow::Music`], [`TestRow::Effect`].
    numbers: [usize; 2],
    hold: i32,
    tones: Vec<i16>,
    /// The save file.
    path: PathBuf,
    /// Of [`CARD`].
    card_row: usize,
    /// Of the messages, 0 — none.
    message: u8,
    job: Option<Job>,
    /// Yes picked in the question.
    yes: bool,
    done_for: i32,
    /// The flash's passes from the exit's press.
    leaving: Option<i32>,
    held: u16,
    pressed: u16,
    drawn: Vec<Sprite>,
    sound: Sound,
    edition: Edition,
}

impl Options {
    /// With the buttons `held` at its start, the save file at `path`, the sound test's `numbers`
    /// from the last visit since the logos: the title's music stops.
    pub fn new(
        data: &Data,
        path: &Path,
        save: &Save,
        held: u16,
        numbers: [usize; 2],
    ) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let mut images = tim::arc_images(&mut vol, ARC, usize::from(DIGITS) + 1)?;
        images.push(vol.parse(SQUARE_PATH, Tim::parse)?);
        images.push(blue_box());
        let exe = data.exe(Module::Menu)?;
        let messages = exe::table(exe.addrs().mc_card_msgs, "mc_card_msgs")?;
        for i in 0..MESSAGE_COUNT {
            images.push(glyphs(&exe.cstr(exe.u32(messages + 4 * i)?)?));
        }
        let mut sound = sound::menu_sound(data, &mut vol, save)?;
        sound.xa_stop();
        Ok(Self {
            images,
            save: save.clone(),
            page: Page::Main,
            item: 0,
            test_row: 0,
            numbers,
            hold: 0,
            tones: Vec::new(),
            path: path.to_owned(),
            card_row: 0,
            message: 0,
            job: None,
            yes: false,
            done_for: 0,
            leaving: None,
            held,
            pressed: 0,
            drawn: Vec::new(),
            sound,
            edition: data.edition(),
        })
    }

    /// A field with the buttons `cur`; at the end of the flash the save with the difficulty picked.
    fn field(&mut self, cur: u16) -> Option<Save> {
        let prev = self.pressed;
        self.pressed = cur & !self.held;
        self.held = cur;
        let mut drawn = Vec::new();
        let background = clipped(BACKGROUND, IVec2::ZERO, SCREEN, IVec2::ZERO, Blend::Opaque);
        put(&mut drawn, 100, background);
        let left = match self.page {
            Page::Main => self.main(&mut drawn, prev),
            Page::SoundTest => {
                self.sound_test(&mut drawn, prev);
                false
            }
            Page::Card => {
                self.card(&mut drawn, prev);
                false
            }
        };
        self.drawn = in_slots(drawn);
        left.then(|| self.save.clone())
    }

    /// The settings' rows; `true` — the flash at full.
    fn main(&mut self, drawn: &mut Vec<(u8, Sprite)>, prev: u16) -> bool {
        for (place, item) in ITEMS.iter().enumerate() {
            let y = place as i32 * 30 + 18;
            let label = self.label(item.label(), IVec2::new(LABELS_X, y), place == self.item);
            put(drawn, 1, label);
        }
        for (i, &at) in DIFFICULTY_AT.iter().enumerate() {
            let uv = IVec2::new(0, i as i32 * VALUE_HEIGHT);
            let picked = i == usize::from(self.save.difficulty);
            let size = IVec2::new(self.width(VALUES), VALUE_HEIGHT);
            outline(drawn, VALUES, uv, size, at, !picked);
        }
        if let Some(passes) = &mut self.leaving {
            *passes += 1;
            flash(drawn, SQUARE, *passes, Blend::Subtract);
            return *passes >= FLASH_FULL;
        }
        let (pressed, held) = (self.pressed, self.held);
        let n = ITEMS.len();
        if pressed & PAD_UP != 0 {
            self.item = (self.item + n - 1) % n;
            self.sound.key_on(SE_MENU_CURSOR, LOUD);
        } else if pressed & PAD_DOWN != 0 {
            self.item = (self.item + 1) % n;
            self.sound.key_on(SE_MENU_CURSOR, LOUD);
        } else if (ITEMS[self.item] == Item::Difficulty) && (held & (PAD_UP | PAD_DOWN) == 0) {
            // Both arrows at once — twice.
            for arrow in [PAD_LEFT, PAD_RIGHT] {
                if pressed & arrow != 0 {
                    self.save.difficulty ^= 1;
                    self.sound.key_on(SE_MENU_LAYOUT, LOUD);
                }
            }
        }
        let circled = (pressed & PAD_CIRCLE != 0) && (prev == 0) && (pressed & ARROWS == 0);
        if circled {
            match ITEMS[self.item] {
                Item::Difficulty => {}
                Item::Card => {
                    self.sound.key_on(SE_MENU_OK, LOUD);
                    self.card_row = 0;
                    self.message = 0;
                    self.job = None;
                    self.yes = false;
                    self.page = Page::Card;
                }
                Item::SoundTest => {
                    self.sound.key_on(SE_MENU_OK, LOUD);
                    self.test_row = 0;
                    self.hold = 0;
                    let bank = &self.sound.bank;
                    let tones = (0..=i16::MAX).filter(|&id| bank.tone(id).is_some());
                    self.tones = tones.take(TONES).collect();
                    self.page = Page::SoundTest;
                }
                Item::Exit => {
                    self.sound.key_on(SE_MENU_OK, LOUD);
                    self.leaving = Some(0);
                }
            }
        }
        // Rev 1's × has no `else`: after ○ to a screen it leaves when that screen goes back here.
        if (pressed & PAD_CROSS != 0) && (!circled || (self.edition == Edition::Jp1)) {
            self.leaving = Some(0);
        }
        false
    }

    /// The sound test's field.
    fn sound_test(&mut self, drawn: &mut Vec<(u8, Sprite)>, prev: u16) {
        let heading = self.label(Item::SoundTest.label(), IVec2::new(LABELS_X, 18), true);
        put(drawn, 1, heading);
        for i in 0..TEST.len() {
            let at = IVec2::new(TEST_X - i32::from(i == self.test_row), i as i32 * 38 + 56);
            let blend = if i == self.test_row {
                Blend::Opaque
            } else {
                Blend::Half
            };
            let size = IVec2::new(self.width(TEST_ROWS), TEST_HEIGHT);
            let row = clipped(
                TEST_ROWS,
                IVec2::new(0, i as i32 * TEST_HEIGHT),
                size,
                at,
                blend,
            );
            put(drawn, 1, row);
        }
        for (i, &n) in self.numbers.iter().enumerate() {
            let y = i as i32 * 38 + 60;
            for (j, digit) in [n / 10, n % 10].into_iter().enumerate() {
                let uv = IVec2::new(digit as i32 * DIGIT_WIDTH, 0);
                let at = IVec2::new(DIGITS_X + j as i32 * 12, y);
                let size = IVec2::new(DIGIT_WIDTH, self.images[usize::from(DIGITS)].height as i32);
                outline(drawn, DIGITS, uv, size, at, false);
            }
        }
        let (pressed, held) = (self.pressed, self.held);
        let row = TEST[self.test_row];
        let counted = match row {
            TestRow::Music => Some((0, MUSIC_NUMBERS)),
            TestRow::Effect => Some((1, EFFECT_NUMBERS)),
            TestRow::Back => None,
        };
        let step = |n: &mut usize, count: usize, up: bool| {
            *n = if up {
                (*n + 1) % count
            } else {
                (*n + count - 1) % count
            };
        };
        let n = TEST.len();
        if pressed & PAD_UP != 0 {
            self.test_row = (self.test_row + n - 1) % n;
            self.sound.key_on(SE_MENU_CURSOR, LOUD);
        } else if pressed & PAD_DOWN != 0 {
            self.test_row = (self.test_row + 1) % n;
            self.sound.key_on(SE_MENU_CURSOR, LOUD);
        } else if pressed & (PAD_LEFT | PAD_RIGHT) != 0 {
            if let Some((i, count)) = counted {
                step(&mut self.numbers[i], count, pressed & PAD_LEFT == 0);
            }
        } else if held & (PAD_LEFT | PAD_RIGHT) != 0 {
            if row == TestRow::Effect {
                if (self.hold >= HOLD) && (self.hold & 3 == 0) {
                    step(&mut self.numbers[1], EFFECT_NUMBERS, held & PAD_LEFT == 0);
                }
                self.hold += 1;
            }
        } else {
            self.hold = 0;
        }
        let circled = (pressed & PAD_CIRCLE != 0) && (prev == 0) && (pressed & ARROWS == 0);
        if circled {
            match row {
                TestRow::Music => {
                    self.sound.xa_stop();
                    if let Some(music) = self.numbers[0].checked_sub(1) {
                        self.sound.play_music(music, true);
                    }
                }
                TestRow::Effect => {
                    let effect = match self.numbers[1] {
                        ODD_EFFECT => TONES - 1,
                        n => n,
                    };
                    // Fewer tones in the bank: the original's table past them is 0.
                    let tone = self.tones.get(effect).copied().unwrap_or(0);
                    self.sound.key_on(tone, LOUD);
                }
                TestRow::Back => {
                    self.sound.key_on(SE_MENU_OK, LOUD);
                    self.page = Page::Main;
                }
            }
        }
        // Rev 1's × has no `else`.
        if (pressed & PAD_CROSS != 0) && (!circled || (self.edition == Edition::Jp1)) {
            self.page = Page::Main;
        }
    }

    /// The card screen: the card's work of the field before, then the pad.
    fn card(&mut self, drawn: &mut Vec<(u8, Sprite)>, prev: u16) {
        let heading = self.label(Item::Card.label(), IVec2::new(LABELS_X, 26), true);
        put(drawn, 1, heading);
        for i in 0..CARD.len() {
            let picked = i == self.card_row;
            let at = IVec2::new(CARD_X - i32::from(picked), i as i32 * 40 + 68);
            let blend = if picked { Blend::Opaque } else { Blend::Half };
            let size = IVec2::new(self.width(CARD_ROWS), CARD_HEIGHT);
            let uv = IVec2::new(0, i as i32 * CARD_HEIGHT);
            put(drawn, 1, clipped(CARD_ROWS, uv, size, at, blend));
        }
        for (i, &at) in AUTO_SAVE_AT.iter().enumerate() {
            let uv = IVec2::new(0, (4 + i as i32) * VALUE_HEIGHT);
            let size = IVec2::new(self.width(VALUES), VALUE_HEIGHT);
            outline(drawn, VALUES, uv, size, at, self.save.auto_save == (i == 1));
        }
        self.work();
        let asks = self.message == OVERWRITE_ASK;
        let pressed = self.pressed;
        let n = CARD.len();
        if (pressed & PAD_CIRCLE != 0) && (prev == 0) {
            self.sound.key_on(SE_MENU_OK, LOUD);
            if asks {
                (self.message, self.job) = match self.yes {
                    true => (WRITING, Some(Job::WriteNext)),
                    false => (0, None),
                };
            } else {
                match CARD[self.card_row] {
                    CardRow::AutoSave => {}
                    CardRow::Load => {
                        self.yes = false;
                        (self.message, self.job) = (READING, Some(Job::Load));
                    }
                    CardRow::Save => {
                        self.yes = false;
                        (self.message, self.job) = (CHECKING, Some(Job::Check));
                    }
                    CardRow::Back => self.page = Page::Main,
                }
            }
            // × below and the next field's `prev` see none.
            self.pressed = 0;
        } else if pressed & (PAD_UP | PAD_DOWN) != 0 {
            if !asks {
                self.card_row = match pressed & PAD_UP != 0 {
                    true => (self.card_row + n - 1) % n,
                    false => (self.card_row + 1) % n,
                };
                self.sound.key_on(SE_MENU_CURSOR, LOUD);
            }
        } else if pressed & (PAD_LEFT | PAD_RIGHT) != 0 {
            if asks {
                self.yes = pressed & PAD_LEFT != 0;
            } else if CARD[self.card_row] == CardRow::AutoSave {
                self.save.auto_save ^= true;
                self.sound.key_on(SE_MENU_LAYOUT, LOUD);
            }
        }
        if asks {
            let at = if self.yes { YES_AT } else { NO_AT };
            put(
                drawn,
                1,
                clipped(BOX, IVec2::ZERO, BOX_SIZE, at, Blend::Opaque),
            );
        }
        if self.message != 0 {
            let image = MESSAGES + self.message;
            let size = IVec2::new(
                self.width(image),
                self.images[usize::from(image)].height as i32,
            );
            put(
                drawn,
                0,
                clipped(image, IVec2::ZERO, size, WINDOW, Blend::Opaque),
            );
        }
        if self.pressed & PAD_CROSS != 0 {
            if asks {
                (self.message, self.job) = (0, None);
            } else {
                self.page = Page::Main;
            }
        }
        if (self.message == READ_DONE) || (self.message == WRITE_DONE) {
            self.done_for += 1;
            if self.done_for >= DONE_FIELDS {
                self.message = 0;
            }
        }
    }

    /// The card's work, in its order: a load or a write ends it, a check leads to the question or
    /// the write.
    fn work(&mut self) {
        match self.job {
            Some(Job::Load) => {
                self.job = None;
                self.done_for = 0;
                self.message = match Save::read(&self.path) {
                    Ok(Some(save)) => {
                        self.save = save;
                        // The file's retry is cleared but at Rev 1: its next stage keeps it.
                        if self.edition != Edition::Jp1 {
                            self.save.flags = Flags::empty();
                        }
                        READ_DONE
                    }
                    Ok(None) => NO_DATA,
                    Err(e) => {
                        eprintln!("{e}");
                        READ_FAILED
                    }
                };
            }
            Some(Job::Write) => {
                self.job = None;
                self.done_for = 0;
                self.message = match self.save.write(&self.path) {
                    Ok(()) => WRITE_DONE,
                    Err(e) => {
                        eprintln!("{e}");
                        WRITE_FAILED
                    }
                };
            }
            Some(Job::WriteNext) => self.job = Some(Job::Write),
            Some(Job::Check) if self.path.exists() => {
                (self.message, self.job) = (OVERWRITE_ASK, None);
            }
            Some(Job::Check) => (self.message, self.job) = (WRITING, Some(Job::Write)),
            None => {}
        }
    }

    fn width(&self, image: u8) -> i32 {
        self.images[usize::from(image)].width as i32
    }

    /// [`LABELS`]' `row` at `at`: the picked one 2 left and opaque, the others half.
    fn label(&self, row: i32, at: IVec2, picked: bool) -> Option<Sprite> {
        let size = IVec2::new(self.width(LABELS), LABEL_HEIGHT);
        let (at, blend) = match picked {
            true => (at - IVec2::X * 2, Blend::Opaque),
            false => (at, Blend::Half),
        };
        clipped(LABELS, IVec2::new(0, row * LABEL_HEIGHT), size, at, blend)
    }

    /// The sound test's numbers, for the next visit.
    pub fn numbers(&self) -> [usize; 2] {
        self.numbers
    }
}

/// The sprite added (`semi` — half) on 1, its 4 copies a point off diagonally subtracted on 2.
fn outline(
    drawn: &mut Vec<(u8, Sprite)>,
    image: u8,
    uv: IVec2,
    size: IVec2,
    at: IVec2,
    semi: bool,
) {
    let blend = if semi { Blend::Half } else { Blend::Add };
    put(drawn, 1, clipped(image, uv, size, at, blend));
    for off in [
        IVec2::new(1, 1),
        IVec2::new(1, -1),
        IVec2::new(-1, -1),
        IVec2::new(-1, 1),
    ] {
        put(
            drawn,
            2,
            clipped(image, uv, size, at + off, Blend::Subtract),
        );
    }
}

impl Screen for Options {
    type Pick = Save;

    /// Two fields; the pad is read anew each: a press only in the first.
    fn frame(&mut self, cur: u16) -> Option<Save> {
        (0..FIELDS_PER_TICK).find_map(|_| self.field(cur))
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::Command;

    fn options_at(path: &Path) -> Option<Options> {
        let data = crate::data::tests::data();
        let edition = data.edition();
        edition
            .japan()
            .then(|| Options::new(&data, path, &Save::new(edition), 0, [0; 2]).unwrap())
    }

    fn options() -> Option<Options> {
        options_at(Path::new("/nonexistent/tenchu-jp-options.toml"))
    }

    /// A press in a field, then a field without it.
    fn press(o: &mut Options, button: u16) -> Option<Save> {
        o.field(button).or_else(|| o.field(0))
    }

    fn last_key_on(o: &Options) -> Option<Option<sound::Samples>> {
        match o.sound.commands.last() {
            Some(Command::KeyOn { samples, .. }) => Some(samples.clone()),
            _ => None,
        }
    }

    #[test]
    fn the_images_are_open04s() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(o) = options() else { return };
        assert_eq!(
            o.images.len(),
            usize::from(MESSAGES) + MESSAGE_COUNT as usize
        );
        assert_eq!(
            o.images[usize::from(LABELS)].height as i32,
            7 * LABEL_HEIGHT
        );
    }

    /// ↑ wraps to the exit, ← and → flip the difficulty only on its row, ↑ held stops them; ×
    /// leaves through 12 passes.
    #[test]
    fn the_cursor_wraps_and_the_difficulty_flips() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut o) = options() else { return };
        press(&mut o, PAD_UP);
        assert_eq!(ITEMS[o.item], Item::Exit);
        press(&mut o, PAD_RIGHT);
        assert_eq!(o.save.difficulty, 0);
        press(&mut o, PAD_DOWN);
        press(&mut o, PAD_RIGHT);
        assert_eq!(o.save.difficulty, 1);
        o.field(PAD_UP);
        o.field(PAD_UP | PAD_DOWN);
        o.field(PAD_UP | PAD_DOWN | PAD_LEFT);
        assert_eq!((ITEMS[o.item], o.save.difficulty), (Item::Difficulty, 1));
        o.field(0);
        press(&mut o, PAD_LEFT);
        assert_eq!(o.save.difficulty, 0);
        press(&mut o, PAD_RIGHT);
        assert_eq!(o.field(PAD_CROSS), None);
        for _ in 1..FLASH_FULL {
            assert_eq!(o.field(0), None);
        }
        assert_eq!(o.field(0).map(|s| s.difficulty), Some(1));
    }

    /// The sound test: the numbers wrap, the held arrow counts on every 4th field from the 24th,
    /// number 15 plays the 101st tone, music 1 the first track; × back on its row.
    #[test]
    fn the_sound_test_counts_and_plays() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut o) = options() else { return };
        press(&mut o, PAD_DOWN);
        press(&mut o, PAD_CIRCLE);
        assert_eq!(o.page, Page::SoundTest);
        assert_eq!(o.tones.len(), TONES);
        press(&mut o, PAD_LEFT);
        assert_eq!(o.numbers, [MUSIC_NUMBERS - 1, 0]);
        press(&mut o, PAD_RIGHT);
        press(&mut o, PAD_RIGHT);
        press(&mut o, PAD_CIRCLE);
        assert!(matches!(
            o.sound.commands.last(),
            Some(Command::XaPlay { .. })
        ));
        press(&mut o, PAD_DOWN);
        o.field(PAD_RIGHT);
        for _ in 0..HOLD + 4 * 14 {
            o.field(PAD_RIGHT);
        }
        assert_eq!(o.numbers, [1, ODD_EFFECT]);
        o.field(0);
        press(&mut o, PAD_CIRCLE);
        let last = o.sound.bank.tone(o.tones[TONES - 1]).cloned();
        assert_eq!(last_key_on(&o), Some(last));
        press(&mut o, PAD_CROSS);
        assert_eq!((o.page, ITEMS[o.item]), (Page::Main, Item::SoundTest));
    }

    /// The numbers of the last visit stay on entering the sound test again.
    #[test]
    fn the_sound_test_keeps_the_last_visit_s_numbers() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        if !data.edition().japan() {
            return;
        }
        let path = Path::new("/nonexistent/tenchu-jp-options.toml");
        let mut o = Options::new(&data, path, &Save::new(data.edition()), 0, [3, 7]).unwrap();
        press(&mut o, PAD_DOWN);
        press(&mut o, PAD_CIRCLE);
        assert_eq!((o.page, o.numbers()), (Page::SoundTest, [3, 7]));
    }

    fn file(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("tenchu-jp-card-{name}-{}.toml", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    /// The card screen from the settings' row 「メモリーカード」.
    fn card_screen(path: &Path) -> Option<Options> {
        let mut o = options_at(path)?;
        press(&mut o, PAD_DOWN);
        press(&mut o, PAD_DOWN);
        press(&mut o, PAD_CIRCLE);
        assert_eq!((o.page, CARD[o.card_row]), (Page::Card, CardRow::AutoSave));
        Some(o)
    }

    /// No file: the load says so; the save writes at once, its message goes in 60 fields; the next
    /// save asks, ← yes overwrites, × to the question takes it away; the load brings back what was
    /// written.
    #[test]
    fn the_card_screen_writes_and_reads_the_file() {
        if crate::data::tests::no_data() {
            return;
        }
        let path = file("rw");
        let Some(mut o) = card_screen(&path) else {
            return;
        };
        press(&mut o, PAD_DOWN);
        assert_eq!(o.field(PAD_CIRCLE), None);
        assert_eq!(o.message, READING);
        o.field(0);
        assert_eq!(o.message, NO_DATA);
        press(&mut o, PAD_DOWN);
        press(&mut o, PAD_RIGHT);
        assert_eq!(o.message, NO_DATA, "← and → only on the auto-save's row");
        o.save.difficulty = 1;
        o.field(PAD_CIRCLE);
        assert_eq!(o.message, CHECKING);
        o.field(0);
        assert_eq!(o.message, WRITING);
        o.field(0);
        assert_eq!(o.message, WRITE_DONE);
        assert_eq!(Save::read(&path).unwrap().unwrap().difficulty, 1);
        for _ in 1..DONE_FIELDS {
            o.field(0);
        }
        assert_eq!(o.message, 0);
        press(&mut o, PAD_CIRCLE);
        assert_eq!(o.message, OVERWRITE_ASK);
        press(&mut o, PAD_UP);
        assert_eq!(
            CARD[o.card_row],
            CardRow::Save,
            "the question holds the cursor"
        );
        press(&mut o, PAD_CROSS);
        assert_eq!((o.page, o.message), (Page::Card, 0));
        press(&mut o, PAD_CIRCLE);
        press(&mut o, PAD_LEFT);
        assert!(o.yes);
        o.save.difficulty = 0;
        press(&mut o, PAD_CIRCLE);
        assert_eq!(o.message, WRITING);
        o.field(0);
        assert_eq!(o.message, WRITE_DONE);
        assert_eq!(Save::read(&path).unwrap().unwrap().difficulty, 0);
        o.save.difficulty = 1;
        press(&mut o, PAD_UP);
        press(&mut o, PAD_CIRCLE);
        assert_eq!((o.message, o.save.difficulty), (READ_DONE, 0));
        std::fs::remove_file(&path).unwrap();
    }

    /// The file's retry: the load clears it, Rev 1's keeps it.
    #[test]
    fn the_load_keeps_the_retry_at_rev_1() {
        if crate::data::tests::no_data() {
            return;
        }
        let path = file("retry");
        let Some(mut o) = card_screen(&path) else {
            return;
        };
        let retried = Save {
            flags: Flags::NO_BRIEFING,
            ..o.save.clone()
        };
        retried.write(&path).unwrap();
        press(&mut o, PAD_DOWN);
        press(&mut o, PAD_CIRCLE);
        o.field(0);
        assert_eq!(o.message, READ_DONE);
        let kept = o.edition == Edition::Jp1;
        assert_eq!(o.save.flags.contains(Flags::NO_BRIEFING), kept);
        std::fs::remove_file(&path).unwrap();
    }

    /// ○ to the card's screen and × in one field: Rev 1 leaves the settings as that screen goes
    /// back.
    #[test]
    fn circle_with_cross_leaves_at_rev_1() {
        if crate::data::tests::no_data() {
            return;
        }
        let path = file("both");
        let Some(mut o) = options_at(&path) else {
            return;
        };
        press(&mut o, PAD_DOWN);
        press(&mut o, PAD_DOWN);
        press(&mut o, PAD_CIRCLE | PAD_CROSS);
        assert_eq!(o.page, Page::Card);
        press(&mut o, PAD_CROSS);
        let left = (0..FLASH_FULL).find_map(|_| o.field(0));
        assert_eq!(left.is_some(), o.edition == Edition::Jp1);
    }

    /// ← on the first row turns the auto-save off, the save keeps it; × leaves to the settings on
    /// 「メモリーカード」.
    #[test]
    fn the_auto_save_turns_and_cross_leaves() {
        if crate::data::tests::no_data() {
            return;
        }
        let path = file("auto");
        let Some(mut o) = card_screen(&path) else {
            return;
        };
        let on = o.save.auto_save;
        press(&mut o, PAD_LEFT);
        assert_eq!(o.save.auto_save, !on);
        press(&mut o, PAD_CROSS);
        assert_eq!((o.page, ITEMS[o.item]), (Page::Main, Item::Card));
        press(&mut o, PAD_UP);
        press(&mut o, PAD_UP);
        press(&mut o, PAD_UP);
        assert_eq!(ITEMS[o.item], Item::Exit);
        press(&mut o, PAD_CIRCLE);
        let left = (0..FLASH_FULL).find_map(|_| o.field(0));
        assert_eq!(left.map(|s| s.auto_save), Some(!on));
        assert!(!path.exists());
    }
}
