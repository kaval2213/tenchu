//! Before a stage: SLES at launch (the warning fading in and out, then its movies), MENU's language
//! select without a save file, then MENU's loop: a movie of the demos, the title, the next movie
//! once the title times out; Start on the title — the character select, back to the title from it;
//! its pick — the stage select, back to the character select from it. The title's training — the
//! character select, then the training's movie with its script. The title's options — their hub,
//! then the title. After yamijou: ENDING's movies (Japan's without scripts), its results, the auto
//! save, then the title or yamijou again. Japan's launch: the memory card's check, the logos, its
//! movies, then its title; its timeout — `OPEN03.STR` again; its start — the character select, then
//! the stage select (back — to the character select), its training — the character select alone.

use std::collections::VecDeque;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};

use engine::boot::{Boot, WARNING_HEIGHT, WARNING_WIDTH};
use engine::card::{self, Card, ClearSave};
use engine::data::Data;
use engine::edition::Video;
use engine::glam::Vec2;
use engine::menu::{self, CharSelect};
use engine::movie::{Player, Script};
use engine::options::{self, LangSelect, Options};
use engine::rand::Rand;
use engine::results::{self, Next, Screen};
use engine::save::Save;
use engine::sound::Sound;
use engine::stage::Stage;
use engine::stage_select::{self, StageSelect};
use engine::title::jp::{self, Logos};
use engine::title::{Pick, Title};

use crate::render::{
    Billboard, Blend, CANVAS_WIDTH, Draw, Frame, ModelId, PROJECTION_H, Quad, Renderer, Sort,
    TextureId, corners, texel,
};
use crate::scene::{self, Images};

/// A movie and its `last`, `[PAL, NTSC]` ([`Video::of`]).
type Movie = (&'static str, [u32; 2]);
/// SLES's movies.
const MOVIES: [Movie; 2] = [("ACT_US1.STR", [231, 210]), ("SME.STR", [162, 295])];
const OPEN06: Movie = ("OPEN06.STR", [0x800, 0x72b]);
const DEMO1: Movie = ("DEMO1.STR", [498, 445]);
const DEMO2: Movie = ("DEMO2.STR", [498, 445]);
const DEMO3: Movie = ("DEMO3.STR", [498, 445]);
/// Japan's after its logos, to frames 120 and 1835.
const JP_MOVIES: [Movie; 2] = [("ACQUIRE.STR", [120; 2]), ("OPEN03.STR", [1835; 2])];
/// MENU's demos, round and round: one before each title, but the first after a stage.
const DEMOS: [Movie; 9] = [
    OPEN06, DEMO1, DEMO2, OPEN06, DEMO3, DEMO1, OPEN06, DEMO2, DEMO3,
];
/// The rows of a movie's frame on screen, from the canvas's top; PAL's as the stage's (both shown
/// from row 15), NTSC's the whole screen.
const MOVIE_ROWS: [f32; 2] = [255.0, 240.0];
/// View z of the character select's background: behind the models, which the depth test keeps in
/// front of it.
const BACKGROUND_Z: f32 = 100_000.0;

/// What `Intro` starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// At launch, with the save's flags clear: the warning and the movies, the launch's screen,
    /// then the first demo.
    Launch(Launch),
    /// Back from a stage: the title.
    Title,
    /// ENDING after yamijou: the character's movie, the one of both, then the results; with the
    /// game's `rand` seed.
    Ending(u32),
}

/// What a launch shows after its movies, before the first demo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launch {
    /// The save file read: nothing.
    Read,
    /// No save file: the language select.
    New,
    /// The save file does not read: the memory card's message, then the language select.
    Broken,
}

enum Shown {
    Warning {
        texture: TextureId,
        /// Since it appeared.
        ticks: u64,
    },
    Movie {
        player: Box<Player>,
        then: Then,
    },
    Language(Box<LangSelect>),
    /// Japan's memory card's check, then its logos.
    Check(Box<card::Check>),
    Logos(Box<Logos>),
    /// The launch's.
    Card(Box<Card>),
    Results(Box<dyn Screen<Pick = Next>>),
    /// The ending's auto save, then its results' `pick`.
    Saving {
        saving: Box<dyn Screen<Pick = ()>>,
        pick: Next,
    },
    Title(Box<Title>),
    JpTitle(Box<jp::Title>),
    CharSelect {
        select: Box<CharSelect>,
        /// The training's: its movie follows.
        training: bool,
    },
    JpCharSelect {
        select: Box<menu::jp::CharSelect>,
        /// The title's training: no stage select.
        training: bool,
    },
    StageSelect(Box<StageSelect>),
    JpStageSelect(Box<stage_select::jp::StageSelect>),
    Options(Box<Options>),
    JpOptions(Box<options::jp::Options>),
}

/// What follows a movie.
#[derive(Clone, Copy)]
enum Then {
    /// The next of `Intro::movies`, else the launch's screen or the title.
    Next,
    /// `Pick::Training`.
    Training,
    /// ENDING's movie of both, after the character's.
    Both,
    /// ENDING's results.
    Results,
}

impl Shown {
    fn movie(player: Player, then: Then) -> Self {
        Self::Movie {
            player: Box::new(player),
            then,
        }
    }

    fn char_select(data: &Data, save: &Save, training: bool) -> io::Result<Self> {
        let select = Box::new(CharSelect::new(data, save)?);
        Ok(Self::CharSelect { select, training })
    }

    fn jp_char_select(data: &Data, save: &Save, held: u16, training: bool) -> io::Result<Self> {
        let select = Box::new(menu::jp::CharSelect::new(data, save, held)?);
        Ok(Self::JpCharSelect { select, training })
    }

    /// The edition's title, with the buttons `held` at its start.
    fn title(data: &Data, save: &Save, held: u16) -> io::Result<Self> {
        Ok(match data.edition().japan() {
            true => Self::JpTitle(Box::new(jp::Title::new(data, save, held)?)),
            false => Self::Title(Box::new(Title::new(data, save)?)),
        })
    }

    fn sound(&mut self) -> Option<&mut Sound> {
        match self {
            Self::Warning { .. } => None,
            Self::Movie { player, .. } => Some(player.sound()),
            Self::Language(select) => Some(select.sound()),
            Self::Check(check) => Some(check.sound()),
            Self::Logos(logos) => Some(logos.sound()),
            Self::Card(card) => Some(card.sound()),
            Self::Results(results) => Some(results.sound()),
            Self::Saving { saving, .. } => Some(saving.sound()),
            Self::Title(title) => Some(title.sound()),
            Self::JpTitle(title) => Some(title.sound()),
            Self::CharSelect { select, .. } => Some(select.sound()),
            Self::JpCharSelect { select, .. } => Some(select.sound()),
            Self::StageSelect(select) => Some(select.sound()),
            Self::JpStageSelect(select) => Some(select.sound()),
            Self::Options(options) => Some(options.sound()),
            Self::JpOptions(options) => Some(options.sound()),
        }
    }
}

pub struct Intro {
    video: Video,
    shown: Shown,
    /// To play before the next title.
    movies: VecDeque<Movie>,
    /// Of `DEMOS`, after the title's timeout.
    demo: usize,
    /// What shows once the movies end: the launch's screen, then the first demo.
    launch: Option<Launch>,
    save_path: PathBuf,
    /// Japan's sound test's numbers: from the logos on, not from each visit of the options.
    sound_test: [usize; 2],
    /// The movies' frames' texture, once the first came, and the number of the frame in it.
    picture: Option<(TextureId, Option<u32>)>,
    /// The subtitles' font, once a movie with a script came.
    font: Option<TextureId>,
    /// The language select's, the memory card's or the results' images, once uploaded.
    screen_images: Option<Images>,
    /// The title's images, once the first title showed: the next titles rewrite them; USA's wheel
    /// and its shadow.
    images: Option<(Images, Vec<ModelId>)>,
    /// The character select's images, likewise, and its models: Rikimaru, Ayame, then
    /// `CharSelect::weapons`; Japan's likewise.
    select: Option<(Images, Vec<ModelId>)>,
    /// The stage select's images, likewise.
    stages: Option<Images>,
    /// The options' images and the language they are of; the memory card's in their hub, likewise.
    options: Option<(usize, Images)>,
    card: Option<(usize, Images)>,
    /// A new title, character or stage select since the last `upload`: all its images to rewrite.
    fresh: bool,
    /// ENDING's, from the game's.
    rand: Rand,
}

impl Intro {
    /// `data` — the game data directory, `save_path` — the save file's.
    pub fn new(
        data: &Data,
        save_path: &Path,
        save: &Save,
        start: Start,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> io::Result<Self> {
        let (shown, movies, demo, launch) = match start {
            Start::Launch(launch) if data.edition().japan() => {
                let shown = match launch {
                    Launch::Broken => Shown::Check(Box::new(card::Check::new(data)?)),
                    Launch::Read | Launch::New => Shown::Logos(Box::new(Logos::new(data, 0)?)),
                };
                (shown, VecDeque::from(JP_MOVIES), 0, None)
            }
            Start::Launch(launch) => {
                let mut movies = VecDeque::from(MOVIES);
                if launch == Launch::Read {
                    movies.push_back(DEMOS[0]);
                }
                let launch = (launch != Launch::Read).then_some(launch);
                let shown = match Boot::new(&mut data.vol()?)? {
                    Some(boot) => {
                        let warning = &boot.warning;
                        let texture =
                            renderer.texture(device, queue, WARNING_WIDTH, WARNING_HEIGHT, warning);
                        Shown::Warning { texture, ticks: 0 }
                    }
                    None => Shown::movie(play(data, movies.pop_front().unwrap())?, Then::Next),
                };
                (shown, movies, 1, launch)
            }
            Start::Title => (Shown::title(data, save, 0)?, VecDeque::new(), 0, None),
            Start::Ending(_) => (
                Shown::movie(Player::ending(data, save, false)?, Then::Both),
                VecDeque::new(),
                0,
                None,
            ),
        };
        Ok(Self {
            video: data.edition().video(),
            shown,
            movies,
            demo,
            launch,
            save_path: save_path.to_owned(),
            sound_test: [0; 2],
            picture: None,
            font: None,
            screen_images: None,
            images: None,
            select: None,
            stages: None,
            options: None,
            card: None,
            // Nothing uploaded yet: the first upload writes all.
            fresh: false,
            rand: Rand {
                seed: match start {
                    Start::Ending(seed) => seed,
                    _ => 0,
                },
            },
        })
    }

    /// A tick with the buttons `held`: the title's pick, never `Pick::Timeout` or `Pick::Options`;
    /// `Pick::Start` once the character and the stage select put their picks in `save`,
    /// `Pick::Training` once the training's movie ended (Japan's has none).
    pub fn tick(
        &mut self,
        data: &Data,
        save: &mut Save,
        held: u16,
        renderer: &mut Renderer,
    ) -> io::Result<Option<Pick>> {
        match &mut self.shown {
            Shown::Warning { ticks, .. } => {
                if Boot::fade(*ticks as f32).is_some() {
                    *ticks += 1;
                    return Ok(None);
                }
            }
            Shown::Movie { player, then } => {
                if !player.frame(held)? {
                    return Ok(None);
                }
                match *then {
                    Then::Next => {}
                    Then::Training => return Ok(Some(Pick::Training)),
                    Then::Both => {
                        let both = Shown::movie(Player::ending(data, save, true)?, Then::Results);
                        self.show(renderer, both);
                        return Ok(None);
                    }
                    Then::Results => {
                        let results = results::ending(data, save, held)?;
                        self.show(renderer, Shown::Results(results));
                        return Ok(None);
                    }
                }
            }
            Shown::Check(check) => {
                if check.frame(held).is_some() {
                    self.show(renderer, Shown::Logos(Box::new(Logos::new(data, held)?)));
                }
                return Ok(None);
            }
            Shown::Logos(logos) => {
                if logos.frame(held).is_none() {
                    return Ok(None);
                }
            }
            Shown::Language(select) => {
                let Some(language) = select.frame(held) else {
                    return Ok(None);
                };
                save.language = language;
                self.movies.push_back(DEMOS[0]);
            }
            Shown::Card(card) => {
                if card.frame(held).is_none() {
                    return Ok(None);
                }
                *save = card.save().clone();
                self.launch = Some(Launch::New);
            }
            Shown::Results(results) => {
                let Some(pick) = results.frame(held) else {
                    return Ok(None);
                };
                save.after_ending(data.edition(), &mut self.rand);
                if !save.auto_save {
                    return self.ending_pick(data, save, pick, renderer);
                }
                let saving: Box<dyn Screen<Pick = ()>> = match data.edition().japan() {
                    true => Box::new(ClearSave::new(data, &self.save_path, save)?),
                    false => {
                        // The ending's clear save, with MENU's bank.
                        let mut card = Card::new(data, &self.save_path, save, card::Mode::Save)?;
                        let vol = &mut data.vol()?;
                        card.sound().bank = engine::sound::menu_bank(vol, save.language)?;
                        Box::new(card)
                    }
                };
                self.show(renderer, Shown::Saving { saving, pick });
                return Ok(None);
            }
            Shown::Saving { saving, pick } => {
                if saving.frame(held).is_none() {
                    return Ok(None);
                }
                let pick = *pick;
                return self.ending_pick(data, save, pick, renderer);
            }
            Shown::Title(title) => match title.frame(held) {
                None => return Ok(None),
                Some(Pick::Timeout) => {
                    self.movies.push_back(DEMOS[self.demo]);
                    self.demo = (self.demo + 1) % DEMOS.len();
                }
                Some(pick @ (Pick::Start | Pick::Training)) => {
                    let select = Shown::char_select(data, save, pick == Pick::Training)?;
                    self.show(renderer, select);
                    return Ok(None);
                }
                Some(Pick::Options) => {
                    let options = Options::new(data, &self.save_path, save)?;
                    self.show(renderer, Shown::Options(Box::new(options)));
                    return Ok(None);
                }
            },
            Shown::JpTitle(title) => match title.frame(held) {
                None => return Ok(None),
                // `OPEN03.STR`, then the title.
                Some(Pick::Timeout) => self.movies.push_back(JP_MOVIES[1]),
                Some(Pick::Options) => {
                    let options = options::jp::Options::new(
                        data,
                        &self.save_path,
                        save,
                        held,
                        self.sound_test,
                    )?;
                    self.show(renderer, Shown::JpOptions(Box::new(options)));
                    return Ok(None);
                }
                Some(pick @ (Pick::Start | Pick::Training)) => {
                    let select = Shown::jp_char_select(data, save, held, pick == Pick::Training)?;
                    self.show(renderer, select);
                    return Ok(None);
                }
            },
            Shown::JpCharSelect { select, training } => match select.frame(held) {
                None => return Ok(None),
                Some(Some(chara)) if *training => {
                    save.chara = chara;
                    save.stage = Stage::Tanren;
                    return Ok(Some(Pick::Training));
                }
                Some(Some(chara)) => {
                    save.chara = chara;
                    let select = stage_select::jp::StageSelect::new(data, save, held)?;
                    self.show(renderer, Shown::JpStageSelect(Box::new(select)));
                    return Ok(None);
                }
                Some(None) => {}
            },
            Shown::JpStageSelect(select) => match select.frame(held) {
                None => return Ok(None),
                Some(Some(stage)) => {
                    save.stage = stage;
                    return Ok(Some(Pick::Start));
                }
                Some(None) => {
                    let select = Shown::jp_char_select(data, save, held, false)?;
                    self.show(renderer, select);
                    return Ok(None);
                }
            },
            Shown::CharSelect { select, training } => match select.frame(held) {
                None => return Ok(None),
                Some(Some(chara)) if *training => {
                    save.chara = chara;
                    save.layout = Some(0);
                    save.stage = Stage::Tanren;
                    let movie = Player::training(data, save.language)?;
                    self.show(renderer, Shown::movie(movie, Then::Training));
                    return Ok(None);
                }
                Some(Some(chara)) => {
                    save.chara = chara;
                    let select = Shown::StageSelect(Box::new(StageSelect::new(data, save)?));
                    self.show(renderer, select);
                    return Ok(None);
                }
                // Back: the title, no movie.
                Some(None) => {}
            },
            Shown::StageSelect(select) => {
                let Some(pick) = select.frame(held) else {
                    return Ok(None);
                };
                *save = pick.save;
                if !pick.back {
                    return Ok(Some(Pick::Start));
                }
                let select = Shown::char_select(data, save, false)?;
                self.show(renderer, select);
                return Ok(None);
            }
            Shown::Options(options) => {
                let Some(pick) = options.frame(held) else {
                    return Ok(None);
                };
                // Images differ in size between the languages: `write` cannot take them.
                if pick.language != save.language {
                    self.free_menus(renderer);
                }
                *save = pick;
            }
            Shown::JpOptions(options) => match options.frame(held) {
                None => return Ok(None),
                Some(pick) => {
                    *save = pick;
                    self.sound_test = options.numbers();
                }
            },
        }
        let next = match self.movies.pop_front() {
            Some(movie) => Shown::movie(play(data, movie)?, Then::Next),
            None => match self.launch.take() {
                // USA's boot has no language select: the first demo.
                Some(Launch::New) if data.edition().languages() == 1 => {
                    Shown::movie(play(data, DEMOS[0])?, Then::Next)
                }
                Some(Launch::New) => Shown::Language(Box::new(LangSelect::new(data)?)),
                Some(Launch::Broken) => {
                    let mut card = Card::new(data, &self.save_path, save, card::Mode::Boot)?;
                    // MENU's bank in English, as the save is before the boot reads the card.
                    let vol = &mut data.vol()?;
                    card.sound().bank = engine::sound::menu_bank(vol, 0)?;
                    Shown::Card(Box::new(card))
                }
                Some(Launch::Read) | None => Shown::title(data, save, held)?,
            },
        };
        self.show(renderer, next);
        Ok(None)
    }

    /// ENDING's end: Start — yamijou again without the briefing, × — the title.
    fn ending_pick(
        &mut self,
        data: &Data,
        save: &mut Save,
        pick: Next,
        renderer: &mut Renderer,
    ) -> io::Result<Option<Pick>> {
        save.after_pick(data.edition(), pick);
        if pick == Next::Retry {
            return Ok(Some(Pick::Start));
        }
        self.show(renderer, Shown::title(data, save, 0)?);
        Ok(None)
    }

    /// Everything on the GPU: the warning, the movies' texture, all the screens' images and models.
    pub fn free(mut self, renderer: &mut Renderer) {
        self.free_menus(renderer);
        self.free_shown(renderer);
        for texture in [self.picture.map(|(texture, _)| texture), self.font]
            .into_iter()
            .flatten()
        {
            renderer.free_texture(texture);
        }
        for (_, images) in [&self.options, &self.card].into_iter().flatten() {
            scene::free(renderer, images);
        }
    }

    /// The title's, the character and the stage select's: their next show uploads them again.
    fn free_menus(&mut self, renderer: &mut Renderer) {
        if let Some(images) = self.stages.take() {
            scene::free(renderer, &images);
        }
        for (images, models) in [self.images.take(), self.select.take()].iter().flatten() {
            scene::free(renderer, images);
            renderer.free_models(models);
        }
    }

    /// The shown screen's own: the warning or the screen's images.
    fn free_shown(&mut self, renderer: &mut Renderer) {
        if let Shown::Warning { texture, .. } = self.shown {
            renderer.free_texture(texture);
        }
        if let Some(images) = self.screen_images.take() {
            scene::free(renderer, &images);
        }
    }

    fn show(&mut self, renderer: &mut Renderer, mut next: Shown) {
        self.free_shown(renderer);
        // The ended one stops its XA and mutes before the next one's sound.
        if let (Some(ended), Some(sound)) = (self.shown.sound(), next.sound()) {
            sound.commands.splice(0..0, ended.commands.drain(..));
        }
        // A new movie's first frame is written even at the number of the last one shown.
        if let Shown::Movie { .. } = next
            && let Some((_, shown)) = &mut self.picture
        {
            *shown = None;
        }
        self.fresh = matches!(
            next,
            Shown::Title(_) | Shown::CharSelect { .. } | Shown::StageSelect(_)
        );
        self.shown = next;
    }

    pub fn sound(&mut self) -> Option<&mut Sound> {
        self.shown.sound()
    }

    /// `Screen::backs` of the screen shown.
    pub fn backs(&self) -> bool {
        match &self.shown {
            Shown::Card(card) => card.backs(),
            Shown::Results(results) => results.backs(),
            Shown::Saving { saving, .. } => saving.backs(),
            Shown::CharSelect { select, .. } => select.backs(),
            Shown::StageSelect(select) => select.backs(),
            Shown::Options(options) => options.backs(),
            Shown::Warning { .. }
            | Shown::Movie { .. }
            | Shown::Language(_)
            | Shown::Check(_)
            | Shown::Logos(_)
            | Shown::Title(_)
            | Shown::JpTitle(_)
            | Shown::JpCharSelect { .. }
            | Shown::JpStageSelect(_)
            | Shown::JpOptions(_) => false,
        }
    }

    /// The movie's new frame or the title's new palettes into their textures.
    pub fn upload(&mut self, renderer: &mut Renderer, device: &wgpu::Device, queue: &wgpu::Queue) {
        match &mut self.shown {
            Shown::Warning { .. } => {}
            Shown::Movie { player, .. } => {
                if let Some(script) = player.script()
                    && self.font.is_none()
                {
                    let image = &script.font.image;
                    let size = (image.width, image.height);
                    self.font =
                        Some(renderer.texture(device, queue, size.0, size.1, &image.rgba()));
                }
                let Some(frame) = player.picture() else {
                    return;
                };
                match &mut self.picture {
                    None => {
                        let texture =
                            renderer.picture(device, queue, frame.width, frame.height, &frame.rgba);
                        self.picture = Some((texture, Some(frame.number)));
                    }
                    Some((texture, shown)) if *shown != Some(frame.number) => {
                        renderer.write(queue, *texture, &frame.rgba);
                        *shown = Some(frame.number);
                    }
                    Some(_) => {}
                }
            }
            Shown::Language(select) => {
                (self.screen_images).get_or_insert_with(|| {
                    scene::pictures(renderer, device, queue, select.images())
                });
            }
            Shown::Card(card) => {
                (self.screen_images)
                    .get_or_insert_with(|| scene::pictures(renderer, device, queue, card.images()));
            }
            Shown::Saving { saving, .. } => {
                (self.screen_images).get_or_insert_with(|| {
                    scene::pictures(renderer, device, queue, saving.images())
                });
            }
            Shown::Check(check) => {
                (self.screen_images).get_or_insert_with(|| {
                    scene::pictures(renderer, device, queue, check.images())
                });
            }
            Shown::Logos(logos) => {
                (self.screen_images).get_or_insert_with(|| {
                    scene::pictures(renderer, device, queue, logos.images())
                });
            }
            Shown::Results(results) => {
                (self.screen_images).get_or_insert_with(|| {
                    scene::pictures(renderer, device, queue, results.images())
                });
            }
            Shown::JpTitle(title) => {
                (self.screen_images).get_or_insert_with(|| {
                    scene::pictures(renderer, device, queue, title.images())
                });
            }
            Shown::JpOptions(options) => {
                (self.screen_images).get_or_insert_with(|| {
                    scene::pictures(renderer, device, queue, options.images())
                });
            }
            Shown::JpStageSelect(select) => {
                (self.screen_images).get_or_insert_with(|| {
                    scene::pictures(renderer, device, queue, select.images())
                });
            }
            Shown::Title(title) => {
                let repainted = title.repainted();
                let all = mem::take(&mut self.fresh);
                let Some((images, _)) = &self.images else {
                    let models = title.wheel().map_or_else(Vec::new, |wheel| {
                        let meshes = wheel.meshes.iter().map(|mesh| vec![mesh]);
                        renderer.models(device, queue, &wheel.textures, meshes)
                    });
                    let images = scene::pictures(renderer, device, queue, title.images());
                    self.images = Some((images, models));
                    return;
                };
                let rewritten: Vec<usize> = match all {
                    true => (0..images.len()).collect(),
                    false => repainted.into_iter().map(usize::from).collect(),
                };
                for i in rewritten {
                    renderer.write(queue, images[i].0, &title.images()[i].rgba());
                }
            }
            Shown::CharSelect { select, .. } => {
                let all = mem::take(&mut self.fresh);
                let Some((images, _)) = &self.select else {
                    let models =
                        player_models(renderer, device, queue, &select.players, &select.weapons);
                    let images = scene::pictures(renderer, device, queue, select.images());
                    self.select = Some((images, models));
                    return;
                };
                // The language's images; the models are the same in every one.
                if all {
                    rewrite(renderer, queue, images, select.images());
                }
            }
            // The same images and models at every show.
            Shown::JpCharSelect { select, .. } => {
                if self.select.is_none() {
                    let models =
                        player_models(renderer, device, queue, &select.players, &select.weapons);
                    let images = scene::pictures(renderer, device, queue, select.images());
                    self.select = Some((images, models));
                }
            }
            Shown::StageSelect(select) => {
                let all = mem::take(&mut self.fresh);
                let Some(images) = &self.stages else {
                    self.stages = Some(scene::pictures(renderer, device, queue, select.images()));
                    return;
                };
                if all {
                    rewrite(renderer, queue, images, select.images());
                }
            }
            // Never repainted: new images only at another language.
            Shown::Options(options) => {
                let language = options.language();
                refresh(
                    renderer,
                    device,
                    queue,
                    &mut self.options,
                    language,
                    options.images(),
                );
                if let Some(card) = options.card() {
                    refresh(
                        renderer,
                        device,
                        queue,
                        &mut self.card,
                        language,
                        card.images(),
                    );
                }
            }
        }
    }

    /// `alpha` of the way from the previous tick to the current one, on the edition's `canvas`;
    /// black between the screens.
    pub fn frame(&self, alpha: f32, canvas: Vec2) -> Frame {
        let quads = match &self.shown {
            Shown::Warning { texture, ticks } => {
                let time = (*ticks as f32 - 1.0 + alpha).max(0.0);
                Boot::fade(time).map_or_else(Vec::new, |fade| warning_quads(fade, *texture, canvas))
            }
            Shown::Movie { player, .. } => match (player.picture(), self.picture) {
                (Some(frame), Some((texture, _))) => {
                    let rows = self.video.of(MOVIE_ROWS);
                    let picture = Quad {
                        texture,
                        corners: corners([0.0, 0.0, CANVAS_WIDTH, rows]),
                        uv: [0.0, 0.0, 1.0, rows / frame.height as f32],
                        colors: [[1.0; 3]; 4],
                        blend: Blend::Opaque,
                    };
                    let subtitle = (player.script().zip(self.font)).and_then(|(script, font)| {
                        script
                            .subtitle()
                            .map(|line| subtitle_quads(script, font, line))
                    });
                    [picture]
                        .into_iter()
                        .chain(subtitle.into_iter().flatten())
                        .collect()
                }
                _ => Vec::new(),
            },
            Shown::Language(select) => {
                return uploaded(select.as_ref(), &self.screen_images, canvas);
            }
            Shown::Card(card) => {
                return uploaded(card.as_ref(), &self.screen_images, canvas);
            }
            Shown::Saving { saving, .. } => {
                return uploaded(saving.as_ref(), &self.screen_images, canvas);
            }
            Shown::Check(check) => {
                return uploaded(check.as_ref(), &self.screen_images, canvas);
            }
            Shown::Logos(logos) => {
                return uploaded(logos.as_ref(), &self.screen_images, canvas);
            }
            Shown::Results(results) => {
                return uploaded(results.as_ref(), &self.screen_images, canvas);
            }
            Shown::JpTitle(title) => {
                return uploaded(title.as_ref(), &self.screen_images, canvas);
            }
            Shown::JpOptions(options) => {
                return uploaded(options.as_ref(), &self.screen_images, canvas);
            }
            Shown::JpStageSelect(select) => {
                return uploaded(select.as_ref(), &self.screen_images, canvas);
            }
            Shown::Title(title) => {
                return (self.images.as_ref()).map_or_else(Frame::default, |(images, models)| {
                    title_frame(title, images, models, canvas)
                });
            }
            Shown::CharSelect { select, .. } => {
                return (self.select.as_ref()).map_or_else(Frame::default, |(images, models)| {
                    select_frame(select, images, models, alpha, canvas)
                });
            }
            Shown::JpCharSelect { select, .. } => {
                return (self.select.as_ref()).map_or_else(Frame::default, |(images, models)| {
                    jp_select_frame(select, images, models, alpha, canvas)
                });
            }
            Shown::StageSelect(select) => return uploaded(select.as_ref(), &self.stages, canvas),
            Shown::Options(options) => {
                let Some((_, images)) = &self.options else {
                    return Frame::default();
                };
                let mut frame = scene::screen_frame(options.as_ref(), images, canvas);
                if let (Some(card), Some((_, images))) = (options.card(), &self.card) {
                    frame
                        .quads
                        .extend(scene::screen_frame(card, images, canvas).quads);
                }
                return frame;
            }
        };
        Frame {
            quads,
            ..Frame::default()
        }
    }
}

/// `line`, centred at the bottom of the movie, as the original prints a movie's subtitles.
fn subtitle_quads(script: &Script, texture: TextureId, line: &[u8]) -> Vec<Quad> {
    let (font, y) = (&script.font, script.y);
    let x = engine::movie::SUBTITLE_X - font.width(line) / 2;
    Quad::text(font, texture, x, y, line)
}

/// The warning (640 wide over the 320 canvas, in the middle of its lines: PAL's 8 rows of border
/// above and below) and the fade over it.
fn warning_quads(fade: f32, warning: TextureId, canvas: Vec2) -> Vec<Quad> {
    let border = (canvas.y - WARNING_HEIGHT as f32) / 2.0;
    vec![
        Quad::image(
            warning,
            [0.0, border, canvas.x, canvas.y - border],
            [[1.0; 3]; 4],
        ),
        Quad::fill([0.0, 0.0, canvas.x, canvas.y], [fade; 3], Blend::Subtract),
    ]
}

/// `shown` over `images`, black until they are uploaded.
fn play(data: &Data, (name, last): Movie) -> io::Result<Player> {
    Player::new(data, name, data.edition().video().of(last))
}

fn uploaded<S: Screen + ?Sized>(shown: &S, images: &Option<Images>, canvas: Vec2) -> Frame {
    (images.as_ref()).map_or_else(Frame::default, |images| {
        scene::screen_frame(shown, images, canvas)
    })
}

/// `cached` — `tims` of `language`, uploaded again at another one.
fn refresh(
    renderer: &mut Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cached: &mut Option<(usize, Images)>,
    language: usize,
    tims: &[engine::tim::Tim],
) {
    if cached.as_ref().is_some_and(|(shown, _)| *shown == language) {
        return;
    }
    if let Some((_, images)) = cached.take() {
        scene::free(renderer, &images);
    }
    *cached = Some((language, scene::pictures(renderer, device, queue, tims)));
}

/// All of `images` from `tims`.
fn rewrite(renderer: &Renderer, queue: &wgpu::Queue, images: &Images, tims: &[engine::tim::Tim]) {
    for (image, tim) in images.iter().zip(tims) {
        renderer.write(queue, image.0, &tim.rgba());
    }
}

/// The title's quads; with USA's wheel open, the patches and the sprites behind it far behind the
/// models.
fn title_frame(title: &Title, images: &Images, models: &[ModelId], canvas: Vec2) -> Frame {
    let parts = title.wheel_parts();
    if parts.is_empty() {
        return scene::screen_frame(title, images, canvas);
    }
    let behind = title.behind_wheel();
    let far = |corners: [Vec2; 4]| {
        corners.map(|c| (c * BACKGROUND_Z / PROJECTION_H).extend(BACKGROUND_Z))
    };
    let patches = title.patches().into_iter().map(|patch| Billboard {
        texture: images[usize::from(patch.image)].0,
        corners: far(patch.corners),
        uv: patch.uv,
        colors: [[1.0; 3]; 4],
        blend: Blend::Opaque,
    });
    let sprites = title.sprites();
    let behind_sprites = sprites[..behind].iter().map(|s| far_sprite(s, images));
    Frame {
        models: (parts.into_iter())
            .map(|(mesh, part)| Draw {
                model: models[mesh],
                parts: vec![part],
                sort: Sort::Other,
            })
            .collect(),
        sprites: patches.chain(behind_sprites).collect(),
        quads: scene::over_patches(title, images, canvas)
            .skip(behind)
            .collect(),
        ..Frame::default()
    }
}

/// The background far behind the models, the models with their weapons `alpha` of the way from the
/// previous tick to the last one, then the sprites and the fade over them.
fn select_frame(
    select: &CharSelect,
    images: &Images,
    models: &[ModelId],
    alpha: f32,
    canvas: Vec2,
) -> Frame {
    let view = CharSelect::view();
    let parts = select.parts(alpha);
    let bodies = (models.iter().zip(&parts)).map(|(&model, parts)| Draw {
        model,
        parts: parts.iter().map(|&part| view * part).collect(),
        sort: Sort::Other,
    });
    let weapons = (select.weapon_parts(alpha).into_iter()).map(|(weapon, world)| Draw {
        model: models[2 + weapon],
        parts: vec![view * world],
        sort: Sort::Other,
    });
    // At `BACKGROUND_Z` a canvas pixel from the middle is `BACKGROUND_Z / PROJECTION_H` across.
    let sprites = (select.patches().into_iter())
        .map(|patch| Billboard {
            texture: images[usize::from(patch.image)].0,
            corners: patch
                .corners
                .map(|c| (c * BACKGROUND_Z / PROJECTION_H).extend(BACKGROUND_Z)),
            uv: patch.uv,
            colors: [[1.0; 3]; 4],
            blend: Blend::Opaque,
        })
        .collect();
    Frame {
        models: bodies.chain(weapons).collect(),
        sprites,
        quads: scene::over_patches(select, images, canvas).collect(),
        ..Frame::default()
    }
}

/// `s` far behind the models.
fn far_sprite(s: &engine::hud::Sprite, images: &Images) -> Billboard {
    let (texture, size) = images[usize::from(s.image)];
    let (corners, uv) = s.corners(size);
    Billboard {
        texture,
        corners: corners.map(|c| (c * BACKGROUND_Z / PROJECTION_H).extend(BACKGROUND_Z)),
        uv,
        colors: [s.color.map(texel); 4],
        blend: s.blend,
    }
}

/// Rikimaru, Ayame, then `weapons`.
fn player_models(
    renderer: &mut Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    players: &menu::Players,
    weapons: &[engine::tmd::Mesh],
) -> Vec<ModelId> {
    let bodies = (players.models.iter()).map(|model| {
        model
            .parts
            .iter()
            .map(|part| &part.mesh)
            .collect::<Vec<_>>()
    });
    let weapons = weapons.iter().map(|mesh| vec![mesh]);
    renderer.models(device, queue, &players.textures, bodies.chain(weapons))
}

/// Japan's: the floor's light far behind the models, the models with their weapons `alpha` of the
/// way from the previous tick to the last one, then the sprites.
fn jp_select_frame(
    select: &menu::jp::CharSelect,
    images: &Images,
    models: &[ModelId],
    alpha: f32,
    canvas: Vec2,
) -> Frame {
    let view = menu::jp::CharSelect::view();
    let parts = select.parts(alpha);
    let bodies = (models.iter().zip(&parts)).map(|(&model, parts)| Draw {
        model,
        parts: parts.iter().map(|&part| view * part).collect(),
        sort: Sort::Other,
    });
    let weapons = (select.weapon_parts(alpha).into_iter()).map(|(weapon, world)| Draw {
        model: models[2 + weapon],
        parts: vec![view * world],
        sort: Sort::Other,
    });
    Frame {
        models: bodies.chain(weapons).collect(),
        sprites: select
            .behind()
            .iter()
            .map(|s| far_sprite(s, images))
            .collect(),
        quads: scene::over_patches(select, images, canvas).collect(),
        ..Frame::default()
    }
}
