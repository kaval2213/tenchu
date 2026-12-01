//! Effects: the pool and each kind's tick, in the original's integers so that the state and the
//! `rand` calls stay the original's. The window draws them.

use glam::{EulerRot, IVec3, Mat4, Vec2, Vec3};

use crate::ONE;
use crate::area::{Area, FIRST, FloorBox, Probe, vec_length};
use crate::edition::Edition;
use crate::rand::Rand;
use crate::sound::{SE_BLOOD, SE_HIT_HARD};
use crate::tim::{Pixels, Tim};

pub const MAX: usize = 200;
/// The sparks of an explosion and of a hook that has caught.
pub(crate) const YELLOW: u32 = 0xFFFF00;
/// The sparks a drop of blood leaves.
const RED: u32 = 0x7F1017;

/// What a sprite is placed in: the world, a character's model (by `Human::id`) or its part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    World,
    Model { human: usize },
    Part { human: usize, part: usize },
}

/// A square flying with gravity for `timer` ticks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spark {
    pub pos: IVec3,
    pub vel: [i16; 3],
    /// R, G, B.
    pub color: [u8; 3],
    pub timer: u8,
}

/// A puff of `Images::smoke[img]` (1 — dust) that grows on each turn (`timer == next`) and fades.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Smoke {
    pub pos: IVec3,
    pub vel: [i16; 3],
    pub rotate: i32,
    pub scale: i32,
    pub timer: u8,
    pub next: u8,
    pub img: u8,
}

/// `Images::fade[img]` over `len` ticks from `scale0` and `color0` to `scale1` and `color1`,
/// turning by `drot`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fade {
    pub pos: IVec3,
    pub at: At,
    /// R, G, B.
    pub color0: [u8; 3],
    pub color1: [u8; 3],
    pub scale0: i16,
    pub scale1: i16,
    pub rot: i16,
    pub drot: i16,
    pub img: u8,
    pub t: u8,
    pub len: u8,
}

/// `Images::flare[t % 4]` white for `t` ticks, then fading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flare {
    pub pos: IVec3,
    pub at: At,
    pub size: i16,
    pub t: i16,
    pub fading: bool,
}

/// An explosion or its smoke, a sprite moving at `vel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Boom {
    pub pos: IVec3,
    pub vel: [i16; 3],
    pub rot: i32,
    pub scale: i32,
    pub timer: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Burst {
    /// `Images::explosion[0]`.
    Grow,
    /// `Images::explosion[1]`, then it fades.
    Burst,
    Fade,
}

/// The rope flies `from` → `to` in `len` ticks (`t` — 4096ths of the way), then straightens for 5
/// from `ctrl` to `mid`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    pub from: IVec3,
    pub to: IVec3,
    pub ctrl: IVec3,
    pub mid: IVec3,
    pub t: i16,
    pub len: i16,
    pub straighten: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BloodState {
    Fall,
    Spread,
    Lie,
    Fade,
}

/// A drop falling to the floor (`floor` — `Area::floor_at`'s cache), spreading on it, lying and
/// fading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blood {
    pub floor: Option<FloorBox>,
    pub pos: IVec3,
    pub size: i32,
    pub rot: i32,
    pub timer: i16,
    pub vel: [i16; 3],
    pub bright: i16,
    /// `Images::blood[2 img]` added and `[2 img + 1]` subtracted; 2 more — sunk where there is no
    /// floor.
    pub img: u8,
    pub state: BloodState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplashState {
    /// Sprays sparks, then as `Rise`.
    Start,
    Rise,
    Fall,
}

/// `Images::splash` of `(w, h)` · 300 / z rising for `len` ticks, then falling for `len`; still
/// while too near the eye.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Splash {
    pub pos: IVec3,
    pub w: i16,
    pub h: i16,
    pub len: u8,
    pub t: u8,
    pub state: SplashState,
}

/// An image of a stage scrolling by `(du, dv)` sixteenths of a 16-bit unit a tick, `(u, v)` so far,
/// round its `size` (width in 16-bit units, height).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scroll {
    pub u: i16,
    pub v: i16,
    pub du: i16,
    pub dv: i16,
    pub size: [i16; 2],
}

/// A particle of `Images::weather` of `size`, falling at `vel` in a box round the view's target
/// down to `floor` (`None` — gone at once), found from `top` after each wrap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Weather {
    pub pos: IVec3,
    pub floor: Option<i32>,
    pub top: i32,
    pub size: i32,
    pub vel: [i16; 3],
}

/// What a slot of `Effects::slots` runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Scroll(Scroll),
    Blood(Blood),
    BloodSpurt(Blood),
    Spark(Spark),
    Splash(Splash),
    Smoke(Smoke),
    Fade(Fade),
    Flare(Flare),
    Explosion(Boom, Burst),
    /// Fading once its rise is over.
    ExplosionSmoke(Boom, bool),
    Hook(Hook),
    Weather(Weather),
    Flash(Flash),
    HitFlash(HitFlash),
}

/// Japan's hit flash: `Images::fade[img]` of `scale` at `pos`, turned at random each of `t` ticks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HitFlash {
    pub pos: IVec3,
    pub scale: i16,
    pub img: u8,
    pub t: u8,
}

/// The screen washed with `color`, rising over 5 ticks from `start`, held 3, fading over 40; `end`
/// — when the state of these ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flash {
    pub color: [u8; 3],
    pub start: u32,
    pub end: u32,
    pub state: FlashState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlashState {
    In,
    Hold,
    Out,
}

/// `n` sparks within `spread` of a point at up to `speed`, each living `life / 2..life` ticks.
pub struct Sparks {
    pub spread: i16,
    pub speed: i16,
    pub n: i16,
    pub life: i32,
    pub color: u32,
}

/// `n` sparks within `spread` of a point at `vel`, each living `life · 7 / 8..life` ticks.
pub struct Spray {
    pub vel: [i16; 3],
    pub spread: i16,
    pub n: i16,
    pub life: i32,
    pub color: u32,
}

/// What an effect sets off in its tick.
enum Spawn {
    Spark(IVec3, [i16; 3], i32, u32),
    Sparks(IVec3, Sparks),
    Spray(IVec3, Spray),
}

/// PS1 semi-transparency: B — what is on screen, F — the primitive; only texels with STP blend, the
/// others are opaque.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blend {
    Opaque,
    /// B + F.
    Add,
    /// B − F.
    Subtract,
    /// B / 2 + F / 2.
    Half,
    /// B + F / 4.
    Quarter,
}

/// The images (`tim::image_index`) of the effects' sprites.
pub struct Images {
    /// The drops: added at `[2i]`, subtracted at `[2i + 1]`; Japan has one image.
    blood: [u8; 8],
    splash: u8,
    pub(crate) flare: [u8; 4],
    fade: &'static [u8],
    /// Japan has one image.
    smoke: [u8; 2],
    /// Japan has no weather.
    weather: Option<u8>,
    /// The burst growing, bursting, the smoke.
    explosion: [u8; 3],
    pub trail: u8,
}

impl Images {
    pub const EU: Self = Self {
        blood: [0, 1, 2, 3, 4, 5, 0x38, 0x39],
        splash: 14,
        flare: [0x28, 0x29, 0x2A, 0x2B],
        fade: &[0x0F, 0x0B, 0x0C, 0x3B, 0x3C],
        smoke: [6, 0x3A],
        weather: Some(0x37),
        explosion: [7, 8, 9],
        trail: 10,
    };
    pub const JP: Self = Self {
        blood: [0x23; 8],
        splash: 0x1D,
        flare: [0x1F, 0x20, 0x21, 0x22],
        fade: &[0x1E, 0x24, 0x25],
        smoke: [1; 2],
        weather: None,
        explosion: [2, 3, 4],
        trail: 5,
    };

    pub fn of(jp: bool) -> &'static Self {
        if jp { &Self::JP } else { &Self::EU }
    }
}

/// Japan's `Sprite::sort_3d` draws nothing nearer than this view z…
const JP_SORT_NEAR: f32 = 300.0;
/// …and from this one on keeps its size on the screen: its scale's divisor is the OT depth (z / 4,
/// at most 1249).
const JP_SORT_FAR: f32 = 4.0 * (0x4E2 - 1) as f32;
/// Japan's flare takes this many quarter depths off its point's before it checks and sizes it.
const JP_FLARE_ZOFS: i32 = 50;

/// Whether Japan's flare with its point at view z `z` is drawn (and so moves on).
fn jp_flare_drawn(z: f32) -> bool {
    (z.clamp(0.0, 65535.0) as i32 >> 2) > JP_FLARE_ZOFS
}
/// World size of a spark (`900 / z` pixels of a quarter depth).
const SPARK_SIZE: f32 = 12.0;

/// What an effect drew in its tick (a sprite, or a spark's square): an image facing the eye.
#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    /// `tim::image_index`; `None` — a spark, a square of its colour one canvas pixel larger than
    /// `scale`.
    pub image: Option<u8>,
    pub at: At,
    /// The point in `at`'s space now and a tick ago.
    pub pos: IVec3,
    pub last: IVec3,
    /// World units per texel.
    pub scale: Vec2,
    /// Where in the image the point is, in its sizes (`mx / w`, `my / h`).
    pub centre: Vec2,
    /// Radians, clockwise on the screen.
    pub rotate: f32,
    /// Texel multiplier, 0x80 = 1.0; a spark's colour as is.
    pub color: [u8; 3],
    pub blend: Blend,
    /// Not drawn at view z `Under::Z_MAX` or farther (`sprite_draw`); `sort_3d` sprites and sparks
    /// are drawn at any depth.
    pub clip_far: bool,
    /// Japan's `sort_3d`: `JP_SORT_NEAR`, `JP_SORT_FAR`.
    pub jp_sort: bool,
    /// Japan's flare: `JP_FLARE_ZOFS`.
    pub jp_flare: bool,
}

impl Sprite {
    /// `image` in the world, from `last` to `pos` a tick later: `scale` 1024ths of a world unit per
    /// texel (`scale / 4 · 300 / z`, `z` a sixteenth of the depth), `rotate` 4096ths of a degree,
    /// texels × `c` / 0x80.
    pub fn sprite_draw(
        image: u8,
        (last, pos): (IVec3, IVec3),
        scale: i32,
        rotate: i32,
        c: u8,
        blend: Blend,
    ) -> Self {
        Self {
            image: Some(image),
            at: At::World,
            pos,
            last,
            scale: Vec2::splat(scale as f32 / 1024.0),
            centre: Vec2::splat(0.5),
            rotate: degrees(rotate),
            color: [c; 3],
            blend,
            clip_far: true,
            jp_sort: false,
            jp_flare: false,
        }
    }

    /// `image` in the world, sized by its depth, from `last` to `pos` a tick later:
    /// `size · 300 / (z / 4)` 4096ths of the image on the screen, texels × `c` / 0x80; `jp` —
    /// Japan's.
    pub fn sort_3d(
        image: u8,
        (last, pos): (IVec3, IVec3),
        size: i32,
        c: u8,
        blend: Blend,
        jp: bool,
    ) -> Self {
        Self {
            scale: Vec2::splat(size as f32 / 1024.0),
            clip_far: false,
            jp_sort: jp,
            ..Self::sprite_draw(image, (last, pos), 0, 0, c, blend)
        }
    }

    /// Whether it is not drawn with its point at view z `z`.
    pub fn hidden(&self, z: f32) -> bool {
        (self.clip_far && (z >= Under::Z_MAX))
            || (self.jp_sort && (z < JP_SORT_NEAR))
            || (self.jp_flare && (!jp_flare_drawn(z)))
    }

    /// View-space corners (top left, top right, bottom left, bottom right) of the sprite whose
    /// point is `at` in view space, of an image of `size` texels (a spark: 1 × 1). They are drawn
    /// nearer by half the longer side (to half `at.z` at most), each along its ray from the eye —
    /// the same on the screen: the PS1 sorts the sprite whole by its point over the floor it lies
    /// on, a depth test at its point would sink its lower half in it.
    pub fn corners(&self, at: Vec3, size: (usize, usize)) -> [Vec3; 4] {
        let scale = match self.image {
            Some(_) => self.scale,
            // One canvas pixel at `at.z` (projection distance 300).
            None => self.scale + at.z / 300.0,
        };
        let scale = match self.jp_sort {
            true => scale * (at.z / JP_SORT_FAR).max(1.0),
            false => scale,
        };
        let scale = match self.jp_flare {
            true => scale * at.z / (at.z - (4 * JP_FLARE_ZOFS) as f32),
            false => scale,
        };
        let size = Vec2::new(size.0 as f32, size.1 as f32) * scale;
        let nearer = ((at.z - size.max_element() / 2.0) / at.z).max(0.5);
        let (sin, cos) = self.rotate.sin_cos();
        [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| {
            let d = (Vec2::new(x, y) - self.centre) * size;
            (at + Vec3::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos, 0.0)) * nearer
        })
    }
}

/// View-space corners (as `Sprite::corners`) of a line `a → b` one canvas pixel wide.
pub fn strip(a: Vec3, b: Vec3) -> [Vec3; 4] {
    // Half a canvas pixel at each end's depth (projection distance 300), across the line as seen
    // from the eye.
    let side = |p: Vec3| (b - a).cross(p).normalize_or_zero() * (p.z / 600.0);
    [a - side(a), a + side(a), b - side(b), b + side(b)]
}

/// The rope of the tick, opaque in `ROPE_COLOR`: from `from` in `at`'s space to `to` through `ctrl`
/// (`None` — the middle, lower by a 32nd of the way), the first `t` 4096ths of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rope {
    pub at: At,
    pub from: IVec3,
    pub to: IVec3,
    pub ctrl: Option<IVec3>,
    pub t: i32,
}

pub const ROPE_COLOR: [u8; 3] = [0x50, 0x48, 0x38];
/// The lightning item's bolts, B + F.
pub const BOLT_COLOR: [u8; 3] = [100, 100, 200];

impl Rope {
    /// The rope from world `from`: the ends of its segments (a curve of `n` = its length / 300, the
    /// first `n · t` of them from `from`; it stops a segment short of `to`), and the world matrix
    /// of the hook's model at the last end, turned along `from → to`.
    pub fn path(&self, from: Vec3) -> (Vec<Vec3>, Mat4) {
        let to = self.to.as_vec3();
        let dist = from.distance(to);
        let ctrl = match self.ctrl {
            Some(c) => c.as_vec3(),
            None => (from + to) / 2.0 + Vec3::Y * (dist / 32.0),
        };
        let n = (dist / 300.0) as i32;
        let points: Vec<Vec3> = (0..n * self.t / ONE)
            .map(|i| {
                let u = 1.0 - i as f32 / n as f32;
                let v = 1.0 - u;
                to * v * v + ctrl * 2.0 * u * v + from * u * u
            })
            .collect();
        // shortcut: the original leaves the hook where its stack had it when the rope is under one
        // segment; here — at `from`.
        let end = points.last().copied().unwrap_or(from);
        let turn = crate::human::item::vec_angles(from, to);
        let hook =
            Mat4::from_translation(end) * Mat4::from_euler(EulerRot::YXZ, turn.y, turn.x, 0.0);
        (points, hook)
    }
}

/// An item's model drawn in the tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prop {
    pub kind: PropKind,
    /// The item's slot (`Items::slots`).
    pub slot: usize,
    pub at: At,
    /// In `at`'s space; its point was `last` a tick ago.
    pub world: Mat4,
    pub last: Vec3,
}

/// The model of a `Prop`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Star,
    Arrow,
    Decoy,
    /// The star's model at EU.
    Knife,
}

impl PropKind {
    /// Their models in `models.arc`, by kind.
    pub fn models(edition: Edition) -> [usize; 4] {
        let knife = match edition {
            Edition::Eu => 0x1C,
            _ => 0x14,
        };
        [0x1C, 0x15, 0x1B, knife]
    }
}

/// A model under a character, drawn in the tick (`Human::floor_fx`, `Human::blood_pool`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Under {
    pub human: usize,
    pub kind: UnderKind,
    /// Its x and z are those of part 0 as the original's tick saw it: the window moves them with
    /// the part.
    pub world: Mat4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnderKind {
    /// B − F.
    Shadow,
    /// Opaque.
    BloodPool,
}

impl Under {
    /// On the floor at `y` under `part0` (x, z), sloping down `down` (a wall direction, `None` —
    /// level), scaled by `scale` 4096ths.
    pub fn new(
        human: usize,
        kind: UnderKind,
        part0: Vec3,
        y: i32,
        down: Option<i16>,
        scale: i32,
    ) -> Self {
        let (x, turn) = match down {
            Some(dir) => (crate::angle(0x100), crate::angle(dir.into())),
            None => (0.0, 0.0),
        };
        let world = Mat4::from_translation(Vec3::new(part0.x, y as f32, part0.z))
            * Mat4::from_euler(EulerRot::YXZ, turn, x, 0.0)
            * Mat4::from_scale(Vec3::splat(scale as f32 / ONE as f32));
        Self { human, kind, world }
    }

    /// `world` under `part0` (x, z) as the window draws it; `None` — at view z `Z_MAX` or farther
    /// in `view`.
    pub fn placed(&self, part0: Vec3, view: Mat4) -> Option<Mat4> {
        let mut world = self.world;
        (world.w_axis.x, world.w_axis.z) = (part0.x, part0.z);
        let in_view = view * world;
        (in_view.w_axis.z < Self::Z_MAX).then_some(in_view)
    }

    /// The original's depth limit of models: a sixteenth of the view z under 1250.
    pub const Z_MAX: f32 = 20000.0;
}

/// The world ends of an edge of a model (a weapon's part, a thrown item) over the ticks it was
/// drawn, newest first; drawn B + F in `Images::trail`, fading to its tail.
#[derive(Clone, Debug, PartialEq)]
pub struct Trail {
    /// The edge in the model (`a`, `b`).
    pub edge: [Vec3; 2],
    pub ends: Vec<[Vec3; 2]>,
    /// The model's origin as last drawn.
    pub origin: Vec3,
}

impl Trail {
    /// The original's trail of 10 keeps 9 ends.
    const ENDS: usize = 9;

    pub fn new(edge: [Vec3; 2]) -> Self {
        Self {
            edge,
            ends: Vec::new(),
            origin: Vec3::ZERO,
        }
    }

    /// The model at `world`: its edge now becomes the newest ends, and the tick draws it.
    pub fn draw(&mut self, world: Mat4, effects: &mut Effects) {
        self.ends
            .insert(0, self.edge.map(|p| world.transform_point3(p)));
        self.ends.truncate(Self::ENDS);
        self.origin = world.w_axis.truncate();
        effects.trails.push(self.clone());
    }

    /// The bands between neighbouring ends `alpha` of the way from the previous tick to the current
    /// one, in `view`: corners (older a, newer a, older b, newer b) and the texel multipliers of
    /// the older and the newer side, 0x80 = 1.0. None while the model's origin is not in front
    /// (depth 0 in the original's projection).
    pub fn bands(&self, view: Mat4, alpha: f32) -> Vec<([Vec3; 4], [u8; 2])> {
        // The origin's quarter depth is 0 nearer than 4.
        if view.transform_point3(self.origin).z < 4.0 {
            return Vec::new();
        }
        let n = self.ends.len();
        let ends: Vec<[Vec3; 2]> = (0..n)
            .map(|k| {
                let (older, newer) = (self.ends[(k + 1).min(n - 1)], self.ends[k]);
                [0, 1].map(|e| view.transform_point3(older[e].lerp(newer[e], alpha)))
            })
            .collect();
        let mut newer = 127;
        (1..n)
            .map(|i| {
                let older = ((n - i) * 127 / n) as u8;
                let band = (
                    [ends[i][0], ends[i - 1][0], ends[i][1], ends[i - 1][1]],
                    [older, newer],
                );
                newer = older;
                band
            })
            .collect()
    }
}

/// The pool and the next slot to give out; `sprites`, `ropes`, `bolts` (lightning: world points of
/// a broken line in `BOLT_COLOR`), `under` and `trails` — what the tick drew.
#[derive(Clone, Debug, PartialEq)]
pub struct Effects {
    pub slots: Vec<Option<Effect>>,
    pub next: usize,
    /// Japan's: `alloc` takes the first free slot, the scrolls are out of the pool (`tex_scrolls`),
    /// `Images::JP`.
    pub jp: bool,
    /// Japan's scrolls, after the pool.
    pub tex_scrolls: Vec<Scroll>,
    pub sprites: Vec<Sprite>,
    pub ropes: Vec<Rope>,
    pub bolts: Vec<Vec<IVec3>>,
    pub under: Vec<Under>,
    pub trails: Vec<Trail>,
    pub props: Vec<Prop>,
    /// The flashes' colours of the tick, washing the whole screen (B+F) under a scene's bars.
    pub flashes: Vec<[u8; 3]>,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            slots: vec![None; MAX],
            next: 0,
            jp: false,
            tex_scrolls: Vec::new(),
            sprites: Vec::new(),
            ropes: Vec::new(),
            bolts: Vec::new(),
            under: Vec::new(),
            trails: Vec::new(),
            props: Vec::new(),
            flashes: Vec::new(),
        }
    }
}

fn moved(pos: IVec3, vel: [i16; 3]) -> IVec3 {
    pos + IVec3::from_array(vel.map(i32::from))
}

/// A point within `s` of the origin on each axis, x first.
fn jitter(rand: &mut Rand, s: i32) -> IVec3 {
    IVec3::new(rand.pm(s), rand.pm(s), rand.pm(s))
}

/// A sprite's turn, 4096ths of a degree, in radians.
fn degrees(rotate: i32) -> f32 {
    (rotate as f32 / 4096.0).to_radians()
}

/// `(rand() % 360) << 12`: a sprite's random turn.
fn turn(rand: &mut Rand) -> i32 {
    (rand.rand() % 360) << 12
}

impl Effects {
    /// With the view at `target` (`in_view` — the world-to-view matrix of a place): each effect in
    /// slot order. A drop of blood frees its slot before its spark takes one, and goes on writing
    /// its fields: if the spark got the slot, they land in it (the original's slots are a union).
    /// The sounds asked for, in order: at a place (`None` — at the player).
    pub fn update(
        &mut self,
        area: &Area,
        probe: &mut Probe,
        in_view: &dyn Fn(At) -> Mat4,
        target: Vec3,
        frame: u32,
        rand: &mut Rand,
    ) -> Vec<(i16, Option<IVec3>)> {
        let mut sounds = Vec::new();
        let images = Images::of(self.jp);
        for i in 0..MAX {
            let Some(mut effect) = self.slots[i].take() else {
                continue;
            };
            let before = effect.clone();
            let (alive, spawn) = match &mut effect {
                Effect::Scroll(s) => (s.update(), None),
                Effect::Blood(b) => {
                    b.update((frame & 1) != 0, (80, None), self.jp, area, probe, rand)
                }
                Effect::BloodSpurt(b) => b.update(true, (60, Some(7)), false, area, probe, rand),
                Effect::Spark(s) => (s.update(), None),
                Effect::Splash(s) => s.update(&in_view(At::World), self.jp),
                Effect::Smoke(s) => (s.update(rand), None),
                Effect::Fade(f) => (f.update(), None),
                // Japan's moves on only while it is drawn: its quarter depth beyond 50.
                Effect::Flare(f) if self.jp => {
                    let z = in_view(f.at).transform_point3(f.pos.as_vec3()).z;
                    (!jp_flare_drawn(z) || f.update(), None)
                }
                Effect::Flare(f) => (f.update(), None),
                Effect::Explosion(b, burst) => (b.explode(burst), None),
                Effect::Hook(h) => h.update(),
                Effect::ExplosionSmoke(b, fading) => (b.rise(fading), None),
                Effect::Weather(w) => (w.update(target.as_ivec3(), area, probe), None),
                Effect::Flash(f) => {
                    let wash = f.update(frame);
                    self.flashes.extend(wash);
                    (wash.is_some(), None)
                }
                Effect::HitFlash(h) => {
                    let rotate = turn(rand);
                    let image = images.fade[usize::from(h.img)];
                    let at = (h.pos, h.pos);
                    let sprite =
                        Sprite::sprite_draw(image, at, h.scale.into(), rotate, 0x80, Blend::Add);
                    self.sprites.push(sprite);
                    h.t -= 1;
                    (h.t != 0, None)
                }
            };
            draw(&before, &effect, alive, self.jp, &mut self.sprites);
            match (&before, &effect) {
                (Effect::Hook(before), Effect::Hook(after)) => {
                    self.ropes.extend(before.rope(after));
                    // At the player: only the player throws it.
                    if !before.straighten && after.straighten {
                        sounds.push((SE_HIT_HARD, None));
                    }
                }
                (
                    Effect::Blood(was) | Effect::BloodSpurt(was),
                    Effect::Blood(b) | Effect::BloodSpurt(b),
                ) if (was.state == BloodState::Fall) && (b.state == BloodState::Spread) => {
                    sounds.push((SE_BLOOD, Some(b.pos)));
                }
                _ => {}
            }
            let dead = if alive {
                self.slots[i] = Some(effect);
                None
            } else {
                Some(effect)
            };
            match spawn {
                None => {}
                Some(Spawn::Spark(pos, vel, n, color)) => {
                    let slot = self.spark(pos, vel, n, color);
                    if let (
                        Some(Effect::Spark(s)),
                        Some(Effect::Blood(b) | Effect::BloodSpurt(b)),
                    ) = (self.slots[i].as_mut().filter(|_| slot == Some(i)), &dead)
                    {
                        // `y += vy`, `z += vz` of the drop over the spark's `pos.y` and `pos.z`.
                        s.pos.y += i32::from(i16::from_le_bytes([color as u8, s.timer]));
                        s.pos.z += i32::from(i16::from_le_bytes([0, b.vel[1].to_le_bytes()[1]]));
                    }
                }
                Some(Spawn::Sparks(pos, sparks)) => self.sparks(pos, &sparks, rand),
                Some(Spawn::Spray(pos, spray)) => self.spray(pos, &spray, rand),
            }
        }
        for scroll in &mut self.tex_scrolls {
            scroll.update();
        }
        sounds
    }

    /// Forgets what the last tick drew.
    pub fn clear_drawn(&mut self) {
        self.sprites.clear();
        self.ropes.clear();
        self.bolts.clear();
        self.under.clear();
        self.trails.clear();
        self.props.clear();
        self.flashes.clear();
    }

    /// The first free slot after the one past the last given out (Japan's: the first free one);
    /// `None` — the pool is full (the original makes the effect in a spare slot, draws `rand`, and
    /// loses it).
    fn alloc(&mut self) -> Option<usize> {
        if self.jp {
            return self.slots.iter().position(Option::is_none);
        }
        let mut i = self.next;
        for _ in 0..MAX {
            i = (i + 1) % MAX;
            if self.slots[i].is_none() {
                self.next = (i + 1) % MAX;
                return Some(i);
            }
        }
        None
    }

    /// Japan's goes out of the pool.
    pub fn scroll(&mut self, scroll: Scroll) {
        match self.jp {
            true => self.tex_scrolls.push(scroll),
            false => _ = self.add(Effect::Scroll(scroll)),
        }
    }

    /// `Scroll::shift` of each scroll in the order `Game::new` makes them (`Stage::scrolls`): from
    /// the empty pool they take slots in turn and never free them.
    pub fn scrolls(&self, alpha: f32) -> Vec<Vec2> {
        (self.slots.iter())
            .filter_map(|s| match s {
                Some(Effect::Scroll(s)) => Some(s),
                _ => None,
            })
            .chain(&self.tex_scrolls)
            .map(|s| s.shift(alpha))
            .collect()
    }

    fn add(&mut self, effect: Effect) -> Option<usize> {
        let i = self.alloc()?;
        self.slots[i] = Some(effect);
        Some(i)
    }

    /// One spark at `pos`, `vel`, living `n` ticks, of `color` 0xRRGGBB; its slot.
    pub fn spark(&mut self, pos: IVec3, vel: [i16; 3], n: i32, color: u32) -> Option<usize> {
        self.add(Effect::Spark(Spark {
            pos,
            vel,
            color: [(color >> 16) as u8, (color >> 8) as u8, color as u8],
            timer: n as u8,
        }))
    }

    /// `n` drops at `pos`, flying `life / 2..life` ticks.
    pub fn blood(
        &mut self,
        pos: IVec3,
        n: i16,
        life: i16,
        area: &Area,
        probe: &mut Probe,
        rand: &mut Rand,
    ) {
        area.floor(probe, pos.x, pos.y, pos.z, 0);
        // Of the creator's area: BALMA's blood keeps a box of `BALMER.ACM`.
        let floor = Some(*area.get(probe.at));
        let life = i32::from(life);
        for _ in 0..n {
            let img = (rand.rand() % 2) as u8;
            let size = rand.rand() % ONE + 2 * ONE;
            let rot = turn(rand);
            let vx = rand.pm(60) as i16;
            let vy = (rand.rand() % 60 - 120) as i16;
            let vz = rand.pm(60) as i16;
            let timer = rand.range(life / 2, life) as i16;
            self.add(Effect::Blood(Blood {
                floor,
                pos,
                size,
                rot,
                timer,
                vel: [vx, vy, vz],
                bright: 0x80,
                img,
                state: BloodState::Fall,
            }));
        }
    }

    /// Japan's `blood`: `n` drops at `pos` at `vel` ± 80 (up by 80..160), flying `life..life + 30`
    /// ticks; `floor` — the box under `pos`.
    pub fn blood_jp(
        &mut self,
        pos: IVec3,
        vel: [i16; 3],
        (n, life): (i16, i16),
        floor: FloorBox,
        rand: &mut Rand,
    ) {
        let floor = Some(floor);
        for _ in 0..n {
            let size = rand.rand() % ONE + 2 * ONE;
            let rot = turn(rand);
            let vx = (vel[0] - 80).wrapping_add((rand.rand() % 160) as i16);
            let vy = (vel[1] - 160).wrapping_add((rand.rand() % 80) as i16);
            let vz = (vel[2] - 80).wrapping_add((rand.rand() % 160) as i16);
            let timer = life + (rand.rand() % 30) as i16;
            self.add(Effect::Blood(Blood {
                floor,
                pos,
                size,
                rot,
                timer,
                vel: [vx, vy, vz],
                bright: 0x80,
                img: 0,
                state: BloodState::Fall,
            }));
        }
    }

    /// A drop from `ofs` on the part at `at` (`world` — its matrix) at `vel` in the part's axes;
    /// each 4th tick with a flash there.
    pub fn blood_spurt(
        &mut self,
        world: Mat4,
        at: At,
        ofs: [i16; 3],
        vel: [i16; 3],
        frame: u32,
        rand: &mut Rand,
    ) {
        let vec = |v: [i16; 3]| Vec3::from_array(v.map(f32::from));
        let pos = world.transform_point3(vec(ofs)).floor().as_ivec3();
        let vel = world
            .transform_vector3(vec(vel))
            .floor()
            .as_ivec3()
            .to_array();
        let img = (rand.rand() % 2) as u8;
        let rot = turn(rand);
        let timer = (rand.rand() % 15 + 10) as i16;
        self.add(Effect::BloodSpurt(Blood {
            floor: None,
            pos,
            size: 2 * ONE,
            rot,
            timer,
            vel: vel.map(|v| v as i16),
            bright: 0x80,
            img,
            state: BloodState::Fall,
        }));
        if (frame & 3) == 0 {
            let grey = [0x80; 3];
            self.fade(Fade {
                pos: IVec3::from_array(ofs.map(i32::from)),
                at,
                color0: grey,
                color1: grey,
                scale0: 0x2000,
                scale1: 0x2000,
                rot: 0,
                drot: 0x50,
                img: 2,
                t: 0,
                len: 3,
            });
        }
    }

    /// A particle of image 0 and size 0x1000 at `pos`, falling at `vel`; the floor under it is
    /// found even when the pool is full.
    pub fn weather(&mut self, pos: IVec3, vel: [i16; 3], area: &Area, probe: &mut Probe) {
        let top = pos.y - 8000;
        let floor = area.floor(probe, pos.x, top, pos.z, FIRST);
        self.add(Effect::Weather(Weather {
            pos,
            floor,
            top,
            size: 0x1000,
            vel,
        }));
    }

    pub fn flash(&mut self, color: [u8; 3], frame: u32) {
        self.add(Effect::Flash(Flash {
            color,
            start: frame,
            end: frame + 5,
            state: FlashState::In,
        }));
    }

    /// A splash at `pos` of `(w, h)`, rising and falling `len` ticks each.
    pub fn splash(&mut self, pos: IVec3, w: i16, h: i16, len: u8) {
        self.add(Effect::Splash(Splash {
            pos,
            w,
            h,
            len,
            t: 0,
            state: SplashState::Start,
        }));
    }

    pub fn sparks(&mut self, pos: IVec3, s: &Sparks, rand: &mut Rand) {
        let spread = i32::from(s.spread);
        let speed = i32::from(s.speed);
        for _ in 0..s.n {
            let at = pos + jitter(rand, spread);
            let vel = [(); 3].map(|_| rand.pm(speed) as i16);
            let half = s.life / 2;
            // Japan's live 0 ticks where the range is empty.
            let n = if self.jp && (s.life - half <= 0) {
                0
            } else {
                rand.range(half, s.life)
            };
            self.spark(at, vel, n, s.color);
        }
    }

    pub fn spray(&mut self, pos: IVec3, s: &Spray, rand: &mut Rand) {
        let spread = i32::from(s.spread);
        for _ in 0..s.n {
            let at = pos + jitter(rand, spread);
            let n = if self.jp && (s.life - s.life / 8 <= 0) {
                0
            } else {
                rand.range(s.life / 8, s.life)
            };
            self.spark(at, s.vel, n, s.color);
        }
    }

    /// `n` puffs at `pos`, `vel` ± 50, living `life..life + 160` ticks.
    pub fn smoke(&mut self, pos: IVec3, vel: [i16; 3], n: i16, life: i16, rand: &mut Rand) {
        let life = i32::from(life);
        for _ in 0..n {
            let scale = rand.rand() % (2 * ONE) + ONE;
            let rotate = turn(rand);
            let vel =
                vel.map(|v| (i32::from((i32::from(v) - 50) as i16) + rand.rand() % 100) as i16);
            let timer = (life + rand.rand() % 160) as u8;
            let next = (i32::from(timer.wrapping_sub(1)) - (life / 2 + rand.rand() % life)) as u8;
            self.add(Effect::Smoke(Smoke {
                pos,
                vel,
                rotate,
                scale,
                timer,
                next,
                img: 0,
            }));
        }
    }

    /// One puff at `pos` and `vel` living `life` ticks.
    pub fn puff(&mut self, pos: IVec3, vel: [i16; 3], life: i16, rand: &mut Rand) {
        let scale = rand.rand() % (2 * ONE) + ONE;
        let rotate = turn(rand);
        let timer = life as u8;
        let next = (i32::from(timer.wrapping_sub(1))
            - (i32::from(life) / 2 + rand.rand() % i32::from(life))) as u8;
        self.add(Effect::Smoke(Smoke {
            pos,
            vel,
            rotate,
            scale,
            timer,
            next,
            img: 0,
        }));
    }

    /// `n` puffs of dust within `spread` of `pos` across, moving that far over `slow` ticks, and 5
    /// up.
    pub fn dust(&mut self, pos: IVec3, spread: i32, slow: i32, n: i16, rand: &mut Rand) {
        let spread = i32::from(spread as i16);
        let slow = slow as i16;
        for _ in 0..n {
            let vx = rand.pm(spread) as i16;
            let vz = rand.pm(spread) as i16;
            let vel = [vx, -5, vz];
            let scale = rand.rand() % (2 * ONE) + ONE;
            let next = (7 - rand.rand() % 15) as u8;
            self.add(Effect::Smoke(Smoke {
                pos: moved(pos, vel),
                vel: vel.map(|v| v / slow),
                rotate: 0,
                scale,
                timer: 15,
                next,
                img: 1,
            }));
        }
    }

    /// From its start: `fade.t` — 0.
    pub fn fade(&mut self, fade: Fade) {
        self.add(Effect::Fade(fade));
    }

    /// A grey `Images::fade[img]` shrinking from `scale` in 15 ticks, turning; Japan's — `HitFlash`
    /// for 5 ticks.
    pub fn hit_flash(&mut self, pos: IVec3, scale: i32, img: u8, rand: &mut Rand) {
        if self.jp {
            let scale = scale as i16;
            self.add(Effect::HitFlash(HitFlash {
                pos,
                scale,
                img,
                t: 5,
            }));
            return;
        }
        let grey = [0x80; 3];
        self.fade(Fade {
            pos,
            at: At::World,
            color0: grey,
            color1: grey,
            scale0: scale as i16,
            scale1: 0,
            rot: 0,
            drot: (rand.rand() % 90 + 90) as i16,
            img,
            t: 0,
            len: 15,
        });
    }

    /// A flare of `size` at `pos` in `at`, white for `t` ticks.
    pub fn flare(&mut self, pos: IVec3, size: i16, t: i16, at: At) {
        self.add(Effect::Flare(Flare {
            pos,
            at,
            size,
            t,
            fading: false,
        }));
    }

    /// An explosion at `pos` moving at `vel`, and 20 yellow sparks.
    pub fn explosion(&mut self, pos: IVec3, vel: [i16; 3], rand: &mut Rand) {
        let rot = turn(rand);
        self.add(Effect::Explosion(
            Boom {
                pos,
                vel,
                rot,
                scale: ONE,
                timer: 5,
            },
            Burst::Grow,
        ));
        self.sparks(
            pos,
            &Sparks {
                spread: 200,
                speed: 150,
                n: 20,
                life: 30,
                color: YELLOW,
            },
            rand,
        );
    }

    /// `n` puffs at `pos`, across within `spread / 2`, up at `spread.y / 2..spread.y · 1.5`.
    pub fn explosion_smoke(&mut self, pos: IVec3, spread: [i16; 3], n: i32, rand: &mut Rand) {
        let [sx, sy, sz] = spread.map(i32::from);
        for _ in 0..n {
            let scale = rand.rand() % ONE + ONE;
            let rot = turn(rand);
            let vx = rand.rand() % sx - sx / 2;
            let vy = -(rand.rand() % sy + sy / 2);
            let vz = rand.rand() % sz - sz / 2;
            let timer = (rand.rand() % 15 + 15) as u8;
            let vel = [vx, vy, vz].map(|v| v as i16);
            self.add(Effect::ExplosionSmoke(
                Boom {
                    pos,
                    vel,
                    rot,
                    scale,
                    timer,
                },
                false,
            ));
        }
    }

    /// The rope thrown `from` → `to`, bent at a random point near the middle; the ticks of its
    /// flight + 5, 0 — too near to throw (the slot is taken and left free, as in the original).
    pub fn hook(&mut self, from: IVec3, to: IVec3, rand: &mut Rand) -> i32 {
        let slot = self.alloc();
        let d = vec_length(from - to);
        let len = (d / 1000) as i16;
        let mid = (from + to) / 2;
        let d = d / 16;
        let x = mid.x + rand.pm(d);
        let y = mid.y + (if d > 0 { rand.rand() % d } else { 0 }) - d;
        let z = mid.z + rand.pm(d);
        if len <= 0 {
            return 0;
        }
        if let Some(i) = slot {
            let ctrl = IVec3::new(x, y, z);
            self.slots[i] = Some(Effect::Hook(Hook {
                from,
                to,
                ctrl,
                mid,
                t: 0,
                len,
                straighten: false,
            }));
        }
        i32::from(len) + 5
    }
}

/// The sprites an effect draws in its tick, `before` it and `after`: the original picks the sprite,
/// and some colours and sizes, on entry, then draws at the point it moved to. The dying draw too,
/// but rain.
fn draw(before: &Effect, after: &Effect, alive: bool, jp: bool, out: &mut Vec<Sprite>) {
    let images = Images::of(jp);
    match (before, after) {
        (Effect::Blood(b0), Effect::Blood(b1))
        | (Effect::BloodSpurt(b0), Effect::BloodSpurt(b1)) => {
            let img = usize::from(b0.img);
            let sprite = |image, c: u8, blend| Sprite {
                rotate: degrees(b1.rot),
                ..Sprite::sort_3d(image, (b0.pos, b1.pos), b1.size, c, blend, jp)
            };
            let add = |c: i16, blend| sprite(images.blood[img * 2], c as u8, blend);
            if jp {
                // Japan's drop has only semi-transparency on: B / 2 + F / 2.
                out.push(add(b1.bright, Blend::Half));
            } else if b0.state == BloodState::Fade {
                // The glow sorts to the same OT slot: the one sorted last is drawn first.
                let sub = images.blood[img * 2 + 1];
                let c = (b1.bright / 2) as u8;
                out.push(sprite(sub, c, Blend::Subtract));
                out.push(add(b1.bright, Blend::Add));
            } else {
                out.push(add(b1.bright, Blend::Opaque));
            }
        }
        (Effect::Spark(s0), Effect::Spark(s1)) => out.push(Sprite {
            image: None,
            at: At::World,
            pos: s1.pos,
            last: s0.pos,
            scale: Vec2::splat(SPARK_SIZE),
            centre: Vec2::ZERO,
            rotate: 0.0,
            color: s1.color,
            blend: Blend::Opaque,
            clip_far: false,
            jp_sort: false,
            jp_flare: false,
        }),
        (Effect::Splash(s0), Effect::Splash(s1)) => {
            let (t, len) = (f32::from(s0.t), f32::from(s0.len));
            let scale = Vec2::new(f32::from(s1.w), f32::from(s1.h)) / 1024.0;
            let scale = match s0.state {
                SplashState::Start => Vec2::new(scale.x, 0.0),
                SplashState::Rise => Vec2::new(scale.x, scale.y * t / len),
                SplashState::Fall => Vec2::new(scale.x / 2.0, scale.y * (len - t) / len),
            };
            out.push(Sprite {
                scale,
                centre: Vec2::new(0.5, 1.0),
                // Japan's too is sized by the view's z, without its `jp_sort`.
                ..Sprite::sort_3d(images.splash, (s0.pos, s1.pos), 0, 0x80, Blend::Add, false)
            });
        }
        (Effect::Smoke(s0), Effect::Smoke(s1)) => {
            let c = if s0.timer < 26 { s0.timer * 5 } else { 0x80 };
            let image = images.smoke[usize::from(s0.img)];
            out.push(Sprite::sprite_draw(
                image,
                (s0.pos, s1.pos),
                s1.scale,
                s1.rotate,
                c,
                Blend::Add,
            ));
        }
        (Effect::Fade(f0), Effect::Fade(f1)) => {
            let f = (i32::from(f0.t) << 12) / i32::from(f0.len);
            let g = ONE - f;
            let mix = |a: i32, b: i32| a * g / ONE + b * f / ONE;
            let size = mix(f0.scale0.into(), f0.scale1.into());
            let color: [u8; 3] =
                std::array::from_fn(|c| mix(f0.color0[c].into(), f0.color1[c].into()) as u8);
            let image = images.fade[usize::from(f0.img)];
            let rotate = i32::from(f0.rot) << 12;
            out.push(Sprite {
                at: f1.at,
                rotate: degrees(rotate),
                color,
                ..Sprite::sort_3d(image, (f0.pos, f1.pos), size, 0, Blend::Add, jp)
            });
        }
        (Effect::Flare(f0), Effect::Flare(f1)) => {
            let image = images.flare[f0.t.rem_euclid(4) as usize];
            let c = if f0.fading { f0.t as u8 } else { 0x80 };
            out.push(Sprite {
                at: f1.at,
                jp_flare: jp,
                ..Sprite::sort_3d(
                    image,
                    (f0.pos, f1.pos),
                    f1.size.into(),
                    c,
                    Blend::Add,
                    false,
                )
            });
        }
        (Effect::Explosion(b0, burst), Effect::Explosion(b1, _)) => {
            let (image, c) = match burst {
                Burst::Grow => (images.explosion[0], 0x80),
                Burst::Burst => (images.explosion[1], 0x80),
                Burst::Fade => (images.explosion[1], (i32::from(b0.timer) * 128 / 5) as u8),
            };
            out.push(Sprite::sprite_draw(
                image,
                (b0.pos, b1.pos),
                b1.scale,
                b1.rot,
                c,
                Blend::Add,
            ));
        }
        (Effect::ExplosionSmoke(b0, fading), Effect::ExplosionSmoke(b1, _)) => {
            let c = if *fading {
                (i32::from(b0.timer) * 128 / 30) as u8
            } else {
                0x80
            };
            let image = images.explosion[2];
            out.push(Sprite::sprite_draw(
                image,
                (b0.pos, b1.pos),
                b1.scale,
                b1.rot,
                c,
                Blend::Add,
            ));
        }
        (Effect::Weather(w0), Effect::Weather(w1)) if alive => {
            // Wrapped round the view's target: from where it came in.
            let last = if moved(w0.pos, w0.vel) == w1.pos {
                w0.pos
            } else {
                w1.pos
            };
            // Japan makes none.
            let Some(image) = images.weather else { return };
            out.push(Sprite::sort_3d(
                image,
                (last, w1.pos),
                w1.size,
                0x80,
                Blend::Add,
                jp,
            ));
        }
        // The rope is drawn from `Effects::ropes`, the scroll by `Effects::scrolls`.
        _ => {}
    }
}

impl Weather {
    /// Falls; out of the box 6000 across (and 3000 below) round `target`, comes back in on the
    /// opposite side, with the floor found anew there.
    fn update(&mut self, target: IVec3, area: &Area, probe: &mut Probe) -> bool {
        let mut p = moved(self.pos, self.vel);
        if self.floor.is_none_or(|f| f < p.y) {
            return false;
        }
        let around = |d: i32| (d + 3000).rem_euclid(6000) - 3000;
        let mut wrap = false;
        if p.y - target.y > 3000 {
            wrap = true;
            p.y = target.y + around(p.y - target.y);
        }
        for axis in [0, 2] {
            let d = p[axis] - target[axis];
            if d.abs() > 3000 {
                wrap = true;
                p[axis] = target[axis] + around(d);
            }
        }
        if wrap {
            let floor = area.floor(probe, p.x, self.top, p.z, FIRST);
            if floor.is_none_or(|f| f < p.y) {
                return false;
            }
            self.floor = floor;
        }
        self.pos = p;
        true
    }
}

impl Scroll {
    /// Of `tim` by `(du, dv)`, not moved yet.
    pub fn new(tim: &Tim, [du, dv]: [i16; 2]) -> Self {
        // The image's width is in 16-bit units.
        let units = match &tim.pixels {
            Pixels::Indexed { bits, .. } => tim.width * usize::from(*bits) / 16,
            Pixels::Direct(_) => tim.width,
        };
        Self {
            u: 0,
            v: 0,
            du,
            dv,
            size: [units as i16, tim.height as i16],
        }
    }

    /// How far the image has moved under its polygons `alpha` of the way from the previous tick to
    /// the current one, a share of its size in 0..1: smoothly, where the original moves it by whole
    /// 16-bit units (`u / 16`).
    pub fn shift(&self, alpha: f32) -> Vec2 {
        let at = |at: i16, by: i16, size: i16| {
            let sixteenths = f32::from(at) + f32::from(by) * (alpha - 1.0);
            (sixteenths / 16.0 / f32::from(size)).rem_euclid(1.0)
        };
        Vec2::new(
            at(self.u, self.du, self.size[0]),
            at(self.v, self.dv, self.size[1]),
        )
    }

    fn update(&mut self) -> bool {
        let wrap = |at: i16, by: i16, size: i16| {
            (i32::from(at) + i32::from(by)) as u32 % (i32::from(size) * 16) as u32
        };
        self.u = wrap(self.u, self.du, self.size[0]) as i16;
        self.v = wrap(self.v, self.dv, self.size[1]) as i16;
        true
    }
}

/// `timer-- <= 0`.
fn expired(timer: &mut i16) -> bool {
    let t = *timer;
    *timer = t.wrapping_sub(1);
    t <= 0
}

impl Blood {
    /// The drop (`spark`s each odd tick, `spread` 80, `n` random) and the spurt (each tick, 60, 7):
    /// whether it stays, and the spark it leaves while falling. Japan's fades by shrinking and lies
    /// in the air where there is no floor.
    fn update(
        &mut self,
        spark: bool,
        (spread, n): (i32, Option<i32>),
        jp: bool,
        area: &Area,
        probe: &mut Probe,
        rand: &mut Rand,
    ) -> (bool, Option<Spawn>) {
        let mut alive = true;
        let mut spawn = None;
        match self.state {
            BloodState::Fade if jp => {
                self.size -= rand.rand() % 0x800;
                if self.size <= 0 {
                    self.size = 0;
                    alive = false;
                }
            }
            BloodState::Fade => {
                self.bright -= 5;
                if self.bright <= 0 {
                    self.bright = 0;
                    alive = false;
                }
                self.pos.y += i32::from(self.vel[1]);
                return (alive, None);
            }
            BloodState::Lie => {
                if expired(&mut self.timer) {
                    self.timer = 0x80;
                    self.state = BloodState::Fade;
                }
            }
            BloodState::Spread => {
                self.size += rand.rand() % ONE;
                if expired(&mut self.timer) {
                    self.state = BloodState::Lie;
                    self.timer = (rand.rand() % 90) as i16;
                }
            }
            BloodState::Fall => {
                self.vel[1] = self.vel[1].wrapping_add(10);
                let y = self.pos.y;
                match area.floor_at(probe, &mut self.floor, self.pos, 0) {
                    Some(h) if y < h => alive = !expired(&mut self.timer),
                    h => {
                        self.vel = [0; 3];
                        if let Some(h) = h {
                            self.pos.y = h;
                        } else if !jp {
                            self.vel[1] = (rand.rand() % 8 + 8) as i16;
                            self.rot = 0;
                            self.size = rand.rand() % 683 + 0x555;
                            self.img += 2;
                        }
                        self.state = BloodState::Spread;
                        self.timer = (rand.rand() % 10) as i16;
                    }
                }
                if spark {
                    let at = self.pos + jitter(rand, spread);
                    let vel = self.vel.map(|v| v / 2);
                    let n = n.unwrap_or_else(|| rand.rand() % 10 + 10);
                    spawn = Some(Spawn::Spark(at, vel, n, RED));
                }
            }
        }
        self.pos = moved(self.pos, self.vel);
        (alive, spawn)
    }
}

impl Splash {
    /// Whether it stays, and the spray it starts with (Japan's — sparks). The original's projection
    /// gives a quarter of the view's z: Japan's is still only behind the eye.
    fn update(&mut self, view: &Mat4, jp: bool) -> (bool, Option<Spawn>) {
        let z = view.transform_point3(self.pos.as_vec3()).z as i32;
        let near = if jp { 1 } else { 0x25 };
        if (z.clamp(0, 0xFFFF) >> 2) < near {
            return (true, None);
        }
        let mut spawn = None;
        let mut alive = true;
        match self.state {
            SplashState::Start | SplashState::Rise => {
                if self.state == SplashState::Start {
                    self.t = 0;
                    self.state = SplashState::Rise;
                    const SPLASH: u32 = 0x9098A0;
                    spawn = Some(match jp {
                        true => Spawn::Sparks(
                            self.pos,
                            Sparks {
                                spread: 100,
                                speed: 20,
                                n: 6,
                                life: 15,
                                color: SPLASH,
                            },
                        ),
                        false => Spawn::Spray(
                            self.pos,
                            Spray {
                                vel: [0, -20, 0],
                                spread: 100,
                                n: 6,
                                life: 30,
                                color: SPLASH,
                            },
                        ),
                    });
                }
                self.t = self.t.wrapping_add(1);
                if self.t >= self.len {
                    self.t = 0;
                    self.state = SplashState::Fall;
                }
            }
            SplashState::Fall => {
                self.t = self.t.wrapping_add(1);
                alive = self.t < self.len;
            }
        }
        (alive, spawn)
    }
}

impl Spark {
    fn update(&mut self) -> bool {
        if self.timer == 0 {
            return false;
        }
        self.pos = moved(self.pos, self.vel);
        self.vel[1] = self.vel[1].wrapping_add(1);
        self.timer -= 1;
        true
    }
}

impl Smoke {
    fn update(&mut self, rand: &mut Rand) -> bool {
        if self.timer == self.next {
            if self.vel[1] < -20 {
                self.vel[0] = (i32::from(self.vel[0]) * 80 / 100) as i16;
                self.vel[1] /= 2;
                self.vel[2] = (i32::from(self.vel[2]) * 80 / 100) as i16;
            }
            self.scale += ONE / 4;
            self.next = (i32::from(self.timer.wrapping_sub(1)) - rand.rand() % 5) as u8;
        }
        self.pos = moved(self.pos, self.vel);
        let alive = self.timer > 0;
        self.timer = self.timer.wrapping_sub(1);
        alive
    }
}

impl Flash {
    /// The colour the tick washes the screen with, by the state before it moves on; `None` — over.
    /// Fading, it is a share of the whole 48 ticks, as the original's: from 39/48 down.
    fn update(&mut self, frame: u32) -> Option<[u8; 3]> {
        let n = frame - self.start;
        let len = self.end - self.start;
        let share = |n: u32| self.color.map(|c| (n * u32::from(c) / len) as u8);
        let color = match self.state {
            FlashState::In => share(n),
            FlashState::Hold => self.color,
            FlashState::Out if frame >= self.end => return None,
            FlashState::Out => share(len - n),
        };
        if frame >= self.end {
            match self.state {
                FlashState::In => (self.state, self.end) = (FlashState::Hold, self.end + 3),
                FlashState::Hold => (self.state, self.end) = (FlashState::Out, self.end + 40),
                FlashState::Out => {}
            }
        }
        Some(color)
    }
}

impl Fade {
    fn update(&mut self) -> bool {
        self.rot = self.rot.wrapping_add(self.drot);
        let alive = self.t < self.len;
        self.t = self.t.wrapping_add(1);
        alive
    }
}

impl Flare {
    pub(crate) fn update(&mut self) -> bool {
        if self.fading {
            self.t = self.t.wrapping_sub(29);
            return self.t > 0;
        }
        self.t = self.t.wrapping_sub(1);
        if self.t <= 0 {
            self.t = 0x80;
            self.fading = true;
        }
        true
    }
}

impl Boom {
    fn step(&mut self) {
        self.timer = self.timer.wrapping_sub(1);
        self.pos = moved(self.pos, self.vel);
    }

    fn explode(&mut self, burst: &mut Burst) -> bool {
        let mut alive = true;
        match burst {
            Burst::Grow if self.timer == 0 => {
                self.timer = 3;
                *burst = Burst::Burst;
            }
            Burst::Grow => {
                self.scale += 2 * ONE;
                self.rot = self.rot.wrapping_add(0x64000);
            }
            Burst::Burst => {
                if self.timer == 0 {
                    self.timer = 5;
                    *burst = Burst::Fade;
                }
                self.scale += 2 * ONE;
                self.rot = self.rot.wrapping_add(0x64000);
            }
            Burst::Fade => {
                self.scale -= 0x333;
                self.rot = self.rot.wrapping_add(0x5A000);
                alive = self.timer != 0;
            }
        }
        self.step();
        alive
    }

    /// Rises `timer` ticks, then fades for 30.
    fn rise(&mut self, fading: &mut bool) -> bool {
        let mut alive = true;
        if self.timer == 0 {
            if *fading {
                alive = false;
            } else {
                *fading = true;
                self.timer = 30;
            }
        }
        self.vel[1] = self.vel[1].wrapping_add(5);
        self.scale += 3 * ONE / 4;
        self.step();
        alive
    }
}

impl Hook {
    /// The rope the hook draws in its tick, `before` it and `after`: flying — as far as it got,
    /// straightening — bent between `ctrl` and `mid` by the tick on entry; none in the tick it
    /// reaches.
    fn rope(&self, after: &Hook) -> Option<Rope> {
        let ctrl = match (self.straighten, after.straighten) {
            (false, false) => after.ctrl,
            (false, true) => return None,
            (true, _) => {
                let t = i32::from(self.t);
                (self.ctrl * (5 - t) + self.mid * t) / 5
            }
        };
        Some(Rope {
            at: At::World,
            from: self.from,
            to: self.to,
            ctrl: Some(ctrl),
            t: if after.straighten {
                ONE
            } else {
                i32::from(after.t)
            },
        })
    }

    /// Whether it stays, and the sparks where the rope reaches.
    fn update(&mut self) -> (bool, Option<Spawn>) {
        if self.straighten {
            let alive = self.t < 5;
            self.t = self.t.wrapping_add(1);
            return (alive, None);
        }
        self.t = (i32::from(self.t) + ONE / i32::from(self.len)) as i16;
        if i32::from(self.t) > ONE {
            self.t = 0;
            self.straighten = true;
            let sparks = Sparks {
                spread: 0,
                speed: 50,
                n: 10,
                life: 30,
                color: YELLOW,
            };
            return (true, Some(Spawn::Sparks(self.to, sparks)));
        }
        (true, None)
    }
}

#[cfg(test)]
pub(crate) mod tests;
