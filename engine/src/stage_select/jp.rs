//! Japan's stage select: the stages opened to the character, six rows at a time, the picked one's
//! picture through black, an icon by each stage whose reward is open; ↑ ↓ pick, ○ — into black with
//! the stage, × — back to the character select. A code with R2 held opens all eight.

use std::io;

use glam::{IVec2, Vec2};

use crate::data::Data;
use crate::edition::{Edition, Video};
use crate::effect::Blend;
use crate::hud::Sprite;
use crate::human::item::{ItemKind, LOCKED};
use crate::menu::{MUSIC, SE_NAMES};
use crate::options::in_slots;
use crate::pad::{
    PAD_CIRCLE, PAD_CROSS, PAD_DOWN, PAD_LEFT, PAD_R2, PAD_RIGHT, PAD_SQUARE, PAD_TRIANGLE, PAD_UP,
};
use crate::results::{FULL, Screen};
use crate::save::Save;
use crate::sound::{self, LOUD, SE_MENU_CURSOR, SE_MENU_OK, Sound};
use crate::stage::Stage;
use crate::tim::{self, Tim};
use crate::title::jp::{FIELDS_PER_TICK, FLASH_FULL, SQUARE_PATH, flash};

const ARC: &str = r"DEMO\open01.arc";
/// `StageSelect::images`: `open01.arc`'s, then `dummy2.tim`.
const HINT: u8 = 0;
/// The first stage's picture; the others follow.
const PICTURES: u8 = 1;
/// The stages' names one under the other, of [`NAME_HEIGHT`].
const NAMES: u8 = 9;
const NAME_HEIGHT: i32 = 20;
const HEADING: u8 = 10;
/// Pointing up.
const ARROW: u8 = 11;
/// The rewards' icons, three in a row, of [`ICON_SIZE`].
const ICONS: u8 = 12;
const ICON_SIZE: i32 = 24;
const SQUARE: u8 = 13;
/// The sprites' top lefts.
const HINT_AT: IVec2 = IVec2::new(208, 222);
const PICTURE_AT: IVec2 = IVec2::new(64, 0);
const HEADING_AT: IVec2 = IVec2::new(8, 16);
const ARROWS_AT: [IVec2; 2] = [IVec2::new(100, 42), IVec2::new(100, 225)];
const NAMES_X: i32 = 16;
const ICONS_X: i32 = 200;
const ROWS_Y: i32 = 52;
const ROW_STEP: i32 = 28;
/// Rows on the screen at once.
const SHOWN: usize = 6;
const PICKED_COLOR: [u8; 3] = [128, 80, 80];
const OTHER_COLOR: [u8; 3] = [112; 3];
const FADE_STEP: u8 = 8;
const BLINK_STEP: i16 = 2;
const BLINK_MIN: i16 = 32;
/// Stages open at most, and with the code.
const ALL_OPEN: usize = 8;
/// Each stage's reward, whose icon shows once the limits open it.
const REWARDS: [ItemKind; ALL_OPEN] = [
    ItemKind::Shinsoku,
    ItemKind::Kaengeki,
    ItemKind::Goshinfuda,
    ItemKind::Rikimarukochan,
    ItemKind::Kawarimi,
    ItemKind::Hensin,
    ItemKind::Ninken,
    ItemKind::Manebue,
];
/// The code's presses, with R2 held.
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
const ARROW_BUTTONS: u16 = PAD_UP | PAD_RIGHT | PAD_DOWN | PAD_LEFT;

/// The picture through black.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fade {
    Out,
    /// The picked row's picture, at black.
    Load,
    In,
    Still,
}

pub struct StageSelect {
    images: Vec<Tim>,
    chara: usize,
    /// Rows on the list.
    open: usize,
    /// By row: the reward's icon shows.
    icons: [bool; ALL_OPEN],
    /// The picked row and the list's top, from 0.
    row: usize,
    top: usize,
    fade: Fade,
    /// The picture's row and its level.
    shown: usize,
    level: u8,
    /// [`ARROW`]'s level, going down.
    blink: i16,
    dimming: bool,
    /// The code's next press, while R2 is held.
    code: Option<usize>,
    /// The flash's passes, then the pick.
    leaving: Option<(i32, Option<Stage>)>,
    /// After ○ the list goes under the hint and the icons.
    under: bool,
    held: u16,
    pressed: u16,
    drawn: Vec<Sprite>,
    sound: Sound,
    edition: Edition,
}

impl StageSelect {
    /// For `save`'s character, with the buttons `held` at its start.
    pub fn new(data: &Data, save: &Save, held: u16) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let mut images = tim::arc_images(&mut vol, ARC, usize::from(ICONS) + 1)?;
        images.push(vol.parse(SQUARE_PATH, Tim::parse)?);
        let chara = save.chara;
        let limits = save.limits(data.edition());
        let mut sound = sound::menu_sound(data, &mut vol, save)?;
        sound.xa_stop();
        sound.play_music(MUSIC, true);
        Ok(Self {
            images,
            chara,
            open: (usize::from(save.stages_cleared[chara]) + 1).min(ALL_OPEN),
            icons: REWARDS.map(|kind| limits[kind] != LOCKED),
            row: 0,
            top: 0,
            fade: Fade::Load,
            shown: 0,
            level: 0,
            blink: FULL,
            dimming: false,
            code: None,
            leaving: None,
            under: false,
            held,
            pressed: 0,
            drawn: Vec::new(),
            sound,
            edition: data.edition(),
        })
    }

    /// A field with the buttons `cur`; at the end of the black, the pick.
    fn field(&mut self, cur: u16) -> Option<Option<Stage>> {
        let prev = self.pressed;
        self.pressed = cur & !self.held;
        self.held = cur;
        self.enter_code();
        let pri = if self.under { 2 } else { 1 };
        let mut drawn = vec![(
            1,
            sprite(HINT, IVec2::ZERO, None, HINT_AT, Blend::Opaque, FULL as u8),
        )];
        let leaving = self.leaving.is_some();
        if (self.fade == Fade::Load) && !leaving {
            self.shown = self.row;
            self.level = 0;
            self.fade = Fade::In;
        }
        let picture = PICTURES + self.shown as u8;
        drawn.push((
            3,
            sprite(
                picture,
                IVec2::ZERO,
                None,
                PICTURE_AT,
                Blend::Opaque,
                self.level,
            ),
        ));
        if !leaving {
            self.arrows();
        }
        match self.fade {
            _ if leaving => {}
            Fade::Out if self.level >= FADE_STEP => self.level -= FADE_STEP,
            Fade::Out => {
                self.level = 0;
                self.fade = Fade::Load;
            }
            Fade::In if self.level < FULL as u8 => self.level += FADE_STEP,
            Fade::In => self.fade = Fade::Still,
            Fade::Load | Fade::Still => {}
        }
        let blink = self.blink as u8;
        for (i, at) in ARROWS_AT.into_iter().enumerate() {
            let shown = match i {
                0 => self.top >= 1,
                _ => self.open - self.top > SHOWN,
            };
            if shown {
                let half = IVec2::splat(self.images[usize::from(ARROW)].width as i32 / 2);
                let arrow = Sprite {
                    scale: Vec2::new(1.0, if i == 0 { 1.0 } else { -1.0 }),
                    color: [blink; 3],
                    ..Sprite::new(ARROW, Video::Ntsc.from_top_left(at + half), Blend::Add)
                };
                drawn.push((pri, arrow));
            }
        }
        if self.row < 4 {
            self.top = 0;
        } else if self.row + 1 < self.open {
            self.top = self.row - 4;
        }
        let bottom = match self.open < SHOWN {
            true => self.open - 1,
            false => self.top + SHOWN - 1,
        };
        let name_size = IVec2::new(self.images[usize::from(NAMES)].width as i32, NAME_HEIGHT);
        for i in self.top..=bottom {
            let y = (i - self.top) as i32 * ROW_STEP + ROWS_Y;
            let color = if i == self.row {
                PICKED_COLOR
            } else {
                OTHER_COLOR
            };
            let uv = IVec2::new(0, i as i32 * NAME_HEIGHT);
            let at = IVec2::new(NAMES_X, y);
            for (at, blend) in [(at, Blend::Add), (at + 1, Blend::Subtract)] {
                let name = Sprite {
                    color,
                    ..sprite(NAMES, uv, Some(name_size), at, blend, FULL as u8)
                };
                drawn.push((pri, name));
            }
            if self.icons[i] {
                let uv = IVec2::new(i as i32 % 3, i as i32 / 3) * ICON_SIZE;
                let size = Some(IVec2::splat(ICON_SIZE));
                let at = IVec2::new(ICONS_X, y);
                drawn.push((1, sprite(ICONS, uv, size, at, Blend::Add, FULL as u8)));
            }
        }
        drawn.push((
            pri,
            sprite(
                HEADING,
                IVec2::ZERO,
                None,
                HEADING_AT,
                Blend::Add,
                FULL as u8,
            ),
        ));
        self.blink += if self.dimming {
            -BLINK_STEP
        } else {
            BLINK_STEP
        };
        if self.blink >= FULL {
            self.blink = FULL;
            self.dimming = !self.dimming;
        }
        if self.blink <= BLINK_MIN {
            self.blink = BLINK_MIN;
            self.dimming = !self.dimming;
        }
        let pick = self.leave(&mut drawn, prev);
        self.drawn = in_slots(drawn);
        pick
    }

    /// With R2 held: the code's next press; the field after its last, all eight open.
    fn enter_code(&mut self) {
        self.code = (self.held & PAD_R2 != 0).then(|| self.code.unwrap_or(0));
        let Some(code) = &mut self.code else { return };
        if *code >= CODE.len() {
            *code = 0;
            self.sound.key_on(SE_NAMES[self.chara], LOUD);
            self.open = ALL_OPEN;
        }
        if CODE[*code] & self.pressed != 0 {
            *code += 1;
        }
    }

    /// ↑ ↓: the row, its picture into black.
    fn arrows(&mut self) {
        if self.pressed & PAD_UP != 0 {
            if self.row > 0 {
                self.row -= 1;
                self.fade = Fade::Out;
            }
            self.sound.key_on(SE_MENU_CURSOR, LOUD);
        }
        if self.pressed & PAD_DOWN != 0 {
            if self.row + 1 < self.open {
                self.row += 1;
                self.fade = Fade::Out;
            }
            self.sound.key_on(SE_MENU_CURSOR, LOUD);
        }
    }

    /// ○, ×, then into black: at its end the stage, `None` — back.
    fn leave(&mut self, drawn: &mut Vec<(u8, Sprite)>, prev: u16) -> Option<Option<Stage>> {
        if let Some((passes, pick)) = &mut self.leaving {
            *passes += 1;
            flash(drawn, SQUARE, *passes, Blend::Subtract);
            return (*passes >= FLASH_FULL).then_some(*pick);
        }
        let pressed = self.pressed;
        let circled = (pressed & PAD_CIRCLE != 0) && (prev == 0) && (pressed & ARROW_BUTTONS == 0);
        if circled {
            self.sound.key_on(SE_MENU_OK, LOUD);
            self.under = true;
            self.leaving = Some((0, Some(Stage::ALL[self.row])));
        }
        // Rev 1's × has no `else`: in ○'s field it goes back too.
        if (pressed & PAD_CROSS != 0) && (!circled || (self.edition == Edition::Jp1)) {
            self.leaving = Some((0, None));
        }
        None
    }
}

/// A sprite of `image`'s `size` (`None` — all) from `uv` with its top left at `at`.
fn sprite(image: u8, uv: IVec2, size: Option<IVec2>, at: IVec2, blend: Blend, level: u8) -> Sprite {
    Sprite {
        u: uv.x,
        v: uv.y,
        w: size.map(|s| s.x),
        h: size.map(|s| s.y),
        pivot: Some(IVec2::ZERO),
        color: [level; 3],
        ..Sprite::new(image, Video::Ntsc.from_top_left(at), blend)
    }
}

impl Screen for StageSelect {
    type Pick = Option<Stage>;

    /// Two fields; the pad is read anew each: a press only in the first.
    fn frame(&mut self, cur: u16) -> Option<Option<Stage>> {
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
    use crate::pad::PAD_L1;
    use crate::save::{AYAME, RIKIMARU};

    fn select(edit: impl FnOnce(&mut Save)) -> Option<StageSelect> {
        let data = crate::data::tests::data();
        let edition = data.edition();
        let mut save = Save::new(edition);
        edit(&mut save);
        edition
            .japan()
            .then(|| StageSelect::new(&data, &save, 0).unwrap())
    }

    /// A press and its release.
    fn press(s: &mut StageSelect, buttons: u16) {
        s.field(buttons);
        s.field(0);
    }

    /// The character's cleared stages and the one after them, at most eight; an icon by an opened
    /// reward.
    #[test]
    fn only_the_stages_opened_to_the_character_are_listed() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut s) = select(|_| {}) else { return };
        assert_eq!((s.open, s.icons), (1, [false; ALL_OPEN]));
        press(&mut s, PAD_DOWN);
        assert_eq!((s.row, s.fade), (0, Fade::In));
        let Some(s) = select(|save| {
            save.chara = AYAME;
            save.stages_cleared = [9, 3];
            save.item_limits[RIKIMARU][ItemKind::Goshinfuda] = 1;
        }) else {
            return;
        };
        assert_eq!(s.open, 4);
        assert_eq!(s.icons.iter().position(|&i| i), Some(2));
        let Some(s) = select(|save| save.stages_cleared[RIKIMARU] = 9) else {
            return;
        };
        assert_eq!(s.open, ALL_OPEN);
    }

    /// With R2 held the ten presses open all eight in the field after the last; a slip does not
    /// start it over.
    #[test]
    fn the_code_opens_all_the_stages() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut s) = select(|_| {}) else { return };
        s.field(PAD_R2);
        for (i, &button) in CODE.iter().enumerate() {
            if i == 4 {
                s.field(PAD_R2 | PAD_L1);
                s.field(PAD_R2);
            }
            s.field(PAD_R2 | button);
            s.field(PAD_R2);
        }
        assert_eq!(s.open, ALL_OPEN);
        let Some(mut s) = select(|_| {}) else { return };
        s.field(PAD_R2);
        for &button in &CODE[..5] {
            press(&mut s, PAD_R2 | button);
        }
        s.field(0);
        for &button in &CODE[5..] {
            press(&mut s, PAD_R2 | button);
        }
        assert_eq!(s.open, 1);
    }

    /// Down the eight: the list scrolls from the sixth row, the picture changes through black.
    #[test]
    fn the_list_scrolls_and_the_picture_follows() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut s) = select(|save| save.stages_cleared[RIKIMARU] = 8) else {
            return;
        };
        let tops: Vec<usize> = (0..8)
            .map(|_| {
                press(&mut s, PAD_DOWN);
                s.top
            })
            .collect();
        assert_eq!((s.row, tops), (7, vec![0, 0, 0, 0, 1, 2, 2, 2]));
        while s.fade != Fade::Still {
            s.field(0);
        }
        assert_eq!((s.shown, s.level), (7, FULL as u8));
    }

    /// ○ picks the row's stage, × goes back: 12 fields into black.
    #[test]
    fn circle_picks_the_stage_and_cross_goes_back() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut s) = select(|save| save.stages_cleared[RIKIMARU] = 2) else {
            return;
        };
        press(&mut s, PAD_DOWN);
        s.field(PAD_CIRCLE);
        let fields = (1..).find(|_| s.field(0).is_some()).unwrap();
        assert_eq!(
            (fields, s.leaving),
            (FLASH_FULL, Some((FLASH_FULL, Some(Stage::Jouka))))
        );
        let Some(mut s) = select(|_| {}) else { return };
        s.field(PAD_CROSS);
        assert_eq!((1..).find_map(|_| s.field(0)), Some(None));
    }

    /// ○ and × in one field: the stage, but Rev 1's × goes back over it.
    #[test]
    fn circle_with_cross_goes_back_at_rev_1() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut s) = select(|_| {}) else { return };
        s.field(PAD_CIRCLE | PAD_CROSS);
        let back = match s.edition {
            Edition::Jp1 => None,
            _ => Some(Stage::Akindo),
        };
        assert_eq!((1..).find_map(|_| s.field(0)), Some(back));
    }
}
