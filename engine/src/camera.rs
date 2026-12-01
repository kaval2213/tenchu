//! The camera of MAIN: where the view looks from and to, after its owner, each tick before the
//! characters act.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::io;

use glam::{EulerRot, Mat3, Vec2, Vec3, Vec3Swizzles};

use crate::area::{Area, HIGH, Probe};
use crate::edition::Edition;
use crate::exe::{Exe, table};
use crate::human::{
    Action, Buttons, Human, MOTION_ARMED_WALK, MOTION_DOWN, MOTION_GET_UP, MOTION_KNOCKBACK_F,
    MOTION_STEP_UP,
};
use crate::rand::Rand;
use crate::{ONE, angle};

/// The view's mode, with the preset where it counts: the actions' views (`Crouch`…`Hit`) last one
/// tick, then `Follow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Follow,
    /// From the owner's eyes, as asked for.
    FirstPerson(Look),
    /// Set by the grapple without `set_mode`: following until set otherwise.
    Aim,
    /// `Camera::presets[n]`.
    Preset(u8),
    CornerNxNz,
    CornerPxNz,
    Swim,
    CornerNxPz,
    CornerPxPz,
    Crouch,
    ArmedWalk,
    Fixed,
    Track,
    Hit,
    Ledge,
}

/// How first person was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Turned as the view was, while the owner holds `Buttons::LOOK`.
    Free,
    /// Turning at half the speed, held without `Buttons::LOOK`.
    Aim,
    /// Looking straight ahead.
    Ahead,
}

/// In the owner's frame, the target goes from `[0]` towards `[1]` as far as the eye gets from `[2]`
/// towards `[3]` over the floor.
pub type Preset = [Vec3; 4];

const fn preset(v: [[f32; 3]; 4]) -> Preset {
    [
        Vec3::from_array(v[0]),
        Vec3::from_array(v[1]),
        Vec3::from_array(v[2]),
        Vec3::from_array(v[3]),
    ]
}

const CORNER_NX_NZ_VIEW: Preset = preset([
    [1500.0, 0.0, -3000.0],
    [1500.0, 0.0, -3000.0],
    [0.0; 3],
    [1500.0, -300.0, 4000.0],
]);
const CORNER_PX_NZ_VIEW: Preset = preset([
    [-1500.0, 0.0, -3000.0],
    [-1500.0, 0.0, -3000.0],
    [0.0; 3],
    [-1500.0, -300.0, 4000.0],
]);
const CORNER_NX_PZ_VIEW: Preset = preset([
    [-3000.0, 0.0, -1500.0],
    [-3000.0, 0.0, -1500.0],
    [0.0; 3],
    [4000.0, -300.0, -1500.0],
]);
const CORNER_PX_PZ_VIEW: Preset = preset([
    [3000.0, 0.0, -1500.0],
    [3000.0, 0.0, -1500.0],
    [0.0; 3],
    [-4000.0, -300.0, -1500.0],
]);
const GUARD: Preset = preset([
    [0.0, 700.0, -350.0],
    [0.0, 450.0, -1500.0],
    [0.0, 500.0, 800.0],
    [0.0, 700.0, 4500.0],
]);
const CRAWL: Preset = preset([
    [0.0, 0.0, -350.0],
    [0.0, 450.0, -1500.0],
    [0.0, -50.0, 800.0],
    [0.0, 100.0, 3750.0],
]);
const SWIM_VIEW: Preset = preset([
    [0.0, 950.0, -300.0],
    [0.0, 1050.0, -1500.0],
    [0.0, 1000.0, 950.0],
    [0.0, -300.0, 4500.0],
]);
const HIT_VIEW: Preset = preset([
    [0.0, 2050.0, -300.0],
    [0.0, 1250.0, 0.0],
    [0.0, -1600.0, 800.0],
    [0.0, -2600.0, 4500.0],
]);
const HIT_UP_VIEW: Preset = preset([
    [0.0, 2050.0, 300.0],
    [0.0, 1250.0, 0.0],
    [0.0, -1600.0, -800.0],
    [0.0, -2600.0, -4500.0],
]);
const LEDGE_VIEW: Preset = preset([
    [0.0, 0.0, -350.0],
    [0.0, 1000.0, -550.0],
    [0.0, -50.0, 800.0],
    [0.0, -3900.0, 2500.0],
]);

/// Japan's view `eye` looking at `target`, in the form of a corner's.
const fn view_jp(eye: [f32; 3], target: [f32; 3]) -> Preset {
    preset([target, target, [0.0; 3], eye])
}

/// Japan's follow views: of a crouch, an armed walk and a swim, and the usual one (which only the
/// debug pad changes).
const CROUCH_JP: Preset = view_jp([0.0, 100.0, 4500.0], [0.0, 1100.0, -5100.0]);
const ARMED_WALK_JP: Preset = view_jp([0.0, -200.0, 2000.0], [0.0, 500.0, -5100.0]);
const SWIM_JP: Preset = view_jp([0.0, -1800.0, 3100.0], [0.0, 1200.0, -5100.0]);
pub(crate) const FOLLOW_JP: Preset = view_jp([0.0, -2600.0, 4500.0], [0.0, 1500.0, -5100.0]);
/// Japan's swim is followed this much lower.
const SWIM_DROP_JP: f32 = 1000.0;
/// Japan's eye in first person is this much above the owner's model.
const EYE_HEIGHT_JP: f32 = 1900.0;
/// Japan's preset sees its owner with fewer `line_of_sight_jp` steps left.
const PRESET_STEPS_JP: i32 = 4;

/// Floor probes around a character at a corner.
const CORNER_PROBES: [Vec3; 2] = [
    Vec3::new(1000.0, 0.0, -1000.0),
    Vec3::new(-1000.0, 0.0, -1000.0),
];
/// Floor probes behind the eye, in its frame.
const WALL_PROBES: [Vec3; 2] = [
    Vec3::new(-1000.0, 0.0, -2000.0),
    Vec3::new(1000.0, 0.0, -2000.0),
];
/// The point followed, and the eye in first person, are this much above the owner's model.
const FOLLOW_HEIGHT: f32 = 1550.0;
/// The turn a tick by the pad's arrows in first person.
pub const LOOK_STEP: i32 = 45;
/// The stop of first person's pitch either way; the yaw's is a quarter turn.
const PITCH_MAX: f32 = angle(0x38e);
/// First person: the eye and the target this far either side of the head.
const LOOK_DIST: f32 = 1200.0;
/// The stop of `slope` either way.
const SLOPE_MAX: f32 = angle(0x155);
/// Half the eye's way (`line_of_sight` of `ONE`): a preset clear beyond it sees its owner; thrown
/// back with the floor ending within it, the view is from the front.
const HALF_WAY: i32 = ONE / 2;
/// The stop of `Camera::tilt` either way (the original's follow view does not tilt).
const TILT_MAX: f32 = PI / 4.0;
/// The floor ahead lower by this much is a drop, not a slope.
const SLOPE_DROP: i32 = 700;

/// A point's speed towards where it should be.
#[derive(Clone, Debug, PartialEq)]
pub struct Smooth {
    /// The speed is at most the distance `>> shift`.
    pub shift: u32,
    pub accel: f32,
    pub speed: f32,
    /// The last way to go.
    pub dir: Vec3,
}

impl Smooth {
    /// The move from `cur` towards `to`; the speed grows by `accel`, more for the same way as the
    /// last.
    fn step(&mut self, cur: Vec3, to: Vec3) -> Vec3 {
        let v = to - cur;
        let len = v.length();
        if len == 0.0 {
            return Vec3::ZERO;
        }
        let cos = cos(v, self.dir);
        let max = len / (1 << self.shift) as f32;
        self.speed = (self.speed * (cos + 1.0) / 2.0 + self.accel).min(max);
        self.dir = v;
        v * self.speed / len
    }
}

/// The cosine between `a` and `b`, 0 for a zero vector. The original's overflows for large opposite
/// ways and gives a cosine near 0 there; this one is exact.
fn cos(a: Vec3, b: Vec3) -> f32 {
    let m = a.length() * b.length();
    if m == 0.0 { 0.0 } else { a.dot(b) / m }
}

/// The view and the smoothing of both its points.
#[derive(Clone, Debug)]
pub struct Camera {
    /// Where the hook pulls to (`item::look`).
    pub aim: Vec3,
    pub eye: Vec3,
    pub target: Vec3,
    pub mode: Mode,
    /// First person, radians.
    pub pitch: f32,
    pub yaw: f32,
    /// Following from behind, radians the mouse turned the view about the followed point, positive
    /// — from above.
    pub tilt: f32,
    /// The next move puts the view in place at once.
    pub snap: bool,
    pub smooth_target: Smooth,
    pub smooth_eye: Smooth,
    /// The preset when following.
    pub follow: Preset,
    pub presets: [Preset; 4],
    /// Japan's early camera.
    pub jp: bool,
    /// Japan: the last tick was in first person.
    pub first_person: bool,
}

impl Camera {
    /// The camera the stage's load leaves: looking down at the player's `start` from 10000 above.
    pub fn new(exe: &Exe, start: Vec3) -> io::Result<Self> {
        let jp = matches!(exe.edition(), Edition::Jp | Edition::Jp1);
        let vector = |at: u32| -> io::Result<Vec3> {
            Ok(Vec3::new(
                exe.i16(at)?.into(),
                exe.i16(at + 2)?.into(),
                exe.i16(at + 4)?.into(),
            ))
        };
        let read = |at: u32| -> io::Result<Preset> {
            if jp {
                let (eye, target) = (vector(at)?, vector(at + 8)?);
                return Ok([target, target, Vec3::ZERO, eye]);
            }
            let mut p = [Vec3::ZERO; 4];
            for (i, v) in (0..).zip(&mut p) {
                *v = vector(at + 8 * i)?;
            }
            Ok(p)
        };
        let smooth = |shift| Smooth {
            shift,
            accel: 14.0,
            speed: 0.0,
            dir: Vec3::ZERO,
        };
        let mut presets = [[Vec3::ZERO; 4]; 4];
        let size = if jp { 0x10 } else { 0x20 };
        for (i, p) in (0..).zip(&mut presets) {
            *p = read(exe.addrs().camera_presets + size * i)?;
        }
        Ok(Self {
            aim: Vec3::ZERO,
            eye: start - Vec3::Y * 10000.0,
            target: start,
            mode: Mode::Follow,
            pitch: 0.0,
            yaw: 0.0,
            tilt: 0.0,
            snap: false,
            smooth_target: smooth(2),
            smooth_eye: smooth(4),
            follow: if jp {
                FOLLOW_JP
            } else {
                read(table(
                    exe.addrs().camera_preset_default,
                    "camera_preset_default",
                )?)?
            },
            presets,
            jp,
            first_person: false,
        })
    }

    /// One tick after `owner`, before the characters act; `pad` — the buttons held (in first person
    /// the arrows turn the view, whatever the owner's commands are).
    pub fn update(
        &mut self,
        owner: &Human,
        pad: Buttons,
        look: Vec2,
        area: &Area,
        probe: &mut Probe,
        edge_dirs: &[[i16; 2]; 16],
    ) {
        if self.jp {
            self.update_jp(owner, pad, look, area, probe);
            return;
        }
        match self.mode {
            Mode::FirstPerson(_) => self.first_person(owner, pad, look, area, probe, edge_dirs),
            Mode::Fixed => {}
            Mode::Track => self.target = owner.pos,
            _ if owner.input.cur.contains(Buttons::LOOK) => {
                self.set_mode(Mode::FirstPerson(Look::Free), owner);
            }
            _ => {
                self.tilt = (self.tilt + look.y).clamp(-TILT_MAX, TILT_MAX);
                self.follow(owner, area, probe);
            }
        }
    }

    /// First person turned as the view is now, unless it already is (or `Fixed`), or looking ahead;
    /// `Follow` stays first person while the owner holds `Buttons::LOOK`. A random preset is
    /// `to_preset`. Japan's sets the mode as it is.
    pub fn set_mode(&mut self, mode: Mode, owner: &Human) {
        if self.jp {
            self.mode = mode;
            return;
        }
        match mode {
            Mode::FirstPerson(look) => {
                if look == Look::Ahead {
                    (self.pitch, self.yaw) = (0.0, 0.0);
                } else if !matches!(self.mode, Mode::FirstPerson(_) | Mode::Fixed) {
                    self.pitch = 0.0;
                    self.yaw = self.yaw_of_view(owner);
                }
                self.mode = mode;
            }
            Mode::Follow if owner.input.cur.contains(Buttons::LOOK) => {
                self.set_mode(Mode::FirstPerson(Look::Free), owner);
            }
            _ => self.mode = mode,
        }
    }

    /// From a random one of `presets` on, the first `owner` is seen from (`line_of_sight` clear
    /// over half the eye's way, from its feet), at once; from none the mode stays, but a preset
    /// mode's `n` is 0. Japan's sees its owner with under `PRESET_STEPS_JP` steps left, and from
    /// none follows.
    pub fn to_preset(&mut self, owner: &Human, area: &Area, probe: &mut Probe, rand: &mut Rand) {
        let mut n = (rand.rand() % 4) as u8;
        for _ in 0..4 {
            n = (n + 1) % 4;
            let p = &self.presets[usize::from(n)];
            let seen = if self.jp {
                let v = place(
                    owner.pos,
                    owner.rot,
                    slope_jp(owner.pos, owner.rot, area, probe),
                    p,
                );
                let a = owner.pos.as_ivec3();
                area.line_of_sight_jp(probe, a, v[3].as_ivec3(), 0).0 < PRESET_STEPS_JP
            } else {
                let v = place(owner.pos, owner.rot, slope(owner, area), p);
                area.line_of_sight(probe, v[2].as_ivec3(), v[3].as_ivec3(), 0)
                    .0
                    >= HALF_WAY
            };
            if seen {
                self.mode = Mode::Preset(n);
                self.snap = true;
                return;
            }
        }
        if self.jp {
            self.mode = Mode::Follow;
            return;
        }
        match &mut self.mode {
            Mode::Preset(n) => *n = 0,
            // The original's zeroed preset in first person is free look, not aim.
            Mode::FirstPerson(look) => *look = Look::Free,
            _ => {}
        }
    }

    /// From the owner's head, turned and tilted by the arrows and `look` to the stops; let go of
    /// `Buttons::LOOK` (but not aiming), it follows again from the next tick. The target goes a
    /// quarter of the way, the eye an eighth.
    fn first_person(
        &mut self,
        h: &Human,
        pad: Buttons,
        look: Vec2,
        area: &Area,
        probe: &mut Probe,
        edge_dirs: &[[i16; 2]; 16],
    ) {
        let aim = self.mode == Mode::FirstPerson(Look::Aim);
        if (!aim) && (!h.input.cur.contains(Buttons::LOOK)) {
            self.set_mode(Mode::Follow, h);
        }
        let v = self.turn(h, pad, look, aim);
        let mut p = h.pos - Vec3::Y * FOLLOW_HEIGHT;
        push_out(&mut p, 1000, area, probe, edge_dirs);
        let (target, eye) = head(h, p, v);
        self.target += (target - self.target) / 4.0;
        self.eye += (eye - self.eye) / 8.0;
    }

    /// First person: `pitch` and `yaw` turned by the arrows (at half the speed `aim`ing) and `look`
    /// to the stops; the way from the target to the eye.
    fn turn(&mut self, h: &Human, pad: Buttons, look: Vec2, aim: bool) -> Vec3 {
        let arrow = |plus: Buttons, minus: Buttons| match () {
            _ if pad.contains(plus) => LOOK_STEP,
            _ if pad.contains(minus) => -LOOK_STEP,
            _ => 0,
        };
        let (mut dx, mut dy) = (
            arrow(Buttons::RIGHT, Buttons::LEFT),
            arrow(Buttons::BACK, Buttons::FORWARD),
        );
        if aim {
            (dx, dy) = (dx / 2, dy / 2);
        }
        self.pitch = (self.pitch - angle(dy) + look.y).clamp(-PITCH_MAX, PITCH_MAX);
        self.yaw = (self.yaw + angle(dx) + look.x).clamp(-FRAC_PI_2, FRAC_PI_2);
        let turn = Mat3::from_euler(
            EulerRot::YXZ,
            h.rot.y + self.yaw,
            h.rot.x + self.pitch,
            h.rot.z,
        );
        turn * Vec3::Z * LOOK_DIST
    }

    /// The yaw of the view now from `h`'s facing, within a half turn either way.
    fn yaw_of_view(&self, h: &Human) -> f32 {
        let d = self.target - self.eye;
        ((-d.x).atan2(-d.z) - h.rot.y + PI).rem_euclid(TAU) - PI
    }

    /// Japan's `update`: `Buttons::LOOK` held (but not aiming or tracking) — first person for the
    /// tick.
    fn update_jp(
        &mut self,
        owner: &Human,
        pad: Buttons,
        look: Vec2,
        area: &Area,
        probe: &mut Probe,
    ) {
        if (!matches!(self.mode, Mode::FirstPerson(Look::Aim) | Mode::Track))
            && pad.contains(Buttons::LOOK)
        {
            self.mode = Mode::FirstPerson(Look::Free);
        }
        if let Mode::FirstPerson(kind) = self.mode {
            self.first_person_jp(owner, pad, look, area, probe);
            if kind != Look::Aim {
                self.mode = Mode::Follow;
            }
            self.first_person = true;
        } else {
            self.tilt = (self.tilt + look.y).clamp(-TILT_MAX, TILT_MAX);
            self.follow_jp(owner, area, probe);
            self.first_person = false;
        }
    }

    /// Japan's `first_person`: turned as the view was unless the last tick was in first person; the
    /// eye over a floor (else above the model), off the walls (`wall_check`).
    fn first_person_jp(
        &mut self,
        h: &Human,
        pad: Buttons,
        look: Vec2,
        area: &Area,
        probe: &mut Probe,
    ) {
        if !self.first_person {
            self.pitch = 0.0;
            self.yaw = self.yaw_of_view(h);
        }
        let v = self.turn(h, pad, look, self.mode == Mode::FirstPerson(Look::Aim));
        let (target, mut eye) = head(h, h.pos - Vec3::Y * EYE_HEIGHT_JP, v);
        let at = eye.as_ivec3();
        if area
            .floor(probe, at.x, at.y, at.z, 0)
            .is_none_or(|f| f < at.y)
        {
            (eye.x, eye.z) = (h.pos.x, h.pos.z);
        }
        wall_check(&mut eye, target, area, probe);
        self.target += (target - self.target) / 4.0;
        self.eye += (eye - self.eye) / 8.0;
    }

    /// Japan's `follow`: the views of actions and corners last a tick; `Fixed` stays, `Track` looks
    /// at the followed point.
    fn follow_jp(&mut self, h: &Human, area: &Area, probe: &mut Probe) {
        let mut pos = h.pos - Vec3::Y * FOLLOW_HEIGHT;
        match h.action {
            Action::Corner => self.mode = corner(h, area, probe),
            Action::Crouch => self.mode = Mode::Crouch,
            // the original's swim falls through to the armed walk's.
            Action::Swim | Action::ArmedWalk if h.motion.id == Some(MOTION_ARMED_WALK) => {
                self.mode = Mode::ArmedWalk;
            }
            Action::Swim => self.mode = Mode::Swim,
            Action::Fall if h.motion.id == Some(MOTION_STEP_UP) => self.mode = Mode::ArmedWalk,
            _ => {}
        }
        let behind = |view: Preset| view.map(|v| Mat3::from_rotation_x(self.tilt) * v);
        let view = match self.mode {
            Mode::Preset(n) => self.presets[usize::from(n)],
            Mode::CornerNxNz => CORNER_NX_NZ_VIEW,
            Mode::CornerPxNz => CORNER_PX_NZ_VIEW,
            Mode::CornerNxPz => CORNER_NX_PZ_VIEW,
            Mode::CornerPxPz => CORNER_PX_PZ_VIEW,
            Mode::Crouch => behind(CROUCH_JP),
            Mode::ArmedWalk => behind(ARMED_WALK_JP),
            Mode::Swim => {
                pos.y += SWIM_DROP_JP;
                behind(SWIM_JP)
            }
            Mode::Fixed => return,
            Mode::Track => {
                self.target = pos;
                return;
            }
            _ => behind(self.follow),
        };
        self.move_to(pos, h, &view, area, probe);
        if !matches!(self.mode, Mode::Preset(_)) {
            self.mode = Mode::Follow;
        }
    }

    /// The preset by the owner's action, from above its model.
    fn follow(&mut self, h: &Human, area: &Area, probe: &mut Probe) {
        let pos = h.pos - Vec3::Y * FOLLOW_HEIGHT;
        match h.action {
            Action::Corner => self.mode = corner(h, area, probe),
            Action::Crouch => self.mode = Mode::Crouch,
            Action::Swim => self.mode = Mode::Swim,
            Action::Ledge => self.mode = Mode::Ledge,
            Action::ArmedWalk if h.motion.id == Some(MOTION_ARMED_WALK) => {
                self.mode = Mode::ArmedWalk;
            }
            Action::Fall if h.motion.id == Some(MOTION_STEP_UP) => self.mode = Mode::ArmedWalk,
            Action::Hit
                if matches!(
                    h.motion.id,
                    Some(MOTION_KNOCKBACK_F..=MOTION_DOWN | MOTION_GET_UP)
                ) =>
            {
                self.mode = Mode::Hit;
            }
            _ => {}
        }
        let behind = |view: Preset| view.map(|v| Mat3::from_rotation_x(self.tilt) * v);
        let view = match self.mode {
            Mode::Preset(n) => self.presets[usize::from(n)],
            Mode::CornerNxNz => CORNER_NX_NZ_VIEW,
            Mode::CornerPxNz => CORNER_PX_NZ_VIEW,
            Mode::CornerNxPz => CORNER_NX_PZ_VIEW,
            Mode::CornerPxPz => CORNER_PX_PZ_VIEW,
            Mode::Crouch => behind(GUARD),
            Mode::ArmedWalk => behind(CRAWL),
            Mode::Swim => behind(SWIM_VIEW),
            Mode::Ledge => LEDGE_VIEW,
            Mode::Hit => HIT_VIEW,
            _ => behind(self.follow),
        };
        // Thrown back with the floor ending halfway along the eye's way, the view is from the
        // front: that move replaces the first, which only leaves its smoothing.
        let (eye, target) = (self.eye, self.target);
        if (self.move_to(pos, h, &view, area, probe) <= HALF_WAY) && (self.mode == Mode::Hit) {
            (self.eye, self.target) = (eye, target);
            self.move_to(pos, h, &HIT_UP_VIEW, area, probe);
        }
        if matches!(
            self.mode,
            Mode::Crouch | Mode::ArmedWalk | Mode::Swim | Mode::Ledge | Mode::Hit
        ) {
            self.mode = Mode::Follow;
        }
    }

    /// Towards the preset `p` placed at `pos` by `h`'s model; the part of the eye's way over the
    /// floor (4096 — all of it). Japan's tilts by `slope_jp` at `pos`, and its eye's way is in
    /// `line_of_sight_jp` steps (the steps left).
    fn move_to(&mut self, pos: Vec3, h: &Human, p: &Preset, area: &Area, probe: &mut Probe) -> i32 {
        let (t, mut eye, target) = if self.jp {
            let v = place(pos, h.rot, slope_jp(pos, h.rot, area, probe), p);
            let (n, eye) = area.line_of_sight_jp(probe, pos.as_ivec3(), v[3].as_ivec3(), 0);
            (n, eye.as_vec3(), v[0])
        } else {
            let v = place(pos, h.rot, slope(h, area), p);
            let (t, eye) = area.line_of_sight(probe, v[2].as_ivec3(), v[3].as_ivec3(), 0);
            (
                t,
                eye.as_vec3(),
                v[0] + (v[1] - v[0]) * t as f32 / ONE as f32,
            )
        };
        wall_check(&mut eye, target, area, probe);
        if self.snap {
            (self.eye, self.target) = (eye, target);
            self.snap = false;
        } else {
            self.target += self.smooth_target.step(self.target, target);
            self.eye += self.smooth_eye.step(self.eye, eye);
        }
        t
    }
}

/// The preset `p` placed at `pos` by the model's `rot`, tilted by `slope`.
fn place(pos: Vec3, rot: Vec3, slope: f32, p: &Preset) -> Preset {
    let turn = Mat3::from_euler(EulerRot::YXZ, rot.y, rot.x + slope, rot.z);
    // The original's rotation shifts `>> 12`: down, not towards 0.
    p.map(|v| (turn * v).floor() + pos)
}

/// The corner mode of `follow` at `Action::Corner`: towards the side without a floor around `h`.
fn corner(h: &Human, area: &Area, probe: &mut Probe) -> Mode {
    let turn = Mat3::from_euler(EulerRot::YXZ, h.rot.y, h.rot.x, 0.0);
    let [a, b] = CORNER_PROBES.map(|p| turn * p);
    let mut missing = |d: Vec3| {
        let p = (h.pos + d).as_ivec3();
        area.floor(probe, p.x, h.pos.y as i32, p.z, HIGH).is_none()
    };
    // In the original's order: `Area::floor` keeps state between queries.
    let miss = [missing(a), missing(b), missing(-a), missing(-b)];
    match miss {
        [false, false, false, true] => Mode::CornerPxPz,
        [false, false, true, false] => Mode::CornerNxPz,
        [true, false, ..] => Mode::CornerPxNz,
        [false, true, ..] => Mode::CornerNxNz,
        _ => Mode::Follow,
    }
}

/// The tilt of the floor box under `h` along its facing, within ±30°; 0 at a drop.
fn slope(h: &Human, area: &Area) -> f32 {
    let (s, c) = h.rot.y.sin_cos();
    let at = h.pos.as_ivec3();
    let (sx, sz) = ((-s * 256.0) as i32, (-c * 256.0) as i32);
    let y0 = area.surface(h.area.at, at.x / 10, at.z / 10);
    let y1 = area.surface(h.area.at, (at.x + sx) / 10, (at.z + sz) / 10);
    if y1 - y0 <= -SLOPE_DROP {
        return 0.0;
    }
    ((y1 - y0) as f32).atan2(256.0).clamp(-SLOPE_MAX, SLOPE_MAX)
}

/// Japan's `slope`: the rise of the floor under `pos` to the floor 256 ahead along `rot` (from 1000
/// higher), within ±30°; 0 at a drop or without a floor.
fn slope_jp(pos: Vec3, rot: Vec3, area: &Area, probe: &mut Probe) -> f32 {
    let (s, c) = rot.y.sin_cos();
    let at = pos.as_ivec3();
    let (sx, sz) = ((-s * 256.0) as i32, (-c * 256.0) as i32);
    let y0 = area.floor(probe, at.x, at.y, at.z, 0);
    let y1 = area.floor(probe, at.x + sx, at.y - 1000, at.z + sz, 0);
    match (y0, y1) {
        (Some(y0), Some(y1)) if y1 - y0 > -SLOPE_DROP => {
            ((y1 - y0) as f32).atan2(256.0).clamp(-SLOPE_MAX, SLOPE_MAX)
        }
        _ => 0.0,
    }
}

/// First person: from the head `p` (pushed back by a sixth of `ONE` along the facing, the eye's way
/// `v` raising it, a quarter as much lowering it), the target and the eye either side.
fn head(h: &Human, mut p: Vec3, v: Vec3) -> (Vec3, Vec3) {
    let (s, c) = h.rot.y.sin_cos();
    p -= Vec3::new(s, 0.0, c) * (ONE as f32 / 6.0);
    p.y += if v.y > 0.0 { -v.y } else { v.y / 4.0 };
    (p - v, p + v)
}

/// `p` within `r` of a wall moves `r` away from it, or `r / 2` if there is none within that.
fn push_out(p: &mut Vec3, r: i32, area: &Area, probe: &mut Probe, edge_dirs: &[[i16; 2]; 16]) {
    let a = area.check(probe, p.as_ivec3(), r, 0);
    if (a.floor.is_none()) || (a.wall == 0) {
        return;
    }
    let b = area.check(probe, p.as_ivec3(), r / 2, 0);
    let (r, wall) = if b.wall != 0 {
        (r, b.wall)
    } else {
        (r / 2, a.wall)
    };
    let [ex, ez] = edge_dirs[usize::from(wall)];
    *p += Vec3::new(f32::from(ex.signum()), 0.0, f32::from(ez.signum())) * r as f32;
}

/// An eye under the floor (or off it) behind on one side moves 1000 to the other side, a quarter of
/// that if there is floor above it there too.
fn wall_check(eye: &mut Vec3, target: Vec3, area: &Area, probe: &mut Probe) {
    let d = target - *eye;
    let turn = Mat3::from_euler(
        EulerRot::YXZ,
        (-d.x).atan2(-d.z),
        d.y.atan2(d.xz().length()),
        0.0,
    );
    let y = eye.y as i32;
    let mut under = |p: Vec3| {
        let p = p.as_ivec3();
        area.floor(probe, p.x, p.y, p.z, 0).is_none_or(|f| y >= f)
    };
    let [l, r] = WALL_PROBES.map(|p| turn * p);
    let right = under(*eye + r);
    let left = under(*eye + l);
    if !(left || right) {
        return;
    }
    let side = match (left, right) {
        (true, false) => 1000.0,
        (false, true) => -1000.0,
        _ => 0.0,
    };
    let mut shift = turn * Vec3::X * side;
    let half = shift / 2.0;
    if under(*eye + shift + half) {
        shift = half / 2.0;
    }
    *eye += shift;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exe::tests::main_exe;
    use crate::human::tests::{akindo, rikimaru};

    /// Following, `look.y` raises the eye behind the player (up is −y) to `TILT_MAX`.
    #[test]
    fn look_tilts_the_view_from_behind() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        let (owner, mut shared) = rikimaru();
        let mut cam = Camera::new(&main_exe(), owner.pos).unwrap();
        let mut eye = |cam: &mut Camera, look| {
            cam.snap = true;
            cam.update(
                &owner,
                Buttons::empty(),
                Vec2::new(0.0, look),
                &area,
                &mut shared.probe,
                &shared.tables.edge_dirs,
            );
            cam.eye.y
        };
        let level = eye(&mut cam, 0.0);
        assert!(eye(&mut cam, 0.3) < level);
        eye(&mut cam, 10.0);
        assert_eq!(cam.tilt, TILT_MAX);
        assert!(eye(&mut cam, -20.0) > level);
        assert_eq!(cam.tilt, -TILT_MAX);
    }

    /// From the player's eyes `look` turns and tilts the view by itself, to the arrows' stops;
    /// aiming, not halved.
    #[test]
    fn look_stops_where_the_arrows_do() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        let (mut owner, mut shared) = rikimaru();
        owner.input.cur = Buttons::LOOK;
        let mut cam = Camera::new(&main_exe(), owner.pos).unwrap();
        cam.set_mode(Mode::FirstPerson(Look::Free), &owner);
        let mut look = |cam: &mut Camera, look| {
            cam.update(
                &owner,
                // Japan's first person lasts while L1 is held.
                Buttons::LOOK,
                look,
                &area,
                &mut shared.probe,
                &shared.tables.edge_dirs,
            );
            (cam.yaw, cam.pitch)
        };
        let (yaw, pitch) = look(&mut cam, Vec2::ZERO);
        assert_eq!(
            look(&mut cam, Vec2::new(0.1, -0.05)),
            (yaw + 0.1, pitch - 0.05)
        );
        assert_eq!(
            look(&mut cam, Vec2::splat(10.0)),
            (angle(0x400), angle(0x38e))
        );
        assert_eq!(
            look(&mut cam, Vec2::splat(-20.0)),
            (-angle(0x400), -angle(0x38e))
        );
        cam.set_mode(Mode::FirstPerson(Look::Aim), &owner);
        assert_eq!(look(&mut cam, Vec2::new(0.1, 0.0)).0, 0.1 - angle(0x400));
    }
}
