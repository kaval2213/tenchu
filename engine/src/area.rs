//! Floor areas (`.ACM`): layers of boxes by height, and the original's
//! queries of them. Area units are world / 10, y down.

use std::io;

use glam::{I16Vec3, IVec3};

use crate::ONE;
use crate::edition::Edition;
use crate::tim::{le16, le32};
use crate::vol::invalid;

/// Query flags of `Area::floor`: also find a floor up to 1500 above the point.
pub const HIGH: u16 = 0x01;
/// Keep a floor more than 1000 above the point; `check`: a drop is not a wall, and without a floor
/// the corners are still probed.
pub const DEEP: u16 = 0x04;
/// The first box under the point; a full-mask box gives its `y` without the slope.
pub const FIRST: u16 = 0x08;
/// First the box of the previous query (`Probe::at`) if `y` is the same, without the box's flags.
pub const CACHE: u16 = 0x10;

/// `Probe::flags` when no box is found.
pub const NONE: u16 = 0x0081;
/// The kind of surface, one bit of `NO_FLOOR`, `WATER`, shallow water or plain floor.
pub const SURFACE: u16 = 0x007f;
pub const NO_FLOOR: u16 = 0x0002;
/// Deep water: swim.
pub const WATER: u16 = 0x0004;
/// Shallow water: splashes, the stance's other step sound.
pub const SHALLOW: u16 = 0x0008;
/// A deadly drop: at its bottom the death motion.
pub const PIT: u16 = 0x0200;
/// Fire or sparks underfoot (`Human::floor_fx`): the AI jumps.
pub const FX: u16 = 0x0100;
const TOP: u16 = 0x2000;
const SLOPE_X: u16 = 0x4000;
const SLOPE_Z: u16 = 0x8000;
/// A slope across the whole box.
pub const SLOPE: u16 = SLOPE_X | SLOPE_Z;

/// `Ground::wall`/`up`/`down`: all 4 corners.
pub const ALL_CORNERS: u8 = 0xf;
/// `FloorBox::mask`: every cell.
const FULL_MASK: u16 = 0xFFFF;

/// A box of an area: the layer and its place in the layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoxId {
    pub layer: usize,
    pub index: usize,
}

/// What `Area::floor` keeps between queries. The default is the state the area's load leaves.
#[derive(Clone, Debug, Default)]
pub struct Probe {
    /// `y / 10` of the last query (`HIGH` included).
    pub last_y: i32,
    /// The last box that holds the point of a query, whether or not it gave the floor.
    pub at: BoxId,
    /// The flags of the box that gave the floor, `NONE` — none.
    pub flags: u16,
}

/// Floor around a point: the corner bits follow `(±1, ±1)` in the order (−1, −1), (1, −1), (−1, 1),
/// (1, 1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ground {
    pub floor: Option<i32>,
    /// `floor − y`, 0 without a floor.
    pub dy: i32,
    pub flags: u16,
    /// Corners without a floor, or with a drop of more than 500 below the point.
    pub wall: u8,
    /// Corners with a greater floor `y` than under the point.
    pub up: u8,
    /// Corners with a smaller floor `y`.
    pub down: u8,
    pub at: BoxId,
}

pub struct Area {
    /// By `y`, strictly ascending on the disc.
    layers: Vec<Layer>,
    /// Japan's queries are its own.
    jp: bool,
}

struct Layer {
    /// Lowest floor of the layer's boxes, +2 as the original's load makes it.
    y: i16,
    rect: Rect,
    /// By `z0`.
    boxes: Vec<FloorBox>,
    /// The first box of each 4×4 cell of the layer's rectangle, `[z][x]`.
    grid: Option<[[Option<u16>; 4]; 4]>,
}

/// An x, z rectangle in area units, edges included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x0: i16,
    z0: i16,
    x1: i16,
    z1: i16,
}

/// A box of a layer; as `Area::floor_at`'s cache — a copy, of either area (a pointer in the
/// original).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FloorBox {
    y: i16,
    /// Rise over the whole width along x or z.
    slope: i16,
    rect: Rect,
    flags: u16,
    /// 4×4 cells, bit `z * 4 + x`.
    mask: u16,
}

impl Area {
    pub fn parse(data: &[u8], edition: Edition) -> io::Result<Self> {
        let jp = matches!(edition, Edition::Jp | Edition::Jp1);
        let s16 = |at: usize| Ok::<_, io::Error>(le16(data, at)? as i16);
        let mut layers = Vec::new();
        for at in (0..).step_by(0x10) {
            let off = le32(data, at + 4)? as usize;
            if off == 0 {
                break;
            }
            let num = s16(at + 2)?;
            let (boxes, grid) = if num < 0 {
                if (s16(at + 0xC)? <= s16(at + 8)?) || (s16(at + 0xE)? <= s16(at + 0xA)?) {
                    return Err(invalid(format!(
                        "area layer {}: empty grid rectangle",
                        at / 0x10
                    )));
                }
                let mut grid = [[None; 4]; 4];
                for (i, start) in grid.as_flattened_mut().iter_mut().enumerate() {
                    *start = u16::try_from(s16(off + 4 + 2 * i)?).ok();
                }
                (le32(data, off)? as usize, Some(grid))
            } else {
                (off, None)
            };
            let boxes = (0..usize::from(num.unsigned_abs()))
                .map(|i| {
                    let at = boxes + 0x10 * i;
                    data.get(at..at + 0x10)
                        .map(|b| FloorBox::parse(b.try_into().unwrap()))
                        .ok_or_else(|| invalid(format!("area box at {at:#x}: past the end")))
                })
                .collect::<io::Result<_>>()?;
            layers.push(Layer {
                y: s16(at)?.wrapping_add(if jp { 0 } else { 2 }),
                rect: Rect {
                    x0: s16(at + 8)?,
                    z0: s16(at + 0xA)?,
                    x1: s16(at + 0xC)?,
                    z1: s16(at + 0xE)?,
                },
                boxes,
                grid,
            });
        }
        Ok(Self { layers, jp })
    }

    /// Floor `y` under the world point: down from the point (`HIGH`: from 1500 above it), the first
    /// layer with a box under it gives the highest floor below the point there. `None` — no box,
    /// `NO_FLOOR`, or the floor more than 1000 above the point without `DEEP`.
    pub fn floor(&self, probe: &mut Probe, x: i32, y: i32, z: i32, flags: u16) -> Option<i32> {
        if self.jp {
            return self.floor_jp(probe, x, y, z, flags);
        }
        let (x, z) = (x / 10, z / 10);
        let mut y10 = y / 10;
        probe.flags = NONE;
        if flags & HIGH != 0 {
            y10 -= 150;
        }
        let mut found = None;
        if (y10 == probe.last_y) && (flags & CACHE != 0) {
            let b = self.get(probe.at);
            if b.rect.holds(x, z) {
                found = b.height(x, z);
                // The original keeps `NONE` here: `NO_FLOOR` from the cache gave a floor.
                if found.is_some() {
                    probe.flags = b.flags;
                }
            }
        }
        probe.last_y = y10;
        // The original starts from the last layer found; with strictly ascending `y` that is the
        // same layer.
        let start = self.layers.partition_point(|l| i32::from(l.y) < y10);
        for (l, layer) in self.layers.iter().enumerate().skip(start) {
            if found.is_some() {
                break;
            }
            if !layer.rect.holds(x, z) {
                continue;
            }
            let Some(first) = layer.first(x, z) else {
                continue;
            };
            for (index, b) in layer.boxes(x, z, first) {
                probe.at = BoxId { layer: l, index };
                if flags & FIRST != 0 {
                    found = if b.mask == FULL_MASK {
                        Some(i32::from(b.y))
                    } else {
                        b.height(x, z)
                    };
                    probe.flags = b.flags;
                    break;
                }
                if let Some(t) = b.height(x, z)
                    && (found.is_none_or(|h| t < h))
                    && (t >= y10)
                {
                    probe.flags = b.flags;
                    found = Some(t);
                    if b.flags & TOP != 0 {
                        break;
                    }
                }
            }
        }
        floor_of(found, probe, y, flags)
    }

    /// Japan's `floor`: without `CACHE` and `FIRST`; in the last query's layer its box first,
    /// whatever its height; the first box holding the point counts even above it, and only a box
    /// that gives the floor becomes `Probe::at`.
    fn floor_jp(&self, probe: &mut Probe, x: i32, y: i32, z: i32, flags: u16) -> Option<i32> {
        let (x, z) = (x / 10, z / 10);
        let mut y10 = y / 10;
        probe.flags = NONE;
        if flags & HIGH != 0 {
            y10 -= 150;
        }
        let mut found = None;
        let start = self.layers.partition_point(|l| i32::from(l.y) < y10);
        for (l, layer) in self.layers.iter().enumerate().skip(start) {
            if found.is_some() {
                break;
            }
            if !layer.rect.holds(x, z) {
                continue;
            }
            if l == probe.at.layer {
                let b = self.get(probe.at);
                if b.rect.holds(x, z)
                    && let Some(h) = b.height(x, z)
                {
                    probe.flags = b.flags;
                    found = Some(h);
                    break;
                }
            }
            let Some(first) = layer.first(x, z) else {
                continue;
            };
            for (index, b) in layer.boxes(x, z, first) {
                let t = b.height(x, z);
                if found.is_none_or(|h| t.is_some_and(|t| (t < h) && (t >= y10))) {
                    probe.at = BoxId { layer: l, index };
                    probe.flags = b.flags;
                    found = t;
                    if b.flags & TOP != 0 {
                        break;
                    }
                }
            }
        }
        floor_of(found, probe, y, flags)
    }

    /// The floor under `pos` and at the 4 corners `radius` off diagonally.
    pub fn check(&self, probe: &mut Probe, pos: IVec3, radius: i32, flags: u16) -> Ground {
        const CORNERS: [(i32, i32); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];
        let floor = self.floor(probe, pos.x, pos.y, pos.z, flags & !CACHE);
        let mut ground = Ground {
            floor,
            dy: floor.map_or(0, |f| f.wrapping_sub(pos.y)),
            flags: probe.flags,
            wall: 0,
            up: 0,
            down: 0,
            at: probe.at,
        };
        if floor.is_none() && (flags & DEEP == 0) {
            ground.flags = NO_FLOOR;
            (ground.wall, ground.up, ground.down) = (ALL_CORNERS, ALL_CORNERS, ALL_CORNERS);
            return ground;
        }
        for (i, (dx, dz)) in CORNERS.into_iter().enumerate() {
            let bit = 1 << i;
            match self.floor(
                probe,
                pos.x + dx * radius,
                pos.y,
                pos.z + dz * radius,
                flags,
            ) {
                None => ground.wall |= bit,
                Some(h)
                    if (h.wrapping_sub(pos.y) < -500)
                        && (flags & DEEP == 0)
                        && ((ground.flags | probe.flags) & SLOPE == 0) =>
                {
                    ground.wall |= bit
                }
                Some(h) if floor.is_none_or(|f| f < h) => ground.up |= bit,
                Some(h) if floor.is_some_and(|f| h < f) => ground.down |= bit,
                Some(_) => {}
            }
        }
        if self.jp && ((ground.up | ground.down) != 0) {
            ground.flags |= SLOPE;
        }
        ground
    }

    /// Steps `pos` by `step` while a floor is under it, at most `n` steps (`n > 0`). `None` — all
    /// steps had a floor, else the last point that had one.
    pub fn ray(&self, probe: &mut Probe, pos: IVec3, step: IVec3, n: i16) -> Option<IVec3> {
        let mut left = n;
        let mut p = pos;
        while let Some(floor) = self.floor(probe, p.x, p.y, p.z, 0) {
            let b = self.get(probe.at).rect;
            let top = match probe.at.layer {
                0 => -1_000_000,
                l => i32::from(self.layers[l - 1].y) * 10,
            };
            let within = |p: IVec3| {
                (p.x >= i32::from(b.x0) * 10)
                    && (p.x <= i32::from(b.x1) * 10)
                    && (p.y >= floor)
                    && (p.y <= top)
                    && (p.z >= i32::from(b.z0) * 10)
                    && (p.z <= i32::from(b.z1) * 10)
            };
            loop {
                p += step;
                left -= 1;
                if left == 0 {
                    return None;
                }
                if !within(p) {
                    break;
                }
            }
        }
        Some(p - step)
    }

    /// The floor under the point from the box `cache` if the point is in it and at most 2000 above
    /// it, else `floor` from 300 above the point; a full-mask box found under the point becomes the
    /// `cache`. Japan's cache holds the point at most 1500 above it and below it at any depth, and
    /// `floor` always drops it (`|` for `&`).
    pub fn floor_at(
        &self,
        probe: &mut Probe,
        cache: &mut Option<FloorBox>,
        pos: IVec3,
        flags: u16,
    ) -> Option<i32> {
        let (x10, y10, z10) = (pos.x / 10, pos.y / 10, pos.z / 10);
        let cached = cache.filter(|b| {
            let top = i32::from(b.y) - if self.jp { 150 } else { 200 };
            (y10 >= top) && (self.jp || (y10 <= i32::from(b.y))) && b.rect.holds(x10, z10)
        });
        match cached {
            None if self.jp => {
                *cache = None;
                self.floor(probe, pos.x, pos.y - 300, pos.z, flags)
            }
            None => {
                let h = self.floor(probe, pos.x, pos.y - 300, pos.z, flags);
                if h.is_some_and(|h| h >= pos.y) && (self.get(probe.at).mask == FULL_MASK) {
                    *cache = Some(*self.get(probe.at));
                }
                h
            }
            Some(b) if b.slope != 0 => b.height(x10, z10).map(|h| h * 10),
            Some(b) => Some(i32::from(b.y) * 10),
        }
    }

    /// Samples every 500 along `a → b`; the part of the way (`ONE` — all of it) to the first sample
    /// without a floor under it, and the last sample before it (`a` if none).
    pub fn line_of_sight(&self, probe: &mut Probe, a: IVec3, b: IVec3, flags: u16) -> (i32, IVec3) {
        let d = b - a;
        let step = 0x1F_4000 / vec_length(d);
        let mut cache = None;
        let mut last = a;
        let mut t = step;
        while t < ONE {
            let p = a + d * t / ONE;
            if self
                .floor_at(probe, &mut cache, p, flags)
                .is_none_or(|h| h < p.y)
            {
                break;
            }
            last = p;
            t += step;
        }
        (t, last)
    }

    /// Japan's MAIN `line_of_sight`: steps of about 500 along `a → b` (`s16` components); the steps
    /// left at the first one without a floor under it (0 — none), and the step before it.
    pub fn line_of_sight_jp(
        &self,
        probe: &mut Probe,
        a: IVec3,
        b: IVec3,
        flags: u16,
    ) -> (i32, IVec3) {
        let d = (b - a).map(|v| i32::from(v as i16));
        let s = d.wrapping_mul(d);
        let mut n = (square_root0(s.x.wrapping_add(s.y).wrapping_add(s.z)) / 500).max(1);
        let step = d / n;
        let mut p = a;
        while n > 0 {
            p += step;
            if self
                .floor_at(probe, &mut None, p, flags)
                .is_none_or(|h| h < p.y)
            {
                p -= step;
                break;
            }
            n -= 1;
        }
        (n, p)
    }

    /// The floor `y` of box `at`'s plane at `(x, z)` in area units (world / 10), mask or not.
    pub fn surface(&self, at: BoxId, x: i32, z: i32) -> i32 {
        self.get(at).surface(x, z) * 10
    }

    pub(crate) fn get(&self, id: BoxId) -> &FloorBox {
        &self.layers[id.layer].boxes[id.index]
    }
}

/// The end of `floor`: the floor in world units, `None` for no box, `NO_FLOOR`, or more than 1000
/// above `y` without `DEEP`.
fn floor_of(found: Option<i32>, probe: &Probe, y: i32, flags: u16) -> Option<i32> {
    let h = found? * 10;
    if (probe.flags & NO_FLOOR != 0) || ((h.wrapping_sub(y) < -1000) && (flags & DEEP == 0)) {
        return None;
    }
    Some(h)
}

/// Coarse to 256 when a component is over 4096.
pub(crate) fn vec_length(v: IVec3) -> i32 {
    let sqrt = |v: IVec3| {
        let s = v.wrapping_mul(v);
        square_root0(s.x.wrapping_add(s.y).wrapping_add(s.z))
    };
    if v.map(i32::wrapping_abs).max_element() > 0x1000 {
        sqrt(v / 256) << 8
    } else {
        sqrt(v)
    }
}

/// As the console's GTE library: `v` scaled to 4096 by the inverse root of the top 8 bits `m` of
/// its square length (an even shift) from its table `⌊√(2³⁰ / m)⌋` — up to ~0.4 % longer than
/// float.
pub(crate) fn vector_normal_ss(v: I16Vec3) -> I16Vec3 {
    let v = v.as_ivec3();
    let s = v.wrapping_mul(v);
    let s = s.x.wrapping_add(s.y).wrapping_add(s.z);
    if s == 0 {
        return I16Vec3::ZERO;
    }
    let n = s.leading_zeros() & !1;
    let m = if n >= 24 {
        s << (n - 24)
    } else {
        s >> (24 - n)
    };
    let inv = ((1 << 30) / m).isqrt();
    ((v * inv) >> ((31 - n) >> 1)).as_i16vec3()
}

/// As the console's GTE library: the top 8 bits `m` of `v` (an even shift) through its table
/// `⌊512 √m⌋`, so up to ~0.4 % below the root.
pub(crate) fn square_root0(v: i32) -> i32 {
    if v == 0 {
        return 0;
    }
    let n = v.leading_zeros() & !1;
    let m = if n >= 24 {
        v << (n - 24)
    } else {
        v >> (24 - n)
    };
    let root = ((m as u32) << 18).isqrt();
    ((root << ((31 - n) >> 1)) >> 12) as i32
}

impl Layer {
    /// The first box to search for `(x, z)`: by the grid's cell, `None` — the cell has none.
    fn first(&self, x: i32, z: i32) -> Option<usize> {
        let Some(grid) = self.grid else {
            return Some(0);
        };
        let cell = |v: i32, v0: i16, v1: i16| {
            // `x == x1` gives cell 4: the original reads past the grid.
            ((v - i32::from(v0)) * 4 / (i32::from(v1) - i32::from(v0))).min(3) as usize
        };
        let r = self.rect;
        grid[cell(z, r.z0, r.z1)][cell(x, r.x0, r.x1)].map(usize::from)
    }

    /// From `first` on, the boxes holding `(x, z)` until one starts past `z`.
    fn boxes(&self, x: i32, z: i32, first: usize) -> impl Iterator<Item = (usize, &FloorBox)> {
        (self.boxes.iter().enumerate().skip(first))
            .take_while(move |(_, b)| z >= i32::from(b.rect.z0))
            .filter(move |(_, b)| b.rect.holds(x, z))
    }
}

impl Rect {
    fn holds(&self, x: i32, z: i32) -> bool {
        (x >= i32::from(self.x0))
            && (x <= i32::from(self.x1))
            && (z >= i32::from(self.z0))
            && (z <= i32::from(self.z1))
    }
}

impl FloorBox {
    /// As it lies in the area's file and in RAM.
    pub(crate) fn parse(b: [u8; 0x10]) -> Self {
        let s16 = |at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
        Self {
            y: s16(0),
            slope: s16(2),
            rect: Rect {
                x0: s16(4),
                z0: s16(6),
                x1: s16(8),
                z1: s16(0xA),
            },
            flags: s16(0xC) as u16,
            mask: s16(0xE) as u16,
        }
    }

    /// `(dx, wx, dz, wz)`: `(x, z)` off the box's corner and its widths, `s16` as in the original.
    fn offsets(&self, x: i32, z: i32) -> (i32, i32, i32, i32) {
        let r = self.rect;
        let dz = i32::from((z - i32::from(r.z0)) as i16);
        let wz = i32::from(r.z1.wrapping_sub(r.z0).wrapping_add(1));
        let dx = i32::from((x - i32::from(r.x0)) as i16);
        let wx = i32::from(r.x1.wrapping_sub(r.x0).wrapping_add(1));
        (dx, wx, dz, wz)
    }

    /// Area units at `(x, z)` inside the box, `None` — the cell is off the mask.
    fn height(&self, x: i32, z: i32) -> Option<i32> {
        let (dx, wx, dz, wz) = self.offsets(x, z);
        let cell = dz * 4 / wz * 4 + dx * 4 / wx;
        if self.mask & (1 << cell) == 0 {
            return None;
        }
        Some(self.surface(x, z))
    }

    /// Area units at `(x, z)` on the box's plane, mask or not.
    fn surface(&self, x: i32, z: i32) -> i32 {
        let (dx, wx, dz, wz) = self.offsets(x, z);
        let rise = match self.flags & (SLOPE_X | SLOPE_Z) {
            SLOPE_X => dx * i32::from(self.slope) / wx,
            SLOPE_Z => dz * i32::from(self.slope) / wz,
            _ => 0,
        };
        i32::from((i32::from(self.y) + rise) as i16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edition::Edition;
    use crate::vol::tests::{files, vol};

    #[test]
    fn every_area_parses_with_ascending_layers_and_valid_grids() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut vol = vol();
        let paths: Vec<_> = files(&vol)
            .into_iter()
            .filter(|p| p.ends_with(".ACM"))
            .collect();
        let expected = match vol.edition() {
            Edition::Eu | Edition::Us => 13,
            Edition::Jp | Edition::Jp1 => 9,
        };
        assert_eq!(paths.len(), expected);
        for path in paths {
            let area = Area::parse(&vol.read(&path).unwrap(), vol.edition()).unwrap();
            assert!(area.layers.windows(2).all(|w| w[0].y < w[1].y), "{path}");
            // The load leaves the last box on the data of layer 0: a box only if the layer is not a
            // grid.
            assert!(
                area.layers[0].grid.is_none() && (!area.layers[0].boxes.is_empty()),
                "{path}"
            );
            for layer in &area.layers {
                let mut grid = layer.grid.iter().flat_map(|g| g.as_flattened()).flatten();
                assert!(grid.all(|&s| usize::from(s) < layer.boxes.len()), "{path}");
            }
        }
    }

    fn akindo() -> Area {
        let mut vol = vol();
        let edition = vol.edition();
        Area::parse(&vol.read(r"STAGE\AKINDO\STAGE.ACM").unwrap(), edition).unwrap()
    }

    const fn at(layer: usize, index: usize) -> BoxId {
        BoxId { layer, index }
    }

    /// Points of `AKINDO`, each on one box (layer, box): world = area × 10.
    #[test]
    fn floor_follows_area_floor() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        let floor = |x, y, z, flags| {
            let mut probe = Probe::default();
            area.floor(&mut probe, x, y, z, flags)
                .map(|h| (h, probe.flags))
        };
        // (0, 1): flat, y −1200, x 200..400, z 1000..2200.
        assert_eq!(floor(3000, -13000, 16000, 0), Some((-12000, 1)));
        // The same floor, 1500 above the point: found with `HIGH`, but more than 1000 above.
        assert_eq!(floor(3000, -10500, 16000, HIGH), None);
        assert_eq!(floor(3000, -10500, 16000, HIGH | DEEP), Some((-12000, 1)));
        // (3, 1): slope X, y −900, slope −300, x 0..200: at x 100 −900 + 100 · −300 / 201 = −1049;
        // USA's is also `TOP`.
        let slope = match crate::data::tests::data().edition() {
            Edition::Eu => SLOPE_X | 1,
            _ => TOP | SLOPE_X | 1,
        };
        assert_eq!(floor(1000, -11000, 4000, 0), Some((-10490, slope)));
        // `FIRST` on a full-mask box drops the slope; Japan's has no `FIRST`.
        let first = if area.jp { -10490 } else { -9000 };
        assert_eq!(floor(1000, -11000, 4000, FIRST), Some((first, slope)));
        // (3, 4): `NO_FLOOR`.
        assert_eq!(floor(2000, -9000, 500, 0), None);
        // (18, 8): a grid layer, y −600.
        assert_eq!(floor(-40000, -6500, -33000, 0), Some((-6000, TOP | 1)));
        // (54, 2): mask 0x137, x 4400..4600, z −3000..−2800, y 50: cell (0, 0) is on, (0, 3) is
        // off.
        assert_eq!(floor(44100, 0, -29900, 0), Some((500, TOP | 4)));
        assert_eq!(floor(45900, 0, -29900, 0), None);
    }

    #[test]
    fn floor_keeps_the_state_of_area_floor() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        if area.jp {
            return;
        }
        let mut probe = Probe::default();
        // (54, 2) (USA — 61), the off cell, is the last layer: no floor, yet `FIRST` leaves the
        // box's flags.
        assert_eq!(area.floor(&mut probe, 45900, 0, -29900, 0), None);
        assert_eq!(
            (probe.at, probe.flags),
            (at(area.layers.len() - 1, 2), NONE)
        );
        assert_eq!(area.floor(&mut probe, 45900, 0, -29900, FIRST), None);
        assert_eq!(probe.flags, TOP | 4);
        // At area (200, 50) the slope (3, 1) holds the point but is below it; the `NO_FLOOR` box
        // (3, 4) (USA — (4, 0)) after it wins.
        let no_floor = match crate::data::tests::data().edition() {
            crate::edition::Edition::Eu => at(3, 4),
            _ => at(4, 0),
        };
        assert_eq!(area.floor(&mut probe, 2000, -9000, 500, 0), None);
        assert_eq!(
            (probe.at, probe.flags, probe.last_y),
            (no_floor, NO_FLOOR, -900)
        );
        // `CACHE` at the same `y`: the `NO_FLOOR` box keeps its flags, so no floor.
        assert_eq!(area.floor(&mut probe, 2000, -9000, 500, CACHE), None);
        assert_eq!((probe.at, probe.flags), (no_floor, NO_FLOOR));
        // Another `y` searches anew.
        assert_eq!(area.floor(&mut probe, 2000, -9010, 500, CACHE), None);
    }

    /// Japan's `floor` has no cache: the last query's box comes first, and the first box holding
    /// the point counts even above it.
    #[test]
    fn floor_starts_from_the_last_box_in_japan() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        if !area.jp {
            return;
        }
        // Japan's (16, 9) and (16, 10), slopes X and Z, both hold the point and both are above it.
        let (x, y, z) = (8250, -7160, 16250);
        let mut probe = Probe::default();
        assert_eq!(area.floor(&mut probe, x, y, z, DEEP), Some(-7370));
        assert_eq!((probe.at, probe.flags), (at(16, 9), SLOPE_X | 1));
        let mut probe = Probe {
            at: at(16, 10),
            ..Probe::default()
        };
        assert_eq!(area.floor(&mut probe, x, y, z, DEEP), Some(-7360));
        assert_eq!((probe.at, probe.flags), (at(16, 10), TOP | SLOPE_Z | 1));
    }

    #[test]
    fn check_probes_the_corners() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        let mut probe = Probe::default();
        // On (0, 1) by its edge x 200: the corners at x 195 are on the slope (3, 5): −900 + 195 ·
        // −300 / 201 = −1191. Japan's flags get `SLOPE` with any corner up or down.
        assert_eq!(
            area.check(&mut probe, IVec3::new(2050, -13000, 16000), 100, 0),
            Ground {
                floor: Some(-12000),
                dy: 1000,
                flags: if area.jp { SLOPE | 1 } else { 1 },
                wall: 0,
                up: 0b0101,
                down: 0,
                at: at(0, 1),
            }
        );
        let off = IVec3::new(900_000, 0, 900_000);
        let ground = area.check(&mut probe, off, 100, 0);
        assert_eq!((ground.floor, ground.flags), (None, NO_FLOOR));
        assert_eq!((ground.wall, ground.up, ground.down), (15, 15, 15));
        let ground = area.check(&mut probe, off, 100, DEEP);
        assert_eq!(
            (ground.flags, ground.wall, ground.up, ground.down),
            (NONE, 15, 0, 0)
        );
    }

    #[test]
    fn ray_stops_off_the_floor() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        let mut probe = Probe::default();
        let step = IVec3::new(10, 0, 0);
        // Ten steps on (0, 1).
        let roof = IVec3::new(3000, -12000, 16000);
        assert_eq!(area.ray(&mut probe, roof, step, 10), None);
        // No floor at the start: the point before it.
        let wall = IVec3::new(2000, -9000, 500);
        assert_eq!(area.ray(&mut probe, wall, step, 10), Some(wall - step));
    }

    #[test]
    fn vector_normal_ss_is_longer_than_float() {
        // A view of Japan's: float gives x −3067.
        assert_eq!(
            vector_normal_ss(I16Vec3::new(-1971, 130, 1741)),
            I16Vec3::new(-3077, 202, 2717),
        );
        assert_eq!(vector_normal_ss(I16Vec3::ZERO), I16Vec3::ZERO);
    }

    #[test]
    fn line_of_sight_breaks_without_a_floor() {
        if crate::data::tests::no_data() {
            return;
        }
        let area = akindo();
        let mut probe = Probe::default();
        // Along (0, 1), 500 above it: 8000 long, coarse `square_root0(31²)` = 30, 30 << 8 = 7680,
        // steps of 0x1F4000 / 7680 = 266, the last sample at 3990 — z 12000 + 8000 · 3990 / 4096.
        let a = IVec3::new(3000, -12500, 12000);
        assert_eq!(
            area.line_of_sight(&mut probe, a, IVec3::new(3000, -12500, 20000), 0),
            (4256, IVec3::new(3000, -12500, 19792))
        );
        // From the `NO_FLOOR` box (3, 4): the first sample, 500 on, is still in it.
        let a = IVec3::new(1000, -9500, 5000);
        assert_eq!(
            area.line_of_sight(&mut probe, a, IVec3::new(1000, -9500, 9000), 0),
            (512, a)
        );
        // Japan's MAIN counts the steps left: `square_root0(4000²)` = 3999, 7 steps.
        assert_eq!(
            area.line_of_sight_jp(&mut probe, a, IVec3::new(1000, -9500, 9000), 0),
            (7, a)
        );
        // `square_root0(8000²)` = 7999: 15 steps of 533, all over the floor.
        let a = IVec3::new(3000, -12500, 12000);
        assert_eq!(
            area.line_of_sight_jp(&mut probe, a, IVec3::new(3000, -12500, 20000), 0),
            (0, IVec3::new(3000, -12500, 19995))
        );
    }
}
