//! MAIN's tables for characters, read from `MAIN.EXE`.

use std::io;

use glam::IVec3;

use super::{Buttons, PadCmd};
use crate::edition::{Edition, Video};
use crate::event::RespawnKind;
use crate::exe::Exe;
use crate::motion::MotionEntry;
use crate::vol::invalid;

const PAD_COMBO_END: u16 = 0xffff;

/// The parameters a character of this type starts with.
#[derive(Debug)]
pub struct HumanType {
    pub kind: i16,
    /// A `WEAPON_*`.
    pub weapon: i16,
    /// Turn per tick, in angle units.
    pub turn: i16,
    pub hp: i16,
    pub radius: i16,
    pub height: i16,
    pub motions: Vec<MotionEntry>,
    /// The model is `HUMAN\<name>.MAD`.
    pub name: String,
}

/// Buttons from the newest press to the oldest, as the pad's history keeps them.
#[derive(Debug, PartialEq, Eq)]
pub struct Combo {
    pub id: Option<PadCmd>,
    pub keys: Vec<Buttons>,
}

/// A strike of the animation `motion`; frames already at 25 per second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HumanAttack {
    /// The animation's number.
    pub motion: i16,
    pub damage: i16,
    /// The weapon's boxes from this frame.
    pub hit_on: i16,
    /// The boxes off; before it the weapons clash.
    pub hit_off: i16,
    /// The next strike of a series within ±3 of this frame (`attack_end_at`).
    pub frame: i16,
    /// Turning to `look_at` until this frame.
    pub turn_end: i16,
    /// The weapon's trail from this frame.
    pub fx_on: i16,
    pub fx_off: i16,
}

/// The box a weapon strikes with and the ends of its trail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeaponHit {
    /// A `WEAPON_*`.
    pub weapon: i16,
    /// The centre on the part holding it.
    pub ofs: IVec3,
    /// The half size on every axis.
    pub size: i16,
    /// The ends of its trail on the part.
    pub ends: [IVec3; 2],
}

/// A key of a silent kill's scene, played by the victim (`MOTION_KILLED_*`); frames at 25 per
/// second, rising.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeqKey {
    pub frame: i16,
    pub event: SeqEvent,
}

/// The key's type with its arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeqEvent {
    /// The player's sound.
    SePlayer(i16),
    /// The victim's sound.
    Se(i16),
    /// The pad's vibration.
    Vibrate { rise: i16, fall: i16 },
    /// Blood on the key's frame.
    Blood(Option<Spurt>),
    /// As `Blood`, on every frame from this one; the scene's last key.
    End(Option<Spurt>),
    /// A type no scene knows: nothing.
    Other,
}

/// Where blood spurts from: the part, how far back and up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spurt {
    pub part: usize,
    pub back: i16,
    pub up: i16,
}

impl SeqKey {
    /// A row as it is: an argument −1 — no blood.
    fn parse([frame, kind, arg, arg1]: [i16; 4]) -> Self {
        let spurt = (arg != -1).then_some(Spurt {
            part: arg as usize,
            back: (arg1 as u16 >> 8) as i16,
            up: arg1 & 0xff,
        });
        let event = match kind {
            0 => SeqEvent::SePlayer(arg),
            1 => SeqEvent::Se(arg),
            2 => SeqEvent::Vibrate {
                rise: arg,
                fall: arg1,
            },
            3 => SeqEvent::Blood(spurt),
            4 => SeqEvent::End(spurt),
            _ => SeqEvent::Other,
        };
        Self { frame, event }
    }
}

pub struct Tables {
    pub types: Vec<HumanType>,
    /// Actions missing from a type's table.
    pub default_motions: Vec<MotionEntry>,
    pub combos: Vec<Combo>,
    /// By `Ground::wall`: the push-out direction (with 45° added, 0x200 — a corner wall), `None`
    /// (−1) — by `edge_dirs`.
    pub wall_dirs: [Option<i16>; 16],
    /// By `Ground::wall`/`down`: unit steps (x, z) away from the edge.
    pub edge_dirs: [[i16; 2]; 16],
    /// `WEAPON_*` ids and their models `HUMAN\WEAPON\<name>.TMD`.
    pub weapons: Vec<(i16, String)>,
    /// Strikes without the table's end (`motion == −1`, the rest 0: `Tables::attack(None)`).
    pub attacks: Vec<HumanAttack>,
    pub weapon_hits: Vec<WeaponHit>,
    /// By `MOTION_KILLED_*`, each up to its `SeqEvent::End`; none at Japan.
    pub seqs: Vec<Vec<SeqKey>>,
    /// `ai::SenseRange` standing, then crouched or at a corner.
    pub sense_ranges: [super::ai::SenseRange; 2],
    /// By `ai::WeaponClass`, nearer — `approach` strikes.
    pub strike_ranges: [i32; 4],
    /// By `ai::WeaponClass`, the distance `point_attack` keeps.
    pub keep_ranges: [i32; 4],
    /// By stage, the types who come to help: two, at Japan one or none (−1).
    pub aid_types: Vec<Vec<i16>>,
    /// Throw `n`'s: from `start` it holds the weapon in the hand until `shot`, the frame it shoots
    /// at; none at Japan.
    pub throw_frames: Option<[[i16; 2]; 2]>,
    /// By stage, then the character: the type whose model `ItemKind::Hensin` puts on; none at
    /// Japan.
    pub disguise_kinds: Option<Vec<[i16; 2]>>,
    /// Where characters come back, of every stage.
    pub respawn: Vec<crate::event::Respawn>,
    /// By stage: the stage's types of others, without the −1 that ends them.
    pub stage_kinds: Vec<Vec<i16>>,
    /// The EXE's edition, which also sets the video of MAIN's code.
    pub edition: Edition,
}

impl Tables {
    pub fn video(&self) -> Video {
        self.edition.video()
    }

    /// The row `i` of `attacks`, `None` — its end.
    pub fn attack(&self, i: Option<usize>) -> HumanAttack {
        i.map_or_else(HumanAttack::default, |i| self.attacks[i])
    }

    /// The row of `kind`.
    pub fn kind(&self, kind: i16) -> io::Result<&HumanType> {
        self.types
            .iter()
            .find(|t| t.kind == kind)
            .ok_or_else(|| invalid(format!("character type {kind:#x}: ILLIGAL CHARACTER TYPE")))
    }

    pub fn read(exe: &Exe) -> io::Result<Self> {
        let (a, edition) = (exe.addrs(), exe.edition());
        let video = edition.video();
        let types = exe.rows(a.human_types, 0x18, |at| {
            let [kind, weapon, turn, hp, radius, height] = exe.i16s(at)?;
            if kind == -1 {
                return Ok(None);
            }
            Ok(Some(HumanType {
                kind,
                weapon,
                turn,
                hp,
                radius,
                height,
                motions: motions(exe, exe.u32(at + 0xc)?)?,
                name: exe.str(exe.u32(at + 0x10)?)?,
            }))
        })?;
        let combos = exe.rows(a.pad_combos, 4, |at| match exe.u32(at)? {
            0 => Ok(None),
            combo => Ok(Some(Combo {
                id: PadCmd::from_id(exe.i16(combo)?),
                keys: exe.rows(combo + 2, 2, |key| {
                    exe.u16(key)
                        .map(|k| (k != PAD_COMBO_END).then(|| Buttons::from_bits_retain(k)))
                })?,
            })),
        })?;
        let edge_dirs = exe.i16s::<32>(a.human_edge_dirs)?;
        let weapons = exe.rows(a.weapon_models, 0xc, |at| match exe.i16(at + 4)? {
            -1 => Ok(None),
            id => Ok(Some((id, exe.str(exe.u32(at)?)?))),
        })?;
        let attack = |at: u32| -> io::Result<_> {
            // Frames retimed from 30 a second, a positive one to at least 1.
            let raw = exe.i16s::<8>(at)?;
            let f = raw.map(|f| if f > 0 { video.retime(f).max(1) } else { f });
            Ok(HumanAttack {
                motion: raw[0],
                damage: raw[1],
                hit_on: f[2],
                hit_off: f[3],
                frame: f[4],
                turn_end: f[5],
                fx_on: f[6],
                fx_off: f[7],
            })
        };
        let attacks = exe.rows(a.human_attacks, 0x10, |at| {
            attack(at).map(|a| (a.motion != -1).then_some(a))
        })?;
        let weapon_hits = exe.rows(a.weapon_hits, 0x18, |at| {
            let f = exe.i16s::<12>(at)?;
            let vector = |i: usize| IVec3::new(f[i].into(), f[i + 1].into(), f[i + 2].into());
            Ok((f[0xb] != -1).then(|| WeaponHit {
                weapon: f[0xb],
                ofs: vector(0),
                size: f[3],
                ends: [vector(4), vector(8)],
            }))
        })?;
        let stages = edition.stages().len() as u32;
        let mut seqs = Vec::new();
        let seq_tables = (a.human_seqs.into_iter()).flat_map(|at| (0..6).map(move |i| at + 4 * i));
        for at in seq_tables {
            let key = |at: u32| -> io::Result<_> {
                let key = SeqKey::parse(exe.i16s(at)?);
                Ok(SeqKey {
                    frame: video.retime(key.frame),
                    ..key
                })
            };
            let table = exe.u32(at)?;
            let mut seq = exe.rows(table, 8, |at| {
                key(at).map(|k| (!matches!(k.event, SeqEvent::End(_))).then_some(k))
            })?;
            seq.push(key(table + 8 * seq.len() as u32)?);
            if video == Video::Pal {
                for k in 1..seq.len() {
                    seq[k].frame = seq[k].frame.max(seq[k - 1].frame + 1);
                }
            }
            seqs.push(seq);
        }
        let sense_range = |i: u32| -> io::Result<_> {
            let field = |j: u32| {
                exe.u32(a.ai_sense_range + 0xc * i + 4 * j)
                    .map(|v| v as i32)
            };
            Ok(super::ai::SenseRange {
                near: field(0)?,
                mid: field(1)?,
                far: field(2)?,
            })
        };
        let respawn = exe.rows(a.human_respawn, 0xe, |at| {
            let [stage, kind, x, y, z, rot_y, think] = exe.i16s(at)?;
            let thousands = |v: i16| f32::from(v) * 1000.0;
            Ok((stage != -1).then(|| crate::event::Respawn {
                // A row of stage 0 or below is of none: past the stages.
                stage: (usize::try_from(stage - 1).ok())
                    .and_then(|i| edition.stages().get(i).copied()),
                kind: RespawnKind::from_id(kind),
                pos: glam::Vec3::new(thousands(x), thousands(y), thousands(z)),
                rot_y: crate::angle(rot_y.into()),
                think: think as u16,
            }))
        })?;
        let aid_types = (0..stages)
            .map(|i| match edition {
                Edition::Jp | Edition::Jp1 => {
                    let kind = exe.i16(a.ai_aid_types + 2 * i)?;
                    Ok((kind != -1).then_some(kind).into_iter().collect())
                }
                _ => exe.i16s::<2>(a.ai_aid_types + 4 * i).map(Vec::from),
            })
            .collect::<io::Result<_>>()?;
        let throw_frames = (a.human_throw_frames)
            .map(|at| exe.i16s(at).map(|[s0, t0, s1, t1]| [[s0, t0], [s1, t1]]))
            .transpose()?;
        let disguise_kinds = (a.stage_disguise_types)
            .map(|at| {
                (0..stages)
                    .map(|i| {
                        let row = exe.bytes(at + 2 * i, 2)?;
                        Ok([row[0].into(), row[1].into()])
                    })
                    .collect::<io::Result<_>>()
            })
            .transpose()?;
        Ok(Self {
            edition,
            respawn,
            types,
            default_motions: motions(exe, a.motion_default)?,
            combos,
            wall_dirs: exe
                .i16s::<16>(a.area_wall_dirs)?
                .map(|d| (d != -1).then_some(d)),
            edge_dirs: std::array::from_fn(|i| [edge_dirs[2 * i], edge_dirs[2 * i + 1]]),
            weapons,
            attacks,
            weapon_hits,
            seqs,
            sense_ranges: [sense_range(0)?, sense_range(1)?],
            strike_ranges: exe.i16s(a.ai_strike_range)?.map(i32::from),
            keep_ranges: exe.i16s(a.ai_keep_range)?.map(i32::from),
            aid_types,
            throw_frames,
            disguise_kinds,
            stage_kinds: (1..=stages)
                .map(|i| {
                    let list = exe.u32(a.stage_human_types + 4 * i)?;
                    exe.rows(list, 2, |at| exe.i16(at).map(|k| (k != -1).then_some(k)))
                })
                .collect::<io::Result<_>>()?,
        })
    }
}

/// A `MotionEntry` table up to `id == -1`.
pub(crate) fn motions(exe: &Exe, table: u32) -> io::Result<Vec<MotionEntry>> {
    exe.rows(table, 8, |at| {
        let [id, no] = exe.i16s(at)?;
        Ok((id != -1).then_some(MotionEntry { id, no }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exe::tests::main_exe;

    fn tables() -> Tables {
        Tables::read(&main_exe()).unwrap()
    }

    fn entry(id: i16, no: i16) -> MotionEntry {
        MotionEntry { id, no }
    }

    /// The types' rows as the original has them (Japan: `NINKEN` in the place of `ARROW`).
    #[test]
    fn human_types_match_the_source() {
        if crate::data::tests::no_data() {
            return;
        }
        let tables = tables();
        let row = |kind: i16| {
            let t = tables.types.iter().find(|t| t.kind == kind)?;
            Some((t.weapon, t.turn, t.hp, t.radius, t.height, t.name.as_str()))
        };
        let rikimaru = &tables.types[0].motions;
        assert_eq!(row(0x89), Some((0x01, 0x28, 100, 600, 600, "KUMA")));
        if tables.edition.japan() {
            assert_eq!(tables.types.len(), 62);
            assert_eq!(row(0x00), Some((0x13, 0x28, 100, 400, 1600, "RIKIMARU")));
            assert_eq!(row(0xa8), Some((0x03, 0x5a, 30, 500, 900, "NINKEN")));
            assert_eq!(
                rikimaru[..4],
                [
                    entry(0, 279),
                    entry(0x300, 34),
                    entry(0x301, 36),
                    entry(0x302, 35)
                ]
            );
        } else {
            assert_eq!(tables.types.len(), 77);
            assert_eq!(row(0x00), Some((0x13, 0x32, 100, 400, 1500, "RIKIMARU")));
            assert_eq!(row(0xa8), Some((0x00, 0, -1, 0, 0, "ARROW")));
            assert_eq!(
                rikimaru[..4],
                [
                    entry(0, 509),
                    entry(0x300, 44),
                    entry(0x301, 46),
                    entry(0x302, 45)
                ]
            );
        }
        // KUMA and KUMA_B share one table.
        let kuma: Vec<_> = tables
            .types
            .iter()
            .filter(|t| t.name == "KUMA")
            .map(|t| &t.motions)
            .collect();
        assert_eq!(kuma.len(), 2);
        assert_eq!(kuma[0], kuma[1]);
    }

    /// Every type of every mission — its others (`stage_kinds`), the helpers (`aid_types`) and
    /// those of `respawn` — is made (`Human::create`) with its model `HUMAN\<name>.MAD`, weapons
    /// and the mission's animations.
    #[test]
    fn every_mission_s_characters_have_their_types_and_models() {
        if crate::data::tests::no_data() {
            return;
        }
        let tables = tables();
        let edition = tables.edition;
        for &stage in edition.stages() {
            let i = stage.index(edition);
            let respawn = (tables.respawn.iter())
                .filter(|r| r.stage == Some(stage))
                .map(|r| r.kind_for(crate::human::HUMAN_T_RIKIMARU));
            let kinds: Vec<_> = (tables.stage_kinds[i].iter())
                .chain(&tables.aid_types[i])
                .copied()
                .chain(respawn)
                .collect();
            assert!(!kinds.is_empty(), "{stage:?}");
            for kind in kinds {
                let name = &tables.kind(kind).unwrap().name;
                let (h, _) = crate::human::tests::human_in(kind, name, stage);
                assert_eq!(h.kind, kind);
            }
        }
    }

    /// `default_motions` as the original has them.
    #[test]
    fn default_motions_match_the_source() {
        if crate::data::tests::no_data() {
            return;
        }
        let tables = tables();
        let default = &tables.default_motions;
        assert_eq!(default.len(), 40);
        let ends = match tables.edition.japan() {
            true => [entry(0, 279), entry(0x110e, 237)],
            false => [entry(0, 509), entry(0x110e, 340)],
        };
        assert_eq!([default[0], default[39]], ends);
    }

    /// Every table's terminator is (−1, −1): the number of a missing action is −1.
    #[test]
    fn motion_tables_end_with_no_animation() {
        if crate::data::tests::no_data() {
            return;
        }
        let exe = main_exe();
        let types = tables().types.len();
        for at in (exe.addrs().human_types..).step_by(0x18).take(types) {
            let table = exe.u32(at + 0xc).unwrap();
            let len = motions(&exe, table).unwrap().len() as u32;
            assert_eq!(
                exe.i16(table + 8 * len + 2).unwrap(),
                -1,
                "{}",
                exe.str(exe.u32(at + 0x10).unwrap()).unwrap()
            );
        }
    }

    /// MAIN's combos as the original has them: Japan's without the alternative ones.
    #[test]
    fn combos_match_the_source() {
        if crate::data::tests::no_data() {
            return;
        }
        const UP: Buttons = Buttons::from_bits_retain(0x1000);
        const DOWN: Buttons = Buttons::from_bits_retain(0x4000);
        const CIRCLE: Buttons = Buttons::from_bits_retain(0x20);
        const SQUARE: Buttons = Buttons::from_bits_retain(0x80);
        const CROSS: Buttons = Buttons::from_bits_retain(0x40);
        let tables = tables();
        let combos = &tables.combos;
        // The alternative ones.
        let alt = if tables.edition.japan() {
            vec![]
        } else {
            assert_eq!(combos[10].keys, [SQUARE, DOWN, UP]);
            assert_eq!(combos[12].keys, [CROSS, UP, DOWN]);
            vec![10, 12]
        };
        let ids: Vec<_> = (combos.iter().enumerate())
            .filter(|(i, _)| !alt.contains(i))
            .map(|(_, c)| c.id.unwrap())
            .collect();
        use PadCmd::*;
        assert_eq!(
            ids,
            [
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
            ]
        );
        assert_eq!(combos[0].keys, [UP, UP]);
        assert_eq!(combos[4].keys, [UP | CIRCLE, CIRCLE, UP | CIRCLE]);
    }

    /// `wall_dirs` and `edge_dirs` as the original has them.
    #[test]
    fn wall_tables_match_the_source() {
        if crate::data::tests::no_data() {
            return;
        }
        let tables = tables();
        assert_eq!(
            tables.wall_dirs,
            [
                None,
                Some(0xa00),
                Some(0x600),
                Some(0x800),
                Some(0xe00),
                Some(0xc00),
                None,
                None,
                Some(0x200),
                None,
                Some(0x400),
                None,
                Some(0),
                None,
                None,
                None,
            ]
        );
        assert_eq!(tables.edge_dirs[..4], [[0, 0], [1, 1], [-1, 1], [0, 1]]);
        assert_eq!(tables.edge_dirs[15], [0, 0]);
    }

    /// `weapons` as the original has them: ids are not in order (`TUKAANI` after the last
    /// `KATANA`); Japan's has no `TUKAANI`.
    #[test]
    fn weapon_models_match_the_source() {
        if crate::data::tests::no_data() {
            return;
        }
        let tables = tables();
        let weapons = &tables.weapons;
        assert_eq!(weapons[0], (0x4, "KODATI".into()));
        if tables.edition.japan() {
            assert_eq!(weapons.len(), 41);
            assert_eq!(weapons[40], (0x34, "YAZUTU".into()));
        } else {
            assert_eq!(weapons.len(), 47);
            assert_eq!(weapons[25], (0x2d, "TUKAANI".into()));
            assert_eq!(weapons[46], (0x37, "YAZUTU".into()));
        }
    }

    /// `weapon_hits` as the original has them, the first and the last.
    #[test]
    fn weapon_hits_match_the_source() {
        if crate::data::tests::no_data() {
            return;
        }
        let tables = tables();
        let hit = |weapon, ofs: [i32; 3], size, a: [i32; 3], b: [i32; 3]| WeaponHit {
            weapon,
            ofs: IVec3::from_array(ofs),
            size,
            ends: [IVec3::from_array(a), IVec3::from_array(b)],
        };
        let expected = match tables.edition.japan() {
            true => (
                28,
                hit(0x1, [0, 200, 0], 300, [0, 0, 0], [0, 0, 100]),
                hit(0x2a, [0, 60, -600], 600, [0, 20, -80], [0, 80, -1200]),
            ),
            false => (
                30,
                hit(0x1, [0, 200, 0], 400, [0, -150, 0], [0, 150, 0]),
                hit(0x35, [0, 0, -450], 800, [0, 240, 900], [0, 240, -700]),
            ),
        };
        let hits = &tables.weapon_hits;
        assert_eq!(
            (hits.len(), hits[0].clone(), hits[hits.len() - 1].clone()),
            expected
        );
    }
}
