use super::*;
use crate::sound::Command;
use crate::stage::Stage;

fn options(save: &Save) -> Options {
    options_at(save, &std::env::temp_dir().join("tenchu-options-none.toml"))
}

/// With the save file at `path`.
fn options_at(save: &Save, path: &Path) -> Options {
    let mut o = Options::new(&crate::data::tests::data(), path, save).unwrap();
    // The fade in: by 9 a field from 128; the items slide in by 20 from 250 meanwhile.
    assert_eq!(o.field(0), None);
    assert_eq!(
        (o.state, o.level, o.item_x[0], o.item_x[3]),
        (State::FadeIn, 119, -82 - 230, 82 + 230)
    );
    for _ in 0..14 {
        assert_eq!(o.field(0), None);
    }
    assert_eq!((o.state, o.level, o.slide), (State::Open, 0, 0));
    // The first open field reads the pad only.
    o.field(0);
    o
}

/// `pad` pressed and let go; the key-ons it made.
fn press(o: &mut Options, pad: u16) -> usize {
    o.sound.commands.clear();
    assert_eq!(o.field(pad), None);
    assert_eq!(o.field(0), None);
    let key_ons = o.sound.commands.iter();
    key_ons
        .filter(|c| matches!(c, Command::KeyOn { .. }))
        .count()
}

/// The fields of the slide out: the next page then.
fn slide_out(o: &mut Options) -> Option<Save> {
    (0..12).find_map(|_| o.field(0))
}

#[test]
fn the_items_close_up_and_the_cursor_goes_by_their_places() {
    if crate::data::tests::no_data() {
        return;
    }
    if crate::data::tests::edition().japan() {
        return;
    }
    let mut o = options(&Save::default());
    // The heading and the hint over the items, the right column flipped, the chosen one opaque;
    // PAL's chosen label twice under, at 63 (NTSC's once, at 128).
    let images: Vec<u8> = o.drawn.iter().map(|s| s.image).collect();
    let n = o.places.len();
    assert_eq!(images[..n + 2], [[7].repeat(n), vec![3, 1]].concat());
    assert_eq!(images[n + 2], CURSOR_IMAGE);
    let twice = usize::from(o.edition.video() == Video::Pal);
    assert_eq!(images[n + 3..].len(), (n + twice) + n);
    assert_eq!(o.drawn[n + 3].color, [o.edition.video().pick(63, 128); 3]);
    let records = &o.drawn[n - 1];
    assert_eq!(
        (records.at, records.blend),
        (IVec2::new(-82, -34), Blend::Opaque)
    );
    // The last: Language, USA's AutoSave.
    let last = &o.drawn[0];
    assert_eq!(
        (last.at, last.scale, last.blend),
        (IVec2::new(82, (n as i32 - 5) * 34), -Vec2::ONE, Blend::Half)
    );
    let label = o.drawn.last().unwrap();
    assert_eq!(
        (label.v, label.at, label.color),
        (0, IVec2::new(-82, -32), [0xe3, 0, 0x10])
    );
    // A button held through the fade in is no press.
    let none = std::env::temp_dir().join("tenchu-options-none.toml");
    let mut held = Options::new(&crate::data::tests::data(), &none, &Save::default()).unwrap();
    for _ in 0..20 {
        held.field(PAD_DOWN);
    }
    assert_eq!(held.place, 0);
    assert_eq!(press(&mut o, PAD_UP), 0);
    assert_eq!(press(&mut o, PAD_DOWN), 1);
    assert_eq!(press(&mut o, PAD_DOWN), 1);
    assert_eq!(press(&mut o, PAD_DOWN), 0);
    assert_eq!(press(&mut o, PAD_RIGHT), 1);
    assert_eq!(o.place, n - 1);
    assert_eq!(press(&mut o, PAD_RIGHT), 0);
    assert_eq!(press(&mut o, PAD_UP | PAD_LEFT), 0);
    assert_eq!(press(&mut o, PAD_LEFT), 1);
    assert_eq!(o.place, n - 1 - COLUMN);
}

#[test]
fn the_memory_card_s_load_shows_its_screen_then_the_choices_again() {
    if crate::data::tests::no_data() {
        return;
    }
    if crate::data::tests::edition().japan() {
        return;
    }
    let path =
        std::env::temp_dir().join(format!("tenchu-options-card-{}.toml", std::process::id()));
    let language = crate::data::tests::data().edition().languages() - 1;
    let file = Save {
        language,
        stage: Stage::Jouka2,
        ..Save::default()
    };
    file.write(&path).unwrap();
    let shown = Save {
        auto_save: true,
        ..Save::default()
    };
    let mut o = options_at(&shown, &path);
    let usa = o.edition == Edition::Us;
    press(&mut o, PAD_RIGHT);
    assert_eq!(press(&mut o, PAD_CROSS), 1);
    slide_out(&mut o);
    o.field(0);
    assert_eq!((o.page, o.choice), (Page::Choice(Choice::MemCard), 0));
    assert_eq!(
        o.save.auto_save, !usa,
        "USA's is off while the choices show"
    );
    for _ in 0..13 {
        o.field(0);
    }
    // The hub's hint, the heading's third row, the two choices in the middle, no arrow.
    let rows: Vec<(u8, i32, IVec2)> = o.drawn.iter().map(|s| (s.image, s.v, s.at)).collect();
    let h = o.image(CARD_IMAGE).height as i32 / 2;
    assert_eq!(
        rows,
        [
            (FRAME_IMAGE, 0, IVec2::ZERO),
            (HINT_IMAGES[0], 0, IVec2::new(0, -o.top())),
            (2, o.image(2).height as i32 / 5 * 2, IVec2::new(0, o.top())),
            (CARD_IMAGE, h, IVec2::new(0, 20)),
            (CARD_IMAGE, 0, IVec2::new(0, -20)),
        ]
    );
    // × slides the choices out, then the screen reads the file over the background only.
    press(&mut o, PAD_CROSS);
    let fields = (0..20).position(|_| {
        o.field(0);
        o.card().is_some()
    });
    assert_eq!(fields, Some(11));
    assert!(o.drawn.is_empty());
    assert!(!o.card().unwrap().sprites().is_empty());
    press(&mut o, PAD_CROSS);
    assert!(o.card().is_none());
    assert_eq!(
        (o.page, o.slide, o.save.stage, o.save.auto_save),
        (Page::Choice(Choice::MemCard), SLIDE, Stage::Jouka2, false)
    );
    for _ in 0..13 {
        o.field(0);
    }
    assert_eq!(o.drawn.len(), 5);
    // △ to the hub, in the file's language; USA's gets the auto save shown before.
    press(&mut o, PAD_TRIANGLE);
    slide_out(&mut o);
    o.field(0);
    assert_eq!((o.page, o.language()), (Page::Main, language));
    assert_eq!(o.save.auto_save, usa);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_choice_shows_the_save_s_and_cross_writes_it() {
    if crate::data::tests::no_data() {
        return;
    }
    if crate::data::tests::edition().japan() {
        return;
    }
    let save = Save {
        difficulty: 1,
        ..Save::default()
    };
    let mut o = options(&save);
    press(&mut o, PAD_DOWN);
    assert_eq!(press(&mut o, PAD_CROSS), 1);
    assert_eq!(slide_out(&mut o), None);
    assert_eq!(
        (o.page, o.choice, o.state),
        (Page::Choice(Choice::Difficulty), 1, State::Open)
    );
    assert_eq!(o.field(0), None);
    // The choices come down from above, the heading once they are in.
    assert_eq!(o.choice_y[..2], [-20 - 230, 20 - 230]);
    for _ in 0..12 {
        o.field(0);
    }
    assert_eq!(o.slide, 0);
    let rows: Vec<(u8, i32, [u8; 3])> = o.drawn.iter().map(|s| (s.image, s.v, s.color)).collect();
    assert_eq!(
        rows,
        [
            (FRAME_IMAGE, 0, [0x80; 3]),
            (HINT_IMAGES[1], 0, [0x80; 3]),
            (1, 48, [0x80; 3]),
            (CHOICE_IMAGE, 18, [128; 3]),
            (CHOICE_IMAGE, 0, [32; 3]),
            (ARROW_IMAGE, 0, [0xff; 3]),
            (ARROW_IMAGE, 0, [0x8f, 8, 10]),
        ]
    );
    assert_eq!(o.drawn[6].at, IVec2::new(-38, 20));
    assert_eq!(press(&mut o, PAD_DOWN), 0);
    assert_eq!(press(&mut o, PAD_UP), 1);
    assert_eq!(o.drawn[6].at, IVec2::new(-38, -20));
    // △ goes back without writing.
    press(&mut o, PAD_TRIANGLE);
    slide_out(&mut o);
    o.field(0);
    assert_eq!((o.page, o.save.difficulty, o.place), (Page::Main, 1, 1));
    for _ in 0..12 {
        o.field(0);
    }
    // Again, and × writes: easy.
    press(&mut o, PAD_CROSS);
    slide_out(&mut o);
    o.field(0);
    for _ in 0..12 {
        o.field(0);
    }
    press(&mut o, PAD_UP);
    press(&mut o, PAD_CROSS);
    slide_out(&mut o);
    o.field(0);
    assert_eq!((o.page, o.save.difficulty), (Page::Main, 0));
    // The auto save: on is the first.
    for _ in 0..12 {
        o.field(0);
    }
    press(&mut o, PAD_RIGHT);
    press(&mut o, PAD_CROSS);
    slide_out(&mut o);
    o.field(0);
    assert_eq!((o.page, o.choice), (Page::Choice(Choice::AutoSave), 1));
    for _ in 0..12 {
        o.field(0);
    }
    press(&mut o, PAD_UP);
    press(&mut o, PAD_CROSS);
    slide_out(&mut o);
    o.field(0);
    assert!(o.save.auto_save);
}

#[test]
fn the_records_show_the_best_of_each_stage_by_the_character() {
    if crate::data::tests::no_data() {
        return;
    }
    if crate::data::tests::edition().japan() {
        return;
    }
    use crate::event::Tally;
    use crate::save::StageRecord;
    let record = |tally, time| StageRecord { tally, time };
    let hz = crate::data::tests::data().edition().video().hz();
    let mut save = Save::default();
    // Akindo: 500 points, the best rank, 1:44; jouka: below zero — its rank without a row; the
    // training's rank.
    let akindo = Tally {
        stealth_kills: 5,
        bosses: 1,
        enemies: 10,
        ..Tally::default()
    };
    save.records[0][Stage::Akindo as usize][1] = record(akindo, 104 * hz);
    save.records[0][Stage::Akindo as usize][2] = record(
        Tally {
            detections: 1,
            ..akindo
        },
        80 * hz,
    );
    let jouka = Tally {
        civilian_kills: 20,
        ..akindo
    };
    save.records[0][Stage::Jouka as usize][0] = record(jouka, 4 * hz);
    save.records[0][Stage::Tanren as usize][0] = record(akindo, 30 * hz);
    let mut o = options(&save);
    assert_eq!(press(&mut o, PAD_CROSS), 1);
    assert_eq!(o.state, State::FadeOut);
    // The items slide out under the fade and stay past the edges.
    for _ in 0..12 {
        o.field(0);
    }
    assert_eq!((o.page, o.slide, o.drawn.len()), (Page::Main, 0, 0));
    assert!(o.item_x[0] < -250);
    o.sound.commands.clear();
    o.field(0);
    assert!(o.drawn.iter().any(|s| s.image == HINT_IMAGES[0]));
    assert_eq!(o.page, Page::Records);
    // The fade in, then a field that reads the pad only.
    for _ in 0..16 {
        o.field(0);
    }
    assert_eq!(o.page, Page::Records);
    assert!(
        o.sound
            .commands
            .iter()
            .any(|c| matches!(c, Command::XaPlay { .. }))
    );
    let tim = o.image(RECORD_RANKS);
    let rank_h = tim.height as i32 / 5;
    let digit_h = o.image(RECORD_DIGITS).height as i32 / 10;
    let stage_h = o.image(RECORD_STAGES).height as i32 / 11;
    let shown: Vec<(u8, i32, IVec2)> = o.drawn.iter().map(|s| (s.image, s.v, s.at)).collect();
    let has = |image, v, x, y| shown.contains(&(image, v, IVec2::new(x, y)));
    // Akindo's row: rank 4 of layout 1, rank 3 of layout 2; the best points, 500, and the least
    // time, 1:20.
    assert!(has(RECORD_RANKS, 0, -10, -65));
    assert!(has(RECORD_RANKS, rank_h, 57, -65));
    assert!(has(RECORD_FRAME, 0, 57, -64));
    for (d, x) in [(5, 104), (0, 110), (0, 116), (1, 133), (2, 145), (0, 151)] {
        assert!(has(RECORD_DIGITS, d * digit_h, x, -63), "{d} at {x}");
    }
    assert!(has(RECORD_COLON, 0, 139, -63));
    assert!(has(RECORD_STAGES, 0, -132, -65));
    // Jouka's rank in the next row, under the training's: rank 4 both, 0:30.
    let at = IVec2::new(-77, -50);
    let ranks = shown
        .iter()
        .filter(|s| (s.0 == RECORD_RANKS) && (s.2 == at));
    assert_eq!(ranks.count(), 2);
    assert!(has(RECORD_RANKS, 4 * rank_h, -77, -50));
    assert!(has(RECORD_STAGES, 10 * stage_h, -132, -50));
    assert!(has(RECORD_DIGITS, 3 * digit_h, 145, -48));
    assert!(!shown.iter().any(|s| s.2.y == -35));
    assert!(has(RECORD_HEAD, 0, 25, -77));
    // The slots: the names first, the ranks last.
    assert_eq!(o.drawn[0].image, HINT_IMAGES[0]);
    assert_eq!(o.drawn[3].image, RECORD_NAMES[0]);
    assert_eq!(o.drawn.last().unwrap().image, RECORD_RANKS);
    // Ayame has none; the names' sounds.
    assert_eq!(press(&mut o, PAD_RIGHT), 1);
    assert_eq!(press(&mut o, PAD_RIGHT), 0);
    assert!(!o.drawn.iter().any(|s| s.image == RECORD_HEAD));
    assert_eq!(
        (o.drawn[2].blend, o.drawn[3].blend),
        (Blend::Opaque, Blend::Quarter)
    );
    assert_eq!(press(&mut o, PAD_LEFT | PAD_RIGHT), 0);
    assert_eq!(press(&mut o, PAD_LEFT), 1);
    // △: the XA stops, the fade, then the hub with its items sliding in.
    assert_eq!(press(&mut o, PAD_TRIANGLE), 1);
    assert!(
        o.sound
            .commands
            .iter()
            .any(|c| matches!(c, Command::XaStop))
    );
    assert_eq!(press(&mut o, PAD_TRIANGLE), 0);
    for _ in 0..12 {
        o.field(0);
    }
    assert_eq!(
        (o.page, o.slide, o.place),
        (Page::Main, SLIDE - SLIDE_STEP, 0)
    );
}

#[test]
fn the_sound_test_plays_the_music_and_the_effects_by_their_numbers() {
    if crate::data::tests::no_data() {
        return;
    }
    if crate::data::tests::edition().japan() {
        return;
    }
    let mut o = options(&Save::default());
    press(&mut o, PAD_DOWN);
    press(&mut o, PAD_DOWN);
    assert_eq!(press(&mut o, PAD_CROSS), 1);
    assert_eq!(slide_out(&mut o), None);
    assert_eq!(o.page, Page::SoundTest);
    // The first tones of the bank's 114, in their order.
    let effects = &o.sound_test.effects;
    assert_eq!(effects.len(), SOUND_EFFECTS);
    assert!(effects.windows(2).all(|w| w[0] < w[1]));
    let skipped = (0..effects[99]).filter(|&id| o.sound.bank.tone(id).is_some());
    assert_eq!(skipped.count(), 99);
    // From above, the heading and the hint once in.
    o.field(0);
    assert_eq!(o.sound_test.y, -230);
    for _ in 0..12 {
        o.field(0);
    }
    assert_eq!(o.slide, 0);
    let shown: Vec<(u8, i32, IVec2, [u8; 3])> = o
        .drawn
        .iter()
        .map(|s| (s.image, s.u, s.at, s.color))
        .collect();
    assert_eq!(
        shown,
        [
            (SOUND_NAME, 0, IVec2::new(0, 0), [0x80; 3]),
            (HINT_IMAGES[0], 0, IVec2::new(0, -o.top()), [0x80; 3]),
            (1, 0, IVec2::new(0, o.top()), [0x80; 3]),
            (SOUND_LABELS, 0, IVec2::new(-25, 24), [32; 3]),
            (SOUND_LABELS, 0, IVec2::new(-25, -24), [128; 3]),
            (SOUND_DIGITS, 0, IVec2::new(81, 24), [0x80; 3]),
            (SOUND_DIGITS, 0, IVec2::new(65, 24), [0x80; 3]),
            (SOUND_DIGITS, 0, IVec2::new(81, -24), [0x80; 3]),
            (SOUND_DIGITS, 0, IVec2::new(65, -24), [0x80; 3]),
        ]
    );
    assert_eq!(o.drawn[2].v, 5 * o.drawn[2].h.unwrap());
    // The music by 20 round, × plays it; 0 stops the XA.
    assert_eq!(press(&mut o, PAD_LEFT), 0);
    assert_eq!(o.sound_test.numbers, [19, 0]);
    assert_eq!((o.drawn[7].u, o.drawn[8].u), (9 * 14, 14));
    press(&mut o, PAD_RIGHT);
    press(&mut o, PAD_LEFT | PAD_RIGHT);
    assert_eq!(o.sound_test.numbers, [19, 0]);
    press(&mut o, PAD_RIGHT);
    press(&mut o, PAD_RIGHT);
    press(&mut o, PAD_CROSS);
    // The XA's commands: true — play.
    let xa = |o: &Options| {
        let commands = o.sound.commands.iter();
        commands
            .filter(|c| matches!(c, Command::XaPlay { .. } | Command::XaStop))
            .map(|c| matches!(c, Command::XaPlay { .. }))
            .collect::<Vec<_>>()
    };
    assert_eq!(xa(&o), [true]);
    press(&mut o, PAD_LEFT);
    press(&mut o, PAD_CROSS);
    assert_eq!(xa(&o), [false]);
    // The effects by 100 round, × keys the tone on.
    assert_eq!(press(&mut o, PAD_UP), 0);
    assert_eq!(press(&mut o, PAD_DOWN), 1);
    assert_eq!(o.drawn[3].color, [128; 3]);
    press(&mut o, PAD_LEFT);
    assert_eq!(o.sound_test.numbers, [0, 99]);
    o.sound.commands.clear();
    press(&mut o, PAD_CROSS);
    let tone = o.sound.bank.tone(o.sound_test.effects[99]).cloned();
    assert!(tone.is_some());
    assert!(matches!(
        &o.sound.commands[..],
        [Command::KeyOn { samples, .. }] if *samples == tone
    ));
    // △: the XA stops, the sprites go up, then the hub at once.
    assert_eq!(press(&mut o, PAD_TRIANGLE), 1);
    assert_eq!(xa(&o), [false]);
    assert_eq!(o.sound_test.y, -20);
    assert_eq!(slide_out(&mut o), None);
    assert_eq!((o.page, o.state, o.place), (Page::Main, State::Open, 2));
}

#[test]
fn the_language_select_moves_by_presses_and_cross_picks() {
    if crate::data::tests::no_data() {
        return;
    }
    if crate::data::tests::edition().japan() {
        return;
    }
    let mut l = LangSelect::new(&crate::data::tests::data()).unwrap();
    // The load's tick draws nothing; a button held from before is no press.
    assert_eq!(l.frame(PAD_DOWN), None);
    assert!(l.drawn.is_empty());
    assert_eq!(l.frame(PAD_DOWN), None);
    assert_eq!(l.choice, 0);
    let rows = |l: &LangSelect| -> Vec<(u8, i32, [u8; 3])> {
        l.drawn.iter().map(|s| (s.image, s.at.y, s.color)).collect()
    };
    let press = |l: &mut LangSelect, pad| {
        l.sound.commands.clear();
        let pick = l.frame(pad);
        l.frame(0);
        let key_ons = l.sound.commands.iter();
        (
            pick,
            key_ons
                .filter(|c| matches!(c, Command::KeyOn { .. }))
                .count(),
        )
    };
    assert_eq!(press(&mut l, 0), (None, 0));
    assert_eq!(press(&mut l, PAD_UP), (None, 0));
    assert_eq!(press(&mut l, PAD_DOWN), (None, 1));
    assert_eq!(press(&mut l, PAD_DOWN | PAD_CROSS), (None, 0));
    assert_eq!(press(&mut l, PAD_DOWN), (None, 1));
    assert_eq!(press(&mut l, PAD_DOWN), (None, 0));
    // The frame under, then the languages from the last, the hint's left part, the heading.
    assert_eq!(
        rows(&l),
        [
            (FRAME_IMAGE, 0, [0x80; 3]),
            (LANGUAGE_IMAGE, 26, [128; 3]),
            (LANGUAGE_IMAGE, 0, [32; 3]),
            (LANGUAGE_IMAGE, -26, [32; 3]),
            (HINT_IMAGES[0], 104, [0x80; 3]),
            (2, -104, [0x80; 3]),
        ]
    );
    let hint = l.images()[usize::from(HINT_IMAGES[0])].width as i32;
    assert_eq!(l.drawn[4].w, Some(hint / 2 + 6));
    assert_eq!(l.drawn[1].blend, Blend::Subtract);
    assert_eq!(press(&mut l, PAD_UP), (None, 1));
    assert_eq!(press(&mut l, PAD_CROSS), (Some(1), 1));
}

#[test]
fn the_hub_s_last_item_is_the_language_only_with_languages() {
    if crate::data::tests::no_data() {
        return;
    }
    if crate::data::tests::edition().japan() {
        return;
    }
    let mut o = options(&Save::default());
    // To the last from the first column's last and down from it.
    for pad in [PAD_DOWN, PAD_DOWN, PAD_RIGHT, PAD_DOWN, PAD_CROSS] {
        press(&mut o, pad);
    }
    slide_out(&mut o);
    o.field(0);
    let last = match o.languages.len() {
        1 => Choice::AutoSave,
        _ => Choice::Language,
    };
    assert_eq!(o.page, Page::Choice(last));
}

#[test]
fn the_language_turns_the_images_and_triangle_goes_back_with_the_save() {
    if crate::data::tests::no_data() {
        return;
    }
    if crate::data::tests::edition().japan() {
        return;
    }
    let mut o = options(&Save::default());
    if o.languages.len() == 1 {
        return;
    }
    press(&mut o, PAD_RIGHT);
    press(&mut o, PAD_DOWN);
    press(&mut o, PAD_DOWN);
    press(&mut o, PAD_CROSS);
    slide_out(&mut o);
    o.field(0);
    assert_eq!(o.page, Page::Choice(Choice::Language));
    for _ in 0..12 {
        o.field(0);
    }
    assert_eq!(o.choice_y, [-28, 0, 28]);
    press(&mut o, PAD_DOWN);
    press(&mut o, PAD_CROSS);
    assert_eq!(o.images()[3].width, 104);
    slide_out(&mut o);
    o.field(0);
    assert_eq!((o.page, o.save.language), (Page::Main, 1));
    assert_eq!(o.images()[3].width, 152);
    // The French bank in the sound, the English one back in its place.
    assert!(o.sound.bank.tone(sound::SE_MENU_OK).is_some());
    assert!(o.languages[1].1.tone(sound::SE_MENU_OK).is_none());
    assert!(o.languages[0].1.tone(sound::SE_MENU_OK).is_some());
    for _ in 0..12 {
        o.field(0);
    }
    // △: the fade and the slide out, the save once the items are out.
    o.field(PAD_TRIANGLE);
    assert_eq!((o.state, o.level), (State::FadeOut, 9));
    for _ in 0..12 {
        assert_eq!(o.field(0), None);
    }
    assert_eq!((o.state, o.level), (State::FadeOut, 117));
    let save = o.field(0).unwrap();
    assert_eq!(save.language, 1);
}
