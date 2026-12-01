//! Keyframe animation (`.AMD`) and its player.

use std::f32::consts::{PI, TAU};
use std::io;
use std::sync::Arc;

use glam::{EulerRot, Quat, Vec3};

use crate::angle;
use crate::edition::Video;
use crate::model::Model;
use crate::tim::{le16, le32};
use crate::vol::invalid;

#[derive(Clone)]
pub struct Key {
    /// Root: offset, `y` as a share of the root height (4096 — all of it); bones: rotation in
    /// radians.
    pub v: Vec3,
    pub frame: i16,
}

#[derive(Clone)]
pub struct Anim {
    pub no: i16,
    /// `< 0` — blend from the current pose into the first keys over `-start` frames.
    pub start: i8,
    /// The steps of `Human::step` (sideways, forward).
    pub step: (i8, i8),
    /// The last frame played; 0 — a still pose.
    pub frames: i16,
    pub root: Vec<Key>,
    pub bones: Vec<Vec<Key>>,
}

/// Parses an `.AMD`: `s32` count, offsets of the animations; frames retimed from 30 a second to
/// `video`'s, as MAIN loads them.
pub fn parse(data: &[u8], video: Video) -> io::Result<Vec<Arc<Anim>>> {
    let count = le32(data, 0)? as usize;
    (0..count)
        .map(|i| {
            let at = le32(data, 4 + 4 * i)? as usize;
            let byte = |offset: usize| {
                data.get(at + offset)
                    .copied()
                    .ok_or_else(|| invalid(format!("animation {i}: past the end")))
            };
            let bones = usize::from(byte(0)?);
            let raw_frames = le16(data, at + 4)? as i16;
            if bones == 0 {
                return Err(invalid(format!("animation {i}: no bones")));
            }
            let mut tracks = (0..=bones)
                .map(|t| {
                    let mut key = at + le32(data, at + 8 + 4 * t)? as usize;
                    let mut keys: Vec<Key> = Vec::new();
                    loop {
                        let word = |w: usize| Ok::<_, io::Error>(le16(data, key + 2 * w)? as i16);
                        let raw = [word(0)?, word(1)?, word(2)?].map(i32::from);
                        let frame = word(3)?;
                        let v = if t == 0 {
                            raw.map(|c| c as f32)
                        } else {
                            raw.map(angle)
                        };
                        keys.push(Key {
                            v: Vec3::from(v),
                            frame,
                        });
                        if frame >= raw_frames {
                            break;
                        }
                        key += 8;
                    }
                    if (video == Video::Pal) && (raw_frames != 0) && (keys[1].frame < raw_frames) {
                        for k in 1..keys.len() {
                            keys[k].frame = video.retime(keys[k].frame).max(keys[k - 1].frame + 1);
                        }
                    }
                    Ok(keys)
                })
                .collect::<io::Result<Vec<_>>>()?;
            let root = tracks.remove(0);
            Ok(Arc::new(Anim {
                no: le16(data, at + 6)? as i16,
                start: byte(1)? as i8,
                step: (byte(2)? as i8, byte(3)? as i8),
                frames: video.retime(raw_frames),
                root,
                bones: tracks,
            }))
        })
        .collect()
}

/// The first animation numbered `no`, sets searched in order.
pub fn find(sets: &[&[Arc<Anim>]], no: i16) -> Option<Arc<Anim>> {
    sets.iter()
        .flat_map(|set| set.iter())
        .find(|a| a.no == no)
        .cloned()
}

/// The action and its animation number; the original's tables end with a terminator, the port's do
/// not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionEntry {
    pub id: i16,
    pub no: i16,
}

/// A `MotionEntry` table once loaded: each action with its animation, if a loaded set has it.
#[derive(Clone)]
pub struct Table(Vec<(MotionEntry, Option<Arc<Anim>>)>);

impl Table {
    pub fn new(entries: &[MotionEntry], sets: &[&[Arc<Anim>]]) -> Self {
        Self(entries.iter().map(|&e| (e, find(sets, e.no))).collect())
    }

    /// −1 — no entry (the number of the table's terminator).
    pub fn number(&self, id: i16) -> i16 {
        self.0
            .iter()
            .find(|(e, _)| e.id == id)
            .map_or(-1, |(e, _)| e.no)
    }

    /// The table has an animation number for `id`.
    pub(crate) fn has(&self, id: i16) -> bool {
        self.number(id) >= 0
    }

    /// The animation of the first entry of `id`.
    pub(crate) fn anim(&self, id: i16) -> Option<&Arc<Anim>> {
        self.0
            .iter()
            .find(|(e, _)| e.id == id)
            .and_then(|(_, a)| a.as_ref())
    }
}

/// Hermite between the keys around `frame`, tangents from the neighbouring keys: the segment ends
/// at the first key not before `frame`, as the original walks them.
pub fn sample(keys: &[Key], frames: i16, frame: f32) -> Vec3 {
    let i = keys
        .partition_point(|k| f32::from(k.frame) < frame)
        .saturating_sub(1)
        .min(keys.len() - 2);
    let (key, next) = (&keys[i], &keys[i + 1]);
    let prev = if key.frame != 0 { &keys[i - 1] } else { key };
    let after = if next.frame < frames {
        &keys[i + 2]
    } else {
        next
    };
    let span = f32::from(next.frame - key.frame);
    let tangent_key = (next.v - prev.v) * (span / f32::from(next.frame - prev.frame));
    let tangent_next = (after.v - key.v) * (span / f32::from(after.frame - key.frame));
    let u = (frame - f32::from(key.frame)) / span;
    let (u2, u3) = (u * u, u * u * u);
    key.v * (2.0 * u3 - 3.0 * u2 + 1.0)
        + next.v * (3.0 * u2 - 2.0 * u3)
        + tangent_key * (u3 - 2.0 * u2 + u)
        + tangent_next * (u3 - u2)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    /// Offset of part 0, which replaces its `Part::offset`.
    pub root: Vec3,
    /// Rotation of each part, radians (`Part::local`).
    pub rots: Vec<Vec3>,
    pub cut: Option<Cut>,
}

/// A part cut off its parent (`Human::act_death`): placed in the world on its own, its children
/// with it; its `Pose::rots` turns it in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub part: usize,
    pub pos: Vec3,
}

impl Pose {
    /// The model's parts as stored, unrotated.
    pub fn rest(model: &Model) -> Self {
        Self {
            root: model.parts[0].offset,
            rots: vec![Vec3::ZERO; model.parts.len()],
            cut: None,
        }
    }

    /// `t` of the way from `self` to `next`: the offset along a line, each rotation along the
    /// shorter arc.
    pub fn lerp(&self, next: &Pose, t: f32) -> Pose {
        let quat = |r: Vec3| Quat::from_euler(EulerRot::YXZ, r.y, r.x, r.z);
        let mut rots: Vec<Vec3> = self
            .rots
            .iter()
            .zip(&next.rots)
            .map(|(&a, &b)| {
                let (y, x, z) = quat(a).slerp(quat(b), t).to_euler(EulerRot::YXZ);
                Vec3::new(x, y, z)
            })
            .collect();
        let cut = next.cut.map(|b| match self.cut {
            Some(a) if a.part == b.part => Cut {
                pos: a.pos.lerp(b.pos, t),
                ..b
            },
            // Turned against its parent until now: no way between.
            _ => {
                rots[b.part] = next.rots[b.part];
                b
            }
        });
        Pose {
            root: self.root.lerp(next.root, t),
            rots,
            cut,
        }
    }
}

/// The animation player of one model; the pose is the part state the original keeps in the model's
/// parts.
#[derive(Clone)]
pub struct Motion {
    /// The action playing; `None` — none yet, or the next `play` restarts it (as CAD resets it).
    pub id: Option<i16>,
    pub anim: Option<Arc<Anim>>,
    /// `< 0` — blending into the first keys.
    pub frame: i16,
    /// Times played; `< 0` — stopped (a still pose leaves −1).
    pub loops: i16,
    /// Bit `i` — animate part `i`; bit 0 also the root offset.
    pub mask: i16,
    pub pose: Pose,
    /// Part 0's height, which root keys scale.
    pub(crate) height: f32,
    bones: usize,
}

impl Motion {
    /// The pose at rest.
    pub fn new(model: &Model) -> Self {
        Self {
            id: None,
            anim: None,
            frame: 0,
            loops: 0,
            mask: -1,
            pose: Pose::rest(model),
            height: model.parts[0].offset.y,
            bones: 0,
        }
    }

    /// The action's animation from `table`, else from `default`; one already playing goes on. False
    /// — neither has it.
    pub fn play(&mut self, id: i16, table: &Table, default: &Table) -> bool {
        if self.id == Some(id) {
            return true;
        }
        let Some(anim) = table.anim(id).or_else(|| default.anim(id)) else {
            return false;
        };
        self.id = Some(id);
        self.set(anim.clone());
        true
    }

    /// [`Motion::play`] once the animation is chosen.
    pub fn set(&mut self, anim: Arc<Anim>) {
        self.frame = i16::from(anim.start);
        self.loops = 0;
        self.bones = self.pose.rots.len().min(anim.bones.len());
        self.anim = Some(anim);
        for r in self.pose.rots.iter_mut().flat_map(|r| r.as_mut()) {
            if r.abs() > PI {
                *r -= TAU.copysign(*r);
            }
            *r %= TAU;
        }
    }

    /// The pose of `frame` at once, then stopped with `loops` (−1 holds it, −2 as `still`).
    pub(crate) fn hold_at(&mut self, frame: i16, loops: i16) {
        self.frame = frame;
        self.loops = 0;
        self.update(true);
        self.loops = loops;
    }

    /// Next frame; `play == false` — the counter only. Returns the frame, 0 — ended or stopped.
    pub fn update(&mut self, play: bool) -> i16 {
        let Some(anim) = self.anim.clone() else {
            return 0;
        };
        if self.loops < 0 {
            return 0;
        }
        if !play {
            self.frame += 1;
            if anim.frames < self.frame {
                self.frame = 0;
                self.loops += 1;
            }
        } else if self.frame < 0 {
            self.blend(&anim);
        } else if self.advance(&anim) == 0 {
            self.loops += 1;
        }
        self.frame
    }

    /// Parts the mask animates, up to the bones both the model and the animation have.
    fn animated(&self) -> Vec<usize> {
        (0..self.bones)
            .filter(|&i| (i32::from(self.mask) >> i) & 1 != 0)
            .collect()
    }

    fn root_of(&self, v: Vec3) -> Vec3 {
        Vec3::new(v.x, self.height * v.y / 4096.0, v.z)
    }

    /// Each frame a `1 / -frame` share of what is left to the first keys.
    fn blend(&mut self, anim: &Anim) {
        let n = -f32::from(self.frame);
        self.frame += 1;
        if self.mask & 1 != 0 {
            self.pose.root += (self.root_of(anim.root[0].v) - self.pose.root) / n;
        }
        for i in self.animated() {
            let rot = self.pose.rots[i];
            self.pose.rots[i] += (anim.bones[i][0].v - rot) / n;
        }
    }

    /// The first keys, then stopped.
    fn still(&mut self, anim: &Anim) -> i16 {
        if self.mask & 1 != 0 {
            self.pose.root = self.root_of(anim.root[0].v);
        }
        for i in self.animated() {
            self.pose.rots[i] = anim.bones[i][0].v;
        }
        self.loops = -2;
        self.frame = 0;
        0
    }

    /// The pose of this frame; 0 — the animation ended (frame reset).
    fn advance(&mut self, anim: &Anim) -> i16 {
        if anim.frames == 0 {
            return self.still(anim);
        }
        let f = f32::from(self.frame);
        self.frame += 1;
        if self.mask & 1 != 0 {
            self.pose.root = self.root_of(sample(&anim.root, anim.frames, f));
        }
        for i in self.animated() {
            self.pose.rots[i] = sample(&anim.bones[i], anim.frames, f);
        }
        if anim.frames < self.frame {
            self.frame = 0;
        }
        self.frame
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::data::tests::video;
    use crate::edition::Edition;
    use crate::vol::tests::{files, vol};

    fn set(name: &str) -> Vec<Arc<Anim>> {
        parse(&vol().read(&format!("HUMAN\\{name}")).unwrap(), video()).unwrap()
    }

    /// The number in `RIKIMARU.AMD` of an animation EU numbers `eu`: Japan's are `jp`.
    fn no(eu: i16, jp: i16) -> i16 {
        match vol().edition() {
            Edition::Eu | Edition::Us => eu,
            Edition::Jp | Edition::Jp1 => jp,
        }
    }

    fn rikimaru() -> Model {
        Model::parse(&vol().read("HUMAN\\RIKIMARU.MAD").unwrap()).unwrap()
    }

    #[test]
    fn every_animation_file_parses_with_keys_in_order() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let paths: Vec<_> = files(&vol)
            .into_iter()
            .filter(|p| p.ends_with(".AMD"))
            .collect();
        let expected = match vol.edition() {
            Edition::Eu | Edition::Us => 15,
            Edition::Jp | Edition::Jp1 => 13,
        };
        assert_eq!(paths.len(), expected);
        for path in paths {
            for anim in
                parse(&vol.read(&path).unwrap(), video()).unwrap_or_else(|e| panic!("{path}: {e}"))
            {
                for keys in std::iter::once(&anim.root).chain(&anim.bones) {
                    assert_eq!(keys[0].frame, 0, "{path} #{}", anim.no);
                    // NTSC keeps the file's frames, a few of them twice (`ACTIONS.AMD` #365: 57,
                    // 57).
                    assert!(
                        keys.windows(2).all(|k| match video() {
                            Video::Pal => k[0].frame < k[1].frame,
                            Video::Ntsc => k[0].frame <= k[1].frame,
                        }),
                        "{path} #{}",
                        anim.no
                    );
                    // After retiming the last key may lie past `frames`; it is never reached.
                    assert!(
                        keys.last().unwrap().frame >= anim.frames,
                        "{path} #{}",
                        anim.no
                    );
                }
            }
        }
    }

    #[test]
    fn keys_come_from_the_file_retimed() {
        if crate::data::tests::no_data() {
            return;
        }
        let set = set("RIKIMARU.AMD");
        let anim = find(&[&set], no(183, 121)).unwrap();
        // The file's 0, 6, 7 of 7; PAL: 7 and 6 fall on 5, the last pushed up to 6.
        let [frames, second, last] = video().pick([5, 5, 6], [7, 6, 7]);
        assert_eq!(
            (anim.bones.len(), anim.start, anim.step, anim.frames),
            (16, -4, (0, 0), frames)
        );
        let root: Vec<_> = anim.root.iter().map(|k| (k.v, k.frame)).collect();
        assert_eq!(
            root,
            [
                (Vec3::new(0.0, 4317.0, 0.0), 0),
                (Vec3::new(2.0, 4247.0, -40.0), second),
                (Vec3::new(-2.0, 4005.0, -54.0), last),
            ]
        );
        assert_eq!(
            anim.bones[0][2].v,
            Vec3::new(angle(285), angle(-383), angle(-48))
        );
        assert!(find(&[&set], 999).is_none());
    }

    #[test]
    fn sample_hits_the_keys() {
        if crate::data::tests::no_data() {
            return;
        }
        let set = set("COMMON.AMD");
        for anim in &set {
            for keys in std::iter::once(&anim.root).chain(&anim.bones) {
                for key in keys
                    .iter()
                    .filter(|k| k.frame <= anim.frames && anim.frames != 0)
                {
                    let v = sample(keys, anim.frames, f32::from(key.frame));
                    assert!(
                        v.abs_diff_eq(key.v, 1e-3),
                        "#{} frame {}: {v} != {}",
                        anim.no,
                        key.frame,
                        key.v
                    );
                }
            }
        }
    }

    /// At a key given twice the first one's value, as the original stops at the first key not
    /// before the frame.
    #[test]
    fn a_repeated_key_samples_the_first() {
        let key = |x: f32, frame| Key {
            v: Vec3::splat(x),
            frame,
        };
        let keys = [key(0.0, 0), key(1.0, 2), key(5.0, 2), key(6.0, 4)];
        assert_eq!(sample(&keys, 4, 2.0), Vec3::splat(1.0));
        assert_eq!(sample(&keys, 4, 0.0), Vec3::ZERO);
        assert_eq!(sample(&keys, 4, 4.0), Vec3::splat(6.0));
    }

    #[test]
    fn blend_reaches_the_first_keys_then_plays() {
        if crate::data::tests::no_data() {
            return;
        }
        let set = set("RIKIMARU.AMD");
        let anim = find(&[&set], no(183, 121)).unwrap();
        let mut motion = Motion::new(&rikimaru());
        motion.pose.rots[3] = Vec3::new(4.0, -4.0, 7.0);
        motion.set(anim.clone());
        assert!(motion.pose.rots[3].abs().max_element() <= PI);
        let frames: Vec<_> = (0..5).map(|_| motion.update(true)).collect();
        assert_eq!(frames, [-3, -2, -1, 0, 1]);
        assert!(motion.pose.rots[3].abs_diff_eq(anim.bones[3][0].v, 1e-5));
        assert_eq!(
            motion.pose.root,
            Vec3::new(0.0, motion.height * 4317.0 / 4096.0, 0.0)
        );
        let rest: Vec<_> = (0..6).map(|_| motion.update(true)).collect();
        let looped = video().pick((vec![2, 3, 4, 5, 0, 1], 1), (vec![2, 3, 4, 5, 6, 7], 0));
        assert_eq!((rest, motion.loops), looped);
    }

    #[test]
    fn long_segments_keep_their_tangents() {
        if crate::data::tests::no_data() {
            return;
        }
        let set = set("RIKIMARU.AMD");
        let anim = find(&[&set], no(473, 398)).unwrap();
        let keys = &anim.bones[14];
        assert_eq!(
            (keys.len(), keys[1].frame, anim.frames <= keys[1].frame),
            (2, 179, true)
        );
        // Both keys are the track's edges: tangents equal the key difference, the spline is a line.
        let v = sample(keys, anim.frames, 40.0);
        let line = keys[0].v.lerp(keys[1].v, 40.0 / 179.0);
        assert!(v.abs_diff_eq(line, 1e-5), "{v} != {line}");
    }

    #[test]
    fn a_still_pose_stops_at_loop_minus_one() {
        if crate::data::tests::no_data() {
            return;
        }
        let set = set("RIKIMARU.AMD");
        let anim = find(&[&set], no(54, 44)).unwrap();
        assert_eq!(anim.frames, 0);
        let mut motion = Motion::new(&rikimaru());
        motion.set(anim.clone());
        assert_eq!((motion.update(true), motion.loops), (0, -1));
        assert_eq!(motion.pose.rots[0], anim.bones[0][0].v);
        assert_eq!(motion.update(true), 0);
    }

    #[test]
    fn lerp_turns_the_short_way_across_a_half_turn() {
        let a = Pose {
            root: Vec3::ZERO,
            rots: vec![Vec3::new(0.0, 3.0, 0.0)],
            cut: None,
        };
        let b = Pose {
            root: Vec3::new(10.0, 0.0, 0.0),
            rots: vec![Vec3::new(0.0, -3.0, 0.0)],
            cut: None,
        };
        let half = a.lerp(&b, 0.5);
        assert_eq!(half.root, Vec3::new(5.0, 0.0, 0.0));
        let r = half.rots[0];
        let turn = Quat::from_euler(EulerRot::YXZ, r.y, r.x, r.z);
        // `q` and `-q` are the same turn.
        assert!(
            turn.dot(Quat::from_rotation_y(PI)).abs() > 1.0 - 1e-5,
            "{r}"
        );
    }

    /// [`Motion::play`] by action: the type's table, then the default one, else nothing changes.
    #[test]
    fn play_takes_the_table_then_the_default() {
        if crate::data::tests::no_data() {
            return;
        }
        let tables = crate::human::tables::Tables::read(&crate::exe::tests::main_exe()).unwrap();
        let sets = [set("COMMON.AMD"), set("RIKIMARU.AMD"), set("STAGE1.AMD")];
        let sets: Vec<&[Arc<Anim>]> = sets.iter().map(Vec::as_slice).collect();
        let rikimaru_motions = &tables.types[0].motions;
        let table = Table::new(rikimaru_motions, &sets);
        let default = Table::new(&tables.default_motions, &sets);
        let mut motion = Motion::new(&rikimaru());

        assert!(motion.play(0, &table, &default));
        assert_eq!(motion.anim.as_ref().unwrap().no, table.number(0));
        motion.update(true);
        let frame = motion.frame;
        assert!(motion.play(0, &table, &default));
        assert_eq!(motion.frame, frame);

        let only_default = tables
            .default_motions
            .iter()
            .find(|d| {
                !rikimaru_motions.iter().any(|e| e.id == d.id) && default.anim(d.id).is_some()
            })
            .unwrap();
        assert!(!table.has(only_default.id));
        assert!(motion.play(only_default.id, &table, &default));
        assert_eq!(
            (motion.id, motion.anim.as_ref().unwrap().no),
            (Some(only_default.id), only_default.no)
        );

        motion.update(true);
        let frame = motion.frame;
        assert!(!motion.play(0x7fff, &table, &default));
        assert_eq!(
            (motion.id, motion.anim.as_ref().unwrap().no, motion.frame),
            (Some(only_default.id), only_default.no, frame)
        );
    }
}
