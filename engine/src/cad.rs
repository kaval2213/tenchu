//! Stage scenes: `STAGE<n><c>.CAD` lists each scene's commands up to a
//! wait; a scene holds the characters and moves the camera while the world plays on without the
//! pad.

use std::io;

use glam::{IVec2, IVec3, Vec2, Vec3, Vec3Swizzles};

use crate::area::Area;
use crate::camera;
use crate::edition::{Edition, Video};
use crate::human::ai::{rcos, rsin};
use crate::human::scene::Lock;
use crate::human::{
    Action, Buttons, HUMAN_T_S2, Human, MOTION_ARMED, MOTION_DEATH, SceneLock, Shared, units,
};
use crate::sound::SE_BOSS_DEATH;
use crate::vol::invalid;

const CAD_SCRIPT: i16 = 0;
pub(crate) const CAD_WAIT: i16 = 1;
const CAD_HUMAN: i16 = 2;
const CAD_MOTION: i16 = 3;
const CAD_CAMERA: i16 = 4;
const CAD_LOOK: i16 = 5;
const CAD_ORBIT: i16 = 6;
const CAD_EFFECT: i16 = 7;
pub(crate) const CAD_TEXT: i16 = 8;
/// The record type of the end.
const CAD_END: i16 = -1;
/// A record of a `.CAD`.
pub(crate) const CAD_SIZE: usize = 0xc;
/// The original's wait of 60 fields after a scene with sound, in ticks of 2 fields.
const HOLD: u8 = 30;

/// `CAD_CAMERA`'s `arg`: round [`Scenes::human`] (+0..=3 — by quarter turns), at a point, above
/// one.
const CAD_CAM_AROUND: i16 = 0;
const CAD_CAM_POS: i16 = 4;
const CAD_CAM_HUMAN: i16 = 5;
/// `CAD_LOOK`'s `arg`; any other — above one.
const CAD_LOOK_POS: i16 = 0;
/// `CAD_EFFECT`'s `arg`.
const CAD_FX_BLOOD: i16 = 1;
const CAD_FX_FLASH: i16 = 3;
/// [`Scenes::orbit_speed`] without one given.
const ORBIT_SPEED: [i16; 2] = [24, 20];
/// The eye or the target above one: from its feet up its height less this.
const ABOVE: f32 = 300.0;
/// The bars from this far above and below the middle of the canvas to its edges, of this grey (of
/// 255); the line from this far below the middle, centred.
pub const BAR_FROM_MIDDLE: [f32; 2] = [106.0, 90.0];
pub const BAR_GREY: u8 = 1;
pub const TEXT_Y: [i32; 2] = [108, 92];

/// One record of a scene.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// `CAD_SCRIPT`: scene `id` opens with XA `xa` (over 0; −1 met inside a scene stops the XA).
    Script { id: i16, xa: i16 },
    /// `CAD_WAIT`: the scene's tick its next commands run at.
    Wait(i16),
    /// `CAD_WAIT` 0: the scene's end.
    End,
    /// `CAD_HUMAN`: the character of type `kind` shown, and put at a place turned by radians.
    Human {
        kind: i16,
        place: Option<(IVec3, f32)>,
    },
    /// `CAD_MOTION` for the character of type `kind`: `None` — held frozen; else the motion, held
    /// until it has played `loops` times, then `then` (`None` — stands).
    Motion {
        kind: i16,
        motion: Option<i16>,
        loops: i16,
        then: Option<i16>,
    },
    /// `CAD_CAMERA` `CAD_CAM_AROUND`: the eye `dist` from [`Scenes::human`], `quarter` turns from
    /// the way it faces.
    Around { quarter: i16, dist: i16 },
    /// `CAD_CAMERA` at a point or above one (who becomes [`Scenes::human`], if found).
    Eye(Point),
    /// `CAD_LOOK`: the target at a point or above one (who becomes [`Scenes::human`]; the scene
    /// breaks off without one).
    Look(Point),
    /// `CAD_ORBIT`, its speed a tick.
    Orbit { orbit: Orbit, speed: i16 },
    /// `CAD_EFFECT` `CAD_FX_BLOOD`: `n` drops.
    Blood { at: IVec3, n: i16 },
    /// `CAD_EFFECT` `CAD_FX_FLASH`.
    Flash([u8; 3]),
    /// `CAD_TEXT`: the line shown, empty — none.
    Text(Vec<u8>),
    /// Any other: nothing.
    Other,
}

/// Where `CAD_CAMERA` and `CAD_LOOK` put the eye or the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    Pos(IVec3),
    /// Above the character of this type.
    Human(i16),
}

/// How the camera moves each tick of a scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orbit {
    Stop,
    /// As out of a scene.
    Follow,
    /// Round the target.
    Left,
    Right,
    Up,
    Down,
    /// Closer to the target.
    In,
    Out,
    /// The target above [`Scenes::human`].
    LookHuman,
    /// Stands, like `Stop`.
    Other(i16),
}

impl From<i16> for Orbit {
    fn from(n: i16) -> Self {
        match n {
            0 => Self::Stop,
            1 => Self::Follow,
            2 => Self::Left,
            3 => Self::Right,
            4 => Self::Up,
            5 => Self::Down,
            6 => Self::In,
            7 => Self::Out,
            8 => Self::LookHuman,
            n => Self::Other(n),
        }
    }
}

/// The records of a `.CAD` up to the type −1 (`STAGE13R.CAD`'s end is only its `type`): `type`,
/// `arg`, `pos`, `xa`.
pub(crate) fn records(data: &[u8]) -> io::Result<Vec<[i16; 6]>> {
    let mut list = Vec::new();
    for at in (0..).step_by(CAD_SIZE) {
        let s16 = |i: usize| crate::tim::le16(data, at + 2 * i).map(|v| v as i16);
        if s16(0)? == CAD_END {
            break;
        }
        list.push([s16(0)?, s16(1)?, s16(2)?, s16(3)?, s16(4)?, s16(5)?]);
    }
    Ok(list)
}

/// `CAD_TEXT`'s line: at `at` in the file, up to its 0.
pub(crate) fn line(data: &[u8], at: i16) -> io::Result<Vec<u8>> {
    let line = usize::try_from(at).ok().and_then(|a| data.get(a..));
    let len = line.and_then(|l| l.iter().position(|&b| b == 0));
    match (line, len) {
        (Some(line), Some(len)) => Ok(line[..len].to_vec()),
        _ => Err(invalid(format!("no line at {at}"))),
    }
}

/// The scenes and the state of the one playing; the orbit stays from one scene to the next.
#[derive(Clone, Debug)]
pub struct Scenes {
    pub list: Vec<Command>,
    /// The index in `list`.
    pub cur: usize,
    /// Ticks since the scene started.
    pub wait: i16,
    /// Whom the camera goes round (`Human::id`).
    pub human: usize,
    pub orbit: Orbit,
    pub orbit_speed: i16,
    /// The line shown, empty — none.
    pub text: Vec<u8>,
    pub playing: bool,
    /// The scene's XA.
    xa: Option<i16>,
    /// The ticks of `HOLD` left after the scene's end: the game stands still, then
    /// [`Scenes::after`].
    pub hold: u8,
}

impl Scenes {
    /// The records up to the type −1; at PAL a scene's waits from 30 to 25 ticks a second, each
    /// after the one before it.
    pub fn parse(data: &[u8], video: Video) -> io::Result<Self> {
        let mut list = Vec::new();
        let mut t = 0;
        for [kind, arg, x, y, z, xa] in records(data)? {
            let pos = |scale: i32| IVec3::new(x.into(), y.into(), z.into()) * scale;
            list.push(match kind {
                CAD_SCRIPT => {
                    t = 0;
                    Command::Script { id: arg, xa }
                }
                CAD_WAIT if (arg > 0) && (video == Video::Pal) => {
                    t = ((i32::from(arg) * 25 / 30) as i16).max(t + 1);
                    Command::Wait(t)
                }
                CAD_WAIT if arg == 0 => Command::End,
                CAD_WAIT => Command::Wait(arg),
                CAD_HUMAN => Command::Human {
                    kind: arg,
                    place: (xa != -1).then(|| (pos(1000), crate::angle(xa.into()))),
                },
                CAD_MOTION => Command::Motion {
                    kind: arg,
                    motion: (x != -1).then_some(x),
                    loops: if y > 0 { y } else { i16::MAX },
                    then: match z {
                        -1 => None,
                        0 => Some(MOTION_ARMED),
                        then => Some(then),
                    },
                },
                CAD_CAMERA => match arg {
                    CAD_CAM_AROUND..CAD_CAM_POS => Command::Around {
                        quarter: arg - CAD_CAM_AROUND,
                        dist: if xa != 0 { xa } else { 3000 },
                    },
                    CAD_CAM_POS => Command::Eye(Point::Pos(pos(1000))),
                    CAD_CAM_HUMAN => Command::Eye(Point::Human(xa)),
                    _ => Command::Other,
                },
                CAD_LOOK if arg == CAD_LOOK_POS => Command::Look(Point::Pos(pos(1000))),
                CAD_LOOK => Command::Look(Point::Human(xa)),
                CAD_ORBIT => Command::Orbit {
                    orbit: arg.into(),
                    speed: match xa {
                        0 => video.of(ORBIT_SPEED),
                        xa => video.pick((i32::from(xa) * 30 / 25) as i16, xa),
                    },
                },
                CAD_EFFECT if arg == CAD_FX_BLOOD => Command::Blood { at: pos(10), n: xa },
                CAD_EFFECT if arg == CAD_FX_FLASH => Command::Flash([x, y, z].map(|v| v as u8)),
                CAD_TEXT if arg == -1 => Command::Text(Vec::new()),
                CAD_TEXT => Command::Text(line(data, arg)?),
                _ => Command::Other,
            });
        }
        Ok(Self {
            list,
            cur: 0,
            wait: 0,
            human: 0,
            orbit: Orbit::Stop,
            orbit_speed: video.of(ORBIT_SPEED),
            text: Vec::new(),
            playing: false,
            xa: None,
            hold: 0,
        })
    }

    /// The tick of the wait the scene stands at.
    fn until(&self) -> i16 {
        let Command::Wait(until) = self.list[self.cur] else {
            unreachable!("`run` stops at a wait");
        };
        until
    }

    /// A scene up to its ticks: the living stop, the commands up to the first wait run, the scene
    /// holds the characters; false — no such scene, or it broke off or ended at once.
    pub fn play(
        &mut self,
        script: i16,
        humans: &mut [Human],
        area: &Area,
        shared: &mut Shared,
    ) -> bool {
        let Some((start, xa)) = (self.list.iter().enumerate()).find_map(|(i, c)| match *c {
            Command::Script { id, xa } if id == script => Some((i, xa)),
            _ => None,
        }) else {
            return false;
        };
        shared.locks = Default::default();
        self.xa = (xa > 0).then_some(xa);
        self.cur = start + 1;
        self.human = 0;
        self.text.clear();
        for h in humans.iter_mut() {
            h.scene_stop(shared);
        }
        if !self.run(humans, area, shared) {
            return false;
        }
        if shared.scene_lock != SceneLock::Death {
            shared.scene_lock = SceneLock::Scene;
        }
        shared.locked = true;
        humans[0].look_at = None;
        shared.vibration.vibrate(0, 0, 0);
        shared.vibration.update();
        // The original then waits for the XA to start, but the status it waits on has just been
        // zeroed: it never waits.
        if let Some(xa) = self.xa {
            shared.sound.play_xa(xa);
        }
        self.wait = 0;
        self.playing = true;
        true
    }

    /// The commands up to the next wait; false — broken off (one missing, or no lock free), or the
    /// scene is over.
    fn run(&mut self, humans: &mut [Human], area: &Area, shared: &mut Shared) -> bool {
        let find = |humans: &[Human], kind: i16| humans.iter().position(|h| h.kind == kind);
        loop {
            match self.list[self.cur].clone() {
                Command::Wait(_) => return true,
                Command::End => return false,
                Command::Script { xa: -1, .. } => shared.sound.xa_stop(),
                Command::Script { .. } | Command::Other => {}
                Command::Human { kind, place } => {
                    let Some(i) = find(humans, kind) else {
                        return false;
                    };
                    let player_y = humans[0].pos.y;
                    let h = &mut humans[i];
                    h.scene_show(shared);
                    if let Some((pos, rot)) = place {
                        h.scene_place(pos, rot, player_y, area, &mut shared.probe);
                    }
                }
                Command::Motion {
                    kind,
                    motion,
                    loops,
                    then,
                } => {
                    let Some(i) = find(humans, kind) else {
                        return false;
                    };
                    if !Self::motion(motion, loops, then, i, &mut humans[i], shared) {
                        return false;
                    }
                }
                Command::Around { quarter, dist } => {
                    let h = &humans[self.human];
                    let v = offset(units(h.rot.y) + (i32::from(quarter) << 10), dist);
                    shared.camera.eye = above(h) + Vec3::new(v.x as f32, 0.0, v.y as f32);
                }
                Command::Eye(Point::Pos(pos)) => shared.camera.eye = pos.as_vec3(),
                Command::Eye(Point::Human(kind)) => {
                    if let Some(i) = find(humans, kind) {
                        shared.camera.eye = above(&humans[i]);
                        self.human = i;
                    }
                }
                Command::Look(Point::Pos(pos)) => shared.camera.target = pos.as_vec3(),
                Command::Look(Point::Human(kind)) => {
                    let Some(i) = find(humans, kind) else {
                        return false;
                    };
                    shared.camera.target = above(&humans[i]);
                    self.human = i;
                }
                Command::Orbit { orbit, speed } => (self.orbit, self.orbit_speed) = (orbit, speed),
                Command::Blood { at, n } => {
                    shared
                        .effects
                        .blood(at, n, 30, area, &mut shared.probe, &mut shared.rand)
                }
                Command::Flash(color) => shared.effects.flash(color, shared.frame),
                Command::Text(line) => self.text = line,
            }
            self.cur += 1;
        }
    }

    /// [`Command::Motion`] for `h` (character `i`). False — dead for a motion not of the dead, or
    /// no lock free.
    fn motion(
        motion: Option<i16>,
        loops: i16,
        then: Option<i16>,
        i: usize,
        h: &mut Human,
        shared: &mut Shared,
    ) -> bool {
        let Some(motion) = motion else {
            h.scene_hold(shared);
            return true;
        };
        // Only `Action::Hit` and `Action::Death` go on with one dead; EU's `Death` takes the life.
        let action = Action::of(motion);
        if (h.action == Action::Death) && !matches!(action, Some(Action::Hit | Action::Death)) {
            return false;
        }
        if (shared.tables.edition == Edition::Eu) && (h.hp > 0) && (action == Some(Action::Death)) {
            h.hp = 0;
            shared.hud.show(h);
        }
        let slot = (shared.locks.iter())
            .position(|l| l.is_some_and(|l| l.human == i))
            .or_else(|| shared.locks.iter().position(Option::is_none));
        let Some(slot) = slot else {
            return false;
        };
        h.scene_motion(motion, shared);
        shared.locks[slot] = Some(Lock {
            human: i,
            loops,
            motion: then,
        });
        if (h.kind == HUMAN_T_S2) && (motion == MOTION_DEATH) {
            shared.sound.se_3d(SE_BOSS_DEATH, None, &shared.camera);
        }
        true
    }

    /// The camera of a scene's tick by `orbit`, `orbit_speed` a tick. The orbit is float: the
    /// original's square root and `>> 12` round down each tick and close the eye in on the target.
    pub fn camera(&self, humans: &[Human], area: &Area, shared: &mut Shared) {
        let camera = &mut shared.camera;
        let speed = self.orbit_speed;
        let (turn_by, dist_by) = match self.orbit {
            Orbit::Follow => {
                camera.update(
                    &humans[0],
                    Buttons::empty(),
                    Vec2::ZERO,
                    area,
                    &mut shared.probe,
                    &shared.tables.edge_dirs,
                );
                return;
            }
            Orbit::Left => (speed, 0),
            Orbit::Right => (-speed, 0),
            Orbit::In => (0, -speed),
            Orbit::Out => (0, speed),
            Orbit::Up => {
                camera.eye.y -= f32::from(speed);
                return;
            }
            Orbit::Down => {
                camera.eye.y += f32::from(speed);
                return;
            }
            Orbit::LookHuman => {
                camera.target = above(&humans[self.human]);
                return;
            }
            Orbit::Stop | Orbit::Other(_) => return,
        };
        let target = camera.target.xz();
        let d = camera.eye.xz() - target;
        let turn = (-d.x).atan2(-d.y) + crate::angle(turn_by.into());
        let v = -Vec2::new(turn.sin(), turn.cos()) * (d.length() + f32::from(dist_by));
        (camera.eye.x, camera.eye.z) = (target + v).into();
    }

    /// After the world: the held whose motions are over let go (`human::scene::release`), then the
    /// scene's tick counts and its next commands run once their wait is over. False — the scene is
    /// over.
    pub fn next(&mut self, humans: &mut [Human], area: &Area, shared: &mut Shared) -> bool {
        crate::human::scene::release(humans, shared);
        self.wait += 1;
        if self.wait < self.until() {
            return true;
        }
        self.cur += 1;
        self.run(humans, area, shared)
    }

    /// The end of a scene: the camera follows, the held stand; after a scene with sound the game
    /// holds still first.
    pub fn end(&mut self, humans: &mut [Human], shared: &mut Shared) {
        self.playing = false;
        if shared.scene_lock != SceneLock::Death {
            shared.scene_lock = SceneLock::Free;
        }
        shared.locked = false;
        shared.camera.set_mode(camera::Mode::Follow, &humans[0]);
        for l in shared.locks.into_iter().flatten() {
            humans[l.human].scene_stance(shared);
        }
        match self.xa {
            Some(_) => self.hold = HOLD,
            None => self.after(shared),
        }
    }

    /// The end of a scene after `HOLD`: the XA stops, the pad stops shaking.
    pub fn after(&mut self, shared: &mut Shared) {
        shared.sound.xa_stop();
        shared.vibration.vibrate(0, 0, 0);
        shared.vibration.update();
        shared.vibration.update();
    }
}

/// The eye or the target above `h`.
fn above(h: &Human) -> Vec3 {
    h.pos - Vec3::Y * (f32::from(h.height) - ABOVE)
}

/// `dist` ahead of the way `turn` (units) faces, on x and z, in the original's 4096ths.
fn offset(turn: i32, dist: i16) -> IVec2 {
    let (s, c) = (-rsin(turn), -rcos(turn));
    (IVec2::new(s, c) * i32::from(dist)) >> 12
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::Stage;

    /// Each scene of the English `STAGE<n>R.CAD` (Japan's `STAGE0R`..`9R`): a script, its waits
    /// after one another (at PAL), its end.
    #[test]
    fn scenes_parse_with_rising_waits() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = crate::vol::tests::vol();
        let video = vol.edition().video();
        let files = if vol.edition().japan() { 0..=9 } else { 1..=11 };
        for n in files {
            let path = format!(r"ANIM\STAGE{n}R.CAD");
            let scenes = Scenes::parse(&vol.read(&path).unwrap(), video).unwrap();
            assert!(matches!(scenes.list[0], Command::Script { .. }), "{path}");
            let mut last = 0;
            for (i, c) in scenes.list.iter().enumerate() {
                let next = scenes.list.get(i + 1);
                match *c {
                    Command::Script { .. } => last = 0,
                    Command::End => {
                        assert!(
                            matches!(next, None | Some(Command::Script { .. })),
                            "{path} #{i}"
                        )
                    }
                    Command::Wait(until) => {
                        // NTSC's waits stand as in the file: `STAGE2R.CAD` USA has 150 then 140.
                        assert!((until > last) || (video == Video::Ntsc), "{path} #{i}");
                        last = until;
                    }
                    _ => {}
                }
            }
            assert_eq!(scenes.list.last(), Some(&Command::End), "{path}");
        }
    }

    /// Scene 150 of akindo (`STAGE1R.CAD`): its first wait, 25 at 30 a second, is 20 at PAL; its
    /// first line. Japan's first scene there is 0, its wait 15, its line Shift-JIS.
    #[test]
    fn akindo_scene_150_reads() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = crate::vol::tests::vol();
        let video = vol.edition().video();
        let japan = vol.edition().japan();
        let (script, xa, first_wait) = if japan {
            (0, 12, 15)
        } else {
            (150, 83, video.pick(20, 25))
        };
        let scenes = Scenes::parse(&vol.read(r"ANIM\STAGE1R.CAD").unwrap(), video).unwrap();
        let start = (scenes.list.iter())
            .position(|c| matches!(*c, Command::Script { id, .. } if id == script))
            .unwrap();
        assert_eq!(scenes.list[start], Command::Script { id: script, xa });
        let wait = scenes.list[start..].iter().find_map(|c| match c {
            Command::Wait(until) => Some(*until),
            _ => None,
        });
        assert_eq!(wait, Some(first_wait));
        let text = scenes.list[start..].iter().find_map(|c| match c {
            Command::Text(line) => Some(line),
            _ => None,
        });
        assert!(text.is_some_and(|t| (t.is_ascii() != japan) && !t.is_empty()));
    }

    /// A scene's motion of death takes the life of a living one at EU only (the HUD shows it).
    #[test]
    fn a_scene_s_death_takes_the_life_at_eu() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut game = crate::Game::new(
            &crate::data::tests::data(),
            &crate::save::tests::save(Stage::Akindo, 2),
            0,
        )
        .unwrap();
        let h = &mut game.humans[1];
        h.hp = 5;
        assert_ne!(h.action, Action::Death);
        assert!(Scenes::motion(
            Some(MOTION_DEATH),
            1,
            None,
            1,
            h,
            &mut game.shared
        ));
        let hp = match game.shared.tables.edition {
            Edition::Eu => 0,
            Edition::Us | Edition::Jp | Edition::Jp1 => 5,
        };
        assert_eq!(h.hp, hp);
    }
}
