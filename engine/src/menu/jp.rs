//! Japan's character select: Rikimaru and Ayame under spotlights, the other one shaded; ← → pick, ○
//! — the picked one draws the weapon, then into black; × — back to the title. The original runs
//! them through GAME's character update, but in this scene that only plays their animations.

use std::io;

use glam::{IVec2, Mat4, Vec2, Vec3};

use super::{
    HUMAN, MOTION_ARMED, MOTION_ITEM_USE, MOTION_WEAPON_DRAW, MUSIC, Players, SE_NAMES,
    WEAPON_PARTS, weapons,
};
use crate::data::{Data, Module};
use crate::edition::Edition;
use crate::effect::Blend;
use crate::exe;
use crate::hud::Sprite;
use crate::human::tables::motions;
use crate::motion::{Motion, Pose, Table, parse};
use crate::options::in_slots;
use crate::pad::{PAD_CIRCLE, PAD_CROSS, PAD_DOWN, PAD_LEFT, PAD_RIGHT, PAD_UP};
use crate::results::{FULL, Screen};
use crate::save::{AYAME, RIKIMARU, Save};
use crate::sound::{self, LOUD, SE_MENU_SLIDE, Sound};
use crate::tim::{self, Pixels, Tim};
use crate::title::jp::FIELDS_PER_TICK;
use crate::tmd::Mesh;

const ARC: &str = r"DEMO\open03.arc";
/// Of the arc's first six.
const HINT: u8 = 0;
const HEADING: u8 = 1;
/// The floor's light, behind the models.
const GLOW: u8 = 2;
const PLATES: [u8; 2] = [3, 4];
const CONE: u8 = 5;
/// The shade as a grey square with the STP bit: its texel times the colour is the level subtracted.
const SHADE: u8 = 6;
const SHADE_SIZE: i32 = 16;
const SHADE_GREY: u16 = 0x8000 | 16 << 10 | 16 << 5 | 16;
/// Top lefts, from the screen's middle.
const HINT_AT: IVec2 = IVec2::new(-52, 102);
const HEADING_AT: IVec2 = IVec2::new(-104, -104);
const PLATES_AT: [IVec2; 2] = [IVec2::new(-148, 80), IVec2::new(62, 80)];
/// By the character picked; Rikimaru's glow and cone are flipped.
const GLOWS_AT: [IVec2; 2] = [IVec2::new(-160, 40), IVec2::new(-64, 40)];
const CONES_AT: [IVec2; 2] = [IVec2::new(-160, -78), IVec2::new(-4, -78)];
/// Shades over the other one: its stage and its name plate, `shade` + this.
const SHADES: [[(i32, [i32; 4]); 2]; 2] = [
    [(40, [26, -70, 128, 142]), (56, [46, 80, 108, 64])],
    [(24, [-144, -70, 128, 142]), (56, [-160, 80, 108, 64])],
];
const SHADE_MAX: i32 = 255;
const ROOTS: [Vec3; 2] = [Vec3::new(-800.0, 0.0, 0.0), Vec3::new(800.0, 0.0, 0.0)];
const EYE: Vec3 = Vec3::new(0.0, -900.0, -4000.0);
const TARGET: Vec3 = Vec3::new(0.0, -900.0, 0.0);
const MOTION_STAND: i16 = 0x000;
const MOTION_ITEM_HOLD: i16 = 0xf05;
/// Fields untouched until the animations loop again, and until the picked one holds an item.
const STOP_FIELDS: i32 = 1800;
const HOLD_FIELDS: i32 = 3600;
/// ○: fields of the picked one's draw, and its count when the weapon is in hand, by character.
const CHOSEN_FIELDS: i32 = 40;
const ARMED_AT: [i32; 2] = [11, 15];
/// As the weapon comes out.
const SE_DRAW: [i16; 2] = [201, 217];
const CHOSEN_SHADE: i32 = 16;
const FADE_STEP: i32 = 8;
const LEVEL_STEP: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Pick,
    /// ○: the draw.
    Chosen,
    /// Into black, then the pick: the character, `None` — back to the title.
    Leave(Option<usize>),
}

pub struct CharSelect {
    pub players: Players,
    pub weapons: [Mesh; 2],
    images: Vec<Tim>,
    /// By character.
    tables: [Table; 2],
    default: Table,
    motions: [Motion; 2],
    /// The poses of `motions` at the previous tick's end.
    last_poses: [Pose; 2],
    step: Step,
    picked: usize,
    timer: i32,
    shade: i32,
    fade: i32,
    idle: i32,
    /// Of the glows and the cones: from black up to `FULL`.
    level: u8,
    /// The picked one's weapons in hand.
    armed: bool,
    held: u16,
    pressed: u16,
    behind: Vec<Sprite>,
    drawn: Vec<Sprite>,
    sound: Sound,
    edition: Edition,
}

impl CharSelect {
    /// With the buttons `held` at its start.
    pub fn new(data: &Data, save: &Save, held: u16) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let players = Players::new(&mut vol)?;
        let weapons = weapons(&mut vol, &players)?;
        let mut images = tim::arc_images(&mut vol, ARC, usize::from(SHADE))?;
        images.push(Tim {
            x: 0,
            y: 0,
            width: SHADE_SIZE as usize,
            height: SHADE_SIZE as usize,
            pixels: Pixels::Direct(vec![SHADE_GREY; (SHADE_SIZE * SHADE_SIZE) as usize]),
        });
        // In the order a motion is looked up in them.
        let video = data.edition().video();
        let sets = ["COMMON", "RIKIMARU", "STAGE9"]
            .map(|name| vol.parse(&format!(r"{HUMAN}{name}.AMD"), |anims| parse(anims, video)));
        let [common, own, stage] = sets;
        let (common, own, stage) = (common?, own?, stage?);
        let sets = [common.as_slice(), own.as_slice(), stage.as_slice()];
        let exe = data.exe(Module::Menu)?;
        let a = exe.addrs();
        let table = |at| Ok::<_, io::Error>(Table::new(&motions(&exe, at)?, &sets));
        let tables = [
            table(exe::table(
                a.menu_motion_rikimaru_npc,
                "menu_motion_rikimaru_npc",
            )?)?,
            table(exe::table(
                a.menu_motion_ayame_npc,
                "menu_motion_ayame_npc",
            )?)?,
        ];
        let default = table(a.menu_motion_default)?;
        let mut motions = [RIKIMARU, AYAME].map(|i| Motion::new(&players.models[i]));
        // The stand they spawn with and one update, then the screen's motions.
        for (motion, table) in motions.iter_mut().zip(&tables) {
            motion.play(MOTION_STAND, table, &default);
            motion.update(true);
        }
        let last_poses = motions.each_ref().map(|motion| motion.pose.clone());
        let mut sound = sound::menu_sound(data, &mut vol, save)?;
        sound.xa_stop();
        sound.play_music(MUSIC, true);
        let mut select = Self {
            players,
            weapons,
            images,
            tables,
            default,
            motions,
            last_poses,
            step: Step::Pick,
            picked: RIKIMARU,
            timer: 0,
            shade: 1,
            fade: 0,
            idle: 0,
            level: 0,
            armed: false,
            held,
            pressed: 0,
            behind: Vec::new(),
            drawn: Vec::new(),
            sound,
            edition: data.edition(),
        };
        select.play(RIKIMARU, MOTION_ITEM_USE);
        select.play(AYAME, MOTION_ARMED);
        Ok(select)
    }

    pub fn view() -> Mat4 {
        crate::view(EYE, TARGET)
    }

    /// Part-to-world matrices of each model `t` of the way from the previous tick to the last
    /// field.
    pub fn parts(&self, t: f32) -> Vec<Vec<Mat4>> {
        (self.players.models.iter())
            .zip(self.last_poses.iter().zip(&self.motions))
            .zip(ROOTS)
            .map(|((model, (last, motion)), root)| {
                model.world(Mat4::from_translation(root), &last.lerp(&motion.pose, t))
            })
            .collect()
    }

    /// The weapons in hand, on `parts(t)`: of `weapons`, weapon-to-world.
    pub fn weapon_parts(&self, t: f32) -> Vec<(usize, Mat4)> {
        if !self.armed {
            return Vec::new();
        }
        let parts = self.parts(t);
        (WEAPON_PARTS.iter())
            .filter(|&&(_, chara, _)| chara == self.picked)
            .map(|&(weapon, chara, part)| (weapon, parts[chara][part]))
            .collect()
    }

    /// The sprites behind the models, back to front (order-table priority 500).
    pub fn behind(&self) -> &[Sprite] {
        &self.behind
    }

    fn play(&mut self, chara: usize, id: i16) {
        self.motions[chara].play(id, &self.tables[chara], &self.default);
    }

    /// A field with the buttons `cur`; at the end of the black, the pick.
    fn field(&mut self, cur: u16) -> Option<Option<usize>> {
        let prev = self.pressed;
        self.pressed = cur & !self.held;
        self.held = cur;
        if self.idle < STOP_FIELDS {
            for motion in &mut self.motions {
                if motion
                    .anim
                    .as_ref()
                    .is_some_and(|a| motion.frame == a.frames - 1)
                {
                    motion.loops = -1;
                }
            }
        }
        for motion in &mut self.motions {
            motion.update(true);
        }
        let picked = self.picked;
        let mut drawn = vec![
            (
                1,
                self.sprite(HEADING, HEADING_AT, Blend::Add, false, FULL as u8),
            ),
            (
                1,
                self.sprite(
                    PLATES[AYAME],
                    PLATES_AT[AYAME],
                    Blend::Opaque,
                    false,
                    FULL as u8,
                ),
            ),
            (
                1,
                self.sprite(
                    PLATES[RIKIMARU],
                    PLATES_AT[RIKIMARU],
                    Blend::Opaque,
                    false,
                    FULL as u8,
                ),
            ),
            (
                3,
                self.sprite(HINT, HINT_AT, Blend::Opaque, false, FULL as u8),
            ),
        ];
        let flip = picked == RIKIMARU;
        self.behind = vec![self.sprite(GLOW, GLOWS_AT[picked], Blend::Opaque, flip, self.level)];
        drawn.push((
            1,
            self.sprite(CONE, CONES_AT[picked], Blend::Add, flip, self.level),
        ));
        for (extra, rect) in SHADES[picked] {
            drawn.push((0, shade(self.shade + extra, rect)));
        }
        if self.level < FULL as u8 {
            self.level += LEVEL_STEP;
        }
        let mut pick = None;
        if let Step::Leave(next) = self.step {
            let level = (self.fade + FADE_STEP).min(SHADE_MAX);
            drawn.push((0, shade(level, [-160, -120, 320, 280])));
            self.fade = (self.fade + FADE_STEP).min(SHADE_MAX);
            if level == SHADE_MAX {
                pick = Some(next);
            }
        }
        if self.step == Step::Chosen {
            self.timer -= 1;
            if self.timer <= 0 {
                self.step = Step::Leave(Some(picked));
                self.timer = 1;
            }
            if self.timer == ARMED_AT[picked] {
                self.armed = true;
                self.sound.key_on(SE_DRAW[picked], LOUD);
            }
            if self.timer & 1 == 0 {
                self.shade = (self.shade + 16).min(SHADE_MAX);
            }
        }
        if self.step == Step::Pick {
            self.pick(prev);
        }
        self.drawn = in_slots(drawn);
        pick
    }

    /// The pad, while picking.
    fn pick(&mut self, prev: u16) {
        let pressed = self.pressed;
        if pressed & (PAD_LEFT | PAD_RIGHT) != 0 {
            self.picked ^= 1;
            let (armed, other) = match self.picked {
                AYAME => (RIKIMARU, AYAME),
                _ => (AYAME, RIKIMARU),
            };
            self.play(armed, MOTION_ARMED);
            self.play(other, MOTION_ITEM_USE);
            self.sound.key_on(SE_MENU_SLIDE, LOUD);
            self.idle = 0;
        }
        let arrows = PAD_UP | PAD_RIGHT | PAD_DOWN | PAD_LEFT;
        let circled = (pressed & PAD_CIRCLE != 0) && (prev == 0) && (pressed & arrows == 0);
        if circled {
            self.play(self.picked, MOTION_WEAPON_DRAW);
            self.sound.key_on(SE_NAMES[self.picked], LOUD);
            self.step = Step::Chosen;
            self.timer = CHOSEN_FIELDS;
            self.shade = CHOSEN_SHADE;
            self.idle = 0;
        }
        // Rev 1's × has no `else`: in ○'s field it goes back too.
        if (pressed & PAD_CROSS != 0) && (!circled || (self.edition == Edition::Jp1)) {
            self.step = Step::Leave(None);
        }
        self.idle += 1;
        if self.idle >= HOLD_FIELDS {
            self.play(self.picked, MOTION_ITEM_HOLD);
        }
    }

    /// `image` with its top left at `at`, `flip`ped in place.
    fn sprite(&self, image: u8, at: IVec2, blend: Blend, flip: bool, level: u8) -> Sprite {
        let tim = &self.images[usize::from(image)];
        let half = IVec2::new(tim.width as i32, tim.height as i32) / 2;
        Sprite {
            scale: Vec2::new(if flip { -1.0 } else { 1.0 }, 1.0),
            color: [level; 3],
            ..Sprite::new(image, at + half, blend)
        }
    }
}

/// Grey `level`, at most 255, subtracted.
fn shade(level: i32, [x, y, w, h]: [i32; 4]) -> Sprite {
    let level = level.min(SHADE_MAX) as u8;
    Sprite {
        pivot: Some(IVec2::ZERO),
        scale: Vec2::new(w as f32, h as f32) / SHADE_SIZE as f32,
        color: [level; 3],
        ..Sprite::new(SHADE, IVec2::new(x, y), Blend::Subtract)
    }
}

impl Screen for CharSelect {
    type Pick = Option<usize>;

    /// Two fields; the pad is read anew each: a press only in the first.
    fn frame(&mut self, cur: u16) -> Option<Option<usize>> {
        for (last, motion) in self.last_poses.iter_mut().zip(&self.motions) {
            last.clone_from(&motion.pose);
        }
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

    fn select() -> Option<CharSelect> {
        let data = crate::data::tests::data();
        let edition = data.edition();
        edition
            .japan()
            .then(|| CharSelect::new(&data, &Save::new(edition), 0).unwrap())
    }

    fn ids(c: &CharSelect) -> [Option<i16>; 2] {
        c.motions.each_ref().map(|m| m.id)
    }

    /// → picks Ayame; ○ — her draw: 40 fields, her swords in hand from the 25th, then 32 into
    /// black.
    #[test]
    fn right_picks_ayame_and_circle_draws_her_swords() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut c) = select() else { return };
        assert_eq!(ids(&c), [Some(MOTION_ITEM_USE), Some(MOTION_ARMED)]);
        assert_eq!(c.parts(1.0)[0].len(), c.players.models[0].parts.len());
        c.field(PAD_RIGHT);
        assert_eq!(c.picked, AYAME);
        assert_eq!(ids(&c), [Some(MOTION_ARMED), Some(MOTION_ITEM_USE)]);
        c.field(0);
        c.field(PAD_CIRCLE);
        assert_eq!(
            (c.step, ids(&c)[1]),
            (Step::Chosen, Some(MOTION_WEAPON_DRAW))
        );
        let mut armed_from = None;
        let fields = (1..)
            .find(|&field| {
                let pick = c.field(0);
                if c.armed && armed_from.is_none() {
                    armed_from = Some(field);
                }
                pick.is_some()
            })
            .unwrap();
        assert_eq!(
            (fields, armed_from),
            (CHOSEN_FIELDS + 32, Some(CHOSEN_FIELDS - ARMED_AT[AYAME]))
        );
        assert_eq!(c.step, Step::Leave(Some(AYAME)));
        let swords = c.weapon_parts(1.0);
        assert_eq!(swords.iter().map(|w| w.0).collect::<Vec<_>>(), [1, 1]);
        assert_eq!(swords[1].1, c.parts(1.0)[AYAME][14]);
    }

    /// × goes back in 32 fields; ○ with an arrow is no pick.
    #[test]
    fn cross_goes_back_to_the_title() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut c) = select() else { return };
        c.field(PAD_CIRCLE | PAD_LEFT);
        assert_eq!((c.step, c.picked), (Step::Pick, AYAME));
        c.field(0);
        c.field(PAD_CROSS);
        let fields = (1..).find(|_| c.field(0).is_some()).unwrap();
        assert_eq!((fields, c.step), (32, Step::Leave(None)));
        assert!(!c.armed);
    }

    /// ○ and × in one field: a pick, but Rev 1's × goes back over it.
    #[test]
    fn circle_with_cross_goes_back_at_rev_1() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut c) = select() else { return };
        c.field(0);
        c.field(PAD_CIRCLE | PAD_CROSS);
        let back = match c.edition {
            Edition::Jp1 => Step::Leave(None),
            _ => Step::Chosen,
        };
        assert_eq!(c.step, back);
    }

    /// Untouched, the animations stop at their last frame; from 3600 fields the picked one holds an
    /// item.
    #[test]
    fn untouched_they_stand_then_hold_an_item() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut c) = select() else { return };
        for _ in 0..200 {
            c.field(0);
        }
        assert_eq!(c.motions.each_ref().map(|m| m.loops), [-1, -1]);
        for _ in 200..HOLD_FIELDS {
            c.field(0);
        }
        assert_eq!(ids(&c), [Some(MOTION_ITEM_HOLD), Some(MOTION_ARMED)]);
    }
}
