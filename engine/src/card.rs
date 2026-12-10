//! The memory card's screen over the save file: only the messages the file has — the
//! questions, the results, × and △. Japan's check at launch is [`Check`].

use std::io;
use std::path::{Path, PathBuf};

use glam::IVec2;

use crate::data::{Data, Module};
use crate::edition::{Edition, Video};
use crate::effect::Blend;
use crate::exe;
use crate::font::{self, Font};
use crate::hud::Sprite;
use crate::item_select::{FILL_FIELDS, fill_share};
use crate::kanji;
use crate::pad::{PAD_CIRCLE, PAD_CROSS, PAD_LEFT, PAD_RIGHT, PAD_TRIANGLE, pressed};
use crate::results::Screen;
use crate::save::{Flags, Save};
use crate::sound::{LOUD, SE_CLACK, SE_HIT_BODY, SE_HIT_HARD, Sound};
use crate::tim::{Pixels, Tim};
use crate::vol::invalid;

/// By `Save::language`.
const TEXTS: [&str; 3] = [
    r"DEMO\start\Card_e.txt",
    r"DEMO\start\Card_f.txt",
    r"DEMO\start\Card_i.txt",
];
const BACKGROUND: &str = r"DEMO\start\mcard.tim";
/// × and △ above, × alone below.
const BUTTONS: [&str; 3] = [
    r"DEMO\start\Mbutton.tim",
    r"DEMO\start\Mbuttonf.tim",
    r"DEMO\start\Mbuttoni.tim",
];
/// `Card::images`.
const BACKGROUND_IMAGE: u8 = 0;
const BUTTONS_IMAGE: u8 = 1;
const FONT_IMAGE: u8 = 2;
const BACKGROUND_Y: i32 = -60;
const BUTTONS_Y: i32 = 60;
/// A line's height, `[PAL, NTSC]` ([`Video::of`]).
const LINE: [i32; 2] = [16, 14];
const GLYPH: IVec2 = IVec2::new(12, 16);

/// Lines of `Card_<language>.txt` from 1.
const NO_DATA: u8 = 4;
const READ_DONE: u8 = 8;
const WRITE_DONE: u8 = 9;
const READ_FAILED: u8 = 13;
const WRITE_FAILED: u8 = 14;
const OVERWRITE_ASK: u8 = 15;
const NO_SAVE_ASK: u8 = 20;

/// Held, as from before the screen.
const UNREAD: u16 = u16::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// At launch, with a file that does not read: the message, then a new game.
    Boot,
    /// The hub's load.
    Load,
    /// After the results, or from the hub.
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Show(u8),
    End,
}

pub struct Card {
    /// The background, the buttons, the font; `Sprite::image` indexes them.
    images: Vec<Tim>,
    font: Font,
    /// The messages from 1, each by its lines.
    messages: Vec<Vec<Vec<u8>>>,
    path: PathBuf,
    save: Save,
    state: State,
    /// The message shown; `None` — none yet.
    shown: Option<u8>,
    prev: u16,
    drawn: Vec<Sprite>,
    video: Video,
    sound: Sound,
}

impl Card {
    /// In `save`'s language, then the first message of `mode` with the file at `path`; the creator
    /// gives `sound()` its bank.
    pub fn new(data: &Data, path: &Path, save: &Save, mode: Mode) -> io::Result<Self> {
        let mut card = Self::load(data, path, save.language)?;
        card.start(save, mode);
        Ok(card)
    }

    /// In `language`, with the file at `path`: ended until [`Self::start`].
    pub fn load(data: &Data, path: &Path, language: usize) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let font = Font::new(&mut vol, &data.exe(Module::Main)?)?;
        let images = vec![
            vol.parse(BACKGROUND, Tim::parse)?,
            vol.parse(BUTTONS[language], Tim::parse)?,
            font.image.clone(),
        ];
        let messages = messages(&vol.read(TEXTS[language])?, vol.edition());
        if messages.len() < usize::from(NO_SAVE_ASK) {
            return Err(invalid(format!(
                "{}: {} messages",
                TEXTS[language],
                messages.len()
            )));
        }
        Ok(Self {
            images,
            font,
            messages,
            path: path.to_owned(),
            save: Save::default(),
            state: State::End,
            shown: None,
            prev: UNREAD,
            drawn: Vec::new(),
            video: data.edition().video(),
            sound: Sound::default(),
        })
    }

    /// The first message of `mode` over `save`, as from before any.
    pub fn start(&mut self, save: &Save, mode: Mode) {
        self.save = save.clone();
        self.shown = None;
        self.prev = UNREAD;
        self.drawn.clear();
        self.state = match mode {
            Mode::Save => self.ask_or_write(),
            Mode::Boot | Mode::Load => {
                // The flags cleared at the end, read or not.
                self.save.flags = Flags::empty();
                match Save::read(&self.path) {
                    Ok(Some(save)) => {
                        self.save = Save {
                            flags: Flags::empty(),
                            ..save
                        };
                        if mode == Mode::Boot {
                            State::End
                        } else {
                            State::Show(READ_DONE)
                        }
                    }
                    Ok(None) if mode == Mode::Boot => State::End,
                    Ok(None) => State::Show(NO_DATA),
                    Err(e) => {
                        eprintln!("{e}");
                        if mode == Mode::Boot {
                            self.save = Save::default();
                        }
                        State::Show(READ_FAILED)
                    }
                }
            }
        };
    }

    /// The game after the screen: read, or as it was given.
    pub fn save(&self) -> &Save {
        &self.save
    }

    /// A file is there — the question, otherwise the write.
    fn ask_or_write(&self) -> State {
        if self.path.exists() {
            State::Show(OVERWRITE_ASK)
        } else {
            self.write()
        }
    }

    /// The write, then its done or failed message.
    fn write(&self) -> State {
        match self.save.write(&self.path) {
            Ok(()) if self.save.auto_save => State::End,
            Ok(()) => State::Show(WRITE_DONE),
            Err(e) => {
                eprintln!("{e}");
                State::Show(WRITE_FAILED)
            }
        }
    }

    /// What × (`yes`) or △ to `msg` leads to.
    fn answer(&self, msg: u8, yes: bool) -> State {
        match (msg, yes) {
            (OVERWRITE_ASK, true) => self.write(),
            (OVERWRITE_ASK, false) | (WRITE_FAILED, _) => State::Show(NO_SAVE_ASK),
            // The check again.
            (NO_SAVE_ASK, false) => self.ask_or_write(),
            _ => State::End,
        }
    }

    /// The message `msg` is a question: its last line ends with `?`.
    fn asks(&self, msg: u8) -> bool {
        let lines = &self.messages[usize::from(msg) - 1];
        lines.last().and_then(|l| l.last()) == Some(&b'?')
    }

    /// `msg`: the lines centred, `.` at the end — × alone, `?` — × and △.
    fn draw(&mut self, msg: u8) -> bool {
        let lines = &self.messages[usize::from(msg) - 1];
        let asks = self.asks(msg);
        let (w, h) = (
            self.images[usize::from(BUTTONS_IMAGE)].width as i32,
            self.images[usize::from(BUTTONS_IMAGE)].height as i32,
        );
        let buttons = Sprite {
            v: if asks { 0 } else { h / 2 },
            h: Some(h / 2),
            pivot: Some(IVec2::new(w / 2, h / 4)),
            ..Sprite::new(BUTTONS_IMAGE, IVec2::new(0, BUTTONS_Y), Blend::Opaque)
        };
        self.drawn = vec![
            Sprite::new(BACKGROUND_IMAGE, IVec2::new(0, BACKGROUND_Y), Blend::Opaque),
            buttons,
        ];
        let size = glam::Vec2::new(self.font.image.width as f32, self.font.image.height as f32);
        let line_h = self.video.of(LINE);
        let mut y = -(lines.len() as i32 * line_h) / 2;
        for line in lines {
            let glyphs = self.font.print(-(self.font.width(line) / 2), y, line);
            self.drawn.extend(glyphs.into_iter().map(|g| Sprite {
                u: (g.uv[0] * size.x).round() as i32,
                v: (g.uv[1] * size.y).round() as i32,
                w: Some(GLYPH.x),
                h: Some(GLYPH.y),
                pivot: Some(IVec2::ZERO),
                color: [font::GREY; 3],
                ..Sprite::new(
                    FONT_IMAGE,
                    IVec2::new(g.rect[0] as i32, g.rect[1] as i32),
                    Blend::Opaque,
                )
            }));
            y += line_h;
        }
        asks
    }
}

/// The message of a file that does not read.
const CARD_INVALID: u32 = 2;
/// The kanji font's window: its top left on the screen.
const WINDOW: IVec2 = IVec2::new(32, 50);
/// The kanji font's sign step and line step.
const SIGN: usize = 16;
const WHITE: u16 = 0x7fff;

/// Japan's check at launch with a file that does not read: its message in the kanji font's window
/// until ○, then the game as Japan's new game makes it. A file that reads, or none, shows nothing:
/// no card to insert, to format or to fill.
pub struct Check {
    /// The message's glyphs, white on clear, line under line.
    images: [Tim; 1],
    prev: u16,
    sound: Sound,
}

impl Check {
    pub fn new(data: &Data) -> io::Result<Self> {
        let exe = data.exe(Module::Menu)?;
        let messages = exe::table(exe.addrs().mc_check_msgs, "mc_check_msgs")?;
        let text = exe.cstr(exe.u32(messages + 4 * CARD_INVALID)?)?;
        Ok(Self {
            images: [glyphs(&text)],
            prev: u16::MAX,
            sound: Sound::default(),
        })
    }
}

/// `text` (Shift-JIS, `\n` between lines) in the kanji font as an image: a sign of the font's codes
/// [`SIGN`] wide.
pub(crate) fn glyphs(text: &[u8]) -> Tim {
    let lines: Vec<Vec<Option<[u16; kanji::ROWS]>>> = (text.split(|&c| c == b'\n'))
        .map(|line| {
            (line.chunks(2))
                .map(|pair| {
                    kanji::glyph(u16::from_be_bytes([
                        pair[0],
                        pair.get(1).copied().unwrap_or(0),
                    ]))
                })
                .collect()
        })
        .collect();
    let width = SIGN * lines.iter().map(Vec::len).max().unwrap_or(0);
    let mut pixels = vec![0; width * SIGN * lines.len()];
    for (row, line) in lines.iter().enumerate() {
        for (column, rows) in line.iter().enumerate() {
            for (y, dots) in rows.iter().flatten().enumerate() {
                for x in 0..SIGN {
                    if dots & (0x8000 >> x) != 0 {
                        pixels[(row * SIGN + y) * width + column * SIGN + x] = WHITE;
                    }
                }
            }
        }
    }
    Tim {
        x: 0,
        y: 0,
        width,
        height: SIGN * lines.len(),
        pixels: Pixels::Direct(pixels),
    }
}

impl Screen for Check {
    type Pick = ();

    /// A tick: the message; a press of ○ ends it.
    fn frame(&mut self, cur: u16) -> Option<()> {
        let pressed = cur & !self.prev;
        self.prev = cur;
        (pressed & PAD_CIRCLE != 0).then_some(())
    }

    fn sprites(&self) -> Vec<Sprite> {
        vec![Sprite {
            pivot: Some(IVec2::ZERO),
            ..Sprite::new(0, Video::Ntsc.from_top_left(WINDOW), Blend::Opaque)
        }]
    }

    fn images(&self) -> &[Tim] {
        &self.images
    }

    fn sound(&mut self) -> &mut Sound {
        &mut self.sound
    }
}

/// The blue box under a question's yes or no.
pub(crate) const BOX_SIZE: IVec2 = IVec2::new(48, 16);

pub(crate) fn blue_box() -> Tim {
    Tim {
        x: 0,
        y: 0,
        width: BOX_SIZE.x as usize,
        height: BOX_SIZE.y as usize,
        pixels: Pixels::Direct(vec![16 << 10; (BOX_SIZE.x * BOX_SIZE.y) as usize]),
    }
}

/// The messages' count and numbers.
const CLEAR_MESSAGES: u32 = 20;
const NOT_SAVED_ASK: u8 = 9;
const CLEAR_WRITING: u8 = 11;
const CLEAR_WRITE_DONE: u8 = 13;
/// From here a message is shown once, then the next.
const CLEAR_FLEETING: std::ops::Range<u8> = 10..16;
const CLEAR_WRITE_FAILED: u8 = 18;
const CLEAR_OVERWRITE_ASK: u8 = 19;
/// `ClearSave::images`: the box, then the messages from 0.
const CLEAR_BOX_IMAGE: u8 = 0;
/// The box under はい and いいえ of the question's 4th line, from the window's top left.
const CLEAR_YES_AT: IVec2 = IVec2::new(128, 48);
const CLEAR_NO_AT: IVec2 = IVec2::new(192, 48);
/// Ticks the last message stays.
const CLEAR_WAIT: u8 = 60;
/// The fill to black's ticks, two fields each, then the black one's.
const CLEAR_LEAVE: u8 = FILL_FIELDS / 2 + 1;

/// The card's work at `again` (the card is always there and formatted).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClearWork {
    /// The check, then the search: a file there — the question, none — the write.
    Find,
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClearPhase {
    /// The message's loop: until ○, a fleeting message a tick.
    Show,
    /// A black tick, then `msg`'s, then the work.
    Blank,
    Again,
    /// Ticks left.
    Wait(u8),
    /// Ticks of `CLEAR_LEAVE` so far.
    Leaving(u8),
}

/// Japan's save after a stage over the save file, with `Save::auto_save` on: the overwrite
/// question, the write and its message in the kanji font's window of [`Check`]; then to black.
pub struct ClearSave {
    images: Vec<Tim>,
    path: PathBuf,
    save: Save,
    msg: u8,
    work: Option<ClearWork>,
    phase: ClearPhase,
    yes: bool,
    prev: u16,
    drawn: Vec<Sprite>,
    sound: Sound,
}

impl ClearSave {
    pub fn new(data: &Data, path: &Path, save: &Save) -> io::Result<Self> {
        let exe = data.exe(Module::Main)?;
        let messages = exe::table(exe.addrs().clear_save_msgs, "clear_save_msgs")?;
        let mut images = vec![blue_box()];
        for i in 0..CLEAR_MESSAGES {
            images.push(glyphs(&exe.cstr(exe.u32(messages + 4 * i)?)?));
        }
        let mut clear = Self {
            images,
            path: path.to_owned(),
            save: save.clone(),
            msg: 0,
            work: Some(ClearWork::Find),
            phase: ClearPhase::Show,
            yes: false,
            // `prev` is not set: held at the start is no press.
            prev: u16::MAX,
            drawn: Vec::new(),
            sound: Sound::default(),
        };
        clear.again();
        Ok(clear)
    }

    /// `again`: the work, then the message's loop with no.
    fn again(&mut self) {
        match self.work {
            Some(ClearWork::Find) if self.path.exists() => self.msg = CLEAR_OVERWRITE_ASK,
            Some(ClearWork::Find) => {
                (self.msg, self.work) = (CLEAR_WRITING, Some(ClearWork::Write))
            }
            Some(ClearWork::Write) => {
                self.msg = match self.save.write(&self.path) {
                    Ok(()) => CLEAR_WRITE_DONE,
                    Err(e) => {
                        eprintln!("{e}");
                        CLEAR_WRITE_FAILED
                    }
                };
            }
            None => {}
        }
        (self.phase, self.yes) = (ClearPhase::Show, false);
    }

    /// After the message's loop.
    fn answered(&mut self) {
        self.phase = ClearPhase::Blank;
        match self.msg {
            CLEAR_WRITING => {}
            CLEAR_OVERWRITE_ASK if self.yes => {
                (self.work, self.msg) = (Some(ClearWork::Write), CLEAR_WRITING)
            }
            CLEAR_OVERWRITE_ASK => (self.work, self.msg) = (None, NOT_SAVED_ASK),
            _ => {
                self.work = Some(ClearWork::Find);
                match (self.msg, self.yes) {
                    (NOT_SAVED_ASK, true) => self.phase = ClearPhase::Leaving(0),
                    (_, true) => self.phase = ClearPhase::Wait(CLEAR_WAIT),
                    (_, false) => self.msg = 0,
                }
            }
        }
    }

    fn asks(&self) -> bool {
        (self.msg == NOT_SAVED_ASK) || (self.msg == CLEAR_OVERWRITE_ASK)
    }
}

impl Screen for ClearSave {
    type Pick = ();

    /// A tick: two fields of what it shows, then where it leads; the fill to black fades the last
    /// shown.
    fn frame(&mut self, cur: u16) -> Option<()> {
        let mut trig = pressed(cur, &mut self.prev);
        let window = Video::Ntsc.from_top_left(WINDOW);
        let at = |image, at| Sprite {
            pivot: Some(IVec2::ZERO),
            ..Sprite::new(image, window + at, Blend::Opaque)
        };
        let message = at(CLEAR_BOX_IMAGE + 1 + self.msg, IVec2::ZERO);
        match self.phase {
            ClearPhase::Show => {
                if trig & PAD_LEFT != 0 {
                    (trig, self.yes) = (0, true);
                }
                if trig & PAD_RIGHT != 0 {
                    (trig, self.yes) = (0, false);
                }
                self.drawn.clear();
                if self.asks() {
                    let under = if self.yes { CLEAR_YES_AT } else { CLEAR_NO_AT };
                    self.drawn.push(at(CLEAR_BOX_IMAGE, under));
                } else if self.msg < CLEAR_FLEETING.end {
                    self.yes = true;
                }
                self.drawn.push(message);
                if (trig & PAD_CIRCLE != 0) || CLEAR_FLEETING.contains(&self.msg) {
                    self.answered();
                }
            }
            ClearPhase::Blank => {
                self.drawn.clear();
                self.phase = ClearPhase::Again;
            }
            ClearPhase::Again => {
                self.drawn = vec![message];
                self.again();
            }
            ClearPhase::Wait(left) => {
                self.drawn = vec![message];
                self.phase = match (trig & PAD_CIRCLE != 0) || (left == 1) {
                    true => ClearPhase::Leaving(0),
                    false => ClearPhase::Wait(left - 1),
                };
            }
            ClearPhase::Leaving(ticks) if ticks == CLEAR_LEAVE => return Some(()),
            ClearPhase::Leaving(ticks) => self.phase = ClearPhase::Leaving(ticks + 1),
        }
        None
    }

    fn sprites(&self) -> Vec<Sprite> {
        self.drawn.clone()
    }

    fn fade(&self) -> f32 {
        match self.phase {
            ClearPhase::Leaving(ticks) => fill_share(ticks * 2),
            _ => 0.0,
        }
    }

    fn images(&self) -> &[Tim] {
        &self.images
    }

    fn sound(&mut self) -> &mut Sound {
        &mut self.sound
    }
}

/// The messages: `\` and the control characters end a line, two in a row — a message; USA's line
/// also ends after a `.`.
fn messages(text: &[u8], edition: Edition) -> Vec<Vec<Vec<u8>>> {
    let mut text: Vec<u8> = (text.iter())
        .map(|&c| if (c < 0x20) || (c == b'\\') { 0 } else { c })
        .collect();
    if edition == Edition::Us {
        for i in 1..text.len() {
            if text[i - 1] == b'.' {
                text[i] = 0;
            }
        }
    }
    let pieces: Vec<&[u8]> = text.split(|&c| c == 0).collect();
    (pieces.split(|p| p.is_empty()))
        .map(|lines| lines.iter().map(|l| l.to_vec()).collect())
        .collect()
}

impl Screen for Card {
    type Pick = ();

    /// A tick: the message; × or △ pressed from none held answers it, the next tick shows what it
    /// leads to.
    fn frame(&mut self, cur: u16) -> Option<()> {
        let pad = if self.prev == 0 { cur } else { 0 };
        self.prev = cur;
        let State::Show(msg) = self.state else {
            self.drawn.clear();
            return Some(());
        };
        if self.shown != Some(msg) {
            self.shown = Some(msg);
            self.sound.key_on(SE_CLACK, LOUD);
        }
        let asks = self.draw(msg);
        let yes = match pad {
            PAD_CROSS => true,
            PAD_TRIANGLE if asks => false,
            _ => return None,
        };
        self.sound
            .key_on(if yes { SE_HIT_BODY } else { SE_HIT_HARD }, LOUD);
        // The next message waits: no answer leads to the same one.
        self.state = self.answer(msg, yes);
        None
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

    /// While it asks: △ answers no.
    fn backs(&self) -> bool {
        matches!(self.state, State::Show(msg) if self.asks(msg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::Stage;

    #[test]
    fn usa_s_line_ends_after_a_full_stop() {
        let text = b"Wait. Now\\here.\r\nNext\r\n";
        let lines = |edition| messages(text, edition)[..2].to_vec();
        let eu: Vec<Vec<&[u8]>> = vec![vec![b"Wait. Now", b"here."], vec![b"Next"]];
        let us: Vec<Vec<&[u8]>> = vec![vec![b"Wait.", b"Now", b"here."], vec![b"Next"]];
        assert_eq!(lines(Edition::Eu), eu);
        assert_eq!(lines(Edition::Us), us);
    }

    /// "あ", then "ああ": a line a sign high, as wide as the longest.
    #[test]
    fn the_check_s_glyphs_go_line_under_line() {
        let tim = glyphs(b"\x82\xa0\n\x82\xa0\x82\xa0");
        assert_eq!((tim.width, tim.height), (2 * SIGN, 2 * SIGN));
        let Pixels::Direct(pixels) = &tim.pixels else {
            unreachable!()
        };
        let lit = |x0: usize, y0: usize| {
            (0..SIGN * SIGN).any(|i| pixels[(y0 + i / SIGN) * tim.width + x0 + i % SIGN] == WHITE)
        };
        assert!(lit(0, 0) && lit(0, SIGN) && lit(SIGN, SIGN));
        assert!(!lit(SIGN, 0));
    }

    /// Japan's file that does not read: "メモリーカードが壊れています", 14 signs, until a press of ○.
    #[test]
    fn japan_s_check_shows_its_message_until_circle() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        if !data.edition().japan() {
            return;
        }
        let mut check = Check::new(&data).unwrap();
        assert_eq!(
            (check.images[0].width, check.images[0].height),
            (14 * SIGN, SIGN)
        );
        assert_eq!(check.frame(PAD_CROSS), None);
        assert_eq!(check.frame(PAD_CROSS | PAD_CIRCLE), Some(()));
    }

    fn file(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("tenchu-card-{name}-{}.toml", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn card(path: &Path, save: &Save, mode: Mode) -> Card {
        Card::new(&crate::data::tests::data(), path, save, mode).unwrap()
    }

    /// `pad` pressed and let go: the message shown after.
    fn press(c: &mut Card, pad: u16) -> Option<u8> {
        assert_eq!(c.frame(pad), None);
        c.frame(0).is_none().then_some(c.shown).flatten()
    }

    #[test]
    fn the_save_asks_before_it_overwrites_the_file() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let path = file("overwrite");
        Save::default().write(&path).unwrap();
        let save = Save {
            stage: Stage::Temple,
            ..Save::default()
        };
        let mut c = card(&path, &save, Mode::Save);
        assert_eq!(c.frame(UNREAD), None);
        assert_eq!(c.frame(0), None);
        assert_eq!(c.shown, Some(OVERWRITE_ASK));
        assert!(c.backs());
        // "Overwrite\previously saved data?": both lines, × and △ above.
        let glyphs = "Overwritepreviously saved data?".len();
        assert_eq!(c.drawn.len(), 2 + glyphs);
        let second = 2 + "Overwrite".len();
        assert_eq!(c.drawn[second].at.y - c.drawn[2].at.y, c.video.pick(16, 14));
        assert_eq!(c.drawn[1].v, 0);
        assert_eq!(press(&mut c, PAD_TRIANGLE), Some(NO_SAVE_ASK));
        assert_eq!(press(&mut c, PAD_TRIANGLE), Some(OVERWRITE_ASK));
        assert_eq!(Save::read(&path).unwrap().unwrap().stage, Stage::Akindo);
        assert_eq!(press(&mut c, PAD_CROSS), Some(WRITE_DONE));
        assert_eq!(Save::read(&path).unwrap().unwrap().stage, Stage::Temple);
        // "Finished writing data.": × alone, below.
        assert_eq!(c.drawn[1].v, c.images[1].height as i32 / 2);
        assert!(!c.backs(), "a message without a question");
        assert_eq!(press(&mut c, PAD_TRIANGLE), Some(WRITE_DONE));
        assert_eq!(c.frame(PAD_CROSS), None);
        assert_eq!(c.frame(0), Some(()));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_auto_save_ends_without_the_finished_message() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let path = file("auto");
        let save = Save {
            auto_save: true,
            ..Save::default()
        };
        assert_eq!(card(&path, &save, Mode::Save).frame(0), Some(()));
        assert!(Save::read(&path).unwrap().unwrap().auto_save);
        let mut c = card(&path, &save, Mode::Save);
        assert_eq!(c.frame(0), None);
        assert_eq!(c.shown, Some(OVERWRITE_ASK));
        assert_eq!(c.frame(PAD_CROSS), None);
        assert_eq!(c.frame(0), Some(()));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_load_without_a_file_says_there_is_no_data() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let path = file("none");
        let save = Save {
            stage: Stage::Cave,
            flags: Flags::NO_BRIEFING,
            ..Save::default()
        };
        let mut c = card(&path, &save, Mode::Load);
        assert_eq!(c.frame(0), None);
        assert_eq!(c.shown, Some(NO_DATA));
        assert_eq!(press(&mut c, PAD_TRIANGLE), Some(NO_DATA));
        assert_eq!(press(&mut c, PAD_CROSS), None);
        assert_eq!(
            *c.save(),
            Save {
                stage: Stage::Cave,
                ..Save::default()
            }
        );
    }

    #[test]
    fn the_boot_with_a_broken_file_starts_a_new_game() {
        if crate::data::tests::no_data() {
            return;
        }
        // Japan's is `Check`.
        if crate::data::tests::edition().japan() {
            return;
        }
        let path = file("broken");
        std::fs::write(&path, "stage = 11\n").unwrap();
        let save = Save {
            stage: Stage::Cave,
            ..Save::default()
        };
        let mut c = card(&path, &save, Mode::Boot);
        // The cross held from before the message is not an answer.
        assert_eq!(c.frame(PAD_CROSS), None);
        assert_eq!(c.shown, Some(READ_FAILED));
        assert_eq!(c.frame(PAD_CROSS), None);
        assert_eq!(c.frame(0), None);
        assert_eq!(press(&mut c, PAD_CROSS), None);
        assert_eq!(*c.save(), Save::default());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "stage = 11\n");
        std::fs::remove_file(&path).unwrap();
    }

    fn clear_save(path: &Path) -> Option<ClearSave> {
        let data = crate::data::tests::data();
        let edition = data.edition();
        (edition.japan()).then(|| ClearSave::new(&data, path, &Save::new(edition)).unwrap())
    }

    /// A tick: the message it shows (`None` — black), by its number.
    fn tick(c: &mut ClearSave, pad: u16) -> Option<u8> {
        assert_eq!(c.frame(pad), None);
        c.drawn.last().map(|s| s.image - CLEAR_BOX_IMAGE - 1)
    }

    /// From the done message: 60 ticks of it, ○ ending them sooner, then 16 of the fill to black, a
    /// black one and the end.
    fn leaves(c: &mut ClearSave, waited: u8) {
        for _ in 1..waited {
            assert_eq!(tick(c, 0), Some(CLEAR_WRITE_DONE));
        }
        assert_eq!(c.phase, ClearPhase::Leaving(0));
        assert_eq!(c.fade(), 0.0);
        for _ in 0..CLEAR_LEAVE {
            tick(c, 0);
        }
        assert_eq!(c.fade(), 1.0);
        assert_eq!(c.frame(0), Some(()));
    }

    /// No file: 11 a tick, a black one, 11 again, then the write and 13 for 61 ticks.
    #[test]
    fn japan_s_clear_save_writes_a_new_file() {
        if crate::data::tests::no_data() {
            return;
        }
        let path = file("clear-new");
        let Some(mut c) = clear_save(&path) else {
            return;
        };
        assert_eq!(tick(&mut c, PAD_CIRCLE), Some(CLEAR_WRITING));
        assert_eq!(tick(&mut c, 0), None);
        assert_eq!(tick(&mut c, 0), Some(CLEAR_WRITING));
        assert!(path.exists());
        assert_eq!(tick(&mut c, 0), Some(CLEAR_WRITE_DONE));
        leaves(&mut c, CLEAR_WAIT + 1);
        std::fs::remove_file(&path).unwrap();
    }

    /// A file there: the question with no, ← — yes, ○ — the write; ○ ends its message sooner.
    #[test]
    fn japan_s_clear_save_overwrites_at_yes() {
        if crate::data::tests::no_data() {
            return;
        }
        let path = file("clear-yes");
        std::fs::write(&path, "").unwrap();
        let Some(mut c) = clear_save(&path) else {
            return;
        };
        assert_eq!(tick(&mut c, 0), Some(CLEAR_OVERWRITE_ASK));
        assert_eq!(
            c.drawn[0].at,
            Video::Ntsc.from_top_left(WINDOW) + CLEAR_NO_AT
        );
        assert_eq!(
            tick(&mut c, PAD_LEFT | PAD_CIRCLE),
            Some(CLEAR_OVERWRITE_ASK)
        );
        assert_eq!(
            c.drawn[0].at,
            Video::Ntsc.from_top_left(WINDOW) + CLEAR_YES_AT
        );
        assert_eq!(tick(&mut c, 0), Some(CLEAR_OVERWRITE_ASK));
        assert_eq!(tick(&mut c, PAD_CIRCLE), Some(CLEAR_OVERWRITE_ASK));
        assert_eq!(tick(&mut c, 0), None);
        assert_eq!(tick(&mut c, 0), Some(CLEAR_WRITING));
        assert!(Save::read(&path).unwrap().is_some());
        assert_eq!(tick(&mut c, 0), Some(CLEAR_WRITE_DONE));
        assert_eq!(tick(&mut c, 0), Some(CLEAR_WRITE_DONE));
        assert_eq!(tick(&mut c, PAD_CIRCLE), Some(CLEAR_WRITE_DONE));
        leaves(&mut c, 1);
        std::fs::remove_file(&path).unwrap();
    }

    /// No to the overwrite: 9 asks again; no — the question again, yes — to black, the file as it
    /// was.
    #[test]
    fn japan_s_clear_save_no_asks_again() {
        if crate::data::tests::no_data() {
            return;
        }
        let path = file("clear-no");
        std::fs::write(&path, "").unwrap();
        let Some(mut c) = clear_save(&path) else {
            return;
        };
        assert_eq!(tick(&mut c, PAD_CIRCLE), Some(CLEAR_OVERWRITE_ASK));
        assert_eq!(tick(&mut c, 0), Some(CLEAR_OVERWRITE_ASK));
        assert_eq!(tick(&mut c, PAD_CIRCLE), Some(CLEAR_OVERWRITE_ASK));
        assert_eq!(tick(&mut c, 0), None);
        assert_eq!(tick(&mut c, 0), Some(NOT_SAVED_ASK));
        assert_eq!(tick(&mut c, 0), Some(NOT_SAVED_ASK));
        assert_eq!(tick(&mut c, PAD_CIRCLE), Some(NOT_SAVED_ASK));
        assert_eq!(tick(&mut c, 0), None);
        assert_eq!(tick(&mut c, 0), Some(0));
        assert_eq!(tick(&mut c, 0), Some(CLEAR_OVERWRITE_ASK));
        assert_eq!(tick(&mut c, PAD_CIRCLE), Some(CLEAR_OVERWRITE_ASK));
        tick(&mut c, 0);
        tick(&mut c, 0);
        assert_eq!(tick(&mut c, PAD_LEFT), Some(NOT_SAVED_ASK));
        assert_eq!(tick(&mut c, PAD_CIRCLE), Some(NOT_SAVED_ASK));
        assert_eq!(c.phase, ClearPhase::Leaving(0));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        std::fs::remove_file(&path).unwrap();
    }
}
