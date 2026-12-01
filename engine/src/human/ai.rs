use glam::{Vec2, Vec3Swizzles};

use super::{
    AI_KI_NONE, Action, AiState, Aid, Buttons, Command, Contact, HUMAN_G_ANIMAL, HUMAN_G_BOSS,
    HUMAN_G_CIVILIAN, HUMAN_G_MASK, HUMAN_G_ROUNIN, HUMAN_T_KERAI_KATANA, Human, HumanFlags,
    HumanSe, Look, MOTION_AIM, MOTION_AIM_SHOT, MOTION_ALERT, MOTION_ARMED, MOTION_BLOCK,
    MOTION_DOWN, MOTION_ITEM_THROW, MOTION_ITEM_TOSS, MOTION_SLEEP, MOTION_TAUNT, MOTION_WALK,
    MOTION_WEAPON_DRAW, MOTION_WEAPON_SHEATHE, Others, PadCmd, SceneLock, Shared, angle_to, item,
    item::ItemKind, offset, units,
};
use crate::angle;
use crate::area::{self, Area, square_root0};
use crate::edition::Edition;
use crate::stage::Stage;

/// Not seen at all above or below this, unless the alarm is up (then only nearer than
/// `AI_SENSE_STEEP`).
const AI_SENSE_HEIGHT: f32 = 3000.0;
/// Nearer — not seen above or below `AI_SENSE_HEIGHT`, nor on a ledge above.
const AI_SENSE_STEEP: i32 = 4000;
/// The reach of every patrol point of a stage's layout: a point is passed this near.
const PATH_REACH: i32 = 1500;
/// The target higher or lower — not struck.
const AI_REACH_HEIGHT: f32 = 2000.0;
/// In a scene: nearer to `look_at` — steps back.
const AI_SCENE_BACKOFF: i32 = 2000;
/// A floor ahead or behind deeper than this is a drop not walked into in a fight.
const AI_FLOOR_DROP: i32 = 5000;
/// `Think::front`/`back` and the ninja's leap: the floor is looked for from this high above the
/// feet.
const AI_FLOOR_PROBE: f32 = 3050.0;
/// `Think::front`/`back` shallower than this is a step jumped onto.
const AI_FLOOR_JUMP: i32 = 2201;
/// The player is seen within this of the facing, within half of it crouching or at a corner.
const SIGHT_CONE: f32 = angle(900);
/// `approach`: nearer to the target — it is not lost.
const AI_ENGAGE_RANGE: i32 = 10000;
/// `AI_ENGAGE_RANGE` of an archer in `point_attack`.
const AI_ENGAGE_RANGE_POINT: i32 = 14000;
/// `WeaponClass::Ranged`: the range of a shot (`keep_ranges`, `strike_ranges`, `ranged_attack`).
const AI_RANGED_RANGE: i32 = 20000;
/// `body_check`: a body further is not seen.
const AI_BODY_RANGE: i32 = 20000;
/// `body_found`: nearer to the body — the alarm.
const AI_BODY_REACH: i32 = 2000;
/// `escape`: runs from the target while nearer.
const AI_ESCAPE_RANGE: i32 = 16500;
/// `wander`: nearer to the goal on both axes — arrived.
const AI_ARRIVE_RANGE: f32 = 1000.0;
/// `wander`: a goal in the square this far from home.
const AI_WANDER_RANGE: i32 = 5000;
/// `chase`: to the nearest one this near (`nearest`).
const AI_CHASE_RANGE: f32 = 5000.0;
/// `follow`: the player this near in front (and not higher or lower than `AI_SENSE_HEIGHT`) —
/// noticed.
const AI_FOLLOW_NOTICE: i32 = 4000;
/// `follow`: nearer to `look_at` — stands.
const AI_FOLLOW_STOP: i32 = 200;

const HUMAN_G_NINJA: i16 = 0x20;

/// No handlers, does not think by itself.
pub const THINK_NONE: u16 = 0;
/// The pad's: `Pad1` handlers in every state, does not think by itself.
pub const THINK_PAD: u16 = 0x1111;
/// `Pad2` handlers in every state: does not think by itself.
const THINK_PAD2: u16 = 0x2222;
/// One called to help: `Idle::Watch`, `Alert::Contact`, `Attack::Chase`, `Lost::Contact`.
const THINK_AID: u16 = 0x4444;
/// The dog let loose: `Idle::Follow`, `Alert::Contact`, `Attack::Chase`, `Lost::Chase`.
pub(super) const THINK_DOG: u16 = 0x5449;

/// The calm handler.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Idle {
    #[default]
    None,
    Pad1,
    Pad2,
    Trace,
    Watch,
    Random,
    Ninja,
    Sleep,
    Chase,
    Follow,
}

/// The handler alert without the alarm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alert {
    #[default]
    None,
    Pad1,
    Pad2,
    Confirm,
    Contact,
    BodyFound,
}

/// The attack's handler once it has struck (`HumanFlags::NOTICED`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Attack {
    #[default]
    None,
    Pad1,
    Pad2,
    CallAid,
    Chase,
    Point,
    Escape,
    Area,
    Hitaway,
    Approach,
}

/// The handler with the target lost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lost {
    #[default]
    None,
    Pad1,
    Pad2,
    Abandon,
    Contact,
    Chase,
}

impl Idle {
    /// By the nibble of `think` (`ai_init`).
    pub const ALL: [Self; 10] = [
        Self::None,
        Self::Pad1,
        Self::Pad2,
        Self::Trace,
        Self::Watch,
        Self::Random,
        Self::Ninja,
        Self::Sleep,
        Self::Chase,
        Self::Follow,
    ];
}

impl Alert {
    /// By the nibble of `think` (`ai_init`).
    pub const ALL: [Self; 6] = [
        Self::None,
        Self::Pad1,
        Self::Pad2,
        Self::Confirm,
        Self::Contact,
        Self::BodyFound,
    ];
}

impl Attack {
    /// By the nibble of `think` (`ai_init`).
    pub const ALL: [Self; 10] = [
        Self::None,
        Self::Pad1,
        Self::Pad2,
        Self::CallAid,
        Self::Chase,
        Self::Point,
        Self::Escape,
        Self::Area,
        Self::Hitaway,
        Self::Approach,
    ];
}

impl Lost {
    /// By the nibble of `think` (`ai_init`).
    pub const ALL: [Self; 6] = [
        Self::None,
        Self::Pad1,
        Self::Pad2,
        Self::Abandon,
        Self::Contact,
        Self::Chase,
    ];
}

/// The handlers of a character in each state (`ai_init`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Handlers {
    pub idle: Idle,
    pub alert: Alert,
    pub attack: Attack,
    pub lost: Lost,
}

/// The index of `strike_ranges`, `keep_ranges` and of the fight by the weapon (`attack_sub`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WeaponClass {
    Short,
    Mid,
    Long,
    Ranged,
}

/// The goal at `p`: 0, 0 is no goal in the original.
fn goal_at(p: Vec2) -> Option<Vec2> {
    (p != Vec2::ZERO).then_some(p)
}

/// The AI's own state of a character.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mind {
    pub think: Handlers,
    pub path: Option<Path>,
    /// Where it was created.
    pub home: Vec2,
    /// Where `wander` goes, the target's offset of `goal_move`.
    pub goal: Option<Vec2>,
    /// Of the dead: the size of its blood pool (`blood_pool`).
    pub pool: f32,
    /// Each handler's own (u8 as in the original: `trace` turns to its target again when `timer`
    /// wraps).
    pub phase: u8,
    pub flag: bool,
    pub timer: u8,
    pub count: u8,
    /// Buttons held instead of the handler's for that many ticks.
    pub hold: Option<(Buttons, u8)>,
}

/// The patrol of a stage's layout: its points all have reach 1500 and no flags; the spawn point the
/// original adds after them only marks the end — `path_step` never walks to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    /// `(x, z)`.
    pub points: Vec<Vec2>,
    /// The point walked to.
    pub idx: usize,
    /// `> 0` — turns to the point; −30 at a wall.
    pub wait: i16,
}

/// The AI's state shared by all characters.
#[derive(Debug)]
pub struct Ai {
    /// Ticks until the alarm is over; `think` of the player counts it down.
    pub alarm: i32,
    /// The nearest calm enemy's distance a tick ago, `< 0` — alerted, 0 — fighting.
    pub ki_prev: i32,
    /// The nearest calm enemy's distance this tick (see `ki_prev`).
    pub ki: i32,
    /// Of the target from the last `sense` that had one, along the floor (`dist_xz`); radians from
    /// the facing, right — positive.
    pub dist: i32,
    pub angle: f32,
    /// `Shared::frame` after which the next attack of any one may start.
    pub attack_next: u32,
    /// The character the dead looks at for whether it sees the body (`body_check`).
    pub body_idx: usize,
}

impl Default for Ai {
    fn default() -> Self {
        Self {
            alarm: 0,
            ki: 0,
            ki_prev: AI_KI_NONE,
            dist: 0,
            angle: 0.0,
            attack_next: 0,
            body_idx: 0,
        }
    }
}

/// What `sense` sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i16)]
pub enum Sense {
    /// Too far, too high or low, behind a wall, or the player on a ledge above.
    Hidden = -2,
    /// Out of the field of view, or further than `near`.
    Unseen = -1,
    /// No target, or not a tick it looks (one in 32).
    None = 0,
    /// Seen nearer than `mid`: a fight.
    Spot = 1,
    /// Seen further: the alert.
    Suspect = 2,
}

/// A row of `Tables::sense_ranges`, world units.
#[derive(Clone, Copy, Debug, Default)]
pub struct SenseRange {
    /// Nearer — seen within the field of view.
    pub near: i32,
    /// Nearer — `Sense::Spot`, else `Sense::Suspect`.
    pub mid: i32,
    /// Further — `Sense::Hidden`.
    pub far: i32,
}

/// The distance along the floor as the original measures it: `square_root0` of the whole squares
/// (s32, wrapping).
pub(super) fn dist_xz(d: Vec2) -> i32 {
    let d = d.as_ivec2();
    square_root0(d.x.wrapping_mul(d.x).wrapping_add(d.y.wrapping_mul(d.y)))
}

/// Japan's alarm: `alarm` is the frame it is over, `ticks` from now.
pub(super) fn alarm_until(ticks: i32, shared: &mut Shared) {
    shared.ai.alarm = shared.frame as i32 + ticks;
}

/// Japan's alarm by a spot or a death of the armed: 450 ticks by the level (`ease`).
pub(super) fn alarm_jp(shared: &mut Shared) {
    alarm_until(450 / shared.ease(), shared);
}

impl Human {
    /// The handlers by the nibbles of `think`, idle from the lowest; 0, 0x1111 (the pad) and 0x2222
    /// do not think by themselves.
    pub fn ai_init(&mut self, think: u16) {
        let nibble = |shift: u16| usize::from((think >> shift) & 0xf);
        self.mind.think = Handlers {
            idle: Idle::ALL[nibble(0)],
            alert: Alert::ALL[nibble(4)],
            attack: Attack::ALL[nibble(8)],
            lost: Lost::ALL[nibble(12)],
        };
        if matches!(think, THINK_NONE | THINK_PAD | THINK_PAD2) {
            self.flags.remove(HumanFlags::AI);
        } else {
            self.flags.insert(HumanFlags::AI);
        }
    }

    /// The patrol through `points` (`x`, `z`) of a stage's layout, none if empty.
    pub fn ai_path(&mut self, points: &[Vec2]) {
        if points.is_empty() {
            return;
        }
        self.mind.path = Some(Path {
            points: points.to_vec(),
            idx: 0,
            wait: 0,
        });
    }

    /// Forward and turning to the point (only turning when off by more than 500, but at Japan),
    /// `Buttons::DIRS` on passing the last one — from the first again; 0 — no patrol.
    pub fn path_step(&mut self, edition: Edition) -> Buttons {
        let Some(p) = &mut self.mind.path else {
            return Buttons::empty();
        };
        let to = p.points[p.idx] - self.pos.xz();
        if self.contact.contains(Contact::WALL) {
            p.wait = -30;
        }
        let mut r = Buttons::FORWARD;
        let turning = p.wait > 0;
        p.wait = p.wait.wrapping_add(1);
        if turning {
            let a = angle_to(to.x, to.y, self.rot.y);
            if a >= self.turn {
                r |= Buttons::RIGHT;
            } else if a <= -self.turn {
                r |= Buttons::LEFT;
            }
            if (a.abs() > angle(500)) && !edition.japan() {
                r &= Buttons::TURN;
            }
        }
        if dist_xz(to) <= PATH_REACH {
            p.idx = (p.idx + 1) % p.points.len();
            if p.idx == 0 {
                return Buttons::DIRS;
            }
        }
        r
    }

    /// Of the dead, unless its body was found: one character a tick (`body_idx`, in turn), calm and
    /// awake, that faces the body within 900 nearer than `AI_BODY_RANGE` with nothing between them
    /// finds it — the alarm, it draws and is alert by the body (`body_found`).
    pub(super) fn body_check(&mut self, others: &mut Others, area: &Area, shared: &mut Shared) {
        if self.flags.contains(HumanFlags::NOTICED) {
            return;
        }
        let ai = &mut shared.ai;
        ai.body_idx = (ai.body_idx + 1) % shared.human_num;
        let Some(e) = others.get_mut(ai.body_idx) else {
            return;
        };
        if e.frozen()
            || (e.state != AiState::Idle)
            || matches!(e.action, Action::Death | Action::Hit)
            || e.player
        {
            return;
        }
        let mut d = self.pos.as_ivec3() - e.pos.as_ivec3();
        if angle_to(d.x as f32, d.z as f32, e.rot.y).abs() > SIGHT_CONE {
            return;
        }
        if dist_xz(d.xz().as_vec2()) > AI_BODY_RANGE {
            return;
        }
        d.y -= i32::from(e.height);
        let mut n = 1;
        while d.abs().max_element() > 500 {
            n <<= 1;
            d >>= 1;
        }
        if area
            .ray(&mut shared.probe, e.pos.as_ivec3(), d, n)
            .is_some()
        {
            return;
        }
        alarm_set(shared);
        e.voice(HumanSe::Suspect, shared);
        e.set_motion(MOTION_WEAPON_DRAW, true, &shared.default);
        self.flags.insert(HumanFlags::NOTICED);
        e.flags.insert(HumanFlags::NOTICED);
        e.state = AiState::Alert;
        e.mind.goal = goal_at(self.pos.xz());
        e.mind.timer = 0;
        e.mind.count = 0;
    }

    /// Whether it sees its target (`look_at`), looking once in 32 ticks; the target's distance and
    /// angle go to `shared.ai`. The player's stance (crouched or at a corner) shortens the ranges
    /// and narrows the view.
    pub fn sense(&self, others: &Others, area: &Area, shared: &mut Shared) -> Sense {
        let Some(target) = self.look_pos(others, &shared.items) else {
            return Sense::None;
        };
        let player = self.player_in(others).expect("a stage has the player");
        let d = target - self.pos;
        let ai = &mut shared.ai;
        ai.dist = dist_xz(d.xz());
        // Whole units of the original (`s16`): the handlers compare it with `turn` and thresholds,
        // a tie included.
        ai.angle = angle(units(angle_to(d.x, d.z, self.rot.y)));
        let dist = ai.dist;
        let body = shared
            .collisions
            .find(self.body_owner())
            .expect("a thinking character has its body's box");
        if shared.frame.wrapping_add(body as u32) & 0x1f != 0 {
            return Sense::None;
        }
        let low = matches!(player.action, Action::Crouch | Action::Corner);
        let jp = shared.tables.edition.japan();
        let on_ledge_above = (player.action == Action::Ledge) && (d.y >= 0.0);
        if jp {
            if d.y.abs() >= AI_SENSE_HEIGHT {
                return Sense::Hidden;
            }
        } else {
            if on_ledge_above
                || ((player.action == Action::Ledge)
                    && (d.y < -AI_SENSE_HEIGHT)
                    && (dist < AI_SENSE_STEEP))
            {
                return Sense::Hidden;
            }
            if (d.y.abs() >= AI_SENSE_HEIGHT) && ((shared.ai.alarm == 0) || (dist < AI_SENSE_STEEP))
            {
                return Sense::Hidden;
            }
        }
        let range = shared.tables.sense_ranges[usize::from(low)];
        if dist >= range.far {
            return Sense::Hidden;
        }
        let a = shared.ai.angle.abs();
        if (a >= SIGHT_CONE)
            || (low && (a >= SIGHT_CONE / 2.0))
            || (jp && on_ledge_above)
            || (dist >= range.near)
        {
            return Sense::Unseen;
        }
        // The ray from 300 below its head to the target's head (half of it crouched), in whole
        // steps as in the original.
        let mut from = self.pos.as_ivec3();
        let mut step = d.as_ivec3();
        let height = i32::from(self.height);
        from.y += 300 - height;
        step.y += height - 300;
        let player_height = i32::from(player.height);
        step.y -= if player.action == Action::Crouch {
            player_height / 2
        } else {
            player_height
        };
        let lim = if low { 300 } else { 500 };
        let mut n = 1;
        while step.abs().max_element() > lim {
            n <<= 1;
            step >>= 1;
        }
        if area.ray(&mut shared.probe, from, step, n).is_some() {
            return Sense::Hidden;
        }
        if dist < range.mid {
            Sense::Spot
        } else {
            Sense::Suspect
        }
    }
}

/// What `think` keeps for the handlers of one character.
struct Think {
    /// Written back after the handlers.
    state: AiState,
    flags: HumanFlags,
    contact: Contact,
    sense: Sense,
    /// The floors ahead and behind (`floor_dy` from `AI_FLOOR_PROBE` above the character, two radii
    /// ahead or behind) and their flags.
    front: (Option<i32>, u16),
    back: (Option<i32>, u16),
}

/// How far below `y` the floor is, and the flags of its box.
fn floor_dy(
    area: &Area,
    shared: &mut Shared,
    x: f32,
    y: f32,
    z: f32,
    flags: u16,
) -> (Option<i32>, u16) {
    let y = y as i32;
    let floor = area
        .floor(&mut shared.probe, x as i32, y, z as i32, flags)
        .map(|h| h - y);
    (floor, shared.probe.flags)
}

/// A floor of `Think::front`/`back` not walked onto in a fight: water, a pit or a drop.
fn drop((floor, flags): (Option<i32>, u16)) -> bool {
    (flags & (area::WATER | area::PIT) != 0) || floor.is_some_and(|f| f > AI_FLOOR_DROP)
}

/// A turn to the side of `a` further than `turn` off the facing.
fn side(a: f32, turn: f32) -> Buttons {
    if a > turn {
        Buttons::RIGHT
    } else if a < -turn {
        Buttons::LEFT
    } else {
        Buttons::empty()
    }
}

/// The console library's `rsin` in 4096ths: its table is `round(4096 · sin)`
/// (`sine_is_its_table` checks).
pub(crate) fn rsin(units: i32) -> i32 {
    ((f64::from(units & 0xfff) * std::f64::consts::TAU / 4096.0).sin() * 4096.0).round() as i32
}

/// The console library's `rcos` in 4096ths.
pub(crate) fn rcos(units: i32) -> i32 {
    rsin(units + 1024)
}

impl Human {
    /// The player detected, turned to by one not a boss (`Tally::detections`).
    fn detect(&self, others: &Others, shared: &mut Shared) {
        if (self.kind < HUMAN_G_BOSS)
            && self
                .player_in(others)
                .is_some_and(|p| self.look_at == Some(Look::Human(p.id)))
        {
            shared.tally.detections += 1;
        }
    }
}

fn shout(shared: &mut Shared) -> HumanSe {
    if shared.rand.rand() & 1 != 0 {
        HumanSe::ShoutA
    } else {
        HumanSe::ShoutB
    }
}

/// The alarm for 600 ticks, 300 on the easy level.
pub(super) fn alarm_set(shared: &mut Shared) {
    shared.ai.alarm = if shared.easy { 300 } else { 600 };
}

impl Human {
    /// This tick's buttons — `command` for the pad's (`Idle::Pad1`), else the AI's by the state
    /// (calm, alert, attack, lost), which changes by what it sees; held buttons (`hold`), ledges,
    /// drops and water, jumps. Also the one it called (`Human::born`); an heir thinks the tail of
    /// the tick in its place (the buttons are its).
    pub(super) fn think(
        &mut self,
        command: Command,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> (Command, Option<Aid>) {
        if shared.tables.edition.japan() {
            return self.think_jp(command, others, area, shared);
        }
        let ki = shared.ai.ki;
        if self.player {
            shared.ai.ki_prev = ki;
            shared.ai.ki = AI_KI_NONE;
        }
        if matches!(self.action, Action::Hit | Action::Death) {
            if !self.player && (self.hp > 0) {
                shared.ai.ki = 0;
            }
            return (Command::default(), None);
        }
        if shared.scene_lock != SceneLock::Free {
            return (self.scene_backoff(others, &shared.items).into(), None);
        }
        if !self.flags.contains(HumanFlags::AI) {
            if self.player && (shared.ai.alarm != 0) {
                shared.ai.alarm = (shared.ai.alarm - 1).max(0);
            }
            return (self.think_idle(command, others, area, shared), None);
        }
        let base = self.flags - HumanFlags::NOTICED;
        let mut sense = self.sense(others, area, shared);
        let alarm = shared.ai.alarm;
        let disguised = self
            .player_in(others)
            .and_then(|p| p.item_active)
            .filter(|&k| matches!(k, ItemKind::Hensin | ItemKind::Manebue));
        if let Some(kind) = disguised {
            if !matches!(self.kind & HUMAN_G_MASK, HUMAN_G_BOSS | HUMAN_G_ANIMAL)
                && ((kind != ItemKind::Manebue) || (self.state != AiState::Attack))
            {
                shared.ai.alarm = 0;
                sense = Sense::Hidden;
            }
        } else if alarm == 1 {
            sense = Sense::Unseen;
        } else if alarm != 0 {
            if self.state == AiState::Idle {
                sense = Sense::Suspect;
            } else if sense == Sense::Suspect {
                sense = Sense::Spot;
            }
        }
        let mut t = self.think_start(sense, area, shared);
        let target = self.look_pos(others, &shared.items);
        let mut born = None;
        let mut input;
        match t.state {
            AiState::Idle => {
                shared.ai.ki = shared.ai.ki.min(shared.ai.dist);
                input = self.calm(&mut t, command.buttons, others, area, shared);
                if self.kind >= HUMAN_T_KERAI_KATANA {
                    if t.sense == Sense::Spot {
                        self.set_motion(MOTION_WEAPON_DRAW, true, &shared.default);
                        if !self.set_motion(MOTION_ALERT, true, &shared.default) {
                            self.voice(HumanSe::Spot, shared);
                        }
                        (t.state, t.flags) = (AiState::Attack, base);
                        self.mind.goal = None;
                        if self.hp > 0 {
                            alarm_set(shared);
                            self.detect(others, shared);
                        }
                    } else if t.sense == Sense::Suspect {
                        if shared.ai.alarm != 0 {
                            self.set_motion(MOTION_WEAPON_DRAW, true, &shared.default);
                            self.mind.goal = None;
                        }
                        (t.state, t.flags) = (AiState::Alert, base);
                        self.voice(HumanSe::Suspect, shared);
                    }
                }
            }
            AiState::Alert => {
                let ai = &mut shared.ai;
                if (ai.alarm != 0) || t.flags.contains(HumanFlags::NOTICED) {
                    if ai.ki > 0 {
                        ai.ki = -0x8000;
                    }
                    input = if t.flags.contains(HumanFlags::NOTICED) {
                        self.body_found(&t, area, shared, &mut born)
                    } else {
                        self.turn_to(&t, Vec2::ZERO, area, shared) & Buttons::TURN
                    };
                } else {
                    if (ai.ki > 0) || (ai.ki < -ai.dist) {
                        ai.ki = -ai.dist;
                    }
                    input = self.alert(&t, command.buttons, area, shared, &mut born);
                }
                if (t.sense == Sense::Spot) || t.contact.contains(Contact::HIT) {
                    (t.state, t.flags) = (AiState::Attack, base);
                    if !t.flags.contains(HumanFlags::ARMED) {
                        self.set_motion(MOTION_WEAPON_DRAW, true, &shared.default);
                    }
                    self.mind.goal = None;
                    self.voice(HumanSe::Spot, shared);
                    if self.hp > 0 {
                        alarm_set(shared);
                        self.detect(others, shared);
                    }
                } else if (shared.ai.alarm < 2) && matches!(t.sense, Sense::Hidden | Sense::Unseen)
                {
                    if self.kind & HUMAN_G_MASK != HUMAN_G_BOSS {
                        self.set_motion(MOTION_WEAPON_SHEATHE, true, &shared.default);
                    }
                    (t.state, t.flags) = (AiState::Idle, base);
                }
            }
            AiState::Attack => {
                shared.ai.ki = 0;
                input = if t.flags.contains(HumanFlags::NOTICED) {
                    self.attack(&mut t, command.buttons, others, area, shared, &mut born)
                } else {
                    if !t.flags.contains(HumanFlags::ARMED) {
                        self.set_motion(MOTION_WEAPON_DRAW, true, &shared.default);
                    }
                    self.approach(&mut t, area, shared)
                };
                let target = target.expect("an attacker has its target");
                let player = self.player_in(others).expect("a stage has the player");
                let shot_at = player.motion.id == Some(MOTION_AIM_SHOT);
                if (input.contains(Buttons::ATTACK))
                    && ((player.motion.id == Some(MOTION_DOWN))
                        || (((target.y - self.pos.y).abs() >= AI_REACH_HEIGHT)
                            && (self.weapon_class() != WeaponClass::Ranged)))
                {
                    input &= Buttons::DIRS;
                }
                if t.sense == Sense::Hidden {
                    (t.state, t.flags) = (AiState::Lost, base | HumanFlags::NOTICED);
                    self.mind.goal = goal_at(target.xz());
                    self.mind.count = 1;
                }
                if self.mind.hold.is_none() {
                    if (input.contains(Buttons::BACK)) && drop(t.back) {
                        self.mind.hold = Some((Buttons::FORWARD, 30));
                    }
                    if (input.contains(Buttons::FORWARD)) && drop(t.front) {
                        input = self.turn_to(&t, Vec2::ZERO, area, shared) & Buttons::TURN;
                    }
                    if shot_at
                        && ((shared.rand.rand() % shared.ease_roll() == 0)
                            || (self.kind & HUMAN_G_MASK == HUMAN_G_BOSS))
                    {
                        input = self.roll_aside(shared);
                    }
                }
            }
            AiState::Lost => {
                if shared.ai.ki > 0 {
                    shared.ai.ki = -0x8000;
                }
                input = self.lost(&mut t, command.buttons, area, shared);
                if t.contact.contains(Contact::WALL) && self.mind.hold.is_none() {
                    self.mind.hold = Some((self.side_to_target(shared), 8));
                }
                if t.state == AiState::Attack {
                    self.voice(HumanSe::Spot, shared);
                    alarm_set(shared);
                    if !t.flags.contains(HumanFlags::NOTICED) {
                        self.detect(others, shared);
                    }
                }
            }
        }
        let who = match &mut born {
            Some(Aid::Heir(e)) => e,
            _ => self,
        };
        let input = who.think_tail(input, &t, ki, area, shared);
        (input.into(), born)
    }

    /// Without `HumanFlags::AI` (the pad's, a scene's actor thawed by the cull): `think[0]` in any
    /// state.
    fn think_idle(
        &mut self,
        command: Command,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Command {
        if self.mind.think.idle == Idle::Pad1 {
            return command;
        }
        // shortcut: the original's handler reads the sense and floors the last thinker left; no
        // floors here — only a handler that walks into a wall reads them.
        let mut t = Think {
            state: self.state,
            flags: self.flags,
            contact: self.contact,
            sense: Sense::Unseen,
            front: (None, 0),
            back: (None, 0),
        };
        self.calm(&mut t, command.buttons, others, area, shared)
            .into()
    }

    /// The state before the state's handler: the floors ahead and behind.
    fn think_start(&self, sense: Sense, area: &Area, shared: &mut Shared) -> Think {
        let o = offset(self.rot.y, f32::from(self.radius) * 2.0, 0.0).floor();
        let y = self.pos.y - AI_FLOOR_PROBE;
        let flags = area::FIRST | area::CACHE;
        Think {
            state: self.state,
            flags: self.flags,
            contact: self.contact,
            sense,
            front: floor_dy(area, shared, self.pos.x + o.x, y, self.pos.z + o.y, flags),
            back: floor_dy(area, shared, self.pos.x - o.x, y, self.pos.z - o.y, flags),
        }
    }

    /// Japan's: `alarm` is the frame the alarm is over, raised by a spot alone (`alarm_jp`); no
    /// scene's backoff, body or striking checks; alert always by its handler; in a fight a ninja
    /// leaps a drop ahead.
    fn think_jp(
        &mut self,
        command: Command,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> (Command, Option<Aid>) {
        let ki = shared.ai.ki;
        if (shared.scene_lock != SceneLock::Free) || (self.action == Action::Hit) {
            return (Command::default(), None);
        }
        if !self.flags.contains(HumanFlags::AI) {
            if self.player {
                shared.ai.ki = AI_KI_NONE;
            }
            return (self.think_idle(command, others, area, shared), None);
        }
        let base = self.flags;
        let mut sense = self.sense(others, area, shared);
        let disguised = self
            .player_in(others)
            .and_then(|p| p.item_active)
            .filter(|&k| matches!(k, ItemKind::Hensin | ItemKind::Manebue));
        if let Some(kind) = disguised {
            if !matches!(self.kind & HUMAN_G_MASK, HUMAN_G_BOSS | HUMAN_G_ANIMAL)
                && ((kind != ItemKind::Manebue) || (self.state != AiState::Attack))
            {
                sense = Sense::Hidden;
            }
        } else if shared.ai.alarm != 0 {
            if shared.ai.alarm < shared.frame as i32 {
                shared.ai.alarm = 0;
            }
            if !self.state.is_hostile() {
                sense = match sense {
                    Sense::Suspect => Sense::Spot,
                    Sense::Unseen => Sense::Suspect,
                    s => s,
                };
            }
        }
        let mut t = self.think_start(sense, area, shared);
        let mut born = None;
        let mut input;
        match t.state {
            AiState::Idle => {
                shared.ai.ki = shared.ai.ki.min(shared.ai.dist);
                input = self.calm(&mut t, command.buttons, others, area, shared);
                if self.kind >= HUMAN_T_KERAI_KATANA {
                    if t.sense == Sense::Spot {
                        self.set_motion(MOTION_WEAPON_DRAW, true, &shared.default);
                        if shared.ai.dist < 3000 {
                            self.set_motion(MOTION_ALERT, true, &shared.default);
                            self.voice(HumanSe::Spot, shared);
                        }
                        (t.state, t.flags) = (AiState::Attack, base);
                        self.mind.goal = None;
                        if self.hp > 0 {
                            alarm_jp(shared);
                            self.detect(others, shared);
                        }
                    } else if t.sense == Sense::Suspect {
                        (t.state, t.flags) = (AiState::Alert, base);
                        self.voice(HumanSe::Suspect, shared);
                    }
                }
            }
            AiState::Alert => {
                let ai = &mut shared.ai;
                if (ai.ki > 0) || (ai.ki < -ai.dist) {
                    ai.ki = -ai.dist;
                }
                input = self.alert(&t, command.buttons, area, shared, &mut born);
                if t.sense == Sense::Spot {
                    (t.state, t.flags) = (AiState::Attack, base);
                    self.set_motion(MOTION_WEAPON_DRAW, true, &shared.default);
                    self.mind.goal = None;
                    self.voice(HumanSe::Spot, shared);
                    if self.hp > 0 {
                        alarm_jp(shared);
                        self.detect(others, shared);
                    }
                } else if matches!(t.sense, Sense::Hidden | Sense::Unseen) {
                    if self.kind & HUMAN_G_MASK != HUMAN_G_BOSS {
                        self.set_motion(MOTION_WEAPON_SHEATHE, true, &shared.default);
                    }
                    (t.state, t.flags) = (AiState::Idle, base);
                }
            }
            AiState::Attack => {
                shared.ai.ki = 0;
                input = if t.flags.contains(HumanFlags::NOTICED) {
                    self.attack(&mut t, command.buttons, others, area, shared, &mut born)
                } else {
                    if !t.flags.contains(HumanFlags::ARMED) {
                        self.set_motion(MOTION_WEAPON_DRAW, true, &shared.default);
                    }
                    self.approach(&mut t, area, shared)
                };
                if t.sense == Sense::Hidden {
                    let target = self.look_pos(others, &shared.items);
                    (t.state, t.flags) = (AiState::Lost, base);
                    self.mind.goal = goal_at(target.expect("an attacker has its target").xz());
                    self.mind.count = 1;
                }
                if self.mind.hold.is_none() {
                    if (input.contains(Buttons::BACK)) && drop(t.back) {
                        self.mind.hold = Some((Buttons::FORWARD, 30));
                    }
                    if (input.contains(Buttons::FORWARD)) && drop(t.front) {
                        if (self.mind.think.idle == Idle::Ninja)
                            && (shared.ai.angle.abs() < angle(500))
                        {
                            self.input.prev = Buttons::empty();
                            self.mind.hold = Some((Buttons::FORWARD | Buttons::JUMP, 10));
                        } else {
                            input = self.turn_to(&t, Vec2::ZERO, area, shared) & Buttons::TURN;
                        }
                    }
                }
            }
            AiState::Lost => {
                shared.ai.ki = 0;
                input = self.lost(&mut t, command.buttons, area, shared);
            }
        }
        let who = match &mut born {
            Some(Aid::Heir(e)) => e,
            _ => self,
        };
        let input = who.think_tail(input, &t, ki, area, shared);
        (input.into(), born)
    }

    /// The tail of `think` after the state's handler: held buttons, ledges, water, jumps; the state
    /// back.
    fn think_tail(
        &mut self,
        mut input: Buttons,
        t: &Think,
        ki: i32,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        if let Some((held, time)) = self.mind.hold {
            input = held;
            self.mind.hold = if time > 1 {
                Some((held, time - 1))
            } else if held.intersects(Buttons::TURN) {
                Some((Buttons::FORWARD, (shared.rand.rand() % 3 + 1) as u8 * 30))
            } else {
                None
            };
        }
        let water = area::WATER | area::PIT;
        let facing = shared.ai.angle.abs() < angle(500);
        let jp = shared.tables.edition.japan();
        if self.action == Action::Ledge {
            if facing || (t.state == AiState::Idle) || jp {
                input = Buttons::FORWARD;
            } else {
                input = Buttons::BACK;
                self.mind.hold = Some((self.side_to_target(shared), 15));
            }
        } else if (t.front.1 & water != 0) && (input.contains(Buttons::FORWARD)) {
            input.remove(Buttons::FORWARD);
        } else if (t.back.1 & water != 0) && (input.contains(Buttons::BACK)) {
            input.remove(Buttons::BACK);
        } else if !jp
            && (self.motion.frame == 0)
            && facing
            && ((self.mind.think.idle == Idle::Ninja)
                || ((self.kind & HUMAN_G_MASK == HUMAN_G_NINJA) && !shared.easy))
        {
            if self.leaps(area, shared) {
                input = Buttons::FORWARD | Buttons::JUMP;
            }
        } else if shared.frame.is_multiple_of(90) {
            let low = |floor: Option<i32>| floor.is_some_and(|f| f < AI_FLOOR_JUMP);
            if (self.area.flags & area::FX != 0)
                || ((input.contains(Buttons::FORWARD)) && low(t.front.0))
                || ((input.contains(Buttons::BACK)) && low(t.back.0))
            {
                input |= Buttons::JUMP;
            }
        }
        if self.hp < 0 {
            shared.ai.ki = ki;
        }
        (self.state, self.flags, self.contact) = (t.state, t.flags, t.contact);
        input
    }

    /// In a scene: an enemy (not a boss) turns to `look_at` and steps back from it.
    fn scene_backoff(&self, others: &Others, items: &item::Items) -> Buttons {
        if !(HUMAN_G_ROUNIN..HUMAN_G_BOSS).contains(&self.kind) {
            return Buttons::empty();
        }
        let target = self
            .look_pos(others, items)
            .expect("lookAt is one of gHumans");
        let d = target.xz() - self.pos.xz();
        let a = angle_to(d.x, d.y, self.rot.y);
        let mut input = side(a, self.turn);
        if dist_xz(d) < AI_SCENE_BACKOFF {
            input |= Buttons::BACK;
        }
        input
    }

    fn weapon_class(&self) -> WeaponClass {
        match self.weapon >> 4 {
            0 => WeaponClass::Short,
            1 => WeaponClass::Mid,
            2 => WeaponClass::Long,
            _ => WeaponClass::Ranged,
        }
    }

    /// A step to the side of the target (`Ai::angle`): right, else left.
    fn side_to_target(&self, shared: &Shared) -> Buttons {
        if shared.ai.angle > 0.0 {
            Buttons::RIGHT
        } else {
            Buttons::LEFT
        }
    }

    /// The ninja's leap (`ninja`, `think`): onto the floor five radii ahead if level with its own,
    /// or down off a drop.
    fn leaps(&self, area: &Area, shared: &mut Shared) -> bool {
        let o = offset(self.rot.y, f32::from(self.radius) * 5.0, 0.0).floor();
        let y = self.pos.y - AI_FLOOR_PROBE;
        let first = area::FIRST | area::CACHE;
        let here = area.floor(
            &mut shared.probe,
            self.pos.x as i32,
            y as i32,
            self.pos.z as i32,
            area::HIGH | first,
        );
        let (ahead, _) = floor_dy(area, shared, self.pos.x + o.x, y, self.pos.z + o.y, first);
        // The original's `abs` of no floor (the least `i32`) stays negative: no floor ahead counts
        // as level.
        ((here == self.area.floor) && ahead.is_none_or(|g| g.abs() < 500))
            || ahead.is_some_and(|g| g > 6100)
    }

    /// Turning to `d` (zero — to the target), forward when facing it within 500. Calm at a wall
    /// with no floor ahead, it holds a step aside where there is floor, else stands.
    fn turn_to(&mut self, t: &Think, d: Vec2, area: &Area, shared: &mut Shared) -> Buttons {
        let a = if d == Vec2::ZERO {
            shared.ai.angle
        } else {
            angle_to(d.x, d.y, self.rot.y)
        };
        let mut input = side(a, self.turn);
        if a.abs() < angle(500) {
            input |= Buttons::FORWARD;
        }
        if (t.state != AiState::Idle)
            || (!t.contact.contains(Contact::WALL))
            || t.front.0.is_some()
            || self.mind.hold.is_some()
        {
            return input;
        }
        let o = offset(self.rot.y, 0.0, f32::from(self.radius)).floor();
        let y = self.pos.y - 500.0;
        let flags = area::FIRST | area::CACHE;
        let (right, _) = floor_dy(area, shared, self.pos.x + o.x, y, self.pos.z + o.y, flags);
        let (left, _) = floor_dy(area, shared, self.pos.x - o.x, y, self.pos.z - o.y, flags);
        if (input.contains(Buttons::RIGHT)) && right.is_some() {
            self.mind.hold = Some((Buttons::RIGHT, 30));
        } else if (input.contains(Buttons::LEFT)) && left.is_some() {
            self.mind.hold = Some((Buttons::LEFT, 30));
        } else {
            input = Buttons::empty();
        }
        input
    }

    /// To the target, striking within the weapon's reach (`strike_ranges`; then the attack's own
    /// handler thinks, `HumanFlags::NOTICED`, a civilian's at once but at Japan); an archer only
    /// turns until it aims within 100. Near, the target is not lost.
    fn approach(&mut self, t: &mut Think, area: &Area, shared: &mut Shared) -> Buttons {
        let mut input = self.turn_to(t, Vec2::ZERO, area, shared);
        if (shared.ai.dist < AI_ENGAGE_RANGE) && (t.sense != Sense::Hidden) {
            t.sense = Sense::None;
        }
        if !shared.tables.edition.japan() && (self.kind & HUMAN_G_MASK == HUMAN_G_CIVILIAN) {
            t.flags.insert(HumanFlags::NOTICED);
        }
        let class = self.weapon_class();
        if class == WeaponClass::Ranged {
            input &= Buttons::TURN;
            if shared.ai.angle.abs() > angle(100) {
                return input;
            }
        }
        if shared.ai.dist < shared.tables.strike_ranges[class as usize] {
            input |= Buttons::ATTACK;
            t.flags.insert(HumanFlags::NOTICED);
        }
        input
    }

    /// Keeps near home, turned to the target, striking at it within 4000 (`flag` — it has struck,
    /// or been struck or stopped at a wall); then fights by the weapon (`attack_sub`) until, 4000
    /// from home with the target near, `timer` wraps.
    fn area_attack(
        &mut self,
        t: &mut Think,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        if self.action == Action::Strike {
            return self.strike_again(4000, 500, shared);
        }
        let (dist, a) = (shared.ai.dist, shared.ai.angle);
        if (dist < AI_ENGAGE_RANGE) && (t.sense != Sense::Hidden) {
            t.sense = Sense::None;
        }
        if self.weapon_class() == WeaponClass::Ranged {
            return self.point_attack(t, others, shared);
        }
        let d = self.mind.home - self.pos.xz();
        let from_home = dist_xz(d);
        let mut input = Buttons::empty();
        if self.mind.flag {
            input = self.attack_sub(t, others, area, shared);
            if dist < 4000 {
                self.mind.timer = self.mind.timer.wrapping_add(1);
                if (self.mind.timer == 0) && (from_home > 4000) {
                    self.mind.flag = false;
                }
            }
        } else if from_home < 2000 {
            if t.contact.contains(Contact::HIT) {
                self.mind.flag = true;
            }
            if self.motion.frame & 7 != 0 {
                input = self.input.cur;
            } else if a > angle(500) {
                input = Buttons::RIGHT;
            } else if a < -angle(500) {
                input = Buttons::LEFT;
            } else if shared.rand.rand() % 10 == 0 {
                self.set_motion(MOTION_TAUNT, true, &shared.default);
                self.mind.flag = true;
            }
            if dist < 4000 {
                if a.abs() < angle(100) {
                    input = self
                        .input
                        .combo_set(&shared.tables.combos, PadCmd::StrikeRoll);
                } else if a.abs() < angle(1000) {
                    input |= Buttons::ATTACK;
                }
                self.mind.flag = true;
            }
        } else {
            if t.contact.intersects(Contact::HIT | Contact::WALL) {
                self.mind.flag = true;
            }
            input = self.turn_to(t, d, area, shared);
            if (self.motion.frame == 0) && (dist < 3000) && (a.abs() < angle(1000)) {
                input |= Buttons::ATTACK;
            }
        }
        input
    }

    /// Japan's `area_attack`: keeps near home, turned to the target, attacking it within 5000
    /// (`flag` — or struck); away, back home (backing off a target within 3000); then fights by the
    /// weapon until, 4000 from home, `timer` comes to 1.
    fn area_attack_jp(
        &mut self,
        t: &mut Think,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        let dist = shared.ai.dist;
        if (dist < AI_ENGAGE_RANGE) && (t.sense != Sense::Hidden) {
            t.sense = Sense::None;
        }
        let d = self.mind.home - self.pos.xz();
        let from_home = dist_xz(d);
        if self.mind.flag {
            let input = self.attack_sub(t, others, area, shared);
            self.mind.timer = self.mind.timer.wrapping_add(1);
            if (self.mind.timer == 1) && (from_home > 4000) {
                self.mind.flag = false;
            }
            return input;
        }
        if t.contact.contains(Contact::HIT) {
            self.mind.flag = true;
        }
        if from_home >= 2000 {
            // `Ai::angle` turned round: the ninja's leap in `think` reads it.
            if dist < 3000 {
                shared.ai.angle = -shared.ai.angle;
            }
            return self.turn_to(t, d, area, shared);
        }
        let mut input = self.input.cur;
        if self.motion.frame & 0xf == 0 {
            input = side(shared.ai.angle, angle(300));
            if (input.is_empty()) && (shared.rand.rand() % 10 == 0) {
                self.set_motion(MOTION_TAUNT, true, &shared.default);
            }
        }
        if dist < 5000 {
            self.mind.flag = true;
        }
        input
    }

    /// The fight by the weapon's class.
    fn attack_sub(
        &mut self,
        t: &mut Think,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        match self.weapon_class() {
            WeaponClass::Short => self.short_attack(t, others, area, shared),
            WeaponClass::Mid => self.mid_attack(t, others, area, shared),
            WeaponClass::Long => self.long_attack(t, others, area, shared),
            WeaponClass::Ranged if shared.tables.edition.japan() => {
                self.ranged_attack_jp(t, area, shared)
            }
            WeaponClass::Ranged => self.ranged_attack(t, area, shared),
        }
    }

    /// At the last frame of a strike, the next one, turning to the target — when it is nearer than
    /// `dist` and within `turn`, else on a coin toss; Japan's — only then, and on a roll by the
    /// level.
    fn strike_again(&self, dist: i32, turn: i32, shared: &mut Shared) -> Buttons {
        let a = shared.ai.angle;
        let near = (shared.ai.dist < dist) && (a.abs() < angle(turn));
        let last = self.motion.frame == shared.tables.attack(self.attack).frame;
        if shared.tables.edition.japan() {
            if !near || !last || (shared.rand.rand() % ((shared.ease() >> 1) + 1) != 0) {
                return Buttons::empty();
            }
            return side(a, angle(500)) | Buttons::ATTACK;
        }
        if !last || !(near || (shared.rand.rand() & 1 != 0)) {
            return Buttons::empty();
        }
        side(a, angle(300)) | Buttons::ATTACK
    }

    /// The prologue of `ranged_attack`: at a strike the next one (`strike_again` within
    /// `(dist, turn)`), in a jump nothing.
    fn striking(&self, (dist, turn): (i32, i32), shared: &mut Shared) -> Option<Buttons> {
        match self.action {
            Action::Strike => Some(self.strike_again(dist, turn, shared)),
            Action::Jump => Some(Buttons::empty()),
            _ => None,
        }
    }

    /// The prologue of `short_attack`, `mid_attack`, `long_attack`: `striking`, else blocking —
    /// backing off unless a coin by the level.
    fn busy(&self, strike: (i32, i32), shared: &mut Shared) -> Option<Buttons> {
        self.striking(strike, shared).or_else(|| {
            (self.motion.id == Some(MOTION_BLOCK)).then(|| {
                if shared.rand.rand() % shared.ease_roll() != 0 {
                    Buttons::BACK
                } else {
                    Buttons::empty()
                }
            })
        })
    }

    /// `phase` 0 of the fight by the weapon: `goal_move` by `r`; there, or struck — `phase` 1.
    fn goal_phase(
        &mut self,
        t: &Think,
        r: i32,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        let input = self.goal_move(t, r, others, area, shared);
        if (input.is_empty()) || t.contact.contains(Contact::HIT) {
            self.mind.phase = 1;
        }
        input
    }

    /// The target too far for the fight by the weapon: `phase` 0 and a new goal, maybe an item
    /// (`use_item`).
    fn regroup(&mut self, shared: &mut Shared) {
        self.mind.phase = 0;
        self.mind.goal = None;
        self.use_item(shared);
    }

    /// A roll to the left or right on a coin toss.
    fn roll_aside(&mut self, shared: &mut Shared) -> Buttons {
        let roll = if shared.rand.rand() & 1 != 0 {
            PadCmd::RollL
        } else {
            PadCmd::RollR
        };
        self.input.combo_set(&shared.tables.combos, roll)
    }

    /// One to help (`aid_types`, on a coin toss; Japan's — its one) born here turned to `rot_y`,
    /// with this one's target, armed.
    fn spawn_aid(&self, rot_y: f32, area: &Area, shared: &mut Shared) -> Human {
        let kind = if shared.tables.edition.japan() {
            0
        } else {
            (shared.rand.rand() % 2) as usize
        };
        let mut e = shared.aid[kind]
            .clone()
            .born((self.pos, rot_y), area, shared);
        e.look_at = self.look_at;
        e.ai_init(THINK_AID);
        e.weapon_hold(true, &mut shared.collisions);
        e.set_motion(MOTION_ARMED, true, &shared.default);
        e
    }

    /// To the target offset by `goal` (a new random one `r` away when it is zero, or when bumped or
    /// struck); 0 — there within 500, at a wall, or the target nearer than 1000.
    fn goal_move(
        &mut self,
        t: &Think,
        r: i32,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        let Some(target) = self.look_pos(others, &shared.items) else {
            return Buttons::empty();
        };
        let d = target.xz() + self.mind.goal.unwrap_or_default() - self.pos.xz();
        if ((d.x.abs() < 500.0) && (d.y.abs() < 500.0))
            || t.contact.contains(Contact::WALL)
            || (shared.ai.dist < 1000)
        {
            return Buttons::empty();
        }
        if t.contact.intersects(Contact::BUMP | Contact::HIT) || self.mind.goal.is_none() {
            let a = shared.rand.rand();
            let goal = Vec2::new(((rcos(a) * r) >> 12) as f32, ((rsin(a) * r) >> 12) as f32);
            self.mind.goal = goal_at(goal);
        }
        self.turn_to(t, d, area, shared)
    }

    /// In the stance at the first frame (Japan's — any time, on a roll by the level):
    /// `ItemKind::Kusuri` drunk below a third of its hp; else a shuriken or a bomb thrown at the
    /// target ahead, Japan's also spikes behind it. Besides `HUMAN_T_NINJA`'s medicine, an enemy
    /// has only the items it stumbled on (`item::trap`).
    fn use_item(&mut self, shared: &mut Shared) {
        let jp = shared.tables.edition.japan();
        let ready = if jp {
            shared.rand.rand() % ((shared.ease() >> 1) + 1) == 0
        } else {
            (self.motion.frame == 0) && (self.action == Action::Armed)
        };
        if !ready {
            return;
        }
        let has = self.items.map(|n| n != 0);
        let (aim, toss) = if jp { (200, 500) } else { (100, 300) };
        let a = shared.ai.angle.abs();
        if has[ItemKind::Kusuri] && (self.hp < self.max_hp / 3) {
            item::fire(self, ItemKind::Kusuri, self.shot_from(), shared);
        } else if has[ItemKind::Shuriken] && (a < angle(aim)) {
            self.set_motion(MOTION_AIM, true, &shared.default);
        } else if has[ItemKind::Fire] && (a < angle(toss)) && ((!jp) || (shared.ai.dist < 5000)) {
            self.set_motion(MOTION_ITEM_TOSS, true, &shared.default);
        } else if jp && has[ItemKind::Makibisi] && (a > angle(1500)) {
            self.set_motion(MOTION_ITEM_THROW, true, &shared.default);
        }
    }

    /// The fight with a short weapon (an animal — `animal_attack`): to the target offset by up to
    /// 2000 (`goal_move`, `phase` 0), striking at it within 2500; then fights it there — strikes
    /// from 1500..4000 no oftener than `attack_next`, rolls aside or at it, backs off; further than
    /// 4000 — to the target again, leaping.
    fn short_attack(
        &mut self,
        t: &Think,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        if self.kind & HUMAN_G_MASK == HUMAN_G_ANIMAL {
            return self.animal_attack(t, area, shared);
        }
        if let Some(input) = self.busy((2000, 1000), shared) {
            return input;
        }
        let ease = shared.ease();
        let (dist, a) = (shared.ai.dist, shared.ai.angle);
        if self.mind.phase == 0 {
            if (dist < 2500) && (a.abs() < angle(1500)) {
                if self.motion.frame & 0xf != 0 {
                    return Buttons::empty();
                }
                self.mind.phase = 1;
                return side(a, angle(500)) | Buttons::ATTACK;
            }
            let mut input = self.goal_phase(t, 2000, others, area, shared);
            if (dist > 4000) && (a.abs() < angle(100)) && (shared.rand.rand() % 5 == 0) {
                input = Buttons::FORWARD | Buttons::JUMP;
            }
            return input;
        }
        let combos = &shared.tables.combos;
        if self.motion.frame & 0xf != 0 {
            let mut input = self.input.cur;
            if dist < 1500 {
                if a.abs() < angle(1000) {
                    input = Buttons::BACK;
                } else if a.abs() > angle(1500) {
                    input = if dist < 1000 {
                        self.input.combo_set(combos, PadCmd::RollF)
                    } else {
                        Buttons::FORWARD
                    };
                } else if shared.rand.rand() % 30 == 0 {
                    input = self.input.combo_set(combos, PadCmd::StrikeRoll);
                }
            }
            return input;
        }
        if dist > 4000 {
            self.regroup(shared);
            return if dist > 5000 {
                Buttons::FORWARD | Buttons::JUMP
            } else {
                Buttons::empty()
            };
        }
        if t.contact.contains(Contact::WALL) {
            self.mind.phase = 0;
        }
        let mut input = side(a, angle(500));
        if (dist > 1500)
            && (dist < 4000)
            && (a.abs() < angle(1000))
            && (shared.rand.rand() % shared.ease_roll() == 0)
            && (shared.frame > shared.ai.attack_next)
        {
            shared.ai.attack_next = shared.frame + ease as u32 * 10;
            if shared.rand.rand() % 3 == 0 {
                input = Buttons::BACK;
            }
            return input | Buttons::ATTACK;
        }
        let rand = &mut shared.rand;
        let combos = &shared.tables.combos;
        if a.abs() > angle(1500) {
            input |= Buttons::BACK;
        } else if dist > 3000 {
            if (a.abs() < angle(200)) && (dist > 3500) {
                if rand.rand() & 1 != 0 {
                    input = self.input.combo_set(combos, PadCmd::RollF);
                } else if rand.rand() & 1 != 0 {
                    input = self.input.combo_set(combos, PadCmd::StrikeRoll);
                } else {
                    self.use_item(shared);
                }
            } else {
                input |= Buttons::FORWARD;
            }
        } else if dist < 1500 {
            if a > angle(300) {
                input = self.input.combo_set(combos, PadCmd::RollL);
            } else if a < -angle(300) {
                input = self.input.combo_set(combos, PadCmd::RollR);
            } else if dist < 1000 {
                input = if rand.rand() & 1 != 0 {
                    Buttons::BACK | Buttons::JUMP
                } else {
                    Buttons::ATTACK | Buttons::CROUCH
                };
            } else {
                input |= Buttons::ATTACK;
            }
        } else if rand.rand() & 1 != 0 {
            input = if a > angle(100) {
                self.input.combo_set(combos, PadCmd::RollR)
            } else if a < -angle(100) {
                self.input.combo_set(combos, PadCmd::RollL)
            } else {
                self.input.combo_set(combos, PadCmd::RollB)
            };
        }
        input
    }

    /// An animal's: bites the target right in front of it within 2000, else runs on for 30 ticks
    /// (`phase` counts; at 30 a voice, not at Japan), then turns to it until 90.
    fn animal_attack(&mut self, t: &Think, area: &Area, shared: &mut Shared) -> Buttons {
        if matches!(self.action, Action::Strike | Action::Jump) {
            self.mind.phase = 0;
            return Buttons::empty();
        }
        if (shared.ai.dist < 2000) && (shared.ai.angle.abs() < angle(200)) {
            return Buttons::ATTACK;
        }
        self.mind.phase = self.mind.phase.wrapping_add(1);
        let input = self.turn_to(t, Vec2::ZERO, area, shared);
        match self.mind.phase {
            ..30 => Buttons::FORWARD,
            30 if !shared.tables.edition.japan() => {
                self.voice(HumanSe::Suspect, shared);
                input
            }
            90.. => input,
            _ => input & Buttons::TURN,
        }
    }

    /// The fight with a ranged weapon: nearer than 5000 turns to the target backing off out of
    /// 1000..3000, shooting when it aims within 200; further shoots now and then, sidesteps or
    /// rolls to aim, turning right at the target as it shoots; further than 15000 — to the target.
    fn ranged_attack(&mut self, t: &mut Think, area: &Area, shared: &mut Shared) -> Buttons {
        if let Some(input) = self.striking((AI_RANGED_RANGE, 500), shared) {
            return input;
        }
        let (dist, a) = (shared.ai.dist, shared.ai.angle);
        if (dist < AI_RANGED_RANGE) && (t.sense != Sense::Hidden) {
            t.sense = Sense::None;
        }
        let aims = (a.abs() < angle(200)) && (self.motion.id == Some(MOTION_ARMED));
        let mut input;
        if dist < 5000 {
            if a.abs() < angle(1000) {
                input = self.turn_to(t, Vec2::ZERO, area, shared) & Buttons::TURN;
                if !(1000..=3000).contains(&dist) {
                    input |= Buttons::BACK;
                }
                if aims {
                    input = Buttons::ATTACK;
                }
            } else {
                input = Buttons::FORWARD;
            }
        } else {
            input = self.ranged_far(t, aims, area, shared);
        }
        if input == Buttons::ATTACK {
            self.rot.y += a;
        }
        input
    }

    /// Japan's `ranged_attack`: nearer than 5000 turns to the target backing off (further than 3500
    /// — maybe an item); further as `ranged_far`, backing off from one behind it. No turning right
    /// at the target as it shoots.
    fn ranged_attack_jp(&mut self, t: &mut Think, area: &Area, shared: &mut Shared) -> Buttons {
        if self.action == Action::Jump {
            return Buttons::empty();
        }
        let (dist, a) = (shared.ai.dist, shared.ai.angle);
        if (dist < AI_RANGED_RANGE) && (t.sense != Sense::Hidden) {
            t.sense = Sense::None;
        }
        if dist < 5000 {
            let input = if a.abs() < angle(1000) {
                (self.turn_to(t, Vec2::ZERO, area, shared) & Buttons::TURN) | Buttons::BACK
            } else {
                Buttons::FORWARD
            };
            if dist > 3500 {
                self.use_item(shared);
            }
            return input;
        }
        let aims = (a.abs() < angle(200)) && (self.motion.id == Some(MOTION_ARMED));
        let mut input = self.ranged_far(t, aims, area, shared);
        if a.abs() > angle(1500) {
            input |= Buttons::BACK;
        }
        input
    }

    /// `ranged_attack` further than 5000: shoots now and then when it `aims`, sidesteps or rolls to
    /// aim, else maybe an item; further than 15000 — to the target.
    fn ranged_far(&mut self, t: &Think, aims: bool, area: &Area, shared: &mut Shared) -> Buttons {
        let a = shared.ai.angle;
        let mut input = Buttons::empty();
        if (shared.rand.rand() % (shared.ease() * 4) == 0) && aims {
            input = Buttons::ATTACK;
        }
        let combos = &shared.tables.combos;
        if shared.ai.dist > 15000 {
            input = self.turn_to(t, Vec2::ZERO, area, shared);
        } else if a > angle(200) {
            input = Buttons::RIGHT;
        } else if a > angle(100) {
            input = self.input.combo_set(combos, PadCmd::RollR);
        } else if a < -angle(200) {
            input = Buttons::LEFT;
        } else if a < -angle(100) {
            input = self.input.combo_set(combos, PadCmd::RollL);
        } else {
            self.use_item(shared);
        }
        input
    }

    /// The fight with a mid weapon: to the target offset by up to 3000 (`goal_move`, `phase` 0),
    /// then fights it there — turns to it, strikes from 1000..3000 no oftener than `attack_next`,
    /// backs off, rolls aside; further than 5000 — to the target again.
    fn mid_attack(
        &mut self,
        t: &Think,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        if let Some(input) = self.busy((2000, 500), shared) {
            return input;
        }
        let ease = shared.ease();
        let (dist, a) = (shared.ai.dist, shared.ai.angle);
        if self.mind.phase == 0 {
            let mut input = self.goal_phase(t, 3000, others, area, shared);
            if (dist > 5000) && (a.abs() < angle(100)) && (shared.rand.rand() % 5 == 0) {
                input = Buttons::FORWARD | Buttons::JUMP;
            }
            return input;
        }
        if self.motion.frame & 0xf != 0 {
            let mut input = self.input.cur;
            if dist < 2000 {
                if a.abs() < angle(1000) {
                    input = Buttons::BACK;
                } else if a.abs() > angle(1500) {
                    input = Buttons::FORWARD;
                }
            }
            return input;
        }
        if dist > 5000 {
            self.regroup(shared);
            return Buttons::empty();
        }
        if t.contact.contains(Contact::WALL) {
            self.mind.phase = 0;
        }
        let mut input = side(a, angle(500));
        if (dist > 1000)
            && (dist < 3000)
            && (a.abs() < angle(1200))
            && (shared.rand.rand() % shared.ease_roll() == 0)
            && (shared.frame > shared.ai.attack_next)
        {
            shared.ai.attack_next = shared.frame + ease as u32 * 10;
            if shared.rand.rand() % 3 == 0 {
                input = Buttons::BACK;
            }
            return input | Buttons::ATTACK;
        }
        let combos = &shared.tables.combos;
        if (a.abs() > angle(1000)) || (dist < 2000) {
            if dist >= 1000 {
                input |= Buttons::BACK;
            } else {
                match shared.rand.rand() % 4 {
                    0 => input = Buttons::BACK | Buttons::JUMP,
                    1 => input = Buttons::ATTACK | Buttons::CROUCH,
                    2 => input = self.input.combo_set(combos, PadCmd::RollB),
                    _ => input |= Buttons::ATTACK,
                }
            }
        } else if dist > 3000 {
            input |= Buttons::FORWARD;
            if dist > 4000 {
                if shared.rand.rand() & 1 != 0 {
                    input = self.input.combo_set(combos, PadCmd::RollF);
                } else if a.abs() < angle(500) {
                    input = self.input.combo_set(combos, PadCmd::StrikeRoll);
                } else {
                    self.use_item(shared);
                }
            }
        } else if shared.rand.rand() & 1 != 0 {
            if a > angle(100) {
                input = self.input.combo_set(combos, PadCmd::RollR);
            } else if a < -angle(100) {
                input = self.input.combo_set(combos, PadCmd::RollL);
            }
        }
        input
    }

    /// Facing the target, an attack no oftener than every `30 · ease` ticks — further than 4000 the
    /// buttons held (Japan — a striking roll), then a striking roll, a strike (crouched within
    /// 2000); else the fight by the weapon (`attack_sub`).
    fn chase_attack(
        &mut self,
        t: &mut Think,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        let dist = shared.ai.dist;
        if (dist < AI_ENGAGE_RANGE) && (t.sense != Sense::Hidden) {
            t.sense = Sense::None;
        }
        let ease = shared.ease() as u32;
        if (shared.ai.attack_next + ease * 30 < shared.frame)
            && (shared.ai.angle.abs() < angle(500))
        {
            let jp = shared.tables.edition.japan();
            let input = if (dist > 4000) && !jp {
                self.input.cur
            } else if dist > if jp { 4000 } else { 3000 } {
                self.input
                    .combo_set(&shared.tables.combos, PadCmd::StrikeRoll)
            } else if dist < 2000 {
                Buttons::ATTACK | Buttons::CROUCH
            } else {
                Buttons::ATTACK
            };
            shared.ai.attack_next = shared.frame + ease * 10;
            input
        } else {
            self.attack_sub(t, others, area, shared)
        }
    }

    /// Keeps the target at the weapon's range (`Tables::keep_ranges`), turned to it — within half
    /// of it strikes or backs off, within it strikes, rolls at it or steps nearer, further rolls
    /// aside (at an aiming player) or ahead.
    fn point_attack(&mut self, t: &mut Think, others: &Others, shared: &mut Shared) -> Buttons {
        let class = self.weapon_class();
        let ranged = class == WeaponClass::Ranged;
        let (dist, a) = (shared.ai.dist, shared.ai.angle);
        if self.action == Action::Strike {
            return if ranged {
                self.strike_again(AI_RANGED_RANGE, 500, shared)
            } else {
                self.strike_again(3000, 1500, shared)
            };
        }
        if (t.sense != Sense::Hidden)
            && ((ranged && (dist < AI_ENGAGE_RANGE_POINT)) || (dist < AI_ENGAGE_RANGE))
        {
            t.sense = Sense::None;
        }
        let mut input = side(a, angle((4 - class as i32) * units(self.turn)));
        let ease = shared.ease();
        let keep = shared.tables.keep_ranges[class as usize];
        let r = if ranged { 4000 } else { keep / 2 };
        let combos = &shared.tables.combos;
        if dist < r {
            if (a.abs() < angle(1000)) && (self.motion.frame == 0) {
                if (dist < 2000) && (shared.rand.rand() % (ease + 1) == 0) {
                    input = Buttons::ATTACK | Buttons::CROUCH;
                } else {
                    input |= Buttons::ATTACK;
                }
            } else {
                input |= Buttons::BACK;
            }
        } else if dist < keep {
            if ranged {
                if (input.is_empty()) && (shared.rand.rand() % (ease * 4) == 0) {
                    input = Buttons::ATTACK;
                }
            } else if (a.abs() < angle(100)) && (keep - 1000 < dist) {
                input = self.input.combo_set(combos, PadCmd::StrikeRoll);
            } else if (self.motion.frame == 0) && (a.abs() < angle(1200)) {
                input |= Buttons::ATTACK;
            } else if r + 500 < dist {
                input |= Buttons::FORWARD;
            }
        } else if self.action == Action::Armed {
            let player = self.player_in(others).expect("a stage has the player");
            if player.action == Action::Aim {
                input = self.roll_aside(shared);
            } else if (self.motion.frame == 0) && (shared.rand.rand() % 3 == 0) {
                input = self.input.combo_set(combos, PadCmd::RollF);
            } else {
                self.use_item(shared);
            }
        }
        if (self.motion.frame == 0)
            && (shared.rand.rand() % 30 == 0)
            && (self.action == Action::Armed)
        {
            self.set_motion(MOTION_TAUNT, true, &shared.default);
        }
        input
    }

    /// Japan's `point_attack`: keeps the target at the weapon's range (`Tables::keep_ranges`),
    /// turned to it — within half of it (an archer's — 3000) backs off, striking at the first
    /// frame; within it strikes or steps nearer, further maybe an item.
    fn point_attack_jp(&mut self, t: &mut Think, shared: &mut Shared) -> Buttons {
        if self.action == Action::Strike {
            return self.strike_again(3000, 1500, shared);
        }
        let class = self.weapon_class();
        let ranged = class == WeaponClass::Ranged;
        let (dist, a) = (shared.ai.dist, shared.ai.angle);
        if (t.sense != Sense::Hidden)
            && ((ranged && (dist < AI_ENGAGE_RANGE_POINT)) || (dist < AI_ENGAGE_RANGE))
        {
            t.sense = Sense::None;
        }
        let mut input = side(a, angle((4 - class as i32) * units(self.turn)));
        let keep = shared.tables.keep_ranges[class as usize];
        let r = if ranged { 3000 } else { keep / 2 };
        if dist < r {
            input |= Buttons::BACK;
            if self.motion.frame == 0 {
                input |= Buttons::ATTACK;
            }
        } else if dist < keep {
            if ranged {
                if (input.is_empty()) && (shared.rand.rand() % (shared.ease() * 4) == 0) {
                    input = Buttons::ATTACK;
                }
            } else if a.abs() < angle(1200) {
                input |= Buttons::ATTACK;
            } else {
                input |= Buttons::FORWARD;
            }
        } else {
            self.use_item(shared);
        }
        if (self.motion.frame == 0)
            && (shared.rand.rand() % 30 == 0)
            && self.flags.contains(HumanFlags::ARMED)
        {
            self.set_motion(MOTION_TAUNT, true, &shared.default);
        }
        input
    }

    /// Away from the target — backs off facing it, else runs; at a wall holds a turn away from it.
    /// Japan's turns to it within 6000, backs off facing it or runs within 3000, further runs
    /// unless facing it — facing it at 3000..6000 it stands; at a wall with the target behind holds
    /// a step right.
    fn escape(&mut self, t: &mut Think, shared: &Shared) -> Buttons {
        let (dist, a) = (shared.ai.dist, shared.ai.angle);
        if shared.tables.edition.japan() {
            if (dist < 15000) && (t.sense != Sense::Hidden) {
                t.sense = Sense::None;
            }
            let mut input = if dist < 6000 {
                side(-a, self.turn)
            } else {
                Buttons::empty()
            };
            let facing = a.abs() < angle(501);
            if dist < 3000 {
                if facing {
                    input |= Buttons::BACK;
                } else {
                    input = Buttons::FORWARD;
                }
            } else if !facing {
                input |= Buttons::FORWARD;
            }
            if t.contact.contains(Contact::WALL) && (a.abs() > angle(1500)) {
                self.mind.hold = Some((Buttons::RIGHT, 15));
            }
            return input;
        }
        if (shared.ai.dist < AI_ESCAPE_RANGE) && (t.sense != Sense::Hidden) {
            t.sense = Sense::None;
        }
        let mut input = side(-a, 0.0);
        input |= if a.abs() < angle(1000) {
            Buttons::BACK
        } else {
            Buttons::FORWARD
        };
        if t.contact.contains(Contact::WALL) && (a.abs() > angle(1000)) && self.mind.hold.is_none()
        {
            let time = 1000 / units(self.turn);
            self.mind.hold = Some((self.side_to_target(shared), time as u8));
        }
        input
    }

    /// Nearer to the target than `AI_ESCAPE_RANGE` (Japan — 18000) — `escape`; further, one to help
    /// (`aid_types`) comes in its place, facing the target, armed, in the attack, and this one
    /// goes: its boxes are deleted after the heir's is registered, as the original deletes it after
    /// creating the heir. Japan's with no help for the stage escapes from then on.
    fn call_aid(
        &mut self,
        t: &mut Think,
        area: &Area,
        shared: &mut Shared,
        born: &mut Option<Aid>,
    ) -> Buttons {
        let jp = shared.tables.edition.japan();
        if jp && (shared.ai.dist < AI_RANGED_RANGE) && (t.sense != Sense::Hidden) {
            t.sense = Sense::None;
        }
        if shared.ai.dist < if jp { 18000 } else { AI_ESCAPE_RANGE } {
            return self.escape(t, shared);
        }
        t.sense = Sense::Unseen;
        if shared.aid.is_empty() {
            self.mind.think.attack = Attack::Escape;
            return Buttons::empty();
        }
        let mut e = self.spawn_aid(self.rot.y + shared.ai.angle, area, shared);
        shared.collisions.delete(self.body_owner());
        self.attack_end(&mut shared.collisions);
        shared.human_num -= 1;
        // Drawn in its place from this tick.
        e.seen = self.seen;
        (t.state, t.flags, t.contact) = (e.state.or_attack(), e.flags, e.contact);
        if jp || (e.kind & HUMAN_G_MASK == HUMAN_G_CIVILIAN) {
            shared.tally.enemies += 1;
            shared.tally.civilians -= 1;
        }
        *born = Some(Aid::Heir(e));
        Buttons::empty()
    }

    /// Off to a point up to 5000 from the target (`goal_move`), backing off while facing it, now
    /// and then jumping within 2000; further than 4000 or at a wall (`flag`) — the fight by the
    /// weapon, until it strikes. Japan's: 6000, jumping within 4000, further than 6000.
    fn hitaway(
        &mut self,
        t: &mut Think,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        let (dist, a) = (shared.ai.dist, shared.ai.angle);
        if (dist < AI_ENGAGE_RANGE) && (t.sense != Sense::Hidden) {
            t.sense = Sense::None;
        }
        if self.action == Action::Strike {
            self.mind.flag = false;
            self.mind.goal = None;
            return self.strike_again(3000, 1500, shared);
        }
        if self.mind.flag {
            return self.attack_sub(t, others, area, shared);
        }
        let (r, jump_within, away) = if shared.tables.edition.japan() {
            (6000, 4000, 6000)
        } else {
            (5000, 2000, 4000)
        };
        let mut input = if a.abs() < angle(1000) {
            (self.turn_to(t, Vec2::ZERO, area, shared) & (Buttons::TURN | Buttons::BACK))
                | Buttons::BACK
        } else {
            self.goal_move(t, r, others, area, shared)
        };
        if (dist < jump_within) && (shared.rand.rand() % 30 == 0) {
            input |= Buttons::JUMP;
        }
        if (dist > away) || t.contact.contains(Contact::WALL) {
            self.mind.flag = true;
        }
        input
    }

    /// The fight with a long weapon: to the target offset by up to 3000 (`goal_move`, `phase` 0),
    /// now and then leaping on; then keeps it at 3000..4000 — strikes there, backs off nearer,
    /// strikes aside or leaps back; further it rolls at it or about; further than 5000 — to the
    /// target again.
    fn long_attack(
        &mut self,
        t: &Think,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        if let Some(input) = self.busy((3000, 1500), shared) {
            return input;
        }
        let ease = shared.ease();
        let (dist, a) = (shared.ai.dist, shared.ai.angle);
        if self.mind.phase == 0 {
            let mut input = self.goal_phase(t, 3000, others, area, shared);
            if (self.motion.frame == 0) && (shared.rand.rand() % 5 == 0) {
                input = Buttons::FORWARD | Buttons::JUMP;
            }
            return input;
        }
        let (near, strike_min) = if shared.tables.edition.japan() {
            (2500, 2000)
        } else {
            (3000, 3000)
        };
        if self.motion.frame & 0xf != 0 {
            let mut input = self.input.cur;
            if dist < near {
                if a.abs() < angle(500) {
                    input = Buttons::BACK;
                } else if a.abs() > angle(1500) {
                    input = Buttons::FORWARD;
                }
            }
            return input;
        }
        if dist > 5000 {
            self.regroup(shared);
            return Buttons::empty();
        }
        if t.contact.contains(Contact::WALL) {
            self.mind.phase = 0;
        }
        let mut input = side(a, angle(300));
        if (dist > strike_min) && (dist < 4000) && (shared.rand.rand() % shared.ease_roll() == 0) {
            shared.ai.attack_next = shared.frame + ease as u32 * 10;
            return input | Buttons::ATTACK;
        }
        let rand = &mut shared.rand;
        let combos = &shared.tables.combos;
        if (a.abs() > angle(1000)) || (dist < near) {
            input = if dist < 1000 {
                if rand.rand() & 1 != 0 {
                    Buttons::BACK | Buttons::JUMP
                } else {
                    Buttons::ATTACK | Buttons::CROUCH
                }
            } else if rand.rand() & 1 != 0 {
                Buttons::LEFT | Buttons::ATTACK
            } else {
                Buttons::RIGHT | Buttons::ATTACK
            };
        } else if dist > 4000 {
            if a.abs() < angle(50) {
                input = self.input.combo_set(combos, PadCmd::StrikeRoll);
            } else if self.motion.frame != 0 {
                input |= Buttons::FORWARD;
            } else if a > angle(50) {
                input = self.input.combo_set(combos, PadCmd::RollR);
            } else if a < -angle(50) {
                input = self.input.combo_set(combos, PadCmd::RollL);
            } else if rand.rand() & 1 != 0 {
                input = if rand.rand() & 1 != 0 {
                    self.input.combo_set(combos, PadCmd::RollF)
                } else {
                    Buttons::ATTACK | Buttons::JUMP
                };
            } else {
                self.use_item(shared);
            }
        }
        input
    }

    /// Calm, by `Handlers::idle`.
    fn calm(
        &mut self,
        t: &mut Think,
        pad: Buttons,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        match self.mind.think.idle {
            Idle::None | Idle::Pad2 => Buttons::empty(),
            Idle::Pad1 => pad,
            Idle::Trace => self.trace(t, area, shared),
            Idle::Watch => self.watch(t, area, shared),
            Idle::Random => self.wander(t, area, shared),
            Idle::Ninja => self.ninja(t, area, shared),
            Idle::Sleep => self.sleep(t, area, shared),
            Idle::Chase => self.chase(t, others, area, shared),
            Idle::Follow if shared.tables.edition.japan() => {
                self.follow_jp(t, others, area, shared)
            }
            Idle::Follow => self.follow(t, others, area, shared),
        }
    }

    /// Attacking once it has struck, by `Handlers::attack`.
    fn attack(
        &mut self,
        t: &mut Think,
        pad: Buttons,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
        born: &mut Option<Aid>,
    ) -> Buttons {
        match self.mind.think.attack {
            Attack::None | Attack::Pad2 => Buttons::empty(),
            Attack::Pad1 => pad,
            Attack::Chase => self.chase_attack(t, others, area, shared),
            Attack::Point if shared.tables.edition.japan() => self.point_attack_jp(t, shared),
            Attack::Point => self.point_attack(t, others, shared),
            Attack::Escape => self.escape(t, shared),
            Attack::Area if shared.tables.edition.japan() => {
                self.area_attack_jp(t, others, area, shared)
            }
            Attack::Area => self.area_attack(t, others, area, shared),
            Attack::Hitaway => self.hitaway(t, others, area, shared),
            Attack::Approach => self.approach(t, area, shared),
            Attack::CallAid => self.call_aid(t, area, shared, born),
        }
    }

    /// Alert without the alarm, by `Handlers::alert`.
    fn alert(
        &mut self,
        t: &Think,
        pad: Buttons,
        area: &Area,
        shared: &mut Shared,
        born: &mut Option<Aid>,
    ) -> Buttons {
        match self.mind.think.alert {
            Alert::None | Alert::Pad2 => Buttons::empty(),
            Alert::Pad1 => pad,
            Alert::Confirm => self.turn_to(t, Vec2::ZERO, area, shared) & Buttons::TURN,
            // At a wall, a step to the target's side (not at Japan).
            Alert::Contact => {
                if !shared.tables.edition.japan()
                    && t.contact.contains(Contact::WALL)
                    && self.mind.hold.is_none()
                {
                    self.mind.hold = Some((self.side_to_target(shared), 8));
                }
                self.turn_to(t, Vec2::ZERO, area, shared)
            }
            Alert::BodyFound => self.body_found(t, area, shared, born),
        }
    }

    /// Alert by a body at `goal` (`body_check`): to it (`count` 0) and the alarm there; then (on
    /// the easy level by chance, `timer` 1) looks round (`count` 1), else runs off (2) and, far
    /// from the target, calls one to help — the next character, alert by the same body — and walks
    /// back.
    fn body_found(
        &mut self,
        t: &Think,
        area: &Area,
        shared: &mut Shared,
        born: &mut Option<Aid>,
    ) -> Buttons {
        let goal = self.mind.goal.unwrap_or_default();
        let d = goal - self.pos.xz();
        match self.mind.count {
            0 => {
                let input = self.turn_to(t, d, area, shared);
                if (dist_xz(d) < AI_BODY_REACH) || t.contact.contains(Contact::WALL) {
                    alarm_set(shared);
                    self.voice(HumanSe::Alarm, shared);
                    if shared.easy && (shared.rand.rand() & 1 != 0) {
                        self.mind.timer = 1;
                    }
                    self.mind.count = if (self.mind.timer != 0)
                        || (shared.human_num >= 30)
                        || (shared.stage == Stage::Tanren)
                    {
                        1
                    } else {
                        2
                    };
                }
                input
            }
            1 => {
                let m = &mut self.mind;
                m.timer = (m.timer + 1) & 0x1f;
                let a = shared.ai.angle;
                if m.timer & 8 == 0 {
                    Buttons::empty()
                } else if m.timer != 8 {
                    self.input.cur
                } else if a.abs() >= angle(701) {
                    if a > 0.0 {
                        Buttons::RIGHT
                    } else {
                        Buttons::LEFT
                    }
                } else if shared.rand.rand() % 5 != 0 {
                    if shared.rand.rand() & 1 != 0 {
                        Buttons::LEFT
                    } else {
                        Buttons::RIGHT
                    }
                } else {
                    Buttons::FORWARD
                }
            }
            _ => {
                let a = angle_to(d.x, d.y, self.rot.y);
                let input = (if a > 0.0 {
                    Buttons::LEFT
                } else {
                    Buttons::RIGHT
                }) | if a.abs() < angle(1000) {
                    Buttons::BACK
                } else {
                    Buttons::FORWARD
                };
                let to = shared.ai.angle;
                if t.contact.contains(Contact::WALL)
                    && (to.abs() > angle(1000))
                    && self.mind.hold.is_none()
                {
                    let side = if to > 0.0 {
                        Buttons::LEFT
                    } else {
                        Buttons::RIGHT
                    };
                    self.mind.hold = Some((side, (1000 / units(self.turn)) as u8));
                }
                if shared.ai.dist > AI_ESCAPE_RANGE {
                    alarm_set(shared);
                    self.mind.count = 0;
                    self.mind.timer = 1;
                    self.voice(shout(shared), shared);
                    self.rot.y += a;
                    let mut e = self.spawn_aid(self.rot.y, area, shared);
                    e.mind.count = 0;
                    e.mind.timer = 1;
                    e.flags.insert(HumanFlags::NOTICED);
                    e.state = AiState::Alert;
                    let mut near = || (shared.rand.rand() % 5 - 2) as f32 * 500.0;
                    let x = near();
                    e.mind.goal = goal_at(goal + Vec2::new(x, near()));
                    e.voice(shout(shared), shared);
                    shared.tally.enemies += 1;
                    *born = Some(Aid::Next(e));
                }
                input
            }
        }
    }

    /// The target lost, by `Handlers::lost`.
    fn lost(&mut self, t: &mut Think, pad: Buttons, area: &Area, shared: &mut Shared) -> Buttons {
        match self.mind.think.lost {
            Lost::None | Lost::Pad2 => Buttons::empty(),
            Lost::Pad1 => pad,
            Lost::Abandon => self.abandon(t, area, shared),
            Lost::Contact => self.search(t, false, area, shared),
            Lost::Chase => self.search(t, true, area, shared),
        }
    }

    /// Facing the target, gives up by what it sees once the alarm is over — calm and sheathing (the
    /// boss never), alert, or back to the fight. Japan keeps `NOTICED` but when calm, has no alarm
    /// wait and stays lost while unseen.
    fn abandon(&mut self, t: &mut Think, area: &Area, shared: &mut Shared) -> Buttons {
        let jp = shared.tables.edition.japan();
        let f = if jp {
            t.flags
        } else {
            t.flags - HumanFlags::NOTICED
        };
        self.mind.goal = None;
        if self.kind & HUMAN_G_MASK == HUMAN_G_BOSS {
            if matches!(t.sense, Sense::Spot | Sense::Suspect) {
                (t.state, t.flags) = (AiState::Attack, f);
                if (self.motion.frame == 0) && (shared.rand.rand() % 60 == 0) {
                    self.voice(HumanSe::Spot, shared);
                }
            }
            return self.turn_to(t, Vec2::ZERO, area, shared) & Buttons::TURN;
        }
        if !jp && (shared.ai.alarm != 0) {
            if t.sense == Sense::Spot {
                (t.state, t.flags) = (AiState::Attack, f);
            }
            return self.turn_to(t, Vec2::ZERO, area, shared) & Buttons::TURN;
        }
        // Only its own handler waits to face the target; `search` comes here after it.
        if self.mind.think.lost == Lost::Abandon {
            let input = self.turn_to(t, Vec2::ZERO, area, shared) & Buttons::TURN;
            if !input.is_empty() {
                return input;
            }
        }
        match t.sense {
            Sense::Unseen if jp => {}
            Sense::Hidden | Sense::Unseen => {
                (t.state, t.flags) = (AiState::Idle, f - HumanFlags::NOTICED);
                self.set_motion(MOTION_WEAPON_SHEATHE, true, &shared.default);
                self.voice(HumanSe::Alarm, shared);
            }
            Sense::Suspect => {
                (t.state, t.flags) = (AiState::Alert, f);
                self.set_motion(MOTION_WEAPON_SHEATHE, true, &shared.default);
            }
            Sense::Spot => (t.state, t.flags) = (AiState::Attack, f),
            Sense::None => {}
        }
        Buttons::empty()
    }

    /// `Lost::Contact` and (`run`) `Lost::Chase`: to the goal until within `AI_ARRIVE_RANGE` (Japan
    /// 2000) or 256 ticks (`count` wraps), then 90 ticks turning to the target — running ahead the
    /// first 30 for `run` — and `abandon`. Japan's spot raises the alarm, its `Lost::Contact`
    /// counts only facing the target.
    fn search(&mut self, t: &mut Think, run: bool, area: &Area, shared: &mut Shared) -> Buttons {
        let jp = shared.tables.edition.japan();
        if t.sense == Sense::Spot {
            if jp {
                if self.kind & HUMAN_G_MASK != HUMAN_G_BOSS {
                    alarm_jp(shared);
                }
                self.voice(HumanSe::Spot, shared);
            }
            t.state = AiState::Attack;
            return Buttons::empty();
        }
        let m = &mut self.mind;
        let Some(goal) = m.goal else {
            let turn = side(shared.ai.angle, self.turn);
            if jp {
                if run || turn.is_empty() {
                    m.timer = m.timer.wrapping_add(1);
                    if m.timer > 90 {
                        return self.abandon(t, area, shared);
                    }
                }
            } else {
                if m.timer > 90 {
                    return self.abandon(t, area, shared);
                }
                m.timer += 1;
            }
            return match (run, m.timer < 30) {
                (false, _) => turn,
                (true, true) => Buttons::FORWARD | turn,
                (true, false) => Buttons::FORWARD,
            };
        };
        m.count = m.count.wrapping_add(1);
        let d = goal - self.pos.xz();
        let input = self.turn_to(t, d, area, shared);
        let arrive = if jp { 2000 } else { AI_ARRIVE_RANGE as i32 };
        if (dist_xz(d) < arrive) || (self.mind.count == 0) {
            self.mind.goal = None;
            self.mind.timer = 0;
        }
        input
    }

    /// 60 ticks turning to the target (the first 30) and standing, then its patrol. Japan's with no
    /// patrol walks home first.
    fn trace(&mut self, t: &Think, area: &Area, shared: &mut Shared) -> Buttons {
        if self.mind.path.is_none()
            && let Some(input) = self.homeward(t, area, shared)
        {
            return input;
        }
        let m = &mut self.mind;
        if m.timer != 0 {
            m.timer = m.timer.wrapping_add(1);
            return self.path_step(shared.tables.edition);
        }
        let count = m.count;
        m.count = m.count.wrapping_add(1);
        if count >= 60 {
            m.timer = 1;
            m.count = 0;
            return Buttons::empty();
        }
        if m.count < 30 {
            side(shared.ai.angle, self.turn)
        } else {
            Buttons::empty()
        }
    }

    /// Japan's `trace`, `watch` away from home further than `AI_ARRIVE_RANGE` along x or z: back to
    /// it.
    fn homeward(&mut self, t: &Think, area: &Area, shared: &mut Shared) -> Option<Buttons> {
        let d = self.mind.home - self.pos.xz();
        (shared.tables.edition.japan()
            && ((d.x.abs() > AI_ARRIVE_RANGE) || (d.y.abs() > AI_ARRIVE_RANGE)))
            .then(|| self.turn_to(t, d, area, shared))
    }

    /// Looks round, turning a random way for 12 ticks once in 128; Japan's walks home first.
    fn watch(&mut self, t: &Think, area: &Area, shared: &mut Shared) -> Buttons {
        if let Some(input) = self.homeward(t, area, shared) {
            return input;
        }
        let m = &mut self.mind;
        if m.timer & 0x7f != 0 {
            m.timer = m.timer.wrapping_add(1);
            return Buttons::empty();
        }
        let input = if m.flag {
            Buttons::RIGHT
        } else {
            Buttons::LEFT
        };
        let count = m.count;
        m.count = m.count.wrapping_add(1);
        if count > 10 {
            m.flag = shared.rand.rand() & 1 != 0;
            m.count = 0;
            m.timer = m.timer.wrapping_add(1);
        }
        input
    }

    /// To a random point near home; there (or at a wall, not at Japan) — another.
    fn wander(&mut self, t: &Think, area: &Area, shared: &mut Shared) -> Buttons {
        self.mind.timer = self.mind.timer.wrapping_add(1);
        if self.mind.timer == 1 {
            self.mind.goal = goal_at(self.near_home(shared));
            return Buttons::empty();
        }
        let d = self.mind.goal.unwrap_or_default() - self.pos.xz();
        if ((d.x.abs() < AI_ARRIVE_RANGE) && (d.y.abs() < AI_ARRIVE_RANGE))
            || (t.contact.contains(Contact::WALL) && !shared.tables.edition.japan())
        {
            self.mind.timer = 0;
            return Buttons::empty();
        }
        self.turn_to(t, d, area, shared)
    }

    /// A random point in the square `AI_WANDER_RANGE` round home (`wander`, `chase`).
    fn near_home(&self, shared: &mut Shared) -> Vec2 {
        let mut near = |home: f32| {
            home + (shared.rand.rand() % (2 * AI_WANDER_RANGE) - AI_WANDER_RANGE) as f32
        };
        let x = near(self.mind.home.x);
        Vec2::new(x, near(self.mind.home.y))
    }

    /// After 30 ticks wanders as `wander`, leaping ahead while walking where `leaps`. Japan's turns
    /// to the target the first 30 and leaps whenever it walks on with the floor ahead not deeper
    /// than 8000.
    fn ninja(&mut self, t: &Think, area: &Area, shared: &mut Shared) -> Buttons {
        if self.action == Action::Jump {
            return Buttons::empty();
        }
        let jp = shared.tables.edition.japan();
        let count = self.mind.count;
        self.mind.count = count.wrapping_add(1);
        if count < 31 {
            return if jp {
                self.turn_to(t, Vec2::ZERO, area, shared) & Buttons::TURN
            } else {
                Buttons::empty()
            };
        }
        let input = self.wander(t, area, shared);
        if jp {
            // No floor (the least `i32`) is below 8000 too.
            return if input.contains(Buttons::FORWARD) && t.front.0.is_none_or(|f| f < 8000) {
                Buttons::FORWARD | Buttons::JUMP
            } else {
                input
            };
        }
        if (self.motion.id == Some(MOTION_WALK)) && self.leaps(area, shared) {
            Buttons::FORWARD | Buttons::JUMP
        } else {
            input
        }
    }

    /// To where the nearest one within `AI_CHASE_RANGE` stood (none — a point near home); there (or
    /// at a wall) — strikes and looks again.
    fn chase(&mut self, t: &Think, others: &Others, area: &Area, shared: &mut Shared) -> Buttons {
        self.mind.timer = self.mind.timer.wrapping_add(1);
        if self.mind.timer == 1 {
            self.mind.goal = goal_at(match self.nearest(others, AI_CHASE_RANGE) {
                Some(e) => e.pos.xz(),
                None => self.near_home(shared),
            });
            return Buttons::empty();
        }
        let d = self.mind.goal.unwrap_or_default() - self.pos.xz();
        let input = self.turn_to(t, d, area, shared);
        if input.is_empty() {
            self.mind.timer = 0;
            return Buttons::ATTACK;
        }
        input
    }

    /// Sees nothing, but once in 32 ticks notices the player within `AI_FOLLOW_NOTICE` in front and
    /// attacks it; follows `look_at` to `AI_FOLLOW_STOP`, looking round when it is near but out of
    /// reach above or below. No `look_at` — `watch`.
    fn follow(
        &mut self,
        t: &mut Think,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        if self.look_at.is_none() {
            return self.watch(t, area, shared);
        }
        t.sense = Sense::Unseen;
        if shared.frame & 0x1f == 0 {
            let player = self.player_in(others).expect("a stage has the player");
            let d = player.pos - self.pos;
            if (dist_xz(d.xz()) <= AI_FOLLOW_NOTICE)
                && (d.y.abs() <= AI_SENSE_HEIGHT)
                && (angle_to(d.x, d.z, self.rot.y).abs() < SIGHT_CONE)
                && (player.item_active != Some(ItemKind::Hensin))
            {
                self.look_at = Some(Look::Human(player.id));
                t.state = AiState::Attack;
                self.set_motion(MOTION_WEAPON_DRAW, true, &shared.default);
                self.mind.goal = None;
                self.voice(HumanSe::Spot, shared);
                // The alarm set (`alarm_set`), then 0 at once.
                shared.ai.alarm = 0;
            }
        }
        let target = self
            .look_pos(others, &shared.items)
            .expect("lookAt is there");
        let d = target - self.pos;
        let dist = dist_xz(d.xz());
        if dist < AI_FOLLOW_STOP {
            return Buttons::empty();
        }
        if (dist < 4000) && (d.y.abs() > AI_REACH_HEIGHT) {
            return self.watch(t, area, shared);
        }
        self.turn_to(t, d.xz(), area, shared)
    }

    /// Japan's `follow`: once in 32 ticks one not an animal notices the player within 2000 all
    /// round and attacks it, without the alarm; it always goes on to where `look_at` was.
    fn follow_jp(
        &mut self,
        t: &mut Think,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> Buttons {
        let Some(target) = self.look_pos(others, &shared.items) else {
            return self.watch(t, area, shared);
        };
        t.sense = Sense::Unseen;
        let to = target.xz() - self.pos.xz();
        if (self.kind & HUMAN_G_MASK != HUMAN_G_ANIMAL) && (shared.frame & 0x1f == 0) {
            let player = self.player_in(others).expect("a stage has the player");
            let d = player.pos - self.pos;
            if (dist_xz(d.xz()) <= 2000) && (d.y.abs() <= AI_SENSE_HEIGHT) {
                self.look_at = Some(Look::Human(player.id));
                t.state = AiState::Attack;
                self.set_motion(MOTION_WEAPON_DRAW, true, &shared.default);
                self.mind.goal = None;
                self.voice(HumanSe::Spot, shared);
            }
        }
        self.turn_to(t, to, area, shared)
    }

    /// Lies down and sleeps, seeing nothing; woken by the alarm (Japan's — until its frame) or a
    /// bump, turns to the target.
    fn sleep(&mut self, t: &mut Think, area: &Area, shared: &mut Shared) -> Buttons {
        let mut input = Buttons::empty();
        if self.motion.id == Some(MOTION_SLEEP) {
            t.sense = Sense::Unseen;
        } else if self.motion.frame == 0 {
            input = Buttons::FORWARD | Buttons::ITEM_NEXT;
        }
        let alarm = if shared.tables.edition.japan() {
            shared.ai.alarm >= shared.frame as i32
        } else {
            shared.ai.alarm != 0
        };
        if alarm || t.contact.contains(Contact::BUMP) {
            input = self.turn_to(t, Vec2::ZERO, area, shared) & Buttons::TURN;
        }
        input
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;
    use crate::exe::tests::main_exe;
    use crate::human::tests::{akindo, human, rikimaru};

    /// `rsin`, `rcos` against the console library's quarter-wave table in MAIN.EXE (Japan's GAME.EXE).
    #[test]
    fn sine_is_its_table() {
        if crate::data::tests::no_data() {
            return;
        }
        let exe = main_exe();
        let table = match exe.edition() {
            Edition::Eu => 0x8008_ef4c,
            Edition::Us => 0x8008_dd20,
            Edition::Jp => 0x8008_41c8,
            Edition::Jp1 => 0x8008_3db0,
        };
        for i in 0..=1024 {
            let v = i32::from(exe.i16(table + 2 * i as u32).unwrap());
            assert_eq!((rsin(i), rcos(1024 - i), rsin(-i)), (v, v, -v), "{i}");
        }
    }

    /// `follow`: without `look_at` looks round; on a tick it looks (one in 32) notices the player
    /// 3000 ahead, unless disguised, and attacks (no alarm); follows it, standing when nearer than
    /// `AI_FOLLOW_STOP`.
    #[test]
    fn a_follower_notices_the_player_ahead() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        let (mut guard, mut shared) = human(0x10, "ROUNIN");
        shared.tables.edition = Edition::Eu;
        let (mut player, _) = rikimaru();
        (player.id, guard.id) = (0, 1);
        guard.pos = Vec3::ZERO;
        guard.rot.y = 0.0;
        guard.mind.think.idle = Idle::Follow;
        player.pos = Vec3::new(0.0, 0.0, -3000.0);
        let mut humans = [player, guard];
        let mut think = |humans: &mut [Human], frame| {
            shared.frame = frame;
            let (h, others) = Others::split(humans, 1);
            let mut t = Think {
                state: AiState::Idle,
                flags: h.flags,
                contact: h.contact,
                sense: Sense::None,
                front: (Some(0), 0),
                back: (Some(0), 0),
            };
            let input = h.follow(&mut t, &others, &area, &mut shared);
            (input, t.state, t.sense, shared.ai.alarm)
        };
        assert_eq!(
            think(&mut humans, 32),
            (Buttons::LEFT, AiState::Idle, Sense::None, 0)
        );
        humans[1].look_at = Some(Look::Human(0));
        assert_eq!(
            think(&mut humans, 31),
            (Buttons::FORWARD, AiState::Idle, Sense::Unseen, 0)
        );
        humans[0].item_active = Some(ItemKind::Hensin);
        assert_eq!(
            think(&mut humans, 32),
            (Buttons::FORWARD, AiState::Idle, Sense::Unseen, 0)
        );
        humans[0].item_active = None;
        assert_eq!(
            think(&mut humans, 32),
            (Buttons::FORWARD, AiState::Attack, Sense::Unseen, 0)
        );
        humans[0].pos.z = -150.0;
        assert_eq!(think(&mut humans, 33).0, Buttons::empty());
    }

    /// `use_item` with the items one stumbled on: a shuriken at the target ahead, a bomb a little
    /// aside; Japan's also spikes behind, EU's not.
    #[test]
    fn an_enemy_uses_the_items_it_picked_up() {
        if crate::data::tests::no_data() {
            return;
        }
        for (edition, kind, a, motion) in [
            (Edition::Eu, ItemKind::Shuriken, 50, MOTION_AIM),
            (Edition::Eu, ItemKind::Shuriken, 150, MOTION_ARMED),
            (Edition::Eu, ItemKind::Fire, 200, MOTION_ITEM_TOSS),
            (Edition::Eu, ItemKind::Makibisi, 2000, MOTION_ARMED),
            (Edition::Jp, ItemKind::Shuriken, 150, MOTION_AIM),
            (Edition::Jp, ItemKind::Makibisi, 2000, MOTION_ITEM_THROW),
        ] {
            let (mut guard, mut shared) = human(0x10, "ROUNIN");
            shared.tables.edition = edition;
            guard.set_motion(MOTION_ARMED, false, &shared.default);
            guard.motion.frame = 0;
            guard.items[kind] = 1;
            (shared.ai.angle, shared.ai.dist) = (angle(a), 3000);
            guard.use_item(&mut shared);
            assert_eq!(guard.motion.id, Some(motion), "{edition:?} {kind:?} at {a}");
        }
    }

    /// A scene's actor (`HumanFlags::AI` off, attacking, hp −1) thawed by the cull still looks
    /// round by its `think[0]`.
    #[test]
    fn a_thawed_scene_actor_looks_round() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        for edition in [Edition::Eu, Edition::Jp] {
            let (mut actor, mut shared) = human(0x10, "ROUNIN");
            shared.tables.edition = edition;
            actor.flags.remove(HumanFlags::AI);
            (actor.state, actor.hp) = (AiState::Attack, -1);
            actor.mind.think.idle = Idle::Watch;
            actor.mind.home = actor.pos.xz();
            (actor.mind.timer, actor.mind.count) = (0, 11);
            let mut drawn = shared.rand.clone();
            drawn.rand();
            let (command, _) =
                actor.think(Command::default(), &Others::default(), &area, &mut shared);
            assert_eq!(
                (command.buttons, shared.rand.seed),
                (Buttons::LEFT, drawn.seed),
                "{edition:?}"
            );
        }
    }

    /// `body_found` at the body raises the alarm, then runs off to call help, but in the training
    /// only looks round.
    #[test]
    fn in_the_training_one_at_a_body_only_looks_round() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        for (stage, count) in [(Stage::Akindo, 2), (Stage::Tanren, 1)] {
            let (mut guard, mut shared) = human(0x10, "ROUNIN");
            (shared.stage, shared.easy) = (stage, false);
            guard.mind.goal = Some(guard.pos.xz());
            let t = Think {
                state: AiState::Alert,
                flags: guard.flags,
                contact: guard.contact,
                sense: Sense::None,
                front: (Some(0), 0),
                back: (Some(0), 0),
            };
            guard.body_found(&t, &area, &mut shared, &mut None);
            assert_eq!(
                (guard.mind.count, shared.ai.alarm != 0),
                (count, true),
                "{stage:?}"
            );
        }
    }

    /// Japan's `follow` notices the player within 2000 behind too and attacks it, going on to where
    /// its `look_at` was; Japan's `call_aid` with no help for the stage only escapes from then on.
    #[test]
    fn japan_s_follower_notices_all_round_and_a_coward_without_help_escapes() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        let (mut guard, mut shared) = human(0x10, "ROUNIN");
        shared.tables.edition = Edition::Jp;
        let (mut player, _) = rikimaru();
        (player.id, guard.id) = (0, 1);
        guard.pos = Vec3::ZERO;
        guard.rot.y = 0.0;
        guard.look_at = Some(Look::Human(0));
        player.pos = Vec3::new(0.0, 0.0, 1500.0);
        let mut humans = [player, guard];
        let mut t = Think {
            state: AiState::Idle,
            flags: humans[1].flags,
            contact: humans[1].contact,
            sense: Sense::None,
            front: (Some(0), 0),
            back: (Some(0), 0),
        };
        shared.frame = 32;
        let (h, others) = Others::split(&mut humans, 1);
        h.follow_jp(&mut t, &others, &area, &mut shared);
        assert_eq!(
            (t.state, t.sense, shared.ai.alarm),
            (AiState::Attack, Sense::Unseen, 0)
        );

        shared.aid.clear();
        shared.ai.dist = 18000;
        let seed = shared.rand.seed;
        let mut born = None;
        let input = h.call_aid(&mut t, &area, &mut shared, &mut born);
        assert_eq!(
            (input, t.sense, born.is_none()),
            (Buttons::empty(), Sense::Unseen, true)
        );
        assert_eq!(
            (h.mind.think.attack, shared.rand.seed),
            (Attack::Escape, seed)
        );
    }

    /// Japan's `escape` turns away only within 6000, runs only when not facing the target, and at a
    /// wall holds a step right over the hold it has; Japan's `chase_attack` from further than 4000
    /// rolls striking, not holding its buttons.
    #[test]
    fn japan_escapes_and_chases_its_own_way() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        for edition in [Edition::Eu, Edition::Jp] {
            let (mut guard, mut shared) = human(0x10, "ROUNIN");
            shared.tables.edition = edition;
            let jp = edition.japan();
            let mut t = Think {
                state: AiState::Attack,
                flags: guard.flags,
                contact: Contact::empty(),
                sense: Sense::None,
                front: (Some(0), 0),
                back: (Some(0), 0),
            };
            (shared.ai.dist, shared.ai.angle) = (8000, angle(300));
            let input = guard.escape(&mut t, &shared);
            assert_eq!(
                input,
                if jp {
                    Buttons::empty()
                } else {
                    Buttons::LEFT | Buttons::BACK
                },
                "{edition:?}"
            );
            (shared.ai.dist, shared.ai.angle) = (2000, angle(-2000));
            t.contact = Contact::WALL;
            guard.mind.hold = Some((Buttons::FORWARD, 30));
            let input = guard.escape(&mut t, &shared);
            let (want, hold) = if jp {
                (Buttons::FORWARD, (Buttons::RIGHT, 15))
            } else {
                (Buttons::RIGHT | Buttons::FORWARD, (Buttons::FORWARD, 30))
            };
            assert_eq!((input, guard.mind.hold), (want, Some(hold)), "{edition:?}");

            (shared.ai.dist, shared.ai.angle) = (5000, 0.0);
            shared.frame = 1000;
            guard.input.cur = Buttons::LEFT;
            let input = guard.chase_attack(&mut t, &Others::default(), &area, &mut shared);
            assert_eq!(input == Buttons::LEFT, !jp, "{edition:?}: {input:?}");
            assert_eq!(shared.ai.attack_next, 1000 + 10 * shared.ease() as u32);
        }
    }

    /// `think` spotting the player raises the alarm: for 600 ticks, at Japan until frame + 450
    /// (ease 1); past Japan's frame it is over, though the tick that ends it still hears the unseen
    /// as suspect.
    #[test]
    fn a_spot_raises_the_alarm_till_the_edition_s_end() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        let (mut guard, mut shared) = human(0x10, "ROUNIN");
        let (mut player, _) = rikimaru();
        // The guard keeps its body's box, of id 0.
        (player.id, guard.id) = (1, 0);
        shared.easy = false;
        // The open street of the player's start.
        let start = crate::stage::Stage::Akindo
            .info(shared.tables.edition)
            .start;
        guard.pos = start;
        guard.rot.y = 0.0;
        guard.flags.insert(HumanFlags::AI);
        guard.mind.think.idle = Idle::None;
        guard.look_at = Some(Look::Human(1));
        player.pos = start - Vec3::Z * 3000.0;
        let mut humans = [player, guard];
        let mut think = |humans: &mut [Human], frame| {
            shared.frame = frame;
            let (h, others) = Others::split(humans, 1);
            h.think(Command::default(), &others, &area, &mut shared);
            (h.state, shared.ai.alarm)
        };
        let jp = crate::data::tests::edition().japan();
        let alarm = if jp { 32 + 450 } else { 600 };
        assert_eq!(think(&mut humans, 32), (AiState::Attack, alarm));
        humans[1].state = AiState::Idle;
        humans[0].pos = start + Vec3::Z * 3000.0;
        let alarm = if jp { 0 } else { 600 };
        assert_eq!(think(&mut humans, 512), (AiState::Alert, alarm));
    }

    /// `short_attack` with a weapon: to a random point 2000 from the target; then a strike from
    /// 1500..4000 no oftener than `attack_next`; further than 5000 — to the target again, leaping.
    #[test]
    fn a_short_weapon_closes_in_and_strikes_now_and_then() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        let (mut guard, mut shared) = human(0x10, "ROUNIN");
        let (mut player, _) = rikimaru();
        (player.id, guard.id) = (0, 1);
        shared.easy = false;
        guard.pos = Vec3::ZERO;
        guard.rot.y = 0.0;
        guard.look_at = Some(Look::Human(0));
        guard.motion.frame = 0;
        player.pos = Vec3::new(0.0, 0.0, -3000.0);
        let mut humans = [player, guard];
        let mut think = |humans: &mut [Human], dist| {
            shared.frame = 100;
            (shared.ai.dist, shared.ai.angle) = (dist, 0.0);
            let (h, others) = Others::split(humans, 1);
            let t = Think {
                state: AiState::Attack,
                flags: HumanFlags::empty(),
                contact: Contact::empty(),
                sense: Sense::None,
                front: (Some(0), 0),
                back: (Some(0), 0),
            };
            let input = h.short_attack(&t, &others, &area, &mut shared);
            (input, h.mind.phase, shared.ai.attack_next)
        };
        let (input, phase, _) = think(&mut humans, 3000);
        assert!(!input.is_empty());
        assert_eq!(phase, 0);
        let goal = humans[1].mind.goal.unwrap().length();
        assert!((goal - 2000.0).abs() < 2.0, "{goal}");
        humans[1].mind.phase = 1;
        let strikes: Vec<_> = (0..40)
            .map(|_| think(&mut humans, 3000))
            .filter(|&(input, _, _)| input.contains(Buttons::ATTACK))
            .collect();
        assert_eq!(strikes.len(), 1);
        assert_eq!(strikes[0].2, 110);
        assert_eq!(
            think(&mut humans, 5001),
            (Buttons::FORWARD | Buttons::JUMP, 0, 110)
        );
        assert_eq!(humans[1].mind.goal, None);
    }

    /// A patrol of two points: forward at once, turning only after the first tick; passing a point
    /// goes on to the next, passing the last starts again with `Buttons::DIRS`.
    #[test]
    fn a_patrol_goes_round_its_points() {
        if crate::data::tests::no_data() {
            return;
        }
        let (mut h, _) = human(0x10, "ROUNIN");
        h.pos = Vec3::ZERO;
        h.rot.y = 0.0;
        h.ai_path(&[Vec2::new(-3000.0, 0.0), Vec2::new(0.0, 0.0)]);
        assert!(h.mind.path.is_some());
        assert_eq!(h.path_step(Edition::Eu), Buttons::FORWARD);
        // The point is a quarter turn to the right (`angle_to`: −x ahead of 0 is to the right):
        // turning only, at Japan walking on.
        let mut jp = h.clone();
        assert_eq!(h.path_step(Edition::Eu), Buttons::RIGHT);
        assert_eq!(jp.path_step(Edition::Jp), Buttons::FORWARD | Buttons::RIGHT);
        h.pos = Vec3::new(-1400.0, 0.0, 0.0);
        h.rot.y = std::f32::consts::FRAC_PI_2;
        assert_eq!(h.path_step(Edition::Eu), Buttons::FORWARD);
        assert_eq!(h.mind.path.as_ref().unwrap().idx, 0);
        h.pos = Vec3::new(-1600.0, 0.0, 0.0);
        assert_eq!(h.path_step(Edition::Eu), Buttons::FORWARD);
        assert_eq!(h.mind.path.as_ref().unwrap().idx, 1);
        h.pos = Vec3::new(-100.0, 0.0, 0.0);
        assert_eq!(h.path_step(Edition::Eu), Buttons::DIRS);
        assert_eq!(h.mind.path.as_ref().unwrap().idx, 0);
    }
}
