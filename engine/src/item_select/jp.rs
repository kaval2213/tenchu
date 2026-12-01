//! Japan's item select after its briefing: a grid of 6 × 3 — items 1–9 on the left, 10–18 on the
//! right; ○ takes one, × gives one back, Start held plays the stage. With L1, L2 or R1 held a code
//! gives 99 to take, one more of each item, the items 10–18 opened.

use std::io;

use glam::IVec2;

use super::{FILL_FIELDS, KINDS, LIMIT, LIMIT_99, Pick};
use crate::ONE;
use crate::card::glyphs;
use crate::data::{Data, Module};
use crate::edition::Edition;
use crate::effect::Blend;
use crate::exe;
use crate::hud::{Drawn, Hud, Sprite};
use crate::human::item::{INFINITE, ItemKind, LOCKED};
use crate::options::in_slots;
use crate::pad::{
    PAD_CIRCLE, PAD_CROSS, PAD_DOWN, PAD_L1, PAD_L2, PAD_LEFT, PAD_R1, PAD_RIGHT, PAD_SELECT,
    PAD_SQUARE, PAD_START, PAD_TRIANGLE, PAD_UP, pressed,
};
use crate::results::{Screen, outlined};
use crate::save::{AYAME, Save};
use crate::sound::{self, LOUD, SE_BUZZER, SE_CLACK, SE_CURSOR, SE_ITEM_ADD, Sound};
use crate::tim::{self, JP_IMAGE_NUM, Tim};

const BACKGROUND: &str = r"DEMO\sel_item.tim";
const DIGITS: &str = r"DEMO\number.tim";
/// The HUD's images come first, where its sprites take them.
const BACKGROUND_IMAGE: u8 = JP_IMAGE_NUM as u8;
const DIGITS_IMAGE: u8 = BACKGROUND_IMAGE + 1;
/// The texts of items 1–18, then of the kinds and of the count reached: the kanji font's glyphs.
const TEXT_IMAGES: u8 = DIGITS_IMAGE + 1;
const DIGIT_WIDTH: i32 = 16;
/// The tens of the left to take (the outline's top left); the units 12 right.
const LEFT_AT: IVec2 = IVec2::new(94, -100);
const LEFT_STEP: i32 = 12;
/// The kanji font's window: its top left.
const TEXT_AT: IVec2 = IVec2::new(-152, 56);
/// Items 1 to `GRID` are in the grid; from `RIGHT` on — on its right, at most `RIGHT_MAX`.
const GRID: usize = 18;
const RIGHT: usize = 10;
const RIGHT_MAX: [u8; GRID + 1 - RIGHT] = [3, 3, 3, 3, 3, 3, 3, 3, 1];
const COLUMNS: usize = 6;
const ROWS: usize = 3;
/// The code's presses, with L1, L2 or R1 held.
const CODE: [u16; 10] = [
    PAD_UP,
    PAD_UP,
    PAD_DOWN,
    PAD_DOWN,
    PAD_LEFT,
    PAD_RIGHT,
    PAD_LEFT,
    PAD_RIGHT,
    PAD_SQUARE,
    PAD_TRIANGLE,
];
/// L1's code: more to take, once.
const CODE_LIMIT: i16 = 84;
const ARROW_TURN: i32 = -ONE;
/// After ×, until the arrow shrinks back.
const BACK_TURN: i32 = -4 * ONE;
const ARROW_MAX: i32 = 5 * ONE / 4;
/// ○ makes the arrow this small; it grows back by `ARROW_REGROW` a field, then pulses by
/// `ARROW_PULSE`.
const ARROW_TAKEN: i32 = ONE / 8;
const ARROW_REGROW: i32 = 0xc0;
const ARROW_PULSE: i32 = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pulse {
    Shrink,
    Grow,
    /// After ×, then `Shrink`.
    Back,
}

/// Why ○ took nothing: shown instead of the item's text until the cursor moves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Full {
    Kinds,
    Count,
}

pub(super) struct ItemSelect {
    /// The HUD's, the background, the digits, the texts; `Sprite::image` indexes them.
    images: Vec<Tim>,
    save: Save,
    edition: Edition,
    /// `limit`: how many more may be taken.
    left: i16,
    row: usize,
    col: usize,
    scale: i32,
    turn: i32,
    pulse: Pulse,
    full: Option<Full>,
    /// The key held and the next press.
    code: Option<(u16, usize)>,
    code_done: bool,
    prev: u16,
    /// What the last field drew over the background: its order table's priority, the sprite.
    drawn: Vec<(u8, Sprite)>,
    hud: Hud,
    /// The fields of the fill to black so far and whether to the menu.
    leaving: Option<(u8, bool)>,
    sound: Sound,
}

impl ItemSelect {
    /// After `super::start`: the limits clamped to the grid's.
    pub(super) fn new(data: &Data, save: &Save) -> io::Result<Self> {
        let edition = data.edition();
        let mut vol = data.vol()?;
        let mut images = tim::image_index(&mut vol)?;
        for path in [BACKGROUND, DIGITS] {
            images.push(vol.parse(path, Tim::parse)?);
        }
        let exe = data.exe(Module::Main)?;
        let addrs = exe.addrs();
        let info = exe::table(addrs.item_sel_info, "item_sel_info")?;
        for n in 0..GRID as u32 {
            images.push(glyphs(&exe.cstr(exe.u32(info + 4 * n)?)?));
        }
        for (at, name) in [
            (addrs.item_sel_full_kinds, "item_sel_full_kinds"),
            (addrs.item_sel_full_count, "item_sel_full_count"),
        ] {
            images.push(glyphs(&exe.cstr(exe::table(at, name)?)?));
        }
        let mut sound = Sound::default();
        let file = save.stage.index(edition) + 1;
        sound.bank = sound::stage_bank(&mut vol, save.language, file, save.chara == AYAME)?;
        let mut save = save.clone();
        let items = edition.items();
        let limits = save.limits_mut(edition);
        for &kind in &items[1..RIGHT] {
            if (limits[kind] > LIMIT_99) && (limits[kind] != LOCKED) {
                limits[kind] = LIMIT_99;
            }
        }
        for (&kind, max) in items[RIGHT..=GRID].iter().zip(RIGHT_MAX) {
            if (limits[kind] != LOCKED) && (max < limits[kind]) {
                limits[kind] = max;
            }
        }
        Ok(Self {
            images,
            save,
            edition,
            left: LIMIT,
            row: 0,
            col: 0,
            scale: ONE,
            turn: ARROW_TURN,
            pulse: Pulse::Shrink,
            full: None,
            code: None,
            code_done: false,
            prev: u16::MAX,
            drawn: Vec::new(),
            hud: Hud {
                jp: true,
                ..Hud::default()
            },
            leaving: None,
            sound,
        })
    }

    fn kind(&self, n: usize) -> ItemKind {
        self.edition.items()[n]
    }

    /// The item under the cursor.
    fn picked(&self) -> usize {
        let n = self.col + self.row * 3 + 1;
        if self.col < 3 { n } else { n + 6 }
    }

    /// The code with `pad` held: a key held anew starts it over; the field after the last press it
    /// works.
    fn code(&mut self, pad: u16, trig: u16) {
        let Some(key) = [PAD_L1, PAD_L2, PAD_R1].into_iter().find(|&k| pad & k != 0) else {
            self.code = None;
            return;
        };
        let pos = match self.code {
            Some((held, pos)) if held == key => pos,
            _ => 0,
        };
        let pos = if pos < CODE.len() {
            pos
        } else {
            self.code_works(key);
            0
        };
        self.code = Some((key, pos + usize::from(CODE[pos] & trig != 0)));
    }

    fn code_works(&mut self, key: u16) {
        let edition = self.edition;
        let items = edition.items();
        let limits = self.save.limits_mut(edition);
        match key {
            PAD_L1 if !self.code_done => {
                self.left += CODE_LIMIT;
                self.code_done = true;
            }
            PAD_L2 => {
                for &kind in &items[1..RIGHT] {
                    if limits[kind] < LIMIT_99 {
                        limits[kind] += 1;
                    }
                }
                for (&kind, max) in items[RIGHT..=GRID].iter().zip(RIGHT_MAX) {
                    if limits[kind] != LOCKED {
                        limits[kind] = limits[kind].wrapping_add(1).min(max);
                    }
                }
            }
            PAD_R1 => {
                for &kind in &items[RIGHT..=GRID] {
                    if limits[kind] == LOCKED {
                        limits[kind] = 1;
                    }
                }
            }
            _ => {}
        }
    }

    /// ○ on item `n`: one more within its limit, `left` and the kinds; an infinite one costs `left`
    /// each time.
    fn take(&mut self, n: usize) {
        let kind = self.kind(n);
        let lim = self.save.limits(self.edition)[kind];
        if (lim == 0) || (lim == LOCKED) {
            return;
        }
        if self.left == 0 {
            self.sound.key_on(SE_BUZZER, LOUD);
            self.full = Some(Full::Count);
            return;
        }
        let c = self.save.items[kind];
        let kinds = self.save.items.iter().filter(|&&n| n != 0).count();
        if (c == 0) && (kinds >= KINDS) {
            self.sound.key_on(SE_BUZZER, LOUD);
            self.full = Some(Full::Kinds);
            return;
        }
        if lim == INFINITE {
            self.save.items[kind] = INFINITE;
        } else {
            self.save.items[kind] = c + 1;
            self.save.limits_mut(self.edition)[kind] -= 1;
        }
        self.left -= 1;
        self.sound.key_on(SE_ITEM_ADD, LOUD);
    }

    /// × on item `n`: one back to its limit; an infinite one — all.
    fn give_back(&mut self, n: usize) {
        let kind = self.kind(n);
        let c = self.save.items[kind];
        if c == 0 {
            return;
        }
        let edition = self.edition;
        if c == INFINITE {
            self.save.items[kind] = 0;
            self.save.limits_mut(edition)[kind] = INFINITE;
        } else {
            self.save.items[kind] = c - 1;
            let limit = &mut self.save.limits_mut(edition)[kind];
            *limit = limit.wrapping_add(1);
        }
        self.left += 1;
        self.sound.key_on(SE_CLACK, LOUD);
    }

    /// Start: the manebue lasts, the items left of `RIGHT` with nothing left are locked.
    fn finish(&mut self) {
        let items = &mut self.save.items;
        if items[ItemKind::Manebue] != 0 {
            items[ItemKind::Manebue] = INFINITE;
        }
        let edition = self.edition;
        let limits = self.save.limits_mut(edition);
        for &kind in &edition.items()[..RIGHT] {
            if limits[kind] == 0 {
                limits[kind] = LOCKED;
            }
        }
    }

    /// An iteration of `ItemSelect`'s loop, a field, with the buttons `pad`.
    fn field(&mut self, pad: u16) -> Option<Pick> {
        if let Some((fields, menu)) = &mut self.leaving {
            *fields += 1;
            return (*fields == FILL_FIELDS).then(|| Pick {
                save: std::mem::take(&mut self.save),
                menu: *menu,
            });
        }
        let trig = pressed(pad, &mut self.prev);
        self.code(pad, trig);
        if pad & (PAD_START | PAD_SELECT) == PAD_START | PAD_SELECT {
            self.save.quit_to_menu(self.edition);
            self.leaving = Some((0, true));
            return None;
        }
        if trig & PAD_UP != 0 {
            self.row = (self.row + ROWS - 1) % ROWS;
        }
        if trig & PAD_DOWN != 0 {
            self.row = (self.row + 1) % ROWS;
        }
        if trig & PAD_LEFT != 0 {
            self.col = (self.col + COLUMNS - 1) % COLUMNS;
        }
        if trig & PAD_RIGHT != 0 {
            self.col = (self.col + 1) % COLUMNS;
        }
        if trig & (PAD_UP | PAD_DOWN | PAD_LEFT | PAD_RIGHT) != 0 {
            self.full = None;
            self.sound.key_on(SE_CURSOR, LOUD);
        }
        if trig & PAD_CIRCLE != 0 {
            self.pulse = Pulse::Grow;
            self.scale = ARROW_TAKEN;
            self.take(self.picked());
        } else if trig & PAD_CROSS != 0 {
            self.pulse = Pulse::Back;
            self.scale = ARROW_MAX;
            self.turn = BACK_TURN;
            self.give_back(self.picked());
        }
        if self.scale < ONE {
            self.scale += ARROW_REGROW;
        }
        self.draw();
        match self.pulse {
            Pulse::Grow => {
                self.scale += ARROW_PULSE;
                self.turn = ARROW_TURN;
                if self.scale > ARROW_MAX {
                    self.pulse = Pulse::Shrink;
                }
            }
            Pulse::Shrink => {
                self.scale -= ARROW_PULSE;
                self.turn = ARROW_TURN;
                if self.scale < ONE {
                    self.pulse = Pulse::Grow;
                }
            }
            Pulse::Back => {
                self.scale -= ARROW_PULSE;
                if self.scale < ONE {
                    self.pulse = Pulse::Shrink;
                    self.turn = ARROW_TURN;
                }
            }
        }
        if pad & PAD_START != 0 {
            self.finish();
            self.leaving = Some((0, false));
        }
        None
    }

    /// The field's sprites into `drawn`, by the original's sort priorities.
    fn draw(&mut self) {
        let edition = self.edition;
        let (col, row) = (self.col as i32, self.row as i32);
        let x = if self.col < 3 {
            col * 34 - 91
        } else {
            col * 34 - 77
        };
        self.hud.clear_drawn();
        self.hud
            .arrow(IVec2::new(x, row * 40 - 57), self.scale, self.turn);
        let n = self.picked();
        let text = match self.full {
            Some(Full::Kinds) => Some(GRID),
            Some(Full::Count) => Some(GRID + 1),
            None => (self.save.limits(edition)[self.kind(n)] != LOCKED).then_some(n - 1),
        };
        for k in 0..ROWS as i32 {
            for i in 0..3 {
                for (first, x) in [(1, i * 34 - 90), (RIGHT, i * 34 + 26)] {
                    let kind = self.kind((k * 3 + i) as usize + first);
                    let limit = self.save.limits(edition)[kind];
                    if limit != LOCKED {
                        if limit != INFINITE {
                            self.hud
                                .number(IVec2::new(x + 26, k * 40 - 50), limit.into());
                        }
                        self.hud
                            .item(kind, IVec2::new(x, k * 40 - 58), ONE, edition);
                    }
                }
            }
        }
        let mut x = 140;
        for &kind in &edition.items()[..=GRID] {
            let n = self.save.items[kind];
            if n != 0 {
                if n != INFINITE {
                    self.hud.number(IVec2::new(x + 26, 106), n.into());
                }
                self.hud.item(kind, IVec2::new(x, 98), ONE, edition);
                x -= 29;
            }
        }
        self.drawn = (self.hud.sorted.iter())
            .filter_map(|(behind, d)| match d {
                Drawn::Sprite(s) => Some((u8::from(*behind), s.clone())),
                Drawn::Fill { .. } => None,
            })
            .collect();
        let left = i32::from(self.left);
        if left / 10 > 0 {
            self.outlined(left / 10, LEFT_AT);
        }
        self.outlined(left % 10, LEFT_AT + IVec2::X * LEFT_STEP);
        if let Some(text) = text {
            let text = Sprite {
                pivot: Some(IVec2::ZERO),
                ..Sprite::new(TEXT_IMAGES + text as u8, TEXT_AT, Blend::Opaque)
            };
            self.drawn.push((0, text));
        }
    }

    /// `digit` outlined with its top left at `at`.
    fn outlined(&mut self, digit: i32, at: IVec2) {
        self.drawn.extend(outlined(Sprite {
            u: digit * DIGIT_WIDTH,
            w: Some(DIGIT_WIDTH),
            pivot: Some(IVec2::ZERO),
            ..Sprite::new(DIGITS_IMAGE, at, Blend::Add)
        }));
    }
}

impl Screen for ItemSelect {
    type Pick = Pick;

    /// A tick: two fields.
    fn frame(&mut self, cur: u16) -> Option<Pick> {
        self.field(cur).or_else(|| self.field(cur))
    }

    fn sprites(&self) -> Vec<Sprite> {
        let mut sprites = vec![Sprite::new(BACKGROUND_IMAGE, IVec2::ZERO, Blend::Opaque)];
        sprites.extend(in_slots(self.drawn.clone()));
        sprites
    }

    fn fade(&self) -> f32 {
        self.leaving
            .map_or(0.0, |(fields, _)| super::fill_share(fields))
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
    use crate::save::RIKIMARU;
    use crate::stage::Stage;

    /// After a field with nothing held: what was held at the start is no press.
    fn select(edit: impl FnOnce(&mut Save)) -> Option<ItemSelect> {
        let data = crate::data::tests::data();
        let edition = data.edition();
        let mut save = Save::new(edition);
        save.stage = Stage::Akindo;
        edit(&mut save);
        let japan = edition.japan() && super::super::start(&mut save, edition);
        japan.then(|| {
            let mut s = ItemSelect::new(&data, &save).unwrap();
            s.field(0);
            s
        })
    }

    /// A press and its release.
    fn press(s: &mut ItemSelect, pad: u16) {
        assert!(s.field(pad).is_none());
        assert!(s.field(pad & (PAD_L1 | PAD_L2 | PAD_R1)).is_none());
    }

    fn to(s: &mut ItemSelect, kind: ItemKind) {
        let n = kind.no(s.edition);
        let (n, right) = if n < RIGHT {
            (n - 1, 0)
        } else {
            (n - RIGHT, 3)
        };
        (s.row, s.col) = (n / 3, n % 3 + right);
        assert_eq!(s.picked(), kind.no(s.edition));
    }

    fn text(s: &ItemSelect) -> Option<u8> {
        (s.drawn.iter())
            .find(|(_, s)| s.image >= TEXT_IMAGES)
            .map(|(_, s)| s.image - TEXT_IMAGES)
    }

    /// The limits are clamped to the grid's and shared by both characters; ○ takes one within its
    /// limit, × gives it back; the text — of the item under the cursor, the reason of the buzzer.
    #[test]
    fn the_limits_are_clamped_and_shared() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut s) = select(|save| {
            save.chara = AYAME;
            let limits = &mut save.item_limits[RIKIMARU];
            limits[ItemKind::Shuriken] = 120;
            limits[ItemKind::Happou] = 5;
            limits[ItemKind::Manebue] = 2;
        }) else {
            return;
        };
        let limits = *s.save.limits(s.edition);
        assert_eq!(
            [ItemKind::Shuriken, ItemKind::Happou, ItemKind::Manebue].map(|k| limits[k]),
            [99, 3, 1]
        );
        assert_eq!(text(&s), Some(0), "the shuriken's");
        press(&mut s, PAD_CIRCLE);
        press(&mut s, PAD_CIRCLE);
        assert_eq!(s.save.items[ItemKind::Shuriken], 2);
        assert_eq!(s.save.item_limits[RIKIMARU][ItemKind::Shuriken], 97);
        assert_eq!(s.left, LIMIT - 2);
        press(&mut s, PAD_CROSS);
        assert_eq!((s.save.items[ItemKind::Shuriken], s.left), (1, LIMIT - 1));
        to(&mut s, ItemKind::Jirai);
        press(&mut s, PAD_CIRCLE);
        assert_eq!(s.save.items[ItemKind::Jirai], 0, "locked");
        assert_eq!(text(&s), None);
    }

    /// 5 kinds with the hook, 15 at most: the buzzer with its text until the cursor moves.
    #[test]
    fn five_kinds_and_fifteen_items_hold() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut s) = select(|save| {
            let limits = &mut save.item_limits[RIKIMARU];
            limits[ItemKind::Kusuri] = 20;
            limits[ItemKind::Jirai] = 1;
        }) else {
            return;
        };
        for kind in [
            ItemKind::Kusuri,
            ItemKind::Makibisi,
            ItemKind::Fire,
            ItemKind::Smoke,
        ] {
            to(&mut s, kind);
            press(&mut s, PAD_CIRCLE);
        }
        to(&mut s, ItemKind::Jirai);
        press(&mut s, PAD_CIRCLE);
        assert_eq!(s.save.items[ItemKind::Jirai], 0);
        assert_eq!((s.full, text(&s)), (Some(Full::Kinds), Some(GRID as u8)));
        to(&mut s, ItemKind::Makibisi);
        for _ in 0..LIMIT {
            press(&mut s, PAD_CIRCLE);
        }
        assert_eq!(s.save.items[ItemKind::Makibisi], 6, "its limit");
        assert_eq!(s.full, Some(Full::Kinds), "until the cursor moves");
        press(&mut s, PAD_RIGHT);
        assert_eq!((s.full, s.picked()), (None, ItemKind::Kusuri.no(s.edition)));
        for _ in 0..LIMIT {
            press(&mut s, PAD_CIRCLE);
        }
        assert_eq!(s.left, 0);
        assert_eq!(
            (s.full, text(&s)),
            (Some(Full::Count), Some(GRID as u8 + 1))
        );
    }

    /// With L1 held the ten presses give 84 more to take in the field after the last, once; R1's
    /// open 10–18.
    #[test]
    fn the_codes_work_with_their_key_held() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut s) = select(|_| {}) else { return };
        for key in [PAD_L1, PAD_L1, PAD_R1] {
            s.field(key);
            for press in CODE {
                s.field(key | press);
                s.field(key);
            }
            s.field(key);
        }
        assert_eq!(s.left, LIMIT + CODE_LIMIT);
        let limits = *s.save.limits(s.edition);
        assert!(
            s.edition.items()[RIGHT..=GRID]
                .iter()
                .all(|&k| limits[k] == 1)
        );
        s.field(0);
        assert_eq!(s.code, None);
    }

    /// Start held fades out in 32 fields; the manebue lasts, the left items used up lock.
    #[test]
    fn start_fades_out_and_locks_the_used_up() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut s) = select(|save| {
            let limits = &mut save.item_limits[RIKIMARU];
            limits[ItemKind::Fire] = 1;
            limits[ItemKind::Manebue] = 1;
        }) else {
            return;
        };
        for kind in [ItemKind::Fire, ItemKind::Manebue] {
            to(&mut s, kind);
            press(&mut s, PAD_CIRCLE);
        }
        assert!(s.frame(PAD_START).is_none());
        let mut ticks = 1;
        let pick = loop {
            if let Some(pick) = s.frame(PAD_START) {
                break pick;
            }
            ticks += 1;
        };
        assert_eq!(ticks, 16, "32 fields of ScreenFill");
        assert!(!pick.menu);
        assert_eq!(pick.save.items[ItemKind::Manebue], INFINITE);
        let limits = pick.save.item_limits[RIKIMARU];
        assert_eq!(
            (limits[ItemKind::Fire], limits[ItemKind::Manebue]),
            (LOCKED, 0)
        );
    }

    /// Start with Select: the limits of the stage's start.
    #[test]
    fn the_quit_gives_the_limits_back() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut s) = select(|_| {}) else { return };
        press(&mut s, PAD_CIRCLE);
        let backup = s.save.items_backup;
        assert_ne!(*s.save.limits(s.edition), backup);
        let pick = loop {
            if let Some(pick) = s.frame(PAD_START | PAD_SELECT) {
                break pick;
            }
        };
        assert!(pick.menu);
        assert_eq!(pick.save.item_limits[RIKIMARU], backup);
    }
}
