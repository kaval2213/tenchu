use super::*;

impl Human {
    /// Blood of `n` drops at `pos`; Japan's — at `vel` (EU's have none).
    pub(super) fn bleed(
        &self,
        pos: IVec3,
        vel: [i16; 3],
        (n, life): (i16, i16),
        area: &Area,
        shared: &mut Shared,
    ) {
        let (probe, rand) = (&mut shared.probe, &mut shared.rand);
        if shared.tables.edition.japan() {
            area.floor(probe, pos.x, pos.y, pos.z, 0);
            shared
                .effects
                .blood_jp(pos, vel, (n, life), *area.get(probe.at), rand);
        } else {
            shared.effects.blood(pos, n, life, area, probe, rand);
        }
    }

    /// Dust at its feet.
    pub(super) fn dust(&self, spread: i32, slow: i32, n: i16, shared: &mut Shared) {
        // Japan's has no dust.
        if shared.tables.edition.japan() {
            return;
        }
        let pos = self.pos.as_ivec3();
        shared.effects.dust(pos, spread, slow, n, &mut shared.rand);
    }

    /// `n` splashes on its floor round its feet, living 6 ticks (`random_len` — 10..30).
    pub(super) fn splashes(&self, n: usize, random_len: bool, shared: &mut Shared) {
        let r = i32::from(self.radius);
        let y = self.area.floor.unwrap_or(i32::MIN);
        let rand = &mut shared.rand;
        for _ in 0..n {
            let x = self.pos.x as i32 + rand.rand() % r * 2 - r;
            let z = self.pos.z as i32 + rand.rand() % r * 2 - r;
            let w = ((rand.rand() & 7) << 12) as i16;
            let h = ((rand.rand() & 7) << 12) as i16;
            let len = if random_len { rand.rand() % 20 + 10 } else { 6 };
            shared.effects.splash(IVec3::new(x, y, z), w, h, len as u8);
        }
    }

    /// Without a floor, or with its root below it, it is in shallow water — splashes on odd ticks
    /// while it moves or lands on the floor (swimming — wider and lower, but at Japan); on
    /// `area::FX` — `area_fx`; elsewhere its shadow, smaller the higher it is.
    pub(super) fn floor_fx(&mut self, shared: &mut Shared) {
        // Japan's comes after the move and the draw.
        let jp = shared.tables.edition.japan();
        let part0 = if jp { self.world() } else { self.drawn() }[0]
            .w_axis
            .truncate();
        let mut pos = part0.floor().as_ivec3();
        if self.area.floor.is_none_or(|floor| floor < pos.y) {
            self.area.flags |= area::SHALLOW;
        }
        pos.y = self.area.floor.unwrap_or(i32::MIN);
        let on_floor = self.area.dy == 0;
        if self.area.flags & area::SHALLOW != 0 {
            if ((self.vel.x != 0.0)
                || (self.vel.y != 0.0)
                || matches!(self.motion.id, Some(MOTION_LAND | MOTION_STRIKE_AIR_LAND)))
                && on_floor
                && (shared.frame & 1 != 0)
            {
                let rand = &mut shared.rand;
                let spread = if (self.action == Action::Swim) && !jp {
                    pos.y += 100;
                    300
                } else {
                    100
                };
                pos.x += rand.pm(spread);
                pos.z += rand.pm(spread);
                shared.effects.splash(pos, 0x2000, 0x2000, 4);
            }
        } else if self.area.flags & area::FX != 0 {
            if !on_floor {
                return;
            }
            if shared.frame & 0x3f == 1 {
                self.area_fx(true, shared);
            } else if shared.frame & 0xf == 0 {
                self.area_fx(false, shared);
            }
        } else {
            let depth = -self.motion.height as i32;
            let scale = if jp { (depth << 12) / 800 } else { depth * 4 } - (self.area.dy >> 1);
            let under = self.under(UnderKind::Shadow, part0, pos.y, scale, shared);
            shared.effects.under.push(under);
        }
    }

    /// `Under` of `kind` on the floor at `y`, sloping as the floor under it.
    fn under(&self, kind: UnderKind, part0: Vec3, y: i32, scale: i32, shared: &Shared) -> Under {
        let down = self.area.down;
        // The original tilts by any `down` but 0, turned by −1 where the table has no direction.
        let down = (down != 0).then(|| shared.tables.wall_dirs[usize::from(down)].unwrap_or(-1));
        Under::new(self.id, kind, part0, y, down, scale)
    }

    /// The pool under the dead lying still grows in `mind.pool` to 0x1000, none in water; on
    /// `area::FX` — `area_fx`.
    pub(super) fn blood_pool(&mut self, shared: &mut Shared) {
        // The original keeps the pool in the goal's x: the dead has no goal.
        self.mind.goal = None;
        let size = &mut self.mind.pool;
        if (self.motion.loops >= 0)
            || (self.area.flags & (area::WATER | area::SHALLOW) != 0)
            || (*size < 0.0)
        {
            *size = 0.0;
        } else if self.area.flags & area::FX != 0 {
            if shared.frame & 0xf == 0 {
                self.area_fx(false, shared);
            }
        } else {
            *size = (*size + 136.0).min(4096.0);
            let size = *size as i32;
            let scale = size * -self.motion.height as i32 / 1024 - (self.area.dy >> 1);
            let part0 = self.drawn()[0].w_axis.truncate();
            let under = self.under(
                UnderKind::BloodPool,
                part0,
                self.last.pos.y as i32,
                scale,
                shared,
            );
            shared.effects.under.push(under);
        }
    }

    /// Fire from 100 above it going its way (`shot`), or a flare on a random part and sparks up
    /// from it. The flare thunders where it stands.
    fn area_fx(&self, shot: bool, shared: &mut Shared) {
        if shot {
            let from = self.pos.as_ivec3().wrapping_sub(IVec3::new(0, 100, 0));
            let vel = IVec3::new(self.vel.x as i32, -15, self.vel.z as i32);
            item::blast(self.id, from, vel, shared);
            return;
        }
        let rand = &mut shared.rand;
        let part = rand.rand() as usize % self.model.parts.len();
        let pos = IVec3::new(rand.pm(100), rand.pm(100), rand.pm(100));
        let t = (rand.rand() % 60 + 60) as i16;
        shared.effects.flare(
            pos,
            0x3000,
            t,
            At::Part {
                human: self.id,
                part,
            },
        );
        let spray = Spray {
            vel: [0, -60, 0],
            spread: 100,
            n: 10,
            life: 30,
            color: 0x64643C,
        };
        let at = self.drawn()[part].w_axis.truncate().floor().as_ivec3();
        shared.effects.spray(at, &spray, &mut shared.rand);
        // At its model's place, not `pos` itself: the player's too is heard by distance.
        shared
            .sound
            .se_3d(SE_THUNDER, Some(self.pos), &shared.camera);
    }
}
