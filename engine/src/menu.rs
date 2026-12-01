//! The character select: Rikimaru and Ayame animated side by side, the picked one's portrait
//! pulsing; ← → pick, × confirms (the picked one draws the weapon), △ or 5000 fields untouched —
//! back to the title.

pub mod jp;

use std::io;

use glam::{IVec2, Mat4, Vec3};

use crate::data::{Data, Module};
use crate::edition::Video;
use crate::effect::Blend;
use crate::exe;
use crate::hud::Sprite;
use crate::human::ai::{rcos, rsin};
use crate::human::tables::motions;
use crate::model::Model;
use crate::motion::{Motion, Pose, Table, parse};
use crate::pad::{PAD_CROSS, PAD_LEFT, PAD_RIGHT, PAD_TRIANGLE};
use crate::results::{FULL, Patch, Screen, fade_share};
use crate::save::{AYAME, RIKIMARU, Save};
use crate::sound::{self, Sound};
use crate::texture::Textures;
use crate::tim::{self, Tim};
use crate::tmd::Mesh;
use crate::vol::{Vol, invalid};

const HUMAN: &str = r"HUMAN\";
/// By `Save::language`.
const ARCS: [&str; 3] = [
    r"DEMO\player\play_e.arc",
    r"DEMO\player\play_f.arc",
    r"DEMO\player\play_i.arc",
];
const US_ARC: &str = r"DEMO\player\play_n.arc";
/// `CharSelect::images`: the arc's first three.
const BACKGROUND_IMAGE: u8 = 0;
const HEADING_IMAGE: u8 = 1;
const PORTRAIT_IMAGE: u8 = 2;
const MOTION_ARMED: i16 = 0x501;
const MOTION_WEAPON_DRAW: i16 = 0x80e;
const MOTION_ITEM_USE: i16 = 0xf04;
/// Rikimaru on the left, Ayame on the right, unrotated.
const ROOTS: [Vec3; 2] = [
    Vec3::new(-1100.0, 800.0, 0.0),
    Vec3::new(1100.0, 800.0, 0.0),
];
/// Looking at the origin.
const EYE: Vec3 = Vec3::new(0.0, 0.0, -4000.0);
/// Of `CharSelect::weapons`, on (character, part): Rikimaru's sword, Ayame's two short swords.
const WEAPON_PARTS: [(usize, usize, usize); 3] = [(0, 0, 13), (1, 1, 13), (1, 1, 14)];
/// The picked one's frame from which it holds the weapon.
const ARMED_FRAME: i16 = 24;
pub(crate) const MUSIC: usize = 13;
/// By character.
pub(crate) const SE_NAMES: [i16; 2] = [0x07, 0x08];
/// The player's swing.
const SE_SWING: i16 = 0x52;
const FADE_STEP: i16 = 8;
const TIMEOUT: u32 = 5000;

/// Rikimaru's and Ayame's models with their images, as MENU leaves them in VRAM for MAIN.
pub struct Players {
    /// Rikimaru, then Ayame.
    pub models: Vec<Model>,
    /// Both packs, Ayame's loaded over Rikimaru's; every textured polygon of `models` finds its
    /// image here.
    pub textures: Textures,
}

impl Players {
    pub fn new(vol: &mut Vol) -> io::Result<Self> {
        let mut tims = Vec::new();
        let mut models = Vec::new();
        for name in ["rikimaru", "ayame"] {
            for data in tim::tpd(&vol.read(&format!("{HUMAN}{name}.tpd"))?)? {
                tims.push(Tim::parse(data)?);
            }
            let path = format!("{HUMAN}{name}.mad");
            let model = vol.parse(&path, Model::parse)?;
            models.push((path, model));
        }
        let textures = Textures::new(tims, Vec::new());
        for (path, model) in &models {
            for (k, part) in model.parts.iter().enumerate() {
                if let Some(i) = textures.missing(&part.mesh) {
                    return Err(invalid(format!(
                        "{path}: part {k}, polygon {i}: no texture loaded there"
                    )));
                }
            }
        }
        Ok(Self {
            models: models.into_iter().map(|(_, model)| model).collect(),
            textures,
        })
    }
}

/// `ninja.tmd`, `kodati.tmd`, on `players`' images.
fn weapons(vol: &mut Vol, players: &Players) -> io::Result<[Mesh; 2]> {
    let [ninja, kodati] = ["ninja", "kodati"].map(|name| {
        let path = format!(r"{HUMAN}WEAPON\{name}.tmd");
        let mesh = vol.parse(&path, Mesh::parse)?;
        match players.textures.missing(&mesh) {
            Some(i) => Err(invalid(format!(
                "{path}: polygon {i}: no texture loaded there"
            ))),
            None => Ok(mesh),
        }
    });
    Ok([ninja?, kodati?])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// The screen is black until the music plays.
    Music,
    FadeIn,
    Active,
    /// The picked one's animation, then the fade out.
    Chosen,
    /// The fade out, then back.
    Back,
    Done,
}

impl State {
    /// Where a press counts; not `Done`: the screen has ended.
    fn takes_presses(self) -> bool {
        matches!(self, Self::FadeIn | Self::Active)
    }
}

/// What a field drew.
#[derive(Default)]
struct Drawn {
    sprites: Vec<Sprite>,
    fade: Option<i16>,
    /// The picked one holds the weapon.
    armed: bool,
}

pub struct CharSelect {
    video: Video,
    pub players: Players,
    /// `ninja.tmd`, `kodati.tmd`.
    pub weapons: [Mesh; 2],
    /// The background, the heading, the portrait; `Sprite::image` indexes them.
    images: Vec<Tim>,
    /// By character.
    tables: [Table; 2],
    default: Table,
    motions: [Motion; 2],
    /// The poses of `motions` at the previous tick's end.
    last_poses: [Pose; 2],
    state: State,
    level: i16,
    /// The character under the cursor; `None` once going back.
    picked: Option<usize>,
    /// Fields since the music started, from 0 again at a press.
    frame: u32,
    /// The portrait's pulse, 4096ths of a turn.
    pulse: i32,
    /// `None` — not read yet.
    prev: Option<u16>,
    /// `None` until the music plays: black.
    drawn: Option<Drawn>,
    sound: Sound,
}

impl CharSelect {
    /// In `save`'s language.
    pub fn new(data: &Data, save: &Save) -> io::Result<Self> {
        let mut vol = data.vol()?;
        let players = Players::new(&mut vol)?;
        let weapons = weapons(&mut vol, &players)?;
        let images = tim::arc_images(
            &mut vol,
            data.edition().by_language(save.language, ARCS, US_ARC),
            3,
        )?;
        let path = format!("{HUMAN}stage9.amd");
        let anims = vol.parse(&path, |anims| parse(anims, data.edition().video()))?;
        let exe = data.exe(Module::Menu)?;
        let table = |at| Ok::<_, io::Error>(Table::new(&motions(&exe, at)?, &[&anims]));
        let a = exe.addrs();
        let tables = [
            table(exe::table(
                a.char_sel_motion_table_0,
                "char_sel_motion_table_0",
            )?)?,
            table(exe::table(
                a.char_sel_motion_table_1,
                "char_sel_motion_table_1",
            )?)?,
        ];
        let default = table(a.menu_motion_default)?;
        let mut motions = [RIKIMARU, AYAME].map(|i| Motion::new(&players.models[i]));
        for (i, id) in [MOTION_ITEM_USE, MOTION_ARMED].into_iter().enumerate() {
            motions[i].play(id, &tables[i], &default);
            motions[i].frame = 0;
        }
        let last_poses = motions.each_ref().map(|motion| motion.pose.clone());
        let mut sound = sound::menu_sound(data, &mut vol, save)?;
        // The original loops it by the screen's state, 1 while fading in.
        sound.play_music(MUSIC, true);
        Ok(Self {
            video: data.edition().video(),
            players,
            weapons,
            images,
            tables,
            default,
            motions,
            last_poses,
            state: State::Music,
            level: FULL,
            picked: Some(RIKIMARU),
            frame: 0,
            pulse: 0,
            prev: None,
            drawn: None,
            sound,
        })
    }

    pub fn view() -> Mat4 {
        crate::view(EYE, Vec3::ZERO)
    }

    /// Part-to-world matrices of each model `t` of the way from the previous tick to the last
    /// field; none while black.
    pub fn parts(&self, t: f32) -> Vec<Vec<Mat4>> {
        if self.drawn.is_none() {
            return Vec::new();
        }
        (self.players.models.iter())
            .zip(self.last_poses.iter().zip(&self.motions))
            .zip(ROOTS)
            .map(|((model, (last, motion)), root)| {
                model.world(Mat4::from_translation(root), &last.lerp(&motion.pose, t))
            })
            .collect()
    }

    /// The weapons the last field drew, on `parts(t)`: of `weapons`, weapon-to-world.
    pub fn weapon_parts(&self, t: f32) -> Vec<(usize, Mat4)> {
        let (Some(drawn), Some(picked)) = (&self.drawn, self.picked) else {
            return Vec::new();
        };
        if !drawn.armed {
            return Vec::new();
        }
        let parts = self.parts(t);
        (WEAPON_PARTS.iter())
            .filter(|&&(_, chara, _)| chara == picked)
            .map(|&(weapon, chara, part)| (weapon, parts[chara][part]))
            .collect()
    }

    fn play(&mut self, chara: usize, id: i16) {
        self.motions[chara].play(id, &self.tables[chara], &self.default);
    }

    /// A field. `Some` — done: the character, `None` — back.
    fn field(&mut self, cur: u16) -> Option<Option<usize>> {
        if self.state == State::Music {
            self.sound.xa.field();
            if self.sound.xa.tell().is_some_and(|t| t > 0) {
                self.state = State::FadeIn;
            }
            return None;
        }
        self.frame += 1;
        for motion in &mut self.motions {
            motion.update(true);
            if motion.loops > 0 {
                motion.loops = -1;
            }
        }
        let sel = self.picked.expect("picked until done");
        let shown = &self.motions[sel];
        let armed =
            (self.state == State::Chosen) && ((shown.frame >= ARMED_FRAME) || (shown.loops < 0));
        if armed && (shown.frame == ARMED_FRAME) {
            self.sound.key_on(SE_SWING, sound::LOUD);
        }
        let c = rcos(self.pulse) + rsin(self.pulse * 3);
        self.pulse += 15;
        let level = ((c << 5 >> 12) - 128) as u8;
        let (x, flip) = match sel {
            RIKIMARU => (-1, 1.0),
            _ => (1, -1.0),
        };
        let portrait = &self.images[usize::from(PORTRAIT_IMAGE)];
        let (w, h) = (portrait.width as i32, portrait.height as i32);
        let half = self.video.half_lines();
        let sprites = vec![
            Sprite {
                scale: glam::Vec2::new(flip, 1.0),
                color: [level; 3],
                ..Sprite::new(
                    PORTRAIT_IMAGE,
                    IVec2::new(x * (160 - w / 2), h / 2 - half),
                    Blend::Add,
                )
            },
            Sprite::new(HEADING_IMAGE, IVec2::new(0, 24 - half), Blend::Add),
        ];
        let mut fade = None;
        match self.state {
            State::FadeIn => {
                self.level -= FADE_STEP;
                if self.level <= 0 {
                    self.state = State::Active;
                    self.level = 0;
                }
                fade = Some(self.level);
            }
            State::Chosen if self.motions[sel].loops != -1 => {}
            State::Chosen | State::Back => {
                self.level += FADE_STEP;
                if self.level >= FULL {
                    if self.state == State::Back {
                        self.picked = None;
                    }
                    self.state = State::Done;
                }
                fade = Some(self.level);
            }
            State::Active if self.frame >= TIMEOUT => self.state = State::Back,
            _ => {}
        }
        self.drawn = Some(Drawn {
            sprites,
            fade,
            armed,
        });
        let prev = self.prev.replace(cur);
        if (prev == Some(0)) && (cur != 0) && self.state.takes_presses() {
            self.press(cur);
        }
        (self.state == State::Done).then(|| {
            self.sound.xa_stop();
            self.picked
        })
    }

    /// A new press after the field's drawing.
    fn press(&mut self, pad: u16) {
        self.frame = 0;
        let Some(sel) = self.picked else {
            return;
        };
        let other = if sel == RIKIMARU { AYAME } else { RIKIMARU };
        match pad {
            PAD_TRIANGLE => self.state = State::Back,
            PAD_CROSS => {
                self.sound.key_on(SE_NAMES[sel], sound::LOUD);
                self.play(sel, MOTION_WEAPON_DRAW);
                self.level = 0;
                self.state = State::Chosen;
                self.play(other, MOTION_ITEM_USE);
            }
            // Towards the other's side: Ayame's is on the right.
            PAD_LEFT | PAD_RIGHT if (pad == PAD_RIGHT) == (other == AYAME) => {
                self.sound.key_on(sound::SE_MENU_SLIDE, sound::LOUD);
                self.play(sel, MOTION_ARMED);
                self.picked = Some(other);
                self.play(other, MOTION_ITEM_USE);
            }
            _ => {}
        }
    }
}

impl Screen for CharSelect {
    type Pick = Option<usize>;

    /// A tick with the buttons `cur`: two fields.
    fn frame(&mut self, cur: u16) -> Option<Option<usize>> {
        for (last, motion) in self.last_poses.iter_mut().zip(&self.motions) {
            last.clone_from(&motion.pose);
        }
        self.field(cur).or_else(|| self.field(cur))
    }

    /// The background, under the models (at 0x4E1, the farthest slot), centred: 240 rows of image
    /// in rows 8..248.
    fn patches(&self) -> Vec<Patch> {
        if self.drawn.is_none() {
            return Vec::new();
        }
        let image = &self.images[usize::from(BACKGROUND_IMAGE)];
        vec![Patch::full(BACKGROUND_IMAGE, image)]
    }

    fn sprites(&self) -> Vec<Sprite> {
        self.drawn
            .as_ref()
            .map_or_else(Vec::new, |d| d.sprites.clone())
    }

    fn fade(&self) -> f32 {
        (self.drawn.as_ref().and_then(|d| d.fade)).map_or(0.0, fade_share)
    }

    fn images(&self) -> &[Tim] {
        &self.images
    }

    fn sound(&mut self) -> &mut Sound {
        &mut self.sound
    }

    fn backs(&self) -> bool {
        self.state.takes_presses()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Faded in; Japan's is `jp::CharSelect`.
    fn shown() -> Option<CharSelect> {
        let data = crate::data::tests::data();
        if data.edition().japan() {
            return None;
        }
        let mut c = CharSelect::new(&data, &Save::default()).unwrap();
        while c.state == State::Music {
            assert!(!c.backs());
            assert_eq!(c.field(0), None);
            assert!(c.parts(1.0).is_empty());
        }
        for _ in 0..FULL / FADE_STEP {
            assert_eq!(c.field(0), None);
        }
        assert_eq!((c.state, c.level), (State::Active, 0));
        Some(c)
    }

    fn id(c: &CharSelect, chara: usize) -> Option<i16> {
        c.motions[chara].id
    }

    #[test]
    fn the_scene_loads_and_the_camera_looks_down_z() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut c) = shown() else { return };
        let background = &c.images[usize::from(BACKGROUND_IMAGE)];
        assert_eq!((background.width, background.height), (320, 240));
        assert_eq!(c.parts(1.0)[0].len(), c.players.models[0].parts.len());
        let before = c.parts(1.0);
        assert_eq!(Screen::frame(&mut c, PAD_RIGHT), None);
        let close = |a: &[Vec<Mat4>], b: &[Vec<Mat4>]| {
            (a.iter().flatten().zip(b.iter().flatten())).all(|(a, b)| a.abs_diff_eq(*b, 1e-2))
        };
        assert!(
            close(&c.parts(0.0), &before),
            "a tick starts at the last one's poses"
        );
        assert!(
            !close(&c.parts(1.0), &before),
            "and moves on with the new animations"
        );
        let view = CharSelect::view();
        assert!(
            view.transform_point3(ROOTS[0])
                .abs_diff_eq(Vec3::new(-1100.0, 800.0, 4000.0), 1e-3)
        );
    }

    #[test]
    fn ayame_is_picked_and_draws_her_swords() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut c) = shown() else { return };
        assert_eq!(
            (id(&c, 0), id(&c, 1)),
            (Some(MOTION_ITEM_USE), Some(MOTION_ARMED))
        );
        c.field(PAD_LEFT);
        assert_eq!(c.picked, Some(0), "← at Rikimaru keeps him");
        c.field(0);
        c.field(PAD_RIGHT);
        assert_eq!(c.picked, Some(1));
        assert_eq!(
            (id(&c, 0), id(&c, 1)),
            (Some(MOTION_ARMED), Some(MOTION_ITEM_USE))
        );
        c.field(0);
        c.field(PAD_CROSS);
        assert_eq!(c.state, State::Chosen);
        assert_eq!(
            (id(&c, 0), id(&c, 1)),
            (Some(MOTION_ITEM_USE), Some(MOTION_WEAPON_DRAW))
        );
        let mut fields = 0;
        let picked = loop {
            let frame = c.motions[1].frame;
            if let Some(picked) = c.field(0) {
                break picked;
            }
            fields += 1;
            let armed = c.weapon_parts(1.0);
            match (c.motions[1].frame >= ARMED_FRAME) || (c.motions[1].loops < 0) {
                true => {
                    assert_eq!(armed.iter().map(|w| w.0).collect::<Vec<_>>(), [1, 1]);
                    let parts = c.parts(1.0);
                    assert_eq!(armed[1].1, parts[1][14]);
                }
                false => assert!(armed.is_empty(), "frame {frame}"),
            }
        };
        assert_eq!(picked, Some(1));
        assert!(
            fields > usize::from(ARMED_FRAME.unsigned_abs()) + 16,
            "{fields} fields"
        );
        assert_eq!(c.motions[1].loops, -1, "the animation played to its end");
    }

    #[test]
    fn triangle_or_the_timeout_go_back() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut c) = shown() else { return };
        assert!(c.backs());
        c.field(PAD_TRIANGLE);
        assert!(!c.backs(), "the fade out takes no presses");
        let fields = (0..).find(|_| c.field(0).is_some()).unwrap();
        assert_eq!((fields, c.picked), (FULL / FADE_STEP - 1, None));
        let Some(mut c) = shown() else { return };
        let fields = (0..).find(|_| c.field(0).is_some()).unwrap() as u32;
        assert_eq!(c.picked, None);
        assert_eq!(
            fields,
            TIMEOUT - 1,
            "from the last press, also the fade in's fields"
        );
    }

    #[test]
    fn a_press_on_the_last_field_of_the_fade_keeps_the_pick() {
        if crate::data::tests::no_data() {
            return;
        }
        let Some(mut c) = shown() else { return };
        c.field(PAD_CROSS);
        while (c.state != State::Chosen)
            || (c.motions[0].loops != -1)
            || (c.level < FULL - FADE_STEP)
        {
            assert_eq!(c.field(0), None);
        }
        assert_eq!(c.field(PAD_RIGHT), Some(Some(0)), "Rikimaru stays picked");
    }
}
