//! STR movies: `TENCHU\MOVIE\*.STR` (2336-byte sectors), their video
//! sectors gathered into frames and the MDEC bitstream (versions 2 and 3) decoded to RGBA as the
//! PlayStation's MDEC does it. The sound is the file's XA channel ([`crate::xa::Stream`]); the
//! training's movie also plays a script ([`Script`]).

use std::array;
use std::f32::consts::{FRAC_1_SQRT_2, PI};
use std::fs::File;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::cad;
use crate::data::{Data, Module};
use crate::disc::{STREAM_SECTOR, SUBMODE_AUDIO, next_sector};
use crate::edition::Video;
use crate::font::Font;
use crate::pad::{PAD_CIRCLE, PAD_CROSS, PAD_OPEN, PAD_START};
use crate::save::{Save, language_dir};
use crate::sound::{Command, LOUD, MAX_VOLUME, Sound, Vab};
use crate::tim::{le16, le32};
use crate::vol::{context, invalid};
use crate::xa::{SECTORS_PER_SECOND, Track};

const SUBHEADER: usize = 8;
/// The video sector's header before its share of the frame.
const HEADER: usize = 0x20;
const CHUNK: usize = 2016;
const STATUS: u16 = 0x0160;
const KIND_VIDEO: u16 = 0x8001;
const BITSTREAM_ID: u16 = 0x3800;
/// The DC of each block: 10 bits as they are (version 2) or a difference from the last (version 3).
const VERSION_RAW_DC: u16 = 2;
const VERSION_DC_DIFFERENCE: u16 = 3;
const SOUND_CHANNEL: u8 = 1;
/// The endings': Start, ×.
const PAD_ENDING_SKIP: u16 = PAD_START | PAD_CROSS;
/// A movie with a script: the movie, its `last`, its script and bank (in the directories of the
/// language), where its subtitles' tops are; `[PAL, NTSC]` ([`Video::of`]).
struct Scripted {
    movie: &'static str,
    last: [u32; 2],
    script: &'static str,
    bank: &'static str,
    subtitle_y: [i32; 2],
}
/// The title's training.
const TRAINING: Scripted = Scripted {
    movie: "TRAINING.STR",
    last: [0x113, 0xf7],
    script: "STAGE14R.CAD",
    bank: "TRAINING.VAB",
    subtitle_y: [226, 212],
};
/// The endings of Rikimaru, Ayame.
const ENDINGS: [Scripted; 2] = [
    Scripted {
        movie: "ENDRIKI.STR",
        last: ENDING_LAST,
        script: "STAGE12R.CAD",
        bank: "ENDR.VAB",
        subtitle_y: ENDING_SUBTITLE_Y,
    },
    Scripted {
        movie: "ENDAYA.STR",
        last: ENDING_LAST,
        script: "STAGE12A.CAD",
        bank: "ENDA.VAB",
        subtitle_y: ENDING_SUBTITLE_Y,
    },
];
/// The ending of both.
const ENDING_BOTH: Scripted = Scripted {
    movie: "ENDING.STR",
    last: [0x16ff, 0x14b1],
    script: "STAGE13R.CAD",
    bank: "ENDC.VAB",
    subtitle_y: ENDING_SUBTITLE_Y,
};
const ENDING_LAST: [u32; 2] = [698, 627];
/// Japan's ENDING: no script, to frame 625 of the character's, 5302 of both; Rikimaru's, Ayame's.
const JP_ENDINGS: [(&str, u32); 2] = [("ENDRIKI.STR", 625), ("ENDAYA.STR", 625)];
const JP_ENDING_BOTH: (&str, u32) = ("ENDING.STR", 5302);
/// ENDING's: 28 above the screen's bottom.
const ENDING_SUBTITLE_Y: [i32; 2] = [256 - 28, 240 - 28];
/// The entry type of a sound in a movie's script; its wait and line are `CAD_WAIT`, `CAD_TEXT`.
const MOVIE_CAD_SE: i16 = 5;
/// Where a subtitle is centred on x.
pub const SUBTITLE_X: i32 = 160;

/// The MDEC's default quantization matrix, in zigzag order (the MPEG-1 intra matrix).
const QUANT: [u8; 64] = [
    2, 16, 16, 19, 16, 19, 22, 22, 22, 22, 22, 22, 26, 24, 26, 27, 27, 27, 26, 26, 26, 26, 27, 27,
    27, 29, 29, 29, 34, 34, 34, 29, 29, 29, 27, 27, 29, 29, 32, 32, 34, 34, 37, 38, 37, 35, 35, 34,
    35, 38, 38, 40, 40, 40, 48, 48, 46, 46, 56, 56, 58, 69, 69, 83,
];
/// Position in the 8×8 block of the coefficients in stream order.
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
/// The DC difference's size in bits by its code (MPEG-1), luminance and chrominance.
const DC_LUMA: [&str; 9] = [
    "100", "00", "01", "101", "110", "1110", "11110", "111110", "1111110",
];
const DC_CHROMA: [&str; 9] = [
    "00", "01", "10", "110", "1110", "11110", "111110", "1111110", "11111110",
];
const END_OF_BLOCK: &str = "10";
/// Followed by the MDEC code itself: 6 bits of run and 10 of signed level.
const ESCAPE: &str = "000001";
/// The AC coefficients' codes (MPEG-1 table B.14), each followed by the level's sign: code, run of
/// zeros, level.
const AC: [(&str, u8, u16); 111] = [
    ("11", 0, 1),
    ("011", 1, 1),
    ("0100", 0, 2),
    ("0101", 2, 1),
    ("00101", 0, 3),
    ("00111", 3, 1),
    ("00110", 4, 1),
    ("000110", 1, 2),
    ("000111", 5, 1),
    ("000101", 6, 1),
    ("000100", 7, 1),
    ("0000110", 0, 4),
    ("0000100", 2, 2),
    ("0000111", 8, 1),
    ("0000101", 9, 1),
    ("00100110", 0, 5),
    ("00100001", 0, 6),
    ("00100101", 1, 3),
    ("00100100", 3, 2),
    ("00100111", 10, 1),
    ("00100011", 11, 1),
    ("00100010", 12, 1),
    ("00100000", 13, 1),
    ("0000001010", 0, 7),
    ("0000001100", 1, 4),
    ("0000001011", 2, 3),
    ("0000001111", 4, 2),
    ("0000001001", 5, 2),
    ("0000001110", 14, 1),
    ("0000001101", 15, 1),
    ("0000001000", 16, 1),
    ("000000011101", 0, 8),
    ("000000011000", 0, 9),
    ("000000010011", 0, 10),
    ("000000010000", 0, 11),
    ("000000011011", 1, 5),
    ("000000010100", 2, 4),
    ("000000011100", 3, 3),
    ("000000010010", 4, 3),
    ("000000011110", 6, 2),
    ("000000010101", 7, 2),
    ("000000010001", 8, 2),
    ("000000011111", 17, 1),
    ("000000011010", 18, 1),
    ("000000011001", 19, 1),
    ("000000010111", 20, 1),
    ("000000010110", 21, 1),
    ("0000000011010", 0, 12),
    ("0000000011001", 0, 13),
    ("0000000011000", 0, 14),
    ("0000000010111", 0, 15),
    ("0000000010110", 1, 6),
    ("0000000010101", 1, 7),
    ("0000000010100", 2, 5),
    ("0000000010011", 3, 4),
    ("0000000010010", 5, 3),
    ("0000000010001", 9, 2),
    ("0000000010000", 10, 2),
    ("0000000011111", 22, 1),
    ("0000000011110", 23, 1),
    ("0000000011101", 24, 1),
    ("0000000011100", 25, 1),
    ("0000000011011", 26, 1),
    ("00000000011111", 0, 16),
    ("00000000011110", 0, 17),
    ("00000000011101", 0, 18),
    ("00000000011100", 0, 19),
    ("00000000011011", 0, 20),
    ("00000000011010", 0, 21),
    ("00000000011001", 0, 22),
    ("00000000011000", 0, 23),
    ("00000000010111", 0, 24),
    ("00000000010110", 0, 25),
    ("00000000010101", 0, 26),
    ("00000000010100", 0, 27),
    ("00000000010011", 0, 28),
    ("00000000010010", 0, 29),
    ("00000000010001", 0, 30),
    ("00000000010000", 0, 31),
    ("000000000011000", 0, 32),
    ("000000000010111", 0, 33),
    ("000000000010110", 0, 34),
    ("000000000010101", 0, 35),
    ("000000000010100", 0, 36),
    ("000000000010011", 0, 37),
    ("000000000010010", 0, 38),
    ("000000000010001", 0, 39),
    ("000000000010000", 0, 40),
    ("000000000011111", 1, 8),
    ("000000000011110", 1, 9),
    ("000000000011101", 1, 10),
    ("000000000011100", 1, 11),
    ("000000000011011", 1, 12),
    ("000000000011010", 1, 13),
    ("000000000011001", 1, 14),
    ("0000000000010011", 1, 15),
    ("0000000000010010", 1, 16),
    ("0000000000010001", 1, 17),
    ("0000000000010000", 1, 18),
    ("0000000000010100", 6, 3),
    ("0000000000011010", 11, 2),
    ("0000000000011001", 12, 2),
    ("0000000000011000", 13, 2),
    ("0000000000010111", 14, 2),
    ("0000000000010110", 15, 2),
    ("0000000000010101", 16, 2),
    ("0000000000011111", 27, 1),
    ("0000000000011110", 28, 1),
    ("0000000000011101", 29, 1),
    ("0000000000011100", 30, 1),
    ("0000000000011011", 31, 1),
];

/// What the 16 bits ahead start with.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Code {
    Invalid,
    EndOfBlock,
    Escape,
    /// The code's length without the sign, the run of zeros and the level.
    Ac(u8, u8, u16),
}

/// [`Code`] by the 16 bits ahead.
fn codes() -> &'static [Code] {
    static CODES: OnceLock<Vec<Code>> = OnceLock::new();
    CODES.get_or_init(|| {
        let mut codes = vec![Code::Invalid; 1 << 16];
        let special = [(END_OF_BLOCK, Code::EndOfBlock), (ESCAPE, Code::Escape)];
        let ac = AC
            .iter()
            .map(|&(bits, run, level)| (bits, Code::Ac(bits.len() as u8, run, level)));
        for (bits, code) in special.into_iter().chain(ac) {
            let shift = 16 - bits.len();
            let first = usize::from_str_radix(bits, 2).unwrap() << shift;
            for slot in &mut codes[first..first + (1 << shift)] {
                assert_eq!(*slot, Code::Invalid, "{bits} is the prefix of another code");
                *slot = code;
            }
        }
        codes
    })
}

/// `cos((2x + 1) u π / 16)` scaled for a 2D IDCT: `[u][x]`.
fn idct_table() -> &'static [[f32; 8]; 8] {
    static TABLE: OnceLock<[[f32; 8]; 8]> = OnceLock::new();
    TABLE.get_or_init(|| {
        array::from_fn(|u| {
            let scale = if u == 0 { FRAC_1_SQRT_2 } else { 1.0 } / 2.0;
            array::from_fn(|x| scale * ((2 * x + 1) as f32 * u as f32 * PI / 16.0).cos())
        })
    })
}

/// Bits of 16-bit little-endian words, from each word's top bit.
struct Bits<'a> {
    data: &'a [u8],
    /// The next bit's index.
    at: usize,
}

impl Bits<'_> {
    fn bit(&self, at: usize) -> u32 {
        let word = at / 16;
        let byte = self
            .data
            .get(word * 2 + 1 - (at % 16) / 8)
            .copied()
            .unwrap_or(0);
        u32::from(byte >> (7 - at % 8)) & 1
    }

    fn peek(&self, n: usize) -> u32 {
        (0..n).fold(0, |v, i| (v << 1) | self.bit(self.at + i))
    }

    fn read(&mut self, n: usize) -> io::Result<u32> {
        if self.at + n > self.data.len() * 8 {
            return Err(invalid("the bitstream ends inside a block"));
        }
        let v = self.peek(n);
        self.at += n;
        Ok(v)
    }

    /// The size of a DC difference by `table`.
    fn dc_size(&mut self, table: &[&str; 9]) -> io::Result<usize> {
        for (size, bits) in table.iter().enumerate() {
            if self.peek(bits.len()) == u32::from_str_radix(bits, 2).unwrap() {
                self.at += bits.len();
                return Ok(size);
            }
        }
        Err(invalid("no DC size code"))
    }
}

/// A decoded frame: its number (from 1), RGBA rows top to bottom.
pub struct Frame {
    pub number: u32,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<[u8; 4]>,
}

/// A movie's frames in the order of the file.
pub struct Movie {
    file: BufReader<File>,
    path: PathBuf,
    /// Sectors read so far, of all channels.
    sectors: u32,
}

impl Movie {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path).map_err(|e| context(path, e))?;
        Ok(Self {
            file: BufReader::new(file),
            path: path.to_path_buf(),
            sectors: 0,
        })
    }

    /// The next frame; `None` — the movie has ended.
    pub fn frame(&mut self) -> io::Result<Option<Frame>> {
        self.read().map_err(|e| context(&self.path, e))
    }

    fn read(&mut self) -> io::Result<Option<Frame>> {
        let mut data = Vec::new();
        loop {
            let Some(sector) = next_sector(&mut self.file)? else {
                return match data.is_empty() {
                    true => Ok(None),
                    false => Err(io::ErrorKind::UnexpectedEof.into()),
                };
            };
            self.sectors += 1;
            let header = &sector[SUBHEADER..SUBHEADER + HEADER];
            let half = |at: usize| le16(header, at);
            if (sector[2] & SUBMODE_AUDIO != 0) || (half(0)? != STATUS) || (half(2)? != KIND_VIDEO)
            {
                continue;
            }
            let (chunk, chunks) = (usize::from(half(4)?), usize::from(half(6)?));
            let number = le32(header, 8)?;
            if chunk != data.len() / CHUNK {
                return Err(invalid(format!(
                    "frame {number}: chunk {chunk} out of order"
                )));
            }
            data.extend_from_slice(&sector[SUBHEADER + HEADER..][..CHUNK]);
            if chunk + 1 == chunks {
                let (width, height) = (usize::from(half(16)?), usize::from(half(18)?));
                let rgba = decode(&data, width, height)
                    .map_err(|e| invalid(format!("frame {number}: {e}")))?;
                return Ok(Some(Frame {
                    number,
                    width,
                    height,
                    rgba,
                }));
            }
        }
    }
}

/// An entry of a movie's script.
enum Step {
    /// Up to the movie's frame at 15 a second.
    Wait(u32),
    /// A wait of 0.
    End,
    /// An effect of the movie's bank.
    Se(i16),
    Text(Vec<u8>),
    Clear,
}

/// MENU's movie script: effects of the movie's bank and subtitles, each wait up to a frame of 15 a
/// second (PAL's movies have 16.67).
pub struct Script {
    /// The last — the end.
    steps: Vec<Step>,
    cur: usize,
    text: Vec<u8>,
    /// The end is not reached yet.
    running: bool,
    pub font: Font,
    /// The subtitle's top.
    pub y: i32,
    video: Video,
}

impl Script {
    pub fn parse(data: Vec<u8>, font: Font, y: i32, video: Video) -> io::Result<Self> {
        let mut steps = Vec::new();
        for [kind, time, arg, ..] in cad::records(&data)? {
            steps.push(match kind {
                cad::CAD_WAIT if time == 0 => Step::End,
                cad::CAD_WAIT => Step::Wait(time as u32),
                MOVIE_CAD_SE => Step::Se(arg),
                cad::CAD_TEXT if time == -1 => Step::Clear,
                cad::CAD_TEXT => Step::Text(cad::line(&data, time)?),
                _ => continue,
            });
        }
        if !matches!(steps.last(), Some(Step::End)) {
            return Err(invalid("the script does not end with a wait of 0"));
        }
        Ok(Self {
            steps,
            cur: 0,
            text: Vec::new(),
            running: true,
            font,
            y,
            video,
        })
    }

    /// The step at movie frame `frame`: the steps up to the next wait (effects into `sound`), then
    /// past the wait once `frame` is at its time.
    fn frame(&mut self, frame: u32, sound: &mut Sound) {
        loop {
            match &self.steps[self.cur] {
                &Step::Wait(time) => {
                    if self.video.pick(frame - frame / 10, frame) >= time {
                        self.cur += 1;
                    }
                    return;
                }
                Step::End => {
                    self.running = false;
                    return;
                }
                &Step::Se(id) => sound.key_on2(id, LOUD),
                Step::Text(line) => self.text.clone_from(line),
                Step::Clear => self.text.clear(),
            }
            self.cur += 1;
        }
    }

    /// What the frame prints at the bottom.
    pub fn subtitle(&self) -> Option<&[u8]> {
        (self.running && !self.text.is_empty()).then_some(&self.text)
    }
}

/// What skips a movie, read after each frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Skip {
    /// A plain movie's: a press of Start, □, ×, ○ or △, but not one held from before.
    Press,
    /// Japan's title's: a press of these, the others held or not.
    Pressed(u16),
    /// The training's and the ending of both: these buttons held, also from before.
    Held(u16),
    /// The ending of a character.
    Never,
}

/// A movie up to frame `last` with its sound, a frame each few fields, until skipped.
pub struct Player {
    movie: Movie,
    last: u32,
    skip: Skip,
    picture: Option<Frame>,
    /// Fields `picture` has shown.
    shown: u32,
    /// Fields a frame shows: as long as the drive reads a frame's sectors (the first frame's: the
    /// interleave is the same through the file), 9 at 50 fields a second — 3, 10 at 60 — 4; set
    /// with the first frame.
    fields_per_frame: u32,
    fields_hz: u32,
    /// The buttons as the last frame came; `None` before the first.
    prev: Option<u16>,
    ended: bool,
    sound: Sound,
    script: Option<Box<Script>>,
}

impl Player {
    /// The movie `name` of `data`.
    pub fn new(data: &Data, name: &str, last: u32) -> io::Result<Self> {
        let path = data.movie(name);
        let sectors = std::fs::metadata(&path)
            .map_err(|e| context(&path, e))?
            .len()
            / STREAM_SECTOR as u64;
        let track = Track {
            path: path.clone(),
            channel: SOUND_CHANNEL,
            start: 0,
            end: sectors.saturating_sub(1) as u32,
        };
        let mut sound = Sound::default();
        // The original opens a movie at the default music volume: the window's `Sound::set_volume`
        // gives the player's; the stream's sectors follow at once, without the seek of
        // `Sound::play_xa`.
        let volume = crate::sound::Volume::default().music;
        sound.commands.extend([
            Command::Master(MAX_VOLUME),
            Command::XaPlay {
                track,
                looping: false,
                volume,
                latency: 0,
            },
        ]);
        Ok(Self {
            movie: Movie::open(&path)?,
            last,
            skip: match data.edition().japan() {
                true => Skip::Pressed(PAD_CIRCLE),
                false => Skip::Press,
            },
            picture: None,
            shown: 0,
            fields_per_frame: 0,
            fields_hz: data.edition().video().fields_hz(),
            prev: None,
            ended: false,
            sound,
            script: None,
        })
    }

    /// The title's training in `language`: its script and bank of that language.
    pub fn training(data: &Data, language: usize) -> io::Result<Self> {
        Self::scripted(data, language, &TRAINING, Skip::Held(PAD_OPEN))
    }

    /// The ending of `save`'s character, or of both (only it can be skipped), in `save`'s language;
    /// Japan's — skipped by ○, both.
    pub fn ending(data: &Data, save: &Save, both: bool) -> io::Result<Self> {
        if data.edition().japan() {
            let (name, last) = if both {
                JP_ENDING_BOTH
            } else {
                JP_ENDINGS[save.chara]
            };
            return Self::new(data, name, last);
        }
        match both {
            true => Self::scripted(
                data,
                save.language,
                &ENDING_BOTH,
                Skip::Held(PAD_ENDING_SKIP),
            ),
            false => Self::scripted(data, save.language, &ENDINGS[save.chara], Skip::Never),
        }
    }

    fn scripted(data: &Data, language: usize, of: &Scripted, skip: Skip) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let font = Font::new(&mut vol, &data.exe(Module::Main)?)?;
        let dir = language_dir(data.edition(), language);
        let path = format!(r"ANIM\{dir}{}", of.script);
        let video = data.edition().video();
        let script = Script::parse(vol.read(&path)?, font, video.of(of.subtitle_y), video)
            .map_err(|e| invalid(format!("{path}: {e}")))?;
        let bank = format!(r"SOUND\{dir}{}", of.bank);
        let bank = vol.parse(&bank, Vab::parse)?;
        let mut player = Self::new(data, of.movie, video.of(of.last))?;
        player.skip = skip;
        player.sound.bank = bank;
        player.script = Some(Box::new(script));
        Ok(player)
    }

    pub fn script(&self) -> Option<&Script> {
        self.script.as_deref()
    }

    /// A tick with the buttons `cur`: two fields; `true` — the movie has ended (the sound stopped).
    pub fn frame(&mut self, cur: u16) -> io::Result<bool> {
        Ok(self.field(cur)? || self.field(cur)?)
    }

    /// The frame showing; `None` before the first tick.
    pub fn picture(&self) -> Option<&Frame> {
        self.picture.as_ref()
    }

    pub fn sound(&mut self) -> &mut Sound {
        &mut self.sound
    }

    /// An iteration of the original's movie loop is a frame: its decoding, then the pad read; the
    /// field after frame `last − 1`'s third ends it, as the decoder reports `last` once it has
    /// decoded it.
    fn field(&mut self, cur: u16) -> io::Result<bool> {
        if self.ended {
            return Ok(true);
        }
        if self.picture.is_none() || (self.shown == self.fields_per_frame) {
            let skipped = match (self.prev, self.skip) {
                (None, _) | (_, Skip::Never) => false,
                (Some(prev), Skip::Press) => (prev == 0) && (cur & PAD_OPEN != 0),
                (Some(prev), Skip::Pressed(buttons)) => cur & !prev & buttons != 0,
                (Some(_), Skip::Held(buttons)) => cur & buttons != 0,
            };
            self.prev = Some(cur);
            let shown_last = self
                .picture
                .as_ref()
                .is_some_and(|p| p.number + 1 >= self.last);
            let next = match skipped || shown_last {
                true => None,
                false => self.movie.frame()?,
            };
            let Some(next) = next else {
                self.ended = true;
                self.sound
                    .commands
                    .extend([Command::XaStop, Command::Master(0)]);
                return Ok(true);
            };
            if let Some(script) = &mut self.script {
                script.frame(next.number, &mut self.sound);
            }
            if self.picture.is_none() {
                self.fields_per_frame = self.movie.sectors * self.fields_hz / SECTORS_PER_SECOND;
            }
            self.picture = Some(next);
            self.shown = 0;
        }
        self.shown += 1;
        Ok(false)
    }
}

/// A frame's bitstream (version 2 or 3) to RGBA, macroblock by macroblock down each column of them
/// as MDEC sends them out.
fn decode(data: &[u8], width: usize, height: usize) -> io::Result<Vec<[u8; 4]>> {
    let half = |at: usize| le16(data, at);
    let (id, scale, version) = (half(2)?, half(4)?, half(6)?);
    if (id != BITSTREAM_ID) || !matches!(version, VERSION_RAW_DC | VERSION_DC_DIFFERENCE) {
        return Err(invalid(format!(
            "bitstream {id:#x} version {version}, expected {BITSTREAM_ID:#x} version 2 or 3"
        )));
    }
    let raw_dc = version == VERSION_RAW_DC;
    let mut bits = Bits {
        data: &data[8..],
        at: 0,
    };
    let mut rgba = vec![[0, 0, 0, 255]; width * height];
    // Cr, Cb, Y.
    let mut dc = [0i32; 3];
    for mx in 0..width.div_ceil(16) {
        for my in 0..height.div_ceil(16) {
            let [cr, cb, y0, y1, y2, y3] = array::from_fn(|i| i);
            let mut blocks = [[0f32; 64]; 6];
            for (i, block) in blocks.iter_mut().enumerate() {
                let side = [cr, cb].iter().position(|&c| c == i).unwrap_or(2);
                *block = block_of(&mut bits, &mut dc[side], side < 2, scale, raw_dc)?;
            }
            let luma = [y0, y1, y2, y3];
            for py in 0..16 {
                for px in 0..16 {
                    let (x, y) = (mx * 16 + px, my * 16 + py);
                    if (x >= width) || (y >= height) {
                        continue;
                    }
                    let l = blocks[luma[(py / 8) * 2 + px / 8]][(py % 8) * 8 + px % 8];
                    let c = (py / 2) * 8 + px / 2;
                    let (r, b) = (blocks[cr][c], blocks[cb][c]);
                    let rgb = [l + 1.402 * r, l - 0.3437 * b - 0.7143 * r, l + 1.772 * b];
                    let [r, g, b] = rgb.map(|v| (v.round() + 128.0).clamp(0.0, 255.0) as u8);
                    rgba[y * width + x] = [r, g, b, 255];
                }
            }
        }
    }
    Ok(rgba)
}

/// One 8×8 block: its DC (`raw_dc` — 10 signed bits, else a difference from the last of its kind,
/// `dc`), its AC coefficients, the inverse DCT.
fn block_of(
    bits: &mut Bits,
    dc: &mut i32,
    chroma: bool,
    scale: u16,
    raw_dc: bool,
) -> io::Result<[f32; 64]> {
    if raw_dc {
        *dc = ((bits.read(10)? << 22) as i32) >> 22;
    } else {
        let size = bits.dc_size(if chroma { &DC_CHROMA } else { &DC_LUMA })?;
        let mut diff = bits.read(size)? as i32;
        if (size > 0) && (diff < 1 << (size - 1)) {
            diff -= (1 << size) - 1;
        }
        *dc += diff * 4;
    }
    let mut coefficients = [0f32; 64];
    coefficients[0] = (*dc * i32::from(QUANT[0])) as f32;
    let mut k = 0;
    loop {
        let (run, level) = match codes()[bits.peek(16) as usize] {
            Code::Invalid => return Err(invalid("no AC code")),
            Code::EndOfBlock => {
                bits.at += END_OF_BLOCK.len();
                break;
            }
            Code::Escape => {
                bits.at += ESCAPE.len();
                let code = bits.read(16)?;
                // The level's 10 bits, sign extended.
                (code >> 10, ((code << 22) as i32) >> 22)
            }
            Code::Ac(len, run, level) => {
                bits.at += usize::from(len);
                let level = i32::from(level);
                (
                    u32::from(run),
                    if bits.read(1)? == 1 { -level } else { level },
                )
            }
        };
        k += run as usize + 1;
        if k > 63 {
            return Err(invalid("more than 64 coefficients in a block"));
        }
        coefficients[usize::from(ZIGZAG[k])] =
            (level * i32::from(QUANT[k]) * i32::from(scale)) as f32 / 8.0;
    }
    let table = idct_table();
    let rows: [[f32; 8]; 8] = array::from_fn(|v| {
        array::from_fn(|x| (0..8).map(|u| table[u][x] * coefficients[v * 8 + u]).sum())
    });
    Ok(array::from_fn(|i| {
        let (y, x) = (i / 8, i % 8);
        (0..8).map(|v| table[v][y] * rows[v][x]).sum()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::tests::data;
    use crate::edition::Edition;

    fn movie(name: &str) -> Movie {
        Movie::open(&data().movie(name)).unwrap()
    }

    fn numbers(player: &mut Player, buttons: &[u16]) -> Vec<Option<u32>> {
        buttons
            .iter()
            .map(|&cur| match player.frame(cur).unwrap() {
                true => None,
                false => player.picture().map(|p| p.number),
            })
            .collect()
    }

    #[test]
    fn a_short_bitstream_is_an_error() {
        let e = decode(&[0; 4], 16, 16).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
    }

    /// The fields of `player`'s frames, known from the first tick.
    fn fields_per_frame(player: &mut Player) -> u32 {
        assert!(!player.frame(0).unwrap());
        player.fields_per_frame
    }

    /// As long as the drive reads a frame: EU 9 sectors at 50 fields a second, USA 10 at 60
    /// (`SME.STR` of USA — 5).
    #[test]
    fn a_frame_shows_as_long_as_its_sectors_are_read() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let expected = match data().edition() {
            Edition::Eu => [3, 3],
            _ => [2, 4],
        };
        let sme = fields_per_frame(&mut Player::new(&data(), "SME.STR", 162).unwrap());
        let training = fields_per_frame(&mut Player::training(&data(), 0).unwrap());
        assert_eq!([sme, training], expected);
    }

    /// Frame 1 from the first field, a new one each `fields` (two a tick), frame 162 − 1 for its
    /// fields, then the end with the sound stopped.
    #[test]
    fn the_player_shows_a_frame_each_few_fields_up_to_last() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let mut player = Player::new(&data(), "SME.STR", 162).unwrap();
        assert!(matches!(
            player.sound().commands[..],
            [Command::Master(MAX_VOLUME), Command::XaPlay { looping: false, latency: 0, ref track, .. }]
                if (track.channel, track.start, track.end) == (1, 0, 3513344 / 2336 - 1)
        ));
        player.sound().commands.clear();
        let shown = numbers(&mut player, &[0; 3]);
        let fields = player.fields_per_frame;
        // Fields 1–2, 3–4, 5–6.
        let expected: Vec<_> = (1..=3)
            .map(|tick| Some((2 * tick - 1) / fields + 1))
            .collect();
        assert_eq!(shown, expected);
        // Field 161 · `fields` is frame 161's last, the next ends it.
        let ticks = (161 * fields + 1).div_ceil(2) as usize;
        let shown = numbers(&mut player, &vec![0; ticks - 4]);
        assert_eq!(shown.last(), Some(&Some(161)));
        assert_eq!(numbers(&mut player, &[0]), [None]);
        assert!(matches!(
            player.sound().commands[..],
            [Command::XaStop, Command::Master(0)]
        ));
    }

    /// Japan's title's movie: × never skips it, ○ held from before neither; a press of ○ does, ×
    /// held or not.
    #[test]
    fn japan_s_movie_skips_at_a_press_of_circle() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = data();
        if !data.edition().japan() {
            return;
        }
        let mut player = Player::new(&data, "ACQUIRE.STR", 120).unwrap();
        numbers(&mut player, &[PAD_CIRCLE]);
        let fields = player.fields_per_frame as usize;
        let shown = numbers(&mut player, &vec![PAD_CIRCLE | PAD_CROSS; fields]);
        assert!(shown.iter().all(Option::is_some));
        let shown = numbers(&mut player, &vec![PAD_CROSS; fields]);
        assert!(shown.iter().all(Option::is_some));
        let shown = numbers(&mut player, &vec![PAD_CIRCLE | PAD_CROSS; fields]);
        assert_eq!(shown.last(), Some(&None));
    }

    /// A button held from before the movie never skips it; let go, the next press does, on the next
    /// frame.
    #[test]
    fn a_new_press_skips_the_movie_but_a_held_one_does_not() {
        if crate::data::tests::no_data() {
            return;
        }
        // Japan's: `japan_s_movie_skips_at_a_press_of_circle`.
        if crate::data::tests::edition().japan() {
            return;
        }
        let mut player = Player::new(&data(), "SME.STR", 162).unwrap();
        numbers(&mut player, &[PAD_START]);
        let fields = player.fields_per_frame as usize;
        // To frame 4's last field: frames 1–4 came with Start.
        let shown = numbers(&mut player, &vec![PAD_START; 2 * fields - 1]);
        assert_eq!(shown.last(), Some(&Some(4)));
        // Frame 5 came with nothing, so × at frame 6 skips.
        let buttons = [vec![0; fields / 2], vec![0x40; fields / 2]].concat();
        let shown = numbers(&mut player, &buttons);
        assert_eq!(shown[fields / 2 - 1], Some(5));
        assert_eq!(shown.last(), Some(&None));
    }

    /// `buttons` held from the start skip `player` with its second frame.
    fn skipped_at_the_second_frame(mut player: Player, buttons: u16) {
        assert!(!player.frame(buttons).unwrap());
        let ticks = (player.fields_per_frame + 1).div_ceil(2);
        for _ in 2..ticks {
            assert!(!player.frame(buttons).unwrap());
        }
        assert!(player.frame(buttons).unwrap());
    }

    /// `STAGE14R.CAD`: the first wait passes at frame 1, then the first line and effect 0 an octave
    /// up from frame 2 on; the wait of 49 passes at frame 54, the first with `f − f / 10 ≥ 49`
    /// (NTSC's — at 49), so frame 55 (50) has the next line; the last line from frame 223 (201: the
    /// wait of 200) to the end.
    #[test]
    fn the_training_script_steps_by_the_movie_frame() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        for language in 1..3 {
            Player::training(&data(), language).unwrap();
        }
        let mut player = Player::training(&data(), 0).unwrap();
        player.sound().commands.clear();
        let mut lines = Vec::new();
        let mut effects = Vec::new();
        while !player.frame(0).unwrap() {
            let number = player.picture().unwrap().number;
            let line = player.script().unwrap().subtitle().map(<[u8]>::to_vec);
            if lines.last().is_none_or(|(_, last)| *last != line) {
                lines.push((number, line));
            }
            for c in player.sound().commands.drain(..) {
                if let Command::KeyOn { rate, .. } = c {
                    effects.push((number, rate));
                }
            }
        }
        let line = |s: &str| Some(s.as_bytes().to_vec());
        let video = data().edition().video();
        assert_eq!(
            lines[..3],
            [
                (1, None),
                (2, line("Lord Gohda expect much of you.")),
                (
                    video.pick(55, 50),
                    line("The enemy will be skillful and ruthless.")
                ),
            ]
        );
        assert_eq!(
            lines.last(),
            Some(&(video.pick(223, 201), line("and train well.")))
        );
        assert_eq!(effects, [(2, 2 * crate::sound::TONE_RATE)]);
        assert!(player.sound().bank.tone(0).is_some());
    }

    /// With a script a button held from before skips after the first frame, as the pad is read
    /// after it.
    #[test]
    fn a_held_button_skips_the_training() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        skipped_at_the_second_frame(Player::training(&data(), 0).unwrap(), PAD_START);
    }

    /// `STAGE12A.CAD` of Ayame's ending: effect 0 at frame 23 (NTSC's 21), the first line at 28
    /// (NTSC's 26: the wait of 25), the next at 73 (66); subtitles 28 above the screen's bottom.
    #[test]
    fn the_ending_script_steps_by_the_movie_frame() {
        if crate::data::tests::no_data() {
            return;
        }
        if data().edition().japan() {
            return;
        }
        for (chara, language) in [(0, 0), (1, 1), (0, 2)] {
            let save = Save {
                chara,
                language,
                ..Save::default()
            };
            for both in [false, true] {
                Player::ending(&data(), &save, both).unwrap();
            }
        }
        let ayame = Save {
            chara: 1,
            ..Save::default()
        };
        let mut player = Player::ending(&data(), &ayame, false).unwrap();
        assert_eq!(
            player.script().unwrap().y,
            data().edition().video().pick(228, 212)
        );
        player.sound().commands.clear();
        let mut lines = Vec::new();
        let mut effects = Vec::new();
        while player.picture().is_none_or(|p| p.number < 73) {
            assert!(!player.frame(0).unwrap());
            let number = player.picture().unwrap().number;
            let line = player.script().unwrap().subtitle().map(<[u8]>::to_vec);
            if lines.last().is_none_or(|(_, last)| *last != line) {
                lines.push((number, line));
            }
            for c in player.sound().commands.drain(..) {
                if let Command::KeyOn { .. } = c {
                    effects.push(number);
                }
            }
        }
        let line = |s: &str| Some(s.as_bytes().to_vec());
        let video = data().edition().video();
        assert_eq!(
            lines,
            [
                (1, None),
                (video.pick(28, 26), line("No!")),
                (video.pick(73, 66), line("This cannot be!")),
            ]
        );
        assert_eq!(effects, [video.pick(23, 21)]);
    }

    /// Start or × held skips the ending of both after its first frame; the character's is never
    /// skipped.
    #[test]
    fn only_the_ending_of_both_is_skipped() {
        if crate::data::tests::no_data() {
            return;
        }
        if data().edition().japan() {
            return;
        }
        let save = Save::default();
        skipped_at_the_second_frame(Player::ending(&data(), &save, true).unwrap(), 0x40);
        let mut player = Player::ending(&data(), &save, false).unwrap();
        for _ in 0..10 {
            assert!(!player.frame(PAD_START | 0xf0).unwrap());
        }
        let mut player = Player::ending(&data(), &save, true).unwrap();
        for _ in 0..10 {
            assert!(!player.frame(0x10).unwrap(), "△ does not skip it");
        }
    }

    /// Japan's endings have no script: to frame 625 of the character's, 5302 of both; a press of ○
    /// skips either, ○ held from their start does not.
    #[test]
    fn japan_s_endings_end_at_their_frames_and_skip_at_circle() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = data();
        if !data.edition().japan() {
            return;
        }
        for (chara, both, last) in [(0, false, 625), (1, false, 625), (0, true, 5302)] {
            let save = Save {
                chara,
                ..Save::default()
            };
            let mut player = Player::ending(&data, &save, both).unwrap();
            assert!(player.script().is_none());
            assert_eq!(player.last, last);
            for buttons in [PAD_CIRCLE, 0] {
                for _ in 0..10 {
                    assert!(!player.frame(buttons).unwrap(), "○ held from the start");
                }
            }
            assert!((0..10).any(|_| player.frame(PAD_CIRCLE).unwrap()));
        }
    }

    /// All frames decode: of EU (MDEC v3), of USA all of MDEC v2 (`OPEN06.STR` of USA Rev 1 — v3,
    /// 15 frames fewer).
    #[test]
    fn the_movies_have_their_frames() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let movies: &[_] = match data().edition() {
            Edition::Eu => &[("ACT_US1.STR", 236), ("SME.STR", 167)],
            _ => &[
                ("ACQUIRE.STR", 135),
                ("ACT_US1.STR", 212),
                ("OPEN06.STR", 1860),
                ("SME.STR", 300),
            ],
        };
        let lines = usize::from(data().edition().video().lines());
        for &(name, frames) in movies {
            let mut movie = movie(name);
            let mut numbers = Vec::new();
            while let Some(frame) = movie.frame().unwrap() {
                assert_eq!((frame.width, frame.height), (320, lines));
                numbers.push(frame.number);
            }
            // USA Rev 1 is detected as USA.
            let frames = match (name, numbers.len()) {
                ("OPEN06.STR", 1845) => 1845,
                _ => frames,
            };
            assert_eq!(numbers, (1..=frames).collect::<Vec<_>>(), "{name}");
        }
    }
}
