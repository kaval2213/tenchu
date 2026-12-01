use super::*;
use crate::human::tests::{akindo, rikimaru};

/// Hit in disguise, the wearer is itself again: its own model and height, no `item_active`, the
/// item gone.
#[test]
fn a_hit_takes_the_disguise_off() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let own = h.motion.height;
    h.wear(&crate::human::tests::human(0x10, "CHONIN").0.model);
    assert_ne!(h.motion.height, own);
    h.item_active = Some(ItemKind::Hensin);
    h.action = Action::Hit;
    shared.items.slots[4] = Some(Item::new(
        ItemKind::Hensin,
        Some(0),
        IVec3::ZERO,
        State::Disguise(Disguise::Worn, 100),
    ));
    let mut humans = vec![h];
    update(&mut humans, &akindo(), &mut shared);
    let h = &humans[0];
    assert!(std::sync::Arc::ptr_eq(&h.model, &shapes(&shared).owner));
    assert_eq!((h.motion.height, h.item_active), (own, None));
    assert!(shared.items.slots[4].is_none());
}

/// With every slot taken, `alloc` frees the last one looked at; an `ItemKind::Goshinfuda` freed so ends
/// its owner's `item_active`.
#[test]
fn a_taken_effect_slot_ends_its_owner_s_effect() {
    let mut items = Items::default();
    let mut collisions = Collisions::default();
    for slot in &mut items.slots {
        *slot = Some(Item::new(
            ItemKind::Manebue,
            Some(0),
            IVec3::ZERO,
            State::Calm(Some(5)),
        ));
    }
    items.slots[MAX - 1] = Some(Item::new(
        ItemKind::Goshinfuda,
        Some(7),
        IVec3::ZERO,
        State::Effect(Use::Active, 100),
    ));
    assert_eq!(items.alloc(&mut collisions), MAX - 1);
    assert_eq!(items.lost.and_then(|(_, it)| it.owner), Some(7));
}

/// The aimed shuriken's slot taken by `alloc` is just gone: the player stays in `MOTION_AIM`,
/// aiming, and nothing flies.
#[test]
fn a_taken_aim_slot_leaves_the_player_aiming() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let area = akindo();
    h.set_motion(MOTION_AIM, true, &shared.default);
    h.input.cur = Buttons::ITEM;
    h.items[ItemKind::Shuriken] = 1;
    let from = h.pos.as_ivec3();
    fire(&mut h, ItemKind::Shuriken, from, &mut shared);
    let aim = shared.items.next;
    assert!(matches!(
        shared.items.slots[aim].as_ref().unwrap().state,
        State::Aim(_)
    ));
    for slot in &mut shared.items.slots {
        slot.get_or_insert_with(|| {
            Item::new(
                ItemKind::Manebue,
                Some(0),
                IVec3::ZERO,
                State::Calm(Some(5)),
            )
        });
    }
    shared.items.next = (aim + 1) % MAX;
    assert_eq!(shared.items.alloc(&mut shared.collisions), aim);
    assert_eq!(shared.items.lost, None);
    let mut humans = vec![h];
    update(&mut humans, &area, &mut shared);
    assert_eq!(humans[0].motion.id, Some(MOTION_AIM));
    assert!(humans[0].aiming);
    assert!(
        !shared
            .items
            .slots
            .iter()
            .flatten()
            .any(|i| matches!(i.state, State::Knife(..)))
    );
}

/// R2/L2 with △ up move the cursor round past the counts of 0; with one item, or △ held, it stays.
#[test]
fn the_cursor_skips_what_is_not_there() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    h.items = [0; KINDS];
    let mut press = |h: &mut Human, buttons: Buttons| {
        h.input.update(Buttons::empty());
        h.input.update(buttons);
        select(h, &mut shared);
        let edition = shared.tables.edition;
        (
            ItemKind::by_no(edition, shared.item_cursor),
            shared.player_item,
        )
    };
    h.items[ItemKind::Kusuri] = 1;
    assert_eq!(
        press(&mut h, Buttons::empty()),
        (Some(ItemKind::Kaginawa), None)
    );
    assert_eq!(
        press(&mut h, Buttons::ITEM_NEXT),
        (Some(ItemKind::Kusuri), Some(ItemKind::Kusuri))
    );
    assert_eq!(
        press(&mut h, Buttons::ITEM_NEXT),
        (Some(ItemKind::Kusuri), Some(ItemKind::Kusuri))
    );
    h.items[ItemKind::Kaginawa] = INFINITE;
    h.items[ItemKind::Smoke] = 2;
    assert_eq!(
        press(&mut h, Buttons::ITEM_NEXT),
        (Some(ItemKind::Smoke), Some(ItemKind::Smoke))
    );
    assert_eq!(
        press(&mut h, Buttons::ITEM_NEXT),
        (Some(ItemKind::Kaginawa), Some(ItemKind::Kaginawa))
    );
    assert_eq!(
        press(&mut h, Buttons::ITEM_PREV),
        (Some(ItemKind::Smoke), Some(ItemKind::Smoke))
    );
    assert_eq!(
        press(&mut h, Buttons::ITEM_PREV | Buttons::ITEM),
        (Some(ItemKind::Smoke), Some(ItemKind::Smoke))
    );
    h.items[ItemKind::Smoke] = 0;
    assert_eq!(
        press(&mut h, Buttons::empty()),
        (Some(ItemKind::Smoke), None)
    );
}

/// An enemy with a shuriken plays `MOTION_AIM` through, then at frame 1 of `MOTION_AIM_SHOT` the
/// knife flies at the player ahead.
#[test]
fn an_enemy_throws_its_shuriken_at_the_one_ahead() {
    if crate::data::tests::no_data() {
        return;
    }
    let area = akindo();
    let (mut guard, mut shared) = crate::human::tests::human(0x10, "ROUNIN");
    let (mut player, _) = rikimaru();
    (player.id, guard.id) = (0, 1);
    player.pos = guard.pos + rot_yxz(guard.rot) * Vec3::new(0.0, 0.0, -2000.0);
    guard.items[ItemKind::Shuriken] = 2;
    guard.set_motion(MOTION_AIM, true, &shared.default);
    let mut humans = [player, guard];
    let mut knife = None;
    for _ in 0..100 {
        let (guard, mut others) = Others::split(&mut humans, 1);
        let motion = guard.motion.id;
        guard.update(
            crate::human::Command::default(),
            &area,
            &mut shared,
            &mut others,
        );
        knife = shared
            .items
            .slots
            .iter()
            .flatten()
            .find_map(|i| match i.state {
                State::Knife(Throw::Fly { to, .. }, ..) => Some(to),
                _ => None,
            });
        if knife.is_some() {
            assert_eq!(motion, Some(crate::human::MOTION_AIM_SHOT));
            break;
        }
    }
    let to = knife.expect("a knife");
    assert_eq!(to, humans[0].part_at(0).as_ivec3());
    assert_eq!(humans[1].items[ItemKind::Shuriken], 1);
}

/// △ let go before the view aims: the knife flies from the shuriken's place the way the player
/// faces, and the view does not stay there.
#[test]
fn a_quick_throw_goes_the_way_it_faces() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let area = akindo();
    h.set_motion(MOTION_AIM, true, &shared.default);
    h.items[ItemKind::Shuriken] = 1;
    let from = h.pos.as_ivec3() - IVec3::Y * 1300;
    fire(&mut h, ItemKind::Shuriken, from, &mut shared);
    let mut humans = vec![h];
    update(&mut humans, &area, &mut shared);
    let knife = shared
        .items
        .slots
        .iter()
        .flatten()
        .find_map(|i| match i.state {
            State::Knife(Throw::Fly { to, .. }, ..) => Some(to),
            _ => None,
        });
    let way = (knife.expect("a knife") - from).as_vec3();
    let ahead = rot_yxz(humans[0].rot) * Vec3::NEG_Z;
    assert!(
        (way.length() > 1000.0) && (way.normalize().dot(ahead) > 0.999),
        "{way} off {ahead}"
    );
    assert_ne!(shared.camera.mode, camera::Mode::Fixed);
    assert_eq!(
        (humans[0].aiming, humans[0].items[ItemKind::Shuriken]),
        (false, 0)
    );
}

/// Four decoys thrown at once: at EU the fourth falls back as an item (`DECOYS_MAX`), at USA all
/// four stand.
#[test]
fn four_decoys_stand_but_at_eu() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let area = akindo();
    h.items[ItemKind::Rikimarukochan] = 4;
    let from = h.pos.as_ivec3() - IVec3::Y * 1300;
    for _ in 0..4 {
        fire(&mut h, ItemKind::Rikimarukochan, from, &mut shared);
    }
    let mut humans = vec![h];
    for _ in 0..150 {
        update(&mut humans, &area, &mut shared);
    }
    let standing = (shared.items.slots.iter().flatten())
        .filter(|i| matches!(&i.state, State::Decoy(d, _) if d.mode != DecoyMode::Fall))
        .count();
    let limited = shared.tables.edition == Edition::Eu;
    assert_eq!(standing, if limited { 3 } else { 4 });
    assert_eq!(shared.items.decoys, if limited { 3 } else { 0 });
}

/// An alerted dog 2000 from the bait: Japan's lures it, it calms down; EU's lures only one calm.
#[test]
fn the_bait_lures_an_alerted_animal_at_japan() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let at = h.pos.as_ivec3();
    h.pos.z += 5000.0;
    let mut dog =
        crate::human::tests::human(crate::human::ninken(shared.tables.edition), "NINKEN").0;
    dog.id = h.id + 1;
    dog.pos = (at + IVec3::X * 2000).as_vec3();
    dog.state = AiState::Alert;
    dog.mind.think.idle = ai::Idle::Watch;
    let bait = Bait {
        mode: BaitMode::Lure,
        target: None,
        think: None,
        timer: 0,
    };
    let state = State::Bait(bait, Fall::default());
    shared.items.slots[0] = Some(Item::new(ItemKind::Dokudango, Some(h.id), at, state));
    shared.frame = 0;
    let mut humans = vec![h, dog];
    update(&mut humans, &akindo(), &mut shared);
    let dog = &humans[1];
    let lured = (dog.mind.think.idle, dog.state);
    if shared.tables.edition.japan() {
        assert_eq!(lured, (ai::Idle::Follow, AiState::Idle));
    } else {
        assert_eq!(lured, (ai::Idle::Watch, AiState::Alert));
    }
}

/// `ItemKind::Goshinfuda` raised: at Japan in `MOTION_ITEM_HOLD`, active from its frame 55 without the
/// stance.
#[test]
fn japan_s_charm_is_held_up_to_frame_55() {
    if crate::data::tests::no_data() {
        return;
    }
    let (h, mut shared) = rikimaru();
    let area = akindo();
    let jp = shared.tables.edition.japan();
    let state = State::Effect(Use::Start, 0);
    shared.items.slots[0] = Some(Item::new(
        ItemKind::Goshinfuda,
        Some(h.id),
        IVec3::ZERO,
        state,
    ));
    let mut humans = vec![h];
    update(&mut humans, &area, &mut shared);
    let raised = if jp {
        MOTION_ITEM_HOLD
    } else {
        MOTION_ITEM_USE
    };
    assert_eq!(humans[0].motion.id, Some(raised));
    if jp {
        humans[0].motion.frame = 55;
        update(&mut humans, &area, &mut shared);
        assert_eq!(humans[0].item_active, Some(ItemKind::Goshinfuda));
        assert_eq!(humans[0].motion.id, Some(MOTION_ITEM_HOLD));
    }
}

/// Grown, the decoy gets its box: solid too but at Japan.
#[test]
fn a_grown_decoy_is_solid_but_at_japan() {
    if crate::data::tests::no_data() {
        return;
    }
    let (h, mut shared) = rikimaru();
    let decoy = Decoy {
        mode: DecoyMode::Grow,
        count: Some(3),
        timer: 15,
    };
    let state = State::Decoy(decoy, Fall::default());
    let at = h.pos.as_ivec3();
    shared.items.slots[0] = Some(Item::new(ItemKind::Rikimarukochan, Some(h.id), at, state));
    update(&mut vec![h], &akindo(), &mut shared);
    let c = shared
        .collisions
        .find(Owner::Item(0))
        .expect("the decoy's box");
    let kind = if shared.tables.edition.japan() {
        Kind::PASS
    } else {
        Kind::SOLID | Kind::PASS
    };
    assert_eq!(shared.collisions[c].kind, kind);
}

/// The bomb or a land mine explodes: the alarm, but at Japan.
#[test]
fn a_bomb_and_a_land_mine_raise_the_alarm_but_at_japan() {
    if crate::data::tests::no_data() {
        return;
    }
    let explode = [
        (ItemKind::Fire, State::Bomb(Bomb::Explode, Fall::default())),
        (
            ItemKind::Jirai,
            State::LandMine(LandMine::Explode, Fall::default()),
        ),
    ];
    for (kind, state) in explode {
        let (h, mut shared) = rikimaru();
        let at = h.pos.as_ivec3();
        shared.items.slots[0] = Some(Item::new(kind, Some(h.id), at, state));
        update(&mut vec![h], &akindo(), &mut shared);
        assert_eq!(
            shared.ai.alarm != 0,
            !shared.tables.edition.japan(),
            "{kind:?}"
        );
    }
}

/// Japan's gun strikes from its point as its owner faces: the shot's point goes ahead of the owner.
#[test]
fn japan_s_shot_goes_as_its_owner_faces() {
    if crate::data::tests::no_data() {
        return;
    }
    let (h, mut shared) = rikimaru();
    if !shared.tables.edition.japan() {
        return;
    }
    let from = h.part_at(13).as_ivec3();
    let state = State::Strike(Strike::Hit, from);
    shared.items.slots[0] = Some(Item::new(ItemKind::Gun, Some(h.id), from, state));
    let ahead = rot_yxz(h.rot) * Vec3::NEG_Z;
    update(&mut vec![h], &akindo(), &mut shared);
    let shot = shared.items.slots[0].as_ref().expect("the shot").pos;
    let way = (shot - from).as_vec3();
    assert!(
        (way.length() > 1000.0) && (way.normalize().dot(ahead) > 0.99),
        "{way} off {ahead}"
    );
}

/// `ItemKind::Hensin` at Japan: from frame 56 of `MOTION_ITEM_HOLD` the own model is kept, then 600
/// ticks of another's but an animal's; with no other, it is gone. Elsewhere it is raised in
/// `MOTION_ITEM_USE`.
#[test]
fn japan_s_disguise_is_another_s_model() {
    if crate::data::tests::no_data() {
        return;
    }
    let (h, mut shared) = rikimaru();
    let area = akindo();
    let edition = shared.tables.edition;
    let own = h.model.clone();
    let mut guard = crate::human::tests::human(0x10, "ROUNIN").0;
    guard.id = h.id + 1;
    let mut dog = crate::human::tests::human(crate::human::ninken(edition), "NINKEN").0;
    dog.id = h.id + 2;
    let other = guard.model.clone();
    let state = State::Disguise(Disguise::Start, 0);
    shared.items.slots[0] = Some(Item::new(ItemKind::Hensin, Some(h.id), IVec3::ZERO, state));
    let mut humans = vec![h, guard, dog];
    update(&mut humans, &area, &mut shared);
    if !edition.japan() {
        assert_eq!(humans[0].motion.id, Some(MOTION_ITEM_USE));
        return;
    }
    assert_eq!(humans[0].motion.id, Some(MOTION_ITEM_HOLD));
    humans[0].motion.frame = 56;
    update(&mut humans, &area, &mut shared);
    assert!(Arc::ptr_eq(&shapes(&shared).owner, &own));
    update(&mut humans, &area, &mut shared);
    assert!(Arc::ptr_eq(&humans[0].model, &other));
    assert_eq!(shared.ai.alarm, -600);
    assert!(matches!(
        shared.items.slots[0],
        Some(Item {
            state: State::Disguise(Disguise::Worn, 600),
            ..
        })
    ));
    // Alone, nothing to put on.
    humans.truncate(1);
    humans[0].wear(&own);
    let state = State::Disguise(Disguise::Change, 0);
    shared.items.slots[0] = Some(Item::new(ItemKind::Hensin, Some(0), IVec3::ZERO, state));
    update(&mut humans, &area, &mut shared);
    assert!(shared.items.slots[0].is_none());
    assert!(Arc::ptr_eq(&humans[0].model, &own));
}

/// `ItemKind::Kaengeki` breathing: EU's turns with →, its way turned each tick, and is gone once the
/// motion is cut; Japan's goes level the way it was used, without turns, and cut, waits out its
/// time.
#[test]
fn japan_s_fire_goes_the_way_it_was_used() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let area = akindo();
    let jp = shared.tables.edition.japan();
    h.rot.y = angle(0x400);
    let from = h.pos.as_ivec3();
    fire(&mut h, ItemKind::Kaengeki, from, &mut shared);
    let slot = shared.items.slots.iter().position(|s| {
        matches!(
            s,
            Some(Item {
                state: State::Fire(..),
                ..
            })
        )
    });
    let slot = slot.expect("the fire");
    let Some(Item {
        state: State::Fire(_, _, dir),
        ..
    }) = shared.items.slots[slot]
    else {
        unreachable!();
    };
    if jp {
        assert!(
            (dir.y == 0) && (dir.x.abs() >= 119) && (dir.z.abs() <= 1),
            "{dir}"
        );
    } else {
        assert_eq!(dir, IVec3::new(0, 0, -60));
    }
    let state = State::Fire(Use::Active, 3, dir);
    shared.items.slots[slot] = Some(Item::new(ItemKind::Kaengeki, Some(h.id), from, state));
    h.set_motion(MOTION_ITEM_USE, true, &shared.default);
    h.input.cur = Buttons::RIGHT;
    let rot = h.rot.y;
    let mut humans = vec![h];
    update(&mut humans, &area, &mut shared);
    assert_eq!(humans[0].rot.y == rot, jp);
    humans[0].set_motion(MOTION_ITEM_TOSS, true, &shared.default);
    update(&mut humans, &area, &mut shared);
    assert_eq!(shared.items.slots[slot].is_some(), jp);
    if jp {
        update(&mut humans, &area, &mut shared);
        assert!(shared.items.slots[slot].is_none());
        let stance = humans[0].stance(shared.tables.edition);
        assert_eq!(humans[0].motion.id, Some(stance));
    }
}

/// The dog comes out: EU's at rest looking at its owner, Japan's as it was (its look kept), at Rev
/// 1 born there; at Rev 1 another `ItemKind::Ninken` is the owner's again while it is out. Its time out,
/// it hides — at Rev 1 deleted.
#[test]
fn japan_s_dog_comes_out_as_it_was() {
    if crate::data::tests::no_data() {
        return;
    }
    let (h, mut shared) = rikimaru();
    let area = akindo();
    let edition = shared.tables.edition;
    let ninken = crate::human::ninken(edition);
    let template = crate::human::tests::human(ninken, "NINKEN").0;
    let look = template.look_at;
    shared.ally = Some(template);
    shared.human_num = 1;
    let at = h.pos.as_ivec3();
    let ally = |mode| {
        let ally = Ally {
            mode,
            dog: None,
            timer: 1,
        };
        Some(Item::new(
            ItemKind::Ninken,
            Some(0),
            at,
            State::Ally(ally, Fall::default()),
        ))
    };
    shared.items.slots[0] = ally(AllyMode::Appear);
    let mut humans = vec![h];
    update(&mut humans, &area, &mut shared);
    let dog = humans
        .iter()
        .find(|d| d.kind == ninken)
        .expect("the dog is out");
    assert!(!dog.frozen());
    let dog_id = dog.id;
    if edition.japan() {
        assert_eq!(dog.look_at, look);
    } else {
        assert_eq!(dog.look_at, Some(Look::Human(0)));
    }
    if edition == Edition::Jp1 {
        let had = humans[0].items[ItemKind::Ninken];
        shared.items.slots[1] = ally(AllyMode::Fall);
        update(&mut humans, &area, &mut shared);
        assert!(shared.items.slots[1].is_none());
        assert_eq!(humans[0].items[ItemKind::Ninken], had + 1);
    }
    if let Some(Item {
        state: State::Ally(a, _),
        ..
    }) = &mut shared.items.slots[0]
    {
        a.timer = 1;
    }
    update(&mut humans, &area, &mut shared);
    assert!(shared.items.slots[0].is_none());
    let dog = humans.iter().find(|d| d.id == dog_id);
    if edition == Edition::Jp1 {
        assert!(dog.is_none());
    } else {
        let dog = dog.expect("the dog hides");
        let hidden = if edition.japan() { HIDDEN_JP } else { HIDDEN };
        assert!(dog.frozen() && (dog.pos == Vec3::splat(hidden)));
    }
}

/// An arrow at no one falls onto the street, sticks there 25 ticks, blinks 12 and is gone.
#[test]
fn a_missing_arrow_sticks_in_the_floor_then_is_gone() {
    if crate::data::tests::no_data() {
        return;
    }
    let (h, mut shared) = rikimaru();
    let area = akindo();
    let from = h.pos.as_ivec3() - IVec3::Y * 1300;
    let to = from + (rot_yxz(h.rot) * Vec3::new(0.0, 1300.0, -3000.0)).as_ivec3();
    arrow(h.id, (from, to), [], &area, &mut shared);
    let mut ticks = Vec::new();
    while let Some(item) = shared.items.slots.iter().flatten().next() {
        let State::Arrow(arrow, _) = &item.state else {
            panic!("{item:?}");
        };
        ticks.push(std::mem::discriminant(arrow));
        assert!(ticks.len() < 200, "{item:?}");
        update(&mut Vec::new(), &area, &mut shared);
    }
    let count = |a: Arrow| {
        ticks
            .iter()
            .filter(|&&t| t == std::mem::discriminant(&a))
            .count()
    };
    assert_eq!(
        (count(Arrow::Stuck(None)), count(Arrow::Blink(None))),
        crate::data::tests::video().pick((25, 12), (30, 15))
    );
    assert_eq!(
        ticks.last(),
        Some(&std::mem::discriminant(&Arrow::Blink(None)))
    );
}

/// One 450 aside 2000 ahead: in EU's corridor (±500), out of Japan's cone (±64 at 300 — ±427 at
/// 2000).
#[test]
fn the_aim_meets_one_aside_but_at_japan() {
    if crate::data::tests::no_data() {
        return;
    }
    let (h, mut shared) = rikimaru();
    let area = akindo();
    // From ahead of it, back at it: behind it the street has no floor.
    let rot = h.rot + Vec3::Y * std::f32::consts::PI;
    let from = h.part_at(0) - rot_yxz(rot) * Vec3::new(450.0, 0.0, -2000.0);
    let (_, met) = aim_target(usize::MAX, rot, from.as_ivec3(), [&h], &area, &mut shared);
    assert_eq!(met, !shared.tables.edition.japan());
}

/// A spike dropped onto the street gets its box lying, Japan's at its first bounce.
#[test]
fn a_spike_arms_lying_but_at_japan_at_its_bounce() {
    if crate::data::tests::no_data() {
        return;
    }
    let (h, mut shared) = rikimaru();
    let area = akindo();
    throw(
        ItemKind::Makibisi,
        h.id,
        h.pos.as_ivec3() - IVec3::Y * 1000,
        [0, 50, 0],
        &mut shared,
    );
    let armed = |shared: &Shared| match &shared.items.slots.iter().flatten().next() {
        Some(Item {
            state: State::Mine(Mine::Armed, fall),
            ..
        }) => Some(fall.state),
        _ => None,
    };
    for _ in 0..200 {
        update(&mut Vec::new(), &area, &mut shared);
        if let Some(state) = armed(&shared) {
            let bounced = shared.tables.edition.japan();
            assert_eq!(
                state,
                [FallState::Rest, FallState::Bounce][usize::from(bounced)]
            );
            return;
        }
    }
    panic!("the spike never lies armed");
}

/// Japan's item use: smoke is lobbed up as the bomb is, the hold reaches 1000 ahead, not 500; the
/// hook only marks the view first person, its mode stays.
#[test]
fn japan_s_smoke_hold_and_hook_go_their_own_way() {
    if crate::data::tests::no_data() {
        return;
    }
    let (mut h, mut shared) = rikimaru();
    let jp = shared.tables.edition.japan();
    h.rot = Vec3::ZERO;
    let from = h.pos.as_ivec3();
    fire(&mut h, ItemKind::Smoke, from, &mut shared);
    fire(&mut h, ItemKind::Shinsoku, from, &mut shared);
    let mode = shared.camera.mode;
    fire(&mut h, ItemKind::Kaginawa, from, &mut shared);
    let (mut smoke, mut hold) = (None, None);
    for item in shared.items.slots.iter().flatten() {
        match &item.state {
            State::Smoke(_, fall) => smoke = Some(fall.vel),
            State::Hold(_, ofs, _) => hold = Some(*ofs),
            _ => {}
        }
    }
    let (vel, ahead) = if jp {
        ([0, -120, -120], -1000)
    } else {
        ([0, 0, -60], -500)
    };
    assert_eq!(smoke, Some(vel));
    assert_eq!(hold, Some(IVec3::new(0, 0, ahead)));
    let camera = &shared.camera;
    if jp {
        assert!(camera.first_person && (camera.mode == mode));
    } else {
        assert_eq!(camera.mode, camera::Mode::FirstPerson(camera::Look::Aim));
    }
}
