//! The title's show by fields — the rippling background, the ring flying in, the flash, the logo,
//! the red sparkle and the side pictures; a press opens the menu of 3 items, 1666 fields untouched
//! go back to the movies.

use std::io;
use std::mem;

use glam::{IVec2, Mat4, Vec2, Vec3};

use crate::area::square_root0;
use crate::data::Data;
use crate::edition::{Edition, Video};
use crate::effect::Blend;
use crate::hud::{Sprite, rotate};
use crate::human::ai::{rcos, rsin};
use crate::model::local;
use crate::pad::{PAD_CROSS, PAD_DOWN, PAD_OPEN, PAD_START, PAD_UP};
use crate::rand::Rand;
use crate::results::{FULL, Patch, Screen, fade_share};
use crate::save::Save;
use crate::sound::{self, Sound};
use crate::texture::Textures;
use crate::tim::{self, Pixels, Tim};
use crate::tmd::Mesh;
use crate::vol::invalid;

pub mod jp;

const ARC: &str = r"DEMO\open\title.arc";
/// By `Save::language`.
const LANGUAGE_ARCS: [&str; 3] = [
    r"DEMO\open\ttl_e.arc",
    r"DEMO\open\ttl_f.arc",
    r"DEMO\open\ttl_i.arc",
];
const US_LANGUAGE_ARC: &str = r"DEMO\open\ttl_n.arc";
/// `Title::images`: `title.arc` 0..=7, then the language's 0..=3.
const RIPPLE_IMAGE: u8 = 0;
const LOGO_IMAGES: [u8; 3] = [1, 2, 3];
/// The ring's frames, one under the other: 5 of the first, 4 of the second.
const RING_IMAGES: [(u8, i32); 2] = [(4, 5), (5, 4)];
const SPARK_IMAGES: [u8; 2] = [6, 7];
const SIDE_IMAGES: [u8; 2] = [8, 9];
const ITEMS: usize = 3;
/// The [`ITEMS`], one under the other, and their marks.
const MENU_IMAGE: u8 = 10;
const MENU_MARK_IMAGE: u8 = 11;
/// USA's marks under the wheel (`title.arc` 8, 9), after the language's images; the wheel's and its
/// shadows' images are [`MENU_IMAGE`] and [`MENU_MARK_IMAGE`].
const US_MARK_IMAGES: [u8; 2] = [12, 13];
/// The models in `ttl_n.arc`: the wheel, then its shadow.
const US_WHEEL_MODELS: [usize; 2] = [4, 5];
/// The wheel's eye, looking at the origin.
const WHEEL_EYE: Vec3 = Vec3::new(0.0, 0.0, -1000.0);
/// Where the wheel and its three shadows turn.
const WHEEL_AT: [Vec3; 4] = [
    Vec3::new(0.0, 580.0, 3000.0),
    Vec3::new(0.0, 580.0, 3100.0),
    Vec3::new(0.0, 590.0, 3100.0),
    Vec3::new(0.0, 600.0, 3100.0),
];
/// The most the wheel turns in a field.
const WHEEL_STEP: i32 = 200;
/// The colours of the sparkle's palette that turn red, one each [`SPARK_EVERY`] fields.
const SPARK_ORDER: [usize; 14] = [7, 12, 11, 3, 4, 8, 5, 9, 10, 13, 0, 1, 6, 2];
const SPARK_EVERY: i32 = 3;
/// The sparkle's timer stops here, past the last colour.
const SPARK_END: i32 = SPARK_EVERY * SPARK_ORDER.len() as i32 + 1;
/// The colour of the ring's second palette that is opaque until the ring is in place.
const RING_STP: usize = 14;
const STP: u16 = 0x8000;
const MUSIC: usize = 12;
const SE_TITLE: i16 = 0x01;
const SE_START: i16 = 0x02;
/// `[PAL, NTSC]` ([`Video::of`]).
const FADE_STEP: [i16; 2] = [9, 8];
/// [`Title::frame`] at which each part of the show starts.
const RING_AT: [u32; 2] = [100, 120];
const FLASH_AT: [u32; 2] = [208, 250];
const FLASH_OUT_AT: [u32; 2] = [251, 301];
const LOGO_AT: [u32; 2] = [333, 400];
const LOGO2_AT: [u32; 2] = [416, 500];
const SPARK_AT: [u32; 2] = [541, 650];
const SIDE_AT: [u32; 2] = [583, 700];
const TIMEOUT: [u32; 2] = [1666, 2000];
/// The ring's timer from which it is in place.
const RING_IN: i32 = 200;
/// The ring's turn per field flying in, after a press skips the show, and the least it slows to.
const RING_SPEED: [i32; 2] = [60, 50];
const RING_SPEED_SKIP: i32 = 5;
const RING_SPEED_MIN: [i32; 2] = [7, 6];
const RING_PARTS: i32 = 9;
const GRID: usize = 17;

/// What the title ended with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The character, then the stage.
    Start,
    Training,
    /// The options' hub.
    Options,
    /// Untouched: back to the movies.
    Timeout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// The screen is black until the music plays.
    Music,
    FadeIn,
    RingWait,
    Flash,
    FlashOut,
    Logo,
    Logo2,
    Spark,
    Side,
    Idle,
    Menu,
    /// The fade out to what the time running out or the item picked leads to.
    Leave(Pick),
    Done(Pick),
}

/// What a field drew.
#[derive(Default)]
struct Drawn {
    patches: Vec<Patch>,
    sprites: Vec<Sprite>,
    fade: Option<i16>,
    top: Vec<Sprite>,
    /// `sprites[..behind_wheel]` are farther than the wheel.
    behind_wheel: usize,
}

/// USA's menu: the items on a wheel and three shadows after it, each following the one before.
pub struct Wheel {
    /// The wheel, then the shadow all three are.
    pub meshes: [Mesh; 2],
    pub textures: Textures,
    /// The wheel's and its shadows' turns about x.
    turns: [i16; 4],
    /// The items turned, not wrapped round.
    to: i16,
}

impl Wheel {
    fn new(vol: &mut crate::vol::Vol, path: &str, images: &[Tim]) -> io::Result<Self> {
        let data = vol.read(path)?;
        let entries = tim::arc(&data)?;
        let mesh = |i: usize| {
            let entry = entries
                .get(i)
                .ok_or_else(|| invalid(format!("{path}: no model {i}")))?;
            Mesh::parse(entry)
        };
        let meshes = [mesh(US_WHEEL_MODELS[0])?, mesh(US_WHEEL_MODELS[1])?];
        let textures = Textures::new(
            [MENU_IMAGE, MENU_MARK_IMAGE]
                .map(|i| images[usize::from(i)].clone())
                .into(),
            Vec::new(),
        );
        for mesh in &meshes {
            if let Some(i) = textures.missing(mesh) {
                return Err(invalid(format!(
                    "{path}: polygon {i}: no texture loaded there"
                )));
            }
        }
        Ok(Self {
            meshes,
            textures,
            turns: [0; 4],
            to: 0,
        })
    }

    /// Turns the wheel by half of what is left to a third of a turn an item, by [`WHEEL_STEP`] at
    /// most; each shadow by half of what it lags behind the one before, the last first.
    fn turn(&mut self) {
        let d = (-(i32::from(self.to) * crate::ONE / 3) - i32::from(self.turns[0])) as i16;
        let ad = i32::from(d).abs();
        let step = match ad {
            _ if ad > WHEEL_STEP => (i32::from(d) * WHEEL_STEP / ad) as i16,
            1 => d,
            _ => d / 2,
        };
        self.turns[0] = self.turns[0].wrapping_add(step);
        for i in (1..self.turns.len()).rev() {
            let d = self.turns[i - 1].wrapping_sub(self.turns[i]);
            self.turns[i] = self.turns[i].wrapping_add(match i32::from(d).abs() {
                1 => d,
                _ => d / 2,
            });
        }
    }

    /// Part-to-view matrices: of [`Wheel::meshes`] by index.
    fn parts(&self) -> Vec<(usize, Mat4)> {
        let view = crate::view(WHEEL_EYE, Vec3::ZERO);
        (WHEEL_AT.iter().zip(self.turns).enumerate())
            .map(|(i, (&at, turn))| {
                let rot = Vec3::new(crate::angle(turn.into()), 0.0, 0.0);
                (usize::from(i > 0), view * local(at, rot))
            })
            .collect()
    }
}

pub struct Title {
    edition: Edition,
    video: Video,
    /// `Sprite::image` indexes them.
    images: Vec<Tim>,
    state: State,
    /// The fade's level: over 0 — subtracted, under — added.
    level: i16,
    /// The item under the cursor, once the menu is open.
    item: Option<usize>,
    /// Fields since the music started, from 0 again at a press.
    frame: u32,
    /// `None` — not read yet.
    prev: Option<u16>,
    /// The parts' timers: `None` — not shown.
    logo: Option<i32>,
    logo2: Option<i32>,
    side: Option<i32>,
    spark: Option<i32>,
    ring: Option<i32>,
    /// The ring's, in 4096ths of a turn.
    ring_angle: i32,
    ring_speed: i32,
    /// USA's.
    wheel: Option<Wheel>,
    /// The background's nodes and their phases, [column][row].
    grid: [[IVec2; GRID]; GRID],
    phase: [[i16; GRID]; GRID],
    /// The BIOS `rand` of MENU, from MAIN's `srand` in the original.
    rand: Rand,
    repainted: Vec<u8>,
    drawn: Drawn,
    sound: Sound,
}

impl Title {
    /// In `save`'s language.
    pub fn new(data: &Data, save: &Save) -> io::Result<Self> {
        let edition = data.edition();
        let video = edition.video();
        let mut vol = data.vol()?;
        let mut images = Vec::new();
        let language = edition.by_language(save.language, LANGUAGE_ARCS, US_LANGUAGE_ARC);
        let mut title_images = tim::arc_images(&mut vol, ARC, 10)?;
        let marks = title_images.split_off(8);
        images.extend(title_images);
        images.extend(tim::arc_images(&mut vol, language, 4)?);
        let wheel = match edition {
            Edition::Us => {
                images.extend(marks);
                Some(Wheel::new(&mut vol, language, &images)?)
            }
            _ => None,
        };
        // The sparkle starts all clear, the ring's colour opaque.
        palette(&mut images[usize::from(SPARK_IMAGES[1])], ARC)?.fill(0);
        palette(&mut images[usize::from(RING_IMAGES[1].0)], ARC)?[RING_STP] &= !STP;
        let mut sound = sound::menu_sound(data, &mut vol, save)?;
        sound.play_music(MUSIC, false);
        let mut title = Self {
            edition,
            video,
            images,
            state: State::Music,
            level: FULL,
            item: None,
            frame: 0,
            prev: None,
            logo: None,
            logo2: None,
            side: None,
            spark: None,
            ring: None,
            ring_angle: 0,
            ring_speed: video.of(RING_SPEED),
            wheel,
            grid: [[IVec2::ZERO; GRID]; GRID],
            phase: [[0; GRID]; GRID],
            rand: Rand::default(),
            repainted: Vec::new(),
            drawn: Drawn::default(),
            sound,
        };
        title.ripple();
        Ok(title)
    }

    fn field(&mut self, cur: u16) -> Option<Pick> {
        if self.state == State::Music {
            self.sound.xa.field();
            if self.sound.xa.tell().is_some_and(|t| t > 0) {
                self.state = State::FadeIn;
            }
            return None;
        }
        self.frame += 1;
        let mut fade = None;
        match self.state {
            State::FadeIn => {
                self.level -= self.video.of(FADE_STEP);
                if self.level <= 0 {
                    self.state = State::RingWait;
                    self.level = 0;
                }
                fade = Some(self.level);
            }
            State::RingWait if self.frame >= self.video.of(RING_AT) => {
                self.ring = Some(0);
                self.state = State::Flash;
            }
            State::Flash if self.frame >= self.video.of(FLASH_AT) => {
                self.level -= self.video.of(FADE_STEP);
                if self.level < -127 {
                    self.state = State::FlashOut;
                }
                fade = Some(self.level);
            }
            State::FlashOut => {
                if self.frame >= self.video.of(FLASH_OUT_AT) {
                    self.level += 2;
                    if self.level >= 0 {
                        self.state = State::Logo;
                        self.level = 0;
                    }
                }
                fade = Some(self.level);
            }
            State::Logo if self.frame >= self.video.of(LOGO_AT) => {
                self.logo = Some(0);
                self.state = State::Logo2;
            }
            State::Logo2 if self.frame >= self.video.of(LOGO2_AT) => {
                self.logo2 = Some(0);
                self.state = State::Spark;
            }
            State::Spark if self.frame >= self.video.of(SPARK_AT) => {
                self.sound.key_on(SE_TITLE, sound::LOUD);
                self.spark = Some(0);
                self.state = State::Side;
            }
            State::Side if self.frame >= self.video.of(SIDE_AT) => {
                self.side = Some(0);
                self.state = State::Idle;
            }
            State::Leave(pick) => {
                self.level += self.video.of(FADE_STEP);
                if self.level >= FULL {
                    self.state = State::Done(pick);
                }
                fade = Some(self.level);
            }
            State::Idle | State::Menu if self.frame >= self.video.of(TIMEOUT) => {
                self.state = State::Leave(Pick::Timeout);
            }
            _ => {}
        }
        self.draw(fade);
        let prev = self.prev.replace(cur);
        if (prev == Some(0)) && (cur != 0) {
            self.press(cur);
        }
        let State::Done(pick) = self.state else {
            return None;
        };
        self.sound.xa_stop();
        Some(pick)
    }

    /// A new press after the field's drawing.
    fn press(&mut self, pad: u16) {
        match self.state {
            State::Menu => {
                self.frame = 0;
                let item = self.item.unwrap_or(0);
                if (pad == PAD_CROSS) || (pad == PAD_START) {
                    self.sound.key_on(sound::SE_MENU_OK, sound::LOUD);
                    self.state = State::Leave(match item {
                        0 => Pick::Start,
                        1 => Pick::Training,
                        _ => Pick::Options,
                    });
                }
                if pad == PAD_UP {
                    self.sound.key_on(sound::SE_MENU_CURSOR, sound::LOUD);
                    if let Some(wheel) = &mut self.wheel {
                        wheel.to -= 1;
                    }
                    self.item = Some((item + ITEMS - 1) % ITEMS);
                }
                if pad == PAD_DOWN {
                    self.sound.key_on(sound::SE_MENU_CURSOR, sound::LOUD);
                    if let Some(wheel) = &mut self.wheel {
                        wheel.to += 1;
                    }
                    self.item = Some((item + 1) % ITEMS);
                }
            }
            State::Leave(_) | State::Done(_) => {}
            _ if pad & PAD_OPEN != 0 => {
                self.frame = 0;
                self.sound.key_on(SE_START, sound::LOUD);
                self.level = 0;
                self.logo = Some(127);
                self.logo2 = Some(127);
                self.ring = Some(RING_IN - 1);
                self.ring_speed = RING_SPEED_SKIP;
                self.side = match self.edition {
                    Edition::Us => Some(127),
                    _ => None,
                };
                self.state = State::Menu;
                self.spark.get_or_insert(0);
                if let Some(wheel) = &mut self.wheel {
                    wheel.to = 0;
                }
                self.item = Some(0);
            }
            _ => {}
        }
    }

    /// The background, the show and the menu with their timers, back to front by the order table.
    fn draw(&mut self, fade: Option<i16>) {
        if self.frame.is_multiple_of(5) {
            self.ripple();
        }
        let mut drawn = Drawn {
            patches: self.patches(),
            fade,
            ..Drawn::default()
        };
        let grow = |t: &mut i32| *t = (*t + 1).min(FULL.into());
        // Order table 0x4E0: the ring in place.
        let ring = self.ring_sprites();
        if self.ring.is_some_and(|t| t >= RING_IN) {
            drawn.sprites.extend(ring.iter().cloned());
        }
        // 0x4DF: each sorted later is drawn first.
        if let Some(t) = &mut self.logo2 {
            grow(t);
            let shade = [*t as u8; 3];
            drawn.sprites.extend([
                Sprite {
                    scale: Vec2::new(*t as f32 / 128.0, 1.0),
                    color: shade,
                    ..Sprite::new(LOGO_IMAGES[2], IVec2::new(0, 2), Blend::Subtract)
                },
                Sprite {
                    color: shade,
                    ..Sprite::new(LOGO_IMAGES[1], IVec2::new(0, 60), Blend::Subtract)
                },
            ]);
        }
        if let Some(t) = &mut self.logo {
            grow(t);
            let d = 128 - *t;
            drawn.sprites.push(Sprite {
                scale: Vec2::splat(1.0 + d as f32 / 128.0),
                color: [*t as u8; 3],
                ..Sprite::new(LOGO_IMAGES[0], IVec2::new(0, d - 60), Blend::Subtract)
            });
        }
        // 0x4DE.
        if let Some(t) = &mut self.spark {
            if (*t >= SPARK_EVERY) && (*t % SPARK_EVERY == 0) {
                let colour = (self.rand.rand() & 0xf) as u16 | 0x10;
                let image = SPARK_IMAGES[1];
                // Checked by `new`.
                if let Pixels::Indexed { clut, .. } = &mut self.images[usize::from(image)].pixels {
                    clut.colors[SPARK_ORDER[(*t / SPARK_EVERY - 1) as usize]] = colour;
                }
                self.repainted.push(image);
            }
            if *t < SPARK_END {
                *t += 1;
            }
            drawn.sprites.extend([
                Sprite::new(SPARK_IMAGES[0], IVec2::new(-85, 45), Blend::Half),
                Sprite::new(SPARK_IMAGES[1], IVec2::new(-89, 9), Blend::Opaque),
            ]);
        }
        drawn.behind_wheel = drawn.sprites.len();
        // 4 and 3: the marks under the items.
        if let (Some(_), Some(wheel)) = (self.item, &mut self.wheel) {
            wheel.turn();
            for (image, blend) in [
                (US_MARK_IMAGES[0], Blend::Subtract),
                (US_MARK_IMAGES[1], Blend::Add),
            ] {
                for (y, flip) in [(60, -1.0), (28, 1.0)] {
                    drawn.sprites.push(Sprite {
                        scale: Vec2::new(1.0, flip),
                        ..Sprite::new(image, IVec2::new(0, y), blend)
                    });
                }
            }
        } else if let Some(item) = self.item {
            let strip = |image: u8, i: i32, blend| {
                let h = self.images[usize::from(image)].height as i32 / ITEMS as i32;
                let w = self.images[usize::from(image)].width as i32;
                Sprite {
                    v: h * i,
                    h: Some(h),
                    pivot: Some(IVec2::new(w / 2, h / 2)),
                    ..Sprite::new(image, IVec2::new(0, (i - 1) * 18 + 90), blend)
                }
            };
            for i in (0..ITEMS as i32).rev() {
                drawn
                    .sprites
                    .push(strip(MENU_MARK_IMAGE, i, Blend::Subtract));
            }
            for i in (0..ITEMS as i32).rev() {
                let blend = match i as usize == item {
                    true => Blend::Add,
                    false => Blend::Half,
                };
                drawn.sprites.push(strip(MENU_IMAGE, i, blend));
            }
        }
        // 2.
        if let Some(t) = &mut self.side {
            if *t < FULL.into() {
                *t += 1;
            }
            let height = self.images[usize::from(SIDE_IMAGES[1])].height as i32;
            let y = self.video.half_lines() - 12 - (height >> 1);
            for (image, x) in [(SIDE_IMAGES[1], 76), (SIDE_IMAGES[0], -76)] {
                drawn.sprites.push(Sprite {
                    color: [(*t - 1) as u8; 3],
                    ..Sprite::new(image, IVec2::new(x, y), Blend::Add)
                });
            }
        }
        // 0, over the fade at 1: the ring flying in.
        if self.ring.is_some_and(|t| t < RING_IN) {
            drawn.top = ring;
        }
        self.drawn = drawn;
    }

    /// USA's wheel, once the menu is open: part-to-view matrices of [`Wheel::meshes`] by index;
    /// [`Screen::sprites`] up to [`Title::behind_wheel`] are farther.
    pub fn wheel_parts(&self) -> Vec<(usize, Mat4)> {
        match (self.item, &self.wheel) {
            (Some(_), Some(wheel)) => wheel.parts(),
            _ => Vec::new(),
        }
    }

    pub fn wheel(&self) -> Option<&Wheel> {
        self.wheel.as_ref()
    }

    pub fn behind_wheel(&self) -> usize {
        self.drawn.behind_wheel
    }

    /// The ring's 9 parts, back to front, after its timer and turn moved on.
    fn ring_sprites(&mut self) -> Vec<Sprite> {
        let Some(t) = &mut self.ring else {
            return Vec::new();
        };
        self.ring_angle = self.ring_angle.wrapping_add(self.ring_speed);
        if *t < RING_IN {
            *t += 1;
            if *t == RING_IN {
                let image = RING_IMAGES[1].0;
                if let Pixels::Indexed { clut, .. } = &mut self.images[usize::from(image)].pixels {
                    clut.colors[RING_STP] |= STP;
                }
                self.repainted.push(image);
            }
        } else if (self.ring_speed >= self.video.of(RING_SPEED_MIN))
            && self.frame.is_multiple_of(10)
        {
            self.ring_speed -= 1;
        }
        let r = 80 - (RING_IN - *t) * 2;
        let turn = (self.ring_angle.wrapping_mul(360) >> 12) + 90;
        (0..RING_PARTS)
            .rev()
            .map(|i| {
                let (image, frames) = RING_IMAGES[(i % 2) as usize];
                let tim = &self.images[usize::from(image)];
                let h = tim.height as i32 / frames;
                let angle = (self.ring_angle as u16 as i32) + (i << 12) / RING_PARTS;
                let at = IVec2::new((r * rcos(angle)) >> 12, ((r * rsin(angle)) >> 12) - 24);
                Sprite {
                    v: h * (i / 2),
                    h: Some(h),
                    pivot: Some(IVec2::new(tim.width as i32 / 2, h / 2)),
                    rotate: rotate((i * 40).wrapping_add(turn) << 12),
                    ..Sprite::new(image, at, Blend::Add)
                }
            })
            .collect()
    }

    /// The grid of 20 × (the screen's height / 16) pixels, each inner node off by its distance from
    /// the middle times `rcos(phase) / 20`, the phase on by `250 − distance`.
    fn ripple(&mut self) {
        let half = self.video.half_lines();
        for (j, column) in self.grid.iter_mut().enumerate() {
            for (i, node) in column.iter_mut().enumerate() {
                *node = IVec2::new(j as i32 * 20 - 160, i as i32 * (half / 8) - half);
                if (1..GRID - 1).contains(&i) && (1..GRID - 1).contains(&j) {
                    let d = square_root0(node.length_squared());
                    let phase = &mut self.phase[j][i];
                    let c = rcos((*phase).into());
                    *node += IVec2::new((c * node.x / 20) >> 12, (c * node.y / 20) >> 12);
                    *phase = phase.wrapping_add((250 - d) as i16);
                }
            }
        }
    }

    /// The background on the grid's 16 × 16 cells.
    fn patches(&self) -> Vec<Patch> {
        let cell = 1.0 / (GRID - 1) as f32;
        (0..GRID - 1)
            .flat_map(|i| (0..GRID - 1).map(move |j| (i, j)))
            .map(|(i, j)| Patch {
                image: RIPPLE_IMAGE,
                corners: [(j, i), (j + 1, i), (j, i + 1), (j + 1, i + 1)]
                    .map(|(j, i)| self.grid[j][i].as_vec2()),
                uv: [j as f32, i as f32, j as f32 + 1.0, i as f32 + 1.0].map(|c| c * cell),
            })
            .collect()
    }
}

/// The 16 colours of a 4-bit image's palette.
fn palette<'a>(tim: &'a mut Tim, path: &str) -> io::Result<&'a mut [u16]> {
    match &mut tim.pixels {
        Pixels::Indexed { clut, .. } if clut.colors.len() >= 16 => Ok(&mut clut.colors[..16]),
        _ => Err(invalid(format!(
            "{path}: an image without a 16-colour palette"
        ))),
    }
}

impl Screen for Title {
    type Pick = Pick;

    /// A tick with the buttons `cur`: two fields.
    fn frame(&mut self, cur: u16) -> Option<Pick> {
        self.field(cur).or_else(|| self.field(cur))
    }

    fn patches(&self) -> Vec<Patch> {
        self.drawn.patches.clone()
    }

    fn sprites(&self) -> Vec<Sprite> {
        self.drawn.sprites.clone()
    }

    fn fade(&self) -> f32 {
        self.drawn.fade.map_or(0.0, fade_share)
    }

    fn top(&self) -> Vec<Sprite> {
        self.drawn.top.clone()
    }

    fn images(&self) -> &[Tim] {
        &self.images
    }

    fn repainted(&mut self) -> Vec<u8> {
        let mut repainted = mem::take(&mut self.repainted);
        repainted.dedup();
        repainted
    }

    fn sound(&mut self) -> &mut Sound {
        &mut self.sound
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Japan's is `jp::Title`.
    fn title() -> Option<Title> {
        let data = crate::data::tests::data();
        if data.edition().japan() {
            return None;
        }
        let mut t = Title::new(&data, &Save::default()).unwrap();
        let marks = match t.edition {
            Edition::Us => US_MARK_IMAGES.len(),
            _ => 0,
        };
        assert_eq!(t.images.len(), 12 + marks);
        // The music's start: then field 1.
        let mut fields = 0;
        while t.state == State::Music {
            assert_eq!(t.field(0), None);
            fields += 1;
        }
        // The XA stream's seek and first poll.
        assert_eq!(fields, 34);
        Some(t)
    }

    /// Fields of a fade to full from 0.
    fn fade_fields(t: &Title) -> i16 {
        let step = t.video.of(FADE_STEP);
        (FULL + step - 1) / step
    }

    fn images(sprites: &[Sprite]) -> Vec<u8> {
        sprites.iter().map(|s| s.image).collect()
    }

    /// PAL: the fade in by 9 a field, the ring from 100 over the flash from 208 (down to −135, then
    /// up by 2 from 251), the logo from 333, its second part from 416, the sparkle from 541, the
    /// sides from 583, back to the movies at 1666 and 15 fields of the fade out; NTSC: by 8, from
    /// 120, 250 (to −128), 301, 400, 500, 650, 700, 2000, 16.
    #[test]
    fn the_show_goes_by_fields_and_times_out() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut t) = title() else { return };
        let video = t.video;
        let at = |pair: [u32; 2]| video.of(pair);
        let step = video.of(FADE_STEP);
        assert_eq!(t.field(0), None);
        assert_eq!((t.frame, t.fade()), (1, f32::from(FULL - step) / 128.0));
        assert_eq!(t.drawn.patches.len(), 256);
        assert!(t.drawn.sprites.is_empty());
        while t.frame < at(RING_AT) {
            t.field(0);
        }
        assert_eq!((t.state, t.fade()), (State::Flash, 0.0));
        assert_eq!(images(&t.drawn.top), [4, 5, 4, 5, 4, 5, 4, 5, 4]);
        // Its first part, still far off the other side.
        let r = 80 - 199 * 2;
        let speed = video.of(RING_SPEED);
        assert_eq!(
            t.drawn.top[8].at,
            IVec2::new((r * rcos(speed)) >> 12, ((r * rsin(speed)) >> 12) - 24)
        );
        while t.frame < at(FLASH_AT) {
            t.field(0);
        }
        assert_eq!(t.fade(), -f32::from(step) / 128.0);
        while t.state == State::Flash {
            t.field(0);
        }
        let steps = 127 / step + 1;
        assert_eq!(
            (t.frame, t.level),
            (at(FLASH_AT) + steps as u32 - 1, -steps * step)
        );
        while t.frame < at(FLASH_OUT_AT) {
            t.field(0);
        }
        assert_eq!(t.level, -steps * step + 2);
        // The ring in place at its timer's 200: behind the logos, its colour translucent.
        while t.frame < at(RING_AT) + 199 {
            t.field(0);
        }
        assert!(t.drawn.top.is_empty());
        assert_eq!(&images(&t.drawn.sprites)[..9], [4, 5, 4, 5, 4, 5, 4, 5, 4]);
        assert_eq!(t.repainted(), [5]);
        let ring = palette(&mut t.images[5], "").unwrap()[RING_STP];
        assert_ne!(ring & STP, 0);
        while t.frame < at(LOGO_AT) {
            t.field(0);
        }
        assert_eq!((t.state, t.logo), (State::Logo2, Some(1)));
        let logo = t.drawn.sprites.last().unwrap();
        assert_eq!(
            (logo.at.y, logo.scale.x, logo.color[0]),
            (67, 1.0 + 127.0 / 128.0, 1)
        );
        while t.frame < at(SPARK_AT) {
            t.field(0);
        }
        assert!(matches!(
            t.sound.commands.last(),
            Some(sound::Command::KeyOn { .. })
        ));
        // Each 3 fields one more colour turns red.
        for _ in 0..3 * 14 {
            t.field(0);
        }
        let spark = palette(&mut t.images[7], "").unwrap();
        for (i, &colour) in spark.iter().enumerate() {
            assert_eq!(
                (colour & !0xf) == 0x10,
                SPARK_ORDER.contains(&i),
                "colour {i}: {colour:#x}"
            );
        }
        while t.frame < at(SIDE_AT) {
            t.field(0);
        }
        assert_eq!(&images(&t.drawn.sprites)[9..], [3, 2, 1, 6, 7, 9, 8]);
        assert_eq!(t.drawn.sprites[15].color, [0; 3]);
        while t.frame < at(TIMEOUT) - 1 {
            assert_eq!(t.field(0), None);
        }
        assert_eq!(t.state, State::Idle);
        for _ in 0..fade_fields(&t) {
            assert_eq!(t.field(0), None);
        }
        assert_eq!(t.field(0), Some(Pick::Timeout));
        assert!(matches!(
            t.sound.commands.last(),
            Some(sound::Command::XaStop)
        ));
    }

    /// A press in the fade in opens the menu at once; ↓ and ↑ go round, × picks after the fade out
    /// (15 fields PAL, 16 NTSC); a held button is no press.
    #[test]
    fn a_press_opens_the_menu_and_the_cursor_goes_round() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut t) = title() else { return };
        t.field(PAD_CROSS);
        t.field(PAD_CROSS);
        assert_eq!(t.state, State::FadeIn);
        t.field(0);
        t.field(PAD_CROSS);
        assert_eq!((t.state, t.item, t.frame), (State::Menu, Some(0), 0));
        t.field(0);
        assert_eq!(t.fade(), 0.0);
        // The logos in place, the ring too: under the marks and the items, Start's lit (USA's wheel
        // — its own test).
        if t.wheel.is_none() {
            assert_eq!(
                images(&t.drawn.sprites)[9..],
                [3, 2, 1, 6, 7, 11, 11, 11, 10, 10, 10]
            );
            assert_eq!(t.drawn.sprites[17].blend, Blend::Half);
            assert_eq!(t.drawn.sprites[19].blend, Blend::Add);
        }
        let press = |t: &mut Title, pad| {
            t.field(pad);
            t.field(0);
        };
        press(&mut t, PAD_UP);
        assert_eq!(t.item, Some(2));
        press(&mut t, PAD_DOWN);
        press(&mut t, PAD_DOWN);
        assert_eq!(t.item, Some(1));
        // Two buttons at once are no item's.
        press(&mut t, PAD_CROSS | PAD_UP);
        assert_eq!((t.state, t.item), (State::Menu, Some(1)));
        t.field(PAD_CROSS);
        assert_eq!(t.state, State::Leave(Pick::Training));
        for _ in 1..fade_fields(&t) {
            assert_eq!(t.field(0), None);
        }
        assert_eq!(t.field(0), Some(Pick::Training));
    }

    /// USA: the menu is a wheel turning a third of a turn an item, by half of what is left and at
    /// most 200 a field, its shadows after it; the side pictures show at the press. Elsewhere — the
    /// items one under the other.
    #[test]
    fn the_wheel_turns_to_the_item() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut t) = title() else { return };
        t.field(0);
        t.field(PAD_START);
        t.field(0);
        let Some(wheel) = &t.wheel else {
            assert_eq!(t.edition, Edition::Eu);
            assert!(t.wheel_parts().is_empty() && t.side.is_none());
            return;
        };
        assert_eq!(wheel.turns, [0; 4]);
        assert_eq!(t.side, Some(128));
        let behind = t.behind_wheel();
        assert_eq!(images(&t.drawn.sprites[behind..]), [12, 12, 13, 13, 9, 8]);
        assert_eq!(t.wheel_parts().len(), 4);
        t.field(PAD_DOWN);
        t.field(0);
        let turns = |t: &Title| t.wheel.as_ref().unwrap().turns;
        assert_eq!(turns(&t), [-200, -100, 0, 0]);
        for _ in 0..100 {
            t.field(0);
        }
        assert_eq!(turns(&t), [-1365; 4]);
        // ↑ twice: to the last item, the wheel back through the first.
        for pad in [PAD_UP, 0, PAD_UP] {
            t.field(pad);
        }
        for _ in 0..100 {
            t.field(0);
        }
        assert_eq!((t.item, turns(&t)), (Some(2), [1365; 4]));
    }

    /// A press on the field the fade out ends doesn't reopen the menu.
    #[test]
    fn a_press_on_the_last_field_of_the_fade_is_ignored() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut t) = title() else { return };
        t.field(0);
        t.field(PAD_START);
        t.field(0);
        t.field(PAD_CROSS);
        for _ in 1..fade_fields(&t) {
            assert_eq!(t.field(0), None);
        }
        assert_eq!(t.field(PAD_START), Some(Pick::Start));
    }
}
