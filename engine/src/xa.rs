//! XA music and speech: the tables of `MAIN.EXE`, a channel of `TENCHU\XA\*.XA` (2336-byte sectors)
//! decoded as the CD-ROM decoder plays it, and the drive's head as the logic sees it
//! ([`Xa::tell`]).

use std::fs::File;
use std::io::{self, BufReader, Seek, SeekFrom};
use std::path::PathBuf;

use crate::data::{Data, Module};
use crate::disc::{STREAM_SECTOR, SUBMODE_AUDIO, next_sector};
use crate::edition::{Edition, Video};
use crate::exe::Exe;
use crate::sound::adpcm;
use crate::vol::{context, invalid};

const VOICE_ENTRY: u32 = 6;
const VOICE_END: u8 = 0xff;
/// Japan's speech table has no [`VOICE_END`].
const JP_VOICE_NUM: usize = 53;

/// What the drive reads a second at double speed, of all channels together.
pub(crate) const SECTORS_PER_SECOND: u32 = 150;
const FILE: u8 = 1;
const CODING_STEREO: u8 = 1;
const CODING_HALF_RATE: u8 = 4;
const CODING_8_BIT: u8 = 0x10;
const XA_RATE: u32 = 37800;
const GROUPS: usize = 18;
const GROUP: usize = 128;
const UNITS: usize = 8;
const UNIT: usize = 28;
/// [`Xa::field`] polls the drive on every 11th field.
const POLL: u16 = 10;
/// PAL fields from the read command to the head's first sector, as the drive seeks in a stage
/// (the briefing's first track, with the file looked up in the directory, takes 33 more); the drive
/// seeks as long on NTSC.
const SEEK: u8 = 23;
/// What the mixer plays of a track starts this many fields after [`Xa::play`]: the read, then the
/// seek.
pub const LATENCY_FIELDS: u32 = SEEK as u32 + 1;

/// A sound of the tables: `channel` from sector `start` to `end` of the file (of all channels).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub path: PathBuf,
    pub channel: u8,
    pub start: u32,
    pub end: u32,
}

/// The music table and the speech tables of English, French, Italian and Japanese (Japan's only one
/// — of language 0) with their files.
#[derive(Clone, Default)]
pub struct Tables {
    /// By [`crate::sound::Sound::play_music`]'s number.
    pub music: Vec<Track>,
    /// By the save's language; (id, sound).
    voices: [Vec<(u8, Track)>; 3],
    /// Over the language's with the save's Japanese voice flag.
    japanese: Vec<(u8, Track)>,
    /// The edition's: [`Xa`] moves the head by them.
    pub fields_hz: u32,
    /// Japan's speech is at the music volume.
    pub jp: bool,
}

impl Tables {
    /// From `exe`, the files in the game data directory `data`.
    pub fn read(exe: &Exe, data: &Data) -> io::Result<Self> {
        let jp = matches!(exe.edition(), Edition::Jp | Edition::Jp1);
        let music = (0..music_num(exe.edition()))
            .map(|n| {
                let at = exe.addrs().music_table + n * if jp { 8 } else { 12 };
                let file = exe.str(exe.u32(at)?)?;
                let e = exe.bytes(at + 4, 5)?;
                // Japan's entry has no start: the channel's beginning.
                let (start, end) = match jp {
                    true => ([0, 0], [e[1], e[2]]),
                    false => ([e[1], e[2]], [e[3], e[4]]),
                };
                Ok(track(data.xa(&file), e[0], start, end))
            })
            .collect::<io::Result<_>>()?;
        let a = exe.addrs();
        // English, French, Italian: the table and the pointer to its file's path; an edition's
        // missing language has none.
        let languages = [
            (a.voice_e.or(a.voice), a.voice_file_e.or(a.voice_file)),
            (a.voice_f, a.voice_file_f),
            (a.voice_i, a.voice_file_i),
        ];
        let rows = if jp { JP_VOICE_NUM } else { usize::MAX };
        let mut voices: [Vec<_>; 3] = Default::default();
        for (table, (at, file)) in voices.iter_mut().zip(languages) {
            *table = voice_table(exe, data, at.zip(file), rows)?;
        }
        let japanese = voice_table(exe, data, a.voice_j.zip(a.voice_file_j), rows)?;
        Ok(Self {
            music,
            voices,
            japanese,
            fields_hz: exe.edition().video().fields_hz(),
            jp,
        })
    }

    /// From the game data directory's `MAIN.EXE`.
    pub fn load(data: &Data) -> io::Result<Self> {
        Self::read(&data.exe(Module::Main)?, data)
    }

    /// The speech `id`: of the Japanese table first when `japanese`, else of `language`'s.
    pub fn voice(&self, language: usize, japanese: bool, id: u8) -> Option<&Track> {
        let tables = (japanese.then_some(&self.japanese)).into_iter();
        (tables.chain([&self.voices[language]]))
            .find_map(|table| table.iter().find(|(i, _)| *i == id))
            .map(|(_, track)| track)
    }
}

/// The speech of the table at `at` till [`VOICE_END`] or `rows`, of the file `file` points to; none
/// without the table.
fn voice_table(
    exe: &Exe,
    data: &Data,
    table: Option<(u32, u32)>,
    rows: usize,
) -> io::Result<Vec<(u8, Track)>> {
    let Some((at, file)) = table else {
        return Ok(Vec::new());
    };
    let cd_path = exe.str(exe.u32(file)?)?;
    let path = (cd_path.strip_prefix('\\'))
        .and_then(|p| p.strip_suffix(";1"))
        .ok_or_else(|| invalid(format!("XA path {cd_path:?}")))?;
    let mut table = Vec::new();
    for entry in (at..).step_by(VOICE_ENTRY as usize).take(rows) {
        let id = exe.bytes(entry, 1)?[0];
        if id == VOICE_END {
            break;
        }
        let e = exe.bytes(entry + 1, 5)?;
        table.push((id, track(data.path(path), e[0], [e[1], e[2]], [e[3], e[4]])));
    }
    Ok(table)
}

/// The rows of the music table.
fn music_num(edition: Edition) -> u32 {
    match edition {
        Edition::Eu => 51,
        Edition::Us => 31,
        Edition::Jp | Edition::Jp1 => 26,
    }
}

/// `start` and `end` — a minute and a second in BCD.
fn track(path: PathBuf, channel: u8, start: [u8; 2], end: [u8; 2]) -> Track {
    let bcd = |b: u8| u32::from(b >> 4) * 10 + u32::from(b & 0xf);
    let sector = |[m, s]: [u8; 2]| (bcd(m) * 60 + bcd(s)) * SECTORS_PER_SECOND;
    Track {
        path,
        channel,
        start: sector(start),
        end: sector(end),
    }
}

/// A track's channel as the drive plays it: sector after sector from `start` through `end`, again
/// from `start` when `looping`, decoded to 16-bit stereo frames.
#[derive(Debug)]
pub struct Stream {
    file: BufReader<File>,
    track: Track,
    looping: bool,
    /// The next sector to read.
    sector: u32,
    /// Of the left (or the only) side and the right.
    history: [[i32; 2]; 2],
    /// The last sector's, and how many of them have played.
    frames: Vec<[i16; 2]>,
    played: usize,
    rate: u32,
}

impl Stream {
    pub fn open(track: &Track, looping: bool) -> io::Result<Self> {
        let file = File::open(&track.path).map_err(|e| context(&track.path, e))?;
        let mut stream = Self {
            file: BufReader::new(file),
            track: track.clone(),
            looping,
            sector: track.start,
            history: [[0; 2]; 2],
            frames: Vec::new(),
            played: 0,
            rate: XA_RATE,
        };
        stream.seek()?;
        Ok(stream)
    }

    /// Of the frames [`Stream::frame`] gives now.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The next frame, left and right; `None` — the track has ended.
    pub fn frame(&mut self) -> io::Result<Option<[i16; 2]>> {
        while self.played == self.frames.len() {
            if !self.read().map_err(|e| context(&self.track.path, e))? {
                return Ok(None);
            }
        }
        self.played += 1;
        Ok(Some(self.frames[self.played - 1]))
    }

    fn seek(&mut self) -> io::Result<()> {
        self.file
            .seek(SeekFrom::Start(
                u64::from(self.sector) * STREAM_SECTOR as u64,
            ))
            .map(drop)
    }

    /// Decodes the channel's next sector; `false` — none is left.
    fn read(&mut self) -> io::Result<bool> {
        // A looping track whose channel has no sound ends after one round instead of spinning.
        let mut looped = false;
        let sector = loop {
            let next = match self.sector > self.track.end {
                true => None,
                false => next_sector(&mut self.file)?,
            };
            let Some(sector) = next else {
                if !self.looping || looped {
                    return Ok(false);
                }
                looped = true;
                self.sector = self.track.start;
                self.seek()?;
                continue;
            };
            self.sector += 1;
            if (sector[0] == FILE)
                && (sector[1] == self.track.channel)
                && (sector[2] & SUBMODE_AUDIO != 0)
            {
                break sector;
            }
        };
        let coding = sector[3];
        if coding & CODING_8_BIT != 0 {
            return Err(invalid(format!(
                "sector {}: 8-bit XA, which the game's files lack",
                self.sector - 1
            )));
        }
        let stereo = coding & CODING_STEREO != 0;
        self.rate = if coding & CODING_HALF_RATE != 0 {
            XA_RATE / 2
        } else {
            XA_RATE
        };
        let mut sides = [Vec::new(), Vec::new()];
        for group in sector[8..8 + GROUPS * GROUP].as_chunks::<GROUP>().0 {
            for unit in 0..UNITS {
                let side = usize::from(stereo) & unit;
                let nibbles =
                    (0..UNIT).map(|w| (group[16 + w * 4 + unit / 2] >> ((unit & 1) * 4)) & 0xf);
                adpcm(
                    nibbles,
                    group[4 + unit],
                    &mut self.history[side],
                    &mut sides[side],
                );
            }
        }
        let [left, right] = sides;
        self.frames = match stereo {
            true => left.into_iter().zip(right).map(|(l, r)| [l, r]).collect(),
            false => left.into_iter().map(|s| [s, s]).collect(),
        };
        self.played = 0;
        Ok(true)
    }
}

/// The XA drive as the logic sees it: [`Xa::field`] follows the drive's head at
/// `SECTORS_PER_SECOND`. What plays is the mixer's [`Stream`].
#[derive(Default)]
pub struct Xa {
    /// The track's start, end and loop while [`Xa::field`] runs (on each field).
    track: Option<(i32, i32, bool)>,
    /// The read starts on the next field.
    read_next: bool,
    /// Fields the drive still seeks before the head moves.
    seek: u8,
    timer: u16,
    /// Where the drive reads, of the file's sectors × `fields_hz`; `None` — paused.
    head: Option<i32>,
    fields_hz: i32,
    /// The last command asked where the head is: the next poll gets the position.
    asked: bool,
    pos: i32,
    /// The drive's status says it reads.
    reading: bool,
}

impl Xa {
    /// On a TV system of `fields_hz`.
    pub fn play(&mut self, track: &Track, looping: bool, fields_hz: u32) {
        *self = Self {
            track: Some((track.start as i32, track.end as i32, looping)),
            read_next: true,
            seek: (u32::from(SEEK) * fields_hz / Video::Pal.fields_hz()) as u8,
            fields_hz: fields_hz as i32,
            ..Self::default()
        };
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }

    /// Sectors from the start as the last poll found them; `None` (−1) — not playing (yet, or any
    /// more).
    pub fn tell(&self) -> Option<i32> {
        match self.track {
            Some((start, ..)) if self.reading => Some(self.pos - start),
            _ => None,
        }
    }

    /// Sectors from the last poll's to the end; 0 — not playing.
    pub fn remain(&self) -> i32 {
        self.track.map_or(0, |(_, end, _)| end - self.pos)
    }

    /// A field: the original polls the drive from its field callback.
    pub fn field(&mut self) {
        let Some((start, end, looping)) = self.track else {
            return;
        };
        if std::mem::take(&mut self.read_next) {
            self.head = Some(start * self.fields_hz);
            self.asked = false;
            return;
        }
        if let Some(head) = &mut self.head {
            match self.seek {
                0 => *head += SECTORS_PER_SECOND as i32,
                _ => self.seek -= 1,
            }
        }
        self.timer += 1;
        if self.timer <= POLL {
            return;
        }
        self.timer = 0;
        let Some(head) = self.head else {
            return;
        };
        if !std::mem::replace(&mut self.asked, true) {
            return;
        }
        self.pos = head / self.fields_hz;
        if self.reading && (end < self.pos) {
            self.reading = false;
            match looping {
                true => self.read_next = true,
                false => self.head = None,
            }
            return;
        }
        self.reading = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::tests::data;
    use crate::exe::tests::main_exe;

    fn tables() -> Tables {
        Tables::read(&main_exe(), &data()).unwrap()
    }

    #[test]
    fn the_tables_read_as_c() {
        if crate::data::tests::no_data() {
            return;
        }
        let tables = tables();
        assert!(
            tables
                .music
                .iter()
                .all(|t| t.path.is_file() && (t.start < t.end))
        );
        let ends = |language, japanese, id, file: &str| {
            (tables.voice(language, japanese, id))
                .is_some_and(|voice| voice.path.ends_with(format!("TENCHU/XA/{file}")))
        };
        match data().edition() {
            Edition::Eu => {
                assert_eq!(tables.music.len(), 51);
                // The Japanese row {2, 8, {0, 0x41}, {0, 0x45}}; English has no 0x37 of Japanese,
                // Japanese no 0x4e.
                let voice = tables.voice(0, true, 2).unwrap();
                assert!(voice.path.ends_with("TENCHU/XA/EVENT_J.XA"));
                assert_eq!(
                    (voice.channel, voice.start, voice.end),
                    (8, 41 * 150, 45 * 150)
                );
                assert!(ends(0, true, 0x4e, "EVENT_E.XA"));
                assert!(ends(2, false, 2, "EVENT_I.XA"));
            }
            Edition::Us => {
                assert_eq!(tables.music.len(), 31);
                // The Japanese row {2, 5, {1, 0}, {1, 4}}; Japanese has no 0x52 of English.
                let voice = tables.voice(0, true, 2).unwrap();
                assert!(voice.path.ends_with("TENCHU/XA/EVENTJ.XA"));
                assert_eq!(
                    (voice.channel, voice.start, voice.end),
                    (5, 60 * 150, 64 * 150)
                );
                assert!(ends(0, true, 0x52, "EVENT.XA"));
                assert!(ends(0, false, 2, "EVENT.XA"));
            }
            Edition::Jp | Edition::Jp1 => {
                assert_eq!(tables.music.len(), 26);
                // Music 25 {"TENCHU5.XA", 3, {0, 0x56}}: from the channel's start.
                assert_eq!(
                    tables.music[25],
                    Track {
                        path: data().path("TENCHU5.XA"),
                        channel: 3,
                        start: 0,
                        end: 56 * 150,
                    }
                );
                // The speech table's first row {1, 5, {0, 0x30}, {0, 0x46}} and last {0x37, 7, {4,
                // 0x40}, {4, 0x55}}, whatever the flag.
                let voice = |id| {
                    let v = tables.voice(0, true, id).unwrap();
                    (v.path.clone(), v.channel, v.start, v.end)
                };
                let file = data().path("TENCHU3.XA");
                assert_eq!(voice(1), (file.clone(), 5, 30 * 150, 46 * 150));
                assert_eq!(voice(0x37), (file, 7, 280 * 150, 295 * 150));
            }
        }
        assert!(tables.voice(0, false, 0xfe).is_none());
    }

    #[test]
    fn a_channel_decodes_as_sounds_py() {
        if crate::data::tests::no_data() {
            return;
        }
        let (file, expected) = match data().edition() {
            Edition::Eu => ("EVENT_J.XA", (1_774_080, 1_001_623, 1_865_805_203)),
            Edition::Us => ("EVENTJ.XA", (3_116_736, 913_127, 1_505_429_441)),
            // Every XA of Japan is stereo; `sounds.py` decodes mono only.
            Edition::Jp | Edition::Jp1 => return,
        };
        let path = data().xa(file);
        let end = (std::fs::metadata(&path).unwrap().len() / STREAM_SECTOR as u64) as u32;
        let track = Track {
            path,
            channel: 4,
            start: 0,
            end,
        };
        let mut stream = Stream::open(&track, false).unwrap();
        let (mut len, mut sum, mut magnitude) = (0, 0, 0);
        while let Some([l, r]) = stream.frame().unwrap() {
            assert_eq!(l, r, "mono");
            len += 1;
            sum += i64::from(l);
            magnitude += i64::from(l).abs();
        }
        // Its length, sum and sum of magnitudes.
        assert_eq!((len, sum, magnitude), expected);
        assert_eq!(stream.rate(), XA_RATE);
    }

    const RESULTS: usize = 10;

    #[test]
    fn music_is_stereo_and_loops() {
        if crate::data::tests::no_data() {
            return;
        }
        let music = &tables().music[RESULTS];
        let track = Track {
            end: music.start + 32,
            ..music.clone()
        };
        let mut once = Stream::open(&track, false).unwrap();
        let mut frames = Vec::new();
        while let Some(frame) = once.frame().unwrap() {
            frames.push(frame);
        }
        assert!(frames.iter().any(|[l, r]| l != r), "stereo");
        assert_eq!(
            frames.len() % (GROUPS * UNITS / 2 * UNIT),
            0,
            "whole sectors"
        );
        let mut looping = Stream::open(&track, true).unwrap();
        for _ in 0..frames.len() {
            looping.frame().unwrap().unwrap();
        }
        let last = looping.sector;
        looping.frame().unwrap().unwrap();
        assert!(looping.sector < last, "again from the start");
    }

    #[test]
    fn tell_follows_the_polls_and_the_end() {
        if crate::data::tests::no_data() {
            return;
        }
        let music = &tables().music[RESULTS];
        let track = Track {
            end: music.start + 150,
            ..music.clone()
        };
        for looping in [false, true] {
            let mut xa = Xa::default();
            xa.play(&track, looping, 50);
            let tells: Vec<_> = (0..120)
                .map(|_| {
                    xa.field();
                    xa.tell()
                })
                .collect();
            // The read starts on the 1st field, the head moves 3 sectors a field from the 25th
            // (`SEEK`); the 12th asks where it is, the 23rd learns it is still at the start, then
            // every 11 fields (29 on the 34th).
            assert!(tells[..22].iter().all(Option::is_none), "{tells:?}");
            assert_eq!(
                [
                    tells[22], tells[33], tells[44], tells[55], tells[66], tells[76]
                ],
                [0, 30, 63, 96, 129, 129].map(Some)
            );
            // The 78th finds the head past the end.
            assert_eq!(tells[77], None);
            match looping {
                false => assert!(tells[77..].iter().all(Option::is_none)),
                // Again from the start on the 79th field without a seek: the 90th asks, the 101st
                // learns.
                true => assert_eq!([tells[99], tells[100]], [None, Some(66)]),
            }
        }
        // NTSC: the seek as long as PAL's (27 fields), then 2.5 sectors a field (14 and 41).
        let mut xa = Xa::default();
        xa.play(&track, false, 60);
        let tells: Vec<_> = (0..45)
            .map(|_| {
                xa.field();
                xa.tell()
            })
            .collect();
        assert_eq!([tells[22], tells[33], tells[44]], [0, 15, 42].map(Some));
        let mut xa = Xa::default();
        xa.play(&track, true, 50);
        for _ in 0..30 {
            xa.field();
        }
        xa.stop();
        assert_eq!(xa.tell(), None);
    }
}
