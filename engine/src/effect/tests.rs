use super::*;

/// `CAD_FX_FLASH` white from tick 10: rising 0, 51 … 255 over ticks 10..=15, held to 18, then 39/48
/// of it down to 1/48 at 57, gone at 58.
#[test]
fn a_flash_rises_holds_and_fades() {
    let mut effects = Effects::default();
    effects.flash([255; 3], 10);
    let Some(Effect::Flash(mut flash)) = effects.slots.into_iter().flatten().next() else {
        panic!("no flash");
    };
    let washes: Vec<_> = (10..)
        .map_while(|t| flash.update(t).map(|c| c[0]))
        .collect();
    let fading = (1..=39).rev().map(|n| (n * 255 / 48) as u8);
    let c: Vec<u8> = [0, 51, 102, 153, 204, 255, 255, 255, 255]
        .into_iter()
        .chain(fading)
        .collect();
    assert_eq!(washes, c);
}

/// After each of 300 ticks the image is where the original scrolls it, `u / 16` of `size` (here
/// round both edges), and halfway between ticks halfway from the last place to it.
#[test]
fn scrolls_shift_as_the_original_moves_them() {
    let mut scroll = Scroll {
        u: 0,
        v: 0,
        du: 24,
        dv: -5,
        size: [64, 32],
    };
    let (mut u, mut v) = (0u32, 0u32);
    for _ in 0..300 {
        let last = scroll.shift(1.0);
        scroll.update();
        u = u.wrapping_add(24) % (64 * 16);
        v = v.wrapping_add(-5i32 as u32) % (32 * 16);
        let c = Vec2::new(u as f32 / 16.0 / 64.0, v as f32 / 16.0 / 32.0);
        let round = |d: Vec2| (d - d.round()).abs().max_element();
        assert!(round(scroll.shift(1.0) - c) < 1e-4, "{u} {v}");
        assert!(round(scroll.shift(0.0) - last) < 1e-4, "{u} {v}");
        let half = last + Vec2::new(24.0 / 2.0 / 16.0 / 64.0, -5.0 / 2.0 / 16.0 / 32.0);
        assert!(round(scroll.shift(0.5) - half) < 1e-4, "{u} {v}");
    }
}

/// A drop ending its flight frees its slot before its spark: with the pool full but for it, the
/// spark takes it and the drop's `pos += vel` lands in the spark's `pos.y` (`vx` over its blue and
/// timer) and `pos.z` (`vy`).
#[test]
fn a_drop_ending_in_flight_gives_its_slot_to_its_spark() {
    if crate::data::tests::no_data() {
        return;
    }
    let area = crate::human::tests::akindo();
    let scroll = Effect::Scroll(Scroll {
        u: 0,
        v: 0,
        du: 0,
        dv: 0,
        size: [1, 1],
    });
    let mut effects = Effects {
        slots: vec![Some(scroll); MAX],
        ..Effects::default()
    };
    // 1000 above the floor at y −12000.
    let pos = IVec3::new(3000, -13000, 16000);
    effects.slots[5] = Some(Effect::Blood(Blood {
        floor: None,
        pos,
        size: 0,
        rot: 0,
        timer: 0,
        vel: [0, 0x300, 0],
        bright: 0x80,
        img: 0,
        state: BloodState::Fall,
    }));
    let mut rand = Rand { seed: 1 };
    let mut drawn = rand.clone();
    effects.update(
        &area,
        &mut Probe::default(),
        &|_| Mat4::IDENTITY,
        Vec3::ZERO,
        1,
        &mut rand,
    );
    let d = IVec3::new(drawn.pm(80), drawn.pm(80), drawn.pm(80));
    let timer = (drawn.rand() % 10 + 10) as u8;
    let spark = Spark {
        pos: pos + d + IVec3::new(0, 0x17 | i32::from(timer) << 8, 0x300),
        vel: [0, 0x30A / 2, 0],
        color: [0x7F, 0x10, 0x17],
        timer,
    };
    assert_eq!(effects.slots[5], Some(Effect::Spark(spark)));
    assert_eq!(effects.next, 6);
}

/// Japan's drop lies where it falls even with no floor under it and fades by shrinking; its splash
/// is seen nearer and sparks, those of 15 ticks.
#[test]
fn japan_s_drops_lie_in_the_air_and_shrink_and_its_splashes_spark() {
    if crate::data::tests::no_data() {
        return;
    }
    let area = crate::human::tests::akindo();
    let mut rand = Rand { seed: 1 };
    let mut update = |e: &mut Effects| {
        let in_view = |_| Mat4::IDENTITY;
        e.update(
            &area,
            &mut Probe::default(),
            &in_view,
            Vec3::ZERO,
            0,
            &mut rand,
        );
    };
    let mut jp = Effects {
        jp: true,
        ..Effects::default()
    };
    let nowhere = IVec3::new(1_000_000, 0, 1_000_000);
    jp.slots[0] = Some(Effect::Blood(Blood {
        floor: None,
        pos: nowhere,
        size: 0x1000,
        rot: 0,
        timer: 5,
        vel: [0, 10, 0],
        bright: 0x80,
        img: 0,
        state: BloodState::Fall,
    }));
    update(&mut jp);
    let Some(Effect::Blood(b)) = &mut jp.slots[0] else {
        panic!("the drop lies");
    };
    assert_eq!(
        (b.pos, b.vel, b.img, b.state),
        (nowhere, [0; 3], 0, BloodState::Spread)
    );
    b.state = BloodState::Fade;
    let ticks = (0..100)
        .take_while(|_| {
            update(&mut jp);
            matches!(&jp.slots[0], Some(Effect::Blood(b)) if (b.bright == 0x80) && (b.size > 0))
        })
        .count();
    assert!((ticks < 99) && jp.slots[0].is_none());
    let mut eu = Effects::default();
    for e in [&mut jp, &mut eu] {
        e.splash(IVec3::new(0, 0, 100), 0x2000, 0x2000, 4);
        update(e);
    }
    let sparks = |e: &Effects| -> Vec<u8> {
        (e.slots.iter().flatten())
            .filter_map(|e| match e {
                Effect::Spark(s) => Some(s.timer),
                _ => None,
            })
            .collect()
    };
    let jp_sparks = sparks(&jp);
    assert!((jp_sparks.len() == 6) && jp_sparks.iter().all(|&t| (7..15).contains(&t)));
    assert!(sparks(&eu).is_empty());
}

/// A rope sags a 32nd of its length in the middle and stops a segment short of its end, where the
/// hook is; a line is a canvas pixel wide at any depth.
#[test]
fn a_rope_sags_and_stops_short() {
    let rope = Rope {
        at: At::World,
        from: IVec3::ZERO,
        to: IVec3::new(3000, 0, 0),
        ctrl: None,
        t: ONE,
    };
    let (points, hook) = rope.path(Vec3::ZERO);
    assert_eq!(points.len(), 10);
    assert_eq!(points[0], Vec3::ZERO);
    // u = 0.1: 3000 · 0.81 + 1500 · 0.18 across, (3000 / 32) · 0.18 down.
    assert!(points[9].abs_diff_eq(Vec3::new(2700.0, 16.875, 0.0), 1e-3));
    assert_eq!(hook.w_axis.truncate(), points[9]);
    let half = Rope { t: ONE / 2, ..rope };
    assert_eq!(half.path(Vec3::ZERO).0, points[..5]);
    for z in [300.0, 3000.0] {
        let [a0, a1, b0, b1] = strip(Vec3::new(0.0, 0.0, z), Vec3::new(100.0, 0.0, z));
        assert_eq!([(a1 - a0).y.abs(), (b1 - b0).y.abs()], [z / 300.0; 2]);
    }
}

/// The hook's rope as far as it flew, none in the tick it reaches, then 6 ticks bending from `ctrl`
/// to `mid`. The trail: at most 9 ends, newest first; the bands between them fade from 127 at the
/// newest to `(num − i) · 127 / num` at the older side of band `i`; between ticks each end moves on
/// from the older one; with the model's origin behind the eye nothing is drawn.
#[test]
fn a_trail_fades_to_its_tail() {
    let mut trail = Trail::new([Vec3::X, -Vec3::X]);
    let mut effects = Effects::default();
    for z in 1..=12 {
        trail.draw(
            Mat4::from_translation(Vec3::Z * 100.0 * z as f32),
            &mut effects,
        );
    }
    assert_eq!(effects.trails.len(), 12);
    assert_eq!(trail.ends.len(), 9);
    assert_eq!(
        trail.ends[0],
        [Vec3::new(1.0, 0.0, 1200.0), Vec3::new(-1.0, 0.0, 1200.0)]
    );
    assert_eq!(trail.ends[8][0].z, 400.0);
    let bands = trail.bands(Mat4::IDENTITY, 1.0);
    let colors: Vec<_> = bands.iter().map(|b| b.1).collect();
    assert_eq!(
        colors,
        [
            [112, 127],
            [98, 112],
            [84, 98],
            [70, 84],
            [56, 70],
            [42, 56],
            [28, 42],
            [14, 28]
        ]
    );
    assert_eq!(
        bands[0].0,
        [
            trail.ends[1][0],
            trail.ends[0][0],
            trail.ends[1][1],
            trail.ends[0][1]
        ]
    );
    let half = trail.bands(Mat4::IDENTITY, 0.5);
    assert_eq!(half[0].0[1].z, 1150.0);
    assert_eq!(half[7].0[0].z, 400.0);
    let behind = Mat4::from_translation(-Vec3::Z * 1200.0);
    assert!(trail.bands(behind, 1.0).is_empty());
}

#[test]
fn a_hook_draws_its_rope_each_tick() {
    if crate::data::tests::no_data() {
        return;
    }
    let area = crate::human::tests::akindo();
    let mut effects = Effects::default();
    let mut rand = Rand { seed: 1 };
    effects.hook(IVec3::ZERO, IVec3::new(3000, 0, 0), &mut rand);
    let Some(Effect::Hook(hook)) = effects.slots.iter().flatten().next().cloned() else {
        unreachable!("a hook");
    };
    let mut drawn = Vec::new();
    for _ in 0..10 {
        effects.clear_drawn();
        effects.update(
            &area,
            &mut Probe::default(),
            &|_| Mat4::IDENTITY,
            Vec3::ZERO,
            0,
            &mut rand,
        );
        drawn.push(
            effects
                .ropes
                .iter()
                .map(|r| (r.t, r.ctrl))
                .collect::<Vec<_>>(),
        );
    }
    let bent = |t: i32| Some((hook.ctrl * (5 - t) + hook.mid * t) / 5);
    let step = ONE / i32::from(hook.len);
    let mut expected: Vec<_> = ((1..).map(|k| k * step).take_while(|&t| t <= ONE))
        .map(|t| vec![(t, Some(hook.ctrl))])
        .collect();
    assert!(expected.len() > 1, "flies over ticks");
    expected.push(vec![]);
    expected.extend((0..6).map(|t| vec![(ONE, bent(t))]));
    expected.resize(drawn.len(), vec![]);
    assert_eq!(drawn, expected);
}

/// On the screen (`300 / z`) a sprite is `w · size · 300 / (z / 4)` 4096ths of its texels wide, as
/// the original sizes a sprite, a spark `900 / (z / 4) + 1` pixels, and both are where the original
/// puts them; the sprite is drawn nearer.
#[test]
fn sprites_are_sized_as_on_the_ps1() {
    let blood = Sprite {
        image: Some(0),
        at: At::World,
        pos: IVec3::ZERO,
        last: IVec3::ZERO,
        scale: Vec2::splat(0x2000 as f32 / 1024.0),
        centre: Vec2::splat(0.5),
        rotate: 0.0,
        color: [0x80; 3],
        blend: Blend::Opaque,
        clip_far: false,
        jp_sort: false,
        jp_flare: false,
    };
    let z = 2000.0;
    let screen = |p: Vec3| p.truncate() * 300.0 / p.z;
    let [tl, _, _, br] = blood.corners(Vec3::new(0.0, 0.0, z), (16, 8));
    let expected = Vec2::new(16.0, 8.0) * (0x2000 as f32 * 300.0 / (z / 4.0)) / 4096.0;
    assert!((screen(br) - screen(tl)).abs_diff_eq(expected, 1e-3));
    assert!((screen(br) + screen(tl)).abs_diff_eq(Vec2::ZERO, 1e-3));
    // Nearer by half the longer side, 128 wide.
    assert!((tl.z - (z - 64.0)).abs() < 1e-3);
    // A quarter turn clockwise: the top left corner goes to the top right.
    let turned = Sprite {
        rotate: std::f32::consts::FRAC_PI_2,
        ..blood.clone()
    };
    let [tl, ..] = turned.corners(Vec3::new(0.0, 0.0, z), (16, 8));
    assert!(screen(tl).abs_diff_eq(Vec2::new(expected.y, -expected.x) / 2.0, 1e-3));
    let spark = Sprite {
        image: None,
        scale: Vec2::splat(SPARK_SIZE),
        centre: Vec2::ZERO,
        ..blood
    };
    let at = Vec3::new(30.0, -60.0, z);
    let [tl, _, _, br] = spark.corners(at, (1, 1));
    assert!(screen(tl).abs_diff_eq(screen(at), 1e-3));
    let size = 900.0 / (z / 4.0) + 1.0;
    assert!((screen(br) - screen(tl)).abs_diff_eq(Vec2::splat(size), 1e-3));
}

/// A drop that lies draws its image opaque; one that fades, the original's glow pair — the
/// subtracting image at half its brightness first; one that sinks this tick, the image it had.
#[test]
fn blood_draws_as_its_state_was() {
    if crate::data::tests::no_data() {
        return;
    }
    let area = crate::human::tests::akindo();
    let drop = Blood {
        floor: None,
        pos: IVec3::new(0, 0, 0),
        size: 0x2000,
        rot: 0,
        timer: 5,
        vel: [0; 3],
        bright: 0x80,
        img: 1,
        state: BloodState::Lie,
    };
    let drawn = |blood: &Blood| {
        let mut effects = Effects::default();
        effects.slots[0] = Some(Effect::Blood(blood.clone()));
        let mut rand = Rand { seed: 1 };
        effects.update(
            &area,
            &mut Probe::default(),
            &|_| Mat4::IDENTITY,
            Vec3::ZERO,
            0,
            &mut rand,
        );
        let sprites: Vec<_> = (effects.sprites.iter())
            .map(|s| (s.image, s.color[0], s.blend))
            .collect();
        (sprites, effects.slots.swap_remove(0))
    };
    assert_eq!(drawn(&drop).0, [(Some(2), 0x80, Blend::Opaque)]);
    let fading = Blood {
        state: BloodState::Fade,
        bright: 0x45,
        ..drop.clone()
    };
    assert_eq!(
        drawn(&fading).0,
        [
            (Some(3), 0x20, Blend::Subtract),
            (Some(2), 0x40, Blend::Add)
        ]
    );
    // Nowhere near the stage's floor: it sinks, `img += 2`.
    let sinking = Blood {
        pos: IVec3::new(999000, 0, 999000),
        state: BloodState::Fall,
        ..drop
    };
    let (sprites, after) = drawn(&sinking);
    assert!(matches!(after, Some(Effect::Blood(Blood { img: 3, .. }))));
    assert_eq!(sprites, [(Some(2), 0x80, Blend::Opaque)]);
}

/// A drop of rain draws from where it was, but from where it came in once it wraps round the view's
/// target, and not at all in the tick it lands.
#[test]
fn rain_draws_from_where_it_was_but_across_a_wrap() {
    if crate::data::tests::no_data() {
        return;
    }
    let area = crate::human::tests::akindo();
    // Over `AKINDO`'s floor at −12000, x 2000..4000 (`floor_follows_area_floor`).
    let target = IVec3::new(3000, -13000, 16000);
    let drawn = |pos: IVec3, floor: i32| {
        let mut effects = Effects::default();
        let drop = Weather {
            pos: target + pos,
            floor: Some(floor),
            top: -20000,
            size: 0x1000,
            vel: [10, 100, 0],
        };
        effects.slots[0] = Some(Effect::Weather(drop));
        let mut rand = Rand { seed: 1 };
        let (view, frame) = (Mat4::IDENTITY, 0);
        let target = target.as_vec3();
        effects.update(
            &area,
            &mut Probe::default(),
            &|_| view,
            target,
            frame,
            &mut rand,
        );
        (effects.sprites.iter())
            .map(|s| {
                (
                    s.image,
                    s.last - target.as_ivec3(),
                    s.pos - target.as_ivec3(),
                    s.scale.x,
                )
            })
            .collect::<Vec<_>>()
    };
    let (at, fell) = (IVec3::new(0, -500, 0), IVec3::new(10, -400, 0));
    assert_eq!(drawn(at, 0), [(Images::EU.weather, at, fell, 4.0)]);
    for (z, came_in) in [(3001, -2999), (-3001, 2999)] {
        let came_in = IVec3::new(10, -400, came_in);
        assert_eq!(
            drawn(IVec3::new(0, -500, z), 0),
            [(Images::EU.weather, came_in, came_in, 4.0)]
        );
    }
    assert_eq!(drawn(at, -13450), []);
}

/// Japan's sprite draws nothing nearer than 300 and from `JP_SORT_FAR` on keeps its
/// size on the screen (its OT depth stops there); EU's shrinks at any depth.
#[test]
fn japan_s_sorted_sprites_stop_shrinking_far_off() {
    let at = (IVec3::ZERO, IVec3::ZERO);
    let [eu, jp] = [false, true].map(|jp| Sprite::sort_3d(0, at, 0x1000, 0x80, Blend::Add, jp));
    assert!(jp.hidden(JP_SORT_NEAR - 1.0) && !jp.hidden(JP_SORT_NEAR) && !eu.hidden(1.0));
    let width = |s: &Sprite, z: f32| {
        let [a, b, ..] = s.corners(Vec3::new(0.0, 0.0, z), (16, 16));
        (b.x - a.x) / b.z
    };
    assert_eq!(width(&jp, JP_SORT_FAR / 2.0), width(&eu, JP_SORT_FAR / 2.0));
    assert_eq!(width(&jp, JP_SORT_FAR * 2.0), width(&jp, JP_SORT_FAR));
    assert!(width(&eu, JP_SORT_FAR * 2.0) < width(&eu, JP_SORT_FAR));
}

/// Japan's flare is 200 view z nearer to the eye than its point: hidden nearer than that, sized by
/// what is left.
#[test]
fn japan_s_flare_is_sized_200_nearer() {
    let at = (IVec3::ZERO, IVec3::ZERO);
    let eu = Sprite::sort_3d(0, at, 0x3000, 0x80, Blend::Add, false);
    let jp = Sprite {
        jp_flare: true,
        ..eu.clone()
    };
    assert!(jp.hidden(203.0) && !jp.hidden(204.0) && !eu.hidden(203.0));
    let width = |s: &Sprite, z: f32| {
        let [a, b, ..] = s.corners(Vec3::new(0.0, 0.0, z), (16, 16));
        (b.x - a.x) / b.z
    };
    assert!((width(&jp, 1000.0) / width(&eu, 1000.0) - 1.25).abs() < 1e-5);
}

#[test]
fn effect_images_are_in_the_image_index() {
    if crate::data::tests::no_data() {
        return;
    }
    let mut vol = crate::vol::tests::vol();
    let n = crate::tim::image_index(&mut vol).unwrap().len();
    let jp = vol.edition().japan();
    let sprites = crate::misc::Misc::sprites(jp);
    let of = Images::of(jp);
    let images = (of.blood.iter())
        .chain(&of.flare)
        .chain(of.fade)
        .chain(&of.smoke)
        .chain(&of.explosion)
        .chain(sprites.iter().map(|(i, _)| i))
        .chain(&of.weather)
        .chain([&of.splash, &of.trail]);
    assert!(
        images.into_iter().all(|&i| usize::from(i) < n),
        "{n} images"
    );
}
