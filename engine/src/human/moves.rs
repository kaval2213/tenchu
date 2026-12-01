use super::*;

impl Human {
    /// A move by the step of the animation playing.
    pub(super) fn step(&mut self) {
        let (dx, dz) = self.motion.anim.as_ref().map_or((0, 0), |a| a.step);
        self.walk(dx.into(), dz.into());
    }

    /// Port: the strafe to the side of `Command::side` held, and its step sideways (right —
    /// negative): half the run's forward.
    pub(super) fn strafe(&self, t: &Tick) -> Option<(i16, i16)> {
        let speed = (self.motions.anim(MOTION_ARMED_WALK)).map_or(0, |a| i16::from(a.step.0) / 2);
        let side = t.side & t.input;
        if side.contains(Buttons::RIGHT) {
            Some((MOTION_ARMED_STRAFE_R, -speed))
        } else if side.contains(Buttons::LEFT) {
            Some((MOTION_ARMED_STRAFE_L, speed))
        } else {
            None
        }
    }

    /// `step` of the run; with a strafe held — diagonally at the run's speed.
    fn run(&mut self, t: &Tick) {
        let run = self.motion.anim.as_ref().map_or(0, |a| i16::from(a.step.0));
        match self.strafe(t) {
            Some((_, dz)) => {
                let d = (f32::from(run) * FRAC_1_SQRT_2) as i16;
                self.walk(d, d * dz.signum());
            }
            None => self.step(),
        }
    }

    /// `vel` from a step (`dx` — forward, `dz` — sideways; 0x80..=0xFF — a signed byte) turned by
    /// `rot.y`, PAL's scaled from 30 ticks a second to 25.
    pub(super) fn walk(&mut self, dx: i16, dz: i16) {
        let byte = |d: i16| {
            f32::from(if (0x80..=0xff).contains(&d) {
                d - 0x100
            } else {
                d
            })
        };
        let v = offset(self.rot.y, byte(dx), byte(dz)) * self.video.pick(30.0 / 25.0, 1.0);
        (self.vel.x, self.vel.z) = (v.x, v.y);
    }

    /// The camera's mode from anyone's action: the camera's owner is the player.
    pub(super) fn camera_mode(&self, mode: camera::Mode, shared: &mut Shared, others: &Others) {
        let owner = self.player_in(others).expect("the camera's owner");
        shared.camera.set_mode(mode, owner);
    }

    /// The stance; the camera follows the player again.
    pub(super) fn idle(&self, t: &mut Tick, shared: &mut Shared) {
        if self.player {
            shared.camera.set_mode(camera::Mode::Follow, self);
        }
        t.request(self.stance(shared.tables.edition), true);
    }

    /// The stance: armed or standing; Japan's player (not Rev 1's) is always armed.
    pub(super) fn stance(&self, edition: Edition) -> i16 {
        if self.flags.contains(HumanFlags::ARMED) || (self.player && (edition == Edition::Jp)) {
            MOTION_ARMED
        } else {
            MOTION_STAND
        }
    }

    /// The stance at once (`idle`, then `set_motion`).
    pub(super) fn reset(&mut self, shared: &mut Shared) {
        if self.player {
            shared.camera.set_mode(camera::Mode::Follow, self);
        }
        self.set_motion(self.stance(shared.tables.edition), true, &shared.default);
    }

    /// Deep water under a character on its floor — it swims (`MOTION_SWIM_IDLE`), sunk to the waist
    /// (`parts_hidden`), or drowns without the animation or the life for swimming. True — in the
    /// water.
    pub(super) fn water(&mut self, t: &mut Tick, shared: &mut Shared) -> bool {
        if (self.area.dy > 0)
            || (self.area.flags & area::WATER == 0)
            || (self.action == Action::Hook)
        {
            return false;
        }
        if self.action == Action::Swim {
            return true;
        }
        if self.action == Action::Death {
            if self.motion_no(t) == Some(MOTION_DROWN) {
                return true;
            }
            if self.motion.loops == -1 {
                return false;
            }
        }
        if self.action != Action::Crouch {
            self.snap_to_body(shared);
        }
        let jp = shared.tables.edition.japan();
        self.splashes(20, jp, shared);
        if !jp {
            ai::alarm_set(shared);
        }
        self.attack_end(&mut shared.collisions);
        if self.player {
            shared.camera.set_mode(camera::Mode::Swim, self);
            if shared.tables.edition == Edition::Eu {
                shared.vibration.vibrate(vibration::FULL, 10, 0);
            }
        }
        shared.scene_lock = SceneLock::Free;
        self.parts_hidden = true;
        if (!self.motions.has(MOTION_SWIM_IDLE)) || (self.hp == 0) {
            t.request(MOTION_DROWN, true);
            if !jp {
                self.voice(HumanSe::Scream, shared);
                self.hp = 0;
                shared.hud.show(self);
            }
        } else {
            t.request(MOTION_SWIM_IDLE, true);
        }
        self.apply(t, shared);
        self.se_here(SE_SPLASH, shared);
        true
    }

    /// Turning in place, swimming forward (turning on the way) and back (only while the water goes
    /// on behind: `area.down`), out of the water onto a floor ahead (`MOTION_SWIM_OUT`, then the
    /// stance); △ with the hook throws it from the water.
    pub(super) fn act_swim(&mut self, t: &mut Tick, shared: &mut Shared) {
        match self.playing() {
            Some(MOTION_SWIM_IDLE) => {
                if !self.water(t, shared) {
                    t.request(MOTION_SWIM_OUT, true);
                } else if t.turning() {
                    if self.motion.frame == 1 {
                        self.se_here(SE_SWIM, shared);
                    }
                    self.rot.y += t.turn_by(self.turn);
                } else if t.input.intersects(Buttons::FORWARD | Buttons::BACK) {
                    t.request(MOTION_SWIM, false);
                    if t.input.contains(Buttons::FORWARD) {
                        self.walk(SWIM_STEP, 0);
                    } else if self.area.down == 0 {
                        self.walk(-SWIM_STEP, 0);
                    }
                }
            }
            Some(MOTION_SWIM) => {
                if self.motion.frame == 1 {
                    self.se_here(SE_SWIM, shared);
                }
                if t.input.contains(Buttons::FORWARD) {
                    if !self.water(t, shared) {
                        t.request(MOTION_SWIM_OUT, true);
                    } else if t.turning() {
                        self.rot.y += t.turn_by(self.turn);
                        self.walk(SWIM_STEP, 0);
                    }
                } else if t.input.contains(Buttons::BACK) {
                    if (self.area.down != 0) || !self.water(t, shared) {
                        self.pos.x -= self.vel.x;
                        self.pos.z -= self.vel.z;
                        self.stop_ground();
                    } else if t.turning() {
                        self.rot.y += t.turn_by(-self.turn);
                        self.walk(-SWIM_STEP, 0);
                    }
                } else {
                    t.request(MOTION_SWIM_IDLE, true);
                }
            }
            Some(MOTION_SWIM_OUT) => {
                if self.motion.frame == 1 {
                    self.parts_hidden = false;
                    self.se_here(SE_SWIM, shared);
                } else if self.ended() {
                    self.idle(t, shared);
                } else if self.motion.frame >= self.video.pick(0x22, 0x29) {
                    self.walk(100, 0);
                }
                return;
            }
            _ => {}
        }
        if self.pressed(Buttons::ITEM) && (shared.player_item == Some(ItemKind::Kaginawa)) {
            self.motion.mask = MOTION_MASK_NO_ROOT;
            self.parts_hidden = false;
            self.use_selected(t, shared);
        }
    }

    /// Starts `MOTION_FALL` (one step off the edge) when the floor is far below. True — falling.
    pub(super) fn fall_check(&mut self, shared: &mut Shared) -> bool {
        match self.playing() {
            Some(MOTION_FALL) => return true,
            Some(MOTION_STRIKE_AIR) => return false,
            _ => {}
        }
        if (self.action == Action::Jump) && (self.area.dy > 0) {
            return true;
        }
        if self.flags.contains(HumanFlags::FIXED) || (self.area.dy <= HUMAN_FALL_HEIGHT) {
            return false;
        }
        match self.action {
            Action::Crouch if self.motion.loops == 0 => return false,
            Action::Hook | Action::Ledge | Action::None | Action::Hit | Action::Death => {
                return false;
            }
            _ => {}
        }
        self.motion.mask = MOTION_MASK_ALL;
        let [ex, ez] = shared.tables.edge_dirs[usize::from(self.area.down)].map(f32::from);
        let step = f32::from(self.radius) / 4.0;
        self.pos.x += ex * step;
        self.pos.z += ez * step;
        self.set_motion(MOTION_FALL, false, &shared.default);
        if self.action == Action::Crouch {
            self.motion.frame >>= 2;
        }
        self.attack_end(&mut shared.collisions);
        true
    }

    /// A ledge ahead within reach — grab it (`MOTION_LEDGE_GRAB`), or already on one, to its
    /// height; true — either. Else it may step back off the edge. Japan probes 300 above the head,
    /// not 400, takes ledges only from 100 below the probe up, and hangs 100 lower.
    pub(super) fn ledge(&mut self, area: &Area, shared: &mut Shared) -> bool {
        if (self.kind & HUMAN_G_MASK == HUMAN_G_ANIMAL)
            || (self.area.dy <= 0)
            || (self.playing() == Some(MOTION_WALL_KICK))
            || (self.item_active == Some(ItemKind::Hensin))
        {
            return false;
        }
        let jp = shared.tables.edition.japan();
        let (above, hang, lowest) = if jp {
            (300.0, 5.0, -100.0)
        } else {
            (400.0, 105.0, f32::MIN)
        };
        let probe = &mut shared.probe;
        let mut floor = |x: f32, y: f32, z: f32| {
            area.floor(probe, x as i32, y as i32, z as i32, 0)
                .map(|f| f as f32)
        };
        let half = f32::from(self.radius >> 1);
        let height = f32::from(self.height);
        let p = self.pos;
        let y = p.y - height;
        let d = offset(self.rot.y, half, 0.0);
        if floor(p.x + d.x, y - 290.0, p.z + d.y).is_none_or(|f| f < p.y) {
            if let Some(back) = floor(p.x - d.x, y - 290.0, p.z - d.y)
                && (p.y < back)
            {
                self.pos.x -= d.x / 2.0;
                self.pos.z -= d.y / 2.0;
            }
            return false;
        }
        if floor(p.x, y - 300.0, p.z).is_none_or(|f| f < p.y - height) {
            return false;
        }
        // The floor relative to the probe's height, within reach below it.
        let mut reach = |rot_y: f32, ahead: f32, y: f32| {
            let d = offset(rot_y, half + ahead, 0.0);
            floor(p.x + d.x, y, p.z + d.y)
                .map(|f| f - y)
                .filter(|&dy| (lowest..401.0).contains(&dy))
        };
        let Some(top) = reach(self.rot.y, 300.0, y - above) else {
            return false;
        };
        self.pos.y += top - hang;
        if self.action == Action::Ledge {
            return true;
        }
        let rot = square(self.rot.y);
        let low = self.pos.y - height - above;
        if reach(rot, 300.0, low).is_none() {
            self.pos.y += 5.0 - top;
            return false;
        }
        self.rot.y = rot;
        if let Some(dy) = reach(rot, 100.0, low).filter(|&dy| dy > lowest) {
            let d = offset(rot, -200.0, 0.0);
            self.pos += Vec3::new(d.x, dy - hang, d.y);
        }
        self.set_motion(MOTION_LEDGE_GRAB, true, &shared.default);
        self.se_here(SE_THUD, shared);
        if self.player {
            shared.vibration.vibrate(vibration::HALF, 0, 30);
        }
        true
    }

    /// The motion playing.
    pub(super) fn playing(&self) -> Option<i16> {
        self.motion.id
    }

    /// Stopped across the ground; the fall goes on.
    pub(super) fn stop_ground(&mut self) {
        (self.vel.x, self.vel.z) = (0.0, 0.0);
    }

    /// Whether the animation has just ended: frame 0 after at least one play.
    pub(super) fn ended(&self) -> bool {
        (self.motion.frame == 0) && (self.motion.loops != 0)
    }

    /// The buttons pressed this tick.
    pub(super) fn pressed(&self, buttons: Buttons) -> bool {
        self.input.trig.intersects(buttons)
    }

    /// A step into a wall: `ledge` as if 400 higher in the air, undone if there is no ledge.
    fn ledge_from_walk(&mut self, area: &Area, shared: &mut Shared) {
        let (y, dy) = (self.pos.y, self.area.dy);
        self.pos.y = y - 400.0;
        self.area.dy = IN_AIR;
        if !self.ledge(area, shared) {
            self.pos.y = y;
            self.area.dy = dy;
        }
    }

    /// A turn in place's step sound; true while the pad still turns that way.
    fn turning_on(&self, t: &Tick, right: bool, shared: &mut Shared) -> bool {
        if self.motion.frame == 1 {
            self.se_here(SE_TURN, shared);
        }
        t.turns_right() == Some(right)
    }

    /// `Buttons::ITEM_NEXT` of a non-player (asleep by the AI) takes a pose by the arrow held.
    pub(super) fn act_stand(&mut self, t: &mut Tick, shared: &mut Shared) {
        let jp = shared.tables.edition.japan();
        match self.playing() {
            Some(MOTION_STAND) if (t.input.contains(Buttons::ITEM_NEXT)) && !self.player => {
                let pose = [
                    (Buttons::BACK, MOTION_POSE_B),
                    (Buttons::RIGHT, MOTION_POSE_R),
                    (Buttons::LEFT, MOTION_ALERT),
                    (Buttons::FORWARD, MOTION_SLEEP),
                ]
                .into_iter()
                .find(|&(arrow, _)| t.input.intersects(arrow));
                if let Some((_, motion)) = pose {
                    t.request(motion, true);
                }
                return;
            }
            Some(MOTION_STAND) => {
                if let Some(right) = t.turns_right() {
                    let turn = if right {
                        MOTION_STAND_TURN_R
                    } else {
                        MOTION_STAND_TURN_L
                    };
                    t.request(turn, false);
                } else if (self.motion.frame == 0)
                    && (shared.rand.rand() % if jp { 20 } else { 100 } == 0)
                    && !(jp && matches!(self.state, AiState::Alert | AiState::Lost))
                {
                    let fidget = if shared.rand.rand() & 1 != 0 {
                        MOTION_FIDGET_A
                    } else {
                        MOTION_FIDGET_B
                    };
                    t.request(fidget, true);
                }
            }
            Some(turn @ (MOTION_STAND_TURN_R | MOTION_STAND_TURN_L)) => {
                let right = turn == MOTION_STAND_TURN_R;
                if self.turning_on(t, right, shared) {
                    self.rot.y += t.turn_with(if right { self.turn } else { -self.turn });
                } else {
                    t.request(MOTION_STAND, true);
                }
            }
            _ => {}
        }
        if self.flags.contains(HumanFlags::ARMED) {
            t.request(MOTION_ARMED, true);
            return;
        }
        if let Some(command) = t.command {
            match command {
                PadCmd::RollF => t.request(MOTION_ROLL_F, true),
                PadCmd::RollB => t.request(MOTION_ROLL_B, true),
                PadCmd::RollL => t.request(MOTION_ROLL_L, true),
                PadCmd::RollR => t.request(MOTION_ROLL_R, true),
                _ => {}
            }
        } else if self.pressed(Buttons::JUMP) {
            self.jump(t, shared);
        } else if self.pressed(Buttons::ITEM) {
            self.use_selected(t, shared);
        } else if t.input.contains(Buttons::CROUCH) {
            t.request(MOTION_CROUCH, true);
        } else if t.input.contains(Buttons::FORWARD) {
            t.request(MOTION_WALK, true);
        } else if t.input.contains(Buttons::BACK) {
            t.request(MOTION_WALK_BACK, true);
        } else if self.pressed(Buttons::ATTACK) {
            t.request(MOTION_WEAPON_DRAW, true);
        }
    }

    /// Fidgets until hurt or alerted, sleeps (put away, on its last frame) until a button, the
    /// alert draws the weapon, other poses until they end.
    pub(super) fn act_pose(&mut self, t: &mut Tick, shared: &mut Shared) {
        let jp = shared.tables.edition.japan();
        match self.playing() {
            Some(MOTION_POSE_R) => {
                if (self.motion.loops != 0) && (!t.input.is_empty()) {
                    self.idle(t, shared);
                }
            }
            Some(MOTION_FIDGET_A | MOTION_FIDGET_B) => {
                if !jp
                    && ((self.hp != self.max_hp)
                        || matches!(self.state, AiState::Alert | AiState::Lost))
                {
                    self.idle(t, shared);
                }
                if self.motion.frame == 1 {
                    self.voice(HumanSe::Fidget, shared);
                }
                if self.ended() {
                    self.idle(t, shared);
                }
            }
            Some(MOTION_SLEEP) => {
                if (self.motion.frame == 1) && !jp {
                    self.attack_end(&mut shared.collisions);
                    self.sheathe_long(shared);
                }
                if (self.motion.frame == 0) && (self.motion.loops > 0) {
                    let last = self.motion.anim.as_ref().map_or(0, |a| a.frames) - 1;
                    self.motion.hold_at(last, -1);
                    self.stop_ground();
                }
                if (self.motion.loops == -1) && (!t.input.is_empty()) {
                    t.request(MOTION_GET_UP, true);
                    self.apply(t, shared);
                    self.motion.frame = self.video.pick(-12, -15);
                }
            }
            Some(MOTION_ALERT) => {
                if self.motion.frame == 1 {
                    self.voice(HumanSe::PainA, shared);
                }
                if self.ended() {
                    t.request(MOTION_WEAPON_DRAW, true);
                }
            }
            _ => {
                if self.ended() {
                    self.idle(t, shared);
                }
            }
        }
    }

    pub(super) fn act_walk(&mut self, t: &mut Tick, area: &Area, shared: &mut Shared) {
        match self.playing() {
            Some(MOTION_WALK) => {
                let half = self.motion.anim.as_ref().map_or(0, |a| a.frames / 2);
                if (self.motion.frame == 1) || (self.motion.frame == half) {
                    self.se_here(SE_STEP, shared);
                }
                if !t.input.contains(Buttons::FORWARD) {
                    t.request(MOTION_STAND, true);
                } else if self.contact.contains(Contact::WALL)
                    && (shared.tables.edition != Edition::Jp1)
                {
                    self.ledge_from_walk(area, shared);
                } else if t.turning() {
                    self.rot.y += t.turn_by(self.turn);
                    self.step();
                }
            }
            Some(MOTION_WALK_BACK) => {
                if self.motion.frame == 1 {
                    self.se_here(SE_STEP, shared);
                }
                if !t.input.contains(Buttons::BACK) {
                    t.request(MOTION_STAND, true);
                }
                self.rot.y += t.turn_by(self.turn);
                self.step();
            }
            Some(MOTION_ROLL_F | MOTION_ROLL_B | MOTION_ROLL_R | MOTION_ROLL_L) => {
                if self.motion.frame == 1 {
                    self.se_here(SE_ROLL, shared);
                }
                if self.ended() {
                    t.request(MOTION_STAND, true);
                }
            }
            _ => {}
        }
        if self.pressed(Buttons::JUMP) {
            self.jump(t, shared);
        } else if self.pressed(Buttons::ITEM) {
            self.use_selected(t, shared);
        } else if t.input.contains(Buttons::CROUCH) {
            t.request(MOTION_CROUCH, true);
        } else if self.pressed(Buttons::ATTACK) {
            t.request(MOTION_WEAPON_DRAW, true);
        }
    }

    /// The stance with a weapon; at the player's death (`SceneLock::Death`) it is put away.
    pub(super) fn act_armed(&mut self, t: &mut Tick, shared: &mut Shared, others: &mut Others) {
        let jp = shared.tables.edition.japan();
        match self.playing() {
            Some(MOTION_ARMED) => {
                if let Some(right) = t.turns_right() {
                    let turn = if right {
                        MOTION_ARMED_TURN_R
                    } else {
                        MOTION_ARMED_TURN_L
                    };
                    t.request(turn, false);
                } else if (!jp) && (t.command == Some(PadCmd::StrikeCombo)) {
                    t.request(MOTION_STRIKE_COMBO, true);
                } else if (!jp) && (t.command == Some(PadCmd::JumpFlip)) {
                    t.request(MOTION_JUMP_FLIP, false);
                    self.walk(0x78, 0);
                } else if (self.motion.frame == 0) && (shared.rand.rand() % 20 == 0) {
                    t.request(MOTION_TAUNT, true);
                }
                if (shared.scene_lock == SceneLock::Death) && (self.motion.frame == 0) {
                    let sheathe = if !self.motions.has(MOTION_SHEATHE_PRE) {
                        MOTION_WEAPON_SHEATHE
                    } else {
                        MOTION_SHEATHE_PRE
                    };
                    t.request(sheathe, true);
                }
            }
            Some(turn @ (MOTION_ARMED_TURN_R | MOTION_ARMED_TURN_L)) => {
                let right = turn == MOTION_ARMED_TURN_R;
                self.rot.y += t.turn_with(if right { self.turn } else { -self.turn });
                if !self.turning_on(t, right, shared) {
                    t.request(MOTION_ARMED, true);
                }
            }
            Some(MOTION_BLOCK) => {
                self.slow_down();
                self.motion.frame -= 1;
                if self.motion.frame < self.motion.loops {
                    if (!jp) && t.input.contains(Buttons::BACK) {
                        t.request(MOTION_ARMED_BACK, true);
                    } else {
                        self.idle(t, shared);
                    }
                }
                if shared.frame & 3 == 0 {
                    self.dust(300, 10, 5, shared);
                }
                return;
            }
            Some(MOTION_SHEATHE_PRE) => {
                if self.ended() {
                    t.request(MOTION_WEAPON_SHEATHE, true);
                }
                return;
            }
            Some(MOTION_ARMED_POSE) => {
                if self.ended() {
                    t.request(MOTION_ARMED, true);
                }
                return;
            }
            _ => {}
        }
        if !self.flags.contains(HumanFlags::ARMED) {
            t.request(MOTION_STAND, true);
        } else if let Some(command) = t.command {
            match command {
                PadCmd::RollF => t.request(MOTION_ARMED_ROLL_F, true),
                PadCmd::StrikeRoll => t.request(MOTION_STRIKE_ROLL, true),
                PadCmd::RollB => t.request(MOTION_ARMED_ROLL_B, true),
                PadCmd::RollR => t.request(MOTION_ARMED_ROLL_R, true),
                PadCmd::RollL => t.request(MOTION_ARMED_ROLL_L, true),
                _ => {}
            }
        } else if self.pressed(Buttons::JUMP) {
            self.jump(t, shared);
        } else if self.pressed(Buttons::ITEM) {
            self.use_selected(t, shared);
        } else if t.input.contains(Buttons::CROUCH) {
            if self.pressed(Buttons::ATTACK) {
                t.request(MOTION_STRIKE_CROUCH, true);
            } else {
                t.request(MOTION_CROUCH, true);
            }
        } else if self.pressed(Buttons::ATTACK) {
            self.attack_input(t, shared, others);
        } else if t.input.contains(Buttons::FORWARD) {
            t.request(MOTION_ARMED_WALK, true);
        } else if t.input.contains(Buttons::BACK) {
            t.request(MOTION_ARMED_BACK, true);
        } else if let Some((strafe, dz)) = self.strafe(t) {
            t.request(strafe, false);
            self.walk(0, dz);
        }
    }

    /// Steps and rolls in the stance; turning while stepping is half as fast, stepping back —
    /// twice.
    pub(super) fn act_armed_walk(
        &mut self,
        t: &mut Tick,
        area: &Area,
        shared: &mut Shared,
        others: &mut Others,
    ) {
        let turn = self.turn / 2.0;
        match self.playing() {
            Some(MOTION_ARMED_WALK) => {
                let half = self.motion.anim.as_ref().map_or(0, |a| a.frames / 2);
                if (self.motion.frame == 0) || (self.motion.frame == half) {
                    let shallow = self.area.flags & area::SHALLOW != 0;
                    self.se_here(
                        if shallow {
                            SE_ARMED_STEP_B
                        } else {
                            SE_ARMED_STEP
                        },
                        shared,
                    );
                }
                if !t.input.contains(Buttons::FORWARD) {
                    t.request(MOTION_ARMED, true);
                } else if self.contact.contains(Contact::STEP_UP) {
                    self.set_motion(MOTION_STEP_UP, false, &shared.default);
                    self.walk(0x23, 0);
                    if self.step_up_alt {
                        self.motion.frame = self.video.pick(10, 13);
                    }
                    self.step_up_alt = !self.step_up_alt;
                } else if self.contact.contains(Contact::WALL) {
                    self.ledge_from_walk(area, shared);
                } else if t.turning() {
                    self.rot.y += t.turn_by(turn);
                    self.run(t);
                } else if t.input.contains(Buttons::CROUCH) {
                    t.request(MOTION_CROUCH, true);
                } else if !(t.side | self.side).is_empty() {
                    self.run(t);
                }
            }
            Some(MOTION_ARMED_STRAFE_R | MOTION_ARMED_STRAFE_L) => {
                if self.motion.frame == 1 {
                    self.se_here(SE_ARMED_STEP, shared);
                }
                match self.strafe(t) {
                    _ if t
                        .input
                        .intersects(Buttons::FORWARD | Buttons::BACK | Buttons::CROUCH) =>
                    {
                        t.request(MOTION_ARMED, true);
                    }
                    Some((strafe, dz)) => {
                        if t.turning() {
                            self.rot.y += t.turn_by(turn);
                        }
                        t.request(strafe, false);
                        self.walk(0, dz);
                    }
                    None => t.request(MOTION_ARMED, true),
                }
            }
            Some(MOTION_ARMED_BACK) => {
                if self.motion.frame == 1 {
                    self.se_here(SE_STEP, shared);
                }
                if !t.input.contains(Buttons::BACK) {
                    t.request(MOTION_ARMED, true);
                } else if t.command == Some(PadCmd::StrikeCombo) {
                    t.request(MOTION_STRIKE_COMBO, true);
                } else if t.turning() {
                    self.rot.y += t.turn_by(turn * 4.0);
                    self.step();
                }
                if t.input.contains(Buttons::CROUCH) {
                    if self.pressed(Buttons::ATTACK) {
                        t.request(MOTION_STRIKE_CROUCH, true);
                        return;
                    }
                    t.request(MOTION_CROUCH, true);
                }
            }
            Some(
                MOTION_ARMED_ROLL_F | MOTION_ARMED_ROLL_B | MOTION_ARMED_ROLL_R
                | MOTION_ARMED_ROLL_L,
            ) => {
                if self.playing() == Some(MOTION_ARMED_ROLL_F) {
                    if self.pressed(Buttons::ATTACK) {
                        self.attack_input(t, shared, others);
                    } else if self.pressed(Buttons::JUMP) {
                        self.jump(t, shared);
                    }
                }
                if self.motion.frame == 1 {
                    self.se_here(SE_ROLL, shared);
                }
                if self.motion.frame < self.video.pick(6, 7) {
                    self.dust(150, 12, 1, shared);
                }
                if self.ended() {
                    t.request(MOTION_ARMED, true);
                }
                return;
            }
            _ => {}
        }
        if t.command == Some(PadCmd::JumpFlip) {
            t.request(MOTION_JUMP_FLIP, false);
            self.walk(
                if shared.tables.edition.japan() {
                    110
                } else {
                    0x78
                },
                0,
            );
        } else if self.pressed(Buttons::JUMP) {
            self.jump(t, shared);
        } else if self.pressed(Buttons::ITEM) {
            self.use_selected(t, shared);
        } else if self.pressed(Buttons::ATTACK) {
            self.attack_input(t, shared, others);
        }
    }

    /// A jump from the ground — up, or off to the side held; from the start of a forward roll — a
    /// rolling jump.
    fn jump(&mut self, t: &mut Tick, shared: &mut Shared) {
        let jp = shared.tables.edition.japan();
        self.dust(150, 12, 8, shared);
        if !self.motions.has(MOTION_JUMP) {
            return;
        }
        if self.motion_no(t) == Some(MOTION_ARMED_ROLL_F) {
            let roll_frames = if jp { 6 } else { self.video.pick(9, 11) };
            if (self.motion.frame < roll_frames) && (self.motions.has(MOTION_JUMP_ROLL)) {
                t.request(MOTION_JUMP_ROLL, false);
                self.walk(0x7f, 0);
                if self.player {
                    self.se_here(SE_PLAYER_JUMP, shared);
                }
                self.se_here(SE_JUMP, shared);
            }
            return;
        }
        self.snap_to_body(shared);
        t.request(MOTION_JUMP, false);
        if shared.tables.edition == Edition::Eu {
            self.vel.y = 0.0;
        }
        let sides: [(Buttons, i16, i8, i8); 4] = [
            (Buttons::FORWARD, MOTION_JUMP_F, 100, 0),
            (Buttons::BACK, MOTION_JUMP_B, -100, 0),
            (Buttons::RIGHT, MOTION_JUMP_R, 0, -100),
            (Buttons::LEFT, MOTION_JUMP_L, 0, 100),
        ];
        match sides
            .into_iter()
            .find(|&(input, ..)| t.input.intersects(input))
        {
            Some((_, motion, dx, dz)) => {
                if self.motions.has(motion) {
                    t.request(motion, false);
                }
                self.walk(dx.into(), dz.into());
            }
            None => self.stop_ground(),
        }
    }

    /// The motion asked for this tick, else the one playing.
    pub(super) fn motion_no(&self, t: &Tick) -> Option<i16> {
        t.request.map_or(self.playing(), |(motion, _)| Some(motion))
    }

    /// The motion asked for now rather than after the action. False — nothing started.
    pub(super) fn apply(&mut self, t: &mut Tick, shared: &Shared) -> bool {
        let held = shared.locked && (shared.locks.iter().flatten()).any(|l| l.human == self.id);
        if held {
            return false;
        }
        t.request
            .take()
            .is_some_and(|(motion, step)| self.set_motion(motion, step, &shared.default))
    }

    /// Onto the body's box.
    pub(super) fn snap_to_body(&mut self, shared: &Shared) {
        let body = shared.collisions[self.body_box(&shared.collisions)].pos;
        (self.pos.x, self.pos.z) = (body.x as f32, body.z as f32);
    }

    /// The side held moves `vel` by 10, while no more than 100 on either axis.
    pub(super) fn air_control(&mut self, input: Buttons) {
        if !input.intersects(Buttons::DIRS) {
            return;
        }
        let (x, z) = if input.contains(Buttons::FORWARD) {
            (10.0, 0.0)
        } else if input.contains(Buttons::BACK) {
            (-10.0, 0.0)
        } else if input.contains(Buttons::RIGHT) {
            (0.0, -10.0)
        } else {
            (0.0, 10.0)
        };
        let v = offset(self.rot.y, x, z) + Vec2::new(self.vel.x, self.vel.z);
        if v.abs().max_element() <= 100.0 {
            (self.vel.x, self.vel.z) = (v.x, v.y);
        }
    }

    /// Up and down by the animation's frame, steered by the side held; × by a wall kicks off it; at
    /// the end — a fall, on a floor — a landing; a short landing cries.
    pub(super) fn act_jump(&mut self, t: &mut Tick, area: &Area, shared: &mut Shared) {
        let playing = self.playing();
        if self.pressed(Buttons::JUMP) && (playing != Some(MOTION_WALL_KICK)) {
            let probe = &mut shared.probe;
            let near = area.check(probe, self.pos.as_ivec3(), i32::from(self.radius) + 300, 0);
            if (near.wall != 0)
                && (self
                    .motion
                    .play(MOTION_WALL_KICK, &self.motions, &shared.default))
            {
                let dir = shared.tables.wall_dirs[usize::from(near.wall)];
                self.pos.y -= 500.0;
                if let Some(dir) = dir {
                    self.rot.y = angle(dir.into()) + PI;
                    self.walk(-100, 0);
                } else {
                    (self.vel.x, self.vel.z) = (-self.vel.x, -self.vel.z);
                }
                self.se_here(SE_PLAYER_JUMP, shared);
            }
            return;
        }
        if self.contact.intersects(Contact::LANDED | Contact::NO_FLOOR)
            && (self.motion.frame > self.video.pick(0, 1))
        {
            let p = self.pos.as_ivec3();
            if area
                .floor(&mut shared.probe, p.x, p.y, p.z, 0)
                .is_some_and(|floor| floor > p.y)
            {
                self.set_motion(MOTION_FALL, false, &shared.default);
                self.voice(HumanSe::PainA, shared);
                self.motion.frame >>= 2;
                if self.player {
                    shared.vibration.vibrate(vibration::FULL, 10, 0);
                }
            } else if playing == Some(MOTION_JUMP_FLIP) {
                // The flip's turn of part 0 goes to the body.
                self.rot.y += self.motion.pose.rots[0].y;
                self.motion.pose.rots[0].y = 0.0;
                t.request(MOTION_LAND_FLIP, true);
            } else {
                t.request(MOTION_LAND, false);
            }
            return;
        }
        if self.ended() {
            self.set_motion(MOTION_FALL, false, &shared.default);
            match playing {
                Some(MOTION_JUMP_FLIP) => {
                    self.rot.y += PI;
                    self.motion.pose.rots[0].y = 0.0;
                    self.motion.frame >>= 1;
                }
                Some(MOTION_JUMP_ROLL) => self.motion.frame >>= 1,
                _ => {}
            }
            return;
        }
        let frames = self.motion.anim.as_ref().map_or(0, |a| a.frames);
        let rise = f32::from(self.motion.frame - (frames >> 1));
        self.vel.y = rise
            * if playing == Some(MOTION_JUMP_ROLL) {
                gravity(self.video) / 2.0
            } else {
                gravity(self.video)
            };
        if (playing == Some(MOTION_WALL_KICK)) && shared.tables.edition.japan() {
            return;
        }
        if playing != Some(MOTION_JUMP_ROLL) {
            self.air_control(t.input);
        }
        if (t.input.contains(Buttons::ATTACK))
            && (playing != Some(MOTION_JUMP_FLIP))
            && (self.vel.y > 0.0)
            && self.flags.contains(HumanFlags::ARMED)
        {
            t.request(MOTION_STRIKE_AIR, false);
        }
    }

    /// Falling, landing and the step up.
    pub(super) fn act_fall(&mut self, t: &mut Tick, shared: &mut Shared, others: &Others) {
        let jp = shared.tables.edition.japan();
        match self.playing() {
            Some(MOTION_WEAPON_DRAW) => {
                let half = self.motion.anim.as_ref().map_or(0, |a| a.frames / 2);
                if self.motion.frame == 1 {
                    self.attack_end(&mut shared.collisions);
                    match self.kind {
                        HUMAN_T_ROUJYU | HUMAN_T_HIME | HUMAN_T_TONO => self.idle(t, shared),
                        _ if self.flags.contains(HumanFlags::ARMED) => {
                            t.request(MOTION_ARMED, true)
                        }
                        _ => {}
                    }
                } else if self.motion.frame == half {
                    self.voice(HumanSe::Draw, shared);
                    self.weapon_hold(true, &mut shared.collisions);
                } else if self.ended() {
                    if jp {
                        self.state = AiState::Lost;
                        self.mind.goal = Some(self.pos.xz());
                        self.mind.count = 1;
                    } else if self.state == AiState::Idle {
                        (self.state, self.flags) =
                            (AiState::Attack, self.flags | HumanFlags::NOTICED);
                        self.mind.goal = Some(
                            self.player_in(others)
                                .expect("a stage has the player")
                                .pos
                                .xz(),
                        );
                        self.mind.count = 1;
                    }
                    t.request(MOTION_ARMED, true);
                }
            }
            Some(MOTION_WEAPON_SHEATHE) => {
                let half = self.motion.anim.as_ref().map_or(0, |a| a.frames / 2);
                if self.motion.frame == 1 {
                    self.attack_end(&mut shared.collisions);
                    if !self.flags.contains(HumanFlags::ARMED) {
                        t.request(MOTION_STAND, true);
                    }
                } else if self.motion.frame == half {
                    self.voice(HumanSe::Sheathe, shared);
                    self.weapon_hold(false, &mut shared.collisions);
                } else if self.ended() {
                    t.request(MOTION_STAND, true);
                }
            }
            Some(MOTION_TRAPPED) => {
                if self.ended() {
                    self.idle(t, shared);
                }
            }
            Some(MOTION_FALL) => {
                let video = self.video;
                let fast = video.pick(self.motion.frame < -44, self.motion.frame == -59);
                if fast && (self.vel.y > 200.0) {
                    self.motion.frame = video.pick(-25, -30);
                }
                if (self.vel.y > 0.0) && self.pressed(Buttons::ATTACK) {
                    t.request(MOTION_STRIKE_AIR, false);
                }
                let landed = self.contact.contains(Contact::LANDED) || (self.area.dy <= 0);
                if landed && jp {
                    match self.motion.frame {
                        f if f < -45 => {
                            self.idle(t, shared);
                            self.se_here(SE_LAND, shared);
                        }
                        f if f < -30 => t.request(MOTION_LAND, false),
                        _ => t.request(MOTION_LAND_HARD, false),
                    }
                } else if landed {
                    match self.motion.frame {
                        f if f < video.pick(-33, -40) => {
                            self.idle(t, shared);
                            self.se_here(SE_LAND, shared);
                        }
                        f if f < video.pick(-16, -20) => t.request(MOTION_LAND, false),
                        _ if self.kind & HUMAN_G_MASK != HUMAN_G_ROUNIN => {
                            t.request(MOTION_LAND_HARD, false)
                        }
                        _ => {
                            let knockdown = if shared.rand.rand() & 1 != 0 {
                                MOTION_KNOCKDOWN_F
                            } else {
                                MOTION_KNOCKDOWN_B
                            };
                            t.request(knockdown, false);
                            self.hp = (self.hp - 10).max(0);
                            self.voice(HumanSe::Scream, shared);
                            shared.hud.show(self);
                        }
                    }
                } else if self.motion.frame < video.pick(-37, -45) {
                    self.vel.x /= 2.0;
                    self.vel.z /= 2.0;
                }
            }
            Some(id @ (MOTION_LAND | MOTION_LAND_HARD | MOTION_LAND_FLIP)) => {
                if (id != MOTION_LAND_FLIP)
                    && (self.motion.frame == 1)
                    && self.player
                    && (shared.tables.edition == Edition::Eu)
                {
                    shared.camera.set_mode(camera::Mode::Follow, self);
                }
                if (id != MOTION_LAND_FLIP)
                    && !jp
                    && (self.motion.frame < self.video.pick(4, 5))
                    && (t.input.contains(Buttons::CROUCH))
                    && self.pressed(Buttons::JUMP)
                {
                    t.request(MOTION_CROUCH_TURN, true);
                    self.rot.y += PI;
                }
                if self.motion.frame == 1 {
                    let land = self.motion_no(t) == Some(MOTION_LAND);
                    self.se_here(if land { SE_LAND } else { SE_LAND_HARD }, shared);
                    self.dust(300, 12, 10, shared);
                }
                // A landing's own full shake at frame 1 is overwritten by this one at once. Japan's
                // shakes only for the hard one.
                if (self.motion.frame == 1) && self.player {
                    match self.motion_no(t) {
                        Some(MOTION_LAND_HARD) => shared.vibration.vibrate(vibration::FULL, 0, 30),
                        _ if !jp => shared.vibration.vibrate(vibration::FULL, 5, 0),
                        _ => {}
                    }
                }
                if self.ended() {
                    self.idle(t, shared);
                } else {
                    self.vel.x *= 0.75;
                    self.vel.z *= 0.75;
                }
            }
            Some(MOTION_STEP_UP) => {
                let half = self.motion.anim.as_ref().map_or(0, |a| a.frames / 2);
                if (self.motion.frame == half) || self.ended() {
                    self.set_motion(MOTION_ARMED_WALK, true, &shared.default);
                    self.se_here(SE_ROLL, shared);
                }
            }
            _ => {}
        }
    }

    /// Hanging on a ledge, along it and up onto it.
    pub(super) fn act_ledge(&mut self, t: &mut Tick, area: &Area, shared: &mut Shared) {
        self.vel.y = 0.0;
        match self.playing() {
            Some(MOTION_LEDGE_HANG) => {
                if t.input.contains(Buttons::BACK) {
                    // Let go: down by 100 until no ledge is in reach.
                    let mut y = self.pos.y;
                    loop {
                        y += 100.0;
                        self.pos.y = y;
                        if !self.ledge(area, shared) {
                            break;
                        }
                    }
                    t.request(MOTION_FALL, false);
                } else if t.input.contains(Buttons::RIGHT) {
                    t.request(MOTION_LEDGE_R, true);
                } else if t.input.contains(Buttons::LEFT) {
                    t.request(MOTION_LEDGE_L, true);
                } else if t.input.contains(Buttons::FORWARD) {
                    let p = self.pos.as_ivec3();
                    if area
                        .floor(&mut shared.probe, p.x, p.y - 2000, p.z, area::HIGH)
                        .is_some()
                    {
                        t.request(MOTION_LEDGE_CLIMB, true);
                    }
                }
            }
            Some(MOTION_LEDGE_R | MOTION_LEDGE_L) => {
                if !t.input.intersects(Buttons::TURN) {
                    t.request(MOTION_LEDGE_HANG, true);
                } else if !self.ledge(area, shared) {
                    t.request(MOTION_FALL, false);
                }
                if self.motion.frame == 1 {
                    self.se_here(SE_THUD, shared);
                }
            }
            Some(MOTION_LEDGE_CLIMB) => {
                if self.ended() {
                    self.idle(t, shared);
                    return;
                }
                if self.motion.frame >= 0 {
                    self.vel.y = self.video.pick(-42.0, -35.0);
                    if self.motion.frame >= self.video.pick(0x22, 0x29) {
                        self.walk(100, 0);
                    }
                }
            }
            Some(MOTION_LEDGE_GRAB) if self.ended() => t.request(MOTION_LEDGE_HANG, true),
            _ => {}
        }
        if self.contact.contains(Contact::BUMP) {
            self.walk(-10, 0);
            t.request(MOTION_FALL, false);
        }
    }

    /// Steps, turns, rolls and the turning hop (R1 + ×) crouched; by a wall — `MOTION_CORNER`.
    pub(super) fn act_crouch(
        &mut self,
        t: &mut Tick,
        area: &Area,
        shared: &mut Shared,
        others: &mut Others,
    ) {
        let jp = shared.tables.edition.japan();
        let turn = self.turn / 2.0;
        let moving = |h: &Self| (h.vel.x != 0.0) || (h.vel.z != 0.0);
        // The floor (`area::HIGH`, relative to the point) `n` steps of `vel` ahead.
        let dy_ahead = |h: &Self, probe: &mut Probe, n: f32| {
            let p = (h.pos + Vec3::new(h.vel.x, 0.0, h.vel.z) * n).as_ivec3();
            area.floor(probe, p.x, p.y, p.z, area::HIGH)
                .map(|f| f - p.y)
        };
        let hop = |h: &mut Self, t: &mut Tick| {
            t.request(MOTION_CROUCH_TURN, true);
            h.rot.y += PI;
        };
        // While stepping crouched: still (R1 released, crouch), turning (↓ with a side; `rot.y` by
        // `turn`), else the step.
        let crouch_step = |h: &mut Self, t: &mut Tick, held: Buttons, turning: Option<f32>| {
            if !t.input.intersects(held) {
                t.request(MOTION_CROUCH, true);
            } else if let Some(turn) = turning {
                h.rot.y += turn;
                h.vel = Vec3::new(0.0, h.vel.y, 0.0);
            } else if !moving(h) {
                h.step();
            }
        };
        let stepping = matches!(
            self.playing(),
            Some(MOTION_CROUCH_F | MOTION_CROUCH_B | MOTION_CROUCH_R | MOTION_CROUCH_L)
        );
        if stepping && (self.motion.frame == 1) {
            self.se_here(SE_STEP, shared);
        }
        match self.playing() {
            Some(MOTION_CROUCH) => {
                if self.ended() {
                    self.motion.loops = -1;
                }
                if t.input.contains(Buttons::FORWARD) {
                    t.request(MOTION_CROUCH_F, true);
                } else if t.input.contains(Buttons::BACK) {
                    t.request(MOTION_CROUCH_B, true);
                } else if t.input.contains(Buttons::RIGHT) {
                    t.request(MOTION_CROUCH_R, true);
                } else if t.input.contains(Buttons::LEFT) {
                    t.request(MOTION_CROUCH_L, true);
                } else if self.pressed(Buttons::JUMP) && !jp {
                    hop(self, t);
                }
            }
            Some(MOTION_CROUCH_F) => {
                if !t.input.contains(Buttons::FORWARD) {
                    t.request(MOTION_CROUCH, true);
                } else if self.pressed(Buttons::JUMP) && !jp {
                    hop(self, t);
                }
            }
            Some(MOTION_CROUCH_B) => {
                let turning = t.turning().then(|| t.turn_by(turn));
                crouch_step(self, t, Buttons::BACK, turning);
            }
            // Turning back and to the side, only by the arrow of that side.
            Some(MOTION_CROUCH_R) => {
                let turning = (t.input.contains(Buttons::BACK))
                    && ((t.arrows().contains(Buttons::RIGHT)) || (t.turn != 0.0));
                let turning = turning.then(|| t.turn_with(turn));
                crouch_step(self, t, Buttons::RIGHT, turning);
            }
            Some(MOTION_CROUCH_L) => {
                let turning = (t.input.contains(Buttons::BACK))
                    && ((t.arrows().contains(Buttons::LEFT)) || (t.turn != 0.0));
                let turning = turning.then(|| t.turn_with(-turn));
                crouch_step(self, t, Buttons::LEFT, turning);
            }
            Some(MOTION_CROUCH_TURN) => {
                if self
                    .motion
                    .anim
                    .as_ref()
                    .is_some_and(|a| self.motion.frame == a.frames >> 1)
                {
                    self.se_here(SE_ROLL, shared);
                    shared.camera.snap = true;
                }
                if self.ended() {
                    t.request(MOTION_CROUCH, true);
                }
            }
            _ => {
                // A roll stops short of a rise of more than 450 or of no floor; off an edge it
                // rolls on through the air.
                if self.motion.frame == 1 {
                    self.se_here(SE_ROLL, shared);
                    return;
                }
                if self.ended() {
                    t.request(MOTION_CROUCH, true);
                } else if moving(self)
                    && dy_ahead(self, &mut shared.probe, 4.0).is_none_or(|dy| dy < -450)
                {
                    self.pos -= Vec3::new(self.vel.x, 0.0, self.vel.z);
                    self.stop_ground();
                }
                return;
            }
        }
        let no = t.request.map_or(self.playing(), |(m, _)| Some(m));
        if no == Some(MOTION_CROUCH_TURN) {
            return;
        }
        // No floor stays negative in the original's `abs`: no floor ahead does not stop the step.
        if (no != Some(MOTION_CROUCH))
            && moving(self)
            && dy_ahead(self, &mut shared.probe, 16.0).is_some_and(|dy| dy.abs() >= 500)
        {
            self.stop_ground();
        }
        if let Some(command) = t.command {
            if let Some(roll) = command.crouch_roll() {
                t.request(roll, true);
            }
        } else if self.pressed(Buttons::ATTACK) {
            self.attack_input(t, shared, others);
        } else if self.pressed(Buttons::ITEM) && !jp {
            self.use_selected(t, shared);
        } else if !t.input.contains(Buttons::CROUCH) {
            self.idle(t, shared);
        } else if (shared.ai.ki_prev != 0) || jp {
            self.wall_check(t, area, shared);
        }
    }

    /// A player with a straight wall within `radius + 100` presses against it (`MOTION_CORNER`).
    /// The wall's floor query, or `None`.
    fn wall_check(&self, t: &mut Tick, area: &Area, shared: &mut Shared) -> Option<Ground> {
        if (!matches!(self.kind, HUMAN_T_RIKIMARU | HUMAN_T_AYAME))
            || (self.area.flags & area::SLOPE != 0)
        {
            return None;
        }
        let wall = area.check(
            &mut shared.probe,
            self.pos.as_ivec3(),
            i32::from(self.radius) + 100,
            area::HIGH | area::DEEP,
        );
        if wall.flags & area::SLOPE != 0 {
            return None;
        }
        let dir = shared.tables.wall_dirs[usize::from(wall.wall)]?;
        if self.action != Action::Corner {
            // 45°: diagonal walls are pressed against only along from a corner.
            if dir & 0x200 != 0 {
                return None;
            }
            t.request(MOTION_CORNER, true);
        }
        Some(wall)
    }

    /// Pressed against a wall (`MOTION_CORNER`), crouched steps along it to peep out
    /// (`MOTION_CORNER_L`/`_R`), crouched rolls away, throws round the corner (△).
    pub(super) fn act_corner(&mut self, t: &mut Tick, area: &Area, shared: &mut Shared) {
        let jp = shared.tables.edition.japan();
        // The pad's direction as a quarter turn (forward, right, back, left) against part 0's
        // quarter: the way along the wall it holds, `None` — none or into the wall.
        let along = |h: &Self, t: &Tick| {
            let held = (t.input.bits() >> 12).trailing_zeros() as i32;
            let quarter = h.body_quarter();
            let side = if quarter == ((held + 1) & 3) {
                MOTION_CORNER_L
            } else {
                MOTION_CORNER_R
            };
            ((t.input.intersects(Buttons::DIRS)) && (quarter != ((held + 2) & 3)))
                .then_some((side, quarter == held))
        };
        match self.playing() {
            Some(MOTION_CORNER) => {
                if self.motion.frame < 0 {
                    let Some(wall) = self.wall_check(t, area, shared) else {
                        t.request(MOTION_CROUCH, true);
                        self.motion.mask = MOTION_MASK_ALL;
                        return;
                    };
                    self.turn_to_wall(&wall, shared);
                } else if (self.motion.loops > 0) || jp {
                    self.motion.loops = -1;
                }
                if (jp || !self.corner_roll(t, shared)) && (self.motion.loops == -1) {
                    if let Some((side, _)) = along(self, t) {
                        self.motion.play(side, &self.motions, &shared.default);
                        self.stop_ground();
                        self.motion.mask = MOTION_MASK_NO_ROOT;
                        self.motion.pose.rots[0].x = angle(-0x69);
                    } else if (!t.input.intersects(Buttons::DIRS))
                        && self.pressed(Buttons::ITEM)
                        && !jp
                    {
                        self.corner_throw_start(t, shared);
                    }
                }
            }
            Some(MOTION_CORNER_L | MOTION_CORNER_R) => {
                if !self.corner_roll(t, shared) && (self.motion.frame >= 0) {
                    if !t.input.intersects(Buttons::DIRS) {
                        t.request(MOTION_CORNER, true);
                        self.motion.mask = MOTION_MASK_ALL;
                    } else if let Some((side, outwards)) = along(self, t) {
                        self.step_along_wall(t, side, outwards, area, shared);
                    }
                }
            }
            Some(MOTION_CORNER_THROW_A | MOTION_CORNER_THROW_B) => {
                self.corner_throw(t, shared);
                return;
            }
            _ => unreachable!("no other motion of Action::Corner"),
        }
        if !t.input.contains(Buttons::CROUCH) {
            self.motion.mask = MOTION_MASK_ALL;
            self.idle(t, shared);
        }
    }

    /// Part 0's facing as a quarter turn, 0..=3.
    fn body_quarter(&self) -> i32 {
        (units(self.motion.pose.rots[0].y) >> 10) & 3
    }

    /// △ against the wall: by a corner — the view looking round it (`camera::Mode::Corner*`), part
    /// 0 turned to that side — `MOTION_CORNER_THROW_A` (`CornerNx*`) or `_B` (`CornerPx*`) throws
    /// `Shared::player_item` round it if spikes, a bomb, smoke or a bait; otherwise the buzzer.
    fn corner_throw_start(&mut self, t: &mut Tick, shared: &mut Shared) {
        let motion = match (shared.camera.mode, self.body_quarter()) {
            (camera::Mode::CornerNxPz, 3) | (camera::Mode::CornerNxNz, 2) => {
                Some(MOTION_CORNER_THROW_A)
            }
            (camera::Mode::CornerPxNz, 2) | (camera::Mode::CornerPxPz, 1) => {
                Some(MOTION_CORNER_THROW_B)
            }
            _ => None,
        };
        shared.corner_throw = shared.player_item;
        if let Some(motion) = motion
            && matches!(
                shared.corner_throw,
                Some(ItemKind::Makibisi | ItemKind::Fire | ItemKind::Smoke | ItemKind::Dokudango)
            )
        {
            t.request(motion, true);
            self.motion.mask = MOTION_MASK_NO_ROOT;
        } else {
            self.se_here(SE_BUZZER, shared);
        }
    }

    /// `MOTION_CORNER_THROW_A`/`_B` at the end of its first play: `Shared::corner_throw` from the
    /// hand (part 13 or 14), 500 round the corner — five spikes fanned out or one at 120 — then
    /// pressed against the wall again.
    fn corner_throw(&mut self, t: &mut Tick, shared: &mut Shared) {
        if !self.ended() {
            return;
        }
        let b = self.playing() == Some(MOTION_CORNER_THROW_B);
        let side = if b { -0x400 } else { 0x400 };
        let mut d = (units(self.motion.pose.rots[0].y) + units(self.rot.y) + side) & 0xf00;
        // Fixed-point `sin(d) * k >> 12`, `cos(d) * k >> 12`: rounded down.
        let by = |d: i32, k: i32| {
            let (s, c) = angle(d).sin_cos();
            ((s * k as f32).floor() as i32, (c * k as f32).floor() as i32)
        };
        let kind = shared.corner_throw.expect("a corner throw has its item");
        self.items[kind] -= 1;
        let (x, z) = by(d, 500);
        let from = self.part_at(13 + usize::from(b)).as_ivec3() - IVec3::new(x, 0, z);
        d += side / 2;
        if kind == ItemKind::Makibisi {
            for _ in 0..5 {
                let rand = &mut shared.rand;
                d += rand.rand() % 20 - 10;
                let (x, _) = by(d, -30 - rand.rand() % 200);
                let y = -(rand.rand() % 30);
                let (_, z) = by(d, -30 - rand.rand() % 200);
                item::throw(kind, self.id, from, [x, y, z].map(|v| v as i16), shared);
            }
        } else {
            let (x, z) = by(d, -120);
            item::throw(kind, self.id, from, [x as i16, 0, z as i16], shared);
            if kind == ItemKind::Dokudango {
                self.set_motion(MOTION_ITEM_TOSS, true, &shared.default);
            }
        }
        t.request(MOTION_CORNER, true);
        self.motion.mask = MOTION_MASK_ALL;
    }

    /// While blending into `MOTION_CORNER`: the facing to the nearest quarter turn, the body (part
    /// 0, the chest — part 2 — on a side wall) turned to the wall and 300 off it. The original
    /// writes these first keys into the animation shared by all who play it; the port changes its
    /// own copy.
    fn turn_to_wall(&mut self, wall: &Ground, shared: &Shared) {
        let mut rot = units(self.rot.y);
        let facing = snap_quarter(rot);
        let dir = shared.tables.wall_dirs[usize::from(wall.wall)]
            .expect("wall_check: a wall with a direction");
        let mut d = i32::from(dir) - facing;
        if d == 0 {
            rot += 0x800;
        }
        if d.abs() > 0x800 {
            d -= 0x1000 * d.signum();
        }
        // In whole units, as the original: the last frame lands on `facing` either way.
        self.rot.y = angle(rot + (facing - rot) / -i32::from(self.motion.frame));
        let mut anim = Anim::clone(
            self.motion
                .anim
                .as_ref()
                .expect("MOTION_CORNER has its animation"),
        );
        anim.bones[0][0].v.y = angle(d);
        anim.bones[2][0].v.y = if d & 0x400 != 0 { angle(-d) } else { 0.0 };
        let off = offset(angle(d), -300.0, 0.0);
        (anim.root[0].v.x, anim.root[0].v.z) = (off.x, off.y);
        self.motion.anim = Some(Arc::new(anim));
    }

    /// A crouched roll from the corner by `PadCmd::CrouchRoll*`, started at once and blended over 4
    /// frames. False — none.
    fn corner_roll(&mut self, t: &mut Tick, shared: &Shared) -> bool {
        let Some(roll) = t.command.and_then(PadCmd::crouch_roll) else {
            return false;
        };
        t.request(roll, true);
        self.motion.mask = MOTION_MASK_ALL;
        self.set_motion(roll, true, &shared.default);
        self.motion.frame = self.video.pick(-4, -5);
        true
    }

    /// `MOTION_CORNER_L`/`_R`: a step of 30 along the wall the pad holds. Where the wall's
    /// direction changes (its end, a corner) the step is undone and the character presses against
    /// it again, or — held outwards — stands up.
    fn step_along_wall(
        &mut self,
        t: &mut Tick,
        side: i16,
        outwards: bool,
        area: &Area,
        shared: &mut Shared,
    ) {
        if self.playing() != Some(side) {
            self.motion.play(side, &self.motions, &shared.default);
        }
        const STEP: i16 = 30;
        const BACK: i16 = -30;
        if t.input.contains(Buttons::FORWARD) {
            self.walk(STEP, 0);
        } else if t.input.contains(Buttons::BACK) {
            self.walk(BACK, 0);
        } else if t.input.contains(Buttons::LEFT) {
            self.walk(0, STEP);
        } else {
            self.walk(0, BACK);
        }
        let facing = (units(self.motion.pose.rots[0].y) + units(self.rot.y)) & 0xfff;
        let step = Vec3::new(self.vel.x, 0.0, self.vel.z);
        self.pos += step;
        // The original reads the direction of a wall `wall_check` did not find through a null
        // pointer: here it has changed.
        let wall = self.wall_check(t, area, shared);
        if wall
            .and_then(|w| shared.tables.wall_dirs[usize::from(w.wall)])
            .map(i32::from)
            != Some(facing)
        {
            if outwards {
                t.input = Buttons::empty();
            } else {
                self.pos -= step;
                self.motion
                    .play(MOTION_CORNER, &self.motions, &shared.default);
                self.motion.loops = -1;
                self.motion.mask = MOTION_MASK_ALL;
            }
        }
        self.stop_ground();
        if self.motion.frame == 1 {
            self.se_here(SE_STEP, shared);
        }
    }
}
