//! Collision boxes of models: axis-aligned boxes checked pairwise once a tick.

use std::ops::{Index, IndexMut};

use glam::IVec3;

pub const MAX: usize = 80;

bitflags::bitflags! {
    /// The kind of a box; empty — a body that pushes.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Kind: u8 {
        /// A weapon strike.
        const STRIKE = 0x01;
        /// Can be stood on.
        const SOLID = 0x04;
        /// Does not push.
        const PASS = 0x08;
    }
}

/// An overlap in `Collision::hits`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// The other box's.
    pub kind: Kind,
    /// Already given by `next`.
    pub seen: bool,
}

/// Whose box it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A character's (`Human::id`) body (`part: None`) or the part with its weapon's box.
    Human { human: usize, part: Option<usize> },
    /// The item in item slot `i`.
    Item(usize),
    /// The mechanism `Misc::list[i]`.
    Misc(usize),
}

impl Owner {
    pub fn body(human: usize) -> Self {
        Self::Human { human, part: None }
    }

    /// The character whose box it is.
    pub fn human(self) -> Option<usize> {
        match self {
            Self::Human { human, .. } => Some(human),
            Self::Item(_) | Self::Misc(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Collision {
    pub owner: Owner,
    /// Centre in the world, as of the last `update` that found the box active.
    pub pos: IVec3,
    /// The centre in the owner part's space (a weapon's box).
    pub ofs: IVec3,
    /// Half sizes.
    pub size: IVec3,
    /// What the others get in their `hits`.
    pub kind: Kind,
    /// Of the owner model: an inactive box neither hits nor is hit, and keeps the last results.
    pub active: bool,
    /// By the index of the other box: the overlap with it.
    pub hits: [Option<Hit>; MAX],
    /// Overlaps in the last `update`.
    pub hit_count: usize,
}

/// The boxes; a box is known by its index, which `delete` of another box can change.
#[derive(Debug, Default)]
pub struct Collisions(Vec<Collision>);

impl Collisions {
    /// A new active box of size 0 and kind 0 at the end; the owner's box as it is if it has one.
    pub fn regist(&mut self, owner: Owner) -> usize {
        if let Some(i) = self.find(owner) {
            return i;
        }
        assert!(
            self.0.len() < MAX,
            "CONFLICT REGIST FAILURE: more than {MAX} collision boxes"
        );
        self.0.push(Collision {
            owner,
            pos: IVec3::ZERO,
            ofs: IVec3::ZERO,
            size: IVec3::ZERO,
            kind: Kind::empty(),
            active: true,
            hits: [None; MAX],
            hit_count: 0,
        });
        self.0.len() - 1
    }

    /// The index of the owner's box.
    pub fn find(&self, owner: Owner) -> Option<usize> {
        self.0.iter().position(|c| c.owner == owner)
    }

    /// Removes the owner's box, if it has one: the last box takes its place. `hits` of the others
    /// still name boxes by their old indices until the next `update`.
    pub fn delete(&mut self, owner: Owner) {
        if let Some(i) = self.find(owner) {
            self.0.swap_remove(i);
        }
    }

    /// The boxes of character `from` become `to`'s.
    pub fn rename(&mut self, from: usize, to: usize) {
        for c in &mut self.0 {
            if let Owner::Human { human, .. } = &mut c.owner
                && *human == from
            {
                *human = to;
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Collision> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `centers[i]` — the centre of box `i` now (read only for active boxes); active boxes overlap
    /// if they are no farther apart than the sum of their half sizes on every axis.
    pub fn update(&mut self, centers: &[IVec3]) {
        assert_eq!(
            centers.len(),
            self.0.len(),
            "a centre for every collision box"
        );
        for (c, &pos) in self.0.iter_mut().zip(centers) {
            if c.active {
                c.hits = [None; MAX];
                c.hit_count = 0;
                c.pos = pos;
            }
        }
        for i in 0..self.0.len() {
            for j in i + 1..self.0.len() {
                let (p, q) = (&self.0[i], &self.0[j]);
                if (!p.active)
                    || (!q.active)
                    || q.pos
                        .wrapping_sub(p.pos)
                        .map(i32::wrapping_abs)
                        .cmpgt(p.size + q.size)
                        .any()
                {
                    continue;
                }
                let (p_kind, q_kind) = (p.kind, q.kind);
                for (a, b, kind) in [(i, j, q_kind), (j, i, p_kind)] {
                    let a = &mut self.0[a];
                    a.hits[b] = Some(Hit { kind, seen: false });
                    a.hit_count += 1;
                }
            }
        }
    }

    /// The next overlap of box `c`: `from` — that box, if it overlapped `c`; `None` — the first not
    /// yet given among the first `hit_count` overlaps. Marks it `seen`; returns its index and its
    /// centre relative to `c`'s.
    pub fn next(&mut self, c: usize, from: Option<usize>) -> Option<(usize, IVec3)> {
        let a = &self.0[c];
        if !a.active {
            return None;
        }
        let i = match from {
            Some(i) => i,
            None => {
                let mut given = a.hits[..self.0.len()]
                    .iter()
                    .enumerate()
                    .filter_map(|(i, h)| Some((i, (*h)?)));
                let (i, _) = given.by_ref().take(a.hit_count).find(|(_, h)| !h.seen)?;
                i
            }
        };
        if (i >= self.0.len()) || a.hits[i].is_none() {
            return None;
        }
        let delta = self.0[i].pos - a.pos;
        if let Some(h) = &mut self.0[c].hits[i] {
            h.seen = true;
        }
        Some((i, delta))
    }
}

impl Collision {
    /// Overlapped anything in the last `update`.
    pub fn hit(&self) -> bool {
        self.hit_count > 0
    }
}

impl Index<usize> for Collisions {
    type Output = Collision;

    fn index(&self, i: usize) -> &Collision {
        &self.0[i]
    }
}

impl IndexMut<usize> for Collisions {
    fn index_mut(&mut self, i: usize) -> &mut Collision {
        &mut self.0[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn set(kind: Kind) -> Option<Hit> {
        Some(Hit { kind, seen: false })
    }

    #[test]
    fn next_gives_each_overlap_once() {
        let mut collisions = Collisions::default();
        for (i, (size, kind)) in [(100, Kind::empty()), (100, Kind::STRIKE), (100, Kind::PASS)]
            .into_iter()
            .enumerate()
        {
            let c = collisions.regist(Owner::body(i));
            collisions[c].size = IVec3::splat(size);
            collisions[c].kind = kind;
        }
        // 0 overlaps 1 and 2; 1 and 2 are 300 apart.
        collisions.update(&[IVec3::ZERO, IVec3::new(150, 0, 0), IVec3::new(-150, 10, 0)]);
        assert_eq!(
            collisions[0].hits[..3],
            [None, set(Kind::STRIKE), set(Kind::PASS)]
        );
        assert_eq!(collisions[1].hits[..3], [set(Kind::empty()), None, None]);
        assert_eq!(collisions[0].hit_count, 2);
        assert_eq!(collisions.next(0, None), Some((1, IVec3::new(150, 0, 0))));
        assert_eq!(collisions.next(0, None), Some((2, IVec3::new(-150, 10, 0))));
        assert_eq!(collisions.next(0, None), None);
        // A given box is given again on request, but not one without an overlap.
        assert_eq!(
            collisions.next(0, Some(1)),
            Some((1, IVec3::new(150, 0, 0)))
        );
        assert_eq!(collisions.next(1, Some(2)), None);
        assert_eq!(collisions.next(1, Some(3)), None);
        collisions[2].active = false;
        assert_eq!(collisions.next(2, None), None);
        // An inactive box keeps its results; the others forget it.
        collisions.update(&[IVec3::ZERO; 3]);
        assert_eq!(collisions[0].hits[..3], [None, set(Kind::STRIKE), None]);
        assert_eq!(collisions[2].hits[..3], [set(Kind::empty()), None, None]);
        assert!(collisions[2].hit());
    }

    #[test]
    fn delete_moves_the_last_box() {
        let mut collisions = Collisions::default();
        for (i, kind) in [Kind::empty(), Kind::STRIKE, Kind::PASS]
            .into_iter()
            .enumerate()
        {
            let c = collisions.regist(Owner::body(i));
            collisions[c].kind = kind;
        }
        // Registered again: the same box.
        assert_eq!(collisions.regist(Owner::body(1)), 1);
        collisions.delete(Owner::body(0));
        assert_eq!(
            (collisions[0].kind, collisions.find(Owner::body(2))),
            (Kind::PASS, Some(0))
        );
        collisions.delete(Owner::body(0));
        collisions.delete(Owner::body(1));
        assert_eq!(collisions.len(), 1);
    }

    #[test]
    #[should_panic(expected = "CONFLICT REGIST FAILURE")]
    fn regist_fails_past_the_limit() {
        let mut collisions = Collisions::default();
        for i in 0..=MAX {
            collisions.regist(Owner::body(i));
        }
    }
}
