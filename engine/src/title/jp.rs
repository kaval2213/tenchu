//! Japan's title: a step a field, so two a tick. The game starts at the logos, then `ACQUIRE.STR`,
//! `OPEN03.STR` and the title; the title's untouched end — `OPEN03.STR` again, then the title.
//! Nothing leads to the beta picture.

use std::io;

use glam::{IVec2, Vec2};

use super::{MUSIC, Pick, SE_START, SE_TITLE, palette};
use crate::ONE;
use crate::data::Data;
use crate::edition::Video;
use crate::effect::Blend;
use crate::hud::{Sprite, rotate};
use crate::human::ai::{rcos, rsin};
use crate::options::in_slots;
use crate::pad::{PAD_CIRCLE, PAD_DOWN, PAD_LEFT, PAD_RIGHT, PAD_UP};
use crate::results::{FULL, Screen};
use crate::save::Save;
use crate::sound::{self, LOUD, Sound};
use crate::tim::{self, Tim};

/// At their top lefts.
const LOGOS: [(&str, IVec2); 2] = [
    (r"DEMO\Sme1.tim", IVec2::new(132, 65)),
    (r"DEMO\Sme2.tim", IVec2::new(39, 150)),
];
/// Their grey: from black up to this, 2 a field.
const LOGOS_FULL: u8 = 128;
const LOGOS_STEP: u8 = 2;
/// Fields at full before they go dark.
const LOGOS_HOLD: u8 = 120;
pub(crate) const FIELDS_PER_TICK: usize = 2;

/// The logos from black, held, a press of ○ cutting it short, then into black.
pub struct Logos {
    images: Vec<Tim>,
    level: u8,
    /// Fields at full; `None` — going dark.
    held: Option<u8>,
    prev: u16,
    sound: Sound,
}

impl Logos {
    /// With the buttons `held` at its start: the memory card's check reads the same pad state.
    pub fn new(data: &Data, held: u16) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let images = (LOGOS.iter())
            .map(|(path, _)| vol.parse(path, Tim::parse))
            .collect::<io::Result<_>>()?;
        Ok(Self {
            images,
            level: 0,
            held: Some(0),
            prev: held,
            sound: Sound::default(),
        })
    }

    /// A field; `true` — dark again (`ACQUIRE.STR` next). ○ only at the tick's first: the pad is
    /// read anew each field.
    fn field(&mut self, circle: bool) -> bool {
        match &mut self.held {
            Some(held) => {
                if self.level < LOGOS_FULL {
                    self.level += LOGOS_STEP;
                } else {
                    *held += 1;
                }
                if (*held == LOGOS_HOLD) || circle {
                    self.held = None;
                }
                false
            }
            None if self.level != 0 => {
                self.level -= LOGOS_STEP;
                false
            }
            None => true,
        }
    }
}

impl Screen for Logos {
    type Pick = ();

    fn frame(&mut self, cur: u16) -> Option<()> {
        let circle = cur & !self.prev & PAD_CIRCLE != 0;
        self.prev = cur;
        (0..FIELDS_PER_TICK)
            .any(|field| self.field(circle && (field == 0)))
            .then_some(())
    }

    fn sprites(&self) -> Vec<Sprite> {
        (LOGOS.iter().enumerate())
            .map(|(i, &(_, at))| Sprite {
                pivot: Some(IVec2::ZERO),
                color: [self.level; 3],
                ..Sprite::new(i as u8, Video::Ntsc.from_top_left(at), Blend::Opaque)
            })
            .collect()
    }

    fn images(&self) -> &[Tim] {
        &self.images
    }

    fn sound(&mut self) -> &mut Sound {
        &mut self.sound
    }
}

const ARC: &str = r"DEMO\open02.arc";
/// `Title::images`: `open02.arc`'s, then `dummy2.tim`.
const BACKGROUND: u8 = 0;
/// T, E, N, C, H, U.
const LETTERS: [u8; 6] = [1, 2, 3, 4, 5, 6];
/// The nine signs one under the other, by sign: odd signs in the second.
const SIGNS: [u8; 2] = [8, 7];
/// The blood dripping, by frame.
const DROPS: [u8; 3] = [11, 10, 9];
/// 天誅.
const LOGO: u8 = 12;
const COPYRIGHT: u8 = 13;
/// The items, one under the other.
const ITEMS: u8 = 14;
/// A square of [`FLASH_SIZE`], a pass of the flash.
const SQUARE: u8 = 15;
pub(crate) const SQUARE_PATH: &str = r"DEMO\dummy2.tim";
const FLASH_SIZE: i32 = 64;
/// Passes to full.
pub(crate) const FLASH_FULL: i32 = 12;
/// The title's clip: x, y, w, h.
const CLIP: [i32; 4] = [4, 12, 308, 218];
pub(crate) const SCREEN: IVec2 = IVec2::new(320, 240);
/// The background's rows rippling, the halves' widths and their lefts in it.
const RIPPLE_ROWS: std::ops::Range<i32> = 10..214;
const RIPPLE_WIDTH: i32 = 148;
const RIPPLE_HALVES: [i32; 2] = [12, 160];
/// The ripple's divisor at the start, after the first part, and below which the first part ends.
const RIPPLE_START: i32 = 960;
const RIPPLE_CALM: i32 = 320;
const RIPPLE_END: i32 = 621;
/// The signs' middle, the size of one and how far their ring spreads before it closes again.
const SIGNS_AT: IVec2 = IVec2::new(160, 104);
const SIGN_SIZE: i32 = 32;
const SIGNS_FAR: i32 = 300;
/// The ring's radius from which the flash fades, and its fixed one after (`rsin / 50`).
const SIGNS_FLASH: i32 = 50;
const SIGNS_DIVISOR: i32 = 50;
/// `rsin` units between two signs and degrees between their turns.
const SIGNS_STEP: i32 = 455;
const SIGNS_TURN: i32 = 40;
/// The logo's pivot, its place at full size, its scale at the start and its step.
const LOGO_PIVOT: IVec2 = IVec2::new(256, 120);
const LOGO_AT: IVec2 = IVec2::new(290, 163);
const LOGO_START: IVec2 = IVec2::new(120, 36);
const LOGO_SCALE: i32 = 0x4000;
const LOGO_SCALE_STEP: i32 = 315;
const DROP_AT: IVec2 = IVec2::new(29, 40);
const DROP_SIZE: IVec2 = IVec2::new(32, 53);
const COPYRIGHT_AT: IVec2 = IVec2::new(32, 218);
const COPYRIGHT_SIZE: IVec2 = IVec2::new(256, 13);
/// The letters' pivot, row at rest and where each starts below.
const LETTER_PIVOT: IVec2 = IVec2::new(16, 14);
const LETTER_Y: i32 = 22;
const LETTER_STARTS: [i32; 6] = [286, 478, 334, 574, 430, 670];
/// Each one's rise a field.
const LETTER_SPEEDS: [i32; 6] = [6, 8, 6, 8, 6, 8];
/// From this down by 4 a field; the fall ends below [`FALL_END`] once all are at rest.
const FALL_START: i32 = 100;
const FALL_END: i32 = -279;
/// The items: the top one's top left, the rows apart and the height of each.
const ITEMS_AT: IVec2 = IVec2::new(126, 158);
const ITEM_ROW: i32 = 20;
const ITEM_HEIGHT: i32 = 16;
/// By item: 任務開始, 忍術指南, 各種設定.
const PICKS: [Pick; 3] = [Pick::Start, Pick::Training, Pick::Options];
/// Fields untouched from the letters' rest or the last press.
const TIMEOUT: i32 = 1200;

/// In the order its comparisons need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    /// From black, the ripple growing.
    FadeIn,
    /// The nine signs closing in.
    SignsIn,
    /// Out again, the screen going white.
    SignsOut,
    /// The white fading, the logo starting to come.
    FlashOut,
    /// The logo nearing from close up, the signs turning round behind it.
    Logo,
    Pause,
    Drops,
    Wait,
    Copyright,
    /// The letters placed below.
    Letters,
    /// Up to their row.
    Fall,
    /// ○ opens the menu.
    Idle,
    Menu,
    /// Into black: then the pick.
    Leave,
}

/// The title's show by fields — the ripple, the signs, the flash, the logo, the blood, the letters;
/// ○ skips it, then opens the menu of 3 items; 1200 fields untouched lead to `OPEN03.STR`.
pub struct Title {
    images: Vec<Tim>,
    /// The screen is black until the music plays.
    music: bool,
    step: Step,
    /// The flash's passes.
    flash: i32,
    ripple: i32,
    ripple_divisor: i32,
    /// The signs' place on the ring, `rsin` units.
    angle: i32,
    /// The ring's radius; from [`Step::Logo`] the signs' turn, 4096ths of a degree.
    radius: i32,
    /// The signs' turn, degrees; from [`Step::Pause`] a timer.
    turn: i32,
    /// The ring spreads; from [`Step::Drops`] the drop's frame + 1.
    frame: i32,
    /// The logo's brightening steps every other field from 2 (from 3 to 4 every field: the ring
    /// adds to it); in [`Step::Fall`] the letters not at rest.
    count: i32,
    fall: i32,
    idle: i32,
    menu: bool,
    item: usize,
    /// The logo's x, y, scale (4096 — 1), grey.
    logo_at: IVec2,
    logo_scale: i32,
    logo_level: u8,
    /// Of [`DROPS`].
    drop: usize,
    /// Its sound played.
    drop_se: bool,
    copyright_level: u8,
    /// The letters' rows and turn.
    letters: [i32; 6],
    letters_turn: i32,
    pick: Pick,
    held: u16,
    pressed: u16,
    drawn: Vec<Sprite>,
    sound: Sound,
}

impl Title {
    /// With the buttons `held` at its start.
    pub fn new(data: &Data, save: &Save, held: u16) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let mut images = tim::arc_images(&mut vol, ARC, usize::from(ITEMS) + 1)?;
        images.push(vol.parse(SQUARE_PATH, Tim::parse)?);
        // The signs' palette: colours 1 to 13 blend; the second image's loaded first, under the
        // same.
        let signs = palette(&mut images[usize::from(SIGNS[0])], ARC)?;
        for color in &mut signs[1..14] {
            *color |= 0x8000;
        }
        let signs = signs.to_vec();
        palette(&mut images[usize::from(SIGNS[1])], ARC)?.copy_from_slice(&signs);
        let mut sound = sound::menu_sound(data, &mut vol, save)?;
        sound.play_music(MUSIC, false);
        Ok(Self {
            images,
            music: true,
            step: Step::FadeIn,
            flash: FLASH_FULL,
            ripple: 0,
            ripple_divisor: RIPPLE_START,
            angle: 0,
            radius: 0,
            turn: 0,
            frame: 0,
            count: 0,
            fall: 0,
            idle: 0,
            menu: false,
            item: 0,
            logo_at: LOGO_START,
            logo_scale: LOGO_SCALE,
            logo_level: 0,
            drop: 0,
            drop_se: false,
            copyright_level: 0,
            letters: LETTER_STARTS,
            letters_turn: 0,
            pick: Pick::Timeout,
            held,
            pressed: 0,
            drawn: Vec::new(),
            sound,
        })
    }

    /// A field with the buttons `cur`.
    fn field(&mut self, cur: u16) -> Option<Pick> {
        if self.music {
            self.sound.xa.field();
            self.music = !self.sound.xa.tell().is_some_and(|t| t > 0);
            return None;
        }
        let prev = self.pressed;
        self.pressed = cur & !self.held;
        self.held = cur;
        let pressed = self.pressed;
        // Order-table priority and sprite, in sorting order.
        let mut drawn: Vec<(u8, Sprite)> = Vec::new();
        if self.step < Step::Idle {
            if pressed & PAD_CIRCLE != 0 {
                self.skip();
            }
        } else {
            self.idle += 1;
            if self.idle >= TIMEOUT {
                self.step = Step::Leave;
                self.pick = Pick::Timeout;
            }
        }
        if self.menu {
            for i in 0..PICKS.len() {
                let (pri, nudge) = match i == self.item {
                    true => (1, i32::from(prev & (PAD_UP | PAD_DOWN) != 0)),
                    false => (5, 0),
                };
                let size = IVec2::new(self.images[usize::from(ITEMS)].width as i32, ITEM_HEIGHT);
                let uv = IVec2::new(0, i as i32 * ITEM_HEIGHT);
                let at = ITEMS_AT + IVec2::new(0, i as i32 * ITEM_ROW);
                let item = clipped(ITEMS, uv, size, at - IVec2::X * nudge, Blend::Add);
                put(&mut drawn, pri, item);
                put(
                    &mut drawn,
                    pri,
                    clipped(ITEMS, uv, size, at + 1, Blend::Subtract),
                );
            }
        }
        for row in RIPPLE_ROWS {
            let x = rsin(row * 64 + self.ripple * 32) / self.ripple_divisor;
            for left in RIPPLE_HALVES {
                let (uv, size) = (IVec2::new(left, row), IVec2::new(RIPPLE_WIDTH, 1));
                let half = clipped(BACKGROUND, uv, size, IVec2::new(x + left, row), Blend::Half);
                put(&mut drawn, 4, half);
            }
        }
        self.ripple += 1;
        let background = clipped(BACKGROUND, IVec2::ZERO, SCREEN, IVec2::ZERO, Blend::Opaque);
        put(&mut drawn, 100, background);
        if self.step == Step::FadeIn {
            self.ripple_divisor -= 2;
            let faded = self.flash_out(&mut drawn, Blend::Subtract);
            if (self.ripple_divisor < RIPPLE_END) && faded {
                self.ripple_divisor = RIPPLE_CALM;
                self.angle = -0x600;
                self.radius = 180;
                self.turn = 90;
                self.frame = 0;
                self.flash = 0;
                self.count = 0;
                self.step = Step::SignsIn;
            }
        }
        if (Step::SignsIn..=Step::FlashOut).contains(&self.step) {
            for i in 0..9 {
                let a = -self.angle - i * SIGNS_STEP;
                let at = IVec2::new(rsin(a), rcos(a)) * self.radius / ONE + SIGNS_AT;
                let units = (self.turn + i * SIGNS_TURN + 180) * ONE;
                drawn.push((0, sign(i, at, units)));
            }
            self.count += 2890;
            if self.count > 360 * ONE {
                self.count = 0;
            }
            self.angle += 64;
            self.turn += 16;
            self.radius += if self.frame != 0 { 3 } else { -3 };
            if (self.radius <= 0) || (self.radius >= SIGNS_FAR) {
                self.frame ^= 1;
            }
            if self.radius <= 0 {
                self.step = Step::SignsOut;
                self.radius = 0;
            }
            if (self.step == Step::SignsOut) && (self.radius >= SIGNS_FLASH) {
                self.flash = FLASH_FULL;
                self.count = 0;
                self.step = Step::FlashOut;
            }
        }
        if self.step >= Step::Logo {
            // The original speeds them up in `Step::Logo` past a counter at 240 that nothing
            // writes.
            for i in 0..9 {
                let a = -self.angle - i * SIGNS_STEP;
                let at = IVec2::new(rsin(a), rcos(a)) / SIGNS_DIVISOR + SIGNS_AT;
                drawn.push((6, sign(i, at, self.radius + (i * SIGNS_TURN + 180) * ONE)));
            }
            self.angle += 4;
            self.radius += 0x5a5;
            if self.radius > 360 * ONE {
                self.radius = 0;
                self.angle = 0;
            }
        }
        if self.step == Step::SignsOut {
            self.flash_in(&mut drawn, Blend::Add);
        }
        if (self.step == Step::FlashOut) && self.flash_out(&mut drawn, Blend::Add) {
            self.angle = 0;
            self.radius = 0;
            self.step = Step::Logo;
        }
        if self.step >= Step::Logo {
            let logo = Sprite {
                pivot: Some(LOGO_PIVOT),
                scale: Vec2::splat(self.logo_scale as f32 / ONE as f32),
                color: [self.logo_level; 3],
                ..Sprite::new(
                    LOGO,
                    Video::Ntsc.from_top_left(self.logo_at),
                    Blend::Subtract,
                )
            };
            drawn.push((3, logo));
        }
        if ((self.step == Step::FlashOut) && (self.flash < 5)) || (self.step == Step::Logo) {
            self.logo_scale = (self.logo_scale - LOGO_SCALE_STEP).max(ONE);
            let over = self.logo_scale - ONE;
            self.logo_at = LOGO_AT + IVec2::new(over / 32, over / 48);
            self.count += 1;
            if self.count >= 2 {
                self.count = 0;
                self.logo_level += 2;
            }
            if self.logo_level >= FULL as u8 {
                self.turn = 0;
                self.flash = 0;
                self.step = Step::Pause;
            }
        }
        if self.step == Step::Pause {
            self.turn += 1;
            if self.turn >= 16 {
                self.step = Step::Drops;
                self.frame = 0;
                self.turn = 0;
                self.flash = 0;
            }
        }
        let drop = |drop: usize| {
            let image = DROPS[drop];
            clipped(image, IVec2::ZERO, DROP_SIZE, DROP_AT, Blend::Opaque)
        };
        if self.step == Step::Drops {
            if self.frame != 0 {
                if !self.drop_se {
                    self.sound.key_on(SE_TITLE, LOUD);
                    self.drop_se = true;
                }
                self.drop = (self.frame - 1) as usize;
                put(&mut drawn, 2, drop(self.drop));
            }
            self.turn += 1;
            if self.turn >= 4 {
                self.turn = 0;
                self.frame += 1;
                if self.frame >= 4 {
                    self.step = Step::Wait;
                    self.turn = 0;
                    self.frame = 3;
                }
            }
        }
        if (self.step >= Step::Drops) && (self.frame != 0) {
            put(&mut drawn, 2, drop(self.drop));
        }
        if self.step == Step::Wait {
            self.turn += 1;
            if self.turn >= 30 {
                self.turn = 0;
                self.step = Step::Copyright;
            }
        }
        if self.step == Step::Copyright {
            self.turn += 1;
            if self.turn >= 2 {
                self.turn = 0;
                self.copyright_level += 8;
                if self.copyright_level >= FULL as u8 {
                    self.step = Step::Letters;
                }
            }
        }
        if self.step >= Step::Copyright {
            let copyright = clipped(
                COPYRIGHT,
                IVec2::ZERO,
                COPYRIGHT_SIZE,
                COPYRIGHT_AT,
                Blend::Add,
            );
            let color = [self.copyright_level; 3];
            put(&mut drawn, 1, copyright.map(|s| Sprite { color, ..s }));
        }
        if self.step == Step::Letters {
            self.letters = LETTER_STARTS;
            self.fall = FALL_START;
            self.turn = 0;
            self.step = Step::Fall;
        }
        if self.step == Step::Fall {
            self.count = 0;
            self.fall -= 4;
            for (i, (y, speed)) in self.letters.iter_mut().zip(LETTER_SPEEDS).enumerate() {
                if *y < LETTER_Y {
                    *y += speed;
                    self.count += 1;
                }
                if *y > LETTER_Y {
                    *y -= speed;
                    self.count += 1;
                }
                let i = i as i32;
                let d = *y - 90;
                let at = IVec2::new(d * d / (i * 20 + 150) + i * 31 + 58, *y);
                self.letters_turn += 0x4000;
                drawn.push((1, letter(i as usize, at, self.letters_turn + i * 0x3000)));
            }
            if (self.count == 0) && (self.fall < FALL_END) {
                self.letters_turn = 0;
                self.step = Step::Idle;
                self.idle = 0;
            }
        }
        if self.step >= Step::Idle {
            for i in 0..LETTERS.len() {
                drawn.push((1, letter(i, IVec2::new(i as i32 * 29 + 88, LETTER_Y), 0)));
            }
        }
        if self.step >= Step::Menu {
            if self.step != Step::Leave {
                let n = PICKS.len();
                for (button, step) in [(PAD_UP, n - 1), (PAD_DOWN, 1)] {
                    if pressed & button != 0 {
                        self.idle = 0;
                        self.item = (self.item + step) % n;
                        self.sound.key_on(sound::SE_MENU_CURSOR, LOUD);
                    }
                }
            }
            let arrows = PAD_UP | PAD_RIGHT | PAD_DOWN | PAD_LEFT;
            if (pressed & PAD_CIRCLE != 0) && (prev == 0) && (pressed & arrows == 0) {
                self.idle = 0;
                if self.step != Step::Leave {
                    self.flash = 0;
                    self.step = Step::Leave;
                    self.pick = PICKS[self.item];
                    self.sound.key_on(sound::SE_MENU_OK, LOUD);
                }
            }
        }
        if (self.step == Step::Idle) && (pressed & PAD_CIRCLE != 0) {
            self.step = Step::Menu;
            self.idle = 0;
            self.menu = true;
            self.sound.key_on(SE_START, LOUD);
        }
        let left = (self.step == Step::Leave) && self.flash_in(&mut drawn, Blend::Subtract);
        self.drawn = in_slots(drawn);
        left.then_some(self.pick)
    }

    /// ○ before the letters are at rest: all as at their rest, the menu shown.
    fn skip(&mut self) {
        self.logo_at = LOGO_AT;
        self.logo_level = FULL as u8;
        self.logo_scale = ONE;
        self.copyright_level = FULL as u8;
        self.letters_turn = 0;
        self.frame = 3;
        self.turn = 90;
        self.step = Step::Idle;
        self.ripple_divisor = RIPPLE_CALM;
        self.angle = 0;
        self.radius = 0;
        self.menu = true;
        self.drop = 2;
        self.sound.key_on(SE_START, LOUD);
    }

    /// A pass more; `true` — at [`FLASH_FULL`].
    fn flash_in(&mut self, drawn: &mut Vec<(u8, Sprite)>, blend: Blend) -> bool {
        self.flash += 1;
        flash(drawn, SQUARE, self.flash, blend);
        self.flash >= FLASH_FULL
    }

    /// A pass less; `true` — none left.
    fn flash_out(&mut self, drawn: &mut Vec<(u8, Sprite)>, blend: Blend) -> bool {
        self.flash -= 1;
        flash(drawn, SQUARE, self.flash, blend);
        self.flash <= 0
    }
}

/// The screen covered with the image `square` (`dummy2.tim`), once a pass.
pub(crate) fn flash(drawn: &mut Vec<(u8, Sprite)>, square: u8, passes: i32, blend: Blend) {
    let tiles = (SCREEN + (FLASH_SIZE - 1)) / FLASH_SIZE;
    let square = Sprite {
        pivot: Some(IVec2::ZERO),
        scale: tiles.as_vec2(),
        ..Sprite::new(square, Video::Ntsc.from_top_left(IVec2::ZERO), blend)
    };
    drawn.extend((0..passes).map(|_| (0, square.clone())));
}

pub(crate) fn put(drawn: &mut Vec<(u8, Sprite)>, pri: u8, sprite: Option<Sprite>) {
    drawn.extend(sprite.map(|s| (pri, s)));
}

/// `image`'s `size` from `uv` with its top left at `at`, inside [`CLIP`].
pub(crate) fn clipped(
    image: u8,
    uv: IVec2,
    size: IVec2,
    at: IVec2,
    blend: Blend,
) -> Option<Sprite> {
    let [x, y, w, h] = CLIP;
    let (from, to) = (IVec2::new(x, y), IVec2::new(x + w, y + h));
    let (top_left, bottom_right) = (at.max(from), (at + size).min(to));
    let size = bottom_right - top_left;
    if (size.x <= 0) || (size.y <= 0) {
        return None;
    }
    let uv = uv + top_left - at;
    Some(Sprite {
        u: uv.x,
        v: uv.y,
        w: Some(size.x),
        h: Some(size.y),
        pivot: Some(IVec2::ZERO),
        ..Sprite::new(image, Video::Ntsc.from_top_left(top_left), blend)
    })
}

/// Sign `i` at `at`, turned by `units` (4096ths of a degree); its colours 1–13 add.
fn sign(i: i32, at: IVec2, units: i32) -> Sprite {
    Sprite {
        v: i / 2 * SIGN_SIZE,
        w: Some(SIGN_SIZE),
        h: Some(SIGN_SIZE),
        pivot: Some(IVec2::splat(SIGN_SIZE / 2)),
        rotate: rotate(units),
        ..Sprite::new(
            SIGNS[(i & 1) as usize],
            Video::Ntsc.from_top_left(at),
            Blend::Add,
        )
    }
}

/// Letter `i`'s middle at `at`, turned by `units`.
fn letter(i: usize, at: IVec2, units: i32) -> Sprite {
    Sprite {
        pivot: Some(LETTER_PIVOT),
        rotate: rotate(units),
        ..Sprite::new(LETTERS[i], Video::Ntsc.from_top_left(at), Blend::Opaque)
    }
}

impl Screen for Title {
    type Pick = Pick;

    /// Two fields; the pad is read anew each: a press only in the first.
    fn frame(&mut self, cur: u16) -> Option<Pick> {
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

    fn logos() -> Option<Logos> {
        let data = crate::data::tests::data();
        data.edition()
            .japan()
            .then(|| Logos::new(&data, 0).unwrap())
    }

    /// Ticks until the logos end, with `pad` at each.
    fn ticks(logos: &mut Logos, pad: impl Fn(usize) -> u16) -> usize {
        (1..)
            .find(|&tick| logos.frame(pad(tick)).is_some())
            .unwrap()
    }

    /// 64 fields up, 120 held, 64 down, then the field that finds black: 249 fields.
    #[test]
    fn the_logos_come_and_go_in_249_fields() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut logos) = logos() else { return };
        assert_eq!(logos.images.len(), 2);
        assert_eq!(ticks(&mut logos, |_| 0), 125);
    }

    /// ○ from the start: up a step, back down, black; held, it cuts nothing short again.
    #[test]
    fn circle_cuts_the_logos_short() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut logos) = logos() else { return };
        assert_eq!(ticks(&mut logos, |_| PAD_CIRCLE), 2);
        let Some(mut logos) = self::logos() else {
            return;
        };
        // Pressed at full, after 40 ticks: 64 fields down from there.
        assert_eq!(
            ticks(&mut logos, |tick| if tick == 40 { PAD_CIRCLE } else { 0 }),
            40 + 32
        );
        assert_eq!(logos.level, 0);
    }

    /// ○ held from the memory card's check is no press.
    #[test]
    fn circle_held_from_before_cuts_nothing() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        if !data.edition().japan() {
            return;
        }
        let mut logos = Logos::new(&data, PAD_CIRCLE).unwrap();
        assert_eq!(ticks(&mut logos, |_| PAD_CIRCLE), 125);
    }

    fn title() -> Option<Title> {
        let data = crate::data::tests::data();
        let edition = data.edition();
        edition
            .japan()
            .then(|| Title::new(&data, &Save::new(edition), 0).unwrap())
    }

    /// Past the wait for the music.
    fn started() -> Option<Title> {
        let mut title = title()?;
        while title.music {
            title.field(0);
        }
        Some(title)
    }

    /// Untouched: the steps, the letters at rest, then 1200 fields and the 12 passes into black.
    #[test]
    fn the_show_runs_to_the_letters_then_times_out() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut title) = started() else { return };
        let mut steps = vec![(title.step, 0)];
        for field in 1.. {
            assert_eq!(title.field(0), None);
            if title.step != steps.last().unwrap().0 {
                steps.push((title.step, field));
            }
            if title.step == Step::Idle {
                break;
            }
        }
        // Each step's first in the field the one before ends: the fade in 170 (960 down by 2 below
        // 621), the ring 60 steps of 3 in, 17 out to 50, the flash 12 passes out, the logo from
        // grey 10 by 2 every other field, 16, 4 · 4, 30, the copyright by 8 every other field, the
        // letters 95 (100 down by 4 below −279).
        let expected = [
            (Step::FadeIn, 0),
            (Step::SignsIn, 170),
            (Step::SignsOut, 229),
            (Step::FlashOut, 246),
            (Step::Logo, 257),
            (Step::Pause, 375),
            (Step::Drops, 390),
            (Step::Wait, 405),
            (Step::Copyright, 434),
            (Step::Fall, 465),
            (Step::Idle, 559),
        ];
        assert_eq!(steps, expected);
        assert_eq!(title.letters, [LETTER_Y; 6]);
        assert_eq!((title.logo_scale, title.logo_level), (ONE, FULL as u8));
        assert!(!title.menu);
        for _ in 1..TIMEOUT {
            assert_eq!(title.field(0), None);
        }
        assert_eq!(title.step, Step::Idle);
        assert_eq!(title.field(0), None);
        assert_eq!(title.step, Step::Leave);
        for _ in 2..FLASH_FULL {
            assert_eq!(title.field(0), None);
        }
        assert_eq!(title.field(0), Some(Pick::Timeout));
    }

    /// ○ skips the show and opens the menu at once; ↑ wraps round, ○ right after a press is none,
    /// 忍術指南 — the training.
    #[test]
    fn circle_skips_to_the_menu_and_picks() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut title) = started() else { return };
        title.field(PAD_CIRCLE);
        assert_eq!(title.step, Step::Menu);
        assert!(title.menu);
        assert_eq!((title.logo_at, title.drop), (LOGO_AT, 2));
        title.field(0);
        title.field(PAD_UP);
        assert_eq!(title.item, 2);
        title.field(0);
        title.field(PAD_DOWN);
        title.field(0);
        title.field(PAD_DOWN);
        assert_eq!(title.item, 1);
        title.field(PAD_CIRCLE);
        assert_eq!(title.step, Step::Menu);
        title.field(0);
        assert_eq!(title.field(PAD_CIRCLE), None);
        assert_eq!(title.step, Step::Leave);
        for _ in 2..FLASH_FULL {
            assert_eq!(title.field(0), None);
        }
        assert_eq!(title.field(0), Some(Pick::Training));
    }

    /// The order table: the background farthest, the flash's passes nearest.
    #[test]
    fn the_background_is_behind_and_the_flash_in_front() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut title) = started() else { return };
        title.field(0);
        let first = title.drawn.first().unwrap();
        assert_eq!((first.image, first.blend), (BACKGROUND, Blend::Opaque));
        assert_eq!(title.drawn.last().unwrap().image, SQUARE);
        assert_eq!(
            title.drawn.iter().filter(|s| s.image == SQUARE).count(),
            FLASH_FULL as usize - 1
        );
    }
}
