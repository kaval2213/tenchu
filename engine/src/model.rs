//! Model archives (`.MAD`): a tree of parts with a TMD each.

use std::io;

use glam::{EulerRot, Mat3, Mat4, Vec3};

use crate::motion::Pose;
use crate::tim::{le16, le32};
use crate::tmd::Mesh;
use crate::vol::invalid;

const TABLE: usize = 8;
const RECORD: usize = 0x10;

pub struct Model {
    /// Every parent comes before its children.
    pub parts: Vec<Part>,
}

pub struct Part {
    /// Index into `Model::parts`; `None` — attached to the model itself.
    pub parent: Option<usize>,
    /// The parent's id as stored: `< 0` — none; `map.mad` keeps minus half its cell there.
    pub parent_id: i16,
    /// From the parent, in data units.
    pub offset: Vec3,
    pub mesh: Mesh,
}

impl Model {
    /// Parses the archive at `data[0]`: +4 `u16` part count, from +8 records of the parts, TMD
    /// offsets from +8.
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        let count = usize::from(le16(data, 4)?);
        let field =
            |i: usize, at: usize| Ok::<_, io::Error>(le16(data, TABLE + RECORD * i + at)? as i16);
        let ids = (0..count)
            .map(|i| field(i, 2))
            .collect::<io::Result<Vec<_>>>()?;
        let parts = (0..count)
            .map(|i| {
                let parent_id = field(i, 0)?;
                // As the original: the first part with that id; none — attached to the model.
                let parent = (parent_id >= 0)
                    .then(|| ids.iter().position(|&id| id == parent_id))
                    .flatten();
                if parent.is_some_and(|p| p >= i) {
                    return Err(invalid(format!("model part {i}: parent comes after it")));
                }
                let offset = Vec3::new(
                    f32::from(field(i, 4)?),
                    f32::from(field(i, 6)?),
                    f32::from(field(i, 8)?),
                );
                let tmd = TABLE + le32(data, TABLE + RECORD * i + 0xC)? as usize;
                let tmd = data
                    .get(tmd..)
                    .ok_or_else(|| invalid(format!("model part {i}: bad TMD offset")))?;
                Ok(Part {
                    parent,
                    parent_id,
                    offset,
                    mesh: Mesh::parse(tmd)?,
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self { parts })
    }

    /// Part-to-world matrices: `root` is the model's own; `pose.root` stands for part 0's offset,
    /// `pose.cut` for its part.
    pub fn world(&self, root: Mat4, pose: &Pose) -> Vec<Mat4> {
        let mut world: Vec<Mat4> = Vec::with_capacity(self.parts.len());
        for (i, (part, &rot)) in self.parts.iter().zip(&pose.rots).enumerate() {
            world.push(match pose.cut {
                Some(cut) if cut.part == i => local(cut.pos, rot),
                _ => {
                    let parent = part.parent.map_or(root, |p| world[p]);
                    let offset = if i == 0 { pose.root } else { part.offset };
                    parent * local(offset, rot)
                }
            });
        }
        world
    }
}

/// Ry·Rx·Rz of `rot`, angles in radians.
pub(crate) fn rot_yxz(rot: Vec3) -> Mat3 {
    Mat3::from_euler(EulerRot::YXZ, rot.y, rot.x, rot.z)
}

/// Part-to-parent matrix: [`rot_yxz`], then the offset.
pub(crate) fn local(offset: Vec3, rot: Vec3) -> Mat4 {
    Mat4::from_translation(offset) * Mat4::from_euler(EulerRot::YXZ, rot.y, rot.x, rot.z)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;
    use crate::edition::Edition;
    use crate::vol::tests::{files, vol};

    #[test]
    fn every_model_archive_parses() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let (mut archives, mut parts, mut roots) = (0, 0, 0);
        for path in files(&vol).into_iter().filter(|p| p.ends_with(".MAD")) {
            let model =
                Model::parse(&vol.read(&path).unwrap()).unwrap_or_else(|e| panic!("{path}: {e}"));
            archives += 1;
            parts += model.parts.len();
            roots += model.parts.iter().filter(|p| p.parent.is_none()).count();
        }
        let expected = match vol.edition() {
            Edition::Eu | Edition::Us => (81, 4073, 3335),
            Edition::Jp | Edition::Jp1 => (69, 3267, 2613),
        };
        assert_eq!((archives, parts, roots), expected);
    }

    fn part(parent: Option<usize>, offset: Vec3) -> Part {
        let mesh = Mesh {
            vertices: Vec::new(),
            polygons: Vec::new(),
        };
        Part {
            parent,
            parent_id: -1,
            offset,
            mesh,
        }
    }

    // Expected points: the original's YXZ rotation by hand, m[2][0] = −sy·cz + cy·sx·sz, column 2 =
    // (sy·cx, −sx, cy·cx).
    #[test]
    fn local_rotates_as_rot_matrix_yxz() {
        let at = |rot: Vec3, point: Vec3| {
            local(Vec3::new(10.0, 20.0, 30.0), rot).transform_point3(point)
        };
        assert_eq!(at(Vec3::ZERO, Vec3::X), Vec3::new(11.0, 20.0, 30.0));
        assert!(
            at(Vec3::new(0.0, FRAC_PI_2, 0.0), Vec3::X)
                .abs_diff_eq(Vec3::new(10.0, 20.0, 29.0), 1e-5)
        );
        assert!(
            at(Vec3::new(FRAC_PI_2, FRAC_PI_2, 0.0), Vec3::Z)
                .abs_diff_eq(Vec3::new(10.0, 19.0, 30.0), 1e-5)
        );
    }

    #[test]
    fn world_chains_parents() {
        let model = Model {
            parts: vec![
                part(None, Vec3::new(0.0, 100.0, 0.0)),
                part(Some(0), Vec3::new(10.0, 0.0, 0.0)),
            ],
        };
        let pose = Pose {
            root: Vec3::new(0.0, 100.0, 0.0),
            rots: vec![Vec3::new(0.0, FRAC_PI_2, 0.0), Vec3::ZERO],
            cut: None,
        };
        let world = model.world(Mat4::IDENTITY, &pose);
        assert!(
            world[1]
                .transform_point3(Vec3::ZERO)
                .abs_diff_eq(Vec3::new(0.0, 100.0, -10.0), 1e-5)
        );
    }
}
