//! Game data and logic, independent of window, input devices and GPU.

pub mod area;
pub mod boot;
pub mod briefing;
pub mod cad;
pub mod camera;
pub mod card;
mod clock;
pub mod collision;
pub mod data;
pub mod disc;
pub mod edition;
pub mod effect;
pub mod event;
pub mod exe;
pub mod font;
pub mod game_over;
pub mod hud;
pub mod human;
mod import;
pub mod item_select;
pub mod kanji;
pub mod loading;
pub mod menu;
pub mod misc;
pub mod model;
pub mod motion;
pub mod movie;
pub mod options;
pub mod pad;
pub mod pause;
pub mod rand;
pub mod results;
pub mod save;
pub mod sound;
pub mod stage;
pub mod stage_select;
pub mod texture;
pub mod tim;
pub mod title;
pub mod tmd;
pub mod vibration;
pub mod vol;
pub mod xa;

use std::collections::HashMap;
use std::sync::Arc;

use data::Module;
use human::item::ItemKind;

pub use clock::FixedStep;
pub use glam;
pub use import::import;

/// The images of `tim::image_index`.
pub(crate) const IMAGE_NUM: usize = 62;
/// Entries of `models.arc`.
const SHADOW_MODEL: usize = 0x19;
const HOOK_MODEL: usize = 0x1A;
const BLOOD_POOL_MODEL: usize = 0x1F;
/// Start pauses once the stage has run this many ticks (not in Japan).
const PAUSE_AFTER: u32 = 10;

/// 1.0 in 4096ths, and a full turn in angle units.
pub(crate) const ONE: i32 = 4096;

/// Radians of an angle in data units (`ONE` — a full turn).
pub const fn angle(units: i32) -> f32 {
    units as f32 * (std::f32::consts::TAU / ONE as f32)
}

/// View scale against the original 4:3 screen for a window of `aspect` (width / height): wider
/// shows more at the sides (Hor+), narrower — more above and below (Vert+), never less than the
/// original.
pub fn widen(aspect: f32) -> glam::Vec2 {
    if aspect > ASPECT {
        glam::Vec2::new(aspect / ASPECT, 1.0)
    } else {
        glam::Vec2::new(1.0, ASPECT / aspect)
    }
}

/// The original screen's width / height.
pub const ASPECT: f32 = 4.0 / 3.0;

/// World-to-view as the original's, untilted: from `eye` towards `target`, into the PS1 view space
/// (x right, y down, z forward).
pub fn view(eye: glam::Vec3, target: glam::Vec3) -> glam::Mat4 {
    // Up is +Y so that view y stays world y, which points down on the PS1.
    glam::camera::lh::view::look_at_mat4(eye, target, glam::Vec3::Y)
}

/// The player's commands for one tick.
#[derive(Debug, Default)]
pub struct Input {
    /// The pad held: `human::Buttons`, R1 and the pause buttons.
    pub held: u16,
    /// `human::Command::side`.
    pub side: human::Buttons,
    /// `human::Command::turn`.
    pub turn: f32,
    /// Radians to the first-person view's `yaw` (`x`) and `pitch` (`y`), as the arrows', to the
    /// same stops; `y` also tilts the view from behind (`camera::Camera::tilt`).
    pub look: glam::Vec2,
}

pub struct Game {
    pub stage: stage::Map,
    /// The player, then `stage.enemies` and the respawn characters (`shared.respawn`) in the
    /// original's order, frozen until near (`human::cull`) or a scene. The stage's items are
    /// `shared.items`.
    pub humans: Vec<human::Human>,
    /// MAIN draws the player with the images MENU left in VRAM, the enemies and the costume
    /// (`dress`) with `stage.textures`.
    pub player_textures: texture::Textures,
    pub shared: human::Shared,
    pub misc: misc::Misc,
    pub events: event::Events,
    /// What Japan's `Events::start` asked of the game: the first tick's instead of its
    /// `Events::run`.
    first_run: Option<event::Run>,
    /// The scenes and the one playing: while it plays, a tick is its frame instead of the stage's.
    pub scenes: cad::Scenes,
    /// `tim::image_index`: the effects' sprites.
    pub images: Vec<tim::Tim>,
    /// The hook at the end of a rope (`effect::Rope::path`).
    pub hook: tmd::Mesh,
    /// `effect::UnderKind::Shadow`, `BloodPool`.
    pub shadow: tmd::Mesh,
    /// Not at Japan: GAME has no pools of blood.
    pub blood_pool: Option<tmd::Mesh>,
    /// By `effect::PropKind`.
    pub props: Vec<tmd::Mesh>,
    /// Of the scenes' text; not at Japan, whose text is kanji.
    pub font: Option<font::Font>,
    /// The camera's eye and target as the tick before drew them and as this one did: the window
    /// draws between them. A scene's cut (`cad::Command::Eye`, `Look`) after the drawing starts the
    /// next tick where it put the camera.
    pub camera_prev: (glam::Vec3, glam::Vec3),
    pub camera_now: (glam::Vec3, glam::Vec3),
    /// The pause after the tick that Start paused: the ticks are its frames until it ends.
    pub pause: Option<pause::Pause>,
}

impl Game {
    /// `save`'s stage, layout (`None` — it picks one: `stage.layout`), character and language:
    /// `data` — the game data directory as the import writes it, `seed` — of `rand`.
    pub fn new(data: &data::Data, save: &save::Save, seed: u32) -> std::io::Result<Self> {
        let (stage, chara) = (save.stage, save.chara);
        let ayame = chara == save::AYAME;
        let exe = data.exe(Module::Main)?;
        let mut tables = human::tables::Tables::read(&exe)?;
        let mut vol = data.vol()?;
        let mut menu = menu::Players::new(&mut vol)?;
        let player_model = Arc::new(menu.models.swap_remove(chara));
        // In the order motions are searched.
        let mut sets = Vec::new();
        let own = if ayame { "AYAME" } else { "RIKIMARU" };
        let index = stage.index(data.edition());
        let file = index + 1;
        for name in ["COMMON", own, &format!("STAGE{file}")] {
            let path = format!(r"HUMAN\{name}.AMD");
            sets.push(vol.parse(&path, |anims| motion::parse(anims, exe.edition().video()))?);
        }
        let sets: Vec<&[Arc<motion::Anim>]> = sets.iter().map(Vec::as_slice).collect();
        let start = stage.info(data.edition());
        let camera = camera::Camera::new(&exe, start.start)?;
        let camera_prev = (camera.eye, camera.target);
        let shapes = match &tables.disguise_kinds {
            Some(kinds) => {
                let disguise = human_model(&mut vol, &tables.kind(kinds[index][chara])?.name)?;
                Some(human::Shapes::new(player_model.clone(), disguise)?)
            }
            None => None,
        };
        let mut weapons = human::WeaponModels::new(&mut tables);
        let mut shared = human::Shared::new(tables, stage, &sets, camera, shapes);
        shared.rand.seed = seed;
        shared.easy = save.difficulty == 0;
        shared.sound.bank = sound::stage_bank(&mut vol, save.language, file, ayame)?;
        shared.sound.tracks = xa::Tables::read(&exe, data)?;
        shared.sound.language = save.language;
        shared.sound.japanese = save.flags.contains(save::Flags::VOICE_J);
        let mut player = human::Human::create(
            0,
            chara as i16,
            (start.start, start.rot_y),
            player_model,
            &sets,
            &mut shared,
            |id| weapons.get(&mut vol, id),
        )?;
        player.player = true;
        player.ai_init(human::ai::THINK_PAD);
        let aid_types = shared.tables.aid_types[index].clone();
        let esd = format!(r"ANIM\STAGE{file}.ESD");
        let cad = format!(
            r"ANIM\{}STAGE{file}{}.CAD",
            save::language_dir(data.edition(), save.language),
            if ayame { 'A' } else { 'R' }
        );
        shared.respawn = (shared.tables.respawn.iter())
            .filter(|r| r.stage == Some(stage))
            .cloned()
            .collect();
        let layout = save
            .layout
            .unwrap_or_else(|| shared.rand.rand() as usize % stage::LAYOUT_NUM);
        let stage = stage::Map::load(&mut vol, stage, layout)?;
        for scroll in &stage.scrolls {
            shared.effects.scroll(scroll.clone());
        }
        let mut humans = vec![player];
        // One model for every type of that name.
        let mut models: HashMap<String, Arc<model::Model>> = HashMap::new();
        let mut create = |vol: &mut vol::Vol,
                          shared: &mut human::Shared,
                          id,
                          kind,
                          at|
         -> std::io::Result<human::Human> {
            let name = shared.tables.kind(kind)?.name.clone();
            let body = match models.get(&name) {
                Some(model) => model.clone(),
                None => {
                    let model = Arc::new(human_model(vol, &name)?);
                    models.insert(name, model.clone());
                    model
                }
            };
            human::Human::create(id, kind, at, body, &sets, shared, |id| weapons.get(vol, id))
        };
        let unplaced = (glam::Vec3::ZERO, 0.0);
        for kind in aid_types {
            let aid = create(&mut vol, &mut shared, usize::MAX, kind, unplaced)?;
            shared.collisions.delete(aid.body_owner());
            shared.aid.push(aid);
        }
        // The ally: the layout's spawn deletes it again, the item `ItemKind::Ninken` makes it anew.
        let ninken = human::ninken(shared.tables.edition);
        let ally = create(&mut vol, &mut shared, usize::MAX, ninken, unplaced)?;
        shared.collisions.delete(ally.body_owner());
        shared.ally = Some(ally);
        // The layout, then the respawn rows: their characters where the rows put them (one of the
        // layout's of the type moved there), then (but in Japan) allies, bosses and the others,
        // each in that order.
        struct Spawn<'a> {
            kind: i16,
            pos: glam::Vec3,
            rot_y: f32,
            think: u16,
            /// Of the layout's: its path.
            path: Option<&'a [glam::Vec2]>,
            /// Where a respawn row puts it.
            event: bool,
        }
        let mut spawns: Vec<_> = (stage.enemies.iter())
            .map(|s| Spawn {
                kind: s.kind,
                pos: s.pos,
                rot_y: s.angle,
                think: s.think,
                path: Some(&s.path[..]),
                event: false,
            })
            .collect();
        for r in &shared.respawn {
            let kind = r.kind_for(humans[0].kind);
            let mut pos = r.pos;
            let p = pos.as_ivec3();
            // No floor — below any: Hanbe of akindo stands at (999, −2147483.648, 999) thousand.
            let y =
                (stage.area.floor(&mut shared.probe, p.x, p.y - 1000, p.z, 0)).unwrap_or(i32::MIN);
            pos.y = pos.y.min(y as f32);
            match spawns.iter_mut().find(|s| s.kind == kind) {
                Some(s) => (s.pos, s.rot_y, s.think, s.event) = (pos, r.rot_y, r.think, true),
                None => spawns.push(Spawn {
                    kind,
                    pos,
                    rot_y: r.rot_y,
                    think: r.think,
                    path: None,
                    event: true,
                }),
            }
        }
        if !exe.edition().japan() {
            spawns.sort_by_key(|s| match s.kind & human::HUMAN_G_MASK {
                human::HUMAN_G_ALLY => 0,
                human::HUMAN_G_BOSS => 1,
                _ => 2,
            });
        }
        for s in spawns {
            let mut h = create(
                &mut vol,
                &mut shared,
                humans.len(),
                s.kind,
                (s.pos, s.rot_y),
            )?;
            if let Some(path) = s.path {
                // Each looks at the camera's owner, the player.
                h.look_at = Some(human::Look::Human(0));
                h.freeze(&mut shared.collisions);
                h.ai_init(s.think);
                h.ai_path(path);
            }
            if s.event {
                h.event_hold(s.think);
            }
            humans.push(h);
        }
        for it in &stage.items {
            shared.items.place(
                it.kind,
                it.pos.as_ivec3(),
                &stage.area,
                &mut shared.probe,
                &mut shared.collisions,
            );
        }
        let models = vol.read(misc::MODELS_ARC)?;
        let models = tim::arc(&models)?;
        let misc = misc::Misc::new(&exe, &models, &stage.misc)?;
        let mut events = vol.parse(&esd, event::Events::parse)?;
        shared.tally = event::Tally::new(&humans, shared.stage, shared.tables.edition);
        let first_run = events.start(&mut humans, &stage.area, &mut shared);
        let scenes = vol.parse(&cad, |cad| cad::Scenes::parse(cad, exe.edition().video()))?;
        let arc_model = |k| misc::arc_model(&models, k);
        let hook = arc_model(HOOK_MODEL)?;
        // Drawn as a lit model: Japan's is lit.
        let shadow = tmd::Mesh::parse_lit(models.get(SHADOW_MODEL).copied().unwrap_or_default())?;
        let blood_pool = if exe.edition().japan() {
            None
        } else {
            Some(arc_model(BLOOD_POOL_MODEL)?)
        };
        let props = effect::PropKind::models(exe.edition())
            .into_iter()
            .map(arc_model)
            .collect::<std::io::Result<_>>()?;
        let images = tim::image_index(&mut vol)?;
        Ok(Self {
            images,
            hook,
            shadow,
            blood_pool,
            props,
            misc,
            events,
            first_run,
            scenes,
            stage,
            humans,
            player_textures: menu.textures,
            shared,
            font: if exe.edition().japan() {
                None
            } else {
                Some(font::Font::new(&mut vol, &exe)?)
            },
            camera_prev,
            camera_now: camera_prev,
            pause: None,
        })
    }

    /// The costume, before the first tick: `save.items[Costume]` put on becomes `save.costume`, and
    /// while it is worn types 0 and 1 (the player, the owner of `shapes`) are `RIKIMAUA` and
    /// `AYAMEA` (`AYAMES` by the code), the player hurt 7/10. Their images are the mission's, as
    /// the enemies'. Then the player's inventory is the rest of `save.items`, as the item select
    /// left them while the stage loaded.
    pub fn dress(&mut self, data: &data::Data, save: &mut save::Save) -> std::io::Result<()> {
        save.costume = match std::mem::take(&mut save.items[ItemKind::Costume]) {
            0 => save.costume,
            human::item::INFINITE => save::Costume::Code,
            _ => save::Costume::On,
        };
        self.humans[0].items[..save::ITEMS].copy_from_slice(&save.items);
        let ayame = match save.costume {
            save::Costume::Off => return Ok(()),
            save::Costume::On => "AYAMEA",
            save::Costume::Code => "AYAMES",
        };
        let mut vol = data.vol()?;
        let mut models = Vec::new();
        for name in ["RIKIMAUA", ayame] {
            models.push(Arc::new(human_model(&mut vol, name)?));
        }
        for h in &mut self.humans {
            if let Some(model) = usize::try_from(h.kind).ok().and_then(|k| models.get(k)) {
                h.wear(model);
            }
        }
        if let Some(shapes) = &mut self.shared.shapes {
            shapes.refit(self.humans[0].model.clone())?;
        }
        self.shared.costume = true;
        Ok(())
    }

    /// One tick of MAIN: the pad's vibration goes on, the events are checked — the stage may end
    /// there, before the rest of the tick, or a scene start, whose frames are the ticks until it
    /// ends (after one with sound the game holds still: `Scenes::hold`); then the boxes collide,
    /// the camera follows the player of the last tick (Japan's both come before the events),
    /// everyone thinks and acts (the player by the pad, `human::pad1`) and is seen in a window of
    /// `aspect` (width / height), unless frozen (`human::cull`); then the items and the mechanisms.
    /// Start pauses the stage after the tick: the ticks are then the pause's frames.
    /// `cheat_history` — the presses for the pause's codes (`pause::cheat`).
    pub fn tick(
        &mut self,
        input: &Input,
        cheat_history: &mut [u16; 12],
        aspect: f32,
    ) -> Option<event::Outcome> {
        let jp = self.shared.tables.edition.japan();
        if let Some(pause) = &mut self.pause {
            let frame = pause.frame(input.held, cheat_history, &mut self.shared.rand);
            let mute = self.shared.tables.video().of(pause::MUTE_FRAME);
            let sound = &mut self.shared.sound;
            // `pause::MUTE_FRAME` after `SE_PAUSE_ON` the sound is muted; Japan's pause keeps it.
            if (!jp) && (frame == pause::Frame::Paused) && (pause.frame == mute) {
                sound.commands.push(sound::Command::Master(0));
            }
            match frame {
                pause::Frame::Paused => {}
                pause::Frame::Resume => {
                    sound.key_on(sound::SE_PAUSE_OFF, sound::LOUD);
                    self.pause = None;
                    if jp {
                        // Japan's pause is the end of the HUD's tick: the tick's mechanisms are
                        // still to come.
                        self.misc_update();
                    } else {
                        sound
                            .commands
                            .push(sound::Command::Master(sound::MAX_VOLUME));
                    }
                }
                pause::Frame::Heal => {
                    let player = &mut self.humans[0];
                    if player.heal(jp, &mut self.shared.collisions) {
                        player.se_here(sound::SE_PLAYER_GRUNT, &mut self.shared);
                        self.shared.scene_lock = human::SceneLock::Free;
                        if !jp {
                            self.shared
                                .sound
                                .commands
                                .push(sound::Command::Master(sound::MAX_VOLUME));
                            self.pause = None;
                        }
                    }
                }
                pause::Frame::Quit => return Some(event::Outcome::Quit),
            }
            return None;
        }
        if self.scenes.hold > 0 {
            self.scenes.hold -= 1;
            if self.scenes.hold > 0 {
                return None;
            }
            self.scenes.after(&mut self.shared);
        }
        self.shared.widen = widen(aspect);
        if self.scenes.playing {
            self.scene_frame();
            return None;
        }
        // Japan's tick collides and follows before the events: after a scene, not again.
        let follow_first = jp && !self.events.paused();
        if follow_first {
            self.follow(input);
        } else if jp {
            self.camera_prev = (self.shared.camera.eye, self.shared.camera.target);
            self.camera_now = self.camera_prev;
        }
        // After a scene the scene has run the pad itself.
        let mut run = if let Some(run) = self.first_run.take() {
            Some(run)
        } else if self.events.paused() {
            let area = &self.stage.area;
            self.events
                .resume(true, &mut self.humans, area, &mut self.shared)
        } else {
            self.shared.vibration.update();
            self.events
                .run(&mut self.humans, &self.stage.area, &mut self.shared)
        };
        while let Some(r) = run {
            match r {
                event::Run::End(outcome) => return Some(outcome),
                event::Run::Play(script) => {
                    let area = &self.stage.area;
                    if self
                        .scenes
                        .play(script, &mut self.humans, area, &mut self.shared)
                    {
                        self.scene_frame();
                        return None;
                    }
                    let area = &self.stage.area;
                    run = self
                        .events
                        .resume(false, &mut self.humans, area, &mut self.shared);
                }
            }
        }
        if !jp {
            self.follow(input);
        }
        self.humans_update(human::Command {
            buttons: human::pad1(input.held, self.shared.tables.edition),
            side: input.side,
            turn: input.turn,
        });
        human::cull(&mut self.humans, &self.stage.area, &mut self.shared);
        self.world_update();
        let shared = &mut self.shared;
        human::item::select(&self.humans[0], shared);
        (shared.hud).update(
            &self.humans[0],
            shared.item_cursor,
            shared.ai.ki,
            shared.frame,
            shared.tables.edition,
            &mut shared.sound,
        );
        let owner = &self.humans[0];
        let gosikimai = (shared.items.slots.iter().flatten())
            .filter(|it| (it.kind == ItemKind::Gosikimai) && (it.owner == Some(owner.id)))
            .map(|it| it.pos);
        (shared.hud).map(
            input.held & pad::PAD_SELECT != 0,
            hud::MAP_VIEWS[shared.stage as usize],
            owner.pos.as_ivec3(),
            gosikimai,
            &mut shared.sound,
        );
        if !jp {
            self.misc_update();
        }
        // EU and USA pause before the HUD and the mechanisms of the tick: here they go first and
        // the frame stays as drawn. Japan's pause from the first tick, after the HUD: the
        // mechanisms wait for its end.
        if ((self.shared.frame > PAUSE_AFTER) || jp) && (input.held & pad::PAD_START != 0) {
            let shared = &mut self.shared;
            self.pause = Some(pause::Pause::new(
                input.held,
                shared.tables.edition,
                &mut shared.rand,
            ));
            shared.sound.key_on(sound::SE_PAUSE_ON, sound::LOUD);
            return None;
        }
        if jp {
            self.misc_update();
        }
        None
    }

    /// The boxes collide, then the camera follows the player of the last tick.
    fn follow(&mut self, input: &Input) {
        self.collide();
        let shared = &mut self.shared;
        self.camera_prev = (shared.camera.eye, shared.camera.target);
        shared.camera.update(
            &self.humans[0],
            human::Buttons::from_bits_retain(input.held),
            input.look,
            &self.stage.area,
            &mut shared.probe,
            &shared.tables.edge_dirs,
        );
        self.camera_now = (shared.camera.eye, shared.camera.target);
    }

    /// A scene's tick: the world plays on without the pad and the HUD, nobody is frozen or thawed
    /// by the distance, the camera is the scene's; the scene ends here.
    fn scene_frame(&mut self) {
        self.collide();
        let shared = &mut self.shared;
        self.camera_prev = (shared.camera.eye, shared.camera.target);
        self.scenes
            .camera(&self.humans, &self.stage.area, &mut self.shared);
        self.camera_now = (self.shared.camera.eye, self.shared.camera.target);
        self.humans_update(human::Command::default());
        self.world_update();
        self.misc_update();
        let area = &self.stage.area;
        if !self.scenes.next(&mut self.humans, area, &mut self.shared) {
            self.scenes.end(&mut self.humans, &mut self.shared);
        }
    }

    /// The boxes collide, then the tick counts; the effects drawn are those of this tick.
    fn collide(&mut self) {
        let collisions = &mut self.shared.collisions;
        let items = &self.shared.items;
        let centres: Vec<_> = collisions
            .iter()
            .map(|c| match c.owner {
                collision::Owner::Human { human, .. } => self.humans[human].centre(c).as_ivec3(),
                collision::Owner::Item(slot) => items.centre(slot, c.ofs),
                collision::Owner::Misc(i) => self.misc.list[i].pos + c.ofs,
            })
            .collect();
        collisions.update(&centres);
        self.shared.frame += 1;
        self.shared.effects.clear_drawn();
        self.shared.hud.clear_drawn();
    }

    /// Everyone thinks and acts with the view of the camera as it now is.
    fn humans_update(&mut self, command: human::Command) {
        let shared = &mut self.shared;
        shared.view = view(shared.camera.eye, shared.camera.target);
        shared.human_num = self.humans.len();
        // One born in the tick acts after the others: the original rereads the count each time.
        let mut i = 0;
        while i < self.humans.len() {
            let (h, mut others) = human::Others::split(&mut self.humans, i);
            if h.frozen() {
                h.seen = false;
                i += 1;
                continue;
            }
            // Balmer's tick has the second area: the probe starts from the first box of the area
            // swapped in.
            let area2 = (self.stage.area2.as_ref()).filter(|_| h.kind == human::HUMAN_T_BALMA);
            if area2.is_some() {
                self.shared.probe.at = area::BoxId::default();
            }
            let area = area2.unwrap_or(&self.stage.area);
            let aid = h.update(command, area, &mut self.shared, &mut others);
            if area2.is_some() {
                self.shared.probe.at = area::BoxId::default();
            }
            if let Some(aid) = aid {
                aid.join(&mut self.humans, i, &mut self.shared.collisions);
            }
            i += 1;
        }
    }

    /// The effects, then the items.
    fn world_update(&mut self) {
        self.shared.effects_update(&self.stage.area, &self.humans);
        human::item::update(&mut self.humans, &self.stage.area, &mut self.shared);
    }

    /// The mechanisms.
    fn misc_update(&mut self) {
        let shared = &mut self.shared;
        let mut sounds = self.misc.update(
            shared.frame,
            (shared.camera.eye, shared.camera.target),
            &mut shared.collisions,
        );
        sounds.extend(self.misc.fx(
            shared.frame,
            shared.camera.target,
            &self.stage.area,
            &mut shared.effects,
            &mut shared.probe,
            &mut shared.rand,
        ));
        for (id, at) in sounds {
            shared.sound.se_3d(id, Some(at.as_vec3()), &shared.camera);
        }
    }

    /// The camera's eye and target `alpha` of the way from the previous tick's drawing to the
    /// current one's.
    pub fn eye_target(&self, alpha: f32) -> (glam::Vec3, glam::Vec3) {
        let ((eye, target), (now_eye, now_target)) = (self.camera_prev, self.camera_now);
        (eye.lerp(now_eye, alpha), target.lerp(now_target, alpha))
    }
}

/// `HUMAN\<name>.MAD`.
fn human_model(vol: &mut vol::Vol, name: &str) -> std::io::Result<model::Model> {
    vol.parse(&format!(r"HUMAN\{name}.MAD"), model::Model::parse)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edition::Edition;
    use crate::stage::Stage;

    #[test]
    fn widen_keeps_the_original_view_inside() {
        assert_eq!(widen(4.0 / 3.0), glam::Vec2::ONE);
        assert!(widen(16.0 / 9.0).abs_diff_eq(glam::Vec2::new(4.0 / 3.0, 1.0), 1e-6));
        assert!(widen(3.0 / 4.0).abs_diff_eq(glam::Vec2::new(1.0, 16.0 / 9.0), 1e-6));
    }

    /// The random layout `rand() % 3` is the stage's first: of seed 0, 0; of seed 1,
    /// `0x41C64E6D + 0x3039` (`>> 16 & 0x7FFF` — 16838), 2.
    #[test]
    fn a_random_layout_is_picked_by_the_first_rand() {
        if crate::data::tests::no_data() {
            return;
        }
        for (seed, layout, next) in [(0, 0, 0x3039), (1, 2, 0x41c6_4e6d + 0x3039)] {
            let game = Game::new(
                &data::tests::data(),
                &save::Save {
                    layout: None,
                    ..save::tests::save(Stage::Akindo, 0)
                },
                seed,
            )
            .unwrap();
            assert_eq!(game.stage.layout, layout);
            assert_eq!(game.shared.rand.seed, next);
        }
    }

    /// Ayame's akindo in Italian on the hard level: she is the player with her inventory, puts on
    /// her disguise, the scenes are hers; the briefing and the game over load in the language.
    #[test]
    fn ayame_plays_in_the_save_s_language() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let data = data::tests::data();
        let mut save = save::Save {
            chara: save::AYAME,
            language: 2,
            difficulty: 1,
            ..save::tests::save(Stage::Akindo, 2)
        };
        let mut game = Game::new(&data, &save, 0).unwrap();
        game.dress(&data, &mut save).unwrap();
        let player = &game.humans[0];
        assert_eq!(player.kind, human::HUMAN_T_AYAME);
        assert_eq!(player.items[..save::ITEMS], save.items);
        assert!(!game.shared.easy);
        assert_eq!(game.shared.sound.language, 2);
        let tables = human::tables::Tables::read(&data.exe(Module::Main).unwrap()).unwrap();
        let [riki, ayame] = tables.disguise_kinds.unwrap()[0];
        assert_ne!(riki, ayame);
        assert!(briefing::Briefing::new(&data, &save).unwrap().is_some());
        game_over::screen(&data, &save).unwrap();
    }

    /// The costume picked is worn from then on without picking: the player and the owner of the
    /// disguise are the costume's model, drawn with the mission's images; the item leaves the
    /// inventory. Ayame's by the code is `AYAMES`; without one nothing changes.
    #[test]
    fn the_costume_picked_stays_on() {
        if crate::data::tests::no_data() {
            return;
        }
        if crate::data::tests::edition().japan() {
            return;
        }
        let data = data::tests::data();
        let dressed = |save: &mut save::Save| {
            let mut game = Game::new(&data, save, 0).unwrap();
            let own = game.humans[0].model.clone();
            game.dress(&data, save).unwrap();
            let model = &game.humans[0].model;
            assert_eq!(game.humans[0].items[..save::ITEMS], save.items);
            assert!(Arc::ptr_eq(
                &game.shared.shapes.as_ref().unwrap().owner,
                model
            ));
            for part in &model.parts {
                assert_eq!(game.stage.textures.missing(&part.mesh), None);
            }
            (game.shared.costume, !Arc::ptr_eq(&own, model))
        };
        let mut save = save::tests::save(Stage::Akindo, 2);
        assert_eq!(dressed(&mut save), (false, false));
        save.items[ItemKind::Costume] = 1;
        assert_eq!(dressed(&mut save), (true, true));
        assert_eq!(
            (save.items[ItemKind::Costume], save.costume),
            (0, save::Costume::On)
        );
        assert_eq!(dressed(&mut save), (true, true));
        save.chara = save::AYAME;
        save.items[ItemKind::Costume] = human::item::INFINITE;
        assert_eq!(dressed(&mut save), (true, true));
        assert_eq!(save.costume, save::Costume::Code);
    }

    /// From 10000 above the start the camera comes down behind the player, and the characters see
    /// what it sees.
    #[test]
    fn the_camera_comes_down_to_the_player() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut game = Game::new(
            &data::tests::data(),
            &crate::save::tests::save(Stage::Akindo, 2),
            0,
        )
        .unwrap();
        for _ in 0..50 {
            game.tick(&Input::default(), &mut [0; 12], 4.0 / 3.0);
        }
        let (eye, target) = (game.shared.camera.eye, game.shared.camera.target);
        assert_eq!(game.shared.view, view(eye, target));
        let player = game.humans[0].pos;
        assert!(eye.distance(player) < 5000.0, "{eye} from {player}");
        assert_eq!(game.eye_target(0.0).0, game.camera_prev.0);
        assert_eq!(game.eye_target(1.0), (eye, target));
    }

    /// Start from tick 11 (Japan's from the first) pauses after the tick: the stage stands until
    /// Start is pressed again and let go; the code heals the player and ends the pause (Japan's
    /// goes on), Start with Select quits.
    #[test]
    fn start_pauses_the_stage_and_the_code_heals() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut game = Game::new(
            &data::tests::data(),
            &crate::save::tests::save(Stage::Akindo, 2),
            0,
        )
        .unwrap();
        let mut history = [0; 12];
        let held = |held| Input {
            held,
            ..Input::default()
        };
        let start = held(pad::PAD_START);
        let jp = game.shared.tables.edition.japan();
        for _ in 0..if jp { 0 } else { 10 } {
            game.tick(&start, &mut history, 4.0 / 3.0);
        }
        assert!(game.pause.is_none());
        game.tick(&start, &mut history, 4.0 / 3.0);
        let frame = game.shared.frame;
        let pos = game.humans[0].pos;
        for buttons in [pad::PAD_START, 0, 0, pad::PAD_START] {
            game.tick(&held(buttons), &mut history, 4.0 / 3.0);
            assert!(game.pause.is_some());
        }
        assert_eq!((game.shared.frame, game.humans[0].pos), (frame, pos));
        game.tick(&held(0), &mut history, 4.0 / 3.0);
        assert!(game.pause.is_none());
        game.tick(&held(0), &mut history, 4.0 / 3.0);
        assert_eq!(game.shared.frame, frame + 1);

        game.tick(&start, &mut history, 4.0 / 3.0);
        game.humans[0].hp = 1;
        let first = match game.shared.tables.edition {
            Edition::Us => pad::PAD_SQUARE,
            Edition::Eu | Edition::Jp | Edition::Jp1 => pad::PAD_LEFT,
        };
        let mut code = pause::code(game.shared.tables.edition, 0, first);
        code.reverse();
        let code = if jp { &pause::HEAL_JP[..] } else { &code[..] };
        for &b in code {
            game.tick(&held(0), &mut history, 4.0 / 3.0);
            game.tick(&held(b), &mut history, 4.0 / 3.0);
        }
        assert_eq!(game.pause.is_some(), jp);
        let player = &game.humans[0];
        assert_eq!(
            (player.hp, player.action),
            (player.max_hp, human::Action::Stand)
        );
        assert_eq!(player.input.cur == human::Buttons::ATTACK, !jp);
        if jp {
            game.tick(&start, &mut history, 4.0 / 3.0);
            game.tick(&held(0), &mut history, 4.0 / 3.0);
            assert!(game.pause.is_none());
        }

        game.tick(&start, &mut history, 4.0 / 3.0);
        let quit = held(pad::PAD_START | pad::PAD_SELECT);
        assert_eq!(
            game.tick(&quit, &mut history, 4.0 / 3.0),
            Some(event::Outcome::Quit)
        );
    }

    /// `SE_PAUSE_ON`, silence 16 fields (NTSC 20) later; on leaving `SE_PAUSE_OFF` and the sound
    /// back. Japan's pause keeps the sound.
    #[test]
    fn the_pause_sounds_and_silences_the_game() {
        if crate::data::tests::no_data() {
            return;
        }
        use sound::Command::{KeyOn, Master};
        let mut game = Game::new(
            &data::tests::data(),
            &crate::save::tests::save(Stage::Akindo, 2),
            0,
        )
        .unwrap();
        let mute = game.shared.tables.video().pick(8, 10);
        let jp = game.shared.tables.edition.japan();
        let tone = |id| game.shared.sound.bank.tone(id).cloned().unwrap();
        let (on, off) = (tone(sound::SE_PAUSE_ON), tone(sound::SE_PAUSE_OFF));
        let mut tick = |held| {
            let input = Input {
                held,
                ..Input::default()
            };
            game.tick(&input, &mut [0; 12], 4.0 / 3.0);
            std::mem::take(&mut game.shared.sound.commands)
        };
        let key = |c: &[sound::Command]| match c {
            [
                KeyOn {
                    samples,
                    volume,
                    pan,
                    ..
                },
                ..,
            ] => (samples.clone().unwrap(), *volume, *pan),
            _ => panic!("{c:?}"),
        };
        // akindo's first event (`Cond::Call`) plays the stage's music.
        assert!(matches!(
            tick(0)[..],
            [
                Master(sound::MAX_VOLUME),
                sound::Command::XaPlay { looping: true, .. }
            ]
        ));
        for _ in 1..10 {
            assert!(tick(0).is_empty());
        }
        let (samples, volume, pan) = key(&tick(pad::PAD_START));
        assert!(Arc::ptr_eq(&samples, &on));
        assert_eq!(
            (volume, pan),
            (0x5f, 0x40),
            "0x7F · seVolume 0x60 >> 7, centred"
        );
        for _ in 1..mute {
            assert!(tick(0).is_empty());
        }
        match jp {
            true => assert!(tick(0).is_empty()),
            false => assert!(matches!(tick(0)[..], [Master(0)])),
        }
        tick(pad::PAD_START);
        let left = tick(0);
        assert!(Arc::ptr_eq(&key(&left).0, &off));
        match jp {
            true => assert!(left[1..].iter().all(|c| matches!(c, KeyOn { .. }))),
            false => assert!(matches!(left[1..], [Master(sound::MAX_VOLUME)])),
        }
    }

    /// akindo's event 7 met where the player stands: scene 150 plays its 250 ticks (NTSC 300) with
    /// Echigoya shown and its camera cut, the characters held and the stage's ticks not counting;
    /// then the camera follows, the held stand; after `cad::HOLD` for its speech event 8
    /// (`Cond::Call`) is met and the slot waits for 12, Echigoya's death.
    #[test]
    fn akindo_scene_150_plays_to_its_end() {
        if crate::data::tests::no_data() {
            return;
        }
        let mut game = Game::new(
            &data::tests::data(),
            &crate::save::tests::save(Stage::Akindo, 2),
            0,
        )
        .unwrap();
        // Japan's: event 10 by the start, scene 0 (`STAGE1R.CAD`) of 820 ticks, then event 11.
        let japan = game.shared.tables.edition.japan();
        let ((x, z), event, frames, next) = if japan {
            ((3000, 8000), 10, 820, 11)
        } else {
            (
                (-34000, 5000),
                7,
                game.shared.tables.video().pick(250, 300),
                12,
            )
        };
        let y = (game
            .stage
            .area
            .floor(&mut game.shared.probe, x, -2000, z, 0))
        .unwrap();
        game.humans[0].pos = glam::Vec3::new(x as f32, y as f32, z as f32);
        game.events.set(0, Some(event), &game.humans);
        game.events.slots[1] = None;
        let frame = game.shared.frame;
        let mut ticks = 0;
        let mut cuts = 0;
        loop {
            assert_eq!(game.tick(&Input::default(), &mut [0; 12], 4.0 / 3.0), None);
            if !game.scenes.playing {
                break;
            }
            assert!(game.shared.locked && (game.shared.scene_lock == human::SceneLock::Scene));
            ticks += 1;
            let camera = &game.shared.camera;
            cuts += usize::from(game.camera_now != (camera.eye, camera.target));
        }
        assert_eq!(ticks + 1, frames);
        // The camera's cuts of the scene: the window does not draw them half way.
        assert!(cuts > 0);
        let echigoya = game.humans.iter().find(|h| h.kind == 0x80).unwrap();
        assert!(!echigoya.frozen());
        assert_eq!(
            (game.shared.locked, game.shared.scene_lock),
            (false, human::SceneLock::Free)
        );
        assert_eq!(game.shared.camera.mode, camera::Mode::Follow);
        for l in game.shared.locks.iter().flatten() {
            let h = &game.humans[l.human];
            assert!(
                matches!(h.motion.id, Some(0 | 0x501 | 0x80e)),
                "{:#x}: {:?}",
                h.kind,
                h.motion.id
            );
        }
        assert_eq!(game.scenes.hold, 30);
        for _ in 0..30 {
            game.tick(&Input::default(), &mut [0; 12], 4.0 / 3.0);
        }
        assert_eq!(game.shared.frame, frame + 1);
        let after = game.events.slots[0].map(|(i, _)| game.events.list[i].id);
        assert_eq!(after, Some(next));
    }
}
