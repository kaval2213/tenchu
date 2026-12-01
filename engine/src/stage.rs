//! Missions: the table of missions and a stage's map as the original builds it from `STAGE.CON`.

use std::io;

use glam::{Mat4, Vec2, Vec3};

use crate::angle;
use serde::{Deserialize, Serialize};

use crate::area::{self, Area, Probe};
use crate::edition::Edition;
use crate::effect::Scroll;
use crate::human::item::ItemKind;
use crate::misc::MISC_SCROLL;
use crate::model::Model;
use crate::texture::Textures;
use crate::tim::{self, Tim, le16, le32};
use crate::tmd::Mesh;
use crate::vol::{Vol, invalid};

#[derive(Clone, Copy)]
pub struct StageInfo {
    /// Mission number in the game; 0 — training (Japan's: 9).
    pub no: u8,
    pub title: &'static str,
    /// Directory under `STAGE\`.
    pub dir: &'static str,
    /// The player's start, world units.
    pub start: Vec3,
    /// The player's facing, radians.
    pub rot_y: f32,
}

const fn info(
    no: u8,
    title: &'static str,
    dir: &'static str,
    start: [f32; 3],
    rot_y: i32,
) -> StageInfo {
    StageInfo {
        no,
        title,
        dir,
        start: Vec3::from_array(start),
        rot_y: angle(rot_y),
    }
}

/// A mission of any edition; the discriminant — its index in EU's table of missions ([`STAGES`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Akindo,
    Jouka,
    Cave,
    Temple,
    /// The one with a second area, `BALMER.ACM`.
    Jouka2,
    Cave2,
    Castle,
    Yamijou,
    /// The training.
    Tanren,
    Sekisho,
    Bukeya,
}

impl Stage {
    pub const ALL: [Stage; 11] = [
        Stage::Akindo,
        Stage::Jouka,
        Stage::Cave,
        Stage::Temple,
        Stage::Jouka2,
        Stage::Cave2,
        Stage::Castle,
        Stage::Yamijou,
        Stage::Tanren,
        Stage::Sekisho,
        Stage::Bukeya,
    ];

    /// Its record in `edition`: Japan's numbers and titles are its own.
    pub fn info(self, edition: Edition) -> StageInfo {
        let info = STAGES[self as usize];
        match edition {
            Edition::Eu | Edition::Us => info,
            Edition::Jp | Edition::Jp1 => {
                let (no, title) = JP_STAGES[self as usize];
                StageInfo { no, title, ..info }
            }
        }
    }

    /// Its index in `edition`'s table of missions (and its EXE's tables by stage); its files are
    /// numbered from 1 (`STAGE<n>.AMD`).
    pub fn index(self, edition: Edition) -> usize {
        (edition.stages().iter().position(|&s| s == self)).expect("a stage of the edition")
    }

    /// The stage numbered `no` in `edition`'s game.
    pub fn by_no(edition: Edition, no: u8) -> Option<Self> {
        (edition.stages().iter().copied()).find(|s| s.info(edition).no == no)
    }

    /// The stage after it by the numbers in the game; none after the last. The training is never
    /// next: Japan's, numbered after the last, ends nothing either (after yamijou — the ending).
    pub fn next(self, edition: Edition) -> Option<Self> {
        Self::by_no(edition, self.info(edition).no + 1).filter(|&s| s != Stage::Tanren)
    }

    /// The one whose results end the game: none after it, but the training (Japan numbers it last).
    pub fn is_last(self, edition: Edition) -> bool {
        (self != Stage::Tanren) && self.next(edition).is_none()
    }
}

/// EU's missions, by [`Stage`].
const STAGES: [StageInfo; 11] = [
    info(
        1,
        "Punish the Evil Merchant",
        "akindo",
        [-45318.0, 0.0, -43068.0],
        2775,
    ),
    info(
        2,
        "Deliver the Secret\n      Message",
        "jouka",
        [-92745.0, -2000.0, 59694.0],
        3405,
    ),
    info(
        3,
        "Rescue the Captive Ninja",
        "cave",
        [3804.0, 0.0, 9390.0],
        0,
    ),
    info(
        6,
        "Infiltrate The Manji Cult",
        "temple",
        [-119.0, 12000.0, -54969.0],
        2221,
    ),
    info(
        7,
        "Destroy The Foreign\n      Pirates",
        "jouka2",
        [41156.0, -2000.0, 43394.0],
        996,
    ),
    info(
        8,
        "Cure the Princess",
        "cave2",
        [18242.0, 0.0, 29024.0],
        2308,
    ),
    info(
        9,
        "Reclaim The Castle",
        "castle",
        [8622.0, 22000.0, -49355.0],
        1803,
    ),
    info(
        10,
        "Free The Princess",
        "yamijou",
        [-817.0, 0.0, -11235.0],
        2252,
    ),
    info(0, "Training", "tanren", [0.0, 0.0, 0.0], 2048),
    info(
        4,
        "Cross The Checkpoint",
        "sekisho",
        [-50000.0, -27000.0, -22500.0],
        2048,
    ),
    info(
        5,
        "Execute The Corrupt\n      Minister",
        "bukeya",
        [-48000.0, 1000.0, -62000.0],
        2824,
    ),
];

/// Japan's numbers and titles, by [`Stage`]; the rest is EU's. The starts are GAME's: SLPS's
/// `cave2` starts elsewhere.
const JP_STAGES: [(u8, &str); 9] = [
    (1, "Punish a crooked merchant"),
    (2, "secret documents"),
    (3, "Save a prisoner"),
    (4, "the magical power stone"),
    (5, "the pirates attacking"),
    (6, "Search Secret Medicine"),
    (7, "castle of onikage"),
    (8, "The Battle of Dark Castle"),
    (9, "trainning stage"),
];

impl StageInfo {
    pub(crate) fn path(&self, file: &str) -> String {
        format!(r"stage\{}\{file}", self.dir)
    }
}

/// The saved layout of `IE_1`..`IE_3`; from it on, one of them at random (`LAYOUT_RANDOM`).
pub const LAYOUT_NUM: usize = 3;
pub const LAYOUT_RANDOM: usize = 0xff;

// Record types of `STAGE.CON`; the map reads no others.
const CON_AREA: i16 = 0;
const CON_OBJECT: i16 = 2;
const CON_MISC: i16 = 11;
const CON_RECORD: usize = 0x20;
/// Japan's four scrolling images in the order the original makes them: an image of
/// `IMAGE\IMAGES.TPD` (the first pack) and its `(du, dv)`.
const JP_SCROLLS: [(usize, [i16; 2]); 4] = [
    (0x19, [1, 0]),
    (0x1A, [1, 0]),
    (0x1B, [-1, 0]),
    (0x31, [0, 1]),
];

const SCROLL_IMAGES: [&str; 7] = [
    "Water1.tim",
    "Magu00.tim",
    "Sea1.tim",
    "Warp.tim",
    "KWater.tim",
    "KWater02.tim",
    "IKE.tim",
];
const IMAGE: &str = r"IMAGE\";

struct ConRecord<'a> {
    kind: i16,
    index: i16,
    /// Up to the first NUL.
    name: &'a [u8],
    pos: Vec3,
    rot_y: f32,
    /// Everything after `kind` and `index` as 7 words, as the map passes it to the mechanisms.
    words: [i32; 7],
}

fn records(con: &[u8]) -> io::Result<Vec<ConRecord<'_>>> {
    con.as_chunks::<CON_RECORD>()
        .0
        .iter()
        .map(|r| {
            let word = |k: usize| Ok::<_, io::Error>(le32(r, 4 * k)? as i32);
            let mut words = [0; 7];
            for (k, w) in words.iter_mut().enumerate() {
                *w = word(k + 1)?;
            }
            let name = &r[4..16];
            Ok(ConRecord {
                kind: le16(r, 0)? as i16,
                index: le16(r, 2)? as i16,
                name: &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())],
                pos: Vec3::new(words[3] as f32, words[4] as f32, words[5] as f32),
                // The original turns by an `i16`.
                rot_y: angle(i32::from(words[6] as i16)),
                words,
            })
        })
        .collect()
}

/// A static object of the map.
#[derive(Debug, PartialEq)]
pub struct MapObject {
    /// Index into `Map::meshes`.
    pub mesh: usize,
    /// World units.
    pub pos: Vec3,
    /// Radians.
    pub rot_y: f32,
    /// The sphere the cull tests, in object space: it holds every vertex.
    pub centre: Vec3,
    pub radius: f32,
}

impl MapObject {
    pub fn world(&self) -> Mat4 {
        Mat4::from_translation(self.pos) * Mat4::from_rotation_y(self.rot_y)
    }

    /// The object's sphere seen from `eye` with world-to-view `view`, the screen scaled by `widen`;
    /// Japan's (`jp`) has no cut 30000 along the axes.
    pub fn visible(&self, eye: Vec3, view: Mat4, widen: Vec2, jp: bool) -> bool {
        let center = self.world().transform_point3(self.centre);
        let r = self.radius;
        if !jp && ((center - eye).abs().max_element() > 30000.0) {
            return false;
        }
        let out = view.transform_point3(center);
        let far = out.z + r;
        if (far < 151.0) || (out.z - r >= 17001.0) {
            return false;
        }
        let edge = r * 300.0 / far;
        ((out.x * 300.0 / far).abs() <= edge + 160.0 * widen.x)
            && ((out.y * 300.0 / far).abs() <= edge + 128.0 * widen.y)
    }

    /// In the map's nearest bin, the one the original sorts per polygon: the near side of the
    /// sphere nearer than 3072 in view, Japan's (`jp`) than 256.
    pub fn near(&self, view: Mat4, jp: bool) -> bool {
        let z = view
            .transform_point3(self.world().transform_point3(self.centre))
            .z;
        z - self.radius < if jp { 256.0 } else { 3072.0 }
    }
}

/// An enemy of the layout.
#[derive(Debug, PartialEq)]
pub struct Spawn {
    /// Number of the [`HumanType`](crate::human::tables::HumanType).
    pub kind: i16,
    /// The handlers by nibble ([`Human::ai_init`](crate::human::Human::ai_init)).
    pub think: u16,
    /// World units; `y` — the floor under the point.
    pub pos: Vec3,
    /// Radians.
    pub angle: f32,
    /// Patrol points, `(x, z)` in world units.
    pub path: Vec<Vec2>,
}

/// An item of the layout placed on the floor.
#[derive(Debug, PartialEq)]
pub struct ItemSpawn {
    pub kind: ItemKind,
    /// World units.
    pub pos: Vec3,
}

pub struct Map {
    pub area: Area,
    /// The second area: Balmer's floor (`BALMER.ACM`, `jouka2` only; not Japan's).
    pub area2: Option<Area>,
    /// `OBJECTS.MAD` parts, then `map.mad` parts.
    pub meshes: Vec<Mesh>,
    /// In the original's order: `CON_OBJECT` records, then the `map.mad` cells.
    pub objects: Vec<MapObject>,
    /// `CON_MISC` records for [`Misc::new`](crate::misc::Misc::new).
    pub misc: Vec<[i32; 7]>,
    /// Of each `MISC_SCROLL` record, in file order: of each image after the packs in `textures`;
    /// Japan's — `JP_SCROLLS`.
    pub scrolls: Vec<Scroll>,
    /// `TIM.TPD`, `COMMON.TPD` (Japan's: `IMAGE\IMAGES.TPD`, `IMAGE\TIM.TPD` of every stage), then
    /// the scrolling images. A few polygons of `castle` and `jouka2` sample across images: they
    /// sample their whole page (`Textures::whole_page`).
    pub textures: Textures,
    /// In the layout's order. The player starts at `StageInfo::start`, without a floor search.
    pub enemies: Vec<Spawn>,
    /// The ones that find a floor, in file order.
    pub items: Vec<ItemSpawn>,
    /// `IE_<layout + 1>`.
    pub layout: usize,
    /// `chizu.tim`, the map Select shows.
    pub map_image: Tim,
}

impl Map {
    /// `stage` with the layout `IE_<layout + 1>` (`layout < LAYOUT_NUM`; the random one is picked
    /// by the caller): the map, then the layout.
    pub fn load(vol: &mut Vol, stage: Stage, layout: usize) -> io::Result<Self> {
        let info = stage.info(vol.edition());
        let con = vol.read(&info.path("STAGE.CON"))?;
        let mut meshes: Vec<Mesh> = vol
            .parse(&info.path("OBJECTS.MAD"), Model::parse)?
            .parts
            .into_iter()
            .map(|part| part.mesh)
            .collect();
        let named_num = meshes.len();
        let mut tims = Vec::new();
        let packs = match vol.edition() {
            Edition::Eu | Edition::Us => vec![info.path("TIM.TPD"), format!("{IMAGE}COMMON.TPD")],
            // The original loads the whole pack before the map: the maps sample its 16-bit images.
            Edition::Jp | Edition::Jp1 => {
                vec![format!("{IMAGE}IMAGES.TPD"), format!("{IMAGE}TIM.TPD")]
            }
        };
        for path in packs {
            let pack = vol.read(&path)?;
            for data in tim::tpd(&pack)? {
                tims.push(Tim::parse(data).map_err(|e| invalid(format!("{path}: {e}")))?);
            }
        }
        let mut area = None;
        let mut area2 = None;
        let mut objects = Vec::new();
        let mut misc = Vec::new();
        let mut scrolls = Vec::new();
        let mut scrolling = Vec::new();
        if vol.edition().japan() {
            // They move a 16-bit unit a tick.
            for (image, by) in JP_SCROLLS {
                scrolls.push(Scroll::new(&tims[image], by.map(|d| d * 16)));
                scrolling.push(image);
            }
        }
        // Mesh of each named `CON_OBJECT` record, by record index.
        let mut named = Vec::new();
        let mut next = 0;
        for (i, r) in records(&con)?.into_iter().enumerate() {
            named.push(None);
            match r.kind {
                CON_AREA => {
                    let path = info.path(&format!("{}.ACM", String::from_utf8_lossy(r.name)));
                    let edition = vol.edition();
                    area = Some(vol.parse(&path, |d| Area::parse(d, edition))?);
                    if (stage == Stage::Jouka2)
                        && (edition == Edition::Eu || edition == Edition::Us)
                    {
                        area2 =
                            Some(vol.parse(&info.path("BALMER.ACM"), |d| Area::parse(d, edition))?);
                    }
                }
                CON_OBJECT => {
                    let mesh = if r.name.is_empty() {
                        usize::try_from(r.index)
                            .ok()
                            .and_then(|k| named.get(k).copied().flatten())
                            .ok_or_else(|| {
                                invalid(format!(
                                    "STAGE.CON {i}: copies {}, not a named object before it",
                                    r.index
                                ))
                            })?
                    } else {
                        if next == named_num {
                            return Err(invalid(format!(
                                "STAGE.CON {i}: more named objects than in OBJECTS.MAD"
                            )));
                        }
                        let mesh = next;
                        next += 1;
                        named[i] = Some(mesh);
                        mesh
                    };
                    let (centre, radius) = bounds(&meshes[mesh]);
                    objects.push(MapObject {
                        mesh,
                        pos: r.pos,
                        rot_y: r.rot_y,
                        centre,
                        radius,
                    });
                }
                CON_MISC => {
                    // A scrolling image is loaded where the map's water samples it.
                    if r.words[0] == MISC_SCROLL {
                        let name = usize::try_from(r.words[1])
                            .ok()
                            .and_then(|k| SCROLL_IMAGES.get(k))
                            .ok_or_else(|| {
                                invalid(format!("STAGE.CON {i}: no scroll image {}", r.words[1]))
                            })?;
                        let tim = vol.parse(&format!("{IMAGE}{name}"), Tim::parse)?;
                        scrolls.push(Scroll::new(&tim, [r.words[2] as i16, r.words[3] as i16]));
                        scrolling.push(tims.len());
                        tims.push(tim);
                    }
                    misc.push(r.words);
                }
                _ => {}
            }
        }
        let area = area.ok_or_else(|| invalid(format!("{}: no area", info.path("STAGE.CON"))))?;
        let map = vol.parse(&info.path("map.mad"), Model::parse)?;
        for part in map.parts {
            let (centre, radius) = bounds(&part.mesh);
            objects.push(MapObject {
                mesh: meshes.len(),
                pos: part.offset * 10.0,
                rot_y: 0.0,
                centre,
                radius,
            });
            meshes.push(part.mesh);
        }
        let textures = Textures::new(tims, scrolling);
        let path = info.path(&format!("IE_{}", layout + 1));
        let file = vol.read(&path)?;
        let (enemies, items) = layout_load(&area, &file, vol.edition())
            .map_err(|e| invalid(format!("{path}: {e}")))?;
        let map_image = vol.parse(&info.path("chizu.tim"), Tim::parse)?;
        Ok(Self {
            layout,
            map_image,
            area,
            area2,
            meshes,
            objects,
            misc,
            scrolls,
            textures,
            enemies,
            items,
        })
    }
}

const LAYOUT_MAX: usize = 30;
const LAYOUT_ENTRY: usize = 0x88;
const LAYOUT_PATH_MAX: usize = 7;
/// 30 item records after the enemies in the layout file.
const LAYOUT_ITEMS: usize = 5000;
const ITEM_SPAWN: usize = 0x14;

fn layout_load(
    area: &Area,
    file: &[u8],
    edition: Edition,
) -> io::Result<(Vec<Spawn>, Vec<ItemSpawn>)> {
    let s32 = |at| Ok::<_, io::Error>(le32(file, at)? as i32);
    let mut probe = Probe::default();
    let mut enemies = Vec::new();
    for e in (0..LAYOUT_MAX).map(|i| i * LAYOUT_ENTRY) {
        let kind = le16(file, e)? as i16;
        if kind == -1 {
            continue;
        }
        let path_num = usize::from(le16(file, e + 4)?);
        if path_num > LAYOUT_PATH_MAX {
            return Err(invalid(format!(
                "enemy at {e:#x}: {path_num} patrol points"
            )));
        }
        let path = (0..path_num)
            .map(|j| {
                let at = e + 0x18 + 0x10 * j;
                Ok(Vec2::new(s32(at)? as f32, s32(at + 8)? as f32))
            })
            .collect::<io::Result<_>>()?;
        let (x, y, z) = (s32(e + 8)?, s32(e + 0xc)?, s32(e + 0x10)?);
        let floor = area
            .floor(&mut probe, x, y, z, area::HIGH)
            .ok_or_else(|| invalid(format!("enemy at {e:#x}: no floor under ({x}, {y}, {z})")))?;
        enemies.push(Spawn {
            kind,
            think: le16(file, e + 2)?,
            pos: Vec3::new(x as f32, floor as f32, z as f32),
            angle: angle(i32::from(le16(file, e + 0x14)? as i16)),
            path,
        });
    }
    let mut items = Vec::new();
    for at in (0..LAYOUT_MAX).map(|i| LAYOUT_ITEMS + i * ITEM_SPAWN) {
        let kind = s32(at)?;
        if kind == -1 {
            continue;
        }
        let kind = (usize::try_from(kind).ok())
            .and_then(|no| ItemKind::by_no(edition, no))
            .ok_or_else(|| invalid(format!("item at {at}: kind {kind}")))?;
        let pos = [s32(at + 4)?, s32(at + 8)?, s32(at + 0xc)?];
        if let Some(pos) = item_place(area, &mut probe, pos, edition.japan())
            .map_err(|e| invalid(format!("item at {at}: {e}")))?
        {
            items.push(ItemSpawn { kind, pos });
        }
    }
    Ok((enemies, items))
}

/// The floor near the point, else near one of 4 points 1000 off diagonally, else no item (Japan's:
/// the point as it is, without a floor under it no item); then the item drops on the floor under
/// that, and is left out if a floor is above it.
fn item_place(
    area: &Area,
    probe: &mut Probe,
    [x, y, z]: [i32; 3],
    jp: bool,
) -> io::Result<Option<Vec3>> {
    const DIAGONALS: [(i32, i32); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];
    let mut near = |(x, z): (i32, i32)| {
        let floor = area.floor(probe, x, y, z, area::HIGH)?;
        ((floor - y).abs() < 1000).then_some((x, floor, z))
    };
    let found = if jp {
        area.floor(probe, x, y, z, 0).map(|_| (x, y, z))
    } else {
        std::iter::once((x, z))
            .chain(DIAGONALS.map(|(dx, dz)| (x + dx * 1000, z + dz * 1000)))
            .find_map(&mut near)
    };
    let Some((x, y, z)) = found else {
        return Ok(None);
    };
    let y = area
        .floor(probe, x, y, z, 0)
        .ok_or_else(|| invalid(format!("no floor under ({x}, {y}, {z})")))?;
    let above = area.floor(probe, x, y, z, 0).is_some_and(|f| f < y);
    Ok((!above).then(|| Vec3::new(x as f32, y as f32, z as f32)))
}

/// The middle of the vertices' box and the distance from it to the farthest vertex.
fn bounds(mesh: &Mesh) -> (Vec3, f32) {
    let vertices = mesh.vertices.iter().map(|&v| Vec3::from(v));
    let (min, max) = vertices
        .clone()
        .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        });
    let centre = (min + max) / 2.0;
    let radius = vertices.map(|v| v.distance(centre)).fold(0.0, f32::max);
    (centre, radius)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vol::tests::vol;

    /// akindo (1) → jouka (2), the training (0) → akindo, sekisho (4) → bukeya (5), yamijou (10) —
    /// the last; Japan's temple (4) → jouka2 (5), yamijou (8) and the training (9) — the last, but
    /// only yamijou ends the game.
    #[test]
    fn the_next_stage_goes_by_the_numbers() {
        let next = |edition, stages: [Stage; 4]| stages.map(|s| s.next(edition));
        assert_eq!(
            next(
                Edition::Eu,
                [Stage::Akindo, Stage::Tanren, Stage::Sekisho, Stage::Yamijou],
            ),
            [
                Some(Stage::Jouka),
                Some(Stage::Akindo),
                Some(Stage::Bukeya),
                None,
            ]
        );
        assert_eq!(
            next(
                Edition::Jp,
                [Stage::Akindo, Stage::Temple, Stage::Yamijou, Stage::Tanren],
            ),
            [Some(Stage::Jouka), Some(Stage::Jouka2), None, None,]
        );
        assert!(Stage::Yamijou.is_last(Edition::Jp));
        assert!(!Stage::Tanren.is_last(Edition::Jp));
    }

    const CON_HUMAN: i16 = 3;
    const CON_ITEM: i16 = 4;
    const CON_TEXTURE: i16 = 5;

    /// And every textured polygon finds its image, but `jouka2`'s 16 across several images and
    /// `castle`'s 321 partly where none is (Japan's: one of `akindo`) — their page
    /// (`Textures::resolve`).
    #[test]
    fn every_stage_loads_without_humans_items_or_textures_in_its_map() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let edition = vol.edition();
        let mut whole = Vec::new();
        for &stage in edition.stages() {
            let info = stage.info(edition);
            let con = vol.read(&info.path("STAGE.CON")).unwrap();
            assert!(
                records(&con)
                    .unwrap()
                    .iter()
                    .all(|r| ![CON_HUMAN, CON_ITEM, CON_TEXTURE].contains(&r.kind)),
                "{}",
                info.dir
            );
            let map = Map::load(&mut vol, stage, 0).unwrap_or_else(|e| panic!("{}: {e}", info.dir));
            let textured = (map.meshes.iter())
                .flat_map(|mesh| &mesh.polygons)
                .filter(|p| p.texture.is_some());
            let mut pages = 0;
            for p in textured {
                let (key, _) = (map.textures.resolve(p))
                    .unwrap_or_else(|| panic!("{}: {:?}", info.dir, p.texture));
                pages += usize::from(map.textures.whole_page(key));
            }
            if pages != 0 {
                whole.push((info.dir, pages));
            }
            for layout in 1..3 {
                let path = info.path(&format!("IE_{}", layout + 1));
                let (enemies, items) = layout_load(&map.area, &vol.read(&path).unwrap(), edition)
                    .unwrap_or_else(|e| panic!("{path}: {e}"));
                assert!(
                    (!enemies.is_empty()) && (items.len() <= LAYOUT_MAX),
                    "{path}"
                );
            }
        }
        let expected: &[_] = match edition {
            Edition::Eu | Edition::Us => &[("jouka2", 16), ("castle", 321)],
            Edition::Jp | Edition::Jp1 => &[("akindo", 1)],
        };
        assert_eq!(whole, expected);
    }

    /// Seen from the origin down +z: depth limits, the screen with the sphere's margin, `centre`
    /// moving the sphere.
    #[test]
    fn map_visible_culls_spheres() {
        let at = |x, y, z, raise| MapObject {
            mesh: 0,
            pos: Vec3::new(x, y, z),
            rot_y: 0.0,
            centre: Vec3::new(0.0, raise, 0.0),
            radius: 100.0,
        };
        let visible = |o: MapObject| o.visible(Vec3::ZERO, Mat4::IDENTITY, Vec2::ONE, false);
        assert!(visible(at(0.0, 0.0, 5000.0, 0.0)));
        assert!(visible(at(0.0, 0.0, 3000.0, 0.0)));
        assert!(!visible(at(0.0, 0.0, -1000.0, 0.0)));
        assert!(!visible(at(0.0, 0.0, 17200.0, 0.0)));
        assert!(!visible(at(3000.0, 0.0, 5000.0, 0.0)));
        assert!(!visible(at(0.0, 2500.0, 5000.0, 0.0)));
        assert!(visible(at(0.0, 2500.0, 5000.0, -2500.0)));
        // 129 rows down at y = 2200: past 120 + 6, inside 128 + 6.
        assert!(visible(at(0.0, 2200.0, 5000.0, 0.0)));
        // 16:9 shows 4/3 wider: past 160 + 6 on screen at x = 3500, inside 213 + 6.
        let wide = at(3500.0, 0.0, 5000.0, 0.0);
        assert!(!wide.visible(Vec3::ZERO, Mat4::IDENTITY, Vec2::ONE, false));
        assert!(wide.visible(Vec3::ZERO, Mat4::IDENTITY, crate::widen(16.0 / 9.0), false));
        // Its near side within the depth, its centre past 30000 along z: Japan's sees it.
        let big = MapObject {
            radius: 14000.0,
            ..at(0.0, 0.0, 30500.0, 0.0)
        };
        assert!(!big.visible(Vec3::ZERO, Mat4::IDENTITY, Vec2::ONE, false));
        assert!(big.visible(Vec3::ZERO, Mat4::IDENTITY, Vec2::ONE, true));
    }
}
