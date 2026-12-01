//! What a scene (`crate::cad`) does to the characters.

use glam::{IVec3, Vec2, Vec3};

use super::{
    Action, Buttons, HUMAN_G_BOSS, HUMAN_G_MASK, Human, HumanFlags, MOTION_ARMED, MOTION_MASK_ALL,
    MOTION_STAND, MOTION_WEAPON_DRAW, Shared,
};
use crate::area::{Area, Probe};

/// One a scene holds; once its motion has played `loops` times it gets `motion` (`None` — it stops
/// where it is).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lock {
    pub human: usize,
    pub loops: i16,
    pub motion: Option<i16>,
}

pub const LOCKS: usize = 5;
/// Farther than this above or below the player, one a scene puts somewhere stays frozen.
const FAR_Y: f32 = 20000.0;

impl Human {
    /// At a scene's start one alive and not frozen stops in the stance, without buttons.
    pub(crate) fn scene_stop(&mut self, shared: &mut Shared) {
        if (self.action == Action::Death) || self.frozen() {
            return;
        }
        self.attack_end(&mut shared.collisions);
        self.reset(shared);
        self.input.cur = Buttons::empty();
    }

    /// `Command::Human`: thawed with its box active, the whole body animating and shown, standing
    /// still; armed at once if no lock is free. One waiting for a scene (`hp == -1`, not the
    /// player) gets its life and thinks by itself.
    pub(crate) fn scene_show(&mut self, shared: &mut Shared) {
        self.flags.remove(HumanFlags::FROZEN);
        self.motion.mask = MOTION_MASK_ALL;
        if shared.locks.iter().all(Option::is_some) {
            self.set_motion(MOTION_ARMED, true, &shared.default);
        }
        self.vel = Vec3::ZERO;
        self.hit_by = None;
        self.set_body_active(true, &mut shared.collisions);
        self.parts_hidden = false;
        if !self.player && (self.hp == -1) {
            self.flags.insert(HumanFlags::AI);
            self.hp = self.max_hp;
        }
    }

    /// `Command::Human` with a place: at `pos`, on the floor if one is above `pos.y` within 1000 or
    /// below it, turned to `rot_y`, its home there; but for the player, frozen again when far above
    /// or below it at `player_y`.
    pub(crate) fn scene_place(
        &mut self,
        pos: IVec3,
        rot_y: f32,
        player_y: f32,
        area: &Area,
        probe: &mut Probe,
    ) {
        let floor = area.floor(probe, pos.x, pos.y - 1000, pos.z, 0);
        let y = floor.map_or(pos.y, |f| f.min(pos.y));
        self.pos = Vec3::new(pos.x as f32, y as f32, pos.z as f32);
        self.mind.home = Vec2::new(self.pos.x, self.pos.z);
        self.rot.y = rot_y;
        if !self.player && ((self.pos.y - player_y).abs() > FAR_Y) {
            self.flags.insert(HumanFlags::FROZEN);
        }
    }

    /// `Command::Motion`: `motion` from its start (at Japan the same one playing goes on), posed at
    /// once.
    pub(crate) fn scene_motion(&mut self, motion: i16, shared: &Shared) {
        if !shared.tables.edition.japan() {
            self.motion.id = None;
        }
        self.set_motion(motion, true, &shared.default);
        self.motion.update(true);
        self.motion.frame -= 1;
    }

    /// `Command::Motion` without a motion: it stands held (`hold`).
    pub(crate) fn scene_hold(&mut self, shared: &Shared) {
        self.hold();
        self.scene_motion(MOTION_STAND, shared);
    }

    /// The end of a scene for one held: the stance unless dead — armed, a boss drawing its weapon.
    pub(crate) fn scene_stance(&mut self, shared: &Shared) {
        if self.action == Action::Death {
            return;
        }
        let stance = if self.flags.contains(HumanFlags::ARMED) {
            MOTION_ARMED
        } else if self.kind & HUMAN_G_MASK == HUMAN_G_BOSS {
            MOTION_WEAPON_DRAW
        } else {
            MOTION_STAND
        };
        self.set_motion(stance, true, &shared.default);
    }
}

/// A scene's tick after the world: each held whose motion has played its times stops (`motion` is
/// `None`), or gets its motion and is let go, unless dead.
pub(crate) fn release(humans: &mut [Human], shared: &mut Shared) {
    for lock in &mut shared.locks {
        let Some(l) = *lock else {
            continue;
        };
        let h = &mut humans[l.human];
        if h.motion.loops < l.loops {
            continue;
        }
        match l.motion {
            None => {
                h.motion.loops = -1;
                (h.vel.x, h.vel.z) = (0.0, 0.0);
            }
            Some(motion) if h.action != Action::Death => {
                h.set_motion(motion, true, &shared.default);
                *lock = None;
            }
            Some(_) => {}
        }
    }
}
