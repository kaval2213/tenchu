use super::*;
use glam::Mat3;
use std::f32::consts::TAU;

use crate::data::tests::video;
use crate::exe::tests::main_exe;
use crate::vol::tests::vol;

const UP: Buttons = Buttons::FORWARD;

/// ↑, then `gap` ticks of nothing, then ↑ again; the combo each tick, as a character's tick checks
/// it.
fn up_up(gap: usize) -> Vec<Option<PadCmd>> {
    let combos = Tables::read(&main_exe()).unwrap().combos;
    let mut hist = PadHist::default();
    let mut ids = Vec::new();
    for buttons in [UP]
        .into_iter()
        .chain([Buttons::empty()].repeat(gap))
        .chain([UP, UP])
    {
        hist.update(buttons);
        ids.push(hist.combo(&combos));
    }
    ids
}

#[test]
fn up_up_rolls_forward_within_the_window() {
    if crate::data::tests::no_data() {
        return;
    }
    let roll = Some(PadCmd::RollF);
    assert_eq!(up_up(1), [None, None, roll, None]);
    assert_eq!(up_up(4), [None, None, None, None, None, roll, None]);
    assert_eq!(up_up(5), [None; 8]);
}

#[test]
fn holding_is_one_press() {
    let mut hist = PadHist::default();
    for _ in 0..3 {
        hist.update(UP);
    }
    assert_eq!(
        (hist.hist, hist.trig),
        (
            [UP, Buttons::empty(), Buttons::empty(), Buttons::empty()],
            Buttons::empty()
        )
    );
}

fn read(path: &str) -> Vec<u8> {
    vol().read(&format!("HUMAN\\{path}")).unwrap()
}

/// The animation sets of the mission of `stage` (`STAGE<n>.AMD`) for Rikimaru.
fn sets_of(stage: Stage) -> Vec<Vec<Arc<Anim>>> {
    let amd = format!("STAGE{}.AMD", stage.index(Edition::Eu) + 1);
    ["COMMON.AMD", "RIKIMARU.AMD", &amd]
        .map(|name| crate::motion::parse(&read(name), video()).unwrap())
        .into()
}

pub(crate) fn akindo() -> Area {
    area_of(Stage::Akindo)
}

fn area_of(stage: Stage) -> Area {
    let mut vol = vol();
    let edition = vol.edition();
    let path = stage.info(edition).path("STAGE.ACM");
    Area::parse(&vol.read(&path).unwrap(), edition).unwrap()
}

/// The view at the mission 1 start.
const EYE: Vec3 = Vec3::new(-47129.0, -2472.0, -43947.0);
const TARGET: Vec3 = Vec3::new(-44390.0, -1346.0, -42615.0);

/// A character of type `kind` (model `<name>.MAD`) at the mission 1 start, with its sets as
/// `Game::new` loads them, seen from the camera there, thinking by the pad (`THINK_PAD`) as the
/// player does.
pub(crate) fn human(kind: i16, name: &str) -> (Human, Shared) {
    human_in(kind, name, Stage::Akindo)
}

/// `human` on the mission of `stage`: its animation sets and voices.
pub(super) fn human_in(kind: i16, name: &str, stage: Stage) -> (Human, Shared) {
    let exe = main_exe();
    let mut tables = Tables::read(&exe).unwrap();
    let mut weapons = WeaponModels::new(&mut tables);
    let model = Arc::new(Model::parse(&read(&format!("{name}.MAD"))).unwrap());
    let sets = sets_of(stage);
    let sets: Vec<&[Arc<Anim>]> = sets.iter().map(Vec::as_slice).collect();
    let start = Stage::Akindo.info(exe.edition());
    let camera = Camera::new(&exe, start.start).unwrap();
    // Only the player puts on the mission's character; the others' disguise is themselves, as at
    // Japan.
    let disguise = match (kind, &tables.disguise_kinds) {
        (HUMAN_T_RIKIMARU, Some(kinds)) => &tables.kind(kinds[0][0]).unwrap().name,
        _ => name,
    };
    let disguise = Model::parse(&read(&format!("{disguise}.MAD"))).unwrap();
    let shapes = Shapes::new(model.clone(), disguise).unwrap();
    let mut shared = Shared::new(tables, stage, &sets, camera, Some(shapes));
    shared.view = crate::view(EYE, TARGET);
    let mut vol = vol();
    let mut h = Human::create(
        0,
        kind,
        (start.start, start.rot_y),
        model,
        &sets,
        &mut shared,
        |id| weapons.get(&mut vol, id),
    )
    .unwrap();
    h.ai_init(ai::THINK_PAD);
    (h, shared)
}

/// Rikimaru, the player, at AKINDO's start; `shared` with AKINDO's sound bank.
pub(crate) fn rikimaru() -> (Human, Shared) {
    rikimaru_on(Stage::Akindo)
}

/// `rikimaru` with the animation sets and the sound bank of `stage`.
fn rikimaru_on(stage: Stage) -> (Human, Shared) {
    let (mut h, mut shared) = human_in(HUMAN_T_RIKIMARU, "RIKIMARU", stage);
    h.player = true;
    let bank = stage.index(shared.tables.edition) + 1;
    shared.sound.bank = crate::sound::stage_bank(&mut vol(), 0, bank, false).unwrap();
    (h, shared)
}

/// A tick of the only character: the collision update of its boxes, then `update`.
fn tick(h: &mut Human, command: impl Into<Command>, area: &Area, shared: &mut Shared) {
    let centres: Vec<_> = shared
        .collisions
        .iter()
        .map(|c| h.centre(c).as_ivec3())
        .collect();
    shared.collisions.update(&centres);
    shared.human_num = 1;
    h.update(command.into(), area, shared, &mut Others::default());
}

fn run(h: &mut Human, shared: &mut Shared, buttons: &[Buttons]) {
    steer(
        h,
        shared,
        &buttons.iter().map(|&b| b.into()).collect::<Vec<_>>(),
    );
}

fn steer(h: &mut Human, shared: &mut Shared, commands: &[Command]) {
    let area = akindo();
    for &c in commands {
        tick(h, c, &area, shared);
    }
}

const SIDE_LEFT: Command = Command {
    buttons: Buttons::empty(),
    side: Buttons::LEFT,
    turn: 0.0,
};

#[test]
fn a_player_starts_armed() {
    if crate::data::tests::no_data() {
        return;
    }
    let (h, _) = rikimaru();
    assert_eq!(
        (h.action, h.state, h.flags, h.contact, h.motion.id),
        (
            Action::Armed,
            AiState::Attack,
            HumanFlags::ARMED,
            Contact::empty(),
            Some(MOTION_ARMED),
        )
    );
    // The ninja sword in the hand, nothing at the side.
    assert_eq!(h.weapons_drawn(&h.parts(1.0)).count(), 1);
    assert_eq!(h.drawn[0].as_ref().map(|w| w.part), Some(13));
}

/// □ draws the katana from the sheath at the side halfway through `MOTION_WEAPON_DRAW`; sheathing
/// puts it back.
#[test]
fn a_guard_draws_and_sheathes_the_katana() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = human(0x10, "ROUNIN");
    // Armed, it goes for the player (`goal`): alone, it is the player.
    h.player = true;
    let parts = |h: &Human| {
        h.drawn
            .iter()
            .map(|w| w.as_ref().map(|w| w.part))
            .collect::<Vec<_>>()
    };
    let side = Vec3::new(f32::from(h.radius / 3), 0.0, 0.0);
    assert_eq!(parts(&h), [Some(0), Some(0)]);
    assert!(h.drawn.iter().flatten().all(|w| w.offset == side));
    run(&mut h, &mut shared, &[Buttons::ATTACK]);
    assert_eq!(
        (h.action, h.motion.id),
        (Action::Fall, Some(MOTION_WEAPON_DRAW))
    );
    let half = h.motion.anim.as_ref().unwrap().frames / 2;
    while h.motion.frame <= half {
        assert!(!h.flags.contains(HumanFlags::ARMED));
        run(&mut h, &mut shared, &[Buttons::empty()]);
    }
    // The blade in the hand, the hilt at the side put away, the sheath stays.
    assert!(h.flags.contains(HumanFlags::ARMED));
    assert_eq!(parts(&h), [Some(13), Some(0)]);
    while h.motion.id == Some(MOTION_WEAPON_DRAW) {
        run(&mut h, &mut shared, &[Buttons::empty()]);
    }
    assert_eq!((h.action, h.motion.id), (Action::Armed, Some(MOTION_ARMED)));
    // Japan's looks round where it stands.
    if shared.tables.edition.japan() {
        assert_eq!((h.state, h.mind.goal), (AiState::Lost, Some(h.pos.xz())));
    } else {
        assert!(h.flags.contains(HumanFlags::NOTICED));
        assert_eq!(h.state, AiState::Attack);
    }
    h.set_motion(MOTION_WEAPON_SHEATHE, true, &shared.default);
    while h.motion.id == Some(MOTION_WEAPON_SHEATHE) {
        run(&mut h, &mut shared, &[Buttons::empty()]);
    }
    assert_eq!(
        (h.action, h.flags.contains(HumanFlags::ARMED)),
        (Action::Stand, false)
    );
    assert_eq!(parts(&h), [Some(0), Some(0)]);
}

#[test]
fn forward_steps_along_the_facing_and_stops_on_release() {
    if crate::data::tests::no_data() {
        return;
    }
    for rot_y in [0.0, 1.0] {
        let (mut h, mut shared) = rikimaru();
        h.rot.y = rot_y;
        run(&mut h, &mut shared, &[UP]);
        assert_eq!(
            (h.action, h.motion.id),
            (Action::ArmedWalk, Some(MOTION_ARMED_WALK))
        );
        // `step.0` is the step forward, along the model's −z.
        let forward = f32::from(h.motion.anim.as_ref().unwrap().step.0) * walk_scale();
        assert!(forward > 0.0);
        let expected = Vec3::new(-rot_y.sin(), 0.0, -rot_y.cos()) * forward;
        assert!(h.vel.abs_diff_eq(expected, 1e-3), "{} != {expected}", h.vel);
        assert!((h.pos - h.prev).abs_diff_eq(h.vel, 1e-2));
        run(&mut h, &mut shared, &[UP, Buttons::empty()]);
        assert_eq!(
            (h.action, h.motion.id, h.vel),
            (Action::Armed, Some(MOTION_ARMED), Vec3::ZERO)
        );
    }
}

#[test]
fn holding_right_turns_by_turn_per_tick() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let rot_y = h.rot.y;
    run(&mut h, &mut shared, &[Buttons::RIGHT]);
    assert_eq!((h.motion.id, h.rot.y), (Some(MOTION_ARMED_TURN_R), rot_y));
    run(&mut h, &mut shared, &[Buttons::RIGHT; 3]);
    assert!((h.rot.y - rot_y - 3.0 * h.turn).abs() < 1e-5);
    run(&mut h, &mut shared, &[Buttons::empty()]);
    assert_eq!(h.motion.id, Some(MOTION_ARMED));
}

/// The mouse's `turn` turns in the stance as an arrow would, by exactly itself, and lets go as the
/// arrow does.
#[test]
fn turn_turns_the_stance_by_itself() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let rot_y = h.rot.y;
    let turn = |turn| Command {
        turn,
        ..Command::default()
    };
    steer(&mut h, &mut shared, &[turn(-0.3)]);
    assert_eq!((h.motion.id, h.rot.y), (Some(MOTION_ARMED_TURN_L), rot_y));
    steer(&mut h, &mut shared, &[turn(-0.3), turn(-0.01)]);
    assert!((h.rot.y - (rot_y - 0.31)).abs() < 1e-5, "{}", h.rot.y);
    steer(&mut h, &mut shared, &[turn(0.0)]);
    assert_eq!(h.motion.id, Some(MOTION_ARMED));
    // Unarmed (a guard; Rikimaru has no `MOTION_STAND_TURN_*`).
    let (mut h, mut shared) = human(0x7, "KERAI");
    let rot_y = h.rot.y;
    steer(&mut h, &mut shared, &[turn(0.2), turn(0.2)]);
    assert_eq!(h.motion.id, Some(MOTION_STAND_TURN_R));
    assert!((h.rot.y - (rot_y + 0.2)).abs() < 1e-5, "{}", h.rot.y);
}

/// `side` only moves sideways: stepping it does not turn, crouched it steps to that side.
#[test]
fn side_does_not_turn() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let rot_y = h.rot.y;
    let forward_left = Command {
        buttons: UP,
        ..SIDE_LEFT
    };
    steer(
        &mut h,
        &mut shared,
        &[UP.into(), forward_left, forward_left],
    );
    assert_eq!((h.motion.id, h.rot.y), (Some(MOTION_ARMED_WALK), rot_y));
    run(
        &mut h,
        &mut shared,
        &[Buttons::empty(), Buttons::CROUCH, Buttons::CROUCH],
    );
    let crouch_left = Command {
        buttons: Buttons::CROUCH,
        ..SIDE_LEFT
    };
    steer(&mut h, &mut shared, &[crouch_left, crouch_left]);
    assert_eq!((h.motion.id, h.rot.y), (Some(MOTION_CROUCH_L), rot_y));
}

/// In the stance `side` held strafes at half the run's speed and stops on release; a second press
/// soon after the first is the side jump (←←); with ↑ held it runs diagonally at the run's speed,
/// the model turned that way.
#[test]
fn side_strafes_and_twice_jumps() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    steer(&mut h, &mut shared, &[SIDE_LEFT, SIDE_LEFT]);
    assert_eq!(h.motion.id, Some(MOTION_ARMED_STRAFE_L));
    // Half the step of Japan's walk is 62.
    let strafe = if shared.tables.edition.japan() {
        62.0
    } else {
        61.0
    };
    assert!(
        (h.vel.xz().length() - strafe * walk_scale()).abs() < 1.0,
        "{}",
        h.vel
    );
    steer(&mut h, &mut shared, &[Command::default()]);
    assert_eq!((h.motion.id, h.vel.xz()), (Some(MOTION_ARMED), Vec2::ZERO));
    steer(&mut h, &mut shared, &[SIDE_LEFT]);
    assert_eq!(h.motion.id, Some(MOTION_ARMED_ROLL_L));
    let frames = h.motion.anim.as_ref().unwrap().frames as usize;
    run(&mut h, &mut shared, &vec![Buttons::empty(); frames + 8]);
    assert_eq!(h.motion.id, Some(MOTION_ARMED));
    let up_left = Command {
        buttons: UP,
        ..SIDE_LEFT
    };
    steer(&mut h, &mut shared, &[UP.into(), up_left]);
    let forward = offset(h.rot.y, 1.0, 0.0);
    let v = h.vel.xz();
    assert_eq!(h.motion.id, Some(MOTION_ARMED_WALK));
    assert!((v.length() - 123.0 * walk_scale()).abs() < 3.0, "{v}");
    assert!(
        (v.normalize().dot(forward) - FRAC_1_SQRT_2).abs() < 0.01,
        "{v}"
    );
    let up_left = vec![up_left; 4];
    steer(&mut h, &mut shared, &up_left);
    let drawn = h.root(1.0).transform_vector3(Vec3::Z).xz().normalize();
    let way = h.vel.xz().normalize();
    assert!((drawn.dot(way).abs() - 1.0).abs() < 0.01, "{drawn} {way}");
}

#[test]
fn up_up_rolls_then_stands_armed() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    run(&mut h, &mut shared, &[UP, Buttons::empty(), UP]);
    assert_eq!(h.motion.id, Some(MOTION_ARMED_ROLL_F));
    let frames = h.motion.anim.as_ref().unwrap().frames;
    run(
        &mut h,
        &mut shared,
        &vec![Buttons::empty(); frames as usize + 8],
    );
    assert_eq!((h.action, h.motion.id), (Action::Armed, Some(MOTION_ARMED)));
}

/// □ strikes out of a forward roll before its frame 9 (NTSC 11), at Japan before 5.
#[test]
fn a_late_roll_strikes_but_at_japan() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    run(&mut h, &mut shared, &[UP, Buttons::empty(), UP]);
    while h.motion.frame < 6 {
        run(&mut h, &mut shared, &[Buttons::empty()]);
    }
    run(&mut h, &mut shared, &[Buttons::ATTACK]);
    let rolling = h.motion.id == Some(MOTION_ARMED_ROLL_F);
    assert_eq!(rolling, shared.tables.edition.japan());
}

/// × in the stance: up and back down onto the same floor, then the stance; with ↑ — the same,
/// landing ahead. □ strikes; □ again within 3 frames of the strike's `frame` goes on with the
/// series, without it the strike ends in the stance.
#[test]
fn square_strikes_and_square_near_the_end_goes_on() {
    if crate::data::tests::no_data() {
        return;
    }
    const SQUARE: Buttons = Buttons::ATTACK;
    let (mut h, mut shared) = rikimaru();
    run(&mut h, &mut shared, &[SQUARE]);
    assert_eq!(
        (h.action, h.motion.id),
        (Action::Strike, Some(MOTION_STRIKE))
    );
    let until = |h: &mut Human, shared: &mut Shared, done: &dyn Fn(&Human, &Shared) -> bool| {
        for _ in 0..100 {
            if done(h, shared) {
                return;
            }
            run(h, shared, &[Buttons::empty()]);
        }
        panic!("not within 100 ticks: {:?}", h.motion.id);
    };
    until(&mut h, &mut shared, &|h, shared| {
        (h.motion.frame > 1) && (h.motion.frame == shared.tables.attack(h.attack).frame)
    });
    assert_eq!(
        shared.tables.attack(h.attack).motion,
        h.motion.anim.as_ref().unwrap().no
    );
    run(&mut h, &mut shared, &[SQUARE]);
    assert_eq!(h.motion.id, Some(MOTION_STRIKE_2));
    until(&mut h, &mut shared, &|h, _| h.action != Action::Strike);
    assert_eq!((h.action, h.motion.id), (Action::Armed, Some(MOTION_ARMED)));
    // The sword's box is gone, the body's stays.
    assert_eq!(shared.collisions.len(), 1);
}

/// □: the sword's trail is born at the strike's `fx_on` and drawn every tick up to `fx_off`, its
/// newest ends the edge of its row of `Shared::weapon_hits` on part 13 as posed now, at most 9 of
/// them.
#[test]
fn a_strike_draws_the_sword_s_trail_from_fx_on_to_fx_off() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    run(&mut h, &mut shared, &[Buttons::ATTACK]);
    let hit = h.hands[0].hit.expect("the sword strikes");
    let edge = shared.tables.weapon_hits[hit].ends.map(|p| p.as_vec3());
    let (mut drawn, mut a) = (0, None);
    while h.action == Action::Strike {
        shared.effects.clear_drawn();
        run(&mut h, &mut shared, &[Buttons::empty()]);
        let Some(trail) = shared.effects.trails.first() else {
            continue;
        };
        a.get_or_insert_with(|| shared.tables.attack(h.attack));
        drawn += 1;
        assert_eq!(trail.ends.len(), drawn.min(9));
        let part = h.world()[13];
        assert_eq!(trail.ends[0], edge.map(|p| part.transform_point3(p)));
    }
    let a = a.expect("a trail is drawn");
    assert_eq!(drawn as i16, a.fx_off - a.fx_on, "{a:?}");
    assert!(h.hands.iter().all(|hand| hand.trail.is_none()));
}

#[test]
fn a_jump_rises_and_lands() {
    if crate::data::tests::no_data() {
        return;
    }
    for (held, motion) in [(Buttons::empty(), MOTION_JUMP), (UP, MOTION_JUMP_F)] {
        let (mut h, mut shared) = rikimaru();
        let start = h.pos;
        run(
            &mut h,
            &mut shared,
            &[Buttons::empty(), held | Buttons::JUMP],
        );
        assert_eq!((h.action, h.motion.id), (Action::Jump, Some(motion)));
        let mut top = h.pos.y;
        let mut ticks = 0;
        while h.action == Action::Jump {
            run(&mut h, &mut shared, &[held]);
            top = top.min(h.pos.y);
            ticks += 1;
            assert!(ticks < 100, "still in the air at {}", h.pos);
        }
        assert_eq!(h.motion.id, Some(MOTION_LAND));
        assert!(start.y - top > 500.0, "{} high", start.y - top);
        assert_eq!(h.pos.y, start.y);
        let ahead = (h.pos - start).dot(Vec3::new(-h.rot.y.sin(), 0.0, -h.rot.y.cos()));
        assert_eq!(ahead > 500.0, held == UP, "{ahead} ahead");
        run(&mut h, &mut shared, &[Buttons::empty(); 30]);
        assert_eq!(h.motion.id, Some(MOTION_ARMED));
    }
}

/// A jump keeps the rise it had at USA and Japan, EU stops it.
#[test]
fn a_jump_keeps_its_rise_but_at_eu() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    run(&mut h, &mut shared, &[Buttons::empty()]);
    h.vel.y = -40.0;
    run(&mut h, &mut shared, &[Buttons::JUMP]);
    assert_eq!(h.motion.id, Some(MOTION_JUMP));
    assert_eq!(h.vel.y < -30.0, shared.tables.edition != Edition::Eu);
}

/// □ shouts by the strike's parity at EU, at random at USA and Japan: over a few `rand` states EU
/// shouts one way, the others both.
#[test]
fn a_strike_shouts_at_random_at_us() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut heard, mut edition) = (Vec::new(), Edition::Eu);
    for skip in 0..8 {
        let (mut h, mut shared) = rikimaru();
        edition = shared.tables.edition;
        // The first guard's: AKINDO's bank has no shouts of the player's.
        h.voice = 6 << 4;
        for _ in 0..skip {
            shared.rand.rand();
        }
        run(&mut h, &mut shared, &[Buttons::empty()]);
        shared.sound.commands.clear();
        run(&mut h, &mut shared, &[Buttons::ATTACK, Buttons::empty()]);
        let tone = |se: HumanSe| shared.sound.bank.tone(se as i16 | h.voice).cloned();
        let shouts = [tone(HumanSe::ShoutA), tone(HumanSe::ShoutB)];
        let shout = shared.sound.commands.iter().find_map(|c| match c {
            crate::sound::Command::KeyOn { samples, .. } => {
                shouts.iter().position(|s| s == samples)
            }
            _ => None,
        });
        heard.push(shout.expect("a shout"));
    }
    heard.dedup();
    assert_eq!(heard.len() > 1, edition != Edition::Eu, "{heard:?}");
}

/// A strike's box marks the hit for `damage`, a passable box changes nothing.
#[test]
fn a_strike_hits_and_a_passable_box_does_not_push() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let area = akindo();
    let body = h.body().as_ivec3();
    for (human, kind) in [(1, Kind::PASS), (2, Kind::STRIKE)] {
        let c = shared.collisions.regist(Owner::body(human));
        shared.collisions[c].size = IVec3::splat(100);
        shared.collisions[c].kind = kind;
    }
    shared.collisions.update(&[body, body, body]);
    let pos = h.pos;
    h.collide(&area, &mut shared);
    assert_eq!(
        (h.contact & (Contact::HIT | Contact::BUMP), h.hit_by),
        (Contact::HIT, Some(2))
    );
    assert_eq!((h.pos.x, h.pos.z), (pos.x, pos.z));
}

/// A blast's box behind throws the character forward, its back to the blast; it loses the grenade's
/// 30, the player in the costume 21.
#[test]
fn a_blast_behind_throws_forward() {
    if crate::data::tests::no_data() {
        return;
    }
    for (costume, hp) in [(false, 70), (true, 79)] {
        let h = blast_behind(costume);
        assert_eq!((h.motion.id, h.hp), (Some(MOTION_KNOCKBACK_B), hp));
        assert!(h.vel.z < -50.0, "thrown by {}", h.vel);
    }
}

fn blast_behind(costume: bool) -> Human {
    let (mut h, mut shared) = rikimaru();
    shared.costume = costume;
    let area = akindo();
    h.rot.y = 0.0;
    shared.items.slots[0] = Some(item::Item {
        kind: ItemKind::Fire,
        owner: None,
        pos: (h.pos + Vec3::Z * 500.0).as_ivec3(),
        collision: None,
        culled: false,
        turn: Mat3::IDENTITY,
        state: item::State::Potion(item::Use::Start),
    });
    let c = shared.collisions.regist(Owner::Item(0));
    shared.collisions[c].size = IVec3::splat(1500);
    shared.collisions[c].kind = Kind::STRIKE;
    let centres: Vec<_> = shared
        .collisions
        .iter()
        .map(|c| match c.owner {
            Owner::Item(slot) => shared.items.centre(slot, c.ofs),
            _ => h.centre(c).as_ivec3(),
        })
        .collect();
    shared.collisions.update(&centres);
    shared.human_num = 1;
    h.update(
        Command::default(),
        &area,
        &mut shared,
        &mut Others::default(),
    );
    h
}

/// A guard's sword hurts the player 6, in the costume 6 * 7 / 10.
#[test]
fn the_costume_takes_three_tenths_off_a_strike() {
    if crate::data::tests::no_data() {
        return;
    }
    let hurt = |costume| {
        let (mut humans, mut shared) = duel(0x10, "ROUNIN", Stage::Akindo, 300.0);
        humans[1].player = true;
        shared.costume = costume;
        let area = akindo();
        for _ in 0..60 {
            duel_tick(&mut humans, &area, &mut shared);
            if humans[1].hp != humans[1].max_hp {
                return humans[1].max_hp - humans[1].hp;
            }
        }
        panic!("not hurt");
    };
    assert_eq!((hurt(false), hurt(true)), (6, 4));
}

/// A guard's sword at the player with `ItemKind::Goshinfuda` on hurts a third, at Japan a half; with
/// `ItemKind::Kawarimi` a killing one gives back the whole life, at Japan half.
#[test]
fn goshinfuda_and_kawarimi_save_less_at_japan() {
    if crate::data::tests::no_data() {
        return;
    }
    let hp_after = |prepare: &dyn Fn(&mut Human)| {
        let (mut humans, mut shared) = duel(0x10, "ROUNIN", Stage::Akindo, 300.0);
        humans[1].player = true;
        prepare(&mut humans[1]);
        let (before, area) = (humans[1].hp, akindo());
        for _ in 0..60 {
            duel_tick(&mut humans, &area, &mut shared);
            if humans[1].hp != before {
                return (before - humans[1].hp, shared.tables.edition.japan());
            }
        }
        panic!("not hurt");
    };
    let (plain, jp) = hp_after(&|_| {});
    let (shielded, _) = hp_after(&|h| h.item_active = Some(ItemKind::Goshinfuda));
    assert_eq!(shielded, plain / if jp { 2 } else { 3 });
    let (lost, _) = hp_after(&|h| {
        h.hp = 1;
        h.items[ItemKind::Kawarimi] = 1;
    });
    let max_hp = human(HUMAN_T_RIKIMARU, "RIKIMARU").0.max_hp;
    assert_eq!(1 - lost, if jp { max_hp / 2 } else { max_hp });
}

/// Lying without life: dead at once, at Japan after 30 ticks.
#[test]
fn the_lying_dies_at_once_but_at_japan() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    run(&mut h, &mut shared, &[Buttons::empty()]);
    (h.hp, h.action) = (0, Action::Hit);
    assert!(h.set_motion(MOTION_DOWN, false, &shared.default));
    let mut ticks = 0;
    while h.action != Action::Death {
        run(&mut h, &mut shared, &[Buttons::empty()]);
        ticks += 1;
        assert!(ticks < 100, "{:?}", h.motion.id);
    }
    assert_eq!(ticks > 30, shared.tables.edition.japan(), "{ticks}");
}

/// Echigoya's gun fires on frame 0x10 of its strike: the shot flashes, a tick later strikes the one
/// 4000 ahead and is gone the tick after; it hurts by 20. Nearer, Japan's narrow aim misses: the
/// muzzle is 300 aside.
#[test]
fn a_gun_shot_hurts_the_one_ahead() {
    if crate::data::tests::no_data() {
        return;
    }
    const HUMAN_T_ECHIGOYA: i16 = 0x80;
    let (mut humans, mut shared) = duel(HUMAN_T_ECHIGOYA, "ECHIGOYA", Stage::Akindo, 4000.0);
    let area = akindo();
    let mut shot = Vec::new();
    for _ in 0..40 {
        let frame = humans[0].motion.frame;
        duel_tick(&mut humans, &area, &mut shared);
        if let Some(item) = shared.items.slots.iter().flatten().next() {
            let item::State::Strike(mode, _) = item.state else {
                panic!("{item:?}");
            };
            shot.push((frame, mode, item.pos, humans[1].part_at(0).as_ivec3()));
        }
    }
    let modes: Vec<_> = shot
        .iter()
        .map(|&(frame, mode, ..)| (frame, mode))
        .collect();
    let [hit, end] = video().pick([0x10, 0x11], [20, 21]);
    assert_eq!(modes, [(hit, item::Strike::Hit), (end, item::Strike::End)]);
    let (.., at, hit) = shot[1];
    assert!((at - hit).abs().max_element() < 200, "{at} off {hit}");
    assert_eq!(
        (humans[1].hp, humans[1].motion.id),
        (80, Some(MOTION_HIT_F1))
    );
}

/// `Human::walk`'s scale of a step.
fn walk_scale() -> f32 {
    video().pick(1.2, 1.0)
}

/// A boss of type `kind` (model `<name>.MAD`, sets of `stage`) starting its first strike at
/// Rikimaru `dist` ahead.
fn duel(kind: i16, name: &str, stage: Stage, dist: f32) -> (Vec<Human>, Shared) {
    let (mut boss, mut shared) = human_in(kind, name, stage);
    let mut target = human(HUMAN_T_RIKIMARU, "RIKIMARU").0;
    target.id = 1;
    let ahead = offset(boss.rot.y, dist, 0.0);
    target.pos += Vec3::new(ahead.x, 0.0, ahead.y);
    target.regist_body(&mut shared.collisions);
    boss.look_at = Some(Look::Human(1));
    assert!(boss.set_motion(MOTION_STRIKE, false, &shared.default));
    (vec![boss, target], shared)
}

/// One tick of `duel`: the boxes collide, both act, then the items.
fn duel_tick(humans: &mut Vec<Human>, area: &Area, shared: &mut Shared) {
    shared.frame += 1;
    let items = &shared.items;
    let centres: Vec<_> = shared
        .collisions
        .iter()
        .map(|c| match c.owner {
            Owner::Item(slot) => items.centre(slot, c.ofs),
            _ => humans[c.owner.human().expect("no mechanisms")]
                .centre(c)
                .as_ivec3(),
        })
        .collect();
    shared.collisions.update(&centres);
    shared.human_num = 2;
    for i in 0..2 {
        let (h, mut others) = Others::split(humans, i);
        h.update(Command::default(), area, shared, &mut others);
    }
    item::update(humans, area, shared);
}

/// Manji breathes fire on frames 30–54 of its strike (NTSC 36–64), a puff on every other tick; a
/// puff lives 18 ticks (NTSC 22) and hurts Rikimaru 1000 ahead by 25.
#[test]
fn manji_breathes_fire_every_other_tick() {
    if crate::data::tests::no_data() {
        return;
    }
    const HUMAN_T_MANJI: i16 = 0x30;
    let (mut humans, mut shared) = duel(HUMAN_T_MANJI, "MANJI", Stage::Temple, 1000.0);
    let area = akindo();
    let mut made = Vec::new();
    let mut lives = Vec::new();
    let mut hurt = Vec::new();
    for tick in 0..video().pick(80, 96) {
        let frame = humans[0].motion.frame;
        let before: Vec<_> = shared.items.slots.iter().map(Option::is_some).collect();
        let hp = humans[1].hp;
        duel_tick(&mut humans, &area, &mut shared);
        for (slot, item) in shared.items.slots.iter().enumerate() {
            let Some(item) = item else { continue };
            assert!(matches!(item.state, item::State::Blast(..)), "{item:?}");
            if !before[slot] {
                made.push(frame);
                lives.push((slot, tick));
            }
        }
        lives.retain(|&(slot, born)| {
            let gone = shared.items.slots[slot].is_none();
            if gone {
                assert_eq!(tick - born, video().pick(18, 22), "slot {slot}");
            }
            !gone
        });
        if humans[1].hp != hp {
            hurt.push(hp - humans[1].hp);
        }
    }
    let (first, last) = video().pick((30, 54), (36, 64));
    assert_eq!(made, (first..=last).step_by(2).collect::<Vec<_>>());
    assert!(lives.is_empty(), "{lives:?}");
    assert_eq!(hurt.first(), Some(&25), "{hurt:?}");
}

/// Meiou's lightning on frame 10 of its strike strikes Rikimaru 3000 ahead at his part 0 for 13
/// ticks, aiming anew every third; it throws him back and hurts by 30.
#[test]
fn meiou_s_lightning_strikes_the_one_ahead() {
    if crate::data::tests::no_data() {
        return;
    }
    const HUMAN_T_MEIOU: i16 = 0x88;
    let (mut humans, mut shared) = duel(HUMAN_T_MEIOU, "MEIOU", Stage::Yamijou, 3000.0);
    let area = akindo();
    let mut bolt = Vec::new();
    let mut thrown = None;
    for _ in 0..40 {
        let frame = humans[0].motion.frame;
        let hp = humans[1].hp;
        duel_tick(&mut humans, &area, &mut shared);
        if humans[1].hp != hp {
            thrown.get_or_insert(humans[1].motion.id);
        }
        if let Some(item) = shared.items.slots.iter().flatten().next() {
            let item::State::Lightning(mode, ..) = item.state else {
                panic!("{item:?}");
            };
            bolt.push((frame, mode, item.pos, humans[1].part_at(0).as_ivec3()));
        }
    }
    // Its tick of `Bolt::Start` and 12 more.
    assert_eq!(bolt.len(), video().pick(12, 15), "{bolt:?}");
    assert_eq!(
        (bolt[0].0, bolt[0].1),
        (video().pick(10, 13), item::Bolt::Aim)
    );
    assert_eq!(bolt[1].1, item::Bolt::Hold);
    let (.., hit, part) = bolt[1];
    assert!((hit - part).abs().max_element() < 300, "{hit} off {part}");
    assert_eq!(humans[1].hp, 70);
    assert!(
        matches!(thrown, Some(Some(MOTION_KNOCKBACK_F | MOTION_KNOCKBACK_B))),
        "{thrown:?}"
    );
}

/// Hanbe's first strike draws the long sword on frame 5 and sheathes it on 0x23 (Japan: 7 and 42).
#[test]
fn hanbe_draws_the_long_sword_and_sheathes_it() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = human(HUMAN_T_HANBE, "HANBE");
    let area = akindo();
    let held = |h: &Human| {
        [&h.drawn[0], &h.drawn[1], &h.stowed[0], &h.stowed[1]]
            .map(|w| w.as_ref().map(|w| Arc::as_ptr(&w.mesh)))
    };
    let sheathed = held(&h);
    assert!(h.set_motion(MOTION_STRIKE, false, &shared.default));
    let mut drawn = None;
    let (draw, sheathe) = if shared.tables.edition.japan() {
        (7, 42)
    } else {
        video().pick((5, 0x23), (6, 42))
    };
    for _ in 0..100 {
        let frame = h.motion.frame;
        tick(&mut h, Command::default(), &area, &mut shared);
        if frame == draw {
            drawn = Some(held(&h));
        } else if frame == sheathe {
            break;
        }
    }
    let [hand, side, put, away] = sheathed;
    assert_eq!(drawn, Some([put, side, None, hand]));
    assert_eq!(held(&h), [hand, side, put, away]);
}

/// A box above the body, in front or behind as the character faces (a half turn, so not the facing
/// 0 of the original's bug), staggers it forward or back; at Japan it stands.
#[test]
fn a_box_from_above_staggers_by_the_side() {
    if crate::data::tests::no_data() {
        return;
    }
    for (ahead, motion) in [(1.0, MOTION_HIT_F1), (-1.0, MOTION_HIT_B1)] {
        let (mut h, mut shared) = human(0x7, "KERAI");
        let motion = if shared.tables.edition.japan() {
            MOTION_STAND
        } else {
            motion
        };
        (h.pos.y, h.rot.y) = (0.0, PI);
        let body = h.body();
        let side = offset(h.rot.y, ahead * 50.0, 0.0);
        let other = shared.collisions.regist(body_of(1));
        shared.collisions[other].size = IVec3::splat(100);
        let above = body + Vec3::new(side.x, -150.0, side.y);
        shared
            .collisions
            .update(&[body.as_ivec3(), above.as_ivec3()]);
        let own = h.body_box(&shared.collisions);
        h.bump(own, &mut shared);
        assert_eq!(h.motion.id, Some(motion), "{ahead} ahead");
    }
}

/// Without a weapon (a guard; Rikimaru has no `MOTION_WALK`): forward walks, release stands.
#[test]
fn unarmed_forward_walks() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = human(0x7, "KERAI");
    assert_eq!((h.action, h.motion.id), (Action::Stand, Some(MOTION_STAND)));
    run(&mut h, &mut shared, &[UP]);
    assert_eq!((h.action, h.motion.id), (Action::Walk, Some(MOTION_WALK)));
    assert_ne!(h.vel, Vec3::ZERO);
    run(&mut h, &mut shared, &[Buttons::empty()]);
    assert_eq!(
        (h.action, h.motion.id, h.vel),
        (Action::Stand, Some(MOTION_STAND), Vec3::ZERO)
    );
}

/// Behind the camera a guard's frames run on and its pose stays; the player is always seen.
#[test]
fn off_the_screen_the_pose_stays() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = human(0x7, "KERAI");
    run(&mut h, &mut shared, &[UP; 3]);
    assert!(h.seen);
    shared.view = crate::view(EYE, 2.0 * EYE - TARGET);
    let (pose, frame) = (h.motion.pose.clone(), h.motion.frame);
    run(&mut h, &mut shared, &[UP; 3]);
    assert!(!h.seen);
    assert_ne!(h.motion.frame, frame);
    assert_eq!(h.motion.pose, pose);
    h.player = true;
    run(&mut h, &mut shared, &[UP]);
    assert!(h.seen);
    assert_ne!(h.motion.pose, pose);
}

/// Turning left past 0 (`collide` wraps it to near a full turn), the model is drawn between the
/// ticks turned a little, not spun the long way round.
#[test]
fn parts_turn_the_short_way_across_the_wrap() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    run(&mut h, &mut shared, &[Buttons::empty()]);
    h.last.rot = Vec3::new(0.0, 0.02, 0.0);
    h.rot = Vec3::new(0.0, TAU - 0.02, 0.0);
    let half = h.parts(0.5);
    h.last.rot = Vec3::ZERO;
    h.rot = Vec3::ZERO;
    assert!(half[0].abs_diff_eq(h.parts(0.5)[0], 1.0), "{}", half[0]);
}

/// The centre's screen bounds: ±240 × ±180 up to 2:1, the window's edge wider; depth 16..20016.
#[test]
fn on_screen_bounds_widen_past_two_to_one() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = human(0x7, "KERAI");
    shared.view = Mat4::IDENTITY;
    let mut seen_at = |x: f32, z: f32, aspect: f32| {
        h.last.pos = Vec3::new(x, f32::from(h.height / 2), z);
        shared.widen = crate::widen(aspect);
        h.on_screen(&shared)
    };
    // The centre at x = 260 on the screen.
    assert!(!seen_at(2600.0, 3000.0, 4.0 / 3.0));
    assert!(!seen_at(2600.0, 3000.0, 2.0));
    assert!(seen_at(2600.0, 3000.0, 21.0 / 9.0));
    assert!(seen_at(2300.0, 3000.0, 4.0 / 3.0));
    assert!(!seen_at(0.0, 15.0, 4.0 / 3.0));
    assert!(seen_at(0.0, 20015.0, 4.0 / 3.0));
    assert!(!seen_at(0.0, 20016.0, 4.0 / 3.0));
}

/// `cull` of 8 guards 15000 from the player and a frozen one 10000 from it: elsewhere 6 act and the
/// rest freeze, the near one too; in the training all act, the near one thawing but at USA.
#[test]
fn in_the_training_all_in_range_act() {
    if crate::data::tests::no_data() {
        return;
    }
    let (player, mut shared) = rikimaru();
    if shared.tables.edition.japan() {
        return;
    }
    let area = akindo();
    let guard = human(0x10, "ROUNIN").0;
    let mut humans = vec![player];
    for id in 1..=9 {
        let mut h = guard.clone();
        let (far, a) = if id < 9 {
            (15000.0, id as f32)
        } else {
            (10000.0, 0.0)
        };
        h.id = id;
        h.pos = humans[0].pos + Vec3::new(far * a.cos(), 0.0, far * a.sin());
        h.mind.home = h.pos.xz();
        humans.push(h);
    }
    humans[9].flags.insert(HumanFlags::FROZEN);
    let us = shared.tables.edition == Edition::Us;
    let mut frozen = |stage| {
        let mut humans = humans.clone();
        shared.stage = stage;
        shared.collisions = Collisions::default();
        for h in &humans {
            shared.collisions.regist(h.body_owner());
            h.set_body_active(!h.frozen(), &mut shared.collisions);
        }
        cull(&mut humans, &area, &mut shared);
        humans.iter().filter(|h| h.frozen()).count()
    };
    assert_eq!(frozen(Stage::Akindo), 3);
    assert_eq!(frozen(Stage::Tanren), usize::from(us));
}

/// `nearest` measures by `square_root0`: USA's dog of mission 1 at tick 420, 3003.9 from the player, is
/// 2992 by it — within `HUMAN_TARGET_RANGE`, and the player's strike turns to it.
#[test]
fn the_nearest_is_by_the_coarse_root() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut player, _) = rikimaru();
    let mut guard = human(0x10, "ROUNIN").0;
    player.pos = Vec3::new(-2277.0, 0.0, -35218.0);
    guard.pos = Vec3::new(-2508.0, 0.0, -38213.0);
    guard.id = 1;
    let mut humans = vec![player, guard];
    let (player, others) = Others::split(&mut humans, 0);
    let nearest = player.nearest(&others, HUMAN_TARGET_RANGE).map(|e| e.id);
    assert_eq!(nearest, Some(1));
}

/// A dead one near the player, frozen, wakes at the cull but at USA, where only one far enough
/// does.
#[test]
fn the_dead_wake_but_at_us() {
    if crate::data::tests::no_data() {
        return;
    }
    let mut game = akindo_game(2);
    let ninken = ninken(game.shared.tables.edition);
    let i = (game.humans.iter())
        .position(|h| !h.player && (h.kind & HUMAN_G_MASK != HUMAN_G_BOSS) && (h.kind != ninken))
        .expect("an enemy");
    let eye = game.humans.iter().find(|h| h.player).unwrap().pos;
    let h = &mut game.humans[i];
    h.pos = eye + Vec3::X * 5000.0;
    h.hp = -1;
    assert!(h.frozen());
    game.shared.frame = 0;
    cull(&mut game.humans, &game.stage.area, &mut game.shared);
    let frozen = game.shared.tables.edition == Edition::Us;
    assert_eq!(game.humans[i].frozen(), frozen);
}

/// AKINDO in `layout`.
fn akindo_game(layout: usize) -> crate::Game {
    crate::Game::new(
        &crate::data::tests::data(),
        &crate::save::tests::save(Stage::Akindo, layout),
        0,
    )
    .unwrap()
}

fn body_of(human: usize) -> Owner {
    Owner::body(human)
}

/// A guard dies with its head cut off: the head flies up and forward, bounces on the floor and lies
/// there; the body ends the animation on its last frame, its box gone.
#[test]
fn a_cut_head_falls_to_the_floor_and_stays() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = human(0x10, "ROUNIN");
    // Japan's `act_death` cuts nothing off.
    if shared.tables.edition.japan() {
        return;
    }
    let area = akindo();
    run(&mut h, &mut shared, &[Buttons::empty()]);
    h.hp = 0;
    h.set_motion(MOTION_DEATH, true, &shared.default);
    h.cut_off(2, &mut shared);
    let start = h.motion.pose.cut.unwrap().pos;
    let mut top = start.y;
    for _ in 0..100 {
        run(&mut h, &mut shared, &[Buttons::empty()]);
        top = top.min(h.motion.pose.cut.unwrap().pos.y);
    }
    let head = h.motion.pose.cut.unwrap();
    // The last bounce, under 24, still moves it: as in the original, it lies a little above the
    // floor.
    let p = head.pos.as_ivec3();
    let above = area.floor(&mut Probe::default(), p.x, p.y, p.z, 0).unwrap() - p.y;
    assert!(
        (h.falling.is_none()) && (0..24).contains(&above),
        "{above} above the floor"
    );
    assert!(top < start.y - 100.0, "flew up to {top} from {start}");
    assert!(offset(h.rot.y, 1.0, 0.0).dot((head.pos - start).xz()) > 100.0);
    assert_eq!((h.motion.loops, h.motion.mask & (1 << 2)), (-1, 0));
    assert!(shared.collisions.find(h.body_owner()).is_none());
    let parts = h.parts(1.0);
    assert!(parts[2].w_axis.truncate().abs_diff_eq(head.pos, 1e-3));
    run(&mut h, &mut shared, &[Buttons::empty(); 10]);
    assert_eq!(h.motion.pose.cut, Some(head));
}

/// A strike in the air high over the floor: from its second frame the camera stays where it is and
/// looks at the player (`camera::Mode::Track`), until the strike ends in a fall — then it follows again.
/// Japan's keeps following.
#[test]
fn a_strike_high_in_the_air_is_tracked() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let area = akindo();
    // The river's bank, open sky above.
    h.pos = Vec3::new(37000.0, -5000.0, -30000.0);
    h.set_motion(MOTION_STRIKE_AIR, false, &shared.default);
    h.motion.frame = 1;
    run(&mut h, &mut shared, &[Buttons::empty()]);
    if shared.tables.edition.japan() {
        assert_eq!(shared.camera.mode, camera::Mode::Follow);
        h.motion.loops = -30;
        run(&mut h, &mut shared, &[Buttons::empty()]);
        assert_eq!(h.playing(), Some(MOTION_FALL));
        return;
    }
    assert_eq!(shared.camera.mode, camera::Mode::Track);
    let eye = shared.camera.eye;
    let camera = &mut shared.camera;
    camera.update(
        &h,
        Buttons::empty(),
        Vec2::ZERO,
        &area,
        &mut shared.probe,
        &shared.tables.edge_dirs,
    );
    assert_eq!((shared.camera.eye, shared.camera.target), (eye, h.pos));
    // 30 ticks without landing: falling.
    h.motion.loops = -30;
    run(&mut h, &mut shared, &[Buttons::empty()]);
    assert_eq!(
        (h.playing(), shared.camera.mode),
        (Some(MOTION_FALL), camera::Mode::Follow)
    );
}

/// An enemy that cannot swim drowns in deep water: no life left, sunk to the waist, and after the
/// animation without its body's box and, but at USA (only one still sinking then) and Japan, out of
/// sight.
#[test]
fn a_guard_in_deep_water_drowns() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = human(0x10, "ROUNIN");
    assert!(!h.motions.has(MOTION_SWIM_IDLE));
    // AKINDO's river.
    h.pos = Vec3::new(39500.0, 500.0, -30000.0);
    // Japan's keeps its life.
    let hp = if shared.tables.edition.japan() {
        h.hp
    } else {
        0
    };
    run(&mut h, &mut shared, &[Buttons::empty()]);
    assert_eq!(
        (h.playing(), h.hp, h.parts_hidden, h.shown(0), h.shown(1)),
        (Some(MOTION_DROWN), hp, true, false, true)
    );
    run(&mut h, &mut shared, &[Buttons::empty(); 200]);
    let hidden = !matches!(
        shared.tables.edition,
        Edition::Us | Edition::Jp | Edition::Jp1
    );
    assert_eq!((h.drowned, h.shown(1)), (hidden, !hidden));
    assert!(!hidden || !h.seen);
    // Japan's `act_death` leaves `HumanFlags::NOTICED` as it is.
    let japan = shared.tables.edition.japan();
    assert_eq!(h.flags.contains(HumanFlags::NOTICED), !japan);
    assert!(shared.collisions.find(h.body_owner()).is_none());
}

/// `floor_fx`'s shadow: under part 0 (Japan's — as moved) on the floor,
/// `(depth · 4 − dy / 2) / 4096` of the model (Japan's — `depth · 4096 / 800`), smaller in a jump;
/// `blood_pool`'s pool: grown by 0x88 a tick, `goal.x · depth / 1024 − dy / 2`, at the root's
/// height.
#[test]
fn the_shadow_and_the_pool_lie_under_part_0() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let jp = shared.tables.edition.japan();
    let depth = -h.motion.height as i32;
    let shadow = if jp { (depth << 12) / 800 } else { depth * 4 };
    let under = |h: &Human, shared: &Shared, kind, y: i32, scale: i32| {
        let part0 = if jp && (kind == UnderKind::Shadow) {
            h.world()
        } else {
            h.drawn()
        }[0]
        .w_axis;
        let at = Vec3::new(part0.x, y as f32, part0.z);
        assert_eq!(h.area.down, 0, "level at the start");
        let world =
            Mat4::from_translation(at) * Mat4::from_scale(Vec3::splat(scale as f32 / 4096.0));
        assert_eq!(
            shared.effects.under,
            [Under {
                human: 0,
                kind,
                world
            }]
        );
    };
    run(&mut h, &mut shared, &[Buttons::empty()]);
    let floor = h.area.floor.unwrap();
    shared.effects.clear_drawn();
    h.floor_fx(&mut shared);
    under(&h, &shared, UnderKind::Shadow, floor, shadow);
    run(
        &mut h,
        &mut shared,
        &[
            Buttons::empty(),
            Buttons::JUMP,
            Buttons::empty(),
            Buttons::empty(),
            Buttons::empty(),
        ],
    );
    assert!(h.area.dy > 0, "in the air: {}", h.area.dy);
    shared.effects.clear_drawn();
    h.floor_fx(&mut shared);
    under(
        &h,
        &shared,
        UnderKind::Shadow,
        floor,
        shadow - (h.area.dy >> 1),
    );
    // Japan's dead have no pool.
    if jp {
        return;
    }
    run(&mut h, &mut shared, &[Buttons::empty(); 40]);
    (h.motion.loops, h.mind.pool) = (-1, 0.0);
    shared.effects.clear_drawn();
    h.blood_pool(&mut shared);
    let y = h.last.pos.y as i32;
    under(&h, &shared, UnderKind::BloodPool, y, 0x88 * depth / 1024);
}

/// A head cut off over no floor falls on, also after the body has ended its animation and lost its
/// box.
#[test]
fn a_cut_head_without_a_floor_falls_on() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = human(0x10, "ROUNIN");
    // Japan's `act_death` cuts nothing off.
    if shared.tables.edition.japan() {
        return;
    }
    let area = akindo();
    run(&mut h, &mut shared, &[Buttons::empty()]);
    h.hp = 0;
    h.set_motion(MOTION_DEATH, true, &shared.default);
    h.cut_off(2, &mut shared);
    let cut = h.motion.pose.cut.as_mut().unwrap();
    cut.pos.x += 1_000_000.0;
    let start = cut.pos;
    let p = start.as_ivec3();
    assert_eq!(
        area.floor(&mut Probe::default(), p.x, p.y, p.z, area::HIGH),
        None
    );
    run(&mut h, &mut shared, &[Buttons::empty(); 100]);
    let head = h.motion.pose.cut.unwrap();
    assert!(
        head.pos.y > start.y + 1000.0,
        "at {} from {}",
        head.pos.y,
        start.y
    );
    assert!(h.falling.is_some());
    assert_eq!(h.motion.loops, -1);
    assert!(shared.collisions.find(h.body_owner()).is_none());
}

/// Two strikes meet: both strikers step back, the box that met the other goes inactive and its
/// strike recoils.
#[test]
fn swords_clash_and_recoil() {
    if crate::data::tests::no_data() {
        return;
    }
    const SQUARE: Buttons = Buttons::ATTACK;
    let (mut h, mut shared) = rikimaru();
    run(&mut h, &mut shared, &[SQUARE]);
    let sword = h.weapon_box(13);
    for _ in 0..10 {
        if shared.collisions.find(sword).is_some() {
            break;
        }
        run(&mut h, &mut shared, &[Buttons::empty()]);
    }
    let mine = shared
        .collisions
        .find(sword)
        .expect("the sword's box from hit_on");
    // Another's sword where Rikimaru's is, its body far away.
    let mut other = human(HUMAN_T_RIKIMARU, "RIKIMARU").0;
    other.id = 1;
    other.pos += Vec3::new(5000.0, 0.0, 0.0);
    other
        .motion
        .play(MOTION_STRIKE, &other.motions, &shared.default);
    let damage = shared
        .tables
        .attack(other.attack_index(other.playing(), &shared))
        .damage;
    let body = shared.collisions.regist(body_of(1));
    shared.collisions[body].size = IVec3::splat(100);
    let theirs = shared.collisions.regist(other.weapon_box(13));
    (
        shared.collisions[theirs].kind,
        shared.collisions[theirs].size,
    ) = (Kind::STRIKE, IVec3::splat(100));
    let at = h.centre(&shared.collisions[mine]).as_ivec3();
    let centres: Vec<_> = shared
        .collisions
        .iter()
        .map(|c| match c.owner {
            Owner::Human {
                human: 1,
                part: None,
            } => other.body().as_ivec3(),
            Owner::Human { human: 1, .. } => at,
            _ => h.centre(c).as_ivec3(),
        })
        .collect();
    shared.collisions.update(&centres);
    let seed = shared.rand.seed;
    let mut others = [other];
    h.update(
        Command::default(),
        &akindo(),
        &mut shared,
        &mut Others {
            before: &mut [],
            after: &mut others,
        },
    );
    let back = |h: &Human| Vec3::new(h.rot.y.sin(), 0.0, h.rot.y.cos()) * 30.0 * walk_scale();
    assert!(h.vel.abs_diff_eq(back(&h), 1e-3), "{}", h.vel);
    assert!(others[0].vel.abs_diff_eq(back(&others[0]), 1e-3));
    assert!(!shared.collisions[mine].active);
    assert_ne!(
        damage, shared.tables.attacks[theirs].damage,
        "the row of the other's box index must differ from its strike",
    );
    assert_eq!(h.motion.loops, damage / -3 - 1);
    assert!(h.motion.loops < 0);
    let mut sparks = Rand { seed };
    for _ in 0..40 {
        sparks.rand();
    }
    assert_eq!(shared.rand.seed, sparks.seed);
}
