//! The characters: the player, enemies, NPCs.

pub mod ai;
pub mod item;
pub mod scene;
pub mod tables;

mod combat;
mod fx;
mod moves;

use item::ItemKind;

use std::collections::HashMap;
use std::io;
use std::sync::Arc;

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, PI, TAU};

use glam::{IVec3, Mat4, Vec2, Vec3, Vec3Swizzles};

use crate::angle;
use crate::area::{self, Area, Ground, Probe};
use crate::camera::{self, Camera};
use crate::collision::{Collision, Collisions, Kind, Owner};
use crate::edition::{Edition, Video};
use crate::effect::{At, Fade, Rope, Spray, Trail, Under, UnderKind};
use crate::event::RespawnKind;
use crate::model::{Model, local};
use crate::motion::{Anim, Cut, Motion, MotionEntry, Pose, Table};
use crate::rand::Rand;
use crate::sound::*;
use crate::stage::Stage;
use crate::tmd::Mesh;
use crate::vibration::{self, Vibration};
use crate::vol::{Vol, invalid};
use tables::{Combo, HumanAttack, SeqEvent, Spurt, Tables, WeaponHit};

bitflags::bitflags! {
    /// A character's commands: the player's pad buttons in the standard layout; the AI gives the
    /// same bits.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Buttons: u16 {
        const FORWARD = 0x1000;
        const BACK = 0x4000;
        const LEFT = 0x8000;
        const RIGHT = 0x2000;
        const ATTACK = 0x80;
        const JUMP = 0x40;
        const CROUCH = 0x20;
        const ITEM = 0x10;
        /// R1, which `pad1` turns into `CROUCH`.
        const R1 = 0x8;
        const LOOK = 0x4;
        /// R2: the previous item.
        const ITEM_PREV = 0x2;
        /// L2: the next item.
        const ITEM_NEXT = 0x1;
        const TURN = Self::LEFT.bits() | Self::RIGHT.bits();
        const DIRS = Self::FORWARD.bits() | Self::BACK.bits() | Self::TURN.bits();
    }
}

/// The player's commands from the pad: R1 crouches too (at Japan the pad reads it as ○); at Japan
/// all are ignored while SELECT is held.
pub fn pad1(pad: u16, edition: Edition) -> Buttons {
    if edition.japan() && (pad & crate::pad::PAD_SELECT != 0) {
        return Buttons::empty();
    }
    let buttons = Buttons::from_bits_retain(pad);
    if buttons.contains(Buttons::R1) {
        (buttons - Buttons::R1) | Buttons::CROUCH
    } else {
        buttons
    }
}

/// The tones of a character's program (`Human::voice`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum HumanSe {
    Draw,
    Sheathe,
    /// A strike, a throw.
    Swing,
    /// A throw let go, a strike blocked.
    Effort,
    /// The striker's.
    Hit,
    Kill,
    /// From here on — voices, silent in a scene.
    PainA,
    PainB,
    Scream,
    /// `ShoutA`/`B` — at random or by a strike's parity.
    ShoutA,
    ShoutB,
    Taunt,
    Suspect,
    Spot,
    Alarm,
    Fidget,
}

impl HumanSe {
    const ALL: [Self; 16] = [
        Self::Draw,
        Self::Sheathe,
        Self::Swing,
        Self::Effort,
        Self::Hit,
        Self::Kill,
        Self::PainA,
        Self::PainB,
        Self::Scream,
        Self::ShoutA,
        Self::ShoutB,
        Self::Taunt,
        Self::Suspect,
        Self::Spot,
        Self::Alarm,
        Self::Fidget,
    ];
}

impl TryFrom<i16> for HumanSe {
    type Error = i16;

    fn try_from(n: i16) -> Result<Self, i16> {
        usize::try_from(n)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .ok_or(n)
    }
}

pub(crate) const HUMAN_T_RIKIMARU: i16 = 0x00;
pub(crate) const HUMAN_T_AYAME: i16 = 0x01;
pub(crate) const HUMAN_T_RIKIMARU_NPC: i16 = 0x02;
pub(crate) const HUMAN_T_AYAME_NPC: i16 = 0x03;
const HUMAN_T_ROUJYU: i16 = 0x04;
pub(crate) const HUMAN_T_HIME: i16 = 0x05;
pub(crate) const HUMAN_T_TONO: i16 = 0x06;
const HUMAN_T_HANBE: i16 = 0x81;
const HUMAN_T_NINJA: i16 = 0x87;
const HUMAN_T_NINJA_B: i16 = 0x8a;
pub(crate) const HUMAN_T_HIKONE: i16 = 0x8d;
const HUMAN_T_S1: i16 = 0xa6;
pub(crate) const HUMAN_T_S2: i16 = 0xa7;
/// The ninken's type: Japan's takes the place of EU's arrow.
pub(crate) fn ninken(edition: Edition) -> i16 {
    if edition.japan() { 0xa8 } else { 0xa9 }
}
const HUMAN_T_GOO: i16 = 0x83;
const HUMAN_T_ON: i16 = 0x84;
/// Lives in the second area (`Stage::area2`).
pub(crate) const HUMAN_T_BALMA: i16 = 0x85;
const HUMAN_T_KUMA: i16 = 0x86;
const HUMAN_T_KUMA_B: i16 = 0x89;
const HUMAN_T_KERAI_KATANA: i16 = 0x07;
const HUMAN_T_KERAI_YUMI: i16 = 0x09;
const HUMAN_T_KATAOKA_KOZUKA: i16 = 0x8f;
pub(crate) const HUMAN_G_MASK: i16 = 0xf0;
pub(crate) const HUMAN_G_ALLY: i16 = 0x00;
const HUMAN_G_ROUNIN: i16 = 0x10;
pub(crate) const HUMAN_G_BOSS: i16 = 0x80;
pub(crate) const HUMAN_G_CIVILIAN: i16 = 0x90;
const HUMAN_G_ANIMAL: i16 = 0xa0;

/// An enemy nearer than `radius` + this is killed silently.
const HUMAN_KILL_REACH: f32 = 1000.0;
/// The player's strike turns to the nearest within this.
const HUMAN_TARGET_RANGE: f32 = 3000.0;
/// `MOTION_STRIKE_AIR` over a floor further below follows the player from where the camera is
/// (`camera::Mode::Track`).
const CAMERA_TRACK_HEIGHT: i32 = 3000;
/// Added to the fall speed each tick in the air, up to `FALL_MAX`.
fn gravity(video: Video) -> f32 {
    video.pick(24.0, 20.0)
}
const FALL_MAX: f32 = 400.0;
/// `Area::dy` set to put one in the air without a floor measured.
const IN_AIR: i32 = 1;
/// The head turns to what it looks at within `HEAD_CONE` of the body's facing, up to `HEAD_TURN`.
const HEAD_CONE: f32 = angle(0x708);
const HEAD_TURN: f32 = angle(900);
/// Pushed by a wall: the player walking into it nearer than this to head-on slides along it.
const WALL_SLIDE_CONE: f32 = angle(0x708);
/// `MOTION_SWIM` step forward and back.
const SWIM_STEP: i16 = 0x3c;

/// No enemy near.
pub const AI_KI_NONE: i32 = 0x7fff_ffff;

/// Bits 0–1 of the original's character flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiState {
    #[default]
    Idle,
    Alert,
    Attack,
    Lost,
}

impl AiState {
    /// Attacking or lost: the bit `Attack` sets.
    pub fn is_hostile(self) -> bool {
        matches!(self, Self::Attack | Self::Lost)
    }

    /// With the bit of `Attack`: alert turns lost.
    fn or_attack(self) -> Self {
        match self {
            Self::Idle | Self::Attack => Self::Attack,
            Self::Alert | Self::Lost => Self::Lost,
        }
    }
}

bitflags::bitflags! {
    /// The original's character flags that are neither the state, nor the patrol's (`mind.path`),
    /// nor `Contact`.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct HumanFlags: u16 {
        /// Thinks by itself, else by `think[0]` alone: the pad, or a scene.
        const AI = 0x4;
        const NOTICED = 0x10;
        const FIXED = 0x20;
        const ARMED = 0x40;
        /// It neither acts nor is drawn.
        const FROZEN = 0x80;
    }

    /// The flags `collide` finds anew each tick.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Contact: u16 {
        const AIR = 0x100;
        const NO_FLOOR = 0x200;
        const WALL = 0x400;
        const LANDED = 0x800;
        const STEP_UP = 0x1000;
        const STEP = 0x2000;
        const HIT = 0x4000;
        const BUMP = 0x8000;
    }
}

/// Walks its patrol.
const HUMAN_F_PATH: u16 = 0x8;

/// A floor this much below starts a fall.
const HUMAN_FALL_HEIGHT: i32 = 1000;

// Weapons: the id of the first model in `WeaponModels`, the next ids — sheath, hilt, the other
// hand.
const WEAPON_CLAW: i16 = 0x01;
const WEAPON_LIMBS: i16 = 0x02;
const WEAPON_BITE: i16 = 0x03;
const WEAPON_KODATI: i16 = 0x04;
const WEAPON_JYUTE: i16 = 0x05;
const WEAPON_EN: i16 = 0x07;
const WEAPON_ANDON: i16 = 0x09;
const WEAPON_JYURU: i16 = 0x0a;
const WEAPON_KOZUKA: i16 = 0x0c;
const WEAPON_IKARI: i16 = 0x10;
const WEAPON_BOU: i16 = 0x11;
const WEAPON_SABRE: i16 = 0x12;
const WEAPON_NINJA: i16 = 0x13;
const WEAPON_KEITOU: i16 = 0x14;
const WEAPON_KATANA: i16 = 0x16;
const WEAPON_HOUTOU: i16 = 0x19;
const WEAPON_KATANA_NINJA: i16 = 0x1c;
const WEAPON_KATANA_ANI: i16 = 0x1f;
const WEAPON_CROW: i16 = 0x20;
const WEAPON_YARI: i16 = 0x22;
const WEAPON_SEVEN: i16 = 0x29;
const WEAPON_KATANAL: i16 = 0x2a;
const WEAPON_TUKAANI: i16 = 0x2d;
const WEAPON_TEPPO: i16 = 0x30;
const WEAPON_GUN: i16 = 0x31;
const WEAPON_YUMI: i16 = 0x32;
const WEAPON_KATAYUMI: i16 = 0x35;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SceneLock {
    Free,
    /// A silent kill or a CAD scene.
    Scene,
    /// The player's death.
    Death,
}

/// The index of the original's action table, the high byte of a motion id.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Stand,
    Pose,
    Walk,
    Swim,
    Hook,
    Armed,
    ArmedWalk,
    Strike,
    Fall,
    Jump,
    Ledge,
    Crouch,
    Corner,
    /// Does nothing: the motion alone plays.
    None,
    Aim,
    Item,
    Hit,
    Death,
}

impl Action {
    const ALL: [Self; 18] = [
        Self::Stand,
        Self::Pose,
        Self::Walk,
        Self::Swim,
        Self::Hook,
        Self::Armed,
        Self::ArmedWalk,
        Self::Strike,
        Self::Fall,
        Self::Jump,
        Self::Ledge,
        Self::Crouch,
        Self::Corner,
        Self::None,
        Self::Aim,
        Self::Item,
        Self::Hit,
        Self::Death,
    ];

    /// The action of `motion`; `None` — its high byte is past the action table.
    pub(crate) fn of(motion: i16) -> Option<Self> {
        Self::try_from(motion >> 8).ok()
    }
}

impl TryFrom<i16> for Action {
    type Error = i16;

    fn try_from(n: i16) -> Result<Self, i16> {
        usize::try_from(n)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .ok_or(n)
    }
}

const MOTION_STAND: i16 = 0x000;
const MOTION_STAND_TURN_R: i16 = 0x001;
const MOTION_STAND_TURN_L: i16 = 0x002;
const MOTION_SLEEP: i16 = 0x100;
const MOTION_POSE_R: i16 = 0x101;
const MOTION_POSE_B: i16 = 0x102;
const MOTION_FIDGET_A: i16 = 0x104;
const MOTION_FIDGET_B: i16 = 0x105;
const MOTION_ALERT: i16 = 0x106;
const MOTION_WALK: i16 = 0x200;
const MOTION_WALK_BACK: i16 = 0x201;
const MOTION_ROLL_F: i16 = 0x202;
const MOTION_ROLL_B: i16 = 0x203;
const MOTION_ROLL_R: i16 = 0x204;
const MOTION_ROLL_L: i16 = 0x205;
const MOTION_SWIM_IDLE: i16 = 0x300;
const MOTION_SWIM_OUT: i16 = 0x301;
const MOTION_SWIM: i16 = 0x302;
const MOTION_BLOCK: i16 = 0x500;
pub(crate) const MOTION_ARMED: i16 = 0x501;
const MOTION_ARMED_POSE: i16 = 0x502;
const MOTION_SHEATHE_PRE: i16 = 0x503;
const MOTION_ARMED_TURN_R: i16 = 0x504;
const MOTION_ARMED_TURN_L: i16 = 0x505;
pub(crate) const MOTION_ARMED_WALK: i16 = 0x600;
const MOTION_ARMED_BACK: i16 = 0x602;
const MOTION_ARMED_ROLL_B: i16 = 0x604;
const MOTION_ARMED_ROLL_R: i16 = 0x605;
const MOTION_ARMED_ROLL_L: i16 = 0x606;
const MOTION_ARMED_ROLL_F: i16 = 0x607;
/// Port: the side jumps' animations looped as a strafe (`Human::strafe`); not in the game's tables.
const MOTION_ARMED_STRAFE_R: i16 = 0x6f5;
const MOTION_ARMED_STRAFE_L: i16 = 0x6f6;
const MOTION_STRIKE: i16 = 0x700;
const MOTION_STRIKE_2: i16 = 0x701;
const MOTION_STRIKE_2R: i16 = 0x702;
const MOTION_STRIKE_2L: i16 = 0x703;
const MOTION_STRIKE_3: i16 = 0x704;
const MOTION_STRIKE_4: i16 = 0x705;
const MOTION_STRIKE_R: i16 = 0x706;
const MOTION_STRIKE_R2: i16 = 0x707;
const MOTION_STRIKE_R2L: i16 = 0x708;
const MOTION_STRIKE_L: i16 = 0x709;
const MOTION_STRIKE_L2: i16 = 0x70a;
const MOTION_STRIKE_L2R: i16 = 0x70b;
const MOTION_STRIKE_CROUCH: i16 = 0x70c;
const MOTION_STRIKE_ROLL: i16 = 0x70d;
const MOTION_STRIKE_AIR: i16 = 0x70f;
const MOTION_STRIKE_AIR_LAND: i16 = 0x710;
const MOTION_STRIKE_B: i16 = 0x711;
const MOTION_STRIKE_COMBO: i16 = 0x712;
const MOTION_TAUNT: i16 = 0x713;
const MOTION_KILL_BEHIND: i16 = 0x714;
const MOTION_KILL_FRONT: i16 = 0x715;
const MOTION_KILL_SIDE: i16 = 0x716;
const MOTION_AYAME_KILL_SIDE: i16 = 0x719;
pub(crate) const MOTION_STEP_UP: i16 = 0x801;
const MOTION_FALL: i16 = 0x803;
const MOTION_LAND: i16 = 0x804;
const MOTION_LAND_HARD: i16 = 0x805;
const MOTION_LAND_FLIP: i16 = 0x806;
const MOTION_WEAPON_DRAW: i16 = 0x80e;
const MOTION_WEAPON_SHEATHE: i16 = 0x80f;
const MOTION_TRAPPED: i16 = 0x810;
const MOTION_JUMP: i16 = 0x900;
const MOTION_WALL_KICK: i16 = 0x901;
const MOTION_JUMP_F: i16 = 0x902;
const MOTION_JUMP_B: i16 = 0x903;
const MOTION_JUMP_R: i16 = 0x904;
const MOTION_JUMP_L: i16 = 0x905;
const MOTION_JUMP_ROLL: i16 = 0x906;
const MOTION_JUMP_FLIP: i16 = 0x907;
const MOTION_LEDGE_HANG: i16 = 0xa00;
const MOTION_LEDGE_GRAB: i16 = 0xa01;
const MOTION_LEDGE_R: i16 = 0xa02;
const MOTION_LEDGE_L: i16 = 0xa03;
const MOTION_LEDGE_CLIMB: i16 = 0xa04;
const MOTION_HOOK_THROW: i16 = 0x400;
const MOTION_HOOK_FLY: i16 = 0x401;
const MOTION_HOOK_PULL: i16 = 0x402;
const MOTION_CROUCH: i16 = 0xb00;
const MOTION_CROUCH_F: i16 = 0xb01;
const MOTION_CROUCH_B: i16 = 0xb02;
const MOTION_CROUCH_R: i16 = 0xb03;
const MOTION_CROUCH_L: i16 = 0xb04;
const MOTION_CROUCH_ROLL_F: i16 = 0xb05;
const MOTION_CROUCH_ROLL_B: i16 = 0xb06;
const MOTION_CROUCH_ROLL_R: i16 = 0xb07;
const MOTION_CROUCH_ROLL_L: i16 = 0xb08;
const MOTION_CROUCH_TURN: i16 = 0xb09;
const MOTION_CORNER: i16 = 0xc00;
const MOTION_CORNER_L: i16 = 0xc01;
const MOTION_CORNER_R: i16 = 0xc02;
const MOTION_CORNER_THROW_A: i16 = 0xc03;
const MOTION_CORNER_THROW_B: i16 = 0xc04;
pub(super) const MOTION_AIM: i16 = 0xe00;
const MOTION_AIM_SHOT: i16 = 0xe01;
pub(super) const MOTION_ITEM_THROW: i16 = 0xf00;
const MOTION_ITEM_DRINK: i16 = 0xf01;
pub(super) const MOTION_ITEM_TOSS: i16 = 0xf02;
const MOTION_ITEM_LOB: i16 = 0xf03;
const MOTION_ITEM_USE: i16 = 0xf04;
const MOTION_ITEM_HOLD: i16 = 0xf05;
const MOTION_HIT_F1: i16 = 0x1000;
const MOTION_HIT_F2: i16 = 0x1001;
const MOTION_HIT_F3: i16 = 0x1002;
const MOTION_HIT_B1: i16 = 0x1003;
const MOTION_HIT_B3: i16 = 0x1004;
pub(crate) const MOTION_KNOCKBACK_F: i16 = 0x1005;
const MOTION_KNOCKBACK_B: i16 = 0x1006;
const MOTION_KNOCKDOWN_F: i16 = 0x1007;
const MOTION_KNOCKDOWN_B: i16 = 0x1008;
pub(crate) const MOTION_DOWN: i16 = 0x1009;
const MOTION_HIT_MAKIBISI: i16 = 0x100a;
const MOTION_STUN: i16 = 0x100b;
pub(crate) const MOTION_GET_UP: i16 = 0x100c;
pub(crate) const MOTION_DEATH: i16 = 0x1100;
const MOTION_DEATH_B: i16 = 0x1101;
const MOTION_DROWN: i16 = 0x1108;
const MOTION_KILLED_BEHIND: i16 = 0x1109;
const MOTION_KILLED_FRONT: i16 = 0x110a;
const MOTION_KILLED_SIDE: i16 = 0x110b;
const MOTION_AYAME_KILLED_BEHIND: i16 = 0x110c;
const MOTION_AYAME_KILLED_SIDE: i16 = 0x110e;

/// Parts 0..14 and the root offset.
const MOTION_MASK_ALL: i16 = 0x7fff;
/// All but part 0 and the root offset.
const MOTION_MASK_NO_ROOT: i16 = !1;

/// The command of a combo (`PadHist::combo`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadCmd {
    RollF,
    RollB,
    RollL,
    RollR,
    CrouchRollF,
    CrouchRollB,
    CrouchRollL,
    CrouchRollR,
    StrikeRoll,
    StrikeCombo,
    JumpFlip,
    /// An id no action knows (a changed EXE): it still takes the place of the tick's other input.
    Other(i16),
}

impl PadCmd {
    /// The command of a combo id; `None` — no command.
    pub fn from_id(id: i16) -> Option<Self> {
        Some(match id {
            0x0 => return None,
            0x1 => Self::RollF,
            0x2 => Self::RollB,
            0x3 => Self::RollL,
            0x4 => Self::RollR,
            0x11 => Self::CrouchRollF,
            0x12 => Self::CrouchRollB,
            0x13 => Self::CrouchRollL,
            0x14 => Self::CrouchRollR,
            0x21 => Self::StrikeRoll,
            0x22 => Self::StrikeCombo,
            0x31 => Self::JumpFlip,
            id => Self::Other(id),
        })
    }

    /// The crouched roll's animation.
    fn crouch_roll(self) -> Option<i16> {
        match self {
            Self::CrouchRollF => Some(MOTION_CROUCH_ROLL_F),
            Self::CrouchRollB => Some(MOTION_CROUCH_ROLL_B),
            Self::CrouchRollL => Some(MOTION_CROUCH_ROLL_L),
            Self::CrouchRollR => Some(MOTION_CROUCH_ROLL_R),
            _ => None,
        }
    }
}

/// A press starts the history anew after this many ticks without one.
const HIST_WINDOW: i16 = 6;

/// A character's buttons of the last ticks, for combos.
#[derive(Clone, Debug, Default)]
pub struct PadHist {
    pub cur: Buttons,
    pub prev: Buttons,
    /// Pressed this tick.
    pub trig: Buttons,
    /// Ticks since the last new press, up to `HIST_WINDOW`.
    pub idle: i16,
    /// The last presses, `[0]` — the newest.
    pub hist: [Buttons; 4],
}

impl PadHist {
    /// This tick's buttons; a change to non-zero buttons is a new press.
    pub fn update(&mut self, buttons: Buttons) {
        if self.idle < HIST_WINDOW {
            self.idle += 1;
        }
        self.prev = self.cur;
        self.cur = buttons;
        self.trig = buttons & !self.prev;
        if (self.prev != self.cur) && (!self.cur.is_empty()) {
            if self.idle >= HIST_WINDOW {
                self.hist[0] = Buttons::empty();
            }
            self.hist.rotate_right(1);
            self.hist[0] = self.cur;
            self.idle = 0;
        }
    }

    /// The command of the first combo the history ends with (then shifted past it).
    pub fn combo(&mut self, combos: &[Combo]) -> Option<PadCmd> {
        let combo = combos.iter().find(|c| self.hist.starts_with(&c.keys))?;
        self.hist.rotate_right(1);
        self.hist[0] = Buttons::empty();
        combo.id
    }

    /// The AI keys in the combo `id`: its presses but the first go into the history, the first is
    /// returned as this tick's (the next `update` adds it, `combo` finds `id`); 0 — no such combo.
    pub fn combo_set(&mut self, combos: &[Combo], id: PadCmd) -> Buttons {
        let Some(combo) = combos.iter().find(|c| c.id == Some(id)) else {
            return Buttons::empty();
        };
        for (h, &k) in self.hist.iter_mut().zip(&combo.keys[1..]) {
            *h = k;
        }
        self.idle = 1;
        combo.keys[0]
    }
}

/// What is shared by all characters: the game's tables, `rand`, the state of floor queries, the
/// collision boxes and the camera.
pub struct Shared {
    /// The game's tables; `WeaponModels` has taken `weapons`.
    pub tables: Tables,
    /// The motions of the types without their own.
    pub default: Table,
    pub rand: Rand,
    pub probe: Probe,
    pub collisions: Collisions,
    /// What the characters and items set off.
    pub effects: crate::effect::Effects,
    /// World-to-view of the camera.
    pub view: Mat4,
    /// The screen scale of the window (`crate::widen`).
    pub widen: Vec2,
    pub ai: ai::Ai,
    /// The easy level: a strike's recoil forgets the buttons held.
    pub easy: bool,
    /// The player is hurt 7/10 (`Game::dress`).
    pub costume: bool,
    /// Ticks since the stage started.
    pub frame: u32,
    /// The `id` of the last one a weapon killed, until its death blow shows.
    pub last_killed: Option<usize>,
    pub stage: Stage,
    pub tally: crate::event::Tally,
    /// But `Free`, the player's buttons do nothing.
    pub scene_lock: SceneLock,
    /// Follows the player; its mode is also set by the characters' actions.
    pub camera: Camera,
    /// The player's falls, blows and strikes shake pad 1.
    pub vibration: Vibration,
    /// The stage's sound bank and what plays.
    pub sound: crate::sound::Sound,
    /// The characters of the stage (`Human::id` of the next one born).
    pub human_num: usize,
    /// Who comes to help on this stage (`Human::born`), each made by `Human::create`, without a
    /// box.
    pub aid: Vec<Human>,
    /// The ninken as the item shapes make it, without a box: born the first time `ItemKind::Ninken`
    /// is used (`item::ally`).
    pub ally: Option<Human>,
    pub items: item::Items,
    pub hud: crate::hud::Hud,
    pub item_cursor: usize,
    /// The item under the cursor, if counted (`item::select`); △ uses it, whoever presses.
    pub player_item: Option<ItemKind>,
    /// `player_item` when △ was last pressed against a wall; `MOTION_CORNER_THROW_*` throws it.
    pub corner_throw: Option<ItemKind>,
    /// At Japan none until `ItemKind::Hensin` is on: Japan's disguise is another character's model
    /// (`item::disguise`).
    pub shapes: Option<Shapes>,
    /// The stage's respawn rows (`Game::new`).
    pub respawn: Vec<crate::event::Respawn>,
    /// The ones the scene playing holds (`crate::cad`), kept after it.
    pub locks: [Option<scene::Lock>; scene::LOCKS],
    /// A scene plays; the held take no motions of their own, and no one is hurt.
    pub locked: bool,
}

/// The camera owner's model, and the same with the parts of the mission's character: what
/// `ItemKind::Hensin` puts on and takes off (`Human::wear`).
pub struct Shapes {
    pub owner: Arc<Model>,
    pub disguise: Arc<Model>,
}

impl Shapes {
    /// Each part's mesh and offset of `disguise` onto the hierarchy of `owner`.
    pub fn new(owner: Arc<Model>, disguise: Model) -> io::Result<Self> {
        let mut shapes = Self {
            owner: owner.clone(),
            disguise: Arc::new(disguise),
        };
        shapes.refit(owner)?;
        Ok(shapes)
    }

    /// The disguise's parts onto the hierarchy of `owner`, the new owner: before anyone wears it.
    pub fn refit(&mut self, owner: Arc<Model>) -> io::Result<()> {
        let disguise = Arc::get_mut(&mut self.disguise).expect("no one wears the disguise yet");
        if disguise.parts.len() != owner.parts.len() {
            return Err(invalid(format!(
                "the disguise has {} parts, its wearer {}",
                disguise.parts.len(),
                owner.parts.len(),
            )));
        }
        for (d, o) in disguise.parts.iter_mut().zip(&owner.parts) {
            (d.parent, d.parent_id) = (o.parent, o.parent_id);
        }
        self.owner = owner;
        Ok(())
    }
}

impl Shared {
    /// On the easy level 3, at Japan 5; else 1.
    fn ease(&self) -> i32 {
        match (self.easy, self.tables.edition.japan()) {
            (false, _) => 1,
            (true, false) => 3,
            (true, true) => 5,
        }
    }

    /// `rand() % n == 0` is a chance of 1 in `n` (a block, an AI's short, middle or long strike).
    fn ease_roll(&self) -> i32 {
        self.ease() + i32::from(!self.tables.edition.japan())
    }

    /// The effects' tick with their sounds; `humans` — whose model or part an effect may be in.
    pub(crate) fn effects_update(&mut self, area: &Area, humans: &[Human]) {
        let view = self.view;
        let in_view = |at| {
            let of = |id| {
                (humans.iter().find(|h| h.id == id)).expect("an effect's character is on the stage")
            };
            match at {
                At::World => view,
                At::Model { human } => view * local(of(human).pos, of(human).rot),
                At::Part { human, part } => view * of(human).world()[part],
            }
        };
        let sounds = self.effects.update(
            area,
            &mut self.probe,
            &in_view,
            self.camera.target,
            self.frame,
            &mut self.rand,
        );
        for (id, at) in sounds {
            self.sound.se_3d(id, at.map(IVec3::as_vec3), &self.camera);
        }
    }

    pub fn new(
        tables: Tables,
        stage: Stage,
        sets: &[&[Arc<Anim>]],
        camera: Camera,
        shapes: Option<Shapes>,
    ) -> Self {
        Self {
            default: Table::new(&tables.default_motions, sets),
            rand: Rand::default(),
            probe: Probe::default(),
            collisions: Collisions::default(),
            effects: crate::effect::Effects {
                jp: camera.jp,
                ..Default::default()
            },
            // `Game::tick` sets it from the camera before the characters act.
            view: Mat4::IDENTITY,
            widen: Vec2::ONE,
            ai: ai::Ai::default(),
            // `Game::new` sets it from the save's difficulty; the tests play easy.
            easy: true,
            costume: false,
            frame: 0,
            last_killed: None,
            stage,
            tally: crate::event::Tally::default(),
            scene_lock: SceneLock::Free,
            camera,
            vibration: Vibration::default(),
            sound: crate::sound::Sound::default(),
            human_num: 0,
            aid: Vec::new(),
            ally: None,
            items: item::Items::default(),
            hud: crate::hud::Hud {
                jp: tables.edition.japan(),
                ..Default::default()
            },
            item_cursor: 0,
            player_item: None,
            corner_throw: None,
            shapes,
            tables,
            respawn: Vec::new(),
            locks: [None; scene::LOCKS],
            locked: false,
        }
    }
}

/// The weapon models read so far: each is read once.
pub struct WeaponModels {
    names: Vec<(i16, String)>,
    meshes: HashMap<i16, Arc<Mesh>>,
}

impl WeaponModels {
    pub fn new(tables: &mut Tables) -> Self {
        Self {
            names: std::mem::take(&mut tables.weapons),
            meshes: HashMap::new(),
        }
    }

    /// The model of weapon id `id`; `None` — the table has none (only hit boxes).
    pub fn get(&mut self, vol: &mut Vol, id: i16) -> io::Result<Option<Arc<Mesh>>> {
        let Some((_, name)) = self.names.iter().find(|(i, _)| *i == id) else {
            return Ok(None);
        };
        if let Some(mesh) = self.meshes.get(&id) {
            return Ok(Some(mesh.clone()));
        }
        let path = format!(r"HUMAN\WEAPON\{name}.TMD");
        let mesh = Arc::new(vol.parse(&path, Mesh::parse)?);
        self.meshes.insert(id, mesh.clone());
        Ok(Some(mesh))
    }
}

/// A weapon's model on a part of its character.
#[derive(Clone)]
pub struct Weapon {
    pub mesh: Arc<Mesh>,
    /// Index into `Model::parts`.
    pub part: usize,
    /// From the part, in data units.
    pub offset: Vec3,
}

/// A part that strikes: its box (a row of `Shared::weapon_hits`) and its trail, drawn while it is
/// seen.
#[derive(Clone)]
pub struct Hand {
    pub part: usize,
    pub hit: Option<usize>,
    trail: Option<Trail>,
}

impl Hand {
    /// The two of a character with weapon id `weapon`.
    fn of(weapon: i16) -> [Hand; 2] {
        let parts = match weapon {
            WEAPON_BITE => [2, 1],
            WEAPON_LIMBS => [8, 11],
            _ => [13, 14],
        };
        parts.map(|part| Hand {
            part,
            hit: None,
            trail: None,
        })
    }
}

/// One that joins the characters in the tick of another (`Human::update`).
pub enum Aid {
    /// Called to help by one who found a body: the next of them, acting in the same pass.
    Next(Human),
    /// Called in its place: it acts from the next tick on.
    Heir(Human),
}

impl Aid {
    /// Into `humans` after `humans[i]` called it: the heir takes its place and `id` (the boxes of
    /// the heir's own `id`, `Shared::human_num` when born, too).
    pub fn join(self, humans: &mut Vec<Human>, i: usize, collisions: &mut Collisions) {
        match self {
            Self::Next(h) => humans.push(h),
            Self::Heir(mut h) => {
                let (from, to) = (h.id, humans[i].id);
                collisions.rename(from, to);
                h.id = to;
                humans[i] = h;
            }
        }
    }
}

/// Further from the player a character is frozen and goes home.
const CULL_RANGE: i32 = 17000;
/// Past `CULL_LIMIT` one further is frozen; a frozen one nearer never thaws.
const CULL_NEAR: i32 = 13000;
/// The original's 3..6 by what is left of the GPU's packet buffer, almost always 6.
const CULL_LIMIT: usize = 6;

/// Every 30 ticks after the characters act: the ones near the player (camera's owner) act — at most
/// `CULL_LIMIT` of them unless seen nearer than `CULL_NEAR`, in the training all in range (thawing
/// at once but at USA); the others freeze, going home if it is out of range.
pub fn cull(humans: &mut [Human], area: &Area, shared: &mut Shared) {
    if shared.tables.edition.japan() {
        return cull_jp(humans, area, shared);
    }
    if !shared.frame.is_multiple_of(30) {
        return;
    }
    let eye = humans.iter().find(|h| h.player).expect("the player").pos;
    // A coarse distance: it wakes ones a few hundred past the range.
    let distance = |pos: Vec3| area::vec_length((pos - eye).as_ivec3());
    let drawn = humans.iter().filter(|h| h.seen).count();
    let mut active = 0;
    // Not USA's: the dead are kept on and woken.
    let dead_on = shared.tables.edition != Edition::Us;
    let training = shared.stage == Stage::Tanren;
    for h in humans.iter_mut().filter(|h| !h.player) {
        let d = distance(h.pos);
        let frozen = h.frozen();
        let on = if d > CULL_RANGE {
            false
        } else if (h.kind & HUMAN_G_MASK == HUMAN_G_BOSS)
            || (h.kind == ninken(shared.tables.edition))
            || (dead_on && (h.hp < 0))
            || training
        {
            true
        } else if drawn < CULL_LIMIT {
            (active < CULL_LIMIT) || (d < CULL_NEAR)
        } else if d >= CULL_NEAR {
            false
        } else {
            (!frozen && (active < CULL_LIMIT)) || h.seen
        };
        if on {
            if !frozen {
                active += 1;
            } else if (dead_on && (training || (h.hp < 0)))
                || ((active < CULL_LIMIT) && (d > CULL_NEAR))
            {
                h.flags.remove(HumanFlags::FROZEN);
                active += 1;
                h.set_body_active(true, &mut shared.collisions);
            }
        } else if !frozen && (h.kind != HUMAN_T_ON) {
            // As the original: only the ninja of `Stage::Castle` and `Stage::Yamijou` — the only
            // stages with its rows.
            let respawn = (shared.respawn.iter()).rfind(|r| r.kind == RespawnKind::Type(h.kind));
            if (h.kind == HUMAN_T_GOO) || ((h.kind == HUMAN_T_NINJA) && respawn.is_some()) {
                if let Some(r) = respawn {
                    h.pos = r.pos;
                }
                if (h.kind == HUMAN_T_GOO) && (h.hp == 0) {
                    h.hp = 1;
                }
            } else if (h.action != Action::Death) && (!h.flags.contains(HumanFlags::FIXED)) {
                let home = Vec3::new(h.mind.home.x, h.pos.y - 1500.0, h.mind.home.y);
                if distance(home) > CULL_RANGE {
                    let home = home.as_ivec3();
                    if let Some(y) =
                        area.floor(&mut shared.probe, home.x, home.y, home.z, area::HIGH)
                    {
                        h.pos = Vec3::new(home.x as f32, y as f32, home.z as f32);
                    }
                }
            }
            h.freeze(&mut shared.collisions);
        }
    }
}

/// Japan's, every 32 ticks: the ones further than `CULL_RANGE_JP` from the point 5000 ahead of the
/// player freeze (no boss) and go home if it is out of range too, the ninja and goo to their
/// respawn row; the near ones act — the first 6 of them, at Japan Rev 1 all.
fn cull_jp(humans: &mut [Human], area: &Area, shared: &mut Shared) {
    const CULL_RANGE_JP: i32 = 15000;
    if !shared.frame.is_multiple_of(32) {
        return;
    }
    let player = humans.iter().find(|h| h.player).expect("the player");
    let eye = player.pos + local(Vec3::ZERO, player.rot).transform_vector3(Vec3::Z * -5000.0);
    let distance = |pos: Vec3| area::vec_length((pos - eye).as_ivec3());
    let mut woke = 0;
    for h in humans.iter_mut().filter(|h| !h.player) {
        if distance(h.pos) > CULL_RANGE_JP {
            if !h.frozen() && (h.action != Action::Death) && (!h.flags.contains(HumanFlags::FIXED))
            {
                let home = Vec3::new(h.mind.home.x, h.pos.y - 1500.0, h.mind.home.y);
                if distance(home) > CULL_RANGE_JP {
                    let home = home.as_ivec3();
                    if let Some(y) =
                        area.floor(&mut shared.probe, home.x, home.y, home.z, area::HIGH)
                    {
                        h.pos = Vec3::new(home.x as f32, y as f32, home.z as f32);
                    }
                }
            }
            // As the original: the ninja of `Stage::Castle` and `Stage::Yamijou`, the goo of
            // `Stage::Cave` — their rows.
            if matches!(h.kind, HUMAN_T_NINJA | HUMAN_T_GOO)
                && let Some(r) =
                    (shared.respawn.iter()).rfind(|r| r.kind == RespawnKind::Type(h.kind))
            {
                h.pos = r.pos;
            }
            if (h.kind & HUMAN_G_MASK) != HUMAN_G_BOSS {
                h.flags.insert(HumanFlags::FROZEN);
            }
            h.set_body_active(false, &mut shared.collisions);
        } else if (shared.tables.edition == Edition::Jp1) || (woke < 6) {
            h.flags.remove(HumanFlags::FROZEN);
            h.set_body_active(true, &mut shared.collisions);
            woke += 1;
        }
    }
}

/// The other characters while one of them acts, by their `Human::id`.
#[derive(Default)]
pub struct Others<'a> {
    before: &'a mut [Human],
    after: &'a mut [Human],
}

impl<'a> Others<'a> {
    /// `humans[i]` and the others around it.
    pub fn split(humans: &'a mut [Human], i: usize) -> (&'a mut Human, Self) {
        let (before, rest) = humans.split_at_mut(i);
        let (one, after) = rest.split_first_mut().expect("a character at the index");
        (one, Self { before, after })
    }

    fn iter(&self) -> impl Iterator<Item = &Human> + Clone {
        self.before.iter().chain(self.after.iter())
    }

    fn get(&self, id: usize) -> Option<&Human> {
        self.iter().find(|h| h.id == id)
    }

    fn get_mut(&mut self, id: usize) -> Option<&mut Human> {
        self.before
            .iter_mut()
            .chain(self.after.iter_mut())
            .find(|h| h.id == id)
    }
}

/// The animation an action asks for this tick: the motion and whether to step by it.
type Request = Option<(i16, bool)>;

/// Whose model one turns to — a character's or an item's (a bait, a decoy).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Human(usize),
    /// Its slot.
    Item(usize),
}

#[derive(Clone)]
pub struct Human {
    /// The edition's `Tables::video`: `walk` scales PAL's steps.
    video: Video,
    /// `HUMAN_T_*`.
    pub kind: i16,
    /// The high byte of the motion that started it.
    pub action: Action,
    pub state: AiState,
    pub flags: HumanFlags,
    pub contact: Contact,
    /// Turn per tick, radians.
    pub turn: f32,
    pub hp: i16,
    pub max_hp: i16,
    pub radius: i16,
    pub height: i16,
    /// The index among the stage's characters.
    pub id: usize,
    /// Some rules differ for the player.
    pub player: bool,
    pub look_at: Option<Look>,
    /// The attack table's row of the strike playing; `None` — the table's end.
    pub attack: Option<usize>,
    pub input: PadHist,
    /// The floor around `pos` as of the last `collide`.
    pub area: Ground,
    pub pos: Vec3,
    /// `pos` before the last move by `vel`.
    pub prev: Vec3,
    /// Added to `pos` every tick.
    pub vel: Vec3,
    /// Radians, turned by Y, then X, then Z.
    pub rot: Vec3,
    /// Shared by the characters of one model name.
    pub model: Arc<Model>,
    /// `WEAPON_*`.
    pub weapon: i16,
    /// In the hands, or a sheath and a hilt; `weapon_hold` swaps them with `stowed`.
    pub drawn: [Option<Weapon>; 2],
    pub stowed: [Option<Weapon>; 2],
    pub hands: [Hand; 2],
    pub motion: Motion,
    /// The `STRIKE` box that set `Contact::HIT`.
    pub hit_by: Option<usize>,
    /// Drawn after the last `update`: the player, or on the screen (`on_screen`).
    pub seen: bool,
    /// A throw drew `stowed[0]` in the hand in the last `update`.
    throw_drawn: bool,
    /// Part 0 and parts 7..=12 are not drawn — under the water's surface.
    parts_hidden: bool,
    /// Drowned: nothing is drawn and it is never on the screen.
    drowned: bool,
    /// The velocity of `motion.pose.cut` while it falls; `None` — lying, or nothing cut.
    falling: Option<Vec3>,
    motions: Table,
    /// Every other `MOTION_STEP_UP` starts from frame 10.
    step_up_alt: bool,
    /// Port: `Command::side` of the last tick, to end a strafe while running.
    side: Buttons,
    /// Port: the model's turn off `rot.y` only as drawn, towards the way of a run with a strafe;
    /// and one tick earlier.
    lean: f32,
    pub mind: ai::Mind,
    /// By `ItemKind`: how many it has (`item::INFINITE` — never runs out).
    pub items: [u8; item::KINDS],
    /// Aiming (or looking) with an item.
    pub aiming: bool,
    /// The item acting on it (`ItemKind::Goshinfuda`, `Manebue`).
    pub item_active: Option<ItemKind>,
    /// The program of its voice << 4: the player's (`SE_PLAYER`), else 6 + its type's place among
    /// the stage's others.
    voice: i16,
    /// The centre of the body's box on part 0, by the height of the model it was born with.
    body_ofs: Vec3,
    /// One tick earlier, for drawing between ticks.
    last: Snapshot,
}

/// Port: what a `Human` is drawn from.
#[derive(Clone, Debug)]
struct Snapshot {
    pos: Vec3,
    rot: Vec3,
    lean: f32,
    pose: Pose,
}

/// `motions` and the port's strafes on the side jumps' animations.
fn with_strafes(motions: &[MotionEntry]) -> Vec<MotionEntry> {
    let jumps = [
        (MOTION_ARMED_ROLL_R, MOTION_ARMED_STRAFE_R),
        (MOTION_ARMED_ROLL_L, MOTION_ARMED_STRAFE_L),
    ];
    let strafes = jumps.into_iter().filter_map(|(jump, id)| {
        let e = motions.iter().find(|e| e.id == jump)?;
        Some(MotionEntry { id, no: e.no })
    });
    motions.iter().copied().chain(strafes).collect()
}

/// What an action is called with.
struct Tick {
    input: Buttons,
    command: Option<PadCmd>,
    request: Request,
    /// `Command::side` not also held as arrows.
    side: Buttons,
    /// `Command::turn`.
    turn: f32,
    /// `ItemKind::Happou` fired from there: the stars aim at the others (`item::stars`), thrown
    /// once the action is done.
    stars: Option<IVec3>,
}

impl Tick {
    fn request(&mut self, motion: i16, step: bool) {
        self.request = Some((motion, step));
    }

    /// ←/→ that turn: held as arrows, not only `side`.
    fn arrows(&self) -> Buttons {
        self.input & Buttons::TURN & !self.side
    }

    fn turning(&self) -> bool {
        (!self.arrows().is_empty()) || (self.turn != 0.0)
    }

    /// The way it turns: by the arrows (right first), else by the sign of `turn`; `None` — not
    /// turning.
    fn turns_right(&self) -> Option<bool> {
        let arrows = self.arrows();
        if !arrows.is_empty() {
            Some(arrows.contains(Buttons::RIGHT))
        } else if self.turn != 0.0 {
            Some(self.turn > 0.0)
        } else {
            None
        }
    }

    /// `own` — the original's turn by the arrows; `turn` goes on top of it, alone when no arrow is
    /// held.
    fn turn_with(&self, own: f32) -> f32 {
        if (self.turn != 0.0) && (self.arrows().is_empty()) {
            self.turn
        } else {
            own + self.turn
        }
    }

    /// `turn_with` of the original's `speed` to the side the arrows hold: right, else left.
    fn turn_by(&self, speed: f32) -> f32 {
        self.turn_with(if self.arrows().contains(Buttons::RIGHT) {
            speed
        } else {
            -speed
        })
    }
}

/// A character's commands for one tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Command {
    pub buttons: Buttons,
    /// `Buttons::LEFT | Buttons::RIGHT` that move only sideways, never turn: armed, held — a strafe
    /// (`Human::strafe`).
    pub side: Buttons,
    /// Radians to `rot.y` where the arrows turn (right — positive), as the arrows' turn.
    pub turn: f32,
}

impl From<Buttons> for Command {
    fn from(buttons: Buttons) -> Self {
        Self {
            buttons,
            ..Self::default()
        }
    }
}

impl Human {
    /// A character `id` of type `t` at `pos` facing `rot_y`, its animations from `sets` (searched
    /// in order), its body's box registered, its weapons from `weapon_model` (`WeaponModels::get`).
    /// `area` stays empty until the first `update`: the original checks it at the origin.
    pub fn create(
        id: usize,
        kind: i16,
        (pos, rot_y): (Vec3, f32),
        model: Arc<Model>,
        sets: &[&[Arc<Anim>]],
        shared: &mut Shared,
        weapon_model: impl FnMut(i16) -> io::Result<Option<Arc<Mesh>>>,
    ) -> io::Result<Self> {
        let t = shared.tables.kind(kind)?;
        let motion = Motion::new(&model);
        let body_ofs = match kind {
            HUMAN_T_KUMA | HUMAN_T_KUMA_B => Vec3::new(0.0, -453.0, 192.0),
            _ => Vec3::new(0.0, f32::from(-(t.height / 2)) - motion.height, 0.0),
        };
        let mut h = Self {
            video: shared.tables.video(),
            kind,
            action: Action::Stand,
            state: AiState::Idle,
            flags: HumanFlags::empty(),
            contact: Contact::empty(),
            turn: angle(t.turn.into()),
            hp: t.hp,
            max_hp: t.hp,
            radius: t.radius,
            height: t.height,
            id,
            player: false,
            look_at: None,
            attack: Some(0),
            input: PadHist::default(),
            area: Ground::default(),
            pos,
            prev: pos,
            vel: Vec3::ZERO,
            rot: Vec3::new(0.0, rot_y, 0.0),
            last: Snapshot {
                pos,
                rot: Vec3::new(0.0, rot_y, 0.0),
                lean: 0.0,
                pose: motion.pose.clone(),
            },
            body_ofs,
            model,
            weapon: t.weapon,
            drawn: [None, None],
            stowed: [None, None],
            hands: Hand::of(t.weapon),
            motion,
            hit_by: None,
            seen: false,
            throw_drawn: false,
            parts_hidden: false,
            drowned: false,
            falling: None,
            motions: Table::new(&with_strafes(&t.motions), sets),
            step_up_alt: false,
            side: Buttons::empty(),
            lean: 0.0,
            mind: ai::Mind {
                home: pos.xz(),
                ..ai::Mind::default()
            },
            items: [0; item::KINDS],
            aiming: false,
            item_active: None,
            voice: match kind {
                HUMAN_T_RIKIMARU | HUMAN_T_AYAME => SE_PLAYER,
                _ => {
                    let kinds =
                        &shared.tables.stage_kinds[shared.stage.index(shared.tables.edition)];
                    (6 + kinds.iter().position(|&k| k == kind).unwrap_or(kinds.len()) as i16) << 4
                }
            },
        };
        if kind == HUMAN_T_NINJA {
            h.items[ItemKind::Kusuri] = 1;
        }
        h.regist_body(&mut shared.collisions);
        h.init_weapons(&shared.tables.weapon_hits, weapon_model)?;
        h.motion.play(MOTION_STAND, &h.motions, &shared.default);
        match kind {
            HUMAN_T_RIKIMARU | HUMAN_T_AYAME | HUMAN_T_HANBE..=HUMAN_T_NINJA_B => {
                h.state = AiState::Attack;
                h.weapon_hold(true, &mut shared.collisions);
                h.set_motion(MOTION_ARMED, true, &shared.default);
            }
            HUMAN_T_S1 | HUMAN_T_S2 => h.flags.insert(HumanFlags::FIXED),
            _ => {}
        }
        Ok(h)
    }

    /// The body's box: half the radius wide, half the height high.
    fn regist_body(&self, collisions: &mut Collisions) {
        let c = collisions.regist(self.body_owner());
        let c = &mut collisions[c];
        c.size = IVec3::new(self.radius.into(), self.height.into(), self.radius.into()) / 2;
        c.ofs = self.body_ofs.as_ivec3();
    }

    /// A character like this one (made by `create`, without a box): the next of the stage
    /// (`Shared::human_num`) at `pos` on the highest floor there, facing `rot_y`, with its box and
    /// its `area` there (the original checks it at the origin).
    pub(super) fn born(self, (pos, rot_y): (Vec3, f32), area: &Area, shared: &mut Shared) -> Self {
        let mut h = self;
        h.id = shared.human_num;
        shared.human_num += 1;
        if shared.tables.edition.japan() {
            // Japan's keeps `y` and checks no area (floor 0): `collide` does before `think`.
            h.pos = pos;
            h.area = Ground {
                floor: Some(0),
                ..Ground::default()
            };
        } else {
            let p = pos.as_ivec3();
            let y = area.floor(&mut shared.probe, p.x, p.y, p.z, area::HIGH);
            h.pos = Vec3::new(pos.x, y.map_or(pos.y, |y| y as f32), pos.z);
            h.area = area.check(
                &mut shared.probe,
                h.pos.as_ivec3(),
                h.radius.into(),
                area::HIGH,
            );
        }
        h.rot.y = rot_y;
        (h.prev, h.last.pos, h.last.rot) = (h.pos, h.pos, h.rot);
        h.mind.home = h.pos.xz();
        h.regist_body(&mut shared.collisions);
        h
    }

    /// The models of `weapon` on parts 0 (hip), 1, 13 and 14 (hands) and the boxes it strikes with
    /// (`Hand::hit`: `hits` rows by weapon id).
    fn init_weapons(
        &mut self,
        hits: &[WeaponHit],
        mut weapon_model: impl FnMut(i16) -> io::Result<Option<Arc<Mesh>>>,
    ) -> io::Result<()> {
        let w = self.weapon;
        // (part, weapon id, `hands` index, slot: 0, 1 — `drawn`, 2, 3 — `stowed`) of each model.
        let loads = match w {
            WEAPON_CLAW | WEAPON_LIMBS => vec![(0, w, Some(1), None), (0, w, Some(0), None)],
            WEAPON_BITE => vec![(0, w, Some(0), None)],
            WEAPON_JYUTE | WEAPON_EN => vec![
                (0, w + 1, None, Some(0)),
                (13, w, Some(0), Some(2)),
                (14, w, Some(1), Some(3)),
            ],
            WEAPON_KODATI => vec![(13, w, Some(0), Some(2)), (14, w, Some(1), Some(3))],
            WEAPON_JYURU | WEAPON_CROW => {
                vec![(13, w, Some(0), Some(0)), (14, w + 1, Some(1), Some(1))]
            }
            WEAPON_SABRE => vec![(14, WEAPON_CLAW, Some(1), None), (13, w, Some(0), Some(0))],
            WEAPON_ANDON | WEAPON_IKARI | WEAPON_BOU | WEAPON_YARI..=WEAPON_SEVEN => {
                vec![(13, w, Some(0), Some(0))]
            }
            WEAPON_TEPPO | WEAPON_GUN => vec![(13, w, None, Some(0))],
            WEAPON_KEITOU => vec![(13, w, Some(0), Some(2)), (1, w + 1, None, Some(0))],
            WEAPON_KATANAL => vec![
                (13, w, Some(0), Some(2)),
                (14, w + 1, None, Some(1)),
                (14, w + 2, None, Some(0)),
            ],
            WEAPON_KATANA | WEAPON_HOUTOU | WEAPON_KATANA_NINJA => vec![
                (0, w + 1, None, Some(1)),
                (0, w + 2, None, Some(0)),
                (13, w, Some(0), Some(2)),
            ],
            WEAPON_KOZUKA | WEAPON_NINJA => vec![(13, w, Some(0), Some(2))],
            WEAPON_KATANA_ANI => vec![
                (13, w, Some(0), Some(2)),
                (14, w, Some(1), Some(3)),
                (0, WEAPON_TUKAANI, None, Some(0)),
            ],
            WEAPON_YUMI | WEAPON_KATAYUMI => vec![
                (13, w, (w == WEAPON_KATAYUMI).then_some(0), Some(0)),
                (1, w + 2, None, Some(1)),
                (14, w + 1, None, Some(2)),
            ],
            _ => Vec::new(),
        };
        let no_part = |part: usize, id: i16| {
            invalid(format!(
                "character type {:#x}: no part {part} for weapon {id:#x}",
                self.kind
            ))
        };
        for (part, id, hit, slot) in loads {
            if let Some(hit) = hit {
                let hand = &mut self.hands[hit];
                if hand.part >= self.model.parts.len() {
                    return Err(no_part(hand.part, id));
                }
                hand.hit = hits.iter().position(|h| h.weapon == id);
            }
            let Some(slot) = slot else { continue };
            if part >= self.model.parts.len() {
                return Err(no_part(part, id));
            }
            if let Some(mesh) = weapon_model(id)? {
                let slots = if slot < 2 {
                    &mut self.drawn
                } else {
                    &mut self.stowed
                };
                slots[slot % 2] = Some(Weapon {
                    mesh,
                    part,
                    offset: Vec3::ZERO,
                });
            }
        }
        if matches!(w, WEAPON_KATANA | WEAPON_HOUTOU | WEAPON_KATANA_NINJA) {
            // The sheath and the hilt at the side.
            for weapon in self.drawn.iter_mut().flatten() {
                weapon.offset = Vec3::new(f32::from(self.radius / 3), 0.0, 0.0);
            }
        }
        Ok(())
    }

    /// The strike ends, the weapon goes into the hands (`on`) or away.
    fn weapon_hold(&mut self, on: bool, collisions: &mut Collisions) {
        self.attack_end(collisions);
        if self.flags.contains(HumanFlags::ARMED) == on {
            return;
        }
        self.flags.toggle(HumanFlags::ARMED);
        match self.weapon {
            WEAPON_KODATI | WEAPON_JYUTE | WEAPON_EN | WEAPON_KATANA_ANI => {
                std::mem::swap(&mut self.drawn, &mut self.stowed);
            }
            WEAPON_KOZUKA | WEAPON_NINJA | WEAPON_KEITOU | WEAPON_KATANA | WEAPON_HOUTOU
            | WEAPON_KATANA_NINJA => std::mem::swap(&mut self.drawn[0], &mut self.stowed[0]),
            _ => {}
        }
    }

    /// The weapon's boxes are deleted, the trails gone, the whole body animates again.
    fn attack_end(&mut self, collisions: &mut Collisions) {
        self.boxes_off(collisions);
        self.trails_off();
    }

    /// The pause's heal cheat unless dead: full `hp` and the stance, □ held as the last buttons;
    /// Japan's — `hp` and the stance alone.
    pub(crate) fn heal(&mut self, jp: bool, collisions: &mut Collisions) -> bool {
        if self.action == Action::Death {
            return false;
        }
        self.hp = self.max_hp;
        if jp {
            self.action = Action::Stand;
            return true;
        }
        self.attack_end(collisions);
        self.action = Action::Stand;
        self.input.cur = Buttons::ATTACK;
        true
    }

    /// The weapon's boxes are deleted, the whole body animates again.
    fn boxes_off(&mut self, collisions: &mut Collisions) {
        for hand in &self.hands {
            collisions.delete(self.weapon_box(hand.part));
        }
        self.motion.mask = MOTION_MASK_ALL;
    }

    /// △: `Shared::player_item` — a motion that uses it, or fired at once. Without one, or with
    /// `ItemKind::Kawarimi`, the buzzer.
    fn use_selected(&mut self, t: &mut Tick, shared: &mut Shared) {
        match shared.player_item {
            Some(ItemKind::Shuriken) => t.request(MOTION_AIM, true),
            Some(ItemKind::Kaginawa) => t.request(MOTION_HOOK_THROW, true),
            Some(ItemKind::Makibisi) => t.request(MOTION_ITEM_THROW, true),
            Some(ItemKind::Smoke | ItemKind::Fire) => t.request(MOTION_ITEM_TOSS, true),
            Some(ItemKind::Jirai) => t.request(MOTION_ITEM_LOB, true),
            None | Some(ItemKind::Kawarimi) => self.se_here(SE_BUZZER, shared),
            Some(ItemKind::Happou) => t.stars = Some(self.shot_from()),
            Some(kind) => item::fire(self, kind, self.shot_from(), shared),
        }
    }

    /// Where an item fired at once starts: 1200 above it.
    fn shot_from(&self) -> IVec3 {
        (self.pos - Vec3::Y * 1200.0).as_ivec3()
    }

    /// The throws from part 2 at their frame; the motions of `MOTION_ITEM_USE`, `_HOLD` play on
    /// their items' own, the rest end in the stance.
    fn act_item(&mut self, t: &mut Tick, shared: &mut Shared) {
        let (frame, video) = (self.motion.frame, self.video);
        let throw = match self.motion.id {
            Some(MOTION_ITEM_THROW) if frame == video.pick(8, 10) => Some(ItemKind::Makibisi),
            Some(MOTION_ITEM_TOSS) if frame == video.pick(4, 5) => {
                let kind = if self.player {
                    shared.player_item
                } else {
                    Some(ItemKind::Fire)
                };
                kind.filter(|&k| matches!(k, ItemKind::Fire | ItemKind::Smoke))
            }
            Some(MOTION_ITEM_LOB) if frame == video.pick(4, 5) => Some(ItemKind::Jirai),
            // Japan's `MOTION_ITEM_HOLD` ends in the stance: `item::hold` holds it first.
            Some(id @ (MOTION_ITEM_USE | MOTION_ITEM_HOLD))
                if (id == MOTION_ITEM_USE) || !shared.tables.edition.japan() =>
            {
                if self.ended() {
                    self.motion.loops = -1;
                }
                return;
            }
            _ => None,
        };
        if let Some(kind) = throw {
            item::fire(self, kind, self.part_at(2).as_ivec3(), shared);
        }
        if (frame == 0) && (self.motion.loops != 0) {
            self.idle(t, shared);
        }
    }

    /// `MOTION_AIM` takes the shuriken out at frame 1 (`item::aim_update` aims it) and holds its
    /// last frame until it is thrown, then `MOTION_AIM_SHOT` to its end; □, × or crouching put it
    /// back. An enemy plays `MOTION_AIM` through and throws at frame 1 of `MOTION_AIM_SHOT`.
    fn act_aim(&mut self, t: &mut Tick, area: &Area, shared: &mut Shared, others: &Others) {
        let frame = self.motion.frame;
        match self.motion.id {
            Some(MOTION_AIM) if (!self.player) && (!self.ended()) => {}
            Some(MOTION_AIM) => {
                if !self.player {
                    t.request(MOTION_AIM_SHOT, true);
                }
                if self.ended() {
                    self.motion.loops = -1;
                }
                if frame == 1 {
                    item::fire(self, ItemKind::Shuriken, self.part_at(2).as_ivec3(), shared);
                    self.se_here(SE_HOOK_FIRE, shared);
                } else if !self.aiming {
                    t.request(MOTION_AIM_SHOT, true);
                    self.se_here(SE_CLACK, shared);
                } else if self.pressed(Buttons::ATTACK | Buttons::JUMP | Buttons::CROUCH) {
                    self.aiming = false;
                    if shared.tables.edition.japan() {
                        self.items[ItemKind::Shuriken] += 1;
                    }
                    self.idle(t, shared);
                }
            }
            Some(MOTION_AIM_SHOT) => {
                if (frame == 1) && (!self.player) {
                    item::enemy_knife(self, self.shot_from(), others.iter(), area, shared);
                }
                if self.ended() {
                    self.idle(t, shared);
                }
            }
            _ => {}
        }
    }

    /// `MOTION_HOOK_THROW` takes the hook out at frame 1 (`item::look` aims it) and holds its last
    /// frame until it is thrown — turned to `camera.aim`, `MOTION_HOOK_FLY`, or the stance if it is
    /// right here; □, × or crouching put it back, and in water it swims again. `MOTION_HOOK_FLY`
    /// waits for the rope, then `MOTION_HOOK_PULL` flies at `camera.aim` from the eyes, the body
    /// (part 0) leaning there, until it hits something or is near: then it falls (`MOTION_FALL`
    /// from half its frames) faced a quarter turn. Only the player has the hook.
    fn act_hook(&mut self, t: &mut Tick, area: &Area, shared: &mut Shared) {
        let aim = shared.camera.aim;
        match self.playing() {
            Some(MOTION_HOOK_THROW) => {
                if self.ended() {
                    self.motion.loops = -1;
                }
                if self.motion.frame == 1 {
                    let from = self.pos - Vec3::Y * f32::from(self.height - 300);
                    item::fire(self, ItemKind::Kaginawa, from.as_ivec3(), shared);
                    self.se_here(SE_HOOK_FIRE, shared);
                } else if !self.aiming {
                    let (dx, dz) = (aim.x - self.pos.x, aim.z - self.pos.z);
                    t.request(MOTION_HOOK_FLY, true);
                    if (dx == 0.0) && (dz == 0.0) {
                        self.idle(t, shared);
                    } else {
                        self.rot.y += angle_to(dx, dz, self.rot.y);
                        self.se_here(SE_CLACK, shared);
                    }
                } else if self.pressed(Buttons::ATTACK | Buttons::JUMP | Buttons::CROUCH) {
                    self.aiming = false;
                    self.idle(t, shared);
                }
                if (self.area.flags & area::WATER != 0)
                    && (self.motion_no(t).and_then(Action::of) != Some(Action::Hook))
                {
                    self.parts_hidden = true;
                    t.request(MOTION_SWIM_IDLE, true);
                    self.motion.mask = MOTION_MASK_ALL;
                }
            }
            Some(MOTION_HOOK_FLY) => {
                if (self.motion.frame == 0) && (self.motion.loops == 1) {
                    let from = self.drawn()[14].w_axis.truncate().as_ivec3();
                    self.motion.loops = -1;
                    let len = shared.effects.hook(from, aim.as_ivec3(), &mut shared.rand);
                    self.motion.frame = len as i16;
                }
                if self.motion.loops == -1 {
                    self.motion.frame -= 1;
                    if self.motion.frame < 0 {
                        t.request(MOTION_HOOK_PULL, true);
                        self.motion.mask = MOTION_MASK_NO_ROOT;
                        if self.area.flags & area::WATER != 0 {
                            self.se_here(SE_SWIM, shared);
                        }
                        self.se_here(SE_HOOK_PULL, shared);
                    }
                }
            }
            Some(MOTION_HOOK_PULL) => self.hook_pull(t, area, shared),
            _ => {}
        }
    }

    /// `MOTION_HOOK_PULL` of `act_hook`.
    fn hook_pull(&mut self, t: &mut Tick, area: &Area, shared: &mut Shared) {
        let jp = shared.tables.edition.japan();
        let look = if jp {
            camera::Look::Free
        } else {
            camera::Look::Ahead
        };
        shared
            .camera
            .set_mode(camera::Mode::FirstPerson(look), self);
        let mut d = shared.camera.aim - self.pos;
        let body = &mut self.motion.pose.rots[0];
        body.y = angle_to(d.x, d.z, self.rot.y);
        body.x = d.xz().length().atan2(-d.y);
        if d.abs().max_element() < 400.0 {
            self.contact.insert(Contact::WALL);
        }
        let stops =
            Contact::BUMP | Contact::HIT | Contact::LANDED | Contact::WALL | Contact::NO_FLOOR;
        if !self.contact.intersects(stops) {
            while d.abs().max_element() > 400.0 {
                d /= 2.0;
            }
            self.vel = d;
            shared.effects.ropes.push(Rope {
                at: At::Part {
                    human: self.id,
                    part: 14,
                },
                from: IVec3::ZERO,
                to: shared.camera.aim.as_ivec3(),
                ctrl: None,
                t: 4096,
            });
            return;
        }
        // Faced the way it flew, to the nearest quarter turn; the body keeps its lean.
        let y = self.rot.y;
        let flew = units(y + self.motion.pose.rots[0].y);
        self.rot.y = angle(snap_quarter(flew));
        self.motion.pose.rots[0].y += y - self.rot.y;
        t.request(MOTION_FALL, false);
        self.motion.mask = MOTION_MASK_ALL;
        self.apply(t, shared);
        self.motion.frame >>= 1;
        if jp {
            // Stopped at a wall; more than 2000 above the floor it falls from rest at half the
            // speed across, else at a quarter of the whole.
            if self.contact.contains(Contact::WALL) {
                self.stop_ground();
            }
            let p = self.pos.as_ivec3();
            let high =
                (area.floor(&mut shared.probe, p.x, p.y, p.z, 0)).is_some_and(|f| f - p.y > 2000);
            if high {
                self.vel = Vec3::new(self.vel.x / 2.0, 0.0, self.vel.z / 2.0);
            } else {
                self.vel /= 4.0;
            }
            return;
        }
        if self.area.wall != area::ALL_CORNERS {
            self.stop_ground();
        } else {
            (self.vel.x, self.vel.z) = (self.vel.x / 2.0, self.vel.z / 2.0);
        }
        self.vel.y = 0.0;
    }

    /// The part an item in its hand hangs on: 14, of small models 2.
    fn hand(&self) -> usize {
        if self.model.parts.len() >= 15 { 14 } else { 2 }
    }

    /// The world point of `part`.
    fn part_at(&self, part: usize) -> Vec3 {
        self.part_point(part, Vec3::ZERO)
    }

    /// The world point of `ofs` in `part`.
    fn part_point(&self, part: usize, ofs: Vec3) -> Vec3 {
        self.world()[part].transform_point3(ofs)
    }

    /// The parts' matrices as posed now.
    fn world(&self) -> Vec<Mat4> {
        self.model
            .world(local(self.pos, self.rot), &self.motion.pose)
    }

    /// The parts' matrices the action sees: the root as drawn last tick (the original turns it only
    /// after the action), the parts as posed now.
    fn drawn(&self) -> Vec<Mat4> {
        self.model
            .world(local(self.last.pos, self.last.rot), &self.motion.pose)
    }

    /// Half its height over its feet: where the blood and the flash of a blow start.
    fn middle(&self) -> IVec3 {
        let mut v = self.pos.as_ivec3();
        v.y = v.y.wrapping_sub(i32::from(self.height / 2));
        v
    }

    /// Everything it has falls from part 0 with a random speed; its counts become 0.
    fn items_drop(&mut self, area: &Area, shared: &mut Shared) {
        let from = self.part_at(0).as_ivec3();
        for &kind in shared.tables.edition.items() {
            for _ in 0..self.items[kind] {
                item::drop(kind, self.id, from, area, shared);
            }
            self.items[kind] = 0;
        }
    }

    /// The long sword drawn from its back (`stowed[1]`) goes back into its sheath.
    fn sheathe_long(&mut self, shared: &mut Shared) {
        if (self.weapon == WEAPON_KATANAL) && self.stowed[1].is_some() {
            self.stowed[0] = self.drawn[0].take();
            self.drawn[0] = self.stowed[1].take();
            self.voice(HumanSe::Sheathe, shared);
        }
    }

    /// The long sword: on frame `a` it is drawn (`stowed[0]` into the hand), on frame `b` sheathed.
    fn weapon_swap(&mut self, a: i16, b: i16, shared: &mut Shared) {
        if self.motion.frame == b {
            self.sheathe_long(shared);
        } else if (self.motion.frame == a) && self.stowed[0].is_some() {
            self.stowed[1] = self.drawn[0].take();
            self.drawn[0] = self.stowed[0].take();
            self.voice(HumanSe::Draw, shared);
        }
    }

    fn trails_off(&mut self) {
        for hand in &mut self.hands {
            hand.trail = None;
        }
    }

    fn weapon_box(&self, part: usize) -> Owner {
        Owner::Human {
            human: self.id,
            part: Some(part),
        }
    }

    /// Armed, or `AiState::is_hostile`: a kill or a death that is not quiet.
    pub(crate) fn wary(&self) -> bool {
        self.flags.contains(HumanFlags::ARMED) || self.state.is_hostile()
    }

    /// The original's flags: `Cond::Flags` of an event tests its bits.
    pub(crate) fn flag_bits(&self) -> u16 {
        let path = if self.mind.path.is_some() {
            HUMAN_F_PATH
        } else {
            0
        };
        self.state as u16 | path | self.flags.bits() | self.contact.bits()
    }

    /// It neither acts nor is drawn.
    pub fn frozen(&self) -> bool {
        self.flags.contains(HumanFlags::FROZEN)
    }

    /// Frozen, its body's box inactive (the stage's layout, `cull`).
    pub fn freeze(&mut self, collisions: &mut Collisions) {
        self.flags.insert(HumanFlags::FROZEN);
        self.set_body_active(false, collisions);
    }

    /// An event's character: frozen with its box as it was, out of the AI's hands, attacking once a
    /// scene thaws it, its life −1 until then.
    pub(crate) fn event_hold(&mut self, think: u16) {
        self.ai_init(think);
        self.look_at = Some(Look::Human(0));
        self.hold();
    }

    /// Frozen, out of the AI's hands, attacking once thawed, its life −1.
    pub(crate) fn hold(&mut self) {
        self.hp = -1;
        (self.state, self.flags) = (
            self.state.or_attack(),
            (self.flags | HumanFlags::FROZEN) - HumanFlags::AI,
        );
    }

    fn set_body_active(&self, active: bool, collisions: &mut Collisions) {
        if let Some(i) = collisions.find(self.body_owner()) {
            collisions[i].active = active;
        }
    }

    pub(crate) fn body_owner(&self) -> Owner {
        Owner::body(self.id)
    }

    /// The index of the body's box in `collisions`.
    fn body_box(&self, collisions: &Collisions) -> usize {
        collisions
            .find(self.body_owner())
            .expect("a character's body has a box")
    }

    /// The centre of its box `c` now, as `Collisions::update` finds it.
    pub fn centre(&self, c: &Collision) -> Vec3 {
        match c.owner {
            Owner::Item(_) | Owner::Misc(_) => panic!("not a character's box"),
            Owner::Human { part: None, .. } => self.body(),
            Owner::Human {
                part: Some(part), ..
            } => self.world()[part].transform_point3(c.ofs.as_vec3()),
        }
    }

    /// The weapons drawn (and `stowed[0]` in a throw) on `parts` (as `parts` returns them): the
    /// model and its matrix.
    pub fn weapons_drawn<'a>(
        &'a self,
        parts: &'a [Mat4],
    ) -> impl Iterator<Item = (&'a Arc<Mesh>, Mat4)> {
        let thrown = self.throw_drawn.then_some(&self.stowed[0]);
        self.drawn
            .iter()
            .chain(thrown)
            .flatten()
            .map(|w| (&w.mesh, parts[w.part] * Mat4::from_translation(w.offset)))
    }

    /// One tick after `Collisions::update`; `command` — the pad's, for one that thinks by it
    /// (`pad1`). Returns the one it called (`Aid::join` adds it to the characters). Replaced by an
    /// heir, it plays the tick out by its last buttons, as the deleted one in the original.
    pub fn update(
        &mut self,
        command: Command,
        area: &Area,
        shared: &mut Shared,
        others: &mut Others,
    ) -> Option<Aid> {
        self.last = Snapshot {
            pos: self.pos,
            rot: self.rot,
            lean: self.lean,
            pose: self.motion.pose.clone(),
        };
        self.throw_drawn = false;
        if shared.tables.edition.japan() {
            return self.update_jp(command, area, shared, others);
        }
        let mut steer = (Buttons::empty(), 0.0);
        let mut born = None;
        // Without the body's box — only the dead.
        if shared.collisions.find(self.body_owner()).is_some() {
            self.collide(area, shared);
            (steer, born) = self.think_by(command, others, area, shared);
            self.floor_fx(shared);
        } else if self.action == Action::Death {
            self.body_check(others, area, shared);
            self.blood_pool(shared);
        }
        self.act_and_move(steer, area, shared, others);
        if self.seen && (shared.scene_lock == SceneLock::Free) && (self.hp > 0) {
            let camera = &shared.camera;
            if !self.player {
                self.look_at_target(others, &shared.items);
            } else if matches!(
                camera.mode,
                camera::Mode::FirstPerson(_) | camera::Mode::Aim
            ) {
                self.look_with(camera);
            }
        }
        if self.seen {
            self.draw_trails(shared);
        }
        born
    }

    /// Japan's: the dead without a box collide too, all but the dead think; no head turns, the
    /// floor's effects are only for the seen.
    fn update_jp(
        &mut self,
        command: Command,
        area: &Area,
        shared: &mut Shared,
        others: &mut Others,
    ) -> Option<Aid> {
        self.collide(area, shared);
        let (steer, born) = match self.action {
            Action::Death => ((Buttons::empty(), 0.0), None),
            _ => self.think_by(command, others, area, shared),
        };
        self.act_and_move(steer, area, shared, others);
        if self.seen {
            self.draw_trails(shared);
            self.floor_fx(shared);
        }
        born
    }

    /// The AI's thinking, its buttons into `input` (the heir's, if one takes its place): the steer
    /// of `action`, the one called.
    fn think_by(
        &mut self,
        command: Command,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) -> ((Buttons, f32), Option<Aid>) {
        let (command, mut aid) = self.think(command, others, area, shared);
        let buttons = command.buttons | command.side;
        match &mut aid {
            Some(Aid::Heir(e)) => e.input.update(buttons),
            _ => self.input.update(buttons),
        }
        ((command.side - command.buttons, command.turn), aid)
    }

    /// The action, the animation (off the screen the frames run on without posing), the step by
    /// `vel`.
    fn act_and_move(
        &mut self,
        steer: (Buttons, f32),
        area: &Area,
        shared: &mut Shared,
        others: &mut Others,
    ) {
        self.action(steer, area, shared, others);
        self.seen = self.player || self.on_screen(shared);
        self.motion
            .update(self.seen || (self.action == Action::Strike));
        self.prev = self.pos;
        self.pos += self.vel;
        if self.player {
            shared.sound.listener = (self.pos, self.rot.y);
        }
    }

    fn draw_trails(&mut self, shared: &mut Shared) {
        let world = self.world();
        for hand in &mut self.hands {
            if let Some(trail) = &mut hand.trail {
                trail.draw(world[hand.part], &mut shared.effects);
            }
        }
    }

    /// The sound effect `id` where it is: the player's at the player.
    pub(crate) fn se_here(&self, id: i16, shared: &mut Shared) {
        let at = (!self.player).then_some(self.pos);
        shared.sound.se_3d(id, at, &shared.camera);
    }

    /// A tone of its voice's program at it, its cries (from `HumanSe::PainA`) silent in a scene and
    /// when frozen.
    pub(crate) fn voice(&self, se: HumanSe, shared: &mut Shared) {
        if (se >= HumanSe::PainA) && (shared.locked || self.frozen()) {
            return;
        }
        self.se_here(se as i16 | self.voice, shared);
    }

    /// A sound of a scene at it: under 0x10 — a tone (`voice`), else an effect.
    fn se_seq(&self, id: i16, shared: &mut Shared) {
        match HumanSe::try_from(id) {
            Ok(se) => self.voice(se, shared),
            Err(_) => self.se_here(id, shared),
        }
    }

    /// An enemy's head turns (to 900 each way) and tilts to `look_at` within 1800 of its body's
    /// facing: the player's only in the attack.
    fn look_at_target(&mut self, others: &Others, items: &item::Items) {
        let Some(target) = self.look_pos(others, items) else {
            return;
        };
        if (self.state != AiState::Attack) && self.looks_at_player(others) {
            return;
        }
        let rots = &mut self.motion.pose.rots;
        let body = rots[0].y + rots[1].y + self.rot.y;
        let d = target - self.pos;
        let a = angle_to(d.x, d.z, body);
        if a.abs() >= HEAD_CONE {
            return;
        }
        rots[2].y = a.clamp(-HEAD_TURN, HEAD_TURN);
        let tilt = d.y as i32 / 2;
        if tilt != 0 {
            rots[2].x = angle(tilt.clamp(-500, 100));
        }
    }

    /// Where `look_at` is: of a bait in a hand — in the world, not its offset on the hand's part as
    /// the original reads it.
    pub(crate) fn look_pos(&self, others: &Others, items: &item::Items) -> Option<Vec3> {
        match self.look_at? {
            Look::Human(id) => others.get(id).map(|h| h.pos),
            Look::Item(slot) => {
                let item = items.slots[slot].as_ref().expect("lookAt is an item there");
                if let item::State::Bait(
                    item::Bait {
                        mode: item::BaitMode::Eat,
                        target: Some(eater),
                        ..
                    },
                    _,
                ) = item.state
                {
                    // In the hand: `pos` is its offset in the hand's part.
                    let eater = if eater == self.id {
                        Some(self)
                    } else {
                        others.get(eater)
                    };
                    return eater.map(|h| h.part_point(h.hand(), item.pos.as_vec3()));
                }
                Some(item.pos.as_vec3())
            }
        }
    }

    pub(crate) fn looks_at_player(&self, others: &Others) -> bool {
        matches!(self.look_at, Some(Look::Human(id)) if others.get(id).is_some_and(|h| h.player))
    }

    /// From the player's eyes its head turns (unless at a corner) and tilts with the view, to the
    /// stops.
    fn look_with(&mut self, camera: &Camera) {
        let rots = &mut self.motion.pose.rots;
        if self.action != Action::Corner {
            let body = rots[0].y + rots[1].y;
            rots[2].y = (camera.yaw - body).clamp(-HEAD_TURN, HEAD_TURN);
        }
        rots[2].x = camera.pitch.clamp(-angle(500), angle(500));
    }

    /// The centre (`ofs`) in front, both it and the origin nearer than `FAR`, the centre within
    /// ±240 × ±180 of the screen, or within the window where it is wider. Never once
    /// drowned. Where it was at the tick's start: the original takes the model's matrix that
    /// `Collisions::update` (or the last draw) cached and clears it only after the move.
    fn on_screen(&self, shared: &Shared) -> bool {
        if self.drowned {
            return false;
        }
        // Depths `>> 2`, as the original: a depth / 16 is 0 nearer than 16, over 1250 from
        // 1251 · 16.
        const FAR: f32 = 1251.0 * 16.0;
        let to_view = shared.view * local(self.last.pos, self.last.rot);
        let centre = to_view.transform_point3(Vec3::new(0.0, f32::from(-(self.height / 2)), 0.0));
        if (centre.z < 16.0) || (centre.z >= FAR) || (to_view.w_axis.z >= FAR) {
            return false;
        }
        let edge = Vec2::new(
            240f32.max(160.0 * shared.widen.x),
            180f32.max(120.0 * shared.widen.y),
        );
        (centre.truncate() * (300.0 / centre.z))
            .abs()
            .cmple(edge)
            .all()
    }

    pub fn shown(&self, part: usize) -> bool {
        !self.drowned && !(self.parts_hidden && ((part == 0) || (7..=12).contains(&part)))
    }

    /// Part-to-world matrices `t` of the way from the previous tick to the current one; the turn
    /// goes the short way (`collide` wraps `rot.y` into a turn).
    pub fn parts(&self, t: f32) -> Vec<Mat4> {
        self.model
            .world(self.root(t), &self.last.pose.lerp(&self.motion.pose, t))
    }

    /// The model's matrix `t` of the way from the previous tick to the current one.
    pub fn root(&self, t: f32) -> Mat4 {
        let half = Vec3::splat(PI);
        let turn = (self.rot - self.last.rot + half).rem_euclid(Vec3::splat(TAU)) - half;
        let lean = self.last.lean + (self.lean - self.last.lean) * t;
        local(
            self.last.pos.lerp(self.pos, t),
            self.last.rot + turn * t + Vec3::Y * lean,
        )
    }

    /// The centre of the body's collision box now (`body_ofs` turned with part 0).
    pub fn body(&self) -> Vec3 {
        self.world()[0].transform_point3(self.body_ofs)
    }

    /// The floor, falling, steps, walls and other boxes (`contact`).
    fn collide(&mut self, area: &Area, shared: &mut Shared) {
        let jp = shared.tables.edition.japan();
        // Japan's dead from behind, the box deleted, collide too: the original reads the box before
        // the first, the port the body's centre.
        let own = shared.collisions.find(self.body_owner());
        let body = own.map_or_else(|| self.body(), |c| shared.collisions[c].pos.as_vec3());
        self.rot.y = self.rot.y.rem_euclid(TAU);
        self.contact = Contact::empty();
        let flags = if (self.area.wall == 0) && !jp {
            area::HIGH | area::CACHE
        } else {
            area::HIGH
        };
        let probe = &mut shared.probe;
        if (self.kind != HUMAN_T_BALMA) && !jp {
            probe.at = self.area.at;
        }
        let fast = if jp {
            matches!(self.action, Action::ArmedWalk | Action::Strike)
        } else {
            (self.action == Action::Strike)
                || ((self.action != Action::Crouch)
                    && (self.area.dy == 0)
                    && ((self.vel.x.abs() > 80.0) || (self.vel.z.abs() > 80.0)))
        };
        let at = if fast {
            Vec3::new(body.x, self.pos.y, body.z)
        } else {
            self.pos
        };
        self.area = area.check(probe, at.as_ivec3(), self.radius.into(), flags);
        if self.area.flags & area::NO_FLOOR != 0 {
            self.contact.insert(Contact::NO_FLOOR);
            self.vel.y = self.vel.y.max(0.0);
            self.area.dy = IN_AIR;
        }
        if (self.area.dy > 0) && (!self.flags.contains(HumanFlags::FIXED)) {
            self.contact.insert(Contact::AIR);
            if self.vel.y < FALL_MAX {
                self.vel.y += gravity(self.video);
            }
            if (self.area.flags & area::PIT != 0) && (self.area.dy < 25000) && (self.hp != 0) {
                if self.player {
                    self.se_here(SE_PLAYER_FALL, shared);
                    shared.camera.set_mode(camera::Mode::Track, self);
                } else {
                    self.voice(HumanSe::Scream, shared);
                }
                self.hp = 0;
                if (self.kind & HUMAN_G_MASK != HUMAN_G_BOSS) && !self.player && !jp {
                    shared.hud.show(self);
                }
            }
        } else if (self.vel.y > 0.0) || self.area.floor.is_none() {
            if self.area.flags & area::PIT == 0 {
                self.contact.insert(Contact::LANDED);
            }
            if let Some(floor) = self.area.floor {
                self.pos.y = floor as f32;
            }
            self.vel.y = 0.0;
        }
        if (self.area.flags & area::PIT != 0)
            && (self.area.dy == 0)
            && (self.action != Action::Death)
        {
            if jp && !self.player {
                shared.hud.show(self);
            }
            self.set_motion(MOTION_DEATH, true, &shared.default);
        }
        if (self.area.up | self.area.down) != 0 {
            self.contact.insert(Contact::STEP);
            if self.area.dy < -450 {
                self.contact.insert(Contact::STEP_UP);
            }
            if let Some(floor) = self.area.floor
                && (self.area.dy < 0)
            {
                self.pos.y = floor as f32;
            }
        }
        if self.area.wall != 0 {
            if !jp || self.area.floor.is_some() {
                self.contact.insert(Contact::WALL);
            }
            self.push_from_wall(body, area, shared);
        }
        if let Some(own) = own
            && shared.collisions[own].hit()
        {
            self.bump(own, shared);
        }
    }

    /// Against the boxes the body (box `own`) overlaps, but its weapon's: a strike hits, a body
    /// pushes, turns and can be stood on.
    fn bump(&mut self, own: usize, shared: &mut Shared) {
        while let Some((c, delta)) = shared.collisions.next(own, None) {
            let other = &shared.collisions[c];
            if other.owner.human() == Some(self.id) {
                continue;
            }
            if other.kind.contains(Kind::STRIKE) {
                if self.action != Action::Death {
                    self.hit_by = Some(c);
                    self.contact.insert(Contact::HIT);
                }
                continue;
            }
            if other.kind.contains(Kind::PASS) || self.flags.contains(HumanFlags::FIXED) {
                continue;
            }
            self.contact.insert(Contact::BUMP);
            let away = |d: i32| f32::from(if d >= 0 { self.radius } else { -self.radius } / 8);
            let (x, z) = (self.pos.x, self.pos.z);
            self.pos.x -= away(delta.x);
            self.pos.z -= away(delta.z);
            let (pos, size) = (other.pos, other.size);
            let top = pos.y - size.y;
            let body = shared.collisions[own].pos;
            if body.y < top {
                // Above the other: stands on it or bounces off.
                (self.pos.x, self.pos.z) = (x, z);
                if other.kind.contains(Kind::SOLID) {
                    self.vel.y = 0.0;
                    self.area.floor = Some(top);
                    self.pos.y = top as f32;
                    self.area.dy = 0;
                    self.area.flags &= !area::SURFACE;
                    self.contact.remove(Contact::BUMP | Contact::AIR);
                } else {
                    self.vel.y = 10.0;
                }
                continue;
            }
            if !shared.tables.edition.japan()
                && (pos.y + size.y < body.y)
                && matches!(
                    self.action,
                    Action::Stand | Action::Walk | Action::Armed | Action::ArmedWalk
                )
            {
                let to = angle_to(
                    pos.x as f32 - self.pos.x,
                    pos.z as f32 - self.pos.z,
                    self.rot.y,
                );
                let hit = if to.abs() < angle(1100) {
                    MOTION_HIT_F1
                } else {
                    MOTION_HIT_B1
                };
                self.set_motion(hit, true, &shared.default);
                self.voice(HumanSe::PainA, shared);
            }
            self.rot.y += if c & 1 != 0 { self.turn } else { -self.turn };
            if (self.vel.x != 0.0) || (self.vel.z != 0.0) {
                self.step();
                if let Some(path) = &mut self.mind.path {
                    path.wait = -20;
                }
            }
        }
    }

    /// At a wall: without a floor — back and along the edge found 500 lower; else out of the wall,
    /// and a step along it when walking into it at an angle.
    fn push_from_wall(&mut self, body: Vec3, area: &Area, shared: &mut Shared) {
        let wall = usize::from(self.area.wall);
        let radius = f32::from(self.radius);
        if self.area.floor.is_none() {
            self.pos = self.prev;
            let q = Vec3::new(body.x, self.pos.y - 500.0, body.z);
            let edge = area.check(&mut shared.probe, q.as_ivec3(), 300, area::DEEP);
            let [ex, ez] = shared.tables.edge_dirs[usize::from(edge.wall)].map(f32::from);
            self.pos.x += ex * (q.x - self.pos.x).abs();
            self.pos.z += ez * (q.z - self.pos.z).abs();
            match edge.floor {
                Some(floor) if self.pos.y < floor as f32 => {
                    self.pos.y += if self.vel.y > 0.0 {
                        self.vel.y
                    } else {
                        gravity(self.video)
                    };
                }
                _ => self.stop_ground(),
            }
            return;
        }
        let delta = if let Some(dir) = shared.tables.wall_dirs[wall] {
            let dir = angle(dir.into());
            let push = Vec2::new(dir.sin(), dir.cos()) * radius / 4.0;
            let mut c = self.rot.y - dir;
            if c.abs() >= angle(2000) {
                c += if c > 0.0 { -TAU } else { TAU };
            }
            if (c.abs() < WALL_SLIDE_CONE) || (!self.player) || (self.area.dy != 0) {
                if (self.area.down == 0)
                    && ((self.action == Action::Walk) || (self.action == Action::ArmedWalk))
                {
                    self.rot.y += if c > 0.0 { -angle(0x20) } else { angle(0x20) };
                    self.step();
                }
                -push / 2.0
            } else {
                -push
            }
        } else if (self.vel.x != 0.0) || (self.vel.z != 0.0) {
            -Vec2::new(self.vel.x, self.vel.z)
        } else {
            Vec2::from(shared.tables.edge_dirs[wall].map(f32::from)) * f32::from(self.radius >> 2)
        };
        self.pos.x += delta.x;
        self.pos.z += delta.y;
    }

    /// The animation of `motion`, which also sets the action; `step` — move by the animation's
    /// step. False — nothing started (dead and stopped, or no animation).
    fn set_motion(&mut self, motion: i16, step: bool, default: &Table) -> bool {
        if (self.action == Action::Death) && (self.motion.loops == -1) {
            return false;
        }
        if !self.motion.play(motion, &self.motions, default) {
            return false;
        }
        self.action = Action::of(motion).expect("a motion of the tables has an action");
        if step {
            self.step();
        }
        true
    }

    /// The meshes and offsets of `model`'s parts, part 0's too (the root keys scale by its height);
    /// the body's box stays as it was born.
    pub(crate) fn wear(&mut self, model: &Arc<Model>) {
        self.model = model.clone();
        self.motion.height = model.parts[0].offset.y;
        self.motion.pose.root = model.parts[0].offset;
    }

    fn action(
        &mut self,
        (side, turn): (Buttons, f32),
        area: &Area,
        shared: &mut Shared,
        others: &mut Others,
    ) {
        let mut t = Tick {
            input: self.input.cur,
            command: self.input.combo(&shared.tables.combos),
            request: None,
            side,
            turn,
            stars: None,
        };
        if self.contact.contains(Contact::HIT) {
            self.damage(&mut t, area, shared, others);
        } else if self.fall_check(shared) {
            self.ledge(area, shared);
        } else if self.area.flags & area::WATER != 0 {
            self.water(&mut t, shared);
        }
        if t.input.contains(Buttons::LOOK) {
            t.input.remove(Buttons::DIRS);
            t.turn = 0.0;
        }
        match self.action {
            Action::Stand => self.act_stand(&mut t, shared),
            Action::Pose => self.act_pose(&mut t, shared),
            Action::Walk => self.act_walk(&mut t, area, shared),
            Action::Swim => self.act_swim(&mut t, shared),
            Action::Armed => self.act_armed(&mut t, shared, others),
            Action::ArmedWalk => self.act_armed_walk(&mut t, area, shared, others),
            Action::Strike => self.act_strike(&mut t, area, shared, others),
            Action::Fall => self.act_fall(&mut t, shared, others),
            Action::Jump => self.act_jump(&mut t, area, shared),
            Action::Ledge => self.act_ledge(&mut t, area, shared),
            Action::Crouch => self.act_crouch(&mut t, area, shared, others),
            Action::Corner => self.act_corner(&mut t, area, shared),
            Action::None => {}
            Action::Hit => self.act_hit(&mut t, area, shared),
            Action::Death if shared.tables.edition.japan() => {
                self.act_death_jp(&mut t, area, shared, others);
            }
            Action::Death => self.act_death(&mut t, area, shared, others),
            Action::Item => self.act_item(&mut t, shared),
            Action::Aim => self.act_aim(&mut t, area, shared, others),
            Action::Hook => self.act_hook(&mut t, area, shared),
        }
        // The last thing its act did: nothing in between sees the items or `rand`.
        if let Some(from) = t.stars {
            item::stars(self, from, others.iter(), area, shared);
        }
        self.apply(&mut t, shared);
        self.side = side;
        let lean = match (self.playing(), self.strafe(&t)) {
            (Some(MOTION_ARMED_WALK), Some((_, dz))) => -f32::from(dz.signum()) * FRAC_PI_4,
            _ => 0.0,
        };
        self.lean += (lean - self.lean).clamp(-angle(0x80), angle(0x80));
    }

    /// The player: this one or one of `others`.
    fn player_in<'a>(&'a self, others: &'a Others) -> Option<&'a Human> {
        if self.player {
            Some(self)
        } else {
            others.iter().find(|h| h.player)
        }
    }
}

/// `n` sparks of a clash or a block: up to `spread` each way, living 20..40 ticks (at Japan
/// 10..30).
fn sparks(pos: IVec3, n: usize, spread: i32, color: u32, shared: &mut Shared) {
    for _ in 0..n {
        let rand = &mut shared.rand;
        let vel = [(); 3].map(|_| rand.pm(spread) as i16);
        let n = rand.rand() % 20
            + if shared.tables.edition.japan() {
                10
            } else {
                20
            };
        shared.effects.spark(pos, vel, n, color);
    }
}

/// `(x, z)` — forward and sideways of a model facing `rot_y` — in the world's `(x, z)`.
fn offset(rot_y: f32, x: f32, z: f32) -> Vec2 {
    let (s, c) = (-rot_y.sin(), -rot_y.cos());
    Vec2::new(s * x - c * z, c * x + s * z)
}

/// A sound or a vibration of Japan's silent kill scene.
#[derive(Clone, Copy)]
enum KeyJp {
    /// A sound at the victim (`Human::se_seq`).
    Se(i16),
    /// A sound at the player.
    SePlayer(i16),
    /// The pad shaking full: rise, fall.
    Vibrate(i32, i32),
    /// The blood of `SceneJp::blood` on this frame too.
    Blood,
}

/// Japan's silent kill scene: its keys by frame; the blood from a frame on, of a part, ahead by.
struct SceneJp {
    keys: &'static [(i16, KeyJp)],
    blood: Option<(i16, usize, f32)>,
}

/// Japan's scenes of the killed (it has no scene sounds table), from `MOTION_KILLED_BEHIND` on.
const KILLED_JP: [SceneJp; 6] = {
    use KeyJp::*;
    const PAIN_A: i16 = HumanSe::PainA as i16;
    const PAIN_B: i16 = HumanSe::PainB as i16;
    [
        SceneJp {
            keys: &[
                (1, SePlayer(SE_PLAYER_GRUNT)),
                (20, Se(PAIN_B)),
                (36, SePlayer(SE_KILL_BLOW)),
                (36, Blood),
                (36, Vibrate(10, 40)),
                (68, Se(SE_DEATH_BLOW)),
            ],
            blood: Some((69, 2, 0.0)),
        },
        SceneJp {
            keys: &[
                (1, Se(PAIN_A)),
                (20, SePlayer(SE_PLAYER_GRUNT)),
                (60, SePlayer(SE_KILL_BLOW)),
                (60, Vibrate(10, 0)),
                (116, Se(SE_DEATH_BLOW)),
            ],
            blood: Some((117, 1, 50.0)),
        },
        SceneJp {
            keys: &[
                (1, SePlayer(SE_PLAYER_GRUNT)),
                (16, Se(PAIN_A)),
                (16, Se(SE_KILL_HIT)),
                (16, Vibrate(10, 0)),
                (65, Se(PAIN_B)),
                (65, Se(SE_KILL_HIT)),
                (65, Vibrate(10, 0)),
                (39, Se(SE_KILL_HIT)),
                (39, Vibrate(10, 0)),
                (130, Se(SE_KILL_HIT)),
                (130, Vibrate(10, 0)),
            ],
            blood: None,
        },
        SceneJp {
            keys: &[
                (9, SePlayer(SE_PLAYER_GRUNT)),
                (14, Se(PAIN_B)),
                (36, SePlayer(SE_KILL_BLOW)),
                (36, Vibrate(10, 40)),
            ],
            blood: Some((37, 2, 0.0)),
        },
        SceneJp {
            keys: &[
                (1, Se(PAIN_B)),
                (19, SePlayer(SE_KILL_BLOW)),
                (19, SePlayer(SE_PLAYER_GRUNT)),
                (19, Vibrate(20, 30)),
            ],
            blood: Some((48, 1, 50.0)),
        },
        SceneJp {
            keys: &[
                (26, Se(PAIN_A)),
                (26, Vibrate(0, 30)),
                (45, SePlayer(SE_PLAYER_GRUNT)),
                (72, SePlayer(SE_KILL_HIT)),
                (72, Vibrate(20, 30)),
            ],
            blood: Some((100, 2, 0.0)),
        },
    ]
};

/// A hit's animation by its force 0..=3, +4 — from behind.
const HIT_MOTIONS: [i16; 8] = [
    MOTION_HIT_F1,
    MOTION_HIT_F2,
    MOTION_HIT_F3,
    MOTION_KNOCKBACK_F,
    MOTION_HIT_B1,
    MOTION_HIT_B1,
    MOTION_HIT_B3,
    MOTION_KNOCKBACK_B,
];

/// The angle to the point (`dx`, `dz`) from the facing `rot_y`; past a half turn mirrored, as the
/// original.
pub(crate) fn angle_to(dx: f32, dz: f32, rot_y: f32) -> f32 {
    // The original's arctangent of (0, 0) is 0, `atan2(-0, -0)` — −π.
    let at = if (dx == 0.0) && (dz == 0.0) {
        0.0
    } else {
        (-dx).atan2(-dz)
    };
    let a = at - rot_y;
    if a > PI {
        TAU - a
    } else if a <= -PI {
        a + TAU
    } else {
        a
    }
}

/// A ledge's snap of the facing to a quarter turn; a multiple of 1/16 turn stays as it is, as the
/// original.
fn square(rot_y: f32) -> f32 {
    let units = units(rot_y.rem_euclid(TAU));
    if units & 0xff == 0 {
        return angle(units);
    }
    angle(snap_quarter(units))
}

/// The step back from a strike of `dmg` (blocked or not).
fn knock_back(dmg: i16, video: Video) -> i16 {
    video.retime(dmg * 5 / 2 + 80)
}

/// The step back from a blow in the air.
fn air_knock_back(video: Video) -> i16 {
    video.pick(84, 70)
}

/// The original's units to the nearest quarter turn (an eighth rounds up).
fn snap_quarter(units: i32) -> i32 {
    (units & 0xc00) + if units & 0x200 != 0 { 0x400 } else { 0 }
}

/// An angle in the original's units (4096 a turn), the inverse of `angle`.
pub(crate) fn units(rad: f32) -> i32 {
    (rad * 4096.0 / TAU).round() as i32
}

#[cfg(test)]
pub(crate) mod tests;
