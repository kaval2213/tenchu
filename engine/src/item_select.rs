//! After the briefing, the items to take within the limits — the cursor over the cells, × takes
//! one, △ gives it back, Start plays the stage; codes raise the limits.

use std::io;

use glam::IVec2;

use crate::ONE;
use crate::data::Data;
use crate::edition::Edition;
use crate::effect::Blend;
use crate::hud::{Hud, Sprite};
use crate::human::item::{INFINITE, ItemKind, LOCKED};
use crate::menu::SE_NAMES;
use crate::pad::{
    PAD_CROSS, PAD_DOWN, PAD_LEFT, PAD_RIGHT, PAD_START, PAD_TRIANGLE, PAD_UP, pressed,
};
use crate::pause::{self, Cheat};
use crate::results::{self, Screen};
use crate::save::{AYAME, ITEMS, RIKIMARU, Save};
use crate::sound::{self, SE_BUZZER, SE_CLACK, SE_CURSOR, SE_ITEM_ADD, Sound};
use crate::stage::Stage;
use crate::tim::{self, Tim};

mod jp;

/// By `Save::language`.
const BACKGROUNDS: [&str; 3] = [
    r"DEMO\itemsele.tim",
    r"DEMO\itemself.tim",
    r"DEMO\itemseli.tim",
];
const US_BACKGROUND: &str = r"DEMO\sel_item.tim";
const DIGITS: &str = r"DEMO\number.tim";
const HINTS: [&str; 3] = [
    r"DEMO\ItemHelp.arc",
    r"DEMO\ItemHelF.arc",
    r"DEMO\ItemHelI.arc",
];
/// The HUD's images come first, where its sprites take them.
const BACKGROUND_IMAGE: u8 = crate::IMAGE_NUM as u8;
const DIGITS_IMAGE: u8 = BACKGROUND_IMAGE + 1;
/// Plus `Hint::image`.
const HINT_IMAGES: u8 = DIGITS_IMAGE + 1;
const HINT_NUM: usize = 21;
const HINT_LIMIT: u8 = 19;
const HINT_KINDS: u8 = 20;
/// The hint under the cells.
#[derive(Clone, Copy)]
enum Hint {
    /// Of the item under the cursor.
    Item(ItemKind),
    /// `limit` reached.
    Limit,
    /// `KINDS` reached.
    Kinds,
}

impl Hint {
    /// Among the hints of `edition`.
    fn image(self, edition: Edition) -> u8 {
        match self {
            Self::Item(item) => item.no(edition) as u8 - 1,
            Self::Limit => HINT_LIMIT,
            Self::Kinds => HINT_KINDS,
        }
    }
}

const HINT_AT: IVec2 = IVec2::new(-146, 43);
/// The taken items' x step leftwards, `[PAL, NTSC]` ([`Video::of`]).
const TAKEN_STEP: [i32; 2] = [25, 29];
const ARROW_TURN: i32 = -3 * ONE;
/// The fill to black: 8 of 255 subtracted a field.
pub const FILL_FIELDS: u8 = 32;
const FILL_STEP: f32 = 8.0 / 255.0;

/// How much the fill to black has subtracted after `fields`, 1.0 — black.
pub fn fill_share(fields: u8) -> f32 {
    (f32::from(fields) * FILL_STEP).min(1.0)
}
/// Kinds taken at most, the hook among them.
const KINDS: usize = 5;
/// Of all items taken, at most; `LIMIT_99` after the code.
const LIMIT: i16 = 15;
/// And of each item's limit after the results (`Save::after_results`).
pub(crate) const LIMIT_99: u8 = 99;
/// Of [`CELLS`].
struct Cell {
    at: IVec2,
    item: ItemKind,
    /// How many of `item` the limit holds at most.
    max: u8,
}

const fn cell(x: i32, y: i32, item: ItemKind, max: u8) -> Cell {
    Cell {
        at: IVec2::new(x, y),
        item,
        max,
    }
}

const CELLS: [Cell; 19] = [
    cell(-51, -10, ItemKind::Shuriken, 99),
    cell(-20, -10, ItemKind::Kusuri, 99),
    cell(11, -10, ItemKind::Makibisi, 99),
    cell(42, -10, ItemKind::Fire, 99),
    cell(-51, 25, ItemKind::Smoke, 99),
    cell(-20, 25, ItemKind::Jirai, 99),
    cell(11, 25, ItemKind::Dokudango, 99),
    cell(42, 25, ItemKind::Gosikimai, 99),
    cell(92, -79, ItemKind::Shinsoku, 3),
    cell(92, -49, ItemKind::Goshinfuda, 3),
    cell(92, -19, ItemKind::Costume, 1),
    cell(92, 11, ItemKind::Kawarimi, 3),
    cell(92, 41, ItemKind::Ninken, 3),
    cell(120, -94, ItemKind::Happou, 3),
    cell(120, -64, ItemKind::Kaengeki, 3),
    cell(120, -34, ItemKind::Nemurigusuri, 3),
    cell(120, -4, ItemKind::Rikimarukochan, 3),
    cell(120, 26, ItemKind::Hensin, 3),
    cell(120, 56, ItemKind::Manebue, 1),
];

/// What `ItemSelect` ends with.
#[derive(Debug)]
pub struct Pick {
    /// With the items taken and the limits left, or, for the `menu`, the limits of the stage's
    /// start.
    pub save: Save,
    /// The code of `Save::quit_to_menu`.
    pub menu: bool,
}

pub struct ItemSelect {
    /// The HUD's, the background, the digits, the hints; `Sprite::image` indexes them.
    images: Vec<Tim>,
    save: Save,
    limit: i16,
    used: i16,
    /// The cell under the cursor.
    sel: usize,
    help: Option<Hint>,
    prev: u16,
    /// What the last field drew over the background.
    hud: Hud,
    /// The fields of the fill to black so far and whether to the menu.
    leaving: Option<(u8, bool)>,
    edition: Edition,
    sound: Sound,
}

/// `ItemSelect` of `data`'s edition for `save`'s stage, character and language: its start — the
/// limits backed up, nothing but the hook — goes to `save`; the training's has no screen but five
/// shuriken.
pub fn new(data: &Data, save: &mut Save) -> io::Result<Option<Box<dyn Screen<Pick = Pick>>>> {
    if !start(save, data.edition()) {
        return Ok(None);
    }
    Ok(Some(match data.edition().japan() {
        true => Box::new(jp::ItemSelect::new(data, save)?),
        false => Box::new(ItemSelect::new(data, save)?),
    }))
}

/// The start of `new`; `false` — the training's, with no screen.
fn start(save: &mut Save, edition: Edition) -> bool {
    save.backup_item_limits(edition);
    save.items = [0; ITEMS];
    save.items[ItemKind::Kaginawa] = INFINITE;
    if save.stage == Stage::Tanren {
        save.items[ItemKind::Shuriken] = 5;
        return false;
    }
    true
}

impl ItemSelect {
    /// EU's and USA's after `start`.
    fn new(data: &Data, save: &Save) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let mut images = tim::image_index(&mut vol)?;
        let background = data
            .edition()
            .by_language(save.language, BACKGROUNDS, US_BACKGROUND);
        for path in [background, DIGITS] {
            images.push(vol.parse(path, Tim::parse)?);
        }
        images.extend(tim::arc_images(&mut vol, HINTS[save.language], HINT_NUM)?);
        let mut sound = Sound::default();
        let file = save.stage.index(data.edition()) + 1;
        sound.bank = sound::stage_bank(&mut vol, save.language, file, save.chara == AYAME)?;
        let mut screen = Self {
            images,
            save: save.clone(),
            limit: LIMIT,
            used: 0,
            sel: 0,
            help: None,
            prev: u16::MAX,
            hud: Hud::default(),
            leaving: None,
            edition: data.edition(),
            sound,
        };
        screen.clamp();
        Ok(screen)
    }

    /// The kinds taken, the hook among them.
    fn kinds(&self) -> usize {
        self.save.items.iter().filter(|&&n| n != 0).count()
    }

    fn limits(&mut self) -> &mut [u8; ITEMS] {
        &mut self.save.item_limits[self.save.chara]
    }

    /// To the cells' greatest.
    fn clamp(&mut self) {
        let limits = self.limits();
        for Cell { item, max, .. } in CELLS {
            if (limits[item] != LOCKED) && (max < limits[item]) {
                limits[item] = max;
            }
        }
    }

    /// The code completed by a press with `pad` held; `true` — the quit.
    fn cheat(&mut self, pad: u16) -> bool {
        match pause::cheat(self.edition, pad, &mut self.save.cheat_history) {
            Some(Cheat::Limit99) => self.limit = LIMIT_99.into(),
            Some(Cheat::ItemsAdd) => {
                let edition = self.edition;
                let limits = self.limits();
                for &kind in &edition.items()[ItemKind::Shuriken.no(edition)..ITEMS] {
                    let n = &mut limits[kind];
                    match *n {
                        LOCKED if kind.basic(edition) => *n = 1,
                        LOCKED => {}
                        _ => *n = n.wrapping_add(1),
                    }
                }
                self.clamp();
            }
            Some(Cheat::ItemsSecret) => {
                let edition = self.edition;
                let limits = self.limits();
                for &kind in &edition.items()[ItemKind::Nemurigusuri.no(edition)..ITEMS] {
                    let n = &mut limits[kind];
                    if *n == LOCKED {
                        *n = 1;
                    }
                }
            }
            Some(Cheat::Costume) if self.save.chara != RIKIMARU => {
                let worn = self.save.items[ItemKind::Costume];
                if ((worn != 0) || (self.limits()[ItemKind::Costume] == 1))
                    && (self.kinds() <= KINDS)
                {
                    if worn == 0 {
                        self.used += 1;
                    }
                    self.save.items[ItemKind::Costume] = INFINITE;
                    self.limits()[ItemKind::Costume] = 0;
                    // An empty tone of the stage's bank: silent.
                    self.sound.key_on(SE_NAMES[AYAME], sound::LOUD);
                }
            }
            Some(Cheat::Quit) => return true,
            Some(Cheat::Costume | Cheat::Heal) | None => {}
        }
        false
    }

    /// × on the cell under the cursor: one more of its item, within its limit, `limit` and the
    /// kinds.
    fn take(&mut self) {
        let j = CELLS[self.sel].item;
        let n = self.limits()[j];
        if (n == 0) || (n == LOCKED) {
            return;
        }
        if self.used >= self.limit {
            self.sound.key_on(SE_BUZZER, sound::LOUD);
            self.help = Some(Hint::Limit);
            return;
        }
        if (self.save.items[j] == 0) && (self.kinds() >= KINDS) {
            self.sound.key_on(SE_BUZZER, sound::LOUD);
            self.help = Some(Hint::Kinds);
            return;
        }
        if (j != ItemKind::Costume) || (self.save.items[ItemKind::Costume] == 0) {
            self.save.items[j] += 1;
            self.used += 1;
            self.limits()[j] -= 1;
        }
        self.sound.key_on(SE_ITEM_ADD, sound::LOUD);
    }

    /// △ on the cell under the cursor: one of its item back to the limit; the costume of the code —
    /// all.
    fn give_back(&mut self) {
        let j = CELLS[self.sel].item;
        let c = self.save.items[j];
        if c != 0 {
            if c == INFINITE {
                self.save.items[j] = 0;
                self.limits()[j] = 1;
            } else {
                self.save.items[j] = c - 1;
                let limit = &mut self.limits()[j];
                *limit = limit.wrapping_add(1);
            }
            self.used -= 1;
            self.sound.key_on(SE_CLACK, sound::LOUD);
        }
        self.help = None;
    }

    /// Start: the manebue lasts, the basic items with nothing left are locked.
    fn finish(&mut self) {
        let items = &mut self.save.items;
        if items[ItemKind::Manebue] != 0 {
            items[ItemKind::Manebue] = INFINITE;
        }
        let edition = self.edition;
        let limits = self.limits();
        for &kind in &edition.items()[..ItemKind::Nemurigusuri.no(edition)] {
            let n = &mut limits[kind];
            if *n == 0 {
                *n = LOCKED;
            }
        }
    }

    /// An iteration of `ItemSelect`'s loop, a 50 Hz field, with the buttons `pad`.
    fn field(&mut self, pad: u16) -> Option<Pick> {
        if let Some((fields, menu)) = &mut self.leaving {
            *fields += 1;
            return (*fields == FILL_FIELDS).then(|| Pick {
                save: std::mem::take(&mut self.save),
                menu: *menu,
            });
        }
        let trig = pressed(pad, &mut self.prev);
        if (trig != 0) && self.cheat(pad) {
            self.save.quit_to_menu(self.edition);
            self.leaving = Some((0, true));
            return None;
        }
        if trig == PAD_START {
            self.finish();
            self.leaving = Some((0, false));
            return None;
        }
        self.hud.clear_drawn();
        let chara = self.save.chara;
        for Cell { at, item, .. } in CELLS {
            let n = self.save.item_limits[chara][item];
            if n != LOCKED {
                if n != INFINITE {
                    self.hud.number(at + IVec2::new(26, 8), n.into());
                }
                self.hud.item(item, at, ONE, self.edition);
            }
        }
        self.hud.arrow(CELLS[self.sel].at, ONE, ARROW_TURN);
        let axis = |plus, minus| match trig {
            t if t & plus != 0 => 16,
            t if t & minus != 0 => -16,
            _ => 0,
        };
        self.sel = step(
            self.sel,
            IVec2::new(axis(PAD_RIGHT, PAD_LEFT), axis(PAD_DOWN, PAD_UP)),
        );
        if trig & (PAD_LEFT | PAD_DOWN | PAD_RIGHT | PAD_UP) != 0 {
            self.sound.key_on(SE_CURSOR, sound::LOUD);
            self.help = None;
        }
        if trig != 0 {
            match pad {
                PAD_CROSS => self.take(),
                PAD_TRIANGLE => self.give_back(),
                _ => {}
            }
        }
        let under = CELLS[self.sel].item;
        if self.help.is_none() && (self.save.item_limits[chara][under] != LOCKED) {
            self.help = Some(Hint::Item(under));
        }
        if let Some(help) = self.help {
            let hint = Sprite {
                pivot: Some(IVec2::ZERO),
                ..Sprite::new(HINT_IMAGES + help.image(self.edition), HINT_AT, Blend::Add)
            };
            self.hud.sort(true, hint);
        }
        let mut x = 140;
        for &kind in &self.edition.items()[..ITEMS] {
            let n = self.save.items[kind];
            if n != 0 {
                if n != INFINITE {
                    self.hud.number(IVec2::new(x + 26, 102), n.into());
                }
                self.hud.item(kind, IVec2::new(x, 94), ONE, self.edition);
                x -= self.edition.video().of(TAKEN_STEP);
            }
        }
        let left = results::number(DIGITS_IMAGE, self.limit - self.used, 34, -52);
        left.into_iter().for_each(|s| self.hud.sort(false, s));
        None
    }
}

/// From cell `cur`, the cell nearest to its place moved by `d` that lies that way; none — `cur`.
fn step(cur: usize, d: IVec2) -> usize {
    if d == IVec2::ZERO {
        return cur;
    }
    let to = CELLS[cur].at + d;
    let ways = (CELLS.iter().enumerate())
        .map(|(j, c)| (j, c.at - to))
        .filter(|&(j, e)| (e.x * d.x >= 0) && (e.y * d.y >= 0) && (j != cur));
    ways.min_by_key(|(_, e)| e.length_squared())
        .map_or(cur, |(j, _)| j)
}

impl Screen for ItemSelect {
    type Pick = Pick;

    /// A tick: two fields.
    fn frame(&mut self, cur: u16) -> Option<Pick> {
        self.field(cur).or_else(|| self.field(cur))
    }

    fn sprites(&self) -> Vec<Sprite> {
        let mut sprites = vec![Sprite::new(BACKGROUND_IMAGE, IVec2::ZERO, Blend::Opaque)];
        sprites.extend(self.hud.sprites().cloned());
        sprites
    }

    fn fade(&self) -> f32 {
        self.leaving.map_or(0.0, |(fields, _)| fill_share(fields))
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
    use crate::pad::PAD_SELECT;
    use crate::save::tests::save;
    use crate::sound::Command;
    use crate::stage::Stage;

    /// EU's and USA's.
    fn select(save: &mut Save) -> Option<ItemSelect> {
        let data = crate::data::tests::data();
        assert!(start(save, data.edition()));
        (!data.edition().japan()).then(|| ItemSelect::new(&data, save).unwrap())
    }

    fn press(s: &mut ItemSelect, pad: u16) {
        assert!(s.frame(pad).is_none());
        assert!(s.frame(0).is_none());
    }

    /// The cursor to the cell of `item`, then `n` presses of `pad`.
    fn presses(s: &mut ItemSelect, item: ItemKind, pad: u16, n: usize) {
        s.sel = CELLS.iter().position(|c| c.item == item).unwrap();
        for _ in 0..n {
            press(s, pad);
        }
    }

    /// The edition's `cheat`, each press let go to the buttons held through.
    fn enter(s: &mut ItemSelect, cheat: Cheat) {
        let (_, keys) = pause::cheats(s.edition)
            .iter()
            .find(|c| c.0 == cheat)
            .unwrap();
        let held = keys.iter().fold(!0, |held, key| held & key);
        s.frame(held);
        for &key in keys.iter().rev() {
            s.frame(key);
            s.frame(held);
        }
        s.frame(0);
    }

    fn last_key_on(s: &ItemSelect, id: i16) -> bool {
        let tone = s.sound.bank.tone(id).cloned();
        matches!(s.sound.commands.last(), Some(Command::KeyOn { samples, .. }) if *samples == tone)
    }

    fn hint(s: &ItemSelect) -> Option<u8> {
        (s.hud.layer(true).map(|s| s.image)).find(|&i| i >= HINT_IMAGES)
    }

    fn finish(s: &mut ItemSelect, pad: u16) -> Pick {
        assert!(s.frame(pad).is_none());
        let mut ticks = 0;
        loop {
            ticks += 1;
            if let Some(pick) = s.frame(0) {
                assert_eq!(ticks, 16, "32 fields of ScreenFill");
                return pick;
            }
            assert!(s.fade() > 0.0);
        }
    }

    /// The training's has no screen: the hook and five shuriken, the limits backed up.
    #[test]
    fn the_training_takes_five_shuriken_without_the_screen() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut s = save(Stage::Tanren, 0);
        s.item_limits[RIKIMARU][ItemKind::Shuriken] = 9;
        assert!(new(&crate::data::tests::data(), &mut s).unwrap().is_none());
        assert_eq!(s.items[..3], [INFINITE, 5, 0]);
        assert_eq!(s.items[3..], [0; ITEMS - 3]);
        assert_eq!(s.items_backup, s.item_limits[RIKIMARU]);
    }

    /// × held from before is no press; each × takes one within the item's limit, at most 5 kinds
    /// with the hook — the buzzer and its hint past them; △ gives one back.
    #[test]
    fn the_item_s_limit_and_five_kinds_hold() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut save = save(Stage::Akindo, 0);
        let Some(mut s) = select(&mut save) else {
            return;
        };
        assert_eq!(
            save.items[1..],
            [0; ITEMS - 1],
            "the saved shuriken are gone"
        );
        press(&mut s, PAD_CROSS);
        assert_eq!(s.save.items[ItemKind::Shuriken], 0);
        assert_eq!(hint(&s), Some(HINT_IMAGES + ItemKind::Shuriken as u8 - 1));
        press(&mut s, 0);
        presses(&mut s, ItemKind::Shuriken, PAD_CROSS, 6);
        assert!(last_key_on(&s, SE_ITEM_ADD));
        let keys = s.sound.commands.len();
        press(&mut s, PAD_CROSS);
        assert_eq!(s.sound.commands.len(), keys, "none left: silent");
        assert_eq!(
            (
                s.save.items[ItemKind::Shuriken],
                s.limits()[ItemKind::Shuriken]
            ),
            (6, 0)
        );
        presses(&mut s, ItemKind::Jirai, PAD_CROSS, 1);
        assert_eq!(s.save.items[ItemKind::Jirai], 0, "locked");
        for it in [ItemKind::Kusuri, ItemKind::Makibisi, ItemKind::Fire] {
            presses(&mut s, it, PAD_CROSS, 1);
        }
        presses(&mut s, ItemKind::Smoke, PAD_CROSS, 1);
        assert_eq!((s.save.items[ItemKind::Smoke], s.kinds()), (0, KINDS));
        assert!(last_key_on(&s, SE_BUZZER));
        assert_eq!(hint(&s), Some(HINT_IMAGES + HINT_KINDS));
        presses(&mut s, ItemKind::Fire, PAD_TRIANGLE, 1);
        assert!(last_key_on(&s, SE_CLACK));
        assert_eq!(
            (s.save.items[ItemKind::Fire], s.limits()[ItemKind::Fire]),
            (0, 1)
        );
        presses(&mut s, ItemKind::Smoke, PAD_CROSS, 1);
        assert_eq!((s.save.items[ItemKind::Smoke], s.used), (1, 9));
        // The taken, right to left from the hook; the 15 − 9 left.
        let taken: Vec<_> = (s.hud.layer(false))
            .filter(|s| s.at.y == 94)
            .map(|s| (s.image, s.at.x))
            .collect();
        assert_eq!(taken.len(), 5);
        assert_eq!(
            taken[0],
            (
                crate::human::item::image(ItemKind::Smoke, s.edition),
                s.edition.video().pick(40, 24)
            )
        );
        let left: Vec<_> = (s.hud.layer(false))
            .filter(|s| s.image == DIGITS_IMAGE)
            .map(|s| (s.u, s.at))
            .collect();
        assert_eq!(left, [(6 * 12, IVec2::new(34, -52))]);
    }

    /// 15 items at most, 99 after its code.
    #[test]
    fn fifteen_items_at_most_until_the_code() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut save = save(Stage::Akindo, 0);
        save.item_limits[RIKIMARU][ItemKind::Shuriken] = 120;
        let Some(mut s) = select(&mut save) else {
            return;
        };
        assert_eq!(s.limits()[ItemKind::Shuriken], 99, "clamped to the cell's");
        press(&mut s, 0);
        presses(&mut s, ItemKind::Shuriken, PAD_CROSS, 16);
        assert_eq!(s.save.items[ItemKind::Shuriken], 15);
        assert_eq!(hint(&s), Some(HINT_IMAGES + HINT_LIMIT));
        enter(&mut s, Cheat::Limit99);
        assert_eq!(s.limit, i16::from(LIMIT_99));
        presses(&mut s, ItemKind::Shuriken, PAD_CROSS, 1);
        assert_eq!(s.save.items[ItemKind::Shuriken], 16);
    }

    /// More of each opened (the basic ones opened with 1), then the secret ones opened; the
    /// costume's code — Ayame's.
    #[test]
    fn the_codes_open_the_items_and_the_costume() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut save = save(Stage::Akindo, 0);
        save.chara = AYAME;
        let Some(mut s) = select(&mut save) else {
            return;
        };
        let new = *s.limits();
        enter(&mut s, Cheat::ItemsAdd);
        let added = *s.limits();
        assert_eq!(added[ItemKind::Shuriken], new[ItemKind::Shuriken] + 1);
        assert_eq!(added[ItemKind::Jirai], 1);
        assert_eq!(
            added[ItemKind::Nemurigusuri as usize..],
            new[ItemKind::Nemurigusuri as usize..]
        );
        enter(&mut s, Cheat::ItemsSecret);
        assert_eq!(
            s.limits()[ItemKind::Nemurigusuri as usize..],
            [1; ITEMS - ItemKind::Nemurigusuri as usize]
        );
        enter(&mut s, Cheat::Costume);
        assert_eq!(
            (
                s.save.items[ItemKind::Costume],
                s.limits()[ItemKind::Costume]
            ),
            (INFINITE, 0)
        );
        assert_eq!((s.used, s.kinds()), (1, 2));
        presses(&mut s, ItemKind::Costume, PAD_TRIANGLE, 1);
        assert_eq!(
            (
                s.save.items[ItemKind::Costume],
                s.limits()[ItemKind::Costume]
            ),
            (0, 1)
        );

        let mut save = crate::save::tests::save(Stage::Akindo, 0);
        save.item_limits[RIKIMARU][ItemKind::Costume] = 1;
        let Some(mut s) = select(&mut save) else {
            return;
        };
        enter(&mut s, Cheat::Costume);
        assert_eq!(s.save.items[ItemKind::Costume], 0, "not Rikimaru's");
    }

    /// Start fades out in 32 fields; the manebue taken lasts, the basic items with none left lock.
    #[test]
    fn start_fades_out_and_locks_the_used_up() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut save = save(Stage::Akindo, 0);
        save.item_limits[RIKIMARU][ItemKind::Manebue] = 1;
        let Some(mut s) = select(&mut save) else {
            return;
        };
        press(&mut s, 0);
        presses(&mut s, ItemKind::Fire, PAD_CROSS, 1);
        presses(&mut s, ItemKind::Manebue, PAD_CROSS, 1);
        let pick = finish(&mut s, PAD_START);
        assert!(!pick.menu);
        assert_eq!(pick.save.items[ItemKind::Manebue], INFINITE);
        assert_eq!(pick.save.items[ItemKind::Fire], 1);
        let limits = pick.save.item_limits[RIKIMARU];
        assert_eq!(
            (limits[ItemKind::Fire], limits[ItemKind::Manebue]),
            (LOCKED, 0)
        );
    }

    /// Start with Select is the quit's code: the limits of the stage's start.
    #[test]
    fn the_quit_gives_the_limits_back() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut save = save(Stage::Akindo, 0);
        let Some(mut s) = select(&mut save) else {
            return;
        };
        press(&mut s, 0);
        presses(&mut s, ItemKind::Shuriken, PAD_CROSS, 2);
        let pick = finish(&mut s, PAD_START | PAD_SELECT);
        assert!(pick.menu);
        assert_eq!(pick.save.item_limits[RIKIMARU], save.items_backup);
        assert_eq!(pick.save.cheat_history[0], 0);
    }

    /// The nearest that way, from where the step would get; none that way — stays.
    #[test]
    fn the_cursor_steps_to_the_nearest_cell_that_way() {
        assert_eq!(step(3, IVec2::new(16, 0)), 10);
        assert_eq!(step(0, IVec2::new(0, 16)), 4);
        assert_eq!(step(0, IVec2::new(-16, 0)), 0);
        assert_eq!(step(0, IVec2::ZERO), 0);
    }
}
