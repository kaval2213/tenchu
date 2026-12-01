//! Mechanisms of a stage: doors that swing open and pits whose leaves drop open from a touch, and
//! the ones that only set off effects (sparks, blasts, splashes, weather, sprites, sounds).

use std::io;
use std::sync::Arc;

use glam::{IVec3, Mat4, Vec3};

use crate::area::{Area, Probe};
use crate::collision::{Collisions, Kind, Owner};
use crate::edition::Edition;
use crate::effect::{Blend, Effects, Images, Spray, Sprite};
use crate::exe::Exe;
use crate::rand::Rand;
use crate::sound::{SE_BLAST, SE_DOOR, SE_SPARK, SE_STAGE};
use crate::tmd::Mesh;
use crate::vol::invalid;

/// The EXE's door and pit types: `{ part[2] (index in `models.arc`, −1 — none), size }` × 11 doors,
/// × 3 pits (Japan's × 2).
const DOOR_TYPES: usize = 11;
const PIT_TYPES: usize = 3;
const JP_PIT_TYPES: usize = 2;
/// The `type` of a `CON_MISC` record.
const MISC_BLAST: i32 = 0;
const MISC_DOOR: i32 = 1;
const MISC_PIT: i32 = 2;
const MISC_WEATHER: i32 = 3;
const MISC_SPRITE: i32 = 4;
pub(crate) const MISC_SCROLL: i32 = 5;
const MISC_SPARK: i32 = 6;
const MISC_SOUND: i32 = 7;
/// Image and `scale` of each sprite kind.
const SPRITES: [(u8, i32); 2] = [(53, 0x2000), (54, 0x1000)];
const JP_SPRITES: [(u8, i32); 2] = [(22, 0x2000), (23, 0x1000)];
/// Japan's rain: drops (image 24) round the mechanism, each falling this much a tick and, once
/// below it, again up to 10000 off on X and Z and 5000..9999 above.
const RAIN_DROPS: usize = 50;
const RAIN_IMAGE: u8 = 24;
const RAIN_SPEED: i16 = 100;
/// Farther than this from the view's target (Japan's: from the eye) on any axis, a mechanism sleeps
/// (checked every 10 ticks).
const AWAKE_RANGE: i32 = 15000;
/// A door stops once this open.
const DOOR_OPEN: i32 = 0x3c0;
const DOOR_SPEED: i32 = 0x40;
/// A pit's leaves drop this much a tick, until down.
const PIT_SPEED: i32 = 0xaa;
const PIT_OPEN: i32 = 0x400;
pub(crate) const MODELS_ARC: &str = r"IMAGE\models.arc";

/// The leaves of a door or pit type and its size.
pub struct MiscModel {
    pub leaves: [Option<Arc<Mesh>>; 2],
    pub size: i32,
}

/// What each kind keeps.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Of `Misc::doors[kind]`; swinging open by `speed` a tick.
    Door {
        kind: usize,
        swinging: bool,
        speed: i32,
    },
    /// Of `Misc::pits[kind]`.
    Pit { kind: usize, phase: Pit },
    /// A flickering flare of `size`, sparks every 16 ticks.
    Spark { size: i32 },
    /// The sound `SE_STAGE + se` in tick `next`, the next `min..max` ticks later.
    Sound {
        se: i16,
        next: u32,
        min: i16,
        max: i16,
    },
    /// A weather particle every 4 ticks round the view's target.
    Weather,
    /// Japan's weather: `drops` off the mechanism.
    Rain { drops: Box<[[i16; 3]; RAIN_DROPS]> },
    /// An explosion in `timer` ticks.
    Blast { timer: i32 },
    /// Splashes within `±w` × `±h` across.
    Splash { w: i32, h: i32 },
    /// Of `Misc::sprites`.
    Sprite { kind: usize },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pit {
    Closed,
    Opening,
    Open,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mechanism {
    /// The root's place.
    pub pos: IVec3,
    /// The root's turn, in 4096ths.
    pub rot_y: i32,
    /// Far from the view's target, without a box.
    pub asleep: bool,
    /// Of each leaf, in 4096ths.
    pub angle: i32,
    pub state: State,
}

pub struct Misc {
    /// The stage's mechanisms in the original's order: `Owner::Misc(i)` is `list[i]`'s box.
    pub list: Vec<Mechanism>,
    pub doors: Vec<MiscModel>,
    pub pits: Vec<MiscModel>,
    pub jp: bool,
}

impl Misc {
    /// Of the stage's `CON_MISC` records (`[type, x, y, z, a, b, c]`) but the scrolls (the original
    /// keeps no slot for them, `Game::new`). `models` — the entries of `models.arc`.
    pub fn new(exe: &Exe, models: &[&[u8]], records: &[[i32; 7]]) -> io::Result<Self> {
        // −1 — none.
        let mesh = |k: u32| -> io::Result<Option<Arc<Mesh>>> {
            (k != u32::MAX)
                .then(|| arc_model(models, k as usize).map(Arc::new))
                .transpose()
        };
        let table = |table: u32, types: usize| -> io::Result<Vec<MiscModel>> {
            (0..types as u32)
                .map(|i| {
                    let at = table + 0xc * i;
                    Ok(MiscModel {
                        leaves: [mesh(exe.u32(at)?)?, mesh(exe.u32(at + 4)?)?],
                        size: exe.i16(at + 8)?.into(),
                    })
                })
                .collect()
        };
        let (doors, pits) = (
            table(exe.addrs().misc_door_models, DOOR_TYPES)?,
            table(
                exe.addrs().misc_pit_models,
                match exe.edition() {
                    Edition::Eu | Edition::Us => PIT_TYPES,
                    Edition::Jp | Edition::Jp1 => JP_PIT_TYPES,
                },
            )?,
        );
        let jp = exe.edition().japan();
        let list = records
            .iter()
            .filter_map(|&[kind, x, y, z, a, b, c]| {
                // An unknown type is type 0.
                let of = |k: i32, types: usize| {
                    usize::try_from(k).ok().filter(|&k| k < types).unwrap_or(0)
                };
                let (state, rot_y) = match kind {
                    MISC_DOOR => {
                        let door = State::Door {
                            kind: of(b, doors.len()),
                            swinging: false,
                            speed: 0,
                        };
                        (door, a)
                    }
                    MISC_PIT => {
                        let pit = State::Pit {
                            kind: of(b, pits.len()),
                            phase: Pit::Closed,
                        };
                        (pit, a)
                    }
                    MISC_BLAST if (a == 0) || jp => (State::Blast { timer: 10 }, 0),
                    MISC_BLAST => (State::Splash { w: b, h: c }, 0),
                    // The original leaves the drops as the heap had them.
                    MISC_WEATHER if jp => (
                        State::Rain {
                            drops: Box::new([[0; 3]; RAIN_DROPS]),
                        },
                        0,
                    ),
                    MISC_WEATHER => (State::Weather, 0),
                    MISC_SPRITE => (
                        State::Sprite {
                            kind: of(a, SPRITES.len()),
                        },
                        0,
                    ),
                    // Japan's: "undefined effect", no slot.
                    MISC_SPARK | MISC_SOUND if jp => return None,
                    MISC_SPARK => (State::Spark { size: a }, 0),
                    // The original's first `next` is the tick count at the stage load, which the
                    // event load then zeroes.
                    MISC_SOUND => {
                        let sound = State::Sound {
                            se: (a as u8).into(),
                            next: 0,
                            min: b as i16,
                            max: c as i16,
                        };
                        (sound, 0)
                    }
                    _ => return None,
                };
                Some(Mechanism {
                    pos: IVec3::new(x, y, z),
                    rot_y,
                    asleep: true,
                    angle: 0,
                    state,
                })
            })
            .collect();
        Ok(Self {
            list,
            doors,
            pits,
            jp,
        })
    }

    /// Image and `scale` of each sprite kind.
    pub(crate) fn sprites(jp: bool) -> [(u8, i32); 2] {
        match jp {
            false => SPRITES,
            true => JP_SPRITES,
        }
    }

    /// The type of door or pit `m`.
    pub fn model(&self, m: &Mechanism) -> Option<&MiscModel> {
        match m.state {
            State::Door { kind, .. } => Some(&self.doors[kind]),
            State::Pit { kind, .. } => Some(&self.pits[kind]),
            _ => None,
        }
    }

    /// In tick `frame` with the view from `eye` at `target`: every 10 ticks the mechanisms near
    /// `target` (Japan's: near `eye`) wake (doors and pits with a box), the far ones sleep; the
    /// awake doors and pits move (`fx` — the others). The sounds asked for at places, in order.
    pub fn update(
        &mut self,
        frame: u32,
        (eye, target): (Vec3, Vec3),
        collisions: &mut Collisions,
    ) -> Vec<(i16, IVec3)> {
        let mut sounds = Vec::new();
        if frame.is_multiple_of(10) {
            let target = if self.jp { eye } else { target }.as_ivec3();
            for i in 0..self.list.len() {
                let near = (target - self.list[i].pos)
                    .abs()
                    .cmplt(IVec3::splat(AWAKE_RANGE))
                    .all();
                let size = self.model(&self.list[i]).map(|m| m.size);
                let m = &mut self.list[i];
                if near && m.asleep {
                    m.asleep = false;
                    let Some(size) = size else {
                        continue;
                    };
                    let c = collisions.regist(Owner::Misc(i));
                    let c = &mut collisions[c];
                    c.kind = Kind::PASS;
                    match m.state {
                        State::Door { .. } => {
                            // On waking: closed again, but `swinging` and `speed` stay.
                            c.ofs = IVec3::new(0, -size / 2, 0);
                            c.size = IVec3::new(size / 3 * 2, size, size / 3 * 2);
                            m.angle = 0;
                        }
                        State::Pit { .. } if self.jp => {
                            c.ofs = IVec3::new(0, -size, 0);
                            c.size = IVec3::splat(size);
                        }
                        State::Pit { .. } => {
                            c.ofs = IVec3::ZERO;
                            c.size = IVec3::new(size, size / 3 * 2, size / 3 * 2);
                        }
                        _ => unreachable!("only doors and pits have a size"),
                    }
                } else if (!near) && (!m.asleep) {
                    if size.is_some() {
                        collisions.delete(Owner::Misc(i));
                    }
                    m.asleep = true;
                }
            }
        }
        for (i, m) in self.list.iter_mut().enumerate() {
            if m.asleep {
                continue;
            }
            match &mut m.state {
                State::Door {
                    swinging: swinging @ true,
                    speed,
                    ..
                } => {
                    if m.angle.abs() < DOOR_OPEN {
                        m.angle += *speed;
                    } else {
                        *swinging = false;
                    }
                }
                State::Pit {
                    phase: phase @ Pit::Opening,
                    ..
                } => {
                    m.angle += PIT_SPEED;
                    if m.angle >= PIT_OPEN {
                        m.angle = PIT_OPEN;
                        *phase = Pit::Open;
                    }
                }
                State::Pit {
                    phase: Pit::Open, ..
                }
                | State::Spark { .. }
                | State::Sound { .. }
                | State::Weather
                | State::Rain { .. }
                | State::Blast { .. }
                | State::Splash { .. }
                | State::Sprite { .. } => {}
                State::Door { .. }
                | State::Pit {
                    phase: Pit::Closed, ..
                } => {
                    let Some(delta) = touched(collisions, i) else {
                        continue;
                    };
                    if m.angle == 0 {
                        sounds.push((SE_DOOR, m.pos));
                    }
                    match &mut m.state {
                        State::Door {
                            swinging, speed, ..
                        } => {
                            // The original's arctangent from the root: on x and z the same as from
                            // the box's centre.
                            let side = (delta.z as f32).atan2(delta.x as f32) * 2048.0
                                / std::f32::consts::PI;
                            let side = (side as i32 + m.rot_y).rem_euclid(4096);
                            *speed = if side > 2048 { -DOOR_SPEED } else { DOOR_SPEED };
                            *swinging = true;
                        }
                        State::Pit { phase, .. } => *phase = Pit::Opening,
                        _ => unreachable!("only doors and pits are touched"),
                    }
                }
            }
        }
        sounds
    }

    /// A tick of the awake mechanisms that set off effects, in tick `frame` with the view at
    /// `target`; doors and pits draw nothing from `rand`, so these may go after them. The sounds
    /// asked for at places, in order.
    pub fn fx(
        &mut self,
        frame: u32,
        target: Vec3,
        area: &Area,
        effects: &mut Effects,
        probe: &mut Probe,
        rand: &mut Rand,
    ) -> Vec<(i16, IVec3)> {
        let mut sounds = Vec::new();
        let target = target.as_ivec3();
        for m in self.list.iter_mut().filter(|m| !m.asleep) {
            let pos = m.pos;
            match &mut m.state {
                State::Spark { size } => {
                    let image = Images::EU.flare[frame as usize % 4];
                    let c = (rand.rand() % 100 + 100) as u8;
                    (effects.sprites).push(Sprite::sort_3d(
                        image,
                        (pos, pos),
                        *size,
                        c,
                        Blend::Add,
                        false,
                    ));
                    if frame.is_multiple_of(16) {
                        let spray = Spray {
                            vel: [0, -60, 0],
                            spread: 100,
                            n: 10,
                            life: 30,
                            color: 0x64_643c,
                        };
                        effects.spray(pos, &spray, rand);
                    }
                    if frame.is_multiple_of(79) {
                        sounds.push((SE_SPARK, pos));
                    }
                }
                State::Sound { se, next, min, max } => {
                    if *next <= frame {
                        sounds.push((SE_STAGE + *se, pos));
                        *next = frame.wrapping_add_signed(rand.range((*min).into(), (*max).into()));
                    }
                }
                State::Weather => {
                    if frame.is_multiple_of(4) {
                        let vel = [
                            rand.rand() % 20 - 10,
                            rand.rand() % 50 + 50,
                            rand.rand() % 20 - 10,
                        ];
                        let x = target.x - (3000 - rand.rand() % 6000);
                        let y = target.y - (6000 - rand.rand() % 3000);
                        let z = target.z - (3000 - rand.rand() % 6000);
                        effects.weather(IVec3::new(x, y, z), vel.map(|v| v as i16), area, probe);
                    }
                }
                State::Blast { timer } => {
                    *timer -= 1;
                    if *timer <= 0 {
                        effects.explosion(pos, [0, -35, 0], rand);
                        effects.explosion_smoke(pos, [75, 180, 75], 10, rand);
                        effects.smoke(pos, [0, -200, 0], 20, 6, rand);
                        *timer = rand.rand() % 150;
                        sounds.push((SE_BLAST, pos));
                    }
                }
                State::Splash { w, h } => {
                    let x = pos.x + rand.pm(*w);
                    let z = pos.z + rand.pm(*h);
                    if frame.is_multiple_of(2) {
                        effects.smoke(IVec3::new(x, pos.y + 2000, z), [0, -400, 0], 1, 1, rand);
                        effects.splash(IVec3::new(x, pos.y, z), 0x4000, 0x2000, 10);
                    }
                }
                State::Rain { drops } => {
                    for d in drops.iter_mut() {
                        let falling = d[1] <= 0;
                        if !falling {
                            *d = [
                                (rand.rand() % 20000 - 10000) as i16,
                                (-5000 - rand.rand() % 5000) as i16,
                                (rand.rand() % 20000 - 10000) as i16,
                            ];
                        }
                        let at = pos + IVec3::from_array(d.map(i32::from));
                        let last =
                            at - IVec3::new(0, i32::from(RAIN_SPEED) * i32::from(falling), 0);
                        (effects.sprites).push(Sprite::sort_3d(
                            RAIN_IMAGE,
                            (last, at),
                            0x1000,
                            0x80,
                            Blend::Add,
                            true,
                        ));
                        d[1] += RAIN_SPEED;
                    }
                }
                State::Sprite { kind } => {
                    let (image, scale) = Self::sprites(self.jp)[*kind];
                    let c = (rand.rand() % 60 + 98) as u8;
                    (effects.sprites).push(Sprite::sprite_draw(
                        image,
                        (pos, pos),
                        scale,
                        0,
                        c,
                        Blend::Add,
                    ));
                }
                State::Door { .. } | State::Pit { .. } => {}
            }
        }
        sounds
    }

    /// The awake mechanisms' leaves: mesh and world matrix.
    pub fn leaves(&self) -> impl Iterator<Item = (&Arc<Mesh>, Mat4)> {
        let shown = self.list.iter().filter(|m| !m.asleep);
        shown
            .filter_map(|m| Some((m, self.model(m)?)))
            .flat_map(|(m, model)| {
                let root = Mat4::from_translation(m.pos.as_vec3())
                    * Mat4::from_rotation_y(crate::angle(m.rot_y));
                let (w, turn): (i32, fn(f32) -> Mat4) = match m.state {
                    State::Door { .. } => (
                        model.size - model.size * m.angle.abs() / 10240,
                        Mat4::from_rotation_y,
                    ),
                    _ => (model.size, Mat4::from_rotation_z),
                };
                model
                    .leaves
                    .iter()
                    .zip([-1, 1])
                    .filter_map(move |(leaf, sign)| {
                        let leaf = leaf.as_ref()?;
                        let at = Mat4::from_translation(Vec3::new((sign * w) as f32, 0.0, 0.0))
                            * turn(crate::angle(-sign * m.angle));
                        Some((leaf, root * at))
                    })
            })
    }
}

/// Entry `k` of `models.arc` (`models`).
pub(crate) fn arc_model(models: &[&[u8]], k: usize) -> io::Result<Mesh> {
    let data = (models.get(k)).ok_or_else(|| invalid(format!("{MODELS_ARC}: no model {k}")))?;
    Mesh::parse(data).map_err(|e| invalid(format!("{MODELS_ARC} #{k}: {e}")))
}

/// The relative centre of the first box that touched mechanism `i`'s, unless another mechanism's.
fn touched(collisions: &mut Collisions, i: usize) -> Option<IVec3> {
    let c = collisions.find(Owner::Misc(i))?;
    if !collisions[c].hit() {
        return None;
    }
    let (other, delta) = collisions.next(c, None)?;
    (!matches!(collisions[other].owner, Owner::Misc(_))).then_some(delta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exe::tests::main_exe;
    use crate::stage::{Map, Stage};
    use crate::vol::Vol;
    use crate::vol::tests::vol;

    fn misc(vol: &mut Vol, records: &[[i32; 7]]) -> Misc {
        let arc = vol.read(MODELS_ARC).unwrap();
        Misc::new(&main_exe(), &crate::tim::arc(&arc).unwrap(), records).unwrap()
    }

    /// The doors and pits of every stage, with their leaves' images among the stage's, except in
    /// `cave2`: partly nothing where 10 polygons of each leaf of door types 1 and 2 and 2 of each
    /// pit leaf sample (`cave` has them) — they sample their page.
    #[test]
    fn every_stage_has_its_mechanisms_images() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let mut counts = Vec::new();
        let edition = vol.edition();
        let eu_us = matches!(edition, Edition::Eu | Edition::Us);
        for &stage in edition.stages() {
            let info = stage.info(edition);
            let stage = Map::load(&mut vol, stage, 0).unwrap();
            let misc = misc(&mut vol, &stage.misc);
            for m in &misc.list {
                for leaf in misc.model(m).iter().flat_map(|m| m.leaves.iter().flatten()) {
                    let pages = (leaf.polygons.iter())
                        .filter(|p| p.texture.is_some())
                        .map(|p| stage.textures.resolve(p).expect("on a loaded page").0)
                        .filter(|&key| stage.textures.whole_page(key))
                        .count();
                    let expected = match (info.dir, m.state.clone()) {
                        ("cave2", State::Door { kind: 1 | 2, .. }) if eu_us => 10,
                        ("cave2", State::Pit { .. }) if eu_us => 2,
                        _ => 0,
                    };
                    assert_eq!(pages, expected, "{}: {m:?}", info.dir);
                }
            }
            let count = |f: fn(&State) -> bool| misc.list.iter().filter(|m| f(&m.state)).count();
            counts.push((
                count(|s| matches!(s, State::Door { .. })),
                count(|s| matches!(s, State::Pit { .. })),
                count(|s| matches!(s, State::Sound { .. })),
                count(|s| matches!(s, State::Sprite { .. })),
                count(|s| {
                    matches!(
                        s,
                        State::Weather
                            | State::Rain { .. }
                            | State::Blast { .. }
                            | State::Splash { .. }
                            | State::Spark { .. }
                    )
                }),
            ));
        }
        // Doors, pits, sounds, sprites, the rest (`STAGE.CON`): Japan's stages have no sounds.
        let expected: &[_] = match edition {
            Edition::Eu | Edition::Us => &[
                (5, 0, 0, 0, 0),
                (0, 0, 16, 22, 0),
                (9, 4, 32, 22, 0),
                (12, 0, 33, 39, 0),
                (0, 0, 13, 21, 0),
                (12, 5, 24, 0, 0),
                (1, 2, 15, 0, 0),
                (3, 0, 31, 11, 17),
                (0, 0, 0, 0, 0),
                (1, 0, 33, 0, 29),
                (0, 0, 1, 26, 14),
            ],
            Edition::Jp | Edition::Jp1 => &[
                (5, 0, 0, 0, 0),
                (0, 0, 0, 22, 0),
                (9, 5, 0, 22, 0),
                (12, 0, 0, 39, 0),
                (0, 0, 0, 21, 0),
                (12, 5, 0, 0, 0),
                (1, 1, 0, 0, 0),
                (3, 0, 0, 24, 17),
                (0, 0, 0, 0, 0),
            ],
        };
        assert_eq!(counts, expected);
    }

    /// Sparks and splashes (`sekisho` only — not on Japan's disc): a spark's
    /// flare draws `rand` each tick, its sparks fly each 16th; a splash picks its point each tick,
    /// splashes on even ones, smoke 2000 below.
    #[test]
    fn sparks_and_splashes_go_off_as_in_c() {
        if crate::data::tests::no_data() {
            return;
        }
        if !vol().edition().stages().contains(&Stage::Sekisho) {
            return;
        }
        let mechanism = |state| Mechanism {
            pos: IVec3::new(1000, 0, 2000),
            rot_y: 0,
            asleep: false,
            angle: 0,
            state,
        };
        let sekisho = Stage::Sekisho.info(Edition::Eu);
        let area = Area::parse(
            &vol().read(&sekisho.path("STAGE.ACM")).unwrap(),
            Edition::Eu,
        )
        .unwrap();
        let tick = |state, frame| {
            let mut misc = Misc {
                list: vec![mechanism(state)],
                doors: Vec::new(),
                pits: Vec::new(),
                jp: false,
            };
            let (mut effects, mut probe, mut rand) =
                (Effects::default(), Probe::default(), Rand { seed: 7 });
            misc.fx(
                frame,
                Vec3::ZERO,
                &area,
                &mut effects,
                &mut probe,
                &mut rand,
            );
            (effects, rand)
        };
        let spark = State::Spark { size: 24000 };
        let spray = Spray {
            vel: [0, -60, 0],
            spread: 100,
            n: 10,
            life: 30,
            color: 0x64_643c,
        };
        let mut rand = Rand { seed: 7 };
        rand.rand();
        let after_flare = rand.clone();
        let (effects, r) = tick(spark.clone(), 15);
        assert_eq!(
            (effects.slots, r.seed),
            (Effects::default().slots, after_flare.seed)
        );
        let mut expected = Effects::default();
        expected.spray(IVec3::new(1000, 0, 2000), &spray, &mut rand);
        let (effects, r) = tick(spark, 16);
        assert_eq!((effects.slots, r.seed), (expected.slots, rand.seed));

        let splash = State::Splash { w: 500, h: 300 };
        let mut rand = Rand { seed: 7 };
        let (x, z) = (1000 + rand.pm(500), 2000 + rand.pm(300));
        let after_point = rand.clone();
        let (effects, r) = tick(splash.clone(), 1);
        assert_eq!(
            (effects.slots, r.seed),
            (Effects::default().slots, after_point.seed)
        );
        let mut expected = Effects::default();
        expected.smoke(IVec3::new(x, 2000, z), [0, -400, 0], 1, 1, &mut rand);
        expected.splash(IVec3::new(x, 0, z), 0x4000, 0x2000, 10);
        let (effects, r) = tick(splash, 2);
        assert_eq!((effects.slots, r.seed), (expected.slots, rand.seed));
    }

    /// A pit of `cave` wakes near the view with its box, a character's box touching it drops the
    /// leaves open in 7 ticks; another mechanism's box does not.
    #[test]
    fn a_pit_drops_open_from_a_touch() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let stage = Map::load(&mut vol, Stage::Cave, 0).unwrap();
        let mut misc = misc(&mut vol, &stage.misc);
        let pit = (misc.list.iter())
            .find(|m| matches!(m.state, State::Pit { .. }))
            .unwrap();
        let State::Pit { kind, .. } = pit.state else {
            unreachable!()
        };
        misc.list = vec![pit.clone()];
        let pit = |phase| State::Pit { kind, phase };
        let i = 0;
        let at = misc.list[i].pos;
        let size = misc.model(&misc.list[i]).unwrap().size;
        let mut collisions = Collisions::default();
        let tick = |misc: &mut Misc, collisions: &mut Collisions, frame, toucher: Option<Owner>| {
            if let Some(owner) = toucher {
                let c = collisions.regist(owner);
                collisions[c].size = IVec3::splat(100);
            }
            let centres: Vec<_> = collisions
                .iter()
                .map(|c| match c.owner {
                    Owner::Misc(j) if j == i => misc.list[j].pos + c.ofs,
                    _ => at,
                })
                .collect();
            collisions.update(&centres);
            misc.update(frame, (at.as_vec3(), at.as_vec3()), collisions);
        };
        tick(&mut misc, &mut collisions, 10, None);
        let c = collisions.find(Owner::Misc(i)).unwrap();
        let (ofs, sides) = match misc.jp {
            false => (IVec3::ZERO, IVec3::new(size, size / 3 * 2, size / 3 * 2)),
            true => (IVec3::new(0, -size, 0), IVec3::splat(size)),
        };
        assert_eq!(
            (collisions[c].ofs, collisions[c].size, collisions[c].kind),
            (ofs, sides, Kind::PASS)
        );
        // Another mechanism's box (`owner == 2`) leaves it closed.
        tick(&mut misc, &mut collisions, 11, Some(Owner::Misc(i + 1)));
        assert_eq!(misc.list[i].state, pit(Pit::Closed));
        collisions.delete(Owner::Misc(i + 1));
        tick(&mut misc, &mut collisions, 12, Some(Owner::body(0)));
        assert_eq!(misc.list[i].state, pit(Pit::Opening));
        let mut angles = Vec::new();
        for frame in 13..21 {
            tick(&mut misc, &mut collisions, frame, None);
            angles.push((misc.list[i].angle, misc.list[i].state.clone()));
        }
        let opening = |a| (a, pit(Pit::Opening));
        let open = (PIT_OPEN, pit(Pit::Open));
        assert_eq!(
            angles,
            [
                opening(0xaa),
                opening(0x154),
                opening(0x1fe),
                opening(0x2a8),
                opening(0x352),
                opening(0x3fc),
                open.clone(),
                open,
            ]
        );
        assert_eq!(
            misc.leaves().count(),
            1 + usize::from(misc.model(&misc.list[i]).unwrap().leaves[1].is_some())
        );
    }

    /// A door of `akindo` touched for 3 ticks swings on until open.
    #[test]
    fn a_door_swings_on_until_open() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let stage = Map::load(&mut vol, Stage::Akindo, 0).unwrap();
        let mut misc = misc(&mut vol, &stage.misc);
        let door = (misc.list.iter())
            .find(|m| matches!(m.state, State::Door { .. }))
            .unwrap();
        misc.list = vec![door.clone()];
        let at = misc.list[0].pos;
        let mut collisions = Collisions::default();
        let mut angles = Vec::new();
        for frame in 10..20 {
            if frame == 11 {
                let c = collisions.regist(Owner::body(0));
                collisions[c].size = IVec3::splat(100);
            }
            if frame == 14 {
                collisions.delete(Owner::body(0));
            }
            let centres: Vec<_> = collisions
                .iter()
                .map(|c| match c.owner {
                    Owner::Misc(_) => at + c.ofs,
                    _ => at + IVec3::new(50, 0, 0),
                })
                .collect();
            collisions.update(&centres);
            misc.update(frame, (at.as_vec3(), at.as_vec3()), &mut collisions);
            angles.push(misc.list[0].angle.abs());
        }
        assert_eq!(
            angles,
            [0, 0, 0x40, 0x80, 0xc0, 0x100, 0x140, 0x180, 0x1c0, 0x200]
        );
    }

    /// Japan's rain: drops start as zeros, fall a tick, then each gets a new place by 3 `rand`s and
    /// falls on; every drop is drawn each tick.
    #[test]
    fn japan_s_rain_falls_and_starts_over_by_rand() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut misc = Misc {
            list: vec![Mechanism {
                pos: IVec3::new(1000, 0, 2000),
                rot_y: 0,
                asleep: false,
                angle: 0,
                state: State::Rain {
                    drops: Box::new([[0; 3]; RAIN_DROPS]),
                },
            }],
            doors: Vec::new(),
            pits: Vec::new(),
            jp: true,
        };
        let edition = vol().edition();
        let akindo = Stage::Akindo.info(edition).path("STAGE.ACM");
        let area = Area::parse(&vol().read(&akindo).unwrap(), edition).unwrap();
        let (mut effects, mut probe, mut rand) =
            (Effects::default(), Probe::default(), Rand { seed: 7 });
        let mut tick = |rand: &mut Rand, effects: &mut Effects| {
            misc.fx(0, Vec3::ZERO, &area, effects, &mut probe, rand);
            let State::Rain { drops } = &misc.list[0].state else {
                unreachable!()
            };
            **drops
        };
        let drops = tick(&mut rand, &mut effects);
        assert_eq!((drops, rand.seed), ([[0, 100, 0]; RAIN_DROPS], 7));
        let mut expected = Rand { seed: 7 };
        let drops = tick(&mut rand, &mut effects);
        for d in drops {
            let x = (expected.rand() % 20000 - 10000) as i16;
            let y = (-5000 - expected.rand() % 5000) as i16;
            let z = (expected.rand() % 20000 - 10000) as i16;
            assert_eq!(d, [x, y + 100, z]);
        }
        assert_eq!(rand.seed, expected.seed);
        assert_eq!(effects.sprites.len(), 2 * RAIN_DROPS);
    }
}
