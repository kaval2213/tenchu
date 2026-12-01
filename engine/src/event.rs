//! Stage events: `STAGE<n>.ESD` lists conditions; two slots wait for one each, the met one plays
//! its scene and puts the next ones in the slots. The stage ends with the results or the game over.

use std::io;

use glam::Vec3;

use crate::area::Area;
use crate::camera;
use crate::edition::Edition;
use crate::human::{
    Action, HUMAN_G_BOSS, HUMAN_G_CIVILIAN, HUMAN_G_MASK, HUMAN_T_AYAME, HUMAN_T_AYAME_NPC,
    HUMAN_T_HIKONE, HUMAN_T_HIME, HUMAN_T_RIKIMARU, HUMAN_T_RIKIMARU_NPC, HUMAN_T_TONO, Human,
    SceneLock, Shared,
};
use crate::stage::Stage;
use crate::vol::invalid;

/// `script`, `next`, `human` of a record: none, the player.
const EVENT_NONE: u8 = 0xff;
/// A record of `STAGE<n>.ESD`.
pub(crate) const EVENT_SIZE: usize = 0x14;
/// The death events: checked with the player dead too.
const DEATH_IDS: [u8; 2] = [2, 3];
/// After these the slots are not checked again in the same tick: 1 — the results, 2 and 3 — the
/// death.
const END_IDS: [u8; 3] = [1, 2, 3];
/// Rikimaru's `next[0]` once Hikone's `Cond::Hp` is met.
const HIKONE_NEXT: u8 = 100;

#[derive(Clone, Debug)]
pub struct Event {
    pub id: u8,
    /// The scene it plays.
    pub script: Option<u8>,
    /// The events of the slots after this one.
    pub next: [Option<u8>; 2],
    /// The type of whose condition it is, `None` — the player.
    pub human: Option<i16>,
    pub cond: Cond,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cond {
    Always,
    /// x, y, z in thousands; of the player for the death events.
    Area {
        min: [i16; 3],
        max: [i16; 3],
    },
    /// All of these bits of `Human::flag_bits`.
    Flags(u16),
    /// The action, the player not striking; `None` — not an action's id, never met.
    Action(Option<Action>),
    Motion(i16),
    Hp(i16),
    /// The player within 2000 on each axis.
    Near,
    /// `Events::timer` up to this; never if negative.
    Timer(i16),
    /// Plays this XA, met at once.
    Call(i16),
    /// Never met.
    Other(u8),
}

impl Cond {
    fn parse(cond: u8, arg: i16, min: [i16; 3], max: [i16; 3]) -> Self {
        match cond {
            0 => Self::Always,
            1 => Self::Area { min, max },
            2 => Self::Flags(arg as u16),
            3 => Self::Action(Action::try_from(arg).ok()),
            4 => Self::Motion(arg),
            5 => Self::Hp(arg),
            6 => Self::Near,
            7 => Self::Timer(arg),
            8 => Self::Call(arg),
            other => Self::Other(other),
        }
    }
}

/// What ends the stage: the events, or the pause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Results,
    GameOver,
    /// From the pause.
    Quit,
}

/// In the original's order in RAM: what the results count (and the save keeps).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Tally {
    pub stealth_kills: i16,
    pub detections: i16,
    pub alert_kills: i16,
    pub civilian_kills: i16,
    pub bosses: i16,
    /// With the bosses.
    pub enemies: i16,
    /// Not saved.
    #[serde(skip)]
    pub civilians: i16,
}

impl Tally {
    /// The stage's bosses, enemies and civilians among `humans` (the player first), none killed or
    /// detected yet.
    pub fn new(humans: &[Human], stage: Stage, edition: Edition) -> Self {
        let mut t = Self::default();
        let ninken = crate::human::ninken(edition);
        for h in humans
            .iter()
            .filter(|h| (h.max_hp >= 0) && !h.player && (h.kind != ninken))
        {
            match h.kind & HUMAN_G_MASK {
                HUMAN_G_CIVILIAN => t.civilians += 1,
                HUMAN_G_BOSS => {
                    t.bosses += 1;
                    t.enemies += 1;
                }
                _ => t.enemies += 1,
            }
        }
        // The bosses that are not to be killed (Japan counts them): Ayame meets one in bukeya,
        // Rikimaru two.
        let uncounted = match stage {
            _ if edition.japan() => 0,
            Stage::Bukeya if humans[0].kind == HUMAN_T_AYAME => 1,
            Stage::Bukeya => 2,
            Stage::Cave | Stage::Temple => 1,
            _ => 0,
        };
        t.bosses -= uncounted;
        t.enemies -= uncounted;
        t
    }

    /// A kill by the player: of a civilian, or of one unaware (not armed, not hostile) — a stealth
    /// kill.
    pub fn kill(&mut self, victim: &Human) {
        if victim.kind & HUMAN_G_MASK == HUMAN_G_CIVILIAN {
            self.civilian_kills += 1;
        } else {
            self.kill_fighter(victim);
        }
    }

    /// A kill by the player that does not look at civilians.
    pub fn kill_fighter(&mut self, victim: &Human) {
        if !victim.wary() {
            self.stealth_kills += 1;
        } else {
            self.alert_kills += 1;
        }
    }

    /// Of the low bytes, as the save keeps them. A record without enemies is all 0.
    pub fn rank(&self, stage: Stage) -> Rank {
        let byte = |v: i16| i16::from(v as u8);
        if byte(self.bosses) + byte(self.enemies) == 0 {
            return Rank::default();
        }
        self.points(stage)
    }

    /// The rank of `edition`'s results: Japan's has no all-0 record — without enemies the points
    /// stay; its training counts no civilians.
    pub fn rank_in(&self, edition: Edition, stage: Stage) -> Rank {
        match (edition.japan(), stage) {
            (true, Stage::Tanren) => Tally {
                civilian_kills: 0,
                ..*self
            }
            .points(stage),
            (true, _) => self.points(stage),
            (false, _) => self.rank(stage),
        }
    }

    fn points(&self, stage: Stage) -> Rank {
        let byte = |v: i16| i16::from(v as u8);
        let n = byte(self.detections);
        let base = if n != 0 { 300 } else { 400 };
        let per = if stage == Stage::Tanren { 40 } else { 20 };
        let (stealth, alert, civilian, detections) = (
            byte(self.stealth_kills) * 20,
            byte(self.alert_kills) * 5,
            -(byte(self.civilian_kills) * 30),
            (base - n * per).max(0),
        );
        let sum = stealth + alert + civilian + detections;
        Rank {
            stealth,
            alert,
            civilian,
            detections,
            sum,
            rank: (sum.max(0) / 100).min(4),
        }
    }
}

/// The points of stealth kills, alert kills, civilian kills, detections, their sum, the rank 0..=4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rank {
    pub stealth: i16,
    pub alert: i16,
    pub civilian: i16,
    pub detections: i16,
    pub sum: i16,
    pub rank: i16,
}

/// What `Events::run` asks of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    /// The scene `script`, then `Events::resume`.
    Play(i16),
    End(Outcome),
}

#[derive(Clone, Debug, Default)]
pub struct Events {
    pub list: Vec<Event>,
    /// The index in `list` and whose it is (`Human::id`).
    pub slots: [Option<(usize, usize)>; 2],
    /// Ticks since the last event met; from −100 after the death's scenes.
    pub timer: i32,
    /// Waiting for the end of a scene.
    pub(crate) paused: Option<Paused>,
    /// Japan's rules.
    jp: bool,
}

/// Where `Events::run` stopped for a scene: the slot met, its event and character, the frame count
/// then; `dying` — inside its death branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Paused {
    slot: usize,
    event: usize,
    human: usize,
    frame: u32,
    dying: bool,
}

/// A respawn row of a stage: where the stage's start puts a character, and the cull the ones that
/// respawn.
#[derive(Clone, Debug)]
pub struct Respawn {
    /// The stage's index + 1 in the row; `None` — past the stages.
    pub stage: Option<Stage>,
    pub kind: RespawnKind,
    pub pos: Vec3,
    /// Radians.
    pub rot_y: f32,
    /// [`Human::ai_init`]'s.
    pub think: u16,
}

/// Who a `Respawn` row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RespawnKind {
    /// The player's lord.
    Master,
    /// The other playable one.
    Partner,
    Type(i16),
}

impl RespawnKind {
    pub fn from_id(id: i16) -> Self {
        match id {
            -2 => Self::Master,
            -1 => Self::Partner,
            kind => Self::Type(kind),
        }
    }
}

impl Respawn {
    /// The type of the row with `player` playing.
    pub fn kind_for(&self, player: i16) -> i16 {
        let rikimaru = player == HUMAN_T_RIKIMARU;
        match self.kind {
            RespawnKind::Partner if rikimaru => HUMAN_T_AYAME_NPC,
            RespawnKind::Partner => HUMAN_T_RIKIMARU_NPC,
            RespawnKind::Master if rikimaru => HUMAN_T_TONO,
            RespawnKind::Master => HUMAN_T_HIME,
            RespawnKind::Type(kind) => kind,
        }
    }
}

impl Events {
    /// `STAGE<n>.ESD`: records up to the word −1.
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        let mut list = Vec::new();
        for at in (0..).step_by(EVENT_SIZE) {
            let end = || invalid("no end of the events");
            if *data.get(at..at + 4).ok_or_else(end)? == [0xff; 4] {
                break;
            }
            let rec = data.get(at..at + EVENT_SIZE).ok_or_else(end)?;
            let i16_at = |i: usize| crate::tim::le16(rec, 6 + 2 * i).map(|v| v as i16);
            let some = |b: u8| (b != EVENT_NONE).then_some(b);
            list.push(Event {
                id: rec[0],
                script: some(rec[1]),
                next: [some(rec[2]), some(rec[3])],
                human: some(rec[4]).map(i16::from),
                cond: Cond::parse(
                    rec[5],
                    i16_at(0)?,
                    [i16_at(1)?, i16_at(3)?, i16_at(5)?],
                    [i16_at(2)?, i16_at(4)?, i16_at(6)?],
                ),
            });
        }
        Ok(Self {
            list,
            ..Self::default()
        })
    }

    /// The first event in slot 0, none in slot 1; Japan runs them at once (what it asks of the game
    /// is for its first tick).
    pub fn start(&mut self, humans: &mut [Human], area: &Area, shared: &mut Shared) -> Option<Run> {
        self.jp = shared.tables.edition.japan();
        self.timer = 0;
        self.set(0, Some(0), humans);
        self.slots[1] = None;
        if self.jp {
            return self.run(humans, area, shared);
        }
        None
    }

    /// The first event `id` in `slot` with its character; none if `id` is `None`, or its character
    /// is missing or lies dead, or (but in Japan) a death event's has no life.
    pub fn set(&mut self, slot: usize, id: Option<u8>, humans: &[Human]) {
        self.slots[slot] = None;
        let Some(id) = id else {
            return;
        };
        let Some(i) = self.list.iter().position(|e| e.id == id) else {
            return;
        };
        let human = match self.list[i].human {
            None => Some(0),
            Some(kind) => humans.iter().position(|h| h.kind == kind),
        };
        let Some(human) = human else {
            return;
        };
        let h = &humans[human];
        if ((h.action == Action::Death) && (h.motion.loops == -1))
            || (!self.jp && DEATH_IDS.contains(&id) && (h.hp <= 0))
        {
            return;
        }
        self.slots[slot] = Some((i, human));
    }

    /// At the start of a tick: a met event plays its scene (`Run::Play`, then `resume`) and sets
    /// the slots; the results (also after a death event met by its own condition, as in the
    /// original) or the game over end the stage. The player dead, the death events (2, 3) play once
    /// its motion is past frame 30; with none left, the game is over once `timer` (from −100 after
    /// them) counts up to 0 while the motion has looped. Japan's death events play at once, the
    /// game is over as soon as the motion has looped.
    pub fn run(&mut self, humans: &mut [Human], area: &Area, shared: &mut Shared) -> Option<Run> {
        if humans[0].action == Action::Death {
            let motion = &humans[0].motion;
            if self.jp && (self.slots == [None, None]) {
                return (motion.loops != 0).then_some(Run::End(Outcome::GameOver));
            }
            if !self.jp && (motion.loops == 0) && (motion.frame < 30) {
                return None;
            }
            if self.slots == [None, None] {
                if motion.loops != 0 {
                    self.timer += 1;
                }
                return (self.timer >= 0).then_some(Run::End(Outcome::GameOver));
            }
            self.set(0, Some(DEATH_IDS[0]), humans);
            self.set(1, Some(DEATH_IDS[1]), humans);
            humans[0].action = Action::Pose;
            let run = self.check(0, humans, shared);
            return self.dying(run, humans, area, shared);
        }
        self.check(0, humans, shared)
    }

    /// A scene asked for by `run` or `resume` has not been resumed after yet.
    pub fn paused(&self) -> bool {
        self.paused.is_some()
    }

    /// After the scene `run` asked for: `played` — it played.
    pub fn resume(
        &mut self,
        played: bool,
        humans: &mut [Human],
        area: &Area,
        shared: &mut Shared,
    ) -> Option<Run> {
        let paused = self.paused.take().expect("a scene was asked for");
        let run = if played {
            self.met(paused, humans, shared)
        } else {
            self.slots[paused.slot] = None;
            self.check(paused.slot + 1, humans, shared)
        };
        if paused.dying {
            return self.dying(run, humans, area, shared);
        }
        run
    }

    /// The death branch of `run` after its own check gave `run`: any end is the game over (Japan's
    /// keeps the slots and goes on); else the death's scenes are over.
    fn dying(
        &mut self,
        run: Option<Run>,
        humans: &mut [Human],
        area: &Area,
        shared: &mut Shared,
    ) -> Option<Run> {
        match run {
            Some(Run::Play(script)) => {
                self.paused.as_mut().expect("paused for the scene").dying = true;
                return Some(Run::Play(script));
            }
            Some(Run::End(_)) if self.jp => {}
            Some(Run::End(_)) => return Some(Run::End(Outcome::GameOver)),
            None if self.jp => self.slots = [None, None],
            None => self.after_death(humans, area, shared),
        }
        shared.scene_lock = SceneLock::Death;
        humans[0].action = Action::Death;
        None
    }

    /// The death's scenes over: no slots, the timer from −100, a preset camera but on the track.
    fn after_death(&mut self, humans: &[Human], area: &Area, shared: &mut Shared) {
        self.timer = -100;
        self.slots = [None, None];
        if shared.camera.mode != camera::Mode::Track {
            let probe = &mut shared.probe;
            shared
                .camera
                .to_preset(&humans[0], area, probe, &mut shared.rand);
        }
    }

    /// The slots' conditions from `from` (0 — a new `run`, which counts the timer), `run` but its
    /// death branch. Japan checks the others' with the player dead too, its death events by their
    /// own character.
    fn check(&mut self, from: usize, humans: &[Human], shared: &mut Shared) -> Option<Run> {
        if from == 0 {
            self.timer += 1;
        }
        for slot in from..self.slots.len() {
            let Some((i, human)) = self.slots[slot] else {
                continue;
            };
            let e = &self.list[i];
            let death = DEATH_IDS.contains(&e.id);
            let player = &humans[0];
            if !self.jp && !death && (player.hp == 0) {
                continue;
            }
            let h = &humans[human];
            let thousands = |p: Vec3| [p.x, p.y, p.z].map(|c| (c as i32 / 1000) as i16);
            let met = match e.cond {
                Cond::Area { min, max } => {
                    let at = thousands(if death && !self.jp { player.pos } else { h.pos });
                    (0..3).all(|k| (min[k]..=max[k]).contains(&at[k]))
                }
                Cond::Always => true,
                Cond::Flags(bits) => h.flag_bits() & bits == bits,
                Cond::Action(action) => {
                    (self.jp || (player.action != Action::Strike)) && (action == Some(h.action))
                }
                Cond::Motion(id) => h.motion.id.unwrap_or(-1) == id,
                Cond::Hp(hp) => h.hp <= hp,
                Cond::Near => {
                    let d = (player.pos.as_ivec3() - h.pos.as_ivec3()).abs();
                    d.max_element() <= 2000
                }
                Cond::Timer(t) => (t >= 0) && (self.timer >= i32::from(t)),
                Cond::Call(xa) => {
                    shared.sound.play_xa(xa);
                    true
                }
                Cond::Other(_) => false,
            };
            if !met {
                continue;
            }
            let paused = Paused {
                slot,
                event: i,
                human,
                frame: shared.frame,
                dying: false,
            };
            if let Some(script) = e.script {
                let mut script = i16::from(script);
                if (script == 0) && (shared.stage == Stage::Tanren) {
                    script = 5 - shared.tally.rank(shared.stage).rank;
                }
                self.paused = Some(paused);
                return Some(Run::Play(script));
            }
            return self.met(paused, humans, shared);
        }
        None
    }

    /// After an event met and its scene: the slots of its `next`; the stage ends at one of
    /// `END_IDS`, else the slots are checked anew (but in Japan). The ticks of the scene do not
    /// count to the stage's.
    fn met(&mut self, paused: Paused, humans: &[Human], shared: &mut Shared) -> Option<Run> {
        let Paused {
            event: i, human, ..
        } = paused;
        if !self.jp
            && (humans[0].kind == HUMAN_T_RIKIMARU)
            && matches!(self.list[i].cond, Cond::Hp(_))
            && (humans[human].kind == HUMAN_T_HIKONE)
        {
            self.list[i].next[0] = Some(HIKONE_NEXT);
        }
        let e = &self.list[i];
        let (id, next) = (e.id, e.next);
        self.timer = 0;
        shared.frame = paused.frame;
        self.set(0, next[0], humans);
        self.set(1, next[1], humans);
        if END_IDS.contains(&id) {
            return Some(Run::End(Outcome::Results));
        }
        if self.jp {
            return None;
        }
        self.check(0, humans, shared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Points by kind, the sum, the rank; detections cost double in the training.
    #[test]
    fn rank_is_rank_calc() {
        let t = |stealth_kills, alert_kills, civilian_kills, detections| Tally {
            stealth_kills,
            alert_kills,
            civilian_kills,
            detections,
            enemies: 10,
            ..Tally::default()
        };
        let rank = |t: Tally, stage| {
            let r = t.rank(stage);
            [r.stealth, r.alert, r.civilian, r.detections, r.sum, r.rank]
        };
        assert_eq!(
            rank(t(5, 4, 1, 0), Stage::Akindo),
            [100, 20, -30, 400, 490, 4]
        );
        assert_eq!(rank(t(1, 0, 0, 1), Stage::Akindo), [20, 0, 0, 280, 300, 3]);
        assert_eq!(rank(t(1, 0, 0, 1), Stage::Tanren), [20, 0, 0, 260, 280, 2]);
        assert_eq!(rank(t(0, 0, 0, 3), Stage::Akindo), [0, 0, 0, 240, 240, 2]);
        assert_eq!(
            rank(t(0, 1, 10, 20), Stage::Akindo),
            [0, 5, -300, 0, -295, 0]
        );
        assert_eq!(
            rank(t(100, 0, 0, 0), Stage::Akindo),
            [2000, 0, 0, 400, 2400, 4]
        );
        let empty = Tally {
            enemies: 0,
            ..t(5, 4, 1, 0)
        };
        assert_eq!(rank(empty, Stage::Akindo), [0; 6]);
        let japan = empty.rank_in(Edition::Jp, Stage::Akindo);
        assert_eq!((japan.sum, japan.rank), (490, 4));
    }

    /// The training's event 15 plays scene 0 as `5 − rank`: one per rank, the best first.
    #[test]
    fn the_training_plays_the_scene_of_its_rank() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut game = crate::Game::new(
            &crate::data::tests::data(),
            &crate::save::tests::save(Stage::Tanren, 0),
            0,
        )
        .unwrap();
        let i = game.events.list.iter().position(|e| e.id == 15).unwrap();
        assert_eq!(game.events.list[i].script, Some(0));
        game.events.list[i].cond = Cond::Always;
        // 20 detections in the training leave no points for them.
        for (stealth_kills, script) in [(0, 5), (11, 3), (25, 1)] {
            game.events.slots = [Some((i, 0)), None];
            game.events.paused = None;
            game.shared.tally = Tally {
                stealth_kills,
                detections: 20,
                enemies: 1,
                ..Tally::default()
            };
            let run = game
                .events
                .run(&mut game.humans, &game.stage.area, &mut game.shared);
            assert_eq!(run, Some(Run::Play(script)), "{stealth_kills}");
        }
    }

    /// In bukeya: Hikone's `Cond::Hp` (its type in `STAGE11.ESD`) met with Rikimaru playing sets
    /// the next event to `HIKONE_NEXT`.
    #[test]
    fn hikone_hp_sets_rikimaru_next() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        if !data.edition().stages().contains(&Stage::Bukeya) {
            return;
        }
        let save = crate::save::tests::save(Stage::Bukeya, 0);
        let mut game = crate::Game::new(&data, &save, 0).unwrap();
        assert_eq!(game.humans[0].kind, HUMAN_T_RIKIMARU);
        let i = game
            .events
            .list
            .iter()
            .position(|e| matches!(e.cond, Cond::Hp(_)))
            .unwrap();
        let e = &mut game.events.list[i];
        assert_eq!(e.human, Some(HUMAN_T_HIKONE));
        e.script = None;
        let (id, Cond::Hp(hp)) = (e.id, e.cond) else {
            unreachable!("found by its condition")
        };
        game.events.set(0, Some(id), &game.humans);
        let (_, human) = game.events.slots[0].expect("HIKONE on the stage");
        game.humans[human].hp = hp;
        game.events
            .run(&mut game.humans, &game.stage.area, &mut game.shared);
        assert_eq!(game.events.list[i].next[0], Some(HIKONE_NEXT));
    }

    /// `STAGE1.ESD`: from the music (0) through the opening scene (10) to Echigoya's death (12,
    /// Japan's 5) and the results (1).
    #[test]
    fn akindo_events_parse() {
        if crate::data::tests::no_data() {
            return;
        }
        let data = crate::data::tests::data();
        let mut vol = crate::vol::tests::vol();
        let events = Events::parse(&vol.read(r"ANIM\STAGE1.ESD").unwrap()).unwrap();
        let ids: Vec<_> = events.list.iter().map(|e| e.id).collect();
        let (expected, at, script, next, min, max): (&[u8], _, _, _, _, _) =
            if data.edition().japan() {
                (&[0, 9, 10, 11, 5, 2, 1], 2, 0, 11, [0, -1, 0], [6, 0, 17])
            } else {
                (
                    &[0, 9, 10, 11, 5, 2, 6, 7, 8, 12, 3, 1],
                    7,
                    150,
                    8,
                    [-38, -2, 3],
                    [-30, 0, 8],
                )
            };
        assert_eq!(ids, expected);
        let e = &events.list[at];
        assert_eq!(
            (e.script, e.next, e.cond),
            (Some(script), [Some(next), None], Cond::Area { min, max })
        );
    }
}
