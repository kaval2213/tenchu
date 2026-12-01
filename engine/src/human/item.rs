//! Items on the stage: what lies on the floor and is picked up by stepping on it. In the world's
//! integer units as the original's: all their arithmetic is in integers.

use std::sync::Arc;

use glam::{IVec3, Mat3, Mat4, Vec3, Vec3Swizzles};

use super::{
    Action, AiState, Buttons, HUMAN_G_ANIMAL, HUMAN_G_BOSS, HUMAN_G_MASK, Human, HumanFlags,
    HumanSe, Look, MOTION_AIM, MOTION_HIT_F1, MOTION_HOOK_THROW, MOTION_ITEM_DRINK,
    MOTION_ITEM_HOLD, MOTION_ITEM_LOB, MOTION_ITEM_TOSS, MOTION_ITEM_USE, MOTION_KILL_BEHIND,
    MOTION_SLEEP, MOTION_STUN, MOTION_TRAPPED, MOTION_WEAPON_DRAW, MOTION_WEAPON_SHEATHE, Others,
    SceneLock, Shapes, Shared, ai,
};
use crate::area::{self, Area, Probe, WATER, vec_length, vector_normal_ss};
use crate::camera::{self, Camera};
use crate::collision::{Collision, Collisions, Kind, Owner};
use crate::edition::{Edition, Video};
use crate::effect::{At, Blend, Fade, Prop, PropKind, Sparks, Spray, Sprite, Trail, YELLOW};
use crate::model::rot_yxz;
use crate::rand::Rand;
use crate::sound::*;
use crate::{ONE, angle};

pub const MAX: usize = 30;
/// A count that never runs out.
pub const INFINITE: u8 = 0xff;
/// A limit of an item not opened yet.
pub const LOCKED: u8 = 0xfe;
/// An item of any edition; the discriminant — its EU number, the index of `Human::items` it counts
/// in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Kaginawa,
    Shuriken,
    Makibisi,
    Kusuri,
    Fire,
    Smoke,
    Jirai,
    Dokudango,
    Gosikimai,
    Nemurigusuri,
    Kawarimi,
    Hensin,
    Goshinfuda,
    Shinsoku,
    Rikimarukochan,
    Happou,
    Ninken,
    Kaengeki,
    Manebue,
    Costume,
    Gun,
    Yumi,
    Kaen,
    LightningBolt,
    TheWorld,
}

impl ItemKind {
    pub const ALL: [ItemKind; KINDS] = [
        ItemKind::Kaginawa,
        ItemKind::Shuriken,
        ItemKind::Makibisi,
        ItemKind::Kusuri,
        ItemKind::Fire,
        ItemKind::Smoke,
        ItemKind::Jirai,
        ItemKind::Dokudango,
        ItemKind::Gosikimai,
        ItemKind::Nemurigusuri,
        ItemKind::Kawarimi,
        ItemKind::Hensin,
        ItemKind::Goshinfuda,
        ItemKind::Shinsoku,
        ItemKind::Rikimarukochan,
        ItemKind::Happou,
        ItemKind::Ninken,
        ItemKind::Kaengeki,
        ItemKind::Manebue,
        ItemKind::Costume,
        ItemKind::Gun,
        ItemKind::Yumi,
        ItemKind::Kaen,
        ItemKind::LightningBolt,
        ItemKind::TheWorld,
    ];
    /// Japan's: no `Costume`, `Nemurigusuri` before `Gosikimai`.
    pub const JP: [ItemKind; KINDS - 1] = [
        ItemKind::Kaginawa,
        ItemKind::Shuriken,
        ItemKind::Makibisi,
        ItemKind::Kusuri,
        ItemKind::Fire,
        ItemKind::Smoke,
        ItemKind::Jirai,
        ItemKind::Dokudango,
        ItemKind::Nemurigusuri,
        ItemKind::Gosikimai,
        ItemKind::Kawarimi,
        ItemKind::Hensin,
        ItemKind::Goshinfuda,
        ItemKind::Shinsoku,
        ItemKind::Rikimarukochan,
        ItemKind::Happou,
        ItemKind::Ninken,
        ItemKind::Kaengeki,
        ItemKind::Manebue,
        ItemKind::Gun,
        ItemKind::Yumi,
        ItemKind::Kaen,
        ItemKind::LightningBolt,
        ItemKind::TheWorld,
    ];

    /// Its number in `edition`.
    pub fn no(self, edition: Edition) -> usize {
        (edition.items().iter().position(|&k| k == self)).expect("an item of the edition")
    }

    /// Numbered before `Nemurigusuri` in `edition`: of the basic items, locked when none is left.
    pub fn basic(self, edition: Edition) -> bool {
        self.no(edition) < ItemKind::Nemurigusuri.no(edition)
    }

    /// The item numbered `no` in `edition`.
    pub fn by_no(edition: Edition, no: usize) -> Option<Self> {
        edition.items().get(no).copied()
    }
}

/// `Human::items` and the like by [`ItemKind`].
impl<T, const N: usize> std::ops::Index<ItemKind> for [T; N] {
    type Output = T;

    fn index(&self, kind: ItemKind) -> &T {
        &self[kind as usize]
    }
}

impl<T, const N: usize> std::ops::IndexMut<ItemKind> for [T; N] {
    fn index_mut(&mut self, kind: ItemKind) -> &mut T {
        &mut self[kind as usize]
    }
}

/// The kinds counted in `Human::items`.
pub const KINDS: usize = 25;
/// Farther from the eye on any axis, an item's box is taken away.
const CULL_RANGE: i32 = 15000;
/// The size of a trap's box.
const TRAP_SIZE: i32 = 0xb4;
/// Nearer, the smoke stuns.
const SMOKE_RANGE: i32 = 2000;
/// The size of a spike's box.
const MINE_SIZE: i32 = 100;
/// The sizes of a bomb's or a land mine's box: lying, and their blast's.
const BOMB_SIZE: i32 = 500;
const BLAST_SIZE: i32 = 1500;
/// The size of a knife's, a star's or an arrow's box.
const BLADE_SIZE: i32 = 300;
/// The edges of the trails of a knife and a star.
const KNIFE_EDGE: [Vec3; 2] = [Vec3::new(20.0, 0.0, 0.0), Vec3::new(-20.0, 0.0, 0.0)];
const STAR_EDGE: [Vec3; 2] = [Vec3::new(30.0, 0.0, 0.0), Vec3::new(-30.0, 0.0, 0.0)];
/// The size of a gun shot's or a lightning bolt's box.
const STRIKE_SIZE: i32 = 100;
/// The size of a fire's box.
const FIRE_SIZE: i32 = 500;
/// The size of a sleeping orb's box.
const ORB_SIZE: i32 = 1000;
/// Nearer, one goes to the bait, eats it; its owner picks it up (Japan's from twice as far).
const BAIT_RANGE: i32 = 10000;
const BAIT_EAT_RANGE: i32 = 1000;
const BAIT_TRAP_RANGE: i32 = 500;
const BAIT_TRAP_RANGE_JP: i32 = 1000;
/// The size of a decoy's box and how far it is below its point.
const DECOY_SIZE: i32 = 500;
const DECOY_OY: i32 = -250;
/// Nearer, one looks at a decoy.
const DECOY_RANGE: i32 = 10000;
/// Decoys at once (`Items::decoys`); one more falls back as an item.
const DECOYS_MAX: u8 = 3;
/// The dog goes for the nearest one nearer than this.
const ALLY_RANGE: f32 = 10000.0;
/// Where the hidden dog waits.
const HIDDEN: f32 = 999000.0;
/// Where Japan's dog hides.
const HIDDEN_JP: f32 = 999.0;
/// The hook's point farther from its owner is no point.
const LOOK_RANGE: i32 = 15000;
/// The view's point nearer than this, the camera's owner is carried there.
const GRAPPLE_RANGE: i32 = 20000;

/// The kinds with an image of their own, image `kind + 20`; the others draw image 15.
const OWN_IMAGES: usize = 20;
/// Japan's item images by Japan's kind number.
const JP_IMAGES: [u8; KINDS] = [
    14, 8, 12, 9, 11, 10, 17, 28, 43, 41, 16, 15, 46, 45, 13, 42, 48, 44, 47, 30, 30, 30, 36, 30,
    36,
];
/// The item sprites' scale.
const SPRITE_SCALE: i32 = 0x3000;
/// The potion's sprite scale in the hand; the original keeps it on the kind's sprite after, the
/// port only for this drawing.
const POTION_SCALE: i32 = 0x2000;
/// The item glow's image, B − F.
pub(crate) const GLOW_IMAGE: u8 = 6;
pub(crate) const JP_GLOW_IMAGE: u8 = 1;
/// The blast's image, B + F.
const BLAST_IMAGE: u8 = 7;
const JP_BLAST_IMAGE: u8 = 2;
/// The smoke's image, B + F.
const ORB_IMAGE: u8 = 6;

/// `n` ticks at 30 a second in `video`'s, in the timer's width.
fn ticks<T: TryFrom<i16, Error: std::fmt::Debug>>(video: Video, n: i16) -> T {
    T::try_from(video.retime(n)).expect("the ticks fit the timer")
}

/// The slots and the one given last: slots go round in order (`alloc`).
#[derive(Debug)]
pub struct Items {
    pub slots: [Option<Item>; MAX],
    pub next: usize,
    /// An `Goshinfuda`, a worn `Hensin`, an `Kaengeki`, an `Dokudango`, an `Rikimarukochan` or an
    /// `Ninken` whose slot `alloc` took: its owner's `item_active` (and disguise) ends, the fire's
    /// owner is back in the stance, the bait's target is released, those looking at the decoy look
    /// away, the dog is hidden (as their freeing does). shortcut: ends at the next `update`, not at
    /// once — a tick's characters may still see it, only with 29 other items about.
    pub(crate) lost: Option<(usize, Item)>,
    /// The decoys counted (`Decoy::count`).
    pub decoys: u8,
}

impl Default for Items {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
            next: 0,
            lost: None,
            decoys: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The index of `Human::items` it counts in.
    pub kind: ItemKind,
    /// The character it came from or who caught it; `None` — the stage's.
    pub owner: Option<usize>,
    pub pos: IVec3,
    /// Its box, for `cull` to give it back.
    pub collision: Option<ItemBox>,
    /// Its box is taken away while far.
    pub culled: bool,
    /// The turn of the drawn models (`effect::Prop`): in the world, or in the part an arrow stuck
    /// in.
    pub turn: Mat3,
    pub state: State,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemBox {
    pub size: i32,
    pub oy: i32,
    pub kind: Kind,
}

/// What its `update` does.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Trap(Trap, Fall),
    Potion(Use),
    Smoke(Smoke, Fall),
    /// A spike of `Makibisi`.
    Mine(Mine, Fall),
    /// `Fire`.
    Bomb(Bomb, Fall),
    /// `Jirai`; it does not fall, only `Fall::set` gave it `vel`.
    LandMine(LandMine, Fall),
    /// A shuriken aimed; ticks left until the view aims.
    Aim(u8),
    /// A shuriken thrown; ticks left until its box.
    Knife(Throw, u8, Trail),
    /// The hook aimed.
    Look,
    /// Ticks left until its box, stuck or blinking.
    Arrow(Arrow, u8),
    /// A gun's shot at whom it meets on the way to the point.
    Strike(Strike, IVec3),
    /// A puff of fire; its ticks (`None` — not yet started) and its way per tick.
    Blast(Option<u8>, IVec3),
    /// A lightning bolt from its point, turned (`vec_angles`) towards its aim; ticks left.
    Lightning(Bolt, IVec3, Vec3, i16),
    /// `Kawarimi`'s sparks round its owner; their ticks (`None` — not yet started, 26 — done).
    Sparkle(Option<u8>),
    /// `Goshinfuda` on its owner; ticks left once active.
    Effect(Use, i16),
    /// `Manebue`; ticks left (`None` — not yet started).
    Calm(Option<u8>),
    /// `Hensin` on its owner; ticks left once worn.
    Disguise(Disguise, i16),
    /// `Shinsoku`; the way ahead of its owner per tick, ticks left once active.
    Hold(Use, IVec3, u8),
    /// `Gosikimai` in its owner's hand (`Use::Start`, `Use::Motion`); the speed it leaves with.
    Toss(Use, [i16; 3]),
    /// `Kaengeki` breathed from its place; ticks left, and the way it is breathed, of 60 steps.
    Fire(Use, u8, IVec3),
    /// `TheWorld` aimed.
    Grapple,
    /// `Nemurigusuri`; its speed and the ticks it flew (101 — the end).
    Orb(Use, IVec3, u8),
    /// `Dokudango`.
    Bait(Bait, Fall),
    /// `Rikimarukochan`.
    Decoy(Decoy, Fall),
    /// A star of `Happou` thrown; ticks left until its box; its trail's edge turned as its owner
    /// when thrown.
    Star(Throw, u8, Trail),
    /// `Ninken`.
    Ally(Ally, Fall),
}

/// The dog past its fall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ally {
    pub mode: AllyMode,
    /// The ninken it brought out.
    pub dog: Option<usize>,
    /// Ticks left falling or out.
    pub timer: i16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AllyMode {
    Fall,
    /// The dog comes out where it is, unless there is no floor or the dog is out already.
    Appear,
    Active,
}

/// With the fall's count and timer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decoy {
    pub mode: DecoyMode,
    /// Strikes it takes before the last; `None` — falling at EU, not counted in `Items::decoys` yet
    /// (99).
    pub count: Option<u8>,
    /// Ticks left falling, grown or until it looks round.
    pub timer: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DecoyMode {
    Fall,
    Grow,
    Active,
}

/// The bait past its fall.
#[derive(Clone, Debug, PartialEq)]
pub struct Bait {
    pub mode: BaitMode,
    /// The one it lures, eating or stunned.
    pub target: Option<usize>,
    /// The target's `think.idle` before it (`None` — it was not taken away), given back at the
    /// release.
    pub think: Option<ai::Idle>,
    /// Ticks left lying or stunning.
    pub timer: i16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BaitMode {
    Lie,
    Lure,
    /// In the target's hand, to the end.
    Eat,
    Stun,
}

/// From `Change` on it is the stage's one disguise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Disguise {
    Start,
    Motion,
    Change,
    Worn,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bolt {
    Start,
    Aim,
    /// Until a tick of `Shared::frame % 3 == 0`, then it aims again.
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Strike {
    Swing,
    Hit,
    End,
}

/// Where it stuck — in a character's part (`id`, the part) or where it fell (`None`).
#[derive(Clone, Debug, PartialEq)]
pub enum Arrow {
    Fly(Throw),
    Stuck(Option<(usize, usize)>),
    Blink(Option<(usize, usize)>),
}

/// Along a quadratic Bézier curve `from → ctrl → to`, `step` of `steps` left, then falling.
#[derive(Clone, Debug, PartialEq)]
pub enum Throw {
    Fly {
        from: IVec3,
        to: IVec3,
        ctrl: IVec3,
        step: u8,
        steps: u8,
    },
    Fall(Fall),
}

impl Throw {
    /// A step of `speed` (at least 1); the middle of the way, by `spread`/4096 of it to the sides
    /// and `height`/4096 of it half to all up, at random.
    fn new(
        from: IVec3,
        to: IVec3,
        (spread, height, speed): (i32, i32, i32),
        rand: &mut Rand,
    ) -> Self {
        let d = vec_length(from - to);
        let steps = if speed > 0 { (d / speed) as u8 } else { 0 }.max(1);
        let spread = d * (spread / 2) / ONE;
        let height = d * (height / 2) / ONE;
        let mid = (from + to) / 2;
        let x = mid.x + rand.pm(spread);
        let y = mid.y - rand.range(height / 2, height);
        let z = mid.z + rand.pm(spread);
        Self::Fly {
            from,
            to,
            ctrl: IVec3::new(x, y, z),
            step: steps - 1,
            steps,
        }
    }

    /// The next point of the curve; past its end it falls on with the last step's speed.
    fn update(&mut self, pos: &mut IVec3, area: &Area, shared: &mut Shared) {
        match self {
            Self::Fly {
                from,
                to,
                ctrl,
                step,
                steps,
            } => {
                let t = ONE - (i32::from(*step) << 12) / i32::from(*steps);
                let tt = t * t / ONE;
                let (a, b) = (ONE - 2 * t + tt, 2 * t - 2 * tt);
                let p = (*from * a + *ctrl * b + *to * tt) / ONE;
                if *step == 0 {
                    let mut fall = Fall::default();
                    fall.set((p - *pos).to_array().map(|v| v as i16));
                    *self = Self::Fall(fall);
                } else {
                    *step -= 1;
                }
                *pos = p;
            }
            Self::Fall(fall) => fall.update(pos, area, shared),
        }
    }
}

/// With the fall's timer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bomb {
    /// Ticks left.
    Fuse(u8),
    Explode,
    /// Its box of `BLAST_SIZE`; ticks left.
    Blast(u8),
}

/// With the fall's timer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LandMine {
    Place,
    Armed,
    Explode,
    /// Its box of `BLAST_SIZE`; ticks left but one.
    Blast(u8),
}

/// With the fall's timer: ticks left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Smoke {
    Fuse(u8),
    Cloud(u8),
}

/// Of the items their owner uses by a motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Use {
    Start,
    /// Waits for the motion; `pos` is in the owner's hand.
    Motion,
    Active,
}

impl Item {
    /// Of `kind` from `owner` at `pos`, without a box.
    fn new(kind: ItemKind, owner: Option<usize>, pos: IVec3, state: State) -> Self {
        Self {
            kind,
            owner,
            pos,
            collision: None,
            culled: false,
            turn: Mat3::IDENTITY,
            state,
        }
    }

    /// In its owner's hand or stuck in a character: `cull` leaves its box alone.
    fn in_hand(&self) -> bool {
        matches!(
            self.state,
            State::Potion(Use::Motion | Use::Active)
                | State::Bait(
                    Bait {
                        mode: BaitMode::Eat | BaitMode::Stun,
                        ..
                    },
                    _
                )
                | State::Arrow(Arrow::Stuck(Some(_)) | Arrow::Blink(Some(_)), _)
        )
    }
}

/// The item sprite's image of `kind` in `edition`.
pub(crate) fn image(kind: ItemKind, edition: Edition) -> u8 {
    let no = kind.no(edition);
    match edition.japan() {
        true => JP_IMAGES[no],
        false if no < OWN_IMAGES => no as u8 + 20,
        false => 15,
    }
}

/// The item's sprite at `pos` in `at`'s space, `last` a tick ago: opaque, unturned.
fn draw(kind: ItemKind, at: At, (last, pos): (IVec3, IVec3), shared: &mut Shared) {
    draw_scaled(kind, SPRITE_SCALE, at, (last, pos), shared);
}

fn draw_scaled(
    kind: ItemKind,
    scale: i32,
    at: At,
    (last, pos): (IVec3, IVec3),
    shared: &mut Shared,
) {
    let sprite = Sprite::sprite_draw(
        image(kind, shared.tables.edition),
        (last, pos),
        scale,
        0,
        0x80,
        Blend::Opaque,
    );
    shared.effects.sprites.push(Sprite { at, ..sprite });
}

/// The model of `kind` turned by `turn` at `pos` in `at`'s space, `last` a tick ago.
fn draw_model(
    kind: PropKind,
    slot: usize,
    at: At,
    (last, pos): (IVec3, IVec3),
    turn: Mat3,
    shared: &mut Shared,
) {
    shared.effects.props.push(Prop {
        kind,
        slot,
        at,
        world: Mat4::from_translation(pos.as_vec3()) * Mat4::from_mat3(turn),
        last: last.as_vec3(),
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trap {
    Fall,
    /// Lies with its box.
    Armed,
    /// Caught its owner; ticks since (`Fall::timer`).
    Caught(u8),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mine {
    Fall,
    /// Lies with its box.
    Armed,
    /// Japan's: touched, it stays with its box for the ticks left (`Fall::timer`).
    Caught(u8),
}

/// A falling item's speed and the floor box it found under itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fall {
    /// The cache of the floor lookup.
    pub cache: Option<area::FloorBox>,
    pub vel: [i16; 3],
    pub state: FallState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FallState {
    #[default]
    Air,
    Water,
    /// Bounced off the floor.
    Bounce,
    /// Bounced off a wall, or up.
    Wall,
    Rest,
    /// No floor: thrown in a random direction.
    Void,
}

impl Fall {
    fn set(&mut self, vel: [i16; 3]) {
        self.vel = vel;
        self.cache = None;
        self.state = FallState::Air;
    }

    /// A step of the speed; at the floor it lies or bounces, off walls it bounces, in water it
    /// sinks slowly, without a floor it flies off.
    fn update(&mut self, pos: &mut IVec3, area: &Area, shared: &mut Shared) {
        if self.state == FallState::Rest {
            return;
        }
        if shared.tables.edition.japan() {
            self.update_jp(pos, area, shared);
            return;
        }
        let vel = IVec3::from_array(self.vel.map(i32::from));
        *pos += vel;
        let floor = area.floor_at(&mut shared.probe, &mut self.cache, *pos, 0);
        if floor.is_some_and(|f| f >= pos.y) {
            self.state = FallState::Air;
            self.vel[1] = self.vel[1].wrapping_add(15);
            return;
        }
        *pos -= vel;
        let ground = area.check(&mut shared.probe, *pos, 500, 0);
        if self.cache.is_none()
            && area
                .floor_at(&mut shared.probe, &mut self.cache, *pos, 0)
                .is_none()
        {
            let rand = &mut shared.rand;
            self.vel = if self.state == FallState::Void {
                std::array::from_fn(|_| rand.pm(800) as i16)
            } else {
                [0, 250, 0]
            };
            self.state = FallState::Void;
            return;
        }
        let [ex, ez] = shared.tables.edge_dirs[usize::from(ground.wall)];
        if (ground.wall != 0) && (ground.dy > 500) {
            self.vel[0] = ex.wrapping_mul(self.vel[0].wrapping_abs() / 4);
            self.vel[1] /= 2;
            self.vel[2] = ez.wrapping_mul(self.vel[2].wrapping_abs() / 4);
            self.state = FallState::Wall;
            return;
        }
        if ground.flags & WATER != 0 {
            self.vel[0] = shared.rand.pm(10) as i16;
            self.vel[2] = shared.rand.pm(10) as i16;
            if self.vel[1] > 20 {
                shared.effects.splash(*pos, 0x2000, 0x2000, 4);
                self.state = FallState::Water;
            }
            self.vel[1] = -self.vel[1] / 8;
            return;
        }
        self.vel[0] /= 2;
        self.vel[2] /= 2;
        if let Some(floor) = ground.floor
            && (ground.dy < 1501)
        {
            pos.y = floor;
            if self.vel[1] < 46 {
                self.state = FallState::Rest;
                return;
            }
            self.vel[0] = self.vel[0].wrapping_add(ex * shared.rand.range(25, 50) as i16);
            self.vel[2] = self.vel[2].wrapping_add(ez * shared.rand.range(25, 50) as i16);
            self.state = FallState::Bounce;
            self.vel[1] = -self.vel[1].wrapping_abs() / 2;
            return;
        }
        let d = i32::from(self.vel[1]).abs();
        let r = shared.rand.rand();
        self.state = FallState::Wall;
        self.vel[1] = ((d / 2 + 25) as i16).wrapping_add((r % 25) as i16);
    }

    /// Japan's: it lands on the floor it reaches, not only below it; off a wall over 100 high at a
    /// random speed, and it bounces up off any floor — off one over 250 below as off a wall;
    /// without a floor it does not fly off. Gravity every tick.
    fn update_jp(&mut self, pos: &mut IVec3, area: &Area, shared: &mut Shared) {
        let vel = IVec3::from_array(self.vel.map(i32::from));
        *pos += vel;
        let floor = area.floor_at(&mut shared.probe, &mut self.cache, *pos, 0);
        if floor.is_some_and(|f| f > pos.y) {
            self.state = FallState::Air;
        } else {
            *pos -= vel;
            let ground = area.check(&mut shared.probe, *pos, 500, 0);
            let rand = &mut shared.rand;
            if (ground.wall != 0) && (ground.dy > 100) {
                let [ex, ez] = shared.tables.edge_dirs[usize::from(ground.wall)];
                self.vel[0] = ex.wrapping_mul(rand.range(50, 100) as i16);
                self.vel[1] /= 2;
                self.vel[2] = ez.wrapping_mul(rand.range(50, 100) as i16);
                self.state = FallState::Wall;
            } else if ground.flags & WATER != 0 {
                self.vel[0] = rand.pm(10) as i16;
                self.vel[2] = rand.pm(10) as i16;
                if self.vel[1] > 20 {
                    shared.effects.splash(*pos, 0x2000, 0x2000, 4);
                    self.state = FallState::Water;
                }
                self.vel[1] = -self.vel[1] / 8;
            } else {
                self.vel[1] = -self.vel[1] / 2;
                self.vel[0] /= 2;
                self.vel[2] /= 2;
                if ground.dy > 250 {
                    self.state = FallState::Wall;
                } else {
                    pos.y = ground.floor.unwrap_or(i32::MIN);
                    if self.vel[1].wrapping_abs() < 15 {
                        self.state = FallState::Rest;
                    } else {
                        let [ex, ez] = shared.tables.edge_dirs[usize::from(ground.down)];
                        self.vel[0] = self.vel[0].wrapping_add(ex * rand.range(25, 50) as i16);
                        self.vel[2] = self.vel[2].wrapping_add(ez * rand.range(25, 50) as i16);
                        self.state = FallState::Bounce;
                    }
                }
            }
        }
        self.vel[1] = self.vel[1].wrapping_add(15);
    }
}

impl Items {
    /// The next free slot after the one given last; if the 29 after it are all taken, the last of
    /// them is freed.
    fn alloc(&mut self, collisions: &mut Collisions) -> usize {
        for _ in 0..MAX - 1 {
            self.next = (self.next + 1) % MAX;
            if self.slots[self.next].is_none() {
                return self.next;
            }
        }
        if let Some(Item {
            state:
                State::Effect(..)
                | State::Disguise(Disguise::Change | Disguise::Worn, _)
                | State::Fire(..)
                | State::Bait(..)
                | State::Decoy(..)
                | State::Ally(..),
            ..
        }) = self.slots[self.next]
        {
            self.lost = self.slots[self.next].take().map(|item| (self.next, item));
        }
        self.free(self.next, collisions);
        self.next
    }

    fn free(&mut self, slot: usize, collisions: &mut Collisions) {
        collisions.delete(Owner::Item(slot));
        self.slots[slot] = None;
    }

    /// An item of `kind` from `owner` falls from `from` with `vel`, unless a floor is above `from`
    /// (or none under it). The slot is taken either way, as in the original.
    pub fn trap(
        &mut self,
        (kind, owner): (ItemKind, Option<usize>),
        from: IVec3,
        vel: [i16; 3],
        area: &Area,
        probe: &mut Probe,
        collisions: &mut Collisions,
    ) {
        let slot = self.alloc(collisions);
        if area
            .floor(probe, from.x, from.y, from.z, 0)
            .is_none_or(|f| f < from.y)
        {
            return;
        }
        self.free(slot, collisions);
        let fall = Fall {
            vel,
            ..Fall::default()
        };
        self.slots[slot] = Some(Item::new(kind, owner, from, State::Trap(Trap::Fall, fall)));
    }

    /// The stage's item of `kind` on the floor under `pos`.
    pub fn place(
        &mut self,
        kind: ItemKind,
        pos: IVec3,
        area: &Area,
        probe: &mut Probe,
        collisions: &mut Collisions,
    ) {
        // No floor (the least `i32`): below every floor, `trap` gives up.
        let y = area
            .floor(probe, pos.x, pos.y, pos.z, 0)
            .unwrap_or(i32::MIN);
        self.trap((kind, None), pos.with_y(y), [0; 3], area, probe, collisions);
    }

    /// `item` in the next slot.
    fn add(&mut self, item: Item, collisions: &mut Collisions) {
        let slot = self.alloc(collisions);
        self.free(slot, collisions);
        self.slots[slot] = Some(item);
    }

    /// The item's box of `size` and `kind`, `oy` below its position.
    fn set_box(item: &mut Item, slot: usize, b: ItemBox, collisions: &mut Collisions) {
        let c = collisions.regist(Owner::Item(slot));
        collisions[c].ofs = IVec3::new(0, b.oy, 0);
        collisions[c].size = IVec3::splat(b.size);
        collisions[c].kind = b.kind;
        item.collision = Some(b);
        item.culled = false;
    }

    /// The centre of the box of the item in `slot`: the box's offset turns with the item.
    pub fn centre(&self, slot: usize, ofs: IVec3) -> IVec3 {
        let it = self.slots[slot]
            .as_ref()
            .expect("an item's box has its item");
        it.pos + (it.turn * ofs.as_vec3()).floor().as_ivec3()
    }

    /// The boxes of items farther than `CULL_RANGE` from `eye` on any axis are taken away, those
    /// back near get theirs again (as new, at the end of `collisions`).
    fn cull(&mut self, eye: IVec3, collisions: &mut Collisions) {
        for (slot, item) in self.slots.iter_mut().enumerate() {
            let Some(item) = item else {
                continue;
            };
            if (eye - item.pos).abs().cmplt(IVec3::splat(CULL_RANGE)).all() {
                if item.culled
                    && let Some(b) = item.collision
                {
                    collisions.delete(Owner::Item(slot));
                    Self::set_box(item, slot, b, collisions);
                }
            } else if !item.culled && !item.in_hand() {
                item.culled = true;
                collisions.delete(Owner::Item(slot));
            }
        }
    }
}

/// For `owner` of the camera, after the items: with △ up, `Buttons::ITEM_PREV`/`_NEXT` move the
/// HUD's item cursor round to the next count that is not 0 (a whole round — it stays); the HUD
/// makes the counted item under it the player's item.
pub fn select(owner: &Human, shared: &mut Shared) {
    let input = &owner.input;
    let edition = shared.tables.edition;
    // The counts the HUD draws and `Human::aiming` takes.
    let places = edition.items().len() + 1;
    let step = if input.trig.contains(Buttons::ITEM_PREV) {
        places - 1
    } else if input.trig.contains(Buttons::ITEM_NEXT) {
        1
    } else {
        0
    };
    let count = |i| ItemKind::by_no(edition, i).map(|k| owner.items[k]);
    let start = shared.item_cursor;
    if (!input.cur.contains(Buttons::ITEM)) && (step != 0) {
        let has = |i| count(i).map_or(owner.aiming, |n| n != 0);
        let mut i = start;
        loop {
            i = (i + step) % places;
            if has(i) || (i == start) {
                break;
            }
        }
        shared.item_cursor = i;
        shared.sound.se_3d(SE_CURSOR, None, &shared.camera);
    }
    let i = shared.item_cursor;
    shared.player_item = ItemKind::by_no(edition, i).filter(|&k| owner.items[k] != 0);
}

/// `owner`'s item of `kind` from `from`; its count goes down but at 0 and `INFINITE`.
pub(super) fn fire(owner: &mut Human, kind: ItemKind, from: IVec3, shared: &mut Shared) {
    use_one(owner, kind);
    let mut decoy_turn = Mat3::IDENTITY;
    let state = match kind {
        // Five spikes, scattered behind.
        ItemKind::Makibisi => {
            let [dx, dy, dz] = aim(owner, &shared.camera, Vec3::new(0.0, 0.0, 100.0));
            for _ in 0..5 {
                let rand = &mut shared.rand;
                let vx = dx.wrapping_add(rand.pm(50) as i16);
                let vy = dy.wrapping_sub(rand.range(50, 100) as i16);
                let vz = dz.wrapping_add(rand.pm(50) as i16);
                throw(kind, owner.id, from, [vx, vy, vz], shared);
            }
            return;
        }
        ItemKind::Kusuri => State::Potion(Use::Start),
        ItemKind::Kawarimi => State::Sparkle(None),
        ItemKind::Goshinfuda => State::Effect(Use::Start, 0),
        ItemKind::Manebue => State::Calm(None),
        ItemKind::Hensin => State::Disguise(Disguise::Start, 0),
        ItemKind::Shinsoku => {
            let ahead = if shared.tables.edition.japan() {
                -1000.0
            } else {
                -500.0
            };
            let ofs = aim(owner, &shared.camera, Vec3::new(0.0, 0.0, ahead));
            State::Hold(Use::Start, IVec3::from_array(ofs.map(i32::from)), 0)
        }
        ItemKind::Gosikimai => {
            let vel = aim(owner, &shared.camera, Vec3::new(0.0, 0.0, -100.0));
            State::Toss(Use::Start, vel)
        }
        ItemKind::Smoke | ItemKind::Fire | ItemKind::Dokudango => {
            let d = match kind {
                ItemKind::Smoke if !shared.tables.edition.japan() => Vec3::new(0.0, 0.0, -60.0),
                ItemKind::Smoke | ItemKind::Fire => Vec3::new(0.0, -120.0, -120.0),
                _ => Vec3::new(0.0, -120.0, -240.0),
            };
            let vel = aim(owner, &shared.camera, d);
            throw(kind, owner.id, from, vel, shared);
            if kind == ItemKind::Dokudango {
                owner.set_motion(MOTION_ITEM_TOSS, true, &shared.default);
            }
            return;
        }
        // A land mine 1000 ahead.
        ItemKind::Jirai => {
            let vel = aim(owner, &shared.camera, Vec3::new(0.0, 0.0, -1000.0));
            let from = from + IVec3::from_array(vel.map(i32::from));
            let fall = Fall {
                vel,
                ..Fall::default()
            };
            let item = Item::new(
                kind,
                Some(owner.id),
                from,
                State::LandMine(LandMine::Place, fall),
            );
            shared.items.add(item, &mut shared.collisions);
            return;
        }
        ItemKind::Nemurigusuri => {
            let vel = aim(owner, &shared.camera, Vec3::new(0.0, 0.0, -120.0));
            State::Orb(Use::Start, IVec3::from_array(vel.map(i32::from)), 0)
        }
        ItemKind::Rikimarukochan => {
            let vel = aim(owner, &shared.camera, Vec3::new(0.0, -120.0, -120.0));
            let y = angle(shared.rand.rand() % 4096);
            // Japan Rev 1's leaves the tilt of the model's last item: here none.
            let z = match shared.tables.edition {
                Edition::Jp1 => 0.0,
                _ => angle(shared.rand.rand() % 68),
            };
            decoy_turn = rot_yxz(Vec3::new(0.0, y, z));
            owner.set_motion(MOTION_ITEM_TOSS, true, &shared.default);
            let decoy = Decoy {
                mode: DecoyMode::Fall,
                count: match shared.tables.edition {
                    Edition::Eu => None,
                    _ => Some(3),
                },
                timer: ticks(shared.tables.video(), 90),
            };
            let fall = Fall {
                vel,
                ..Fall::default()
            };
            State::Decoy(decoy, fall)
        }
        // At Japan its way is turned as the owner faces then (`aim`), level.
        ItemKind::Kaengeki if shared.tables.edition.japan() => {
            let [x, _, z] = aim(owner, &shared.camera, Vec3::new(0.0, -120.0, -120.0));
            State::Fire(Use::Start, 10, IVec3::new(x.into(), 0, z.into()))
        }
        ItemKind::Kaengeki => State::Fire(Use::Start, 0, IVec3::new(0, 0, -60)),
        // Up at its own speed.
        ItemKind::Ninken => {
            let [vx, _, vz] = aim(owner, &shared.camera, Vec3::new(0.0, -120.0, -120.0));
            owner.set_motion(MOTION_ITEM_TOSS, true, &shared.default);
            let ally = Ally {
                mode: AllyMode::Fall,
                dog: None,
                timer: ticks(shared.tables.video(), 15),
            };
            let fall = Fall {
                vel: [vx, -250, vz],
                ..Fall::default()
            };
            State::Ally(ally, fall)
        }
        // The mode written without setting the camera's mode — a tick of following.
        ItemKind::TheWorld => {
            assert!(owner.player, "only the player has the grapple");
            shared.camera.mode = camera::Mode::Aim;
            State::Grapple
        }
        // Of the camera's owner; an enemy's flies at once (`enemy_knife`).
        ItemKind::Shuriken => {
            owner.aiming = true;
            State::Aim(5)
        }
        // Looking up a little; Japan's only marks the view first person.
        ItemKind::Kaginawa => {
            owner.aiming = true;
            let camera = &mut shared.camera;
            if camera.jp {
                camera.first_person = true;
            } else {
                camera.set_mode(camera::Mode::FirstPerson(camera::Look::Aim), owner);
            }
            (camera.pitch, camera.yaw) = (angle(-0x155), 0.0);
            State::Look
        }
        _ => unreachable!("ItemUse({kind:?}) is its caller's"),
    };
    let item = Item {
        turn: decoy_turn,
        ..Item::new(kind, Some(owner.id), from, state)
    };
    shared.items.add(item, &mut shared.collisions);
}

/// A shuriken of one not the camera's owner, fired by its motion: a knife from `from` at once at
/// `aim_target` of its facing.
pub(super) fn enemy_knife<'a>(
    owner: &mut Human,
    from: IVec3,
    others: impl IntoIterator<Item = &'a Human>,
    area: &Area,
    shared: &mut Shared,
) {
    use_one(owner, ItemKind::Shuriken);
    owner.aiming = false;
    let to = aim_target(owner.id, owner.rot, from, others, area, shared).0;
    knife_throw(owner.id, from, to, shared);
}

fn knife_throw(owner: usize, from: IVec3, to: IVec3, shared: &mut Shared) {
    let thr = Throw::new(
        from,
        to,
        (ONE / 4, ONE / 4, ticks(shared.tables.video(), 300)),
        &mut shared.rand,
    );
    let state = State::Knife(thr, 5, Trail::new(KNIFE_EDGE));
    let knife = Item::new(ItemKind::Shuriken, Some(owner), from, state);
    shared.items.add(knife, &mut shared.collisions);
}

/// Down but at 0 and `INFINITE`.
fn use_one(owner: &mut Human, kind: ItemKind) {
    let count = &mut owner.items[kind];
    if (*count != 0) && (*count != INFINITE) {
        *count -= 1;
    }
}

/// `Happou`: 8 stars from `from`, each at `aim_target` of `owner`'s facing turned by up to 256 at
/// random (the aim of `fire` is not theirs), turned as `owner`; `owner` grunts.
pub(super) fn stars<'a>(
    owner: &mut Human,
    from: IVec3,
    others: impl IntoIterator<Item = &'a Human> + Clone,
    area: &Area,
    shared: &mut Shared,
) {
    use_one(owner, ItemKind::Happou);
    owner.set_motion(MOTION_ITEM_TOSS, true, &shared.default);
    for _ in 0..8 {
        let spread = shared.rand.pm(256);
        let rot = owner.rot + Vec3::Y * angle(spread);
        let to = aim_target(owner.id, rot, from, others.clone(), area, shared).0;
        let thr = Throw::new(
            from,
            to,
            (ONE, ONE / 4, ticks(shared.tables.video(), 400)),
            &mut shared.rand,
        );
        let trail = Trail::new(STAR_EDGE.map(|p| rot_yxz(owner.rot) * p));
        let star = Item {
            turn: rot_yxz(owner.rot),
            ..Item::new(
                ItemKind::Happou,
                Some(owner.id),
                from,
                State::Star(thr, 8, trail),
            )
        };
        shared.items.add(star, &mut shared.collisions);
    }
    owner.se_here(SE_PLAYER_GRUNT, shared);
}

/// `owner`'s item of `kind` (a spike, smoke, a bomb, a bait) thrown from `from` at `vel`; a spike
/// drops with a sound.
pub(super) fn throw(kind: ItemKind, owner: usize, from: IVec3, vel: [i16; 3], shared: &mut Shared) {
    let fall = Fall {
        vel,
        ..Fall::default()
    };
    let state = match kind {
        ItemKind::Makibisi => State::Mine(Mine::Fall, fall),
        ItemKind::Smoke => {
            let fuse = if shared.tables.edition.japan() {
                30
            } else {
                ticks(shared.tables.video(), 10)
            };
            State::Smoke(Smoke::Fuse(fuse), fall)
        }
        // The fuse's ticks.
        ItemKind::Fire => State::Bomb(Bomb::Fuse(ticks(shared.tables.video(), 150)), fall),
        // Its owner's `MOTION_ITEM_TOSS` is the caller's.
        ItemKind::Dokudango => {
            let bait = Bait {
                mode: BaitMode::Lie,
                target: None,
                think: None,
                timer: ticks(shared.tables.video(), 10),
            };
            State::Bait(bait, fall)
        }
        _ => unreachable!("ItemUse({kind:?}) throws no {kind:?}"),
    };
    let item = Item::new(kind, Some(owner), from, state);
    shared.items.add(item, &mut shared.collisions);
    if kind == ItemKind::Makibisi {
        se_at(SE_MINE_DROP, from, shared);
    }
}

/// `d` turned as `owner` faces, or as the view looks from its eyes (`vec_angles`; Japan's — if the
/// last tick was in first person); the original's matrix product rounds down.
fn aim(owner: &Human, camera: &Camera, d: Vec3) -> [i16; 3] {
    let first_person = if camera.jp {
        camera.first_person
    } else {
        matches!(camera.mode, camera::Mode::FirstPerson(_))
    };
    let rot = if owner.player && first_person {
        view_angles(camera)
    } else {
        owner.rot
    };
    let d = rot_yxz(rot) * d;
    d.floor().as_ivec3().to_array().map(|v| v as i16)
}

/// The view's tilt and turn.
fn view_angles(camera: &Camera) -> Vec3 {
    vec_angles(camera.eye, camera.target)
}

/// The tilt and the turn of the way `from → to`.
pub(crate) fn vec_angles(from: Vec3, to: Vec3) -> Vec3 {
    let v = to - from;
    Vec3::new(v.y.atan2(v.xz().length()), (-v.x).atan2(-v.z), 0.0)
}

/// The edition's line of sight from `a` to `b`: the last sample with a floor under it.
fn sight_end(a: IVec3, b: IVec3, area: &Area, shared: &mut Shared) -> IVec3 {
    if shared.tables.edition.japan() {
        area.line_of_sight_jp(&mut shared.probe, a, b, 0).1
    } else {
        area.line_of_sight(&mut shared.probe, a, b, 0).1
    }
}

/// Along the ray of 17000 from `from` turned by `rot`, the nearest of the others alive in a
/// corridor of ±500 across and ±1000 up ahead of it (Japan's: in a cone, ±64 across and ±128 up at
/// 300 ahead) — the point of its part 0; with none, where the ray meets a floor (`sight_end`). And
/// whether it met one.
fn aim_target<'a>(
    id: usize,
    rot: Vec3,
    from: IVec3,
    humans: impl IntoIterator<Item = &'a Human>,
    area: &Area,
    shared: &mut Shared,
) -> (IVec3, bool) {
    let turn = rot_yxz(rot);
    let end = from + (turn * Vec3::new(0.0, 0.0, -17000.0)).as_ivec3();
    let mut to = sight_end(from, end, area, shared);
    let mut best = vec_length(to - from);
    let mut met = false;
    let edition = shared.tables.edition;
    for h in humans
        .into_iter()
        .filter(|h| alive(h, edition) && (h.id != id))
    {
        let p = h.part_at(0);
        let d = turn.transpose() * (p - from.as_vec3());
        let ahead = -d.z as i32;
        let within = || {
            if edition.japan() {
                let [x, y] = [d.x, d.y].map(|v| (v as i32).wrapping_mul(300) / ahead);
                (x.abs() < 64) && (y.abs() < 128)
            } else {
                (d.x.abs() < 500.0) && (d.y.abs() < 1000.0)
            }
        };
        if (ahead > 100) && (ahead < best) && within() {
            best = ahead;
            to = p.as_ivec3();
            met = true;
        }
    }
    (to, met)
}

/// An arrow of `owner` from `from` at whom it meets on the way to `to` (`aim_target`), along a
/// curve up by a quarter of the way.
pub(super) fn arrow<'a>(
    owner: usize,
    (from, to): (IVec3, IVec3),
    humans: impl IntoIterator<Item = &'a Human>,
    area: &Area,
    shared: &mut Shared,
) {
    let rot = vec_angles(from.as_vec3(), to.as_vec3());
    let to = aim_target(owner, rot, from, humans, area, shared).0;
    let thr = Throw::new(
        from,
        to,
        (0, ONE / 2, ticks(shared.tables.video(), 300)),
        &mut shared.rand,
    );
    let item = Item::new(
        ItemKind::Yumi,
        Some(owner),
        from,
        State::Arrow(Arrow::Fly(thr), 5),
    );
    shared.items.add(item, &mut shared.collisions);
}

/// A gun's shot of `owner` from `from` towards `to`.
pub(super) fn strike(owner: usize, (from, to): (IVec3, IVec3), shared: &mut Shared) {
    let item = Item::new(
        ItemKind::Gun,
        Some(owner),
        from,
        State::Strike(Strike::Swing, to),
    );
    shared.items.add(item, &mut shared.collisions);
}

/// `Kaen`: a puff of fire of `owner` from `from` going `vel` (its way at the start); only on odd
/// ticks, though the slot is given (`alloc`) on every one.
pub(super) fn blast(owner: usize, from: IVec3, vel: IVec3, shared: &mut Shared) {
    let items = &mut shared.items;
    let slot = items.alloc(&mut shared.collisions);
    if shared.frame & 1 == 0 {
        return;
    }
    items.free(slot, &mut shared.collisions);
    items.slots[slot] = Some(Item::new(
        ItemKind::Kaen,
        Some(owner),
        from,
        State::Blast(None, vel),
    ));
}

/// `LightningBolt`: a lightning bolt of `owner` from `from` towards `to`; the camera's owner's —
/// 4096 ahead as it faces or looks.
pub(super) fn lightning(owner: &Human, (from, to): (IVec3, IVec3), shared: &mut Shared) {
    let to = if owner.player {
        from + IVec3::from_array(
            aim(owner, &shared.camera, Vec3::new(0.0, 0.0, -4096.0)).map(i32::from),
        )
    } else {
        to
    };
    let rot = vec_angles(from.as_vec3(), to.as_vec3());
    let state = State::Lightning(Bolt::Start, from, rot, 0);
    let item = Item::new(ItemKind::LightningBolt, Some(owner.id), from, state);
    shared.items.add(item, &mut shared.collisions);
}

/// A dropped item's speed: aside up to 100, up 100 to 200, at random.
fn drop_vel(rand: &mut Rand) -> [i16; 3] {
    let vx = rand.pm(100) as i16;
    let vy = rand.range(-200, -100) as i16;
    let vz = rand.pm(100) as i16;
    [vx, vy, vz]
}

/// `owner`'s item of `kind` falls from `from` with a random speed.
pub(super) fn drop(kind: ItemKind, owner: usize, from: IVec3, area: &Area, shared: &mut Shared) {
    shared.items.trap(
        (kind, Some(owner)),
        from,
        drop_vel(&mut shared.rand),
        area,
        &mut shared.probe,
        &mut shared.collisions,
    );
}

/// One alive (at Japan: not dying), out of a scene, stops in `motion` with `action`.
fn stun(h: &mut Human, (motion, action): (i16, Action), shared: &mut Shared) {
    if (shared.scene_lock == SceneLock::Free) && alive(h, shared.tables.edition) {
        h.attack_end(&mut shared.collisions);
        h.motion.play(motion, &h.motions, &shared.default);
        h.action = action;
        h.step();
    }
}

/// Alive as items see it: at Japan, not dying (`Action::Death`) — one hurt to 0 still stands.
fn alive(h: &Human, edition: Edition) -> bool {
    if edition.japan() {
        h.action != Action::Death
    } else {
        h.hp > 0
    }
}

/// After the characters: every 10th tick the far items lose their boxes, then each item acts.
pub fn update(humans: &mut Vec<Human>, area: &Area, shared: &mut Shared) {
    if let Some((slot, lost)) = shared.items.lost.take() {
        let id = lost.owner.expect("a lost item has its owner");
        if let State::Ally(ally, _) = lost.state {
            if let Some(id) = ally.dog {
                dismiss(humans, id, shared);
            }
        } else if let State::Bait(mut bait, _) = lost.state {
            release(&mut bait, id, humans);
        } else if let State::Decoy(decoy, _) = lost.state {
            decoy_free(decoy, slot, humans, shared);
        } else {
            let owner = by_id_mut(humans, id);
            match lost.state {
                State::Disguise(..) => undress(owner, shared),
                State::Fire(..)
                    if (owner.motion.id == Some(MOTION_ITEM_USE))
                        && !shared.tables.edition.japan() =>
                {
                    owner.reset(shared)
                }
                State::Fire(..) => {}
                _ => owner.item_active = None,
            }
        }
    }
    if shared.frame.is_multiple_of(10) {
        shared
            .items
            .cull(shared.camera.eye.as_ivec3(), &mut shared.collisions);
    }
    for slot in 0..MAX {
        // Out of its slot while it acts; `None` back — it is gone (its box deleted by the handler).
        let Some(item) = shared.items.slots[slot].take() else {
            continue;
        };
        let item = match item.state {
            State::Trap(..) => trap(item, slot, humans, area, shared),
            State::Potion(_) => potion(item, slot, humans, area, shared),
            State::Smoke(..) => smoke(item, humans, area, shared),
            State::Mine(..) => mine(item, slot, area, shared),
            State::Bomb(..) => bomb(item, slot, humans, area, shared),
            State::LandMine(..) => land_mine(item, slot, humans, area, shared),
            State::Aim(_) => aim_update(item, slot, humans, area, shared),
            State::Knife(..) => knife(item, slot, area, shared),
            State::Look => look(item, humans, area, shared),
            State::Arrow(..) => arrow_update(item, slot, humans, area, shared),
            State::Strike(..) => strike_update(item, slot, humans, area, shared),
            State::Blast(..) => blast_update(item, slot, humans, area, shared),
            State::Lightning(..) => lightning_update(item, slot, humans, area, shared),
            State::Sparkle(_) => sparkle(item, slot, humans, shared),
            State::Effect(..) => effect(item, slot, humans, area, shared),
            State::Calm(_) => calm(item, slot, humans, shared),
            State::Disguise(..) => disguise(item, slot, humans, area, shared),
            State::Hold(..) => hold(item, slot, humans, area, shared),
            State::Toss(..) => toss(item, slot, humans, area, shared),
            State::Fire(..) => fire_update(item, slot, humans, area, shared),
            State::Grapple => grapple(item, slot, humans, area, shared),
            State::Orb(..) => orb(item, slot, humans, area, shared),
            State::Bait(..) => bait(item, slot, humans, area, shared),
            State::Decoy(..) => decoy(item, slot, humans, area, shared),
            State::Star(..) => star(item, slot, area, shared),
            State::Ally(..) => ally(item, humans, area, shared),
        };
        if item.is_some() {
            shared.items.slots[slot] = item;
        }
    }
}

/// The character `id` an item has (its owner, its target), on the stage.
fn by_id(humans: &[Human], id: usize) -> &Human {
    humans
        .iter()
        .find(|h| h.id == id)
        .expect("an item's character is on the stage")
}

fn by_id_mut(humans: &mut [Human], id: usize) -> &mut Human {
    humans
        .iter_mut()
        .find(|h| h.id == id)
        .expect("an item's character is on the stage")
}

/// Its use cut short, `owner`'s item falls from `from` and is gone; freed after its drop, as in the
/// original: the drop's slot is another one.
fn fall_from_hand(
    item: Item,
    slot: usize,
    (owner, from): (usize, IVec3),
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let kind = item.kind;
    shared.items.slots[slot] = Some(item);
    drop(kind, owner, from, area, shared);
    shared.items.free(slot, &mut shared.collisions);
    None
}

/// The first box the item's box touched.
fn touched(slot: usize, collisions: &mut Collisions) -> Option<usize> {
    touched_at(slot, collisions).map(|(c, _)| c)
}

/// `touched` and the way from the item's box to it.
fn touched_at(slot: usize, collisions: &mut Collisions) -> Option<(usize, IVec3)> {
    collisions
        .find(Owner::Item(slot))
        .filter(|&c| collisions[c].hit())
        .and_then(|c| collisions.next(c, None))
}

/// The first one the item's box touched is a character.
fn touched_one(slot: usize, collisions: &mut Collisions) -> bool {
    touched(slot, collisions).is_some_and(|c| collisions[c].owner.human().is_some())
}

/// The item's box anew.
fn rebox(item: &mut Item, slot: usize, size: i32, kind: Kind, collisions: &mut Collisions) {
    collisions.delete(Owner::Item(slot));
    let b = ItemBox { size, oy: 0, kind };
    Items::set_box(item, slot, b, collisions);
}

/// Falls; on the floor gets a passable box; one who walks onto it (`Action::Walk`, `ArmedWalk`)
/// stops (`MOTION_TRAPPED`) and 8 ticks later counts it, and it is gone. Drawn each tick.
fn trap(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let last = item.pos;
    let State::Trap(mode, fall) = &mut item.state else {
        unreachable!("a trap");
    };
    match mode {
        Trap::Fall => {
            fall.update(&mut item.pos, area, shared);
            match fall.state {
                FallState::Water => {
                    draw(item.kind, At::World, (last, item.pos), shared);
                    shared.collisions.delete(Owner::Item(slot));
                    return None;
                }
                FallState::Bounce | FallState::Rest => {
                    *mode = Trap::Armed;
                    rebox(
                        &mut item,
                        slot,
                        TRAP_SIZE,
                        Kind::PASS,
                        &mut shared.collisions,
                    );
                }
                _ => {}
            }
        }
        Trap::Armed => {
            let c = touched(slot, &mut shared.collisions);
            if let Some(id) = c.and_then(|c| shared.collisions[c].owner.human())
                && let Some(h) = humans.iter_mut().find(|h| h.id == id)
                && (h.motion.id != Some(MOTION_TRAPPED))
                && matches!(h.action, Action::ArmedWalk | Action::Walk)
            {
                stun(h, (MOTION_TRAPPED, Action::Fall), shared);
                item.owner = Some(id);
                *mode = Trap::Caught(0);
            }
        }
        Trap::Caught(timer) => {
            let owner = item.owner.expect("a caught item has its catcher");
            let owner = by_id_mut(humans, owner);
            let timer = *timer + 1;
            *mode = if owner.motion.id == Some(MOTION_TRAPPED) {
                Trap::Caught(timer)
            } else {
                fall.set(drop_vel(&mut shared.rand));
                Trap::Fall
            };
            if timer == ticks(shared.tables.video(), 10) {
                owner.se_here(SE_ITEM_ADD, shared);
                item_add(owner, item.kind);
                draw(item.kind, At::World, (last, item.pos), shared);
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
        }
    }
    draw(item.kind, At::World, (last, item.pos), shared);
    Some(item)
}

/// Its owner drinks (`MOTION_ITEM_DRINK`) with it in the hand (part 14, of a smaller model — 2); at
/// frame 45 the owner is healed whole, sparks round it. Cut short, it falls from the hand. Drawn in
/// the hand from frame 3.
fn potion(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Potion(mode) = &mut item.state else {
        unreachable!("a potion");
    };
    let id = item.owner.expect("a potion has its drinker");
    let owner = by_id_mut(humans, id);
    match mode {
        Use::Start => {
            stun(owner, (MOTION_ITEM_DRINK, Action::Item), shared);
            item.pos = IVec3::new(0, 50, 0);
            *mode = Use::Motion;
        }
        Use::Motion if owner.motion.id != Some(MOTION_ITEM_DRINK) => {
            let from = owner
                .part_point(owner.hand(), item.pos.as_vec3())
                .as_ivec3();
            return fall_from_hand(item, slot, (id, from), area, shared);
        }
        Use::Motion => {
            if owner.motion.frame == ticks(shared.tables.video(), 55) {
                *mode = Use::Active;
            } else if owner.motion.frame >= ticks(shared.tables.video(), 4) {
                let part = owner.hand();
                let at = At::Part { human: id, part };
                draw_scaled(item.kind, POTION_SCALE, at, (item.pos, item.pos), shared);
            }
        }
        Use::Active => {
            owner.hp = owner.max_hp;
            owner_sparks(owner, 0xFFFF7E, shared);
            owner.se_here(SE_HEAL, shared);
            return None;
        }
    }
    Some(item)
}

/// 20 sparks of `color` round `h`, rising.
fn owner_sparks(h: &Human, color: u32, shared: &mut Shared) {
    let at = h.pos.as_ivec3();
    let rand = &mut shared.rand;
    for _ in 0..20 {
        let x = at.x + rand.pm(500);
        let y = at.y + rand.range(-1200, -200);
        let z = at.z + rand.pm(500);
        let vy = rand.range(-30, -20) as i16;
        let n = rand.range(15, 31);
        shared
            .effects
            .spark(IVec3::new(x, y, z), [0, vy, 0], n, color);
    }
}

/// 26 ticks of `owner_sparks` round its owner.
fn sparkle(mut item: Item, slot: usize, humans: &[Human], shared: &mut Shared) -> Option<Item> {
    let id = item.owner.expect("sparks have their owner");
    let State::Sparkle(ticks) = &mut item.state else {
        unreachable!("sparks");
    };
    match ticks {
        None => *ticks = Some(0),
        Some(t) if *t == shared.tables.video().pick(26, 31) => {
            shared.collisions.delete(Owner::Item(slot));
            return None;
        }
        Some(n) => {
            *n += 1;
            owner_sparks(by_id(humans, id), 0x64C8DC, shared);
        }
    }
    Some(item)
}

/// Its owner raises it (`MOTION_ITEM_USE`); at the motion's end the stance and 375 ticks of
/// `item_active`, sparks from its chest and a haze over it every 64th tick. Cut short, it falls.
/// Freed, `item_active` of its owner is none, whatever it is then. Japan's raises it in
/// `MOTION_ITEM_HOLD`, active from its frame 55 without the stance, sparks from the chest every
/// tick instead of the haze.
fn effect(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Effect(mode, timer) = &mut item.state else {
        unreachable!("an effect");
    };
    let id = item.owner.expect("an effect has its owner");
    let owner = by_id_mut(humans, id);
    let video = shared.tables.video();
    let jp = shared.tables.edition.japan();
    let motion = apply_motion(jp);
    match mode {
        Use::Start => {
            owner.set_motion(motion, true, &shared.default);
            owner.se_here(SE_PLAYER_GRUNT, shared);
            *mode = Use::Motion;
        }
        Use::Motion if owner.motion.id != Some(motion) => {
            owner.item_active = None;
            let from = item.pos;
            return fall_from_hand(item, slot, (id, from), area, shared);
        }
        Use::Motion if jp => {
            if owner.motion.frame == ticks(video, 55) {
                owner.item_active = Some(item.kind);
                *timer = ticks(video, 450);
                *mode = Use::Active;
            }
        }
        Use::Motion => {
            if owner.ended() {
                let chest = owner.part_at(1).as_ivec3();
                owner.reset(shared);
                let sparks = Sparks {
                    spread: 600,
                    speed: 100,
                    n: 20,
                    life: 15,
                    color: 0xB48C1E,
                };
                shared.effects.sparks(chest, &sparks, &mut shared.rand);
                owner.item_active = Some(item.kind);
                *timer = ticks(video, 450);
                *mode = Use::Active;
            }
        }
        Use::Active => {
            *timer -= 1;
            if *timer == 0 {
                owner.item_active = None;
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
            if jp {
                let chest = owner.part_at(1).as_ivec3();
                let sparks = Sparks {
                    spread: 300,
                    speed: 20,
                    n: 4,
                    life: 15,
                    color: 0xB48C1E,
                };
                shared.effects.sparks(chest, &sparks, &mut shared.rand);
            } else if *timer & 0x3f == 0 {
                let rot = (shared.rand.rand() % 360) as i16;
                shared.effects.fade(Fade {
                    pos: IVec3::new(0, -1200, 400),
                    at: At::Model { human: id },
                    color0: [0x80; 3],
                    color1: [0; 3],
                    scale0: 0x1000,
                    scale1: 0x6000,
                    rot,
                    drot: 2,
                    img: 4,
                    t: 0,
                    len: 120,
                });
            }
        }
    }
    Some(item)
}

/// No alarm (at Japan it stays), `item_active` of its owner for 25 ticks (`think` does not see it).
fn calm(mut item: Item, slot: usize, humans: &mut [Human], shared: &mut Shared) -> Option<Item> {
    let State::Calm(timer) = &mut item.state else {
        unreachable!("a calm");
    };
    let id = item.owner.expect("a calm has its owner");
    let owner = by_id_mut(humans, id);
    match timer {
        None => {
            owner.item_active = Some(item.kind);
            if !shared.tables.edition.japan() {
                shared.ai.alarm = 0;
            }
            shared.sound.se_3d(SE_CALM, None, &shared.camera);
            *timer = Some(ticks(shared.tables.video(), 30));
        }
        Some(t) => {
            *t -= 1;
            if *t == 0 {
                owner.item_active = None;
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
        }
    }
    Some(item)
}

/// Its owner raises it (`MOTION_ITEM_USE`); at the motion's end the stance, the disguise before is
/// taken off, and the next tick 500 ticks of `Shapes::disguise` and `item_active` (`think` does not
/// see it, the alarm is −500). It ends in time, hit, dead, or by its owner's strike that stops or
/// kills (`MOTION_KILL_BEHIND` on). Cut short before, it falls. Smoke when it goes on and off.
/// Japan's raises it in `MOTION_ITEM_HOLD`, from its frame 56 without the stance; its own model
/// becomes `Shapes::owner`, and for 600 ticks it wears the model of a random other character but
/// animals and bosses — with none, it is gone.
fn disguise(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Disguise(mode, timer) = &mut item.state else {
        unreachable!("a disguise");
    };
    let jp = shared.tables.edition.japan();
    let motion = apply_motion(jp);
    let id = item.owner.expect("a disguise has its owner");
    let owner = by_id_mut(humans, id);
    match mode {
        Disguise::Start => {
            owner.set_motion(motion, true, &shared.default);
            owner.se_here(SE_PLAYER_GRUNT, shared);
            *mode = Disguise::Motion;
        }
        Disguise::Motion if owner.motion.id != Some(motion) => {
            let from = item.pos;
            return fall_from_hand(item, slot, (id, from), area, shared);
        }
        Disguise::Motion => {
            if (jp && (owner.motion.frame >= 56)) || (!jp && owner.ended()) {
                if !jp {
                    owner.reset(shared);
                }
                smoke_burst(owner.pos.as_ivec3(), shared);
                let worn = shared.items.slots.iter().position(|s| {
                    matches!(
                        s,
                        Some(Item {
                            state: State::Disguise(Disguise::Change | Disguise::Worn, _),
                            ..
                        })
                    )
                });
                *mode = Disguise::Change;
                if let Some(worn) = worn {
                    let wearer = shared.items.slots[worn].take().and_then(|it| it.owner);
                    shared.collisions.delete(Owner::Item(worn));
                    let wearer = humans
                        .iter_mut()
                        .find(|h| Some(h.id) == wearer)
                        .expect("the disguise's wearer is on the stage");
                    undress(wearer, shared);
                }
                if jp {
                    let own = by_id(humans, id).model.clone();
                    shared.shapes = Some(Shapes {
                        owner: own.clone(),
                        disguise: own,
                    });
                }
            }
        }
        Disguise::Change => {
            if jp {
                let own = owner.model.clone();
                // Every model of 15 parts has one hierarchy: the other's is worn whole, as the
                // original copies its meshes and offsets.
                let models: Vec<_> = humans
                    .iter()
                    .filter(|h| {
                        (h.kind & HUMAN_G_MASK != HUMAN_G_ANIMAL)
                            && (h.kind & HUMAN_G_MASK != HUMAN_G_BOSS)
                            && !Arc::ptr_eq(&h.model, &own)
                    })
                    .map(|h| h.model.clone())
                    .collect();
                let owner = by_id_mut(humans, id);
                if models.is_empty() {
                    undress(owner, shared);
                    shared.collisions.delete(Owner::Item(slot));
                    return None;
                }
                let model = &models[shared.rand.range(0, models.len() as i32) as usize];
                owner.wear(model);
                shared
                    .shapes
                    .as_mut()
                    .expect("Japan's own model is kept")
                    .disguise = model.clone();
            } else {
                owner.wear(&shapes(shared).disguise.clone());
            }
            let owner = by_id_mut(humans, id);
            *timer = ticks(shared.tables.video(), 600);
            shared.ai.alarm = -ticks::<i32>(shared.tables.video(), 600);
            owner.item_active = Some(item.kind);
            *mode = Disguise::Worn;
        }
        Disguise::Worn => {
            *timer -= 1;
            if (*timer <= 0)
                || (owner.action == Action::Hit)
                || (owner.action == Action::Death)
                || ((owner.action == Action::Strike)
                    && ((owner.motion.loops < 0)
                        || owner.motion.id.is_some_and(|m| m >= MOTION_KILL_BEHIND)))
            {
                smoke_burst(owner.pos.as_ivec3(), shared);
                undress(owner, shared);
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
        }
    }
    Some(item)
}

/// The motion that applies `Goshinfuda` and `Hensin` to its owner.
fn apply_motion(jp: bool) -> i16 {
    if jp {
        MOTION_ITEM_HOLD
    } else {
        MOTION_ITEM_USE
    }
}

/// Smoke of the disguise and of the dog.
fn smoke_burst(pos: IVec3, shared: &mut Shared) {
    shared
        .effects
        .smoke(pos, [0, -50, 0], 10, 6, &mut shared.rand);
}

/// The owner's and the disguise's shapes; Japan's (the disguise's shape and the other's model) once
/// `Hensin` is on.
fn shapes(shared: &Shared) -> &Shapes {
    shared.shapes.as_ref().expect("the disguise's shapes")
}

/// Freeing the one worn: the owner's own model, the stance if crouched (not at Japan).
fn undress(h: &mut Human, shared: &mut Shared) {
    h.wear(&shapes(shared).owner.clone());
    if (h.action == Action::Crouch) && !shared.tables.edition.japan() {
        h.reset(shared);
    }
    h.item_active = None;
}

/// Its owner dashes (`MOTION_ITEM_HOLD`): from the motion's second round for 62 ticks it moves by
/// the way ahead, up onto a floor no more than 500 above, ←/→ turn it and the way; the stance at
/// the end or at a button. Cut short before, it falls. Dust at the start, a fading trail every 4th
/// tick. Japan's holds the motion at frame 50 for 15 ticks in sparks, seen first person, without
/// turns or buttons.
fn hold(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    const TURN: i32 = 0x40;
    let State::Hold(mode, ofs, timer) = &mut item.state else {
        unreachable!("a dash");
    };
    let id = item.owner.expect("a dash has its owner");
    let owner = by_id_mut(humans, id);
    match mode {
        Use::Start => {
            owner.set_motion(MOTION_ITEM_HOLD, true, &shared.default);
            owner.se_here(SE_PLAYER_GRUNT, shared);
            *mode = Use::Motion;
        }
        Use::Motion if owner.motion.id != Some(MOTION_ITEM_HOLD) => {
            let from = item.pos;
            return fall_from_hand(item, slot, (id, from), area, shared);
        }
        Use::Motion if shared.tables.edition.japan() => {
            if owner.motion.frame == 50 {
                owner.motion.loops = -1;
                *timer = 15;
                *mode = Use::Active;
            }
        }
        Use::Motion => {
            if owner.ended() {
                owner.dust(0x96, 0xC, 8, shared);
                *timer = ticks(shared.tables.video(), 75);
                *mode = Use::Active;
            }
        }
        Use::Active => {
            if owner.motion.id != Some(MOTION_ITEM_HOLD) {
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
            let to = owner.pos.as_ivec3() + *ofs;
            if let Some(y) = floor_snap(to, area, shared) {
                owner.pos = to.with_y(y).as_vec3();
            }
            if shared.tables.edition.japan() {
                let sparks = Sparks {
                    spread: 1000,
                    speed: 20,
                    n: 5,
                    life: 30,
                    color: 0xFFFFFF,
                };
                let (effects, rand) = (&mut shared.effects, &mut shared.rand);
                effects.sparks(owner.pos.as_ivec3(), &sparks, rand);
                let first_person = camera::Mode::FirstPerson(camera::Look::Free);
                shared.camera.set_mode(first_person, owner);
                *timer -= 1;
                if *timer == 0 {
                    owner.reset(shared);
                    shared.camera.set_mode(camera::Mode::Follow, owner);
                    shared.collisions.delete(Owner::Item(slot));
                    return None;
                }
                return Some(item);
            }
            if *timer & 3 == 0 {
                let grey = [0x80; 3];
                shared.effects.fade(Fade {
                    pos: owner.pos.as_ivec3() - IVec3::new(0, 300, 0),
                    at: At::World,
                    color0: grey,
                    color1: [0; 3],
                    scale0: 0x2000,
                    scale1: 0x5000,
                    rot: 0,
                    drot: -30,
                    img: 3,
                    t: 0,
                    len: 16,
                });
            }
            if owner.player {
                shared.camera.set_mode(camera::Mode::Crouch, owner);
            }
            let turn = if owner.input.cur.contains(Buttons::RIGHT) {
                TURN
            } else if owner.input.cur.contains(Buttons::LEFT) {
                -TURN
            } else {
                0
            };
            if turn != 0 {
                owner.rot.y += angle(turn);
                *ofs = turn_y(*ofs, turn);
            }
            *timer -= 1;
            let buttons = Buttons::ATTACK | Buttons::JUMP | Buttons::CROUCH | Buttons::ITEM;
            if (*timer == 0) || (owner.input.trig.intersects(buttons)) {
                owner.reset(shared);
                shared.camera.set_mode(camera::Mode::Follow, owner);
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
        }
    }
    Some(item)
}

/// The floor's `y` under `p` (from 2000 above; Japan's from 1500, area flags 1) unless it is more
/// than 500 above `p`; `p.y` if the floor is below.
fn floor_snap(p: IVec3, area: &Area, shared: &mut Shared) -> Option<i32> {
    let (above, flags) = if shared.tables.edition.japan() {
        (1500, 1)
    } else {
        (2000, 0)
    };
    let ground = area.check(&mut shared.probe, p - IVec3::Y * above, 500, flags);
    ground.floor.filter(|&f| f >= p.y - 500).map(|f| f.min(p.y))
}

/// `v` turned about `y` by `units` by the console library's sine table, rounded down — a way turned tick after
/// tick stays where the original has it.
fn turn_y(v: IVec3, units: i32) -> IVec3 {
    let (s, c) = (ai::rsin(units), ai::rcos(units));
    IVec3::new((c * v.x + s * v.z) >> 12, v.y, (-s * v.x + c * v.z) >> 12)
}

/// Its owner lobs it (`MOTION_ITEM_LOB` in `Action::Fall`, again if the motion is cut short); at
/// frame 12 the stance, and it falls from the hand (part 13) as a trap.
fn toss(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Toss(mode, vel) = &mut item.state else {
        unreachable!("a toss");
    };
    let id = item.owner.expect("a toss has its owner");
    let owner = by_id_mut(humans, id);
    match mode {
        Use::Start => {
            stun(owner, (MOTION_ITEM_LOB, Action::Fall), shared);
            *mode = Use::Motion;
        }
        Use::Motion if owner.motion.id != Some(MOTION_ITEM_LOB) => *mode = Use::Start,
        Use::Motion if owner.motion.frame == ticks(shared.tables.video(), 15) => {
            let from = owner.part_at(13).as_ivec3();
            owner.reset(shared);
            let vel = *vel;
            item.kind = ItemKind::Gosikimai;
            into_trap(item, slot, (from, vel), area, shared);
            return None;
        }
        Use::Motion | Use::Active => {}
    }
    Some(item)
}

/// Its owner tosses it (`MOTION_ITEM_TOSS`); at frame 3 it leaves part 14 with a passable box and
/// flies 101 ticks. The first other one it touches is gone: one alive and awake falls asleep
/// (`MOTION_SLEEP`), an enemy but a boss to sleep by `Idle::Sleep`, its weapon put away, in smoke.
/// Off the floors it is gone too. It sparks in flight. Japan's puts one not dying to sleep (Rev 1's
/// — one asleep too), the weapon away without the motion.
fn orb(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let last = item.pos;
    let State::Orb(mode, vel, timer) = &mut item.state else {
        unreachable!("a sleeping orb");
    };
    let id = item.owner.expect("an orb has its tosser");
    let edition = shared.tables.edition;
    let jp = edition.japan();
    match mode {
        Use::Start | Use::Motion => {
            let owner = by_id_mut(humans, id);
            if *mode == Use::Start {
                owner.set_motion(MOTION_ITEM_TOSS, true, &shared.default);
                owner.se_here(SE_ORB_TOSS, shared);
                *mode = Use::Motion;
            } else if owner.motion.id != Some(MOTION_ITEM_TOSS) {
                shared.collisions.delete(Owner::Item(slot));
                return None;
            } else if owner.motion.frame == 3 {
                item.pos = owner.part_at(14).as_ivec3();
                *timer = 0;
                *mode = Use::Active;
                rebox(
                    &mut item,
                    slot,
                    ORB_SIZE,
                    Kind::PASS,
                    &mut shared.collisions,
                );
            }
        }
        Use::Active if *timer >= ticks(shared.tables.video(), 101) => {
            shared.collisions.delete(Owner::Item(slot));
            return None;
        }
        Use::Active => {
            item.pos += *vel;
            // Japan's pulses by its ticks before this one, turns at random, does not spark.
            let jp_pulse = jp.then(|| {
                let a = i32::from(*timer) % 20;
                let a = if a > 10 { 20 - a } else { a };
                (
                    a * 0x2000 / 20 + 0x4000,
                    shared.rand.rand() % 360 * ONE,
                    (a * 255 / 20) as u8,
                )
            });
            if !jp {
                let sparks = Sparks {
                    spread: 300,
                    speed: 10,
                    n: 2,
                    life: 10,
                    color: 0x6E6E6E,
                };
                shared.effects.sparks(item.pos, &sparks, &mut shared.rand);
            }
            *timer += 1;
            if let Some(h) = touched(slot, &mut shared.collisions)
                .and_then(|c| shared.collisions[c].owner.human())
                .filter(|&other| other != id)
                .and_then(|other| humans.iter_mut().find(|h| h.id == other))
            {
                // A part and a point by it, unused.
                let rand = &mut shared.rand;
                for _ in 0..usize::from(!h.model.parts.is_empty()) + 3 {
                    rand.rand();
                }
                se_at(SE_SMOKE, item.pos, shared);
                let rand = &mut shared.rand;
                shared
                    .effects
                    .smoke(h.pos.as_ivec3(), [0, -150, 0], 10, 30, rand);
                // Japan Rev 1's orb puts one asleep to sleep again.
                let awake = (edition == Edition::Jp1) || (h.motion.id != Some(MOTION_SLEEP));
                if alive(h, edition) && awake {
                    if (h.kind & HUMAN_G_MASK != HUMAN_G_BOSS) && (h.hp != -1) {
                        h.weapon_hold(false, &mut shared.collisions);
                        if !jp {
                            h.set_motion(MOTION_WEAPON_SHEATHE, true, &shared.default);
                        }
                        h.mind.think.idle = ai::Idle::Sleep;
                        h.state = AiState::Idle;
                    }
                    h.set_motion(MOTION_SLEEP, true, &shared.default);
                    h.voice(HumanSe::PainA, shared);
                }
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
            let p = item.pos;
            if area.floor(&mut shared.probe, p.x, p.y, p.z, 0).is_none() {
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
            // Pulsing and turning by the ticks it flew before this one.
            let t = i32::from(*timer) - 1;
            let (scale, rotate, c) = jp_pulse.unwrap_or_else(|| {
                let c = ai::rsin(t * 136) / 64 + 128;
                (c * 2 + 0x4000, t * 45 * ONE, c as u8)
            });
            let sprite = Sprite::sprite_draw(ORB_IMAGE, (last, p), scale, rotate, c, Blend::Add);
            shared.effects.sprites.push(sprite);
        }
    }
    Some(item)
}

/// Falls and lies 8 ticks; then on even ticks the nearest within `BAIT_RANGE` (no boss) is its
/// target — one calm and looking at its owner follows it (`Idle::Follow`); nearer than
/// `BAIT_EAT_RANGE` it eats it (`MOTION_ITEM_DRINK`, the bait in its hand), from frame 45 is
/// stunned at random for 500 ticks. Its owner nearer than `BAIT_TRAP_RANGE` picks it up. Drawn
/// until the stun. Japan's lures one alerted only if an animal (it calms down and puts its weapon
/// away), not one following already, needs no look at its owner, eats at once and is stunned in
/// `Action::Hit`.
fn bait(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Bait(bait, fall) = &mut item.state else {
        unreachable!("a bait");
    };
    let owner = item.owner.expect("a bait has its owner");
    let edition = shared.tables.edition;
    let jp = edition.japan();
    let last = item.pos;
    if matches!(bait.mode, BaitMode::Lie | BaitMode::Lure) {
        fall.update(&mut item.pos, area, shared);
        if fall.state == FallState::Water {
            release(bait, owner, humans);
            shared.collisions.delete(Owner::Item(slot));
            return None;
        }
    }
    let target = bait
        .target
        .and_then(|id| humans.iter().position(|h| h.id == id));
    match (bait.mode, target) {
        (BaitMode::Lie | BaitMode::Lure, _) => {
            draw(item.kind, At::World, (last, item.pos), shared);
        }
        (BaitMode::Eat, Some(t)) => {
            let h = &humans[t];
            let part = h.hand();
            let at = At::Part { human: h.id, part };
            draw(item.kind, at, (item.pos, item.pos), shared);
        }
        _ => {}
    }
    match bait.mode {
        BaitMode::Lie => {
            bait.timer -= 1;
            if bait.timer <= 0 {
                bait.mode = BaitMode::Lure;
            }
        }
        BaitMode::Lure if !shared.frame.is_multiple_of(2) => {}
        BaitMode::Lure => {
            // The search for the nearest: the owner counts only nearer than the best so far.
            let (mut best, mut best_dist, mut owner_dist) = (None, BAIT_RANGE, BAIT_RANGE);
            for (i, h) in humans.iter().enumerate() {
                let d = vec_length(h.pos.as_ivec3() - item.pos);
                if !alive(h, edition)
                    || (h.hp == -1)
                    || h.frozen()
                    || (d >= BAIT_RANGE)
                    || (h.kind & HUMAN_G_MASK == HUMAN_G_BOSS)
                    || (d >= best_dist)
                {
                    continue;
                }
                if h.id == owner {
                    owner_dist = d;
                } else {
                    (best, best_dist) = (Some(i), d);
                }
            }
            let trap_range = if jp {
                BAIT_TRAP_RANGE_JP
            } else {
                BAIT_TRAP_RANGE
            };
            if owner_dist < trap_range {
                release(bait, owner, humans);
                let from = item.pos;
                into_trap(item, slot, (from, [0; 3]), area, shared);
                return None;
            }
            let Some(best) = best else {
                return Some(item);
            };
            release(bait, owner, humans);
            let h = &mut humans[best];
            bait.target = Some(h.id);
            bait.think = None;
            let lured = if jp {
                (h.mind.think.idle != ai::Idle::Follow)
                    && ((h.state == AiState::Idle) || (h.kind & HUMAN_G_MASK == HUMAN_G_ANIMAL))
            } else {
                (h.look_at == Some(Look::Human(owner))) && (h.state == AiState::Idle)
            };
            if lured {
                if h.state != AiState::Idle {
                    h.set_motion(MOTION_WEAPON_SHEATHE, true, &shared.default);
                    h.state = AiState::Idle;
                }
                bait.think = Some(h.mind.think.idle);
                h.look_at = Some(Look::Item(slot));
                h.mind.think.idle = ai::Idle::Follow;
            }
            if (best_dist < BAIT_EAT_RANGE)
                && (jp
                    || (!matches!(h.action, Action::Hit | Action::Fall | Action::Strike)
                        && (h.hp > 0)))
            {
                stun(h, (MOTION_ITEM_DRINK, Action::Item), shared);
                item.pos = if h.model.parts.len() >= 15 {
                    IVec3::new(0, 50, 0)
                } else {
                    IVec3::new(0, 0, -150)
                };
                bait.mode = BaitMode::Eat;
            }
        }
        BaitMode::Eat => {
            let Some(t) = target else {
                shared.collisions.delete(Owner::Item(slot));
                return None;
            };
            let h = &mut humans[t];
            if h.motion.id != Some(MOTION_ITEM_DRINK) {
                item.pos = h.part_point(h.hand(), item.pos.as_vec3()).as_ivec3();
                fall.set(drop_vel(&mut shared.rand));
                bait.timer = ticks(shared.tables.video(), 30);
                bait.mode = BaitMode::Lie;
            } else if h.motion.frame == ticks(shared.tables.video(), 55) {
                let id = h.id;
                release(bait, owner, humans);
                bait.target = Some(id);
                if !jp {
                    humans[t].reset(shared);
                }
                bait.timer = ticks(shared.tables.video(), 600);
                bait.mode = BaitMode::Stun;
            } else if h.flags.contains(HumanFlags::ARMED)
                && (h.kind & HUMAN_G_MASK != HUMAN_G_ANIMAL)
            {
                h.reset(shared);
            }
        }
        BaitMode::Stun => {
            bait.timer -= 1;
            let Some(t) = target.filter(|&t| (bait.timer != 0) && alive(&humans[t], edition))
            else {
                release(bait, owner, humans);
                shared.collisions.delete(Owner::Item(slot));
                return None;
            };
            let h = &mut humans[t];
            let busy = if jp {
                h.action == Action::Hit
            } else {
                matches!(
                    h.action,
                    Action::Hit | Action::Fall | Action::Strike | Action::Item
                )
            };
            if !busy && (shared.rand.rand() % 30 < 3) {
                let motion = if h.kind & HUMAN_G_MASK == HUMAN_G_ANIMAL {
                    MOTION_HIT_F1
                } else {
                    MOTION_STUN
                };
                let action = if jp { Action::Hit } else { Action::Item };
                stun(h, (motion, action), shared);
                h.voice(HumanSe::PainA, shared);
            }
        }
    }
    Some(item)
}

/// Falls 75 ticks, then smokes — at EU with `DECOYS_MAX` about it falls back as an item; grows 16
/// ticks and gets a box. Every 25 ticks the others nearer than `DECOY_RANGE` (no boss) look at it
/// if it is nearer than what they look at. A strike throws it back, the fourth ends it; a push
/// throws it at random. In water it is gone. Falling it is drawn as a sprite, then as a model.
/// Japan's smokes silently, its box only passable; a character's strike throws it back in a flash,
/// anything else at random.
fn decoy(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Decoy(mut decoy, mut fall) = item.state.clone() else {
        unreachable!("a decoy");
    };
    let last = item.pos;
    let jp = shared.tables.edition.japan();
    fall.update(&mut item.pos, area, shared);
    if fall.state == FallState::Water {
        shared.collisions.delete(Owner::Item(slot));
        decoy_free(decoy, slot, humans, shared);
        return None;
    }
    match decoy.mode {
        DecoyMode::Fall => {
            decoy.timer -= 1;
            if decoy.timer == 0 {
                decoy.mode = DecoyMode::Grow;
                let rand = &mut shared.rand;
                shared.effects.smoke(item.pos, [0, -25, 0], 10, 6, rand);
                if !jp {
                    se_at(SE_SMOKE, item.pos, shared);
                }
                // Counted only at EU, the others are born with their count.
                if decoy.count.is_none() {
                    if shared.items.decoys == DECOYS_MAX {
                        shared.collisions.delete(Owner::Item(slot));
                        let owner = item.owner.expect("a decoy has its owner");
                        drop(item.kind, owner, item.pos, area, shared);
                        return None;
                    }
                    decoy.count = Some(3);
                    shared.items.decoys += 1;
                }
            }
            draw(item.kind, At::World, (last, item.pos), shared);
        }
        DecoyMode::Grow => {
            decoy.timer += 1;
            let scale = f32::from(decoy.timer) / 16.0;
            draw_model(
                PropKind::Decoy,
                slot,
                At::World,
                (last, item.pos),
                item.turn * scale,
                shared,
            );
            if decoy.timer >= 16 {
                shared.collisions.delete(Owner::Item(slot));
                let b = ItemBox {
                    size: DECOY_SIZE,
                    oy: DECOY_OY,
                    kind: if jp {
                        Kind::PASS
                    } else {
                        Kind::SOLID | Kind::PASS
                    },
                };
                Items::set_box(&mut item, slot, b, &mut shared.collisions);
                decoy.timer = 3;
                decoy.mode = DecoyMode::Active;
            }
        }
        DecoyMode::Active => {
            draw_model(
                PropKind::Decoy,
                slot,
                At::World,
                (last, item.pos),
                item.turn,
                shared,
            );
            let touched = touched_at(slot, &mut shared.collisions);
            decoy.timer -= 1;
            if decoy.timer == 0 {
                for i in 0..humans.len() {
                    let h = &humans[i];
                    let looked = match h.look_at {
                        Some(Look::Human(id)) => {
                            humans.iter().find(|o| o.id == id).map(|o| o.pos.as_ivec3())
                        }
                        Some(Look::Item(s)) if s == slot => Some(item.pos),
                        Some(Look::Item(s)) => shared.items.slots[s].as_ref().map(|it| it.pos),
                        None => None,
                    };
                    let at = h.pos.as_ivec3();
                    let d = vec_length(item.pos.wrapping_sub(at));
                    if (d < DECOY_RANGE)
                        && looked.is_some_and(|p| d < vec_length(p.wrapping_sub(at)))
                        && (h.kind & HUMAN_G_MASK != HUMAN_G_BOSS)
                    {
                        humans[i].look_at = Some(Look::Item(slot));
                    }
                }
                decoy.timer = ticks(shared.tables.video(), 30);
            } else if let Some((c, delta)) = touched {
                // The way to the box is 16-bit in the original.
                let [dx, dy, dz] = delta.to_array().map(|v| i32::from(v as i16));
                let Collision {
                    owner, kind, pos, ..
                } = shared.collisions[c];
                if (kind == Kind::STRIKE) && (!jp || owner.human().is_some()) {
                    let count = decoy.count.as_mut().expect("an active decoy is counted");
                    if *count == 0 {
                        let sparks = Sparks {
                            spread: 0,
                            speed: 30,
                            n: 30,
                            life: 30,
                            color: YELLOW,
                        };
                        shared.effects.sparks(item.pos, &sparks, &mut shared.rand);
                        if !jp {
                            se_at(SE_SMOKE, item.pos, shared);
                        }
                        shared.collisions.delete(Owner::Item(slot));
                        decoy_free(decoy, slot, humans, shared);
                        return None;
                    }
                    fall.set([-dx / 16, -100, -dz / 16].map(|v| v as i16));
                    *count -= 1;
                    if jp {
                        shared.effects.hit_flash(pos, 4 * ONE, 0, &mut shared.rand);
                    } else {
                        se_at(SE_HIT_BODY, item.pos, shared);
                    }
                } else if jp || (kind != Kind::PASS) {
                    let rand = &mut shared.rand;
                    let vx = -dx / 8 + rand.pm(10);
                    let vy = if !jp && (dy < -500) { 0 } else { -100 };
                    let vz = -dz / 8 + rand.pm(10);
                    fall.set([vx, vy, vz].map(|v| v as i16));
                }
            }
        }
    }
    item.state = State::Decoy(decoy, fall);
    Some(item)
}

/// Freeing: a counted decoy in `slot` is no more, those looking at it look at the camera's owner.
fn decoy_free(decoy: Decoy, slot: usize, humans: &mut [Human], shared: &mut Shared) {
    if decoy.count.is_none() {
        return;
    }
    let player = humans
        .iter()
        .find(|h| h.player)
        .expect("the camera has its owner")
        .id;
    for h in humans
        .iter_mut()
        .filter(|h| h.look_at == Some(Look::Item(slot)))
    {
        h.look_at = Some(Look::Human(player));
    }
    if shared.tables.edition == Edition::Eu {
        shared.items.decoys -= 1;
    }
}

/// The target, if still there and lured, gets its `think.idle` back and looks at the bait's owner.
/// `think` stays: a release after the stun gives it back again.
fn release(bait: &mut Bait, owner: usize, humans: &mut [Human]) {
    if let Some(id) = bait.target.take()
        && let Some(think) = bait.think
        && let Some(h) = humans.iter_mut().find(|h| h.id == id)
    {
        h.mind.think.idle = think;
        h.look_at = Some(Look::Human(owner));
    }
}

/// `trap` of a freed `item` in `slot` with its kind and owner from `from` with `vel`; at Japan
/// before `free`, the trap in another slot.
fn into_trap(
    item: Item,
    slot: usize,
    (from, vel): (IVec3, [i16; 3]),
    area: &Area,
    shared: &mut Shared,
) {
    let jp = shared.tables.edition.japan();
    let of = (item.kind, item.owner);
    if jp {
        shared.items.slots[slot] = Some(item);
    } else {
        shared.collisions.delete(Owner::Item(slot));
    }
    let (items, probe, collisions) = (&mut shared.items, &mut shared.probe, &mut shared.collisions);
    items.trap(of, from, vel, area, probe, collisions);
    if jp {
        items.free(slot, collisions);
    }
}

/// Its owner in `MOTION_ITEM_USE`; from the motion's second round for 32 ticks fire from 12 steps
/// ahead of where it was used, 2 steps a tick as the owner faces (or looks from its eyes), ←/→ turn
/// the owner. Cut short before, it falls; at the end, the stance. Japan's fires from tick 60 of the
/// motion for 34 ticks, the way it was used, without turns; cut short then, it waits out its time
/// without fire, and the stance at the end.
fn fire_update(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    const TURN: i32 = 0x20;
    let State::Fire(mode, timer, dir) = &mut item.state else {
        unreachable!("a fire");
    };
    let jp = shared.tables.edition.japan();
    let id = item.owner.expect("a fire has its owner");
    let owner = by_id_mut(humans, id);
    let in_use = owner.motion.id == Some(MOTION_ITEM_USE);
    match mode {
        Use::Start => {
            stun(owner, (MOTION_ITEM_USE, Action::Item), shared);
            owner.se_here(SE_PLAYER_GRUNT, shared);
            *mode = Use::Motion;
            if jp {
                *timer = 60;
            }
        }
        Use::Motion => {
            let on = if jp {
                *timer -= 1;
                *timer == 0
            } else {
                owner.ended()
            };
            if on {
                owner.se_here(SE_BLAST, shared);
                *timer = if jp {
                    35
                } else {
                    ticks(shared.tables.video(), 40)
                };
                *mode = Use::Active;
            }
            if !in_use {
                let from = item.pos;
                return fall_from_hand(item, slot, (id, from), area, shared);
            }
        }
        Use::Active => {
            if !in_use && !jp {
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
            *timer -= 1;
            if *timer == 0 {
                // Freeing one in use; Japan's resets whatever it is in.
                owner.reset(shared);
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
            if !in_use {
                return Some(item);
            }
            let d = if jp {
                *dir
            } else {
                if owner.input.cur.contains(Buttons::RIGHT) {
                    owner.rot.y += angle(TURN);
                } else if owner.input.cur.contains(Buttons::LEFT) {
                    owner.rot.y -= angle(TURN);
                }
                IVec3::from_array(aim(owner, &shared.camera, dir.as_vec3()).map(i32::from))
            };
            let from = item.pos + d * 12;
            // Back in its slot first: the puff's `alloc` takes another.
            shared.items.slots[slot] = Some(item);
            blast(id, from, d * 2, shared);
            return shared.items.slots[slot].take();
        }
    }
    Some(item)
}

/// While its owner holds △, the view aims; let go, `camera.aim` is where the view's ray in steps of
/// 1/32 of `vector_normal_ss` leaves the floors, the owner itself if it does not within 100 steps —
/// and nearer than `GRAPPLE_RANGE` the owner is there in sparks, then the view follows.
fn grapple(
    item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let id = item.owner.expect("the grapple has its owner");
    let owner = by_id_mut(humans, id);
    let camera = &mut shared.camera;
    if owner.input.cur.contains(Buttons::ITEM) {
        camera.set_mode(camera::Mode::FirstPerson(camera::Look::Aim), owner);
        shared.hud.sight();
        return Some(item);
    }
    let eye = camera.eye.as_ivec3();
    let dir = (camera.target.as_ivec3() - eye).as_i16vec3();
    let step = (vector_normal_ss(dir) / 32).as_ivec3();
    camera.aim = area
        .ray(&mut shared.probe, eye, step, 100)
        .map_or(owner.pos, IVec3::as_vec3);
    if vec_length(camera.aim.as_ivec3() - owner.pos.as_ivec3()) < GRAPPLE_RANGE {
        owner.pos = camera.aim;
        let sparks = Sparks {
            spread: 1000,
            speed: 20,
            n: 50,
            life: 60,
            color: 0xFFFFFF,
        };
        let aim = camera.aim.as_ivec3();
        shared.effects.sparks(aim, &sparks, &mut shared.rand);
    }
    camera.set_mode(camera::Mode::Follow, owner);
    shared.collisions.delete(Owner::Item(slot));
    None
}

/// Falls (in water it is gone); 8 ticks on (Japan's 30), 100 ticks of smoke: a puff every other
/// tick (Japan's every tick), and every 16th frame the others alive and awake within `SMOKE_RANGE`
/// writhe (`MOTION_STUN`) and cry.
fn smoke(mut item: Item, humans: &mut [Human], area: &Area, shared: &mut Shared) -> Option<Item> {
    let last = item.pos;
    let State::Smoke(mode, fall) = &mut item.state else {
        unreachable!("a smoke bomb");
    };
    fall.update(&mut item.pos, area, shared);
    if fall.state == FallState::Water {
        return None;
    }
    draw(item.kind, At::World, (last, item.pos), shared);
    match mode {
        Smoke::Fuse(timer) => {
            *timer -= 1;
            if *timer == 0 {
                se_at(SE_SMOKE, item.pos, shared);
                *mode = Smoke::Cloud(ticks(shared.tables.video(), 120));
            }
        }
        Smoke::Cloud(timer) => {
            *timer -= 1;
            if *timer == 0 {
                return None;
            }
            let jp = shared.tables.edition.japan();
            if jp || timer.is_multiple_of(2) {
                let rand = &mut shared.rand;
                shared.effects.smoke(item.pos, [0, -250, 0], 1, 3, rand);
            }
            if shared.frame.is_multiple_of(16) {
                for h in humans.iter_mut() {
                    if alive(h, shared.tables.edition)
                        && !h.frozen()
                        && (vec_length(h.pos.as_ivec3() - item.pos) < SMOKE_RANGE)
                        && (item.owner != Some(h.id))
                        && (h.motion.id != Some(MOTION_STUN))
                    {
                        stun(h, (MOTION_STUN, Action::Hit), shared);
                        h.voice(HumanSe::PainA, shared);
                    }
                }
            }
        }
    }
    Some(item)
}

/// The sound of effect `id` at `pos`.
fn se_at(id: i16, pos: IVec3, shared: &mut Shared) {
    shared.sound.se_3d(id, Some(pos.as_vec3()), &shared.camera);
}

/// Falls; on the floor gets a striking box (`damage` hurts by it); one who touches it takes it away
/// in red sparks. In water it is gone. Drawn while it stays. Japan's gets its box at the first
/// bounce (lying without one, never), and touched it stays 3 ticks more.
fn mine(mut item: Item, slot: usize, area: &Area, shared: &mut Shared) -> Option<Item> {
    let last = item.pos;
    let State::Mine(mode, fall) = &mut item.state else {
        unreachable!("a spike");
    };
    match mode {
        Mine::Fall => {
            fall.update(&mut item.pos, area, shared);
            let armed = if shared.tables.edition.japan() {
                FallState::Bounce
            } else {
                FallState::Rest
            };
            match fall.state {
                state if state == armed => {
                    *mode = Mine::Armed;
                    rebox(
                        &mut item,
                        slot,
                        MINE_SIZE,
                        Kind::STRIKE,
                        &mut shared.collisions,
                    );
                }
                FallState::Water => {
                    shared.collisions.delete(Owner::Item(slot));
                    return None;
                }
                _ => {}
            }
        }
        Mine::Armed => {
            if touched_one(slot, &mut shared.collisions) {
                let sparks = Sparks {
                    spread: 0,
                    speed: 20,
                    n: 10,
                    life: 15,
                    color: 0x7F0000,
                };
                shared.effects.sparks(item.pos, &sparks, &mut shared.rand);
                se_at(SE_HIT_BODY, item.pos, shared);
                if !shared.tables.edition.japan() {
                    shared.collisions.delete(Owner::Item(slot));
                    return None;
                }
                *mode = Mine::Caught(3);
            }
        }
        Mine::Caught(timer) => {
            *timer -= 1;
            if *timer == 0 {
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
        }
    }
    draw(item.kind, At::World, (last, item.pos), shared);
    Some(item)
}

/// A bomb's or a land mine's blast at `pos`: the explosion, `puffs` of its smoke rising at `rise`
/// and 20 of smoke going up at `up`, its sound.
fn explosion(pos: IVec3, puffs: i32, rise: i16, up: i16, shared: &mut Shared) {
    let (effects, rand) = (&mut shared.effects, &mut shared.rand);
    effects.explosion(pos, [0, -25, 0], rand);
    effects.explosion_smoke(pos, [75, rise, 75], puffs, rand);
    effects.smoke(pos, [0, up, 0], 20, 6, rand);
    se_at(SE_EXPLODE, pos, shared);
}

/// A random part of `h`.
fn random_part(h: &Human, rand: &mut Rand) -> usize {
    let parts = h.model.parts.len();
    if parts > 0 {
        rand.rand() as usize % parts
    } else {
        0
    }
}

/// A flare of 0x3000 within 100 of a random part of `h`, white for `t` ticks (taken after the
/// point).
fn flare_on(h: &Human, t: impl FnOnce(&mut Rand) -> i16, shared: &mut Shared) {
    let rand = &mut shared.rand;
    let part = random_part(h, rand);
    let pos = IVec3::new(rand.pm(100), rand.pm(100), rand.pm(100));
    let t = t(rand);
    let at = At::Part { human: h.id, part };
    shared.effects.flare(pos, 0x3000, t, at);
}

/// The first one the item's box touched, if a character.
fn touched_human<'a>(slot: usize, humans: &'a [Human], shared: &mut Shared) -> Option<&'a Human> {
    let id =
        touched(slot, &mut shared.collisions).and_then(|c| shared.collisions[c].owner.human())?;
    Some(by_id(humans, id))
}

/// Falls (in water it is gone), its fuse sparks; 9 ticks on it gets a passable box. Burnt down, one
/// in five lies on the floor as the stage's item (a dud); touched by one alive or by a striking
/// box, or burnt down, it explodes: a striking box of `BLAST_SIZE` for 3 ticks and the alarm, a
/// flare on one it hits. A dud smokes. Drawn each tick out of water.
fn bomb(
    mut item: Item,
    slot: usize,
    humans: &[Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Bomb(mut mode, mut fall) = item.state.clone() else {
        unreachable!("a bomb");
    };
    let last = item.pos;
    fall.update(&mut item.pos, area, shared);
    if fall.state == FallState::Water {
        shared.collisions.delete(Owner::Item(slot));
        return None;
    }
    draw(item.kind, At::World, (last, item.pos), shared);
    let rand = &mut shared.rand;
    let fuse = item.pos + IVec3::new(rand.pm(25), rand.pm(25), rand.pm(25));
    let life = rand.rand() % 20;
    shared.effects.spark(fuse, [0, -30, 0], life, YELLOW);
    match mode {
        Bomb::Fuse(timer) => {
            let timer = timer - 1;
            mode = Bomb::Fuse(timer);
            if timer == 0 {
                if shared.rand.rand() % 10 < 2 {
                    shared.collisions.delete(Owner::Item(slot));
                    let (probe, collisions) = (&mut shared.probe, &mut shared.collisions);
                    shared
                        .items
                        .place(item.kind, item.pos, area, probe, collisions);
                    let rand = &mut shared.rand;
                    shared.effects.puff(item.pos, [0, -100, 0], 10, rand);
                    return None;
                }
                mode = Bomb::Explode;
            } else {
                if timer == ticks(shared.tables.video(), 140) {
                    rebox(
                        &mut item,
                        slot,
                        BOMB_SIZE,
                        Kind::PASS,
                        &mut shared.collisions,
                    );
                }
                let sets_off = touched(slot, &mut shared.collisions).is_some_and(|c| {
                    let c = &shared.collisions[c];
                    c.owner.human().is_some() || (c.kind == Kind::STRIKE)
                });
                if sets_off {
                    mode = Bomb::Explode;
                }
            }
        }
        Bomb::Explode => {
            explosion(item.pos, 8, 120, -200, shared);
            rebox(
                &mut item,
                slot,
                BLAST_SIZE,
                Kind::STRIKE,
                &mut shared.collisions,
            );
            mode = Bomb::Blast(3);
            if !shared.tables.edition.japan() {
                ai::alarm_set(shared);
            }
        }
        Bomb::Blast(timer) => {
            let timer = timer - 1;
            mode = Bomb::Blast(timer);
            if timer == 0 {
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
            if let Some(h) = touched_human(slot, humans, shared) {
                flare_on(h, |_| 120, shared);
            }
        }
    }
    item.state = State::Bomb(mode, fall);
    Some(item)
}

/// Lies on the floor (up to 1500 above) with a passable box; off the floor or in water it goes back
/// to its owner's count. Touched by one alive it explodes: a striking box of `BLAST_SIZE` for 5
/// ticks and the alarm (not at Japan), 10 flares on one it hits. Drawn until its blast.
fn land_mine(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::LandMine(mut mode, fall) = item.state.clone() else {
        unreachable!("a land mine");
    };
    let (last, blast) = (item.pos, matches!(mode, LandMine::Blast(_)));
    match mode {
        LandMine::Place => {
            let p = item.pos;
            let floor = area.floor(&mut shared.probe, p.x, p.y, p.z, area::HIGH);
            match floor {
                Some(y) if shared.probe.flags & WATER == 0 => {
                    item.pos.y = y;
                    mode = LandMine::Armed;
                    rebox(
                        &mut item,
                        slot,
                        BOMB_SIZE,
                        Kind::PASS,
                        &mut shared.collisions,
                    );
                }
                _ => {
                    let owner = item.owner.expect("a land mine has its owner");
                    if let Some(owner) = humans.iter_mut().find(|h| h.id == owner)
                        && (owner.items[item.kind] != INFINITE)
                    {
                        owner.items[item.kind] += 1;
                    }
                    shared.collisions.delete(Owner::Item(slot));
                    return None;
                }
            }
        }
        LandMine::Armed => {
            if touched_one(slot, &mut shared.collisions) {
                rebox(
                    &mut item,
                    slot,
                    BLAST_SIZE,
                    Kind::STRIKE,
                    &mut shared.collisions,
                );
                mode = LandMine::Explode;
            }
        }
        LandMine::Explode => {
            explosion(item.pos, 10, 200, -400, shared);
            mode = LandMine::Blast(3);
            if !shared.tables.edition.japan() {
                ai::alarm_set(shared);
            }
        }
        LandMine::Blast(timer) => {
            if let Some(h) = touched_human(slot, humans, shared) {
                for _ in 0..10 {
                    flare_on(h, |rand| rand.range(60, 120) as i16, shared);
                }
            }
            if timer == 0 {
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
            mode = LandMine::Blast(timer - 1);
        }
    }
    if !blast {
        draw(item.kind, At::World, (last, item.pos), shared);
    }
    item.state = State::LandMine(mode, fall);
    Some(item)
}

/// While its owner holds △ in `MOTION_AIM`, the view aims (`camera::Mode::Aim`) once its timer runs
/// out; let go, a knife flies at `aim_target` — along the view from the eye, then the view stays
/// (`camera::Mode::Fixed`), or along the owner's facing if the view did not aim yet. With the flag
/// cleared (`act_aim`) it goes back to the count; out of the motion it falls. Japan's, with the
/// flag cleared, is lost and the view follows; fallen, it leaves the flag.
fn aim_update(
    mut item: Item,
    slot: usize,
    humans: &mut [Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Aim(timer) = &mut item.state else {
        unreachable!("a shuriken aimed");
    };
    let id = item.owner.expect("a shuriken aimed has its owner");
    let i = humans
        .iter()
        .position(|h| h.id == id)
        .expect("the one who aims is on the stage");
    let owner = &mut humans[i];
    let jp = shared.tables.edition.japan();
    if !owner.aiming {
        let view = if jp {
            camera::Mode::Follow
        } else {
            item_add(owner, item.kind);
            camera::Mode::FirstPerson(camera::Look::Free)
        };
        shared.camera.set_mode(view, owner);
        shared.collisions.delete(Owner::Item(slot));
        return None;
    }
    if owner.motion.id != Some(MOTION_AIM) {
        owner.aiming = jp;
        let from = item.pos;
        return fall_from_hand(item, slot, (id, from), area, shared);
    }
    *timer = timer.saturating_sub(1);
    if owner.input.cur.contains(Buttons::ITEM) {
        if *timer == 0 {
            shared
                .camera
                .set_mode(camera::Mode::FirstPerson(camera::Look::Aim), owner);
            shared.hud.sight();
        }
        return Some(item);
    }
    let viewed = *timer == 0;
    let (rot, from) = if viewed {
        (view_angles(&shared.camera), shared.camera.eye.as_ivec3())
    } else {
        (owner.rot, item.pos)
    };
    owner.aiming = false;
    let pos = item.pos;
    if jp {
        // Japan's frees it after the knife takes its slot.
        shared.items.slots[slot] = Some(item);
    } else {
        shared.collisions.delete(Owner::Item(slot));
    }
    if viewed {
        shared.camera.set_mode(camera::Mode::Fixed, &humans[i]);
    }
    let to = aim_target(id, rot, from, &*humans, area, shared).0;
    knife_throw(id, pos, to, shared);
    if jp {
        shared.items.free(slot, &mut shared.collisions);
    }
    None
}

/// Flies (`Throw`); 5 ticks on it gets a striking box (`damage` hurts by it). Touching one alive it
/// is gone; off a wall it raises the alarm (not at Japan); lying, it is the owner's item on the
/// floor to pick up again; in water it is gone. It flashes where it touches, sparks off a wall. It
/// faces the eye.
fn knife(mut item: Item, slot: usize, area: &Area, shared: &mut Shared) -> Option<Item> {
    let State::Knife(mut thr, mut timer, mut trail) = item.state.clone() else {
        unreachable!("a knife");
    };
    blade_step(
        &mut item,
        slot,
        (&mut thr, &mut timer, &mut trail),
        true,
        area,
        shared,
    );
    if blade_hit(slot, item.pos, shared) {
        return None;
    }
    if let Throw::Fall(fall) = &thr {
        match fall.state {
            FallState::Wall => {
                fallen_sparks(item.pos, shared);
                if !shared.tables.edition.japan() {
                    ai::alarm_set(shared);
                }
            }
            FallState::Bounce | FallState::Rest => {
                shared.collisions.delete(Owner::Item(slot));
                let (probe, collisions) = (&mut shared.probe, &mut shared.collisions);
                let (kind, pos) = (item.kind, item.pos);
                shared
                    .items
                    .trap((kind, item.owner), pos, [0; 3], area, probe, collisions);
                return None;
            }
            FallState::Water => {
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
            _ => {}
        }
    }
    item.state = State::Knife(thr, timer, trail);
    Some(item)
}

/// A knife's or a star's flight: flies (`Throw`), `timer` ticks on gets a striking box; drawn with
/// its trail, a knife's both turned to the eye at EU, spun round at the others.
fn blade_step(
    item: &mut Item,
    slot: usize,
    (thr, timer, trail): (&mut Throw, &mut u8, &mut Trail),
    knife: bool,
    area: &Area,
    shared: &mut Shared,
) {
    let last = item.pos;
    thr.update(&mut item.pos, area, shared);
    *timer = timer.wrapping_sub(1);
    if *timer == 0 {
        rebox(item, slot, BLADE_SIZE, Kind::STRIKE, &mut shared.collisions);
    }
    let mut world = Mat4::from_translation(item.pos.as_vec3());
    let kind = if knife {
        item.turn = rot_yxz(match shared.tables.edition {
            Edition::Eu => view_angles(&shared.camera),
            _ => Vec3::new(
                0.0,
                angle((shared.frame.wrapping_mul(682) % 4096) as i32),
                0.0,
            ),
        });
        world *= Mat4::from_mat3(item.turn);
        PropKind::Knife
    } else {
        PropKind::Star
    };
    draw_model(kind, slot, At::World, (last, item.pos), item.turn, shared);
    trail.draw(world, &mut shared.effects);
}

/// A knife or a star touching one alive flashes and loses its box.
fn blade_hit(slot: usize, pos: IVec3, shared: &mut Shared) -> bool {
    if !touched_one(slot, &mut shared.collisions) {
        return false;
    }
    shared.effects.hit_flash(pos, 4 * ONE, 2, &mut shared.rand);
    se_at(SE_HIT_BODY, pos, shared);
    shared.collisions.delete(Owner::Item(slot));
    true
}

/// The sparks and the clink of a star or a knife fallen.
fn fallen_sparks(pos: IVec3, shared: &mut Shared) {
    let sparks = Sparks {
        spread: 0,
        speed: 25,
        n: 10,
        life: 10,
        color: YELLOW,
    };
    shared.effects.sparks(pos, &sparks, &mut shared.rand);
    se_at(SE_HIT_HARD, pos, shared);
}

/// Flies (`Throw`); 8 ticks on it gets a striking box (`damage` hurts by it). Fallen, it is gone in
/// sparks; touching a character it flashes, loses its box and flies on.
fn star(mut item: Item, slot: usize, area: &Area, shared: &mut Shared) -> Option<Item> {
    let State::Star(mut thr, mut timer, mut trail) = item.state.clone() else {
        unreachable!("a star");
    };
    blade_step(
        &mut item,
        slot,
        (&mut thr, &mut timer, &mut trail),
        false,
        area,
        shared,
    );
    if let Throw::Fall(fall) = &thr
        && (fall.state != FallState::Air)
    {
        fallen_sparks(item.pos, shared);
        shared.collisions.delete(Owner::Item(slot));
        return None;
    }
    blade_hit(slot, item.pos, shared);
    item.state = State::Star(thr, timer, trail);
    Some(item)
}

/// Falls 12 ticks (lying, it is an item of the stage; in water it is gone), then the hidden dog
/// (the ninken, born the first time, the last character) comes out on the floor under it — none
/// there or the dog already out, it falls 12 more — facing as its owner, at rest and calm, for 1500
/// ticks. Every 15th tick, unless hit, falling or striking, it goes for the nearest one in
/// `ALLY_RANGE` but its owner, armed, in the attack (`think` 0x5449); with none, it puts its weapon
/// away once, without a mind, looking at its owner. Its time out, it dead or frozen far from the
/// camera's owner (`cull`), it drops what it has and hides. It comes and goes in smoke. Japan's
/// comes out as it was when it hid, for 1800 ticks, and ends only in time or dead; every 15th tick,
/// with none near, it has no mind and looks at no one. At Japan Rev 1 it is the owner's again while
/// a dog is on the stage, lies on without becoming the stage's, and the dog is born where it comes
/// out and deleted where it hides.
fn ally(mut item: Item, humans: &mut Vec<Human>, area: &Area, shared: &mut Shared) -> Option<Item> {
    let State::Ally(mut ally, mut fall) = item.state.clone() else {
        unreachable!("an ally");
    };
    let owner = item.owner.expect("an ally has its owner");
    let edition = shared.tables.edition;
    let jp = edition.japan();
    let ninken = super::ninken(edition);
    match ally.mode {
        AllyMode::Fall => {
            if (edition == Edition::Jp1) && humans.iter().any(|h| h.kind == ninken) {
                item_add(by_id_mut(humans, owner), item.kind);
                return None;
            }
            let last = item.pos;
            fall.update(&mut item.pos, area, shared);
            match fall.state {
                FallState::Water => return None,
                FallState::Rest if edition != Edition::Jp1 => {
                    let (probe, collisions) = (&mut shared.probe, &mut shared.collisions);
                    shared
                        .items
                        .place(item.kind, item.pos, area, probe, collisions);
                    return None;
                }
                _ => {}
            }
            ally.timer -= 1;
            if ally.timer <= 0 {
                ally.mode = AllyMode::Appear;
            }
            draw(item.kind, At::World, (last, item.pos), shared);
        }
        AllyMode::Appear => {
            let mut found = humans.iter().position(|h| h.kind == ninken);
            if !jp && found.is_none() {
                let dog = shared.ally.clone().expect("the stage has the ally's type");
                let mut dog = dog.born((Vec3::splat(HIDDEN), 0.0), area, shared);
                dog.flags.insert(HumanFlags::FROZEN);
                humans.push(dog);
                found = Some(humans.len() - 1);
            }
            // Japan's dummy, made at the stage's start, is born here, frozen until it comes out;
            // Rev 1's dog is new.
            let hidden = (edition == Edition::Jp1) || found.is_none_or(|i| humans[i].frozen());
            match floor_snap(item.pos, area, shared) {
                Some(y) if hidden => {
                    let at = item.pos.with_y(y);
                    smoke_burst(at, shared);
                    se_at(SE_SMOKE, at, shared);
                    let rot = by_id(humans, owner).rot;
                    let i = match found.filter(|_| edition != Edition::Jp1) {
                        Some(i) => i,
                        None => {
                            let dog = shared.ally.clone().expect("the stage has the ally's type");
                            humans.push(dog.born((at.as_vec3(), rot.y), area, shared));
                            humans.len() - 1
                        }
                    };
                    let dog = &mut humans[i];
                    dog.pos = at.as_vec3();
                    dog.rot = rot;
                    if edition == Edition::Jp {
                        dog.flags.remove(HumanFlags::FROZEN);
                        dog.action = Action::Stand;
                        dog.hp = dog.max_hp;
                    } else if !jp {
                        dog.action = Action::Stand;
                        dog.hp = dog.max_hp;
                        dog.weapon_hold(false, &mut shared.collisions);
                        dog.set_motion(MOTION_WEAPON_SHEATHE, true, &shared.default);
                        (dog.state, dog.flags, dog.contact) = Default::default();
                        dog.look_at = Some(Look::Human(owner));
                        dog.motion.frame = 0;
                        dog.motion.update(true);
                        dog.set_body_active(true, &mut shared.collisions);
                        dog.parts_hidden = false;
                        dog.vel.y = 0.0;
                    }
                    // Drawn from here, not on its way from where it hid.
                    (dog.last.pos, dog.last.rot) = (dog.pos, dog.rot);
                    ally.dog = Some(dog.id);
                    ally.mode = AllyMode::Active;
                    ally.timer = ticks(shared.tables.video(), 1800);
                }
                _ => {
                    ally.mode = AllyMode::Fall;
                    ally.timer = ticks(shared.tables.video(), 15);
                }
            }
        }
        AllyMode::Active => {
            let id = ally.dog.expect("an active ally has its dog");
            let i = humans.iter().position(|h| h.id == id);
            let i = i.expect("the dog stays on the stage");
            ally.timer -= 1;
            let (dog, mut others) = Others::split(humans, i);
            let gone = if jp {
                dog.action == Action::Death
            } else {
                (dog.hp <= 0) || dog.frozen()
            };
            if (ally.timer <= 0) || gone {
                smoke_burst(dog.pos.as_ivec3(), shared);
                se_at(SE_SMOKE, dog.pos.as_ivec3(), shared);
                dog.items_drop(area, shared);
                dismiss(humans, id, shared);
                return None;
            }
            if shared.frame.is_multiple_of(15)
                && (jp || !matches!(dog.action, Action::Hit | Action::Fall | Action::Strike))
            {
                let flags = |others: &mut Others, flags| {
                    let o = others
                        .get_mut(owner)
                        .expect("an ally's owner is on the stage");
                    std::mem::replace(&mut o.flags, flags)
                };
                let was = flags(&mut others, HumanFlags::FROZEN);
                let near = dog.nearest(&others, ALLY_RANGE).map(|e| e.id);
                flags(&mut others, was);
                match near {
                    Some(e) if dog.look_at != Some(Look::Human(e)) => {
                        dog.ai_init(ai::THINK_DOG);
                        dog.look_at = Some(Look::Human(e));
                        dog.state = dog.state.or_attack();
                        dog.weapon_hold(true, &mut shared.collisions);
                        dog.set_motion(MOTION_WEAPON_DRAW, true, &shared.default);
                    }
                    Some(_) => {}
                    None if jp => {
                        dog.ai_init(ai::THINK_NONE);
                        dog.look_at = None;
                    }
                    None if dog.look_at != Some(Look::Human(owner)) => {
                        dog.weapon_hold(false, &mut shared.collisions);
                        dog.set_motion(MOTION_WEAPON_SHEATHE, true, &shared.default);
                        dog.state = AiState::Idle;
                        dog.ai_init(ai::THINK_NONE);
                        dog.look_at = Some(Look::Human(owner));
                    }
                    None => {}
                }
            }
        }
    }
    item.state = State::Ally(ally, fall);
    Some(item)
}

/// Freeing: the dog in the stance, frozen, hidden; its body's box stays active, as in the original.
/// Japan Rev 1's is deleted; who looked at it looks at no one.
fn dismiss(humans: &mut Vec<Human>, id: usize, shared: &mut Shared) {
    let i = humans.iter().position(|h| h.id == id);
    let i = i.expect("the dog is on the stage");
    if shared.tables.edition == Edition::Jp1 {
        let mut dog = humans.swap_remove(i);
        dog.attack_end(&mut shared.collisions);
        shared.collisions.delete(dog.body_owner());
        for h in humans
            .iter_mut()
            .filter(|h| h.look_at == Some(Look::Human(id)))
        {
            h.look_at = None;
        }
        return;
    }
    let dog = &mut humans[i];
    dog.reset(shared);
    dog.flags.insert(HumanFlags::FROZEN);
    dog.pos = Vec3::splat(if shared.tables.edition.japan() {
        HIDDEN_JP
    } else {
        HIDDEN
    });
}

/// One more of `kind`, unless it never runs out.
fn item_add(h: &mut Human, kind: ItemKind) {
    let count = &mut h.items[kind];
    if *count != INFINITE {
        *count += 1;
    }
}

/// Flies (`Throw`); 5 ticks on it gets a striking box (`damage` hurts by it). Touching a
/// character's weapon (a box of `STRIKE`) it is gone, else it sticks in a random part of it for 100
/// ticks; touching an item it flies on. Lying or off a wall it sticks there 25 ticks, in water it
/// is gone. Then it blinks 12 ticks and is gone. It flashes where it sticks in a character, sparks
/// where it sticks in the stage. It flies point first, spinning; it is not drawn in the tick it
/// falls, nor every other tick blinking.
fn arrow_update(
    mut item: Item,
    slot: usize,
    humans: &[Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Arrow(arrow, mut timer) = item.state.clone() else {
        unreachable!("an arrow");
    };
    let last = item.pos;
    timer = timer.wrapping_sub(1);
    let arrow = match arrow {
        Arrow::Fly(mut thr) => {
            thr.update(&mut item.pos, area, shared);
            if timer == 0 {
                rebox(
                    &mut item,
                    slot,
                    BLADE_SIZE,
                    Kind::STRIKE,
                    &mut shared.collisions,
                );
            }
            let touched = touched(slot, &mut shared.collisions);
            let fell = match &thr {
                Throw::Fall(fall) if fall.state != FallState::Air => Some(fall.state),
                _ => None,
            };
            if let Some(c) = touched {
                match shared.collisions[c].owner.human() {
                    Some(_) if shared.collisions[c].kind.contains(Kind::STRIKE) => {
                        shared.collisions.delete(Owner::Item(slot));
                        return None;
                    }
                    Some(id) => {
                        let h = by_id(humans, id);
                        let rand = &mut shared.rand;
                        let part = random_part(h, rand);
                        let at = h.part_at(part).as_ivec3();
                        shared.effects.hit_flash(at, 6 * ONE, 2, rand);
                        se_at(SE_HIT_BODY, at, shared);
                        shared.collisions.delete(Owner::Item(slot));
                        // Its turn in the part, at the part's origin.
                        let world = h.world()[part];
                        item.turn = Mat3::from_mat4(world).inverse() * item.turn;
                        item.pos = IVec3::ZERO;
                        timer = ticks(shared.tables.video(), 120);
                        Arrow::Stuck(Some((id, part)))
                    }
                    None => Arrow::Fly(thr),
                }
            } else if let Some(fell) = fell {
                shared.collisions.delete(Owner::Item(slot));
                if fell == FallState::Water {
                    return None;
                }
                se_at(SE_HIT_HARD, item.pos, shared);
                let sparks = Sparks {
                    spread: 0,
                    speed: 25,
                    n: 30,
                    life: 30,
                    color: YELLOW,
                };
                shared.effects.sparks(item.pos, &sparks, &mut shared.rand);
                item.state = State::Arrow(Arrow::Stuck(None), ticks(shared.tables.video(), 30));
                return Some(item);
            } else {
                Arrow::Fly(thr)
            }
        }
        Arrow::Stuck(on) if timer == 0 => {
            timer = ticks(shared.tables.video(), 15);
            Arrow::Blink(on)
        }
        Arrow::Blink(_) if timer == 0 => return None,
        arrow => arrow,
    };
    let at = match arrow {
        Arrow::Fly(_) => {
            let rot = vec_angles(last.as_vec3(), item.pos.as_vec3());
            let spin = angle(((shared.frame & 0xF) << 8) as i32);
            item.turn = rot_yxz(Vec3::new(rot.x, rot.y, spin));
            At::World
        }
        Arrow::Stuck(Some((human, part))) | Arrow::Blink(Some((human, part))) => {
            At::Part { human, part }
        }
        Arrow::Stuck(None) | Arrow::Blink(None) => At::World,
    };
    if (!matches!(arrow, Arrow::Blink(_))) || ((timer & 1) == 0) {
        let last = if at == At::World { last } else { item.pos };
        draw_model(
            PropKind::Arrow,
            slot,
            at,
            (last, item.pos),
            item.turn,
            shared,
        );
    }
    item.state = State::Arrow(arrow, timer);
    Some(item)
}

/// The muzzle flashes; a tick later the shot is at whom it meets on the way to its point
/// (`aim_target`) with a striking box (`damage` hurts by it), flashing and spraying sparks back
/// along its owner's facing — red at one it meets, yellow else — and a tick after that it is gone.
fn strike_update(
    mut item: Item,
    slot: usize,
    humans: &[Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Strike(mode, to) = item.state else {
        unreachable!("a gun's shot");
    };
    let mode = match mode {
        Strike::Swing => {
            let (effects, rand) = (&mut shared.effects, &mut shared.rand);
            effects.hit_flash(item.pos, 2 * ONE, 0, rand);
            let sparks = Sparks {
                spread: 100,
                speed: 10,
                n: 10,
                life: 10,
                color: 0x7F7F7F,
            };
            effects.sparks(item.pos, &sparks, rand);
            Strike::Hit
        }
        Strike::Hit => {
            let owner = item.owner.expect("a shot has its owner");
            // Japan's goes as its owner faces.
            let rot = if shared.tables.edition.japan() {
                by_id(humans, owner).rot
            } else {
                vec_angles(item.pos.as_vec3(), to.as_vec3())
            };
            let (out, met) = aim_target(owner, rot, item.pos, humans, area, shared);
            item.pos = out;
            rebox(
                &mut item,
                slot,
                STRIKE_SIZE,
                Kind::STRIKE,
                &mut shared.collisions,
            );
            let facing = by_id(humans, owner).rot.with_z(0.0);
            let dir = (rot_yxz(facing) * Vec3::new(0.0, 0.0, 150.0))
                .floor()
                .as_ivec3();
            let (scale, color) = if met { (6, 0xFF0000) } else { (4, YELLOW) };
            let (effects, rand) = (&mut shared.effects, &mut shared.rand);
            effects.hit_flash(out, scale * ONE, 0, rand);
            let spray = Spray {
                vel: dir.to_array().map(|v| v as i16),
                spread: 100,
                n: 15,
                life: 10,
                color,
            };
            effects.spray(out, &spray, rand);
            se_at(
                if met { SE_STRIKE_BODY } else { SE_STRIKE_HARD },
                out,
                shared,
            );
            Strike::End
        }
        Strike::End => {
            shared.collisions.delete(Owner::Item(slot));
            return None;
        }
    };
    item.state = State::Strike(mode, to);
    Some(item)
}

/// A tick after it starts, the puff goes faster and faster (`vel · t² / 100`) for 17 ticks; on the
/// 10th it gets a striking box (`damage` hurts by it), a flare on a random part of the one it
/// touches; off the floors it is gone.
fn blast_update(
    mut item: Item,
    slot: usize,
    humans: &[Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Blast(timer, vel) = item.state else {
        unreachable!("a puff of fire");
    };
    let t = match timer {
        None => 0,
        Some(t) if t > ticks(shared.tables.video(), 20) => {
            shared.collisions.delete(Owner::Item(slot));
            return None;
        }
        Some(t) => {
            let last = item.pos;
            let (tt, fade) = (
                i32::from(t) * i32::from(t),
                ticks::<i32>(shared.tables.video(), 20),
            );
            item.pos += vel * tt / 100;
            let rand = &mut shared.rand;
            let c = (rand.rand() % 25 - 26 - i32::from(t) * 230 / fade) as u8;
            let rotate = rand.rand() % 360 * ONE;
            if t == 10 {
                rebox(
                    &mut item,
                    slot,
                    FIRE_SIZE,
                    Kind::STRIKE,
                    &mut shared.collisions,
                );
            }
            if let Some(h) = touched_human(slot, humans, shared) {
                flare_on(h, |_| 60, shared);
            }
            let p = item.pos;
            if area.floor(&mut shared.probe, p.x, p.y, p.z, 0).is_none() {
                shared.collisions.delete(Owner::Item(slot));
                return None;
            }
            // The glow is sorted first into the same depth: drawn after the puff.
            let scale = (tt << 12) / 50 + ONE;
            let glow = ((255 - i32::from(c)) / 3) as u8;
            let (blast, glow_image) = match shared.tables.edition.japan() {
                true => (JP_BLAST_IMAGE, JP_GLOW_IMAGE),
                false => (BLAST_IMAGE, GLOW_IMAGE),
            };
            let sprites = &mut shared.effects.sprites;
            sprites.push(Sprite::sprite_draw(
                blast,
                (last, p),
                scale,
                rotate,
                c,
                Blend::Add,
            ));
            sprites.push(Sprite::sprite_draw(
                glow_image,
                (last, p),
                scale,
                rotate,
                glow,
                Blend::Subtract,
            ));
            t + 1
        }
    };
    item.state = State::Blast(Some(t), vel);
    Some(item)
}

/// For 13 ticks the bolt strikes whom it meets on its way (`aim_target`), aiming anew every tick of
/// `Shared::frame % 3 == 0`, with a striking box (`damage` hurts by it); every 4th frame sparks
/// where it strikes and a flash where it starts. The camera's owner's thunders at the start.
fn lightning_update(
    mut item: Item,
    slot: usize,
    humans: &[Human],
    area: &Area,
    shared: &mut Shared,
) -> Option<Item> {
    let State::Lightning(mut mode, from, rot, mut timer) = item.state else {
        unreachable!("a lightning bolt");
    };
    match mode {
        Bolt::Start => {
            timer = ticks(shared.tables.video(), 15);
            mode = Bolt::Aim;
            if humans
                .iter()
                .any(|h| h.player && (Some(h.id) == item.owner))
            {
                shared.sound.se_3d(SE_THUNDER, None, &shared.camera);
            }
        }
        Bolt::Aim => {
            let owner = item.owner.expect("a bolt has its owner");
            item.pos = aim_target(owner, rot, from, humans, area, shared).0;
            rebox(
                &mut item,
                slot,
                STRIKE_SIZE,
                Kind::STRIKE,
                &mut shared.collisions,
            );
            mode = Bolt::Hold;
        }
        Bolt::Hold if shared.frame.is_multiple_of(3) => mode = Bolt::Aim,
        Bolt::Hold => {}
    }
    // A bend within 80 every 200 of the way, the last short of `item.pos`.
    let n = vec_length(item.pos - from) / 200;
    let mut bolt = vec![from];
    for i in 1..n {
        let bend = (item.pos - from) * i / n + from;
        bolt.push(bend + IVec3::from_array([(); 3].map(|_| shared.rand.pm(80))));
        // A branch of depth 0, which draws nothing, takes a roll.
        shared.rand.rand();
    }
    shared.effects.bolts.push(bolt);
    if shared.frame & 3 == 0 {
        let (effects, rand) = (&mut shared.effects, &mut shared.rand);
        let sparks = Sparks {
            spread: 200,
            speed: 20,
            n: 10,
            life: 20,
            color: 0xFFFF78,
        };
        effects.sparks(item.pos, &sparks, rand);
        effects.hit_flash(from, 4 * ONE, 1, rand);
    }
    if timer <= 0 {
        shared.collisions.delete(Owner::Item(slot));
        return None;
    }
    item.state = State::Lightning(mode, from, rot, timer - 1);
    Some(item)
}

/// While its owner holds △ in `MOTION_HOOK_THROW`, the view aims; let go, `camera.aim` is where the
/// view's ray of 20000 (Japan's 17000) leaves the floors (`sight_end`) and 1/16 of the ray on — the
/// owner itself if the view looks down or the point is farther than `LOOK_RANGE` — and the view
/// stays (`camera::Mode::Fixed`). With the flag cleared (`act_hook`) the view is first person again
/// (Japan's follows); out of the motion it is gone.
fn look(item: Item, humans: &mut [Human], area: &Area, shared: &mut Shared) -> Option<Item> {
    let id = item.owner.expect("the hook has its owner");
    let owner = by_id_mut(humans, id);
    let jp = shared.tables.edition.japan();
    if !owner.aiming {
        let view = if jp {
            camera::Mode::Follow
        } else {
            camera::Mode::FirstPerson(camera::Look::Free)
        };
        shared.camera.set_mode(view, owner);
        return None;
    }
    if owner.motion.id != Some(MOTION_HOOK_THROW) {
        return None;
    }
    let rot = view_angles(&shared.camera);
    if owner.input.cur.contains(Buttons::ITEM) {
        if jp {
            let aim = camera::Mode::FirstPerson(camera::Look::Aim);
            shared.camera.set_mode(aim, owner);
        }
        if rot.x < 0.0 {
            shared.hud.sight();
        }
        return Some(item);
    }
    let ray = if jp { 17000.0 } else { 20000.0 };
    let d = (rot_yxz(rot) * Vec3::new(0.0, 0.0, -ray))
        .floor()
        .as_ivec3();
    let eye = shared.camera.eye.as_ivec3();
    let aim = sight_end(eye, eye + d, area, shared) + d / 16;
    let camera = &mut shared.camera;
    camera.aim = if (rot.x > 0.0) || (vec_length(aim - owner.pos.as_ivec3()) > LOOK_RANGE) {
        owner.pos
    } else {
        aim.as_vec3()
    };
    camera.set_mode(camera::Mode::Fixed, owner);
    owner.aiming = false;
    None
}

#[cfg(test)]
mod tests;
