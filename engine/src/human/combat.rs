use super::*;

impl Human {
    /// Of those standing on a floor, the nearest one alive nearer than `dist` (and 20000), the
    /// first of equals; not the frozen nor civilians.
    pub(super) fn nearest<'o>(&self, others: &'o Others, dist: f32) -> Option<&'o Human> {
        if self.area.dy != 0 {
            return None;
        }
        others
            .iter()
            .filter(|e| {
                (e.action != Action::Death)
                    && (!e.frozen())
                    && (e.kind & HUMAN_G_MASK != HUMAN_G_CIVILIAN)
                    && (e.hp >= 0)
            })
            .map(|e| (e, ai::dist_xz(e.pos.xz() - self.pos.xz()) as f32))
            .filter(|&(_, d)| (d < dist) && (d < 20000.0))
            .fold(None, |best: Option<(&Human, f32)>, e| match best {
                Some(b) if b.1 <= e.1 => Some(b),
                _ => Some(e),
            })
            .map(|(e, _)| e)
    }

    /// Rikimaru and Ayame kill a calm enemy within reach at once — from behind, the front or the
    /// side, as each faces the other — and it dies in its scene where they stand; else a strike by
    /// the side held, from a crouch or a forward roll; the player's turns to the nearest within
    /// `HUMAN_TARGET_RANGE`.
    pub(super) fn attack_input(&mut self, t: &mut Tick, shared: &mut Shared, others: &mut Others) {
        let jp = shared.tables.edition.japan();
        if (self.kind <= HUMAN_T_AYAME)
            && let Some(h) = self.nearest(others, f32::from(self.radius) + HUMAN_KILL_REACH)
        {
            let victim = match h.kind & HUMAN_G_MASK {
                HUMAN_G_ALLY => (HUMAN_T_KERAI_KATANA..=HUMAN_T_KERAI_YUMI).contains(&h.kind),
                HUMAN_G_BOSS | HUMAN_G_CIVILIAN | HUMAN_G_ANIMAL => false,
                _ => true,
            };
            if victim
                && (!h.flags.contains(HumanFlags::ARMED))
                && (jp || (h.state == AiState::Idle))
                && (h.action != Action::Item)
                && (h.action != Action::Pose)
                && (h.pos.y == self.pos.y)
                && (self.area.wall == 0)
                && (self.area.up == 0)
                && (self.area.down == 0)
            {
                let id = h.id;
                let player = self.player_in(others).expect("a stage has the player").pos;
                // The look distance of each to the other; the victim's to the player, at Japan to
                // its own `look_at` (none — the player).
                let theirs = if !jp {
                    player
                } else if h.look_at == Some(Look::Human(self.id)) {
                    self.pos
                } else {
                    h.look_pos(others, &shared.items).unwrap_or(player)
                };
                let to = |from: &Human, to: Vec3| {
                    angle_to(to.x - from.pos.x, to.z - from.pos.z, from.rot.y).abs()
                };
                let (mine, theirs) = (to(self, h.pos), to(h, theirs));
                let ahead = angle(1000);
                let (mut no, mut killed) = if (theirs > ahead) && (mine < ahead) {
                    (MOTION_KILL_BEHIND, MOTION_KILLED_BEHIND)
                } else if (theirs < ahead) && (mine < ahead) {
                    (MOTION_KILL_FRONT, MOTION_KILLED_FRONT)
                } else {
                    (MOTION_KILL_SIDE, MOTION_KILLED_SIDE)
                };
                if self.kind == HUMAN_T_AYAME {
                    no += 3;
                    killed += 3;
                }
                self.look_at = Some(Look::Human(id));
                t.request(no, true);
                let h = others.get_mut(id).expect("the nearest is among the others");
                h.rot.y = self.rot.y;
                (h.pos.x, h.pos.z) = (self.pos.x, self.pos.z);
                if !jp {
                    h.hp = 0;
                }
                h.set_motion(killed, true, &shared.default);
                shared.collisions.delete(h.body_owner());
                shared.tally.stealth_kills += 1;
                return;
            }
        }
        let strike = if t.input.contains(Buttons::BACK) {
            if !self.motions.has(MOTION_STRIKE_B) {
                return;
            }
            MOTION_STRIKE_B
        } else if self.motion_no(t) == Some(MOTION_CROUCH) {
            if !self.motions.has(MOTION_STRIKE_CROUCH) {
                return;
            }
            MOTION_STRIKE_CROUCH
        } else if self.motion_no(t) == Some(MOTION_ARMED_ROLL_F) {
            let late = if jp { 5 } else { self.video.pick(9, 11) };
            if self.motion.frame >= late {
                return;
            }
            if self.motions.has(MOTION_STRIKE_ROLL) {
                MOTION_STRIKE_ROLL
            } else {
                MOTION_STRIKE
            }
        } else if t.input.contains(Buttons::FORWARD) {
            MOTION_STRIKE
        } else if t.input.contains(Buttons::RIGHT) {
            MOTION_STRIKE_R
        } else if t.input.contains(Buttons::LEFT) {
            MOTION_STRIKE_L
        } else {
            MOTION_STRIKE
        };
        t.request(strike, true);
        if self.player {
            self.look_at = self
                .nearest(others, HUMAN_TARGET_RANGE)
                .map(|e| Look::Human(e.id));
        }
    }

    /// The attack table's row of the animation of `id`, `None` — the table's end.
    pub(super) fn attack_index(&self, id: Option<i16>, shared: &Shared) -> Option<usize> {
        let no = self.motions.number(id?);
        shared.tables.attacks.iter().position(|a| a.motion == no)
    }

    /// Within 3 frames of `a.frame` the strike ends, so that the next of the series can start.
    fn attack_end_at(&mut self, a: &HumanAttack, shared: &mut Shared) -> bool {
        if (a.frame - 3..=a.frame + 3).contains(&self.motion.frame) {
            self.input.idle = 0;
            self.attack_end(&mut shared.collisions);
            return true;
        }
        if shared.tables.edition.japan() && (!shared.easy) {
            let frames = self.motion.anim.as_ref().map_or(0, |a| a.frames);
            self.input.idle = self.motion.frame - frames;
        }
        false
    }

    /// The next strike of a series asked for by □ near the end of this one: started at once, from
    /// the body's box.
    fn strike_next(&mut self, t: &mut Tick, shared: &Shared, next: i16) {
        t.request(next, true);
        if self.apply(t, shared) {
            self.snap_to_body(shared);
        }
    }

    /// The second strike of a series by the side held.
    fn strike_2(&mut self, t: &mut Tick, shared: &Shared) {
        let strike = if t.input.contains(Buttons::RIGHT) {
            MOTION_STRIKE_2R
        } else if t.input.contains(Buttons::LEFT) {
            MOTION_STRIKE_2L
        } else {
            MOTION_STRIKE_2
        };
        self.strike_next(t, shared, strike);
    }

    /// Japan's throw: `weapons[2]` in the hand on frames 6..38, on 38 an arrow from the hand (part
    /// 13) as far as `look_at` (at least 5000), 1000 below its height.
    fn throw_jp(&mut self, others: &Others, area: &Area, shared: &mut Shared) {
        let frame = self.motion.frame;
        if frame == 1 {
            self.voice(HumanSe::Swing, shared);
        }
        self.throw_drawn = (6..38).contains(&frame);
        if frame == 38 {
            let from = self.drawn()[13].w_axis.truncate().as_ivec3();
            let to = self.shot_to(from, 5000, others, shared) - IVec3::new(0, 1000, 0);
            item::arrow(self.id, (from, to), others.iter(), area, shared);
            self.voice(HumanSe::Effort, shared);
        }
    }

    /// A shot's aim: ahead of `from` as it faces, as far as `look_at` (at least `least`), at its
    /// height.
    fn shot_to(&self, from: IVec3, least: i32, others: &Others, shared: &Shared) -> IVec3 {
        let target = self
            .look_pos(others, &shared.items)
            .expect("one shoots at its target");
        let dist = ai::dist_xz((target - self.pos).xz()).max(least);
        let d = offset(self.rot.y, dist as f32, 0.0).floor().as_ivec2();
        IVec3::new(from.x + d.x, target.y as i32, from.z + d.y)
    }

    /// From the start frame of throw `n` (not 1) it draws `weapons[2]` in the hand, at `shot` an
    /// arrow from the hand (part 13, `shoot`).
    fn throw(&mut self, n: usize, others: &Others, area: &Area, shared: &mut Shared) {
        let [start, shot] = shared.tables.throw_frames.expect("throw_frames")[n];
        let frame = self.motion.frame;
        if frame == 1 {
            self.voice(HumanSe::Swing, shared);
        }
        self.throw_drawn = (frame != 1) && (start..shot).contains(&frame);
        if frame == shot {
            let from = self.drawn()[13].w_axis.truncate().as_ivec3();
            self.shoot(ItemKind::Yumi, from, others, area, shared);
            self.voice(HumanSe::Effort, shared);
        }
    }

    /// A gun fires from 100 ahead of the hand, `y` below it, on `frame`.
    fn throw_at(&self, y: f32, frame: i16, others: &Others, area: &Area, shared: &mut Shared) {
        if self.motion.frame == frame {
            let from = self.drawn()[13]
                .transform_point3(Vec3::new(0.0, y, -100.0))
                .as_ivec3();
            if shared.tables.edition.japan() {
                // Japan's item strikes from `from` itself.
                item::strike(self.id, (from, from), shared);
            } else {
                self.shoot(ItemKind::Gun, from, others, area, shared);
            }
            self.voice(HumanSe::Swing, shared);
        }
    }

    /// An arrow (`ItemKind::Yumi`) or a gun's shot (`ItemKind::Gun`) from `from` ahead as it faces,
    /// as far as `look_at` (at least 1000) and at its height — an arrow mostly 1000 lower
    /// (`rand() % (ease + 1)`).
    fn shoot(
        &self,
        kind: ItemKind,
        from: IVec3,
        others: &Others,
        area: &Area,
        shared: &mut Shared,
    ) {
        let mut to = self.shot_to(from, 1000, others, shared);
        if kind == ItemKind::Gun {
            item::strike(self.id, (from, to), shared);
            return;
        }
        if shared.rand.rand() % (shared.ease() + 1) != 0 {
            to.y -= 1000;
        }
        item::arrow(self.id, (from, to), others.iter(), area, shared);
    }

    /// Fire from 300 ahead of the head, 100 above it, on frames `from..=to`, going 100 a tick ahead
    /// as it faces.
    fn shoot_head(&self, from: i16, to: i16, shared: &mut Shared) {
        if (from..=to).contains(&self.motion.frame) {
            if self.motion.frame == from {
                self.se_here(SE_BLAST, shared);
            }
            let at = self.drawn()[2]
                .transform_point3(Vec3::new(0.0, -100.0, -300.0))
                .as_ivec3();
            let d = offset(self.rot.y, 100.0, 0.0).floor().as_ivec2();
            item::blast(self.id, at, IVec3::new(d.x, 0, d.y), shared);
        }
    }

    /// On `frame` a lightning bolt from 700 ahead of the hand towards 4000–8000 ahead as it faces,
    /// at the height of `look_at`.
    fn shoot_far(&self, frame: i16, others: &Others, shared: &mut Shared) {
        if self.motion.frame == frame {
            self.voice(HumanSe::Kill, shared);
            let dist = if shared.tables.edition.japan() {
                5000
            } else {
                shared.rand.rand() % 5 * 1000 + 4000
            };
            let from = self.drawn()[13]
                .transform_point3(Vec3::new(0.0, 0.0, -700.0))
                .as_ivec3();
            let d = offset(self.rot.y, dist as f32, 0.0).floor().as_ivec2();
            let target = self
                .look_pos(others, &shared.items)
                .expect("one shoots at its target");
            let to = IVec3::new(from.x + d.x, target.y as i32, from.z + d.y);
            item::lightning(self, (from, to), shared);
        }
    }

    /// A strike turns to `look_at` until `turn_end`, □ near its `frame` goes on with the series,
    /// its end goes back into the stance; a strike in the air lands; from `hit_on` to `hit_off` the
    /// weapon has its boxes, which clash with others' strikes; a bow shoots (`throw`), a gun fires
    /// (`throw_at`), a long sword is drawn and sheathed (`weapon_swap`), fire is breathed
    /// (`shoot_head`), lightning thrown (`shoot_far`). Its first frame shouts.
    pub(super) fn act_strike(
        &mut self,
        t: &mut Tick,
        area: &Area,
        shared: &mut Shared,
        others: &mut Others,
    ) {
        if self.motion.frame == 1 {
            self.attack = self.attack_index(self.playing(), shared);
            let shout = match (self.playing(), shared.tables.edition) {
                (Some(MOTION_TAUNT), _) => HumanSe::Taunt,
                (Some(no), Edition::Eu) if no & 1 != 0 => HumanSe::ShoutA,
                (_, Edition::Eu) => HumanSe::ShoutB,
                _ if shared.rand.rand() & 1 != 0 => HumanSe::ShoutA,
                _ => HumanSe::ShoutB,
            };
            self.voice(shout, shared);
        }
        let a = shared.tables.attack(self.attack);
        if let Some(target) = self.look_pos(others, &shared.items)
            && (0..a.turn_end).contains(&self.motion.frame)
        {
            let d = angle_to(target.x - self.pos.x, target.z - self.pos.z, self.rot.y);
            if d > self.turn {
                self.rot.y += angle(100);
                self.step();
            } else if d < -self.turn {
                self.rot.y -= angle(100);
                self.step();
            }
        }
        let (next, v) = (self.pressed(Buttons::ATTACK), self.video);
        let jp = shared.tables.edition.japan();
        match self.playing() {
            Some(MOTION_STRIKE) if jp => {
                match self.motions.number(MOTION_STRIKE) {
                    0xab => self.weapon_swap(7, 42, shared),
                    0x6c => self.throw_jp(others, area, shared),
                    0x6d => self.throw_at(100.0, 20, others, area, shared),
                    0x6e => self.throw_at(700.0, 22, others, area, shared),
                    0xad => self.shoot_head(36, 65, shared),
                    0xa9 => self.shoot_far(13, others, shared),
                    _ => {}
                }
                if next && self.attack_end_at(&a, shared) {
                    self.strike_2(t, shared);
                }
            }
            Some(MOTION_STRIKE) => {
                match self.motions.number(MOTION_STRIKE) {
                    0xf1 => self.weapon_swap(v.pick(5, 6), v.pick(0x23, 42), shared),
                    0xab => self.throw_at(100.0, v.pick(0x10, 20), others, area, shared),
                    0xac => self.throw_at(700.0, v.pick(0x12, 22), others, area, shared),
                    0xaa | 0x1a4 => self.throw(0, others, area, shared),
                    0xf5 => self.shoot_head(v.pick(30, 36), v.pick(54, 65), shared),
                    0xe9 => self.shoot_far(v.pick(10, 13), others, shared),
                    _ => {}
                }
                if next && self.attack_end_at(&a, shared) {
                    self.strike_2(t, shared);
                }
            }
            Some(MOTION_STRIKE_2) => {
                match self.weapon {
                    WEAPON_KATANAL if jp => self.weapon_swap(1, 53, shared),
                    WEAPON_KATANAL => self.weapon_swap(v.pick(0, 1), v.pick(0x2b, 52), shared),
                    WEAPON_SEVEN => self.shoot_far(v.pick(10, 13), others, shared),
                    WEAPON_KATAYUMI if !jp => self.throw(1, others, area, shared),
                    _ => {}
                }
                if next && self.attack_end_at(&a, shared) {
                    self.strike_next(t, shared, MOTION_STRIKE_3);
                }
            }
            Some(MOTION_STRIKE_3) => {
                match self.weapon {
                    WEAPON_SEVEN => self.shoot_far(v.pick(10, 13), others, shared),
                    WEAPON_KATAYUMI if !jp => self.throw(1, others, area, shared),
                    _ => {}
                }
                if next && self.attack_end_at(&a, shared) {
                    self.strike_next(t, shared, MOTION_STRIKE_4);
                }
            }
            Some(MOTION_STRIKE_4) => {
                if self.weapon == WEAPON_SEVEN {
                    self.shoot_far(v.pick(10, 13), others, shared);
                }
            }
            Some(side @ (MOTION_STRIKE_R | MOTION_STRIKE_L)) => {
                if self.weapon == WEAPON_KATANAL {
                    let (a, b) = match (side == MOTION_STRIKE_R, jp) {
                        (true, true) => (17, 52),
                        (true, false) => (v.pick(0xd, 16), v.pick(0x2b, 52)),
                        (false, true) => (14, 43),
                        (false, false) => (v.pick(10, 13), v.pick(0x23, 43)),
                    };
                    self.weapon_swap(a, b, shared);
                }
                if next && (t.input.intersects(Buttons::TURN)) && self.attack_end_at(&a, shared) {
                    let strike = match (side, t.input.contains(Buttons::LEFT)) {
                        (MOTION_STRIKE_R, true) => MOTION_STRIKE_R2L,
                        (MOTION_STRIKE_R, false) => MOTION_STRIKE_R2,
                        (_, false) if t.input.contains(Buttons::RIGHT) => MOTION_STRIKE_L2R,
                        _ => MOTION_STRIKE_L2,
                    };
                    self.strike_next(t, shared, strike);
                }
            }
            Some(MOTION_STRIKE_AIR) if jp => {
                if self.contact.contains(Contact::LANDED) {
                    self.attack_end(&mut shared.collisions);
                    t.request(MOTION_STRIKE_AIR_LAND, false);
                    self.se_here(SE_LAND_HARD, shared);
                }
                if (self.motion.frame == 0) && (self.motion.loops == 1) {
                    self.motion.loops = -1;
                }
                if self.motion.loops < 0 {
                    self.motion.loops -= 1;
                    if self.motion.loops < -30 {
                        self.attack_end(&mut shared.collisions);
                        t.request(MOTION_FALL, false);
                    }
                    return;
                }
            }
            Some(MOTION_STRIKE_AIR) => {
                if (self.motion.frame == 1) && (self.area.dy > CAMERA_TRACK_HEIGHT) {
                    self.camera_mode(camera::Mode::Track, shared, others);
                }
                self.air_control(t.input);
                if self.contact.contains(Contact::LANDED) {
                    t.request(MOTION_STRIKE_AIR_LAND, false);
                    self.se_here(SE_LAND_HARD, shared);
                    self.dust(300, 12, 10, shared);
                }
                if (self.motion.frame == 0) && (self.motion.loops == 1) {
                    self.motion.loops = -1;
                }
                if self.motion.loops < 0 {
                    self.motion.loops -= 1;
                    if self.motion.loops < -30 {
                        t.request(MOTION_FALL, false);
                    }
                }
                if self.motion_no(t) != Some(MOTION_STRIKE_AIR) {
                    self.attack_end(&mut shared.collisions);
                    self.camera_mode(camera::Mode::Follow, shared, others);
                    if self.motion_no(t) == Some(MOTION_FALL) {
                        return;
                    }
                }
            }
            Some(MOTION_STRIKE_AIR_LAND) => {
                self.motion.loops = self.motion.loops.max(0);
                if self.ended() {
                    self.attack_end(&mut shared.collisions);
                    t.request(MOTION_ARMED, true);
                    return;
                }
                if self.area.dy <= 0 {
                    // `v -= v >> 2`.
                    self.vel.x -= (self.vel.x / 4.0).floor();
                    self.vel.z -= (self.vel.z / 4.0).floor();
                }
                return;
            }
            Some(MOTION_TAUNT) => {
                if self.ended() {
                    t.request(MOTION_ARMED, true);
                }
                return;
            }
            Some(MOTION_KILL_BEHIND..=MOTION_AYAME_KILL_SIDE) => {
                if self.motion.frame == 1 {
                    shared.scene_lock = SceneLock::Scene;
                    let owner = self.player_in(others).expect("the camera's owner");
                    let probe = &mut shared.probe;
                    shared
                        .camera
                        .to_preset(owner, area, probe, &mut shared.rand);
                    shared.camera.snap = true;
                    return;
                }
                let victim_y = self.look_pos(others, &shared.items).map(|v| v.y);
                if (self.motion.loops == 0) && (victim_y == Some(self.pos.y)) {
                    return;
                }
                // The end, or the victim falls (`act_death`): back to the stance where the body has
                // got to; at EU at once, at the others armed from the next tick.
                shared.scene_lock = SceneLock::Free;
                self.snap_to_body(shared);
                (self.motion.pose.root.x, self.motion.pose.root.z) = (0.0, 0.0);
                if shared.tables.edition != Edition::Eu {
                    t.request(MOTION_ARMED, true);
                    shared.camera.set_mode(camera::Mode::Follow, self);
                    shared.camera.snap = true;
                    return;
                }
                self.idle(t, shared);
                self.apply(t, shared);
                self.motion.frame = 0;
                self.motion.loops = 0;
                self.motion.update(true);
                shared.camera.snap = true;
                return;
            }
            _ => {}
        }
        if self.motion.loops < 0 {
            // The recoil of a clash, or of a block (the other's `damage`).
            self.motion.loops += 1;
            if self.motion.loops == 0 {
                self.step();
            }
            if shared.easy {
                self.input.prev = Buttons::empty();
                self.input.idle = 0;
            }
            return;
        }
        if (self.motion.frame == 0) && (self.motion.loops == 1) {
            self.attack_end(&mut shared.collisions);
            t.request(MOTION_ARMED, true);
            self.apply(t, shared);
            // The turn of part 0 at the end of the strike goes to the body.
            let first = self
                .motion
                .anim
                .as_ref()
                .and_then(|a| a.bones.first()?.first())
                .map_or(0.0, |k| k.v.y);
            self.rot.y += self.motion.pose.rots[0].y - first;
            self.motion.pose.rots[0].y = first;
            if self.player {
                shared.camera.set_mode(camera::Mode::Follow, self);
            }
            self.input.idle = 0;
            return;
        }
        if (a.motion == 0) || (a.hit_on <= 0) {
            return;
        }
        if self.motion.frame == a.hit_on {
            for hand in &self.hands {
                let Some(hit) = hand.hit else { continue };
                let w = &shared.tables.weapon_hits[hit];
                let c = shared.collisions.regist(self.weapon_box(hand.part));
                let c = &mut shared.collisions[c];
                (c.ofs, c.size, c.kind) = (w.ofs, IVec3::splat(w.size.into()), Kind::STRIKE);
            }
            self.voice(HumanSe::Swing, shared);
            if self.player && (!jp) {
                shared.vibration.vibrate(vibration::FULL, 5, 0);
            }
        } else if self.motion.frame == a.hit_off {
            self.boxes_off(&mut shared.collisions);
        }
        if (self.motion.frame < a.hit_off) && (jp || (self.kind & HUMAN_G_MASK != HUMAN_G_ANIMAL)) {
            for part in self.hands.each_ref().map(|h| h.part) {
                self.clash(part, shared, others);
            }
        }
        if a.fx_on <= 0 {
            return;
        }
        if self.motion.frame == a.fx_on {
            for hand in &mut self.hands {
                if let Some(hit) = hand.hit {
                    hand.trail = Some(Trail::new(
                        shared.tables.weapon_hits[hit].ends.map(|p| p.as_vec3()),
                    ));
                }
            }
        } else if self.motion.frame == a.fx_off {
            self.trails_off();
            self.motion.mask = MOTION_MASK_ALL;
        }
    }

    /// The box of the weapon on `part` meets another's strike — both step back, the box goes
    /// inactive and the strike recoils, with sparks.
    fn clash(&mut self, part: usize, shared: &mut Shared, others: &mut Others) {
        let Some(own) = shared.collisions.find(self.weapon_box(part)) else {
            return;
        };
        if !shared.collisions[own].hit() {
            return;
        }
        while let Some((c, _)) = shared.collisions.next(own, None) {
            let other = &shared.collisions[c];
            if !other.kind.contains(Kind::STRIKE) || (other.owner.human() == Some(self.id)) {
                continue;
            }
            const BACK: i16 = -30;
            self.walk(BACK, 0);
            let mut damage = 0;
            if let Some(h) = other.owner.human().and_then(|h| others.get_mut(h)) {
                h.walk(BACK, 0);
                damage = shared
                    .tables
                    .attack(h.attack_index(h.playing(), shared))
                    .damage;
            }
            let pos = shared.collisions[own].pos;
            sparks(pos, 10, 50, 0x7FFF, shared);
            shared.collisions[own].active = false;
            self.motion.loops = damage / -3 - 1;
            self.se_here(SE_CLASH, shared);
            if self.player {
                shared.vibration.vibrate(vibration::FULL, 10, 0);
            }
            return;
        }
    }

    /// The box `hit_by` of another's weapon hit the body. Facing the strike while stepping back or
    /// blocking — a block: the stance, the striker recoils; else the damage of the striker's strike
    /// turns towards it and throws back by its force (`HIT_MOTIONS`), or kills. The striker's box
    /// is gone either way. An item's box — `damage_by_item`; an item kills an animal. Japan's hurts
    /// the dead too, blocks only within 500 and only a ninja's by chance, a boss from anyone, past
    /// walls; the alarm — only by a death of the armed.
    pub(super) fn damage(
        &mut self,
        t: &mut Tick,
        area: &Area,
        shared: &mut Shared,
        others: &mut Others,
    ) {
        let jp = shared.tables.edition.japan();
        if (self.hp < 0) || ((self.hp == 0) && !jp) || shared.locked {
            return;
        }
        if self.player {
            shared.camera.set_mode(camera::Mode::Follow, self);
        }
        if self.kind & HUMAN_G_MASK == HUMAN_G_ANIMAL {
            let owner = shared.collisions[self.hit_by.expect("`Contact::HIT` has its box")].owner;
            // An item's box.
            let mut by_player = matches!(owner, Owner::Item(_));
            if let Some(a) = owner.human().and_then(|h| others.get(h)) {
                a.voice(HumanSe::Hit, shared);
                by_player = a.player;
                shared.collisions.delete(owner);
                self.hp -= shared
                    .tables
                    .attack(a.attack_index(a.playing(), shared))
                    .damage;
                if (self.hp < 0) || (!self.flags.contains(HumanFlags::ARMED)) {
                    self.hp = 0;
                }
                let middle = self.middle();
                shared
                    .effects
                    .hit_flash(middle, 6 * 4096, 2, &mut shared.rand);
                if a.player {
                    shared.vibration.vibrate(vibration::FULL, 10, 10);
                }
            } else {
                self.hp = 0;
            }
            shared.hud.show(self);
            if self.hp != 0 {
                self.voice(HumanSe::PainA, shared);
            } else if jp || self.wary() {
                self.voice(HumanSe::Scream, shared);
            }
            if !jp && ((self.hp != 0) || self.wary()) {
                ai::alarm_set(shared);
            }
            if (self.hp == 0) && (self.kind != ninken(shared.tables.edition)) && by_player {
                shared.tally.kill_fighter(self);
            }
            let no = if self.hp != 0 {
                MOTION_HIT_F1
            } else {
                MOTION_DEATH
            };
            self.set_motion(no, true, &shared.default);
            self.attack_end(&mut shared.collisions);
            return;
        }
        let mut no = self.playing();
        match no {
            Some(MOTION_KILL_BEHIND..=MOTION_AYAME_KILL_SIDE) => {
                // Hit while killing: the stance, and off the victim's height, so that `act_strike`
                // ends the kill.
                shared.scene_lock = SceneLock::Free;
                self.idle(t, shared);
                self.pos.y -= 1.0;
                return;
            }
            Some(MOTION_DOWN) => return,
            _ => {}
        }
        // The owner before `attack_end` can move the box: the original reads it after, from the
        // same place.
        let owner = shared.collisions[self.hit_by.expect("`Contact::HIT` has its box")].owner;
        self.attack_end(&mut shared.collisions);
        if let Owner::Item(slot) = owner {
            if let Some(next) = self.damage_by_item(slot, area, shared) {
                self.damage_end(next, shared);
            }
            return;
        }
        let a = owner
            .human()
            .and_then(|h| others.get_mut(h))
            .expect("a strike's box is a character's");
        if !jp {
            if (self.kind & HUMAN_G_MASK == HUMAN_G_BOSS) && !a.player {
                return;
            }
            let mut n = 1;
            let mut step = (a.pos - self.pos).as_ivec3();
            while step.abs().max_element() > 100 {
                n <<= 1;
                step >>= 1;
            }
            let from = self.pos.as_ivec3().wrapping_sub(IVec3::Y * 1000);
            if area.ray(&mut shared.probe, from, step, n).is_some() {
                return;
            }
        }
        // Turned by: in whole units, as the original's arctangent.
        let ang = angle(units(angle_to(
            a.pos.x - self.pos.x,
            a.pos.z - self.pos.z,
            self.rot.y,
        )));
        let strike = shared.tables.attack(a.attack_index(a.playing(), shared));
        let ease = shared.ease();
        let rand = &mut shared.rand;
        let ninja = matches!(self.kind, HUMAN_T_NINJA | HUMAN_T_NINJA_B);
        if jp {
            if ninja && (rand.rand() % 3 == 0) {
                no = Some(MOTION_ARMED_BACK);
            }
        } else if !self.player
            && (self.action != Action::Strike)
            && self.flags.contains(HumanFlags::ARMED)
            && (self.area.dy == 0)
            && ((rand.rand() % (ease + 1) == 0) || (ninja && (rand.rand() & 1 != 0)))
        {
            no = Some(MOTION_ARMED_BACK);
        }
        // True — the striker recoiled.
        let video = self.video;
        let recoil = |a: &mut Human, dmg: i16| {
            if a.action != Action::Strike {
                return false;
            }
            a.motion.loops = video.retime(dmg / -3) - 1;
            (a.vel.x, a.vel.z) = (0.0, 0.0);
            true
        };
        let facing = angle(if jp { 500 } else { 700 });
        if ((ang.abs() < facing) && matches!(no, Some(MOTION_ARMED_BACK | MOTION_BLOCK)))
            || (no == Some(MOTION_GET_UP))
        {
            if no == Some(MOTION_BLOCK) {
                return;
            }
            if self
                .motion
                .play(MOTION_BLOCK, &self.motions, &shared.default)
            {
                self.snap_to_body(shared);
                self.rot.y += ang;
                self.action = Action::Armed;
                self.motion.frame = 0;
                self.motion.update(true);
                let dmg = strike.damage;
                self.motion.loops = self.video.retime(-dmg - 8);
                self.walk(-knock_back(dmg, video), 0);
                if recoil(a, dmg) && a.player {
                    shared.vibration.vibrate(vibration::HALF, 10, 0);
                }
                shared.collisions.delete(owner);
                let up = if jp { 0 } else { dmg * 10 + 100 };
                let p = self.drawn()[2]
                    .transform_point3(Vec3::new(0.0, f32::from(up), 0.0))
                    .as_ivec3();
                if jp {
                    sparks(p, 5, 25, 0xFFFF00, shared);
                    self.show_hit(a, 0, shared);
                    shared.effects.hit_flash(p, 4 * 4096, 1, &mut shared.rand);
                    self.voice(HumanSe::ShoutB, shared);
                    self.voice(HumanSe::Effort, shared);
                    return;
                }
                sparks(p, 10, 50, 0xFFFF00, shared);
                let rot = (shared.rand.rand() % 360) as i16;
                shared.effects.fade(Fade {
                    pos: p,
                    at: At::World,
                    color0: [0xDC; 3],
                    color1: [0; 3],
                    scale0: 0x2000,
                    scale1: 0x6000,
                    rot,
                    drot: 6,
                    img: 1,
                    t: 0,
                    len: 9,
                });
                if shared.rand.rand() & 1 != 0 {
                    self.voice(HumanSe::ShoutB, shared);
                }
                if a.kind & HUMAN_G_MASK != HUMAN_G_ANIMAL {
                    self.voice(HumanSe::Effort, shared);
                }
                self.show_hit(a, 0, shared);
                return;
            }
        }
        self.snap_to_body(shared);
        let mut dmg = strike.damage;
        if a.player {
            if !self.flags.contains(HumanFlags::ARMED) {
                self.hp = 0;
            }
        } else if !self.player {
            dmg /= 3;
        }
        if a.kind == ninken(shared.tables.edition) {
            dmg *= 6;
        }
        if self.item_active == Some(ItemKind::Goshinfuda) {
            dmg /= if jp { 2 } else { 3 };
        }
        if a.item_active == Some(ItemKind::Goshinfuda) {
            dmg *= 2;
        }
        dmg = self.costume_dmg(dmg, shared);
        let thrown = if jp {
            (self.action == Action::Jump)
                || matches!(no, Some(MOTION_KNOCKBACK_F | MOTION_KNOCKBACK_B))
        } else {
            self.area.dy > 0
        };
        let mut force = if thrown { 3 } else { (dmg >> 3).min(3) };
        let (front, behind) = (ang.abs() < FRAC_PI_2, ang.abs() > FRAC_PI_2);
        self.rot.y += ang;
        if !front {
            self.rot.y -= PI;
        }
        let (back, air) = (knock_back(dmg, video), air_knock_back(video));
        match (force, front) {
            (3, _) => self.walk(if behind { air } else { -air }, 0),
            (_, true) => self.walk(-back, 0),
            (_, false) => self.walk(back, 0),
        }
        if behind {
            force += 4;
        }
        // A request left at −1 also steps by the animation.
        let mut next = (HIT_MOTIONS[force as usize], true);
        self.hp -= dmg;
        if !jp && ((self.hp > 0) || self.wary()) {
            ai::alarm_set(shared);
        }
        if self.hp <= 0 {
            self.hp = 0;
            if jp {
                if self.flags.contains(HumanFlags::ARMED) {
                    ai::alarm_jp(shared);
                }
            } else {
                shared.last_killed = Some(self.id);
            }
            if force & 3 != 3 {
                self.set_motion(MOTION_DEATH, true, &shared.default);
                if shared.rand.rand() & 1 != 0 {
                    next.0 = MOTION_DEATH_B;
                } else {
                    next.0 = MOTION_DEATH;
                }
            } else {
                self.motion.id = None;
            }
            if a.player {
                shared.tally.kill(self);
            }
            if jp || self.wary() {
                self.voice(HumanSe::Scream, shared);
            }
        } else {
            self.motion.id = None;
            next.1 = false;
        }
        if recoil(a, dmg) && a.player {
            shared.vibration.vibrate(vibration::FULL, 10, 10);
        }
        shared.collisions.delete(owner);
        let middle = self.middle();
        self.bleed(middle, [0; 3], (5, if jp { 90 } else { 120 }), area, shared);
        shared
            .effects
            .hit_flash(middle, 6 * 4096, 2, &mut shared.rand);
        if self.player {
            // The striker's cry is heard from the player turned to it.
            shared.sound.listener = (self.pos, self.rot.y);
        }
        self.pain_se(shared);
        let kill = (shared.rand.rand() & 1 == 0) && (self.hp == 0);
        a.voice(if kill { HumanSe::Kill } else { HumanSe::Hit }, shared);
        self.show_hit(a, 30, shared);
        self.damage_end(next, shared);
    }

    /// A strike's hit on the HUD: the player's shakes the pad and shows the striker's life,
    /// another's shows its own.
    fn show_hit(&self, a: &Human, release: i32, shared: &mut Shared) {
        if self.player {
            shared.vibration.vibrate(vibration::HALF, 10, release);
            shared.hud.show(a);
        } else {
            shared.hud.show(self);
        }
    }

    fn costume_dmg(&self, dmg: i16, shared: &Shared) -> i16 {
        if self.player && shared.costume {
            dmg * 7 / 10
        } else {
            dmg
        }
    }

    fn pain_se(&self, shared: &mut Shared) {
        let pain = if shared.rand.rand() & 1 != 0 {
            HumanSe::PainA
        } else {
            HumanSe::PainB
        };
        self.voice(pain, shared);
    }

    /// The end of `damage`: without life left but with `ItemKind::Kawarimi`, its sparks, the whole
    /// life (at Japan half) and a hit (unless thrown off); then `next` (the motion, whether to step
    /// by it) but in water.
    fn damage_end(&mut self, mut next: (i16, bool), shared: &mut Shared) {
        if (self.hp == 0) && (self.items[ItemKind::Kawarimi] != 0) {
            item::fire(self, ItemKind::Kawarimi, self.shot_from(), shared);
            self.hp = if shared.tables.edition.japan() {
                self.max_hp / 2
            } else {
                self.max_hp
            };
            if !matches!(next.0, MOTION_KNOCKBACK_F | MOTION_KNOCKBACK_B) {
                next = (MOTION_HIT_F3, true);
            }
        }
        self.input.idle = 0;
        if matches!(self.playing(), Some(MOTION_SWIM_IDLE | MOTION_SWIM)) {
            // Swimming, it is only stopped; without life left it drowns.
            self.stop_ground();
            if self.hp != 0 {
                return;
            }
            next = (MOTION_DROWN, true);
        }
        self.set_motion(next.0, next.1, &shared.default);
    }

    /// Damage by the box of the item in `slot`: its kind's damage and motion; blasts (`area.dy`
    /// set) throw back from it. `None` — already hit (`Action::Hit`), nothing happens. The player
    /// in the costume is hurt 7/10. Japan's throws back only from a blast, which is also the alarm.
    fn damage_by_item(
        &mut self,
        slot: usize,
        area: &Area,
        shared: &mut Shared,
    ) -> Option<(i16, bool)> {
        if self.action == Action::Hit {
            return None;
        }
        let jp = shared.tables.edition.japan();
        let kind = shared.items.slots[slot]
            .as_ref()
            .expect("an item's box has its item")
            .kind;
        let mut next = (self.playing().expect("one hit plays a motion"), true);
        let mut hurt = |dmg: i16, motion: i16| {
            next = (motion, true);
            dmg
        };
        let dmg = match kind {
            ItemKind::Makibisi => hurt(3, MOTION_HIT_MAKIBISI),
            kind @ (ItemKind::Shuriken | ItemKind::Happou | ItemKind::Gun | ItemKind::Yumi) => {
                if !jp
                    && (kind == ItemKind::Shuriken)
                    && matches!(self.kind, HUMAN_T_NINJA | HUMAN_T_NINJA_B)
                {
                    self.items[ItemKind::Shuriken] = self.items[ItemKind::Shuriken].wrapping_add(1);
                }
                self.bleed(
                    self.middle(),
                    [0; 3],
                    (5, if jp { 60 } else { 90 }),
                    area,
                    shared,
                );
                let dmg = match kind {
                    ItemKind::Happou => 30,
                    ItemKind::Yumi => 10,
                    _ => 20,
                };
                hurt(dmg, MOTION_HIT_F1)
            }
            ItemKind::Kaen => {
                let motion = if shared.rand.rand() & 1 != 0 {
                    MOTION_HIT_F2
                } else {
                    MOTION_HIT_B1
                };
                hurt(25, motion)
            }
            kind @ (ItemKind::Fire | ItemKind::Jirai | ItemKind::LightningBolt) => {
                if !jp {
                    self.area.dy = IN_AIR;
                }
                if kind == ItemKind::Jirai { 45 } else { 30 }
            }
            _ => 0,
        };
        let blast = matches!(
            kind,
            ItemKind::Fire | ItemKind::Jirai | ItemKind::LightningBolt
        );
        if (jp && blast) || (!jp && (self.area.dy > 0)) {
            let delta = shared.collisions[shared
                .collisions
                .find(Owner::Item(slot))
                .expect("hit by its box")]
            .pos - shared.collisions[self.body_box(&shared.collisions)].pos;
            let ang = angle(units(angle_to(delta.x as f32, delta.z as f32, self.rot.y)));
            self.rot.y += ang;
            if ang.abs() < FRAC_PI_2 {
                next = (MOTION_KNOCKBACK_F, false);
                self.walk(-air_knock_back(self.video), 0);
            } else {
                next = (MOTION_KNOCKBACK_B, false);
                self.rot.y += PI;
                self.walk(air_knock_back(self.video), 0);
            }
            if jp {
                ai::alarm_until(300, shared);
            }
        }
        let dmg = self.costume_dmg(dmg, shared);
        self.hp -= dmg;
        if self.hp <= 0 {
            self.hp = 0;
            if !matches!(next.0, MOTION_KNOCKBACK_F | MOTION_KNOCKBACK_B) {
                next = (MOTION_DEATH, true);
            }
            self.voice(HumanSe::Scream, shared);
            if jp && self.flags.contains(HumanFlags::ARMED) {
                ai::alarm_jp(shared);
            }
            if !matches!(
                kind,
                ItemKind::Gun | ItemKind::Yumi | ItemKind::LightningBolt
            ) {
                shared.tally.kill(self);
            }
        } else {
            self.pain_se(shared);
        }
        if self.player {
            shared.vibration.vibrate(vibration::FULL, 10, 20);
        } else {
            shared.hud.show(self);
        }
        if !jp {
            ai::alarm_set(shared);
        }
        Some(next)
    }

    /// `v ±= 4` towards 0 on the ground's axes.
    pub(super) fn slow_down(&mut self) {
        for v in [&mut self.vel.x, &mut self.vel.z] {
            if *v != 0.0 {
                *v += if *v > 0.0 { -4.0 } else { 4.0 };
            }
        }
    }

    /// `v -= v >> 2` on the ground's axes.
    fn slow_down_by_quarter(&mut self) {
        self.vel.x -= (self.vel.x / 4.0).floor();
        self.vel.z -= (self.vel.z / 4.0).floor();
    }

    /// Thrown back — up by the animation's frame and down onto the floor; lying — up again after a
    /// while by the hurt (`hp − max_hp`); the rest slows down. Then the stance, or drawing the
    /// weapon. Japan's lies 30 ticks whatever the hurt, after a stun is alert, after spikes, a stun
    /// and getting up — `idle`.
    pub(super) fn act_hit(&mut self, t: &mut Tick, area: &Area, shared: &mut Shared) {
        let jp = shared.tables.edition.japan();
        let mut done = false;
        match self.playing() {
            Some(back @ (MOTION_KNOCKBACK_F | MOTION_KNOCKBACK_B)) => {
                if self.motion.frame == 1 {
                    self.parts_hidden = false;
                } else if self.ended() {
                    self.motion.loops = -1;
                } else {
                    let frames = self.motion.anim.as_ref().map_or(0, |a| a.frames);
                    self.vel.y = f32::from((self.motion.frame - frames) * 6);
                }
                if self.contact.contains(Contact::LANDED) || (self.area.dy < 0) {
                    let down = if back == MOTION_KNOCKBACK_F {
                        MOTION_KNOCKDOWN_F
                    } else {
                        MOTION_KNOCKDOWN_B
                    };
                    t.request(down, false);
                }
                let pos = self.pos.as_ivec3();
                if jp {
                    if self.motion.frame & 4 == 0 {
                        self.bleed(pos, [0; 3], (1, 20), area, shared);
                    }
                } else if self.motion.frame & 4 != 0 {
                    self.bleed(pos, [0; 3], (1, 60), area, shared);
                }
            }
            Some(MOTION_KNOCKDOWN_F | MOTION_KNOCKDOWN_B) => {
                if self.motion.frame == 1 {
                    self.se_here(SE_BODY_FALL, shared);
                    self.dust(500, 30, 30, shared);
                    if self.player {
                        shared.vibration.vibrate(vibration::FULL, 0, 30);
                    }
                }
                if self.ended() {
                    t.request(MOTION_DOWN, true);
                } else {
                    self.slow_down_by_quarter();
                }
            }
            Some(MOTION_DOWN) if jp => {
                if self.motion.loops < 0 {
                    self.motion.loops -= 1;
                }
                if self.motion.loops < -30 {
                    if self.hp != 0 {
                        t.request(MOTION_GET_UP, true);
                        return;
                    }
                    self.action = Action::Death;
                    (self.motion.frame, self.motion.loops) = (1, -2);
                    self.stop_ground();
                    if !self.player {
                        shared.collisions.delete(self.body_owner());
                        self.items_drop(area, shared);
                    }
                }
            }
            Some(MOTION_DOWN) => {
                if self.hp == 0 {
                    self.motion.hold_at(0, -2);
                    self.action = Action::Death;
                    self.flags.remove(HumanFlags::NOTICED);
                    self.vel = Vec3::ZERO;
                    if !self.player {
                        shared.collisions.delete(self.body_owner());
                        self.items_drop(area, shared);
                    }
                    return;
                }
                self.motion.loops -= 1;
                if self.motion.loops <= self.hp - self.max_hp {
                    t.request(MOTION_GET_UP, true);
                }
            }
            Some(no @ (MOTION_HIT_MAKIBISI | MOTION_STUN | MOTION_GET_UP)) if jp => {
                if self.ended() {
                    let boss = self.kind & HUMAN_G_MASK == HUMAN_G_BOSS;
                    if (no == MOTION_STUN) && (!boss || (shared.tables.edition == Edition::Jp1)) {
                        self.state = AiState::Alert;
                    }
                    self.idle(t, shared);
                }
            }
            Some(MOTION_HIT_MAKIBISI | MOTION_STUN | MOTION_GET_UP) => done = self.ended(),
            _ => {
                self.slow_down();
                if self.ended() {
                    done = true;
                    self.sheathe_long(shared);
                }
            }
        }
        if done {
            if self.flags.contains(HumanFlags::ARMED) {
                t.request(MOTION_ARMED, true);
                if !jp {
                    self.state = AiState::Attack;
                }
            } else {
                t.request(MOTION_WEAPON_DRAW, true);
            }
        }
    }

    /// The animation to its end, then its last frame stays and the body's box goes; the drowned
    /// sinks out of sight (`drowned`). A weapon's killing blow on frame 4 may cut off the head or a
    /// forearm (`cut_off`), which falls to the floor on its own. A silent kill's victim plays its
    /// scene (`Shared::seqs`), where the blow behind may cut off the head, and falls as one killed
    /// when it is not at the player's height.
    pub(super) fn act_death(
        &mut self,
        t: &mut Tick,
        area: &Area,
        shared: &mut Shared,
        others: &Others,
    ) {
        // Before the early return: a part with no floor under it falls on after the body has ended.
        if self.falling.is_some() {
            self.cut_fall(area, shared);
        }
        if shared.collisions.find(self.body_owner()).is_none() && (self.motion.loops < 0) {
            return;
        }
        if self.ended() {
            self.motion.loops = -1;
        }
        let scene = self.playing().is_some_and(|no| no >= MOTION_KILLED_BEHIND);
        if (self.motion.loops < 0) && (self.vel.y == 0.0) {
            let end = self.motion.anim.as_ref().map_or(0, |a| a.frames);
            self.motion.hold_at(end, -1);
            if self.playing() == Some(MOTION_DROWN) {
                self.flags.insert(HumanFlags::NOTICED);
                self.drowned |= shared.tables.edition != Edition::Us;
            } else {
                self.flags.remove(HumanFlags::NOTICED);
            }
            self.stop_ground();
            if !self.player {
                shared.collisions.delete(self.body_owner());
                self.items_drop(area, shared);
            }
            if scene {
                shared.scene_lock = SceneLock::Free;
                shared.camera.snap = true;
            }
            if let Some(cut) = &mut self.motion.pose.cut
                && self.falling.is_some()
            {
                let p = cut.pos.as_ivec3();
                if let Some(y) = area.floor(&mut shared.probe, p.x, p.y - 100, p.z, 0) {
                    cut.pos.y = y as f32;
                    self.falling = None;
                }
            }
            return;
        }
        if scene && (self.player_in(others).map(|p| p.pos.y) != Some(self.pos.y)) {
            // Off a ledge or a step under the kill: `pos.y` keeps it from coming here again.
            self.pos.y -= 1.0;
            t.request(MOTION_DEATH, true);
            shared.scene_lock = SceneLock::Free;
            if self.motion.frame < self.video.pick(8, 10) {
                shared.vibration.vibrate(vibration::FULL, 10, 10);
                self.voice(HumanSe::Scream, shared);
                if let Some(player) = self.player_in(others) {
                    player.voice(HumanSe::Kill, shared);
                }
            }
            return;
        }
        let player = self.player_in(others);
        let mut cut = None;
        // The part blood spurts from, how far back and up.
        let spurt;
        match self.playing() {
            Some(MOTION_DROWN) => {
                if shared.rand.rand() % 20 == 0 {
                    self.se_here(SE_SPLASH, shared);
                }
                if shared.rand.rand() & 5 == 0 {
                    self.splashes(5, false, shared);
                }
                // At USA the drowned is hidden only if it ends still sinking.
                self.drowned |= (shared.tables.edition == Edition::Us) && self.ended();
                return;
            }
            Some(no @ MOTION_KILLED_BEHIND..=MOTION_AYAME_KILLED_SIDE) => {
                let frame = self.motion.frame;
                let key = shared.tables.seqs[(no - MOTION_KILLED_BEHIND) as usize]
                    .iter()
                    .find(|k| (k.frame == frame) || matches!(k.event, SeqEvent::End(_)))
                    .expect("a scene ends with HUMAN_SEQ_END")
                    .clone();
                if frame < key.frame {
                    return;
                }
                spurt = match key.event {
                    SeqEvent::SePlayer(se) => {
                        if let Some(player) = player {
                            player.se_seq(se, shared);
                        }
                        None
                    }
                    SeqEvent::Se(se) => {
                        self.se_seq(se, shared);
                        None
                    }
                    SeqEvent::Vibrate { rise, fall } => {
                        (shared.vibration).vibrate(vibration::FULL, rise.into(), fall.into());
                        None
                    }
                    SeqEvent::Blood(spurt) | SeqEvent::End(spurt) => {
                        shared.hud.show(self);
                        spurt
                    }
                    SeqEvent::Other => None,
                };
                let video = self.video;
                let blow = ((no == MOTION_KILLED_BEHIND) && (frame == video.pick(0x38, 68)))
                    || ((no == MOTION_AYAME_KILLED_BEHIND) && (frame == video.pick(0x1e, 36)));
                if blow && (shared.rand.rand() % video.pick(20, 25) == 0) {
                    cut = Some(2);
                }
            }
            _ => {
                if self.kind & HUMAN_G_MASK == HUMAN_G_ANIMAL {
                    return;
                }
                if (self.kind == HUMAN_T_KATAOKA_KOZUKA) && (self.motion.frame == 1) {
                    cut = Some(2);
                }
                if (self.motion.frame == self.video.pick(4, 5))
                    && (shared.last_killed == Some(self.id))
                {
                    self.se_here(SE_DEATH_BLOW, shared);
                    let in_air = player.is_some_and(|p| {
                        matches!(
                            p.playing(),
                            Some(MOTION_STRIKE_AIR | MOTION_STRIKE_AIR_LAND)
                        )
                    });
                    let rand = &mut shared.rand;
                    if in_air && (rand.rand() % 25 == 0) {
                        cut = Some(2);
                    } else if rand.rand() & 1 != 0 {
                        cut = Some(if rand.rand() & 1 != 0 { 4 } else { 6 });
                    }
                    shared.last_killed = None;
                }
                spurt = Some(Spurt {
                    part: 1,
                    back: 100,
                    up: 0,
                });
            }
        }
        if let Some(Spurt { part, back, up }) = spurt
            && (self.motion.frame & 4 != 0)
        {
            let ofs = if up == 0 {
                [0, -200, -240]
            } else {
                [0, -410, 0]
            };
            let world = self.drawn()[part];
            let at = At::Part {
                human: self.id,
                part,
            };
            let frame = shared.frame;
            shared
                .effects
                .blood_spurt(world, at, ofs, [0, -up, -back], frame, &mut shared.rand);
        }
        if let Some(part) = cut
            && !self.player
            && ((self.kind & HUMAN_G_MASK != HUMAN_G_BOSS) || (self.kind == HUMAN_T_KATAOKA_KOZUKA))
        {
            self.cut_off(part, shared);
        }
    }

    /// Japan's death: the animation to its end, then its last frame stays and the body's box goes;
    /// a silent kill's victim plays its scene (`KILLED_JP`) and falls as one killed when it is off
    /// the height of its `look_at`. Nothing is cut off; the drowned stays in sight.
    pub(super) fn act_death_jp(
        &mut self,
        t: &mut Tick,
        area: &Area,
        shared: &mut Shared,
        others: &Others,
    ) {
        if self.motion.loops < 0 {
            return;
        }
        let scene = self.playing().is_some_and(|no| no >= MOTION_KILLED_BEHIND);
        if self.ended() {
            self.motion.frame = self.motion.anim.as_ref().map_or(0, |a| a.frames);
            self.motion.update(true);
            (self.motion.frame, self.motion.loops) = (0, -1);
            self.stop_ground();
            if self.player {
                shared.camera.set_mode(camera::Mode::Follow, self);
            } else {
                shared.collisions.delete(self.body_owner());
                self.items_drop(area, shared);
            }
            if scene {
                shared.scene_lock = SceneLock::Free;
                shared.camera.snap = true;
            }
            return;
        }
        let player = self.player_in(others);
        if scene {
            // No `look_at`: the player's.
            let look = self
                .look_pos(others, &shared.items)
                .or(player.map(|p| p.pos));
            if look.map(|p| p.y) != Some(self.pos.y) {
                t.request(MOTION_DEATH, true);
                shared.scene_lock = SceneLock::Free;
                return;
            }
        }
        let frame = self.motion.frame;
        // The part blood spurts from, how far ahead.
        let mut spurt = None;
        match self.playing() {
            Some(MOTION_DROWN) => {
                if shared.rand.rand() % 20 == 0 {
                    self.se_here(SE_SPLASH, shared);
                }
                if shared.rand.rand() & 5 == 0 {
                    self.splashes(5, true, shared);
                }
            }
            Some(no @ MOTION_KILLED_BEHIND..=MOTION_AYAME_KILLED_SIDE) => {
                let scene = &KILLED_JP[(no - MOTION_KILLED_BEHIND) as usize];
                for &(at, key) in scene.keys {
                    if at != frame {
                        continue;
                    }
                    match key {
                        KeyJp::Se(se) => self.se_seq(se, shared),
                        KeyJp::SePlayer(se) => {
                            if let Some(player) = player {
                                player.se_seq(se, shared);
                            }
                        }
                        KeyJp::Vibrate(rise, fall) => {
                            shared.vibration.vibrate(vibration::FULL, rise, fall);
                        }
                        KeyJp::Blood => spurt = scene.blood.map(|(_, part, back)| (part, back)),
                    }
                }
                if let Some((from, part, back)) = scene.blood
                    && (frame >= from)
                {
                    spurt = Some((part, back));
                }
            }
            _ => {
                if self.kind & HUMAN_G_MASK != HUMAN_G_ANIMAL {
                    if frame == 2 {
                        self.se_here(SE_DEATH_BLOW, shared);
                    }
                    spurt = Some((1, 100.0));
                }
            }
        }
        if let Some((part, back)) = spurt
            && (frame & 4 != 0)
        {
            let p = self.drawn()[part].w_axis.truncate().floor().as_ivec3();
            let ofs = offset(self.rot.y, back, 0.0).floor();
            let vel = [ofs.x as i16, 0, ofs.y as i16];
            self.bleed(p, vel, (1, 5), area, shared);
        }
    }

    /// `part` (the head, 2, or a forearm with its hand, 4 or 6) leaves the body where it is now,
    /// turned as the body, and flies up: the head forward by 100, a forearm by a random step. The
    /// hands stop animating.
    pub(super) fn cut_off(&mut self, part: usize, shared: &mut Shared) {
        self.motion.mask &= !((1 << part) | 0x6000);
        let pos = self.world()[part].w_axis.truncate();
        self.motion.pose.rots[part].y = self.rot.y;
        let (x, z) = if part == 2 {
            let d = offset(self.rot.y, 100.0, 0.0).floor();
            (d.x, d.y)
        } else {
            let rand = &mut shared.rand;
            let x = rand.rand() % 100 - 50;
            (x as f32, (rand.rand() % 100 - 50) as f32)
        };
        self.motion.pose.cut = Some(Cut { part, pos });
        self.falling = Some(Vec3::new(x, -100.0, z));
    }

    /// A tick of the cut part's fall: down by `gravity` a tick; at the floor it bounces up by half
    /// (off a wall at the edge by 50), slowed by half, and lies once the bounce is under it; with
    /// no floor (no box, `NO_FLOOR`, or over 1000 above) it falls on. The head spins forward by its
    /// speed. Each bounce bleeds and thuds.
    fn cut_fall(&mut self, area: &Area, shared: &mut Shared) {
        let (Some(cut), Some(vel)) = (&mut self.motion.pose.cut, &mut self.falling) else {
            return;
        };
        let p = cut.pos.as_ivec3();
        let probe = &mut shared.probe;
        let mut lies = false;
        let mut thud = false;
        // Under the floor `floor(…, 0)` finds none: the floor it fell through this tick is found by
        // `HIGH`.
        let ground = area
            .floor(probe, p.x, p.y, p.z, 0)
            .is_none_or(|y| y - p.y <= 0)
            .then(|| area.check(probe, p, self.radius.into(), area::HIGH))
            .filter(|ground| ground.floor.is_some());
        if let Some(ground) = ground {
            let [ex, ez] = shared.tables.edge_dirs[usize::from(ground.up)];
            if (ex, ez) != (0, 0) {
                (vel.x, vel.z) = (f32::from(-ex * 50), f32::from(-ez * 50));
            } else {
                (vel.x, vel.z) = ((vel.x / 2.0).trunc(), (vel.z / 2.0).trunc());
            }
            // `check` found this floor first; asked again as the original, which leaves `probe` at
            // it for later `CACHE` asks.
            cut.pos.y = area
                .floor(probe, p.x, p.y, p.z, area::HIGH)
                .expect("check found it") as f32;
            vel.y = (-vel.y / 2.0).trunc();
            lies = vel.y.abs() < gravity(self.video);
            let pos = cut.pos.as_ivec3();
            shared
                .effects
                .blood(pos, 1, 30, area, &mut shared.probe, &mut shared.rand);
            thud = true;
        } else {
            vel.y += gravity(self.video);
        }
        cut.pos += *vel;
        if cut.part == 2 {
            self.motion.pose.rots[2].x += angle(vel.y.abs() as i32);
        }
        if lies {
            self.falling = None;
        }
        if thud {
            self.se_here(SE_THUD, shared);
        }
    }
}
