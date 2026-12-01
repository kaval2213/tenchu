//! Sound banks `.VAB` (libsnd VH + VB in one file) with their VAG samples
//! decoded, the effects the logic plays ([`Sound::key_on`], [`Sound::se_3d`]) and the mixer that
//! plays them.

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::io;
use std::sync::Arc;

use glam::Vec3;

use crate::area::square_root0;
use crate::camera::{Camera, Mode};
use crate::data::Data;
use crate::human::{angle_to, units};
use crate::save::{Save, language_dir};
use crate::tim::le16;
use crate::vol::{Vol, invalid};
use crate::xa;

/// Output rate of [`Mixer`].
pub const RATE: u32 = 48000;
pub const MUSIC_GAME_OVER: usize = 9;
pub const MUSIC_RESULTS: usize = 10;
/// PAL.
const FIELD_RATE: u32 = 50;
pub const SE_PAUSE_ON: i16 = 0x09;
/// Also the pause's code taken.
pub const SE_PAUSE_OFF: i16 = 0x0a;
pub const SE_CURSOR: i16 = 0x0b;
/// Not allowed.
pub const SE_BUZZER: i16 = 0x0c;
pub const SE_ITEM_ADD: i16 = 0x0d;
/// The HUD's ki under 0.
pub const SE_KI_ALERT: i16 = 0x0e;
pub const SE_TURN: i16 = 0x10;
pub const SE_STEP: i16 = 0x11;
/// The step of `MOTION_ARMED_WALK`: [`Sound::se_3d`] plays it at half volume.
pub const SE_ARMED_STEP: i16 = 0x12;
pub const SE_ROLL: i16 = 0x13;
/// `SE_ARMED_STEP` in shallow water.
pub const SE_ARMED_STEP_B: i16 = 0x14;
pub const SE_SWIM: i16 = 0x15;
pub const SE_SPLASH: i16 = 0x16;
pub const SE_JUMP: i16 = 0x17;
pub const SE_HOOK_PULL: i16 = 0x18;
pub const SE_LAND: i16 = 0x19;
pub const SE_LAND_HARD: i16 = 0x1a;
/// Hung on a ledge, a part cut off.
pub const SE_THUD: i16 = 0x1b;
pub const SE_BODY_FALL: i16 = 0x1d;
pub const SE_HOOK_FIRE: i16 = 0x1e;
/// The hook caught.
pub const SE_CLACK: i16 = 0x1f;
pub const SE_MINE_DROP: i16 = 0x22;
pub const SE_SMOKE: i16 = 0x23;
pub const SE_HEAL: i16 = 0x24;
pub const SE_EXPLODE: i16 = 0x25;
pub const SE_ORB_TOSS: i16 = 0x26;
pub const SE_MAP: i16 = 0x27;
pub const SE_BLAST: i16 = 0x28;
pub const SE_HIT_BODY: i16 = 0x30;
pub const SE_HIT_HARD: i16 = 0x31;
pub const SE_STRIKE_BODY: i16 = 0x34;
pub const SE_STRIKE_HARD: i16 = 0x35;
pub const SE_CLASH: i16 = 0x36;
pub const SE_BLOOD: i16 = 0x37;
pub const SE_DEATH_BLOW: i16 = 0x38;
pub const SE_THUNDER: i16 = 0x39;
pub const SE_DOOR: i16 = 0x40;
/// Stages 8 and 9.
pub const SE_BOSS_DEATH: i16 = 0x41;
/// The whistle's calm (`ItemKind::Manebue`).
pub const SE_CALM: i16 = 0x43;
/// The stage objects' sounds (`Misc`): `SE_STAGE` + 0..3.
pub const SE_STAGE: i16 = 0x44;
pub const SE_SPARK: i16 = 0x47;
pub const SE_PLAYER_JUMP: i16 = 0x48;
pub const SE_PLAYER_FALL: i16 = 0x49;
/// A silent kill's blow before the blood.
pub const SE_KILL_BLOW: i16 = 0x4a;
/// The blows of a silent kill from the side.
pub const SE_KILL_HIT: i16 = 0x4b;
/// The player's grunt: an item, healing, a silent kill's start.
pub const SE_PLAYER_GRUNT: i16 = 0x4c;
/// The program of the player's voice (`Human::voice`).
pub const SE_PLAYER: i16 = 0x50;
const VOICES: usize = 24;
/// [`Sound::play_xa`]: from this on — music, looping.
const XA_MUSIC: i16 = 100;
/// The loudest volume of an effect, the master, the XA and the save's settings.
pub const MAX_VOLUME: u8 = 127;
/// [`Sound::key_on`]'s `arg` at full volume, in the centre.
pub const LOUD: i32 = MAX_VOLUME as i32;
const CENTRE: u8 = 0x40;
/// The original's auto pan moves the pan a unit per sound library tick: 60 a second.
const PAN_PER_SECOND: f32 = 60.0;
/// [`Sound::se_3d`]: nothing is heard this far on XZ, or this far up or down.
const HEARD: i32 = 18000;
const HEARD_JP: i32 = 20000;
const HEARD_Y: i32 = 10000;
/// [`Sound::se_3d`]: this near on XZ and in height — full volume, no pan.
const NEAR: i32 = 2000;

/// Rate of every tone as [`Sound::key_on`] plays it: note 0x24 two octaves under the centre note 60
/// of 44.1 kHz.
pub const TONE_RATE: u32 = 11025;

const PROGRAMS: usize = 0x20;
const TONES: usize = 0x820;
const TONE: usize = 0x20;
const SLOTS: usize = 16;
const MODE_TONE: u8 = 4;
/// What every tone of the game's banks has, the only one the mixer knows: full volume, centred,
/// centre note 60, no fine tune, ADSR 0x80FF/0xDFFF (instant attack, sustain at the top, release
/// too slow to hear).
const TONE_ATTRIBUTES: [u8; 4] = [MAX_VOLUME, CENTRE, 60, 0];
const ADSR: [u16; 2] = [0x80ff, 0xdfff];
const VOLUME_PAN: [u8; 2] = [MAX_VOLUME, CENTRE];
const BLOCK: usize = 16;
const BLOCK_END: u8 = 1;
/// With [`BLOCK_END`]: the SPU goes on from the loop's start instead of stopping.
const BLOCK_REPEAT: u8 = 2;
const BLOCK_LOOP_START: u8 = 4;

/// Mono 16-bit samples at [`TONE_RATE`].
pub type Samples = Arc<[i16]>;

#[derive(Default)]
pub struct Vab {
    /// By effect id (program << 4 | tone): the samples and where a looped one starts again.
    tones: HashMap<i16, (Samples, Option<usize>)>,
}

impl Vab {
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        let programs = usize::from(le16(data, 0x12)?);
        let slots = programs * SLOTS;
        let sizes = TONES + slots * TONE;
        let bodies = sizes + 0x200;
        if (data.get(0x18..0x1a) != Some(&VOLUME_PAN[..]))
            || (0..128).any(|p| {
                let at = PROGRAMS + p * 0x10;
                (data.get(at) != Some(&0))
                    && ([data.get(at + 1), data.get(at + 4)] != VOLUME_PAN.each_ref().map(Some))
            })
        {
            return Err(invalid(
                "VAB with a bank or program volume or pan the game never uses",
            ));
        }
        let mut starts = vec![bodies];
        for vag in 1..256 {
            starts.push(starts[vag - 1] + usize::from(le16(data, sizes + vag * 2)?) * 8);
        }
        let mut tones = HashMap::new();
        for slot in 0..slots {
            let at = TONES + slot * TONE;
            let tone = data
                .get(at..at + TONE)
                .ok_or_else(|| invalid("truncated VAB"))?;
            if tone[1] != MODE_TONE {
                continue;
            }
            if (tone[2..6] != TONE_ATTRIBUTES) || ([le16(tone, 0x10)?, le16(tone, 0x12)?] != ADSR) {
                return Err(invalid(format!(
                    "VAB tone {slot}: attributes the game never uses"
                )));
            }
            let program = le16(tone, 0x14)? as i16;
            let vag = usize::from(le16(tone, 0x16)?);
            let body = (1..256)
                .contains(&vag)
                .then(|| data.get(starts[vag - 1]..starts[vag]))
                .flatten()
                .ok_or_else(|| invalid(format!("VAB tone {slot}: bad VAG {vag}")))?;
            let (samples, looped) = vag_decode(body)?;
            tones.insert(
                program << 4 | (slot % SLOTS) as i16,
                (samples.into(), looped),
            );
        }
        Ok(Self { tones })
    }

    /// The tone effect `id` plays; `None` for an empty slot.
    pub fn tone(&self, id: i16) -> Option<&Samples> {
        self.tones.get(&id).map(|(samples, _)| samples)
    }
}

/// The bank of stage `stage` (1-based) for Rikimaru (`alt == false`) or Ayame, in `language`'s
/// directory.
pub(crate) fn stage_bank(
    vol: &mut Vol,
    language: usize,
    stage: usize,
    alt: bool,
) -> io::Result<Vab> {
    let path = format!(
        r"SOUND\{}STAGE{stage}{}.VAB",
        language_dir(vol.edition(), language),
        if alt { 'A' } else { 'R' }
    );
    vol.parse(&path, Vab::parse)
}

/// The menu's bank is the training's.
const MENU_BANK_STAGE: usize = 9;
/// Tones of `menu_bank`.
pub const SE_MENU_CURSOR: i16 = 0x03;
pub const SE_MENU_OK: i16 = 0x04;
/// A choice changed: the stage's layout, Japan's settings.
pub const SE_MENU_LAYOUT: i16 = 0x05;
pub const SE_MENU_SLIDE: i16 = 0x06;

/// MENU's XA and its bank in `save`'s language.
pub(crate) fn menu_sound(data: &Data, vol: &mut Vol, save: &Save) -> io::Result<Sound> {
    let mut sound = Sound::xa_only(data)?;
    sound.bank = menu_bank(vol, save.language)?;
    Ok(sound)
}

/// The menu's bank in `language`.
pub fn menu_bank(vol: &mut Vol, language: usize) -> io::Result<Vab> {
    stage_bank(vol, language, MENU_BANK_STAGE, false)
}

/// What the mixer is told to do, in the order the logic told it.
#[derive(Debug)]
pub enum Command {
    /// A tone on the next of the 24 voices — `None`: a tone the bank lacks takes its turn but plays
    /// nothing — at `volume` (0–127) from the centre, then auto-panned to `pan` (0 — left, 127 —
    /// right).
    KeyOn {
        samples: Option<Samples>,
        volume: u8,
        pan: u8,
        /// Of the samples: the note's.
        rate: u32,
        /// The sample a looped tone goes on from after its last, until the voice is keyed again
        /// (Japan's `0x130` of `STAGE1A`/`1R`; the game never keys a voice off).
        looped: Option<usize>,
    },
    /// The master volume, 0–127: of the XA too.
    Master(u8),
    /// The track at `volume` (0–127), in place of what played, silent for `latency` fields first.
    XaPlay {
        track: xa::Track,
        looping: bool,
        volume: u8,
        latency: u32,
    },
    XaStop,
    /// The volume of the XA playing, 0–127.
    XaVolume(u8),
}

/// The save's music and effects volumes, 0–127.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Volume {
    /// Also of Japan's speech.
    pub music: u8,
    /// Also of the speech but Japan's.
    pub effects: u8,
}

impl Default for Volume {
    /// The original's new game.
    fn default() -> Self {
        Self {
            music: 0x60,
            effects: 0x60,
        }
    }
}

/// The sound the logic plays: the stage's bank, the XA and the commands since the window took them.
#[derive(Default)]
pub struct Sound {
    pub bank: Vab,
    pub commands: Vec<Command>,
    /// Where [`Sound::se_3d`] hears from: the player's `pos` and `rot.y` after its last update.
    pub listener: (Vec3, f32),
    pub xa: xa::Xa,
    pub tracks: xa::Tables,
    /// The save's language and Japanese voice flag (`Flags::VOICE_J`): which speech plays.
    pub language: usize,
    pub japanese: bool,
    volume: Volume,
    /// The XA last played is speech: its volume is of the effects (Japan's — of the music).
    speech: bool,
}

impl Sound {
    /// Of the XA only, of the game data directory `data` (a screen's).
    pub fn xa_only(data: &Data) -> io::Result<Self> {
        Ok(Self {
            tracks: xa::Tables::load(data)?,
            ..Self::default()
        })
    }

    /// The XA playing takes the new volume at once, as on the original's volume screen.
    pub fn set_volume(&mut self, volume: Volume) {
        if volume != self.volume {
            self.volume = volume;
            self.commands.push(Command::XaVolume(self.xa_volume()));
        }
    }

    /// The speech's: the effects volume · 6/5 (Japan's — the music volume); the music's: the music
    /// volume.
    fn xa_volume(&self) -> u8 {
        match self.speech && !self.tracks.jp {
            true => (self.volume.effects + self.volume.effects / 5).min(MAX_VOLUME),
            false => self.volume.music,
        }
    }

    /// Speech `n`, from `XA_MUSIC` on — music `n − 100`, looping.
    pub fn play_xa(&mut self, n: i16) {
        match n {
            ..XA_MUSIC => self.play_voice(n),
            _ => self.play_music((n - XA_MUSIC) as usize, true),
        }
    }

    /// Music `n`; a number past the table stops the XA.
    pub fn play_music(&mut self, n: usize, looping: bool) {
        self.play_track(|t| t.music.get(n), looping, false);
    }

    /// Speech `id`; one the tables lack stops the XA.
    fn play_voice(&mut self, id: i16) {
        let (language, japanese) = (self.language, self.japanese);
        let id = u8::try_from(id).ok();
        self.play_track(
            |t| id.and_then(|id| t.voice(language, japanese, id)),
            false,
            true,
        );
    }

    /// The track `find` gives of the tables, as speech or music; none stops the XA.
    fn play_track(
        &mut self,
        find: impl FnOnce(&xa::Tables) -> Option<&xa::Track>,
        looping: bool,
        speech: bool,
    ) {
        let Some(track) = find(&self.tracks) else {
            return self.xa_stop();
        };
        self.speech = speech;
        self.xa.play(track, looping, self.tracks.fields_hz);
        let play = Command::XaPlay {
            track: track.clone(),
            looping,
            volume: self.xa_volume(),
            latency: xa::LATENCY_FIELDS,
        };
        self.commands.extend([Command::Master(MAX_VOLUME), play]);
    }

    pub fn xa_stop(&mut self) {
        self.xa.stop();
        self.commands.push(Command::XaStop);
    }

    /// Effect `id` (program << 4 | tone), `arg` — volume in bits 0–6, from bit 8 the angle (4096 a
    /// turn), panned by its sine.
    pub fn key_on(&mut self, id: i16, arg: i32) {
        self.key_on_at(id, arg, TONE_RATE);
    }

    /// For MENU's movie with a script: [`Self::key_on`] at note 0x30, an octave higher.
    pub fn key_on2(&mut self, id: i16, arg: i32) {
        self.key_on_at(id, arg, TONE_RATE * 2);
    }

    fn key_on_at(&mut self, id: i16, arg: i32, rate: u32) {
        let volume = (((arg & 0x7f) * i32::from(self.volume.effects)) >> 7) as u8;
        let angle = (arg >> 8) as f32 * TAU / 4096.0;
        let pan = (63.0 * angle.sin()).round() as i32;
        let (samples, looped) = self.bank.tones.get(&id).cloned().unzip();
        self.commands.push(Command::KeyOn {
            samples,
            volume,
            pan: (i32::from(CENTRE) + pan) as u8,
            rate,
            looped: looped.flatten(),
        });
    }

    /// Effect `id` at `at` as the player hears it (`listener`) — quieter with the distance on XZ
    /// and in height, panned by the angle from where the player looks (in first person — also the
    /// camera's turn). `None` — where the player is. Japan's hears farther, in any height, always
    /// panned, by the angle of the player alone.
    pub fn se_3d(&mut self, id: i16, at: Option<Vec3>, camera: &Camera) {
        let Some(at) = at else {
            return self.key_on(id, if id == SE_ARMED_STEP { LOUD / 2 } else { LOUD });
        };
        let (pos, rot_y) = self.listener;
        let d = (at - pos).round().as_ivec3();
        let distance = square_root0(d.x.wrapping_mul(d.x).wrapping_add(d.z.wrapping_mul(d.z)));
        if camera.jp {
            if distance >= HEARD_JP {
                return;
            }
            let pan = units(angle_to(d.x as f32, d.z as f32, rot_y));
            return self.key_on(id, (pan << 8) | (LOUD - (distance << 7) / HEARD_JP));
        }
        let dy = d.y.abs();
        if (distance >= HEARD) || (dy >= HEARD_Y) {
            return;
        }
        let (volume, pan) = if (distance < NEAR) && (dy < NEAR) {
            (LOUD, 0)
        } else {
            let volume = (LOUD - (distance << 7) / HEARD) * (HEARD_Y - dy) / HEARD_Y;
            let mut pan = units((-d.x as f32).atan2(-d.z as f32)) - units(rot_y);
            if matches!(camera.mode, Mode::FirstPerson(_)) {
                pan -= units(camera.yaw);
            }
            (volume, pan)
        };
        self.key_on(id, (pan << 8) | volume);
    }
}

/// The SPU as the game uses it: 24 voices of whole tones from start to end at [`TONE_RATE`], each
/// at its volume and pan, and the XA, all under the master volume. Gives stereo at [`RATE`].
pub struct Mixer {
    voices: [Option<Voice>; VOICES],
    xa: Option<XaVoice>,
    /// The voice after the one keyed last.
    next: usize,
    master: f32,
    /// Mono output: each effect at the louder of its sides on both; the XA stays stereo, as the CD
    /// input's volume.
    pub mono: bool,
}

struct Voice {
    samples: Samples,
    /// Frames of [`RATE`] played.
    played: u64,
    volume: f32,
    pan: f32,
    target: f32,
    rate: u32,
    looped: Option<usize>,
}

impl Default for Mixer {
    /// As the original's sound init leaves it: silent, master volume 127.
    fn default() -> Self {
        Self {
            voices: Default::default(),
            xa: None,
            next: 0,
            master: 1.0,
            mono: false,
        }
    }
}

impl Mixer {
    /// An error — the XA's file failed to open.
    pub fn command(&mut self, command: Command) -> io::Result<()> {
        match command {
            Command::KeyOn {
                samples,
                volume,
                pan,
                rate,
                looped,
            } => {
                let voice = self.next;
                self.next = (voice + 1) % VOICES;
                if let Some(samples) = samples {
                    self.voices[voice] = Some(Voice {
                        samples,
                        played: 0,
                        volume: unit(volume),
                        pan: CENTRE.into(),
                        target: pan.into(),
                        rate,
                        looped,
                    });
                }
            }
            Command::Master(volume) => self.master = unit(volume),
            Command::XaPlay {
                track,
                looping,
                volume,
                latency,
            } => {
                self.xa = Some(XaVoice {
                    stream: xa::Stream::open(&track, looping)?,
                    volume: unit(volume),
                    silent: (latency * RATE / FIELD_RATE) as usize,
                    window: [[0.0; 2]; 4],
                    phase: 0.0,
                    ended: 0,
                });
            }
            Command::XaStop => self.xa = None,
            Command::XaVolume(volume) => {
                if let Some(xa) = &mut self.xa {
                    xa.volume = unit(volume);
                }
            }
        }
        Ok(())
    }

    /// Fills `out`, left and right in turn, with what plays next; an error — the XA's file failed
    /// to read.
    pub fn mix(&mut self, out: &mut [f32]) -> io::Result<()> {
        out.fill(0.0);
        if let Some(xa) = &mut self.xa
            && !xa.play(out)?
        {
            self.xa = None;
        }
        for slot in &mut self.voices {
            if let Some(voice) = slot
                && !voice.play(out, self.mono)
            {
                *slot = None;
            }
        }
        for s in out {
            *s = (*s * self.master).clamp(-1.0, 1.0);
        }
        Ok(())
    }
}

struct XaVoice {
    stream: xa::Stream,
    volume: f32,
    /// Frames before the drive's head reaches the track.
    silent: usize,
    /// The last 4 frames of the stream: what plays lies between the middle two.
    window: [[f32; 2]; 4],
    /// From `window[1]` to `window[2]`, 0–1.
    phase: f32,
    /// Silent frames pushed into `window` since the stream ended.
    ended: u8,
}

impl XaVoice {
    /// Adds itself to `out`; `false` — it has ended.
    fn play(&mut self, out: &mut [f32]) -> io::Result<bool> {
        let silent = self.silent.min(out.len() / 2);
        self.silent -= silent;
        for frame in out[silent * 2..].as_chunks_mut::<2>().0 {
            self.phase += self.stream.rate() as f32 / RATE as f32;
            while self.phase >= 1.0 {
                self.phase -= 1.0;
                let next = match self.stream.frame()? {
                    Some(f) => f.map(|s| f32::from(s) / 32768.0),
                    // Until its last frame has played through the window's middle.
                    None if self.ended < 2 => {
                        self.ended += 1;
                        [0.0; 2]
                    }
                    None => return Ok(false),
                };
                self.window.rotate_left(1);
                self.window[3] = next;
            }
            for (side, s) in frame.iter_mut().enumerate() {
                *s += hermite(self.window.map(|f| f[side]), self.phase) * self.volume;
            }
        }
        Ok(true)
    }
}

impl Voice {
    /// Adds itself to `out`; `false` — it has ended.
    fn play(&mut self, out: &mut [f32], mono: bool) -> bool {
        const PAN_STEP: f32 = PAN_PER_SECOND / RATE as f32;
        for frame in out.as_chunks_mut::<2>().0 {
            let at = self.played * u64::from(self.rate);
            let i = (at / u64::from(RATE)) as usize;
            let len = self.samples.len();
            if (i >= len) && self.looped.is_none() {
                return false;
            }
            let wrap = |k: usize| match self.looped {
                Some(start) if k >= len => start + (k - start) % (len - start),
                _ => k,
            };
            let s = |k: usize| {
                (i + k)
                    .checked_sub(1)
                    .and_then(|k| self.samples.get(wrap(k)))
                    .map_or(0.0, |&s| f32::from(s) / 32768.0)
            };
            let x = hermite(
                [s(0), s(1), s(2), s(3)],
                (at % u64::from(RATE)) as f32 / RATE as f32,
            ) * self.volume;
            self.pan += (self.target - self.pan).clamp(-PAN_STEP, PAN_STEP);
            let [l, r] = match pan_gains(self.pan) {
                [l, r] if mono => [l.max(r); 2],
                gains => gains,
            };
            frame[0] += x * l;
            frame[1] += x * r;
            self.played += 1;
        }
        true
    }
}

/// The sound library's pan law: under 64 the right side fades, from 64 the left; the program's and
/// the tone's pans (64 in every bank, `Vab::parse`) pass the same law first.
fn pan_gains(pan: f32) -> [f32; 2] {
    let centre = f32::from(CENTRE);
    let side = |pan: f32| match pan < centre {
        true => [1.0, pan / centre],
        false => [(f32::from(MAX_VOLUME) - pan) / centre, 1.0],
    };
    let [l, r] = side(pan);
    let centre = side(centre)[0];
    [l * centre * centre, r]
}

/// A volume of 0..=`MAX_VOLUME` as a gain.
fn unit(volume: u8) -> f32 {
    f32::from(volume) / f32::from(MAX_VOLUME)
}

/// 4-point Hermite (Catmull-Rom) between `x[1]` and `x[2]` at `t`.
fn hermite(x: [f32; 4], t: f32) -> f32 {
    let c1 = 0.5 * (x[2] - x[0]);
    let c2 = x[0] - 2.5 * x[1] + 2.0 * x[2] - 0.5 * x[3];
    let c3 = 0.5 * (x[3] - x[0]) + 1.5 * (x[1] - x[2]);
    ((c3 * t + c2) * t + c1) * t + x[1]
}

/// PS1 ADPCM filters, in 64ths.
const FILTERS: [(i32, i32); 5] = [(0, 0), (60, 0), (115, -52), (98, -55), (122, -60)];

/// 28 samples of 4-bit `nibbles` with a block's shift and filter `param`; `history` is the last two
/// samples.
pub(crate) fn adpcm(
    nibbles: impl Iterator<Item = u8>,
    param: u8,
    history: &mut [i32; 2],
    out: &mut Vec<i16>,
) {
    let shift = param & 0xf;
    let (k0, k1) = FILTERS[usize::from((param >> 4) & 7).min(4)];
    for nibble in nibbles {
        let s = (i32::from((u16::from(nibble) << 12) as i16) >> shift)
            + ((history[0] * k0 + history[1] * k1 + 32) >> 6);
        let s = s.clamp(i16::MIN.into(), i16::MAX.into());
        *history = [s, history[0]];
        out.push(s as i16);
    }
}

/// A VAG body up to its end block, where the SPU stops the voice or, repeating, goes on from the
/// last loop start's sample.
fn vag_decode(body: &[u8]) -> io::Result<(Vec<i16>, Option<usize>)> {
    let mut history = [0; 2];
    let mut out = Vec::new();
    let mut loop_start = 0;
    for block in body.as_chunks::<BLOCK>().0 {
        if block[1] & BLOCK_LOOP_START != 0 {
            loop_start = out.len();
        }
        adpcm(
            block[2..].iter().flat_map(|b| [b & 0xf, b >> 4]),
            block[0],
            &mut history,
            &mut out,
        );
        if block[1] & BLOCK_END != 0 {
            let looped = (block[1] & BLOCK_REPEAT != 0).then_some(loop_start);
            return Ok((out, looped));
        }
    }
    Err(invalid("VAG without an end block"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edition::Edition;
    use crate::vol::tests::{files, vol};

    #[test]
    fn tones_decode_as_sounds_py() {
        if crate::data::tests::no_data() {
            return;
        }
        let bank = Vab::parse(&vol().read(r"SOUND\STAGE9R.VAB").unwrap()).unwrap();
        // (id, samples, sum, sum of magnitudes) up to the end block.
        let (tones, count) = match vol().edition() {
            Edition::Eu | Edition::Us => (
                [
                    (0x1b, 2744, 34528, 363_964),
                    (0x4c, 2772, 17600, 9_700_828),
                    (0xbe, 11788, -468_023, 40_694_869),
                ],
                114,
            ),
            Edition::Jp | Edition::Jp1 => (
                [
                    (0x1b, 2744, -19216, 603_666),
                    (0x4c, 2576, -42221, 10_445_783),
                    (0xbe, 8708, 10224, 27_109_696),
                ],
                115,
            ),
        };
        for (id, len, sum, magnitude) in tones {
            let tone = bank.tone(id).unwrap();
            let got = (
                tone.len(),
                tone.iter().map(|&s| i64::from(s)).sum::<i64>(),
                tone.iter().map(|&s| i64::from(s).abs()).sum::<i64>(),
            );
            assert_eq!(got, (len, sum, magnitude), "tone {id:#x}");
        }
        assert_eq!(bank.tones.len(), count, "tones");
        assert!(bank.tone(0x0f).is_none(), "an empty slot of program 0");
    }

    #[test]
    fn every_bank_parses() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let banks: Vec<_> = files(&vol)
            .into_iter()
            .filter(|f| f.ends_with(".VAB"))
            .collect();
        let expected = match vol.edition() {
            Edition::Eu | Edition::Us => 26 * vol.edition().languages(),
            Edition::Jp | Edition::Jp1 => 19,
        };
        assert_eq!(banks.len(), expected);
        for path in banks {
            Vab::parse(&vol.read(&path).unwrap()).unwrap_or_else(|e| panic!("{path}: {e}"));
        }
        assert!(stage_bank(&mut vol, 2, 1, true).is_ok());
    }

    fn key_on(samples: &Samples) -> Command {
        Command::KeyOn {
            samples: Some(samples.clone()),
            volume: MAX_VOLUME,
            pan: CENTRE,
            rate: TONE_RATE,
            looped: None,
        }
    }

    #[test]
    fn a_tone_plays_its_length_at_48_khz() {
        let mut mixer = Mixer::default();
        let second: Samples = vec![0x4000; TONE_RATE as usize].into();
        mixer.command(key_on(&second)).unwrap();
        let mut out = vec![0.0; RATE as usize * 2];
        mixer.mix(&mut out).unwrap();
        // The last few frames fade to the silence after it.
        assert!(
            out[..out.len() - 10].iter().all(|&s| s > 0.4),
            "a second of the tone"
        );
        let mut after = [0.0; 2];
        mixer.mix(&mut after).unwrap();
        assert_eq!(after, [0.0; 2]);
        assert!(
            mixer.voices[0].is_none(),
            "the voice is free after its tone"
        );
    }

    /// `key_on2`'s note an octave above `key_on`'s plays the same tone in half the time.
    #[test]
    fn key_on2_plays_an_octave_higher() {
        let mut sound = Sound::default();
        sound.key_on2(0, LOUD);
        let [Command::KeyOn { rate, .. }] = sound.commands[..] else {
            panic!("{:?}", sound.commands);
        };
        assert_eq!(rate, 2 * TONE_RATE);
        let mut mixer = Mixer::default();
        let second: Samples = vec![0x4000; TONE_RATE as usize].into();
        mixer
            .command(Command::KeyOn {
                samples: Some(second),
                volume: MAX_VOLUME,
                pan: CENTRE,
                rate,
                looped: None,
            })
            .unwrap();
        let mut out = vec![0.0; RATE as usize];
        mixer.mix(&mut out).unwrap();
        assert!(out[out.len() - 20] > 0.4, "half a second of the tone");
        let mut after = [0.0; 2];
        mixer.mix(&mut after).unwrap();
        assert_eq!(after, [0.0; 2], "and no more");
    }

    #[test]
    fn the_25th_key_cuts_the_first_voice() {
        let mut mixer = Mixer::default();
        let tones: Vec<Samples> = (0..25).map(|_| vec![1; 100].into()).collect();
        for tone in &tones {
            mixer.command(key_on(tone)).unwrap();
        }
        fn playing(mixer: &Mixer, v: usize) -> &Samples {
            &mixer.voices[v].as_ref().unwrap().samples
        }
        assert!(Arc::ptr_eq(playing(&mixer, 0), &tones[24]));
        assert!(Arc::ptr_eq(playing(&mixer, 1), &tones[1]));
        // A tone the bank lacks takes its voice's turn and leaves it playing.
        mixer
            .command(Command::KeyOn {
                samples: None,
                volume: MAX_VOLUME,
                pan: CENTRE,
                rate: TONE_RATE,
                looped: None,
            })
            .unwrap();
        mixer.command(key_on(&tones[0])).unwrap();
        assert!(Arc::ptr_eq(playing(&mixer, 1), &tones[1]));
        assert!(Arc::ptr_eq(playing(&mixer, 2), &tones[0]));
    }

    #[test]
    fn the_pan_moves_60_units_a_second_by_the_libsnd_law() {
        let mut mixer = Mixer::default();
        let tone: Samples = vec![0x4000; TONE_RATE as usize * 2].into();
        mixer
            .command(Command::KeyOn {
                samples: Some(tone),
                volume: MAX_VOLUME,
                pan: 127,
                rate: TONE_RATE,
                looped: None,
            })
            .unwrap();
        let mut out = vec![0.0; RATE as usize * 2];
        mixer.mix(&mut out).unwrap();
        let pan = mixer.voices[0].as_ref().unwrap().pan;
        assert!((pan - 124.0).abs() < 0.1, "64 + 60, got {pan}");
        let [l, r] = [out[out.len() - 2], out[out.len() - 1]];
        assert!((l / r - 3.0 / 64.0 * (63.0f32 / 64.0).powi(2)).abs() < 1e-3);
    }

    #[test]
    fn mono_plays_an_effect_at_its_louder_side_on_both() {
        let mut mixer = Mixer {
            mono: true,
            ..Mixer::default()
        };
        let tone: Samples = vec![0x4000; TONE_RATE as usize].into();
        mixer
            .command(Command::KeyOn {
                samples: Some(tone),
                volume: MAX_VOLUME,
                pan: 127,
                rate: TONE_RATE,
                looped: None,
            })
            .unwrap();
        let mut out = vec![0.0; RATE as usize];
        mixer.mix(&mut out).unwrap();
        assert!(out.as_chunks::<2>().0.iter().all(|f| f[0] == f[1]));
        assert!(out[out.len() - 1] > 0.4);
    }

    #[test]
    fn a_new_volume_reaches_new_keys_and_the_speech_playing() {
        let mut sound = Sound {
            speech: true,
            ..Sound::default()
        };
        let volume = Volume {
            music: 10,
            effects: 100,
        };
        sound.set_volume(volume);
        sound.set_volume(volume);
        sound.key_on(0x20, LOUD);
        // Speech: 100 + 100 / 5; the key: 0x7F · 100 >> 7.
        assert!(
            matches!(
                sound.commands[..],
                [Command::XaVolume(120), Command::KeyOn { volume: 99, .. }]
            ),
            "{:?}",
            sound.commands
        );
    }

    #[test]
    fn japan_s_speech_is_at_the_music_volume() {
        let mut sound = Sound {
            speech: true,
            ..Sound::default()
        };
        sound.tracks.jp = true;
        sound.set_volume(Volume {
            music: 10,
            effects: 100,
        });
        assert!(matches!(sound.commands[..], [Command::XaVolume(10)]));
    }

    /// A VAG of 3 blocks, the second the loop's start, the last its repeating end: after the 84
    /// samples the voice plays the last 56 again and again.
    #[test]
    fn a_repeating_end_loops_the_tone() {
        let block = |flags: u8, nibble: u8| {
            let mut b = [nibble * 0x11; BLOCK];
            b[..2].copy_from_slice(&[0, flags]);
            b
        };
        let body = [
            block(0, 1),
            block(BLOCK_LOOP_START, 2),
            block(BLOCK_END | BLOCK_REPEAT, 3),
        ]
        .concat();
        let (samples, looped) = vag_decode(&body).unwrap();
        assert_eq!((samples.len(), looped), (84, Some(28)));
        let once = vag_decode(&block(BLOCK_END, 1)).unwrap();
        assert_eq!(once.1, None);
        let mut mixer = Mixer::default();
        mixer
            .command(Command::KeyOn {
                samples: Some(samples.into()),
                volume: MAX_VOLUME,
                pan: CENTRE,
                rate: RATE,
                looped,
            })
            .unwrap();
        let mut out = vec![0.0; 2 * 1000];
        mixer.mix(&mut out).unwrap();
        // Sample 999 is 999 − 28 = 971 = 17 · 56 + 19 into the loop: of the second block (2 ·
        // 4096).
        assert!(mixer.voices[0].is_some(), "still playing");
        assert_eq!(out[2 * 999 + 1], f32::from(0x2000_i16) / 32768.0);
    }

    #[test]
    fn the_xa_plays_to_its_end_under_the_master_volume() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        let path = data.xa(match data.edition() {
            Edition::Eu => "EVENT_J.XA",
            Edition::Us => "EVENTJ.XA",
            Edition::Jp | Edition::Jp1 => "TENCHU3.XA",
        });
        // 2 sectors of channel 4 (16 channels): 2 · 4032 frames at 37.8 kHz.
        let track = xa::Track {
            path,
            channel: 4,
            start: 0,
            end: 31,
        };
        let play = |looping| Command::XaPlay {
            track: track.clone(),
            looping,
            volume: MAX_VOLUME,
            latency: xa::LATENCY_FIELDS,
        };
        let mut mixer = Mixer::default();
        mixer.command(play(false)).unwrap();
        // Silent while the drive seeks: 24 fields.
        let silent = (xa::LATENCY_FIELDS * RATE / FIELD_RATE) as usize;
        let mut out = vec![0.0; 2 * silent];
        mixer.mix(&mut out).unwrap();
        assert!(out.iter().all(|&s| s == 0.0));
        let mut out = vec![0.0; 2 * 10000];
        mixer.mix(&mut out).unwrap();
        assert!(out.iter().any(|&s| s != 0.0));
        mixer.command(Command::Master(0)).unwrap();
        mixer.mix(&mut out).unwrap();
        assert!(out.iter().all(|&s| s == 0.0));
        assert!(
            mixer.xa.is_none(),
            "8064 frames at 37.8 kHz end within 20000 at 48 kHz"
        );
        mixer.command(play(true)).unwrap();
        mixer.command(Command::XaStop).unwrap();
        assert!(mixer.xa.is_none());
    }

    /// `(volume, pan)` of the key [`Sound::se_3d`] gives for a sound at `at` from Rikimaru at the mission's
    /// start.
    fn heard(at: impl Fn(Vec3) -> Option<Vec3>) -> Option<(u8, u8)> {
        let (player, shared) = crate::human::tests::rikimaru();
        let mut sound = Sound {
            listener: (player.pos, 0.0),
            ..Sound::default()
        };
        sound.se_3d(0x20, at(player.pos), &shared.camera);
        match sound.commands[..] {
            [] => None,
            [Command::KeyOn { volume, pan, .. }] => Some((volume, pan)),
            _ => panic!("{:?}", sound.commands),
        }
    }

    #[test]
    fn se_3d_fades_and_pans_by_the_angle() {
        if crate::data::tests::no_data() {
            return;
        }
        let off = |d: Vec3| move |p: Vec3| Some(p + d);
        if crate::data::tests::edition().japan() {
            // (0x7F − 4242 · 128 / 20000) · 0x60 >> 7, in any height; near — panned too; heard to
            // 20000.
            let at = [
                (Vec3::new(-3000.0, 0.0, -3000.0), Some((75, 109))),
                (Vec3::new(-3000.0, -2000.0, -3000.0), Some((75, 109))),
                (Vec3::new(1000.0, 1000.0, 0.0), Some((90, 1))),
                (Vec3::new(0.0, 10000.0, 3000.0), Some((81, 64))),
                (Vec3::new(19900.0, 0.0, 0.0), Some((0, 1))),
                (Vec3::new(20100.0, 0.0, 0.0), None),
            ];
            for (d, want) in at {
                assert_eq!(heard(off(d)), want, "{d}");
            }
            return;
        }
        // 4242 away (`square_root0`): (0x7F − 4242 · 128 / 18000) · 0x60 >> 7; the angle 512 → 0x40
        // + 63 · sin 45°.
        assert_eq!(
            heard(off(Vec3::new(-3000.0, 0.0, -3000.0))),
            Some((72, 109))
        );
        // 2000 up as well: volume × 8000 / 10000.
        assert_eq!(
            heard(off(Vec3::new(-3000.0, -2000.0, -3000.0))),
            Some((57, 109))
        );
        assert_eq!(
            heard(off(Vec3::new(-6000.0, 0.0, 0.0))),
            Some((63, 127)),
            "a quarter turn — the edge"
        );
        assert_eq!(
            heard(off(Vec3::new(-3000.0, 0.0, 3000.0))),
            Some((72, 109)),
            "behind — as in front"
        );
        assert_eq!(heard(off(Vec3::new(3000.0, 0.0, -3000.0))), Some((72, 19)));
        assert_eq!(
            heard(off(Vec3::new(3000.0, 0.0, 3000.0))),
            Some((72, 19)),
            "the other side behind"
        );
        assert_eq!(
            heard(off(Vec3::new(1000.0, 1000.0, 0.0))),
            Some((95, 64)),
            "near"
        );
        assert_eq!(heard(|_| None), Some((95, 64)), "where the player is");
        // `square_root0` rounds down: at 18000 a key at volume 0 still takes a voice.
        assert_eq!(heard(off(Vec3::new(18000.0, 0.0, 0.0))), Some((0, 1)));
        assert_eq!(heard(off(Vec3::new(18100.0, 0.0, 0.0))), None);
        assert_eq!(heard(off(Vec3::new(0.0, 10000.0, 3000.0))), None);
    }
}
