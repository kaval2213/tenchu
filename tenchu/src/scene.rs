use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use engine::Game;
use engine::edition;
use engine::event::Outcome;
use engine::glam::Vec2;
use engine::item_select;
use engine::loading::Loading;
use engine::model::Model;
use engine::results::Screen;
use engine::tim::Tim;
use engine::tmd::Mesh;

use crate::render::{
    Billboard, Blend, Division, Draw, FULL_UV, Frame, ModelId, Quad, Renderer, Sort, TextureId,
    corners, texel, unit,
};

/// View-space scale of Japan's shadow: 4 units nearer at z 2000.
const SHADOW_TOWARD_EYE: f32 = 1.0 - 1.0 / 512.0;

/// Images on the GPU with their sizes.
pub type Images = Vec<(TextureId, (usize, usize))>;

/// The game with its images on the GPU.
pub struct Loaded {
    pub game: Game,
    /// By `game.stage.meshes`.
    map: Vec<ModelId>,
    /// By the characters' models (`Human::model`), which they share or put on (`Shapes`).
    pub humans: HashMap<*const Model, ModelId>,
    /// By the meshes of the weapons, which the characters share, and of the doors' leaves.
    meshes: HashMap<*const Mesh, ModelId>,
    /// By `game.images`.
    images: Images,
    /// `game.hook`, `shadow`, `blood_pool`.
    hook: ModelId,
    shadow: ModelId,
    blood_pool: Option<ModelId>,
    /// By `game.props`.
    props: Vec<ModelId>,
    /// `game.font.image`.
    font: Option<TextureId>,
    /// Japan's: its scenes' glyphs (`kanji_atlas`).
    kanji: Option<TextureId>,
    /// `game.stage.map_image`, with its size.
    map_image: (TextureId, (usize, usize)),
    /// The stage's end, and the fields of the fade to black over its last frame so far.
    pub leaving: Option<(u8, Outcome)>,
}

impl Loaded {
    /// `started` with its models and images uploaded.
    pub fn new(
        started: Game,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Self {
        let stage = &started.stage;
        let map = renderer.models(
            device,
            queue,
            &stage.textures,
            stage.meshes.iter().map(std::slice::from_ref),
        );
        let mut humans = HashMap::new();
        upload_humans(renderer, device, queue, &started, &mut humans);
        // The weapons' images are in the mission's VRAM, the player's too.
        let mut model = |mesh| renderer.models(device, queue, &stage.textures, [[mesh]])[0];
        let mut meshes = HashMap::new();
        let weapons = started
            .humans
            .iter()
            .flat_map(|h| h.drawn.iter().chain(&h.stowed).flatten());
        let misc = &started.misc;
        let models = misc.list.iter().filter_map(|m| misc.model(m));
        let leaves = models.flat_map(|m| m.leaves.iter().flatten());
        for mesh in weapons.map(|w| &w.mesh).chain(leaves) {
            meshes
                .entry(Arc::as_ptr(mesh))
                .or_insert_with(|| model(mesh));
        }
        let (hook, shadow, blood_pool) = (
            model(&started.hook),
            model(&started.shadow),
            started.blood_pool.as_ref().map(&mut model),
        );
        let props = started.props.iter().map(model).collect();
        // Mipped: the effects' sprites draw them too.
        let images = (started.images.iter())
            .map(|tim| {
                let size = (tim.width, tim.height);
                (
                    renderer.texture(device, queue, size.0, size.1, &tim.rgba()),
                    size,
                )
            })
            .collect();
        let mut picture = |tim| pictures(renderer, device, queue, std::slice::from_ref(tim))[0];
        let font = started.font.as_ref().map(|f| picture(&f.image).0);
        let map_image = picture(&started.stage.map_image);
        let kanji =
            (started.shared.tables.edition.japan()).then(|| kanji_atlas(renderer, device, queue));
        Loaded {
            font,
            kanji,
            map_image,
            leaving: None,
            images,
            game: started,
            map,
            humans,
            meshes,
            hook,
            shadow,
            blood_pool,
            props,
        }
    }

    pub fn free(self, renderer: &mut Renderer) {
        let models: Vec<_> = (self.map.into_iter())
            .chain(self.humans.into_values())
            .chain(self.meshes.into_values())
            .chain([self.hook, self.shadow])
            .chain(self.blood_pool)
            .chain(self.props)
            .collect();
        renderer.free_models(&models);
        free(renderer, &self.images);
        for texture in self.font.into_iter().chain(self.kanji) {
            renderer.free_texture(texture);
        }
        renderer.free_texture(self.map_image.0);
    }
}

/// `shown` on `canvas`: its patches, then `over_patches`.
pub fn screen_frame<S: Screen + ?Sized>(shown: &S, images: &Images, canvas: Vec2) -> Frame {
    let points = points(shown);
    let patches = shown.patches().into_iter().map(|p| Quad {
        texture: images[usize::from(p.image)].0,
        corners: p.corners.map(|c| c * points + canvas / 2.0),
        uv: p.uv,
        colors: [[1.0; 3]; 4],
        blend: Blend::Opaque,
    });
    Frame {
        quads: patches.chain(over_patches(shown, images, canvas)).collect(),
        ..Frame::default()
    }
}

/// `shown`'s sprites, the fade over them, then its top.
pub fn over_patches<'a, S: Screen + ?Sized>(
    shown: &'a S,
    images: &'a Images,
    canvas: Vec2,
) -> impl Iterator<Item = Quad> + 'a {
    let fade = shown.fade();
    let fade = Quad::fill(
        [0.0, 0.0, canvas.x, canvas.y],
        [fade.abs(); 3],
        if fade < 0.0 {
            Blend::Add
        } else {
            Blend::Subtract
        },
    );
    let points = points(shown);
    (shown.sprites().into_iter())
        .map(move |s| sprite_quad(&s, images, points, canvas))
        .chain([fade])
        .chain((shown.top().into_iter()).map(move |s| sprite_quad(&s, images, points, canvas)))
}

/// A point of `shown` in canvas pixels.
fn points<S: Screen + ?Sized>(shown: &S) -> engine::glam::Vec2 {
    match shown.wide() {
        true => engine::glam::Vec2::new(0.5, 1.0),
        false => engine::glam::Vec2::ONE,
    }
}

/// One upload per model the characters share, of those not uploaded yet: the player's own with
/// MENU's images, the others' (the costume's too), the disguise's and the ally's with the
/// mission's. Frees those no one wears any more: the player's own after `Game::dress`.
pub fn upload_humans(
    renderer: &mut Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    game: &Game,
    uploaded: &mut HashMap<*const Model, ModelId>,
) {
    let own = (!game.shared.costume).then(|| &game.humans[0].model);
    let shapes = game
        .shared
        .shapes
        .iter()
        .flat_map(|s| [&s.owner, &s.disguise]);
    let ally = game.shared.ally.iter().map(|h| &h.model);
    let worn: Vec<_> = (game.humans.iter().map(|h| &h.model))
        .chain(shapes)
        .chain(ally)
        .collect();
    uploaded.retain(|&model, &mut id| {
        let kept = worn.iter().any(|w| Arc::as_ptr(w) == model);
        if !kept {
            renderer.free_models(&[id]);
        }
        kept
    });
    for model in worn {
        let textures = match own.is_some_and(|own| Arc::ptr_eq(own, model)) {
            true => &game.player_textures,
            false => &game.stage.textures,
        };
        uploaded.entry(Arc::as_ptr(model)).or_insert_with(|| {
            renderer.models(
                device,
                queue,
                textures,
                [model.parts.iter().map(|part| &part.mesh)],
            )[0]
        });
    }
}

/// `tims` as `Renderer::picture`s: drawn by quads only.
pub fn pictures(
    renderer: &mut Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tims: &[Tim],
) -> Images {
    (tims.iter())
        .map(|tim| {
            let size = (tim.width, tim.height);
            (
                renderer.picture(device, queue, size.0, size.1, &tim.rgba()),
                size,
            )
        })
        .collect()
}

/// The textures of `Images`.
pub fn free(renderer: &mut Renderer, images: &Images) {
    for &(texture, _) in images {
        renderer.free_texture(texture);
    }
}

/// Models, sprites among them and quads over them `alpha` of the way from the previous tick to the
/// current one in a window of `aspect`: the map of the mission with its characters and effects.
pub fn scene(alpha: f32, loaded: &Loaded, aspect: f32, canvas: Vec2) -> Frame {
    let (eye, target) = loaded.game.eye_target(alpha);
    let view = engine::view(eye, target);
    let widen = engine::widen(aspect);
    let jp = loaded.game.shared.tables.edition.japan();
    let mut models: Vec<Draw> = loaded
        .game
        .stage
        .objects
        .iter()
        .filter(|object| object.visible(eye, view, widen, jp))
        .map(|object| Draw {
            model: loaded.map[object.mesh],
            parts: vec![view * object.world()],
            sort: Sort::Map {
                near: object.near(view, jp),
            },
        })
        .collect();
    // The original lists the seen in turn, the player first.
    for (h, i) in (loaded.game.humans.iter().filter(|h| h.seen)).zip(0..) {
        let model = loaded.humans[&Arc::as_ptr(&h.model)];
        let parts = h.parts(alpha);
        let root = (view * h.root(alpha)).w_axis.z;
        for (mesh, world) in h.weapons_drawn(&parts) {
            models.push(Draw {
                model: loaded.meshes[&Arc::as_ptr(mesh)],
                parts: vec![view * world],
                sort: Sort::body(i, root),
            });
        }
        models.push(Draw {
            model,
            sort: Sort::body(i, root),
            // A hidden part's matrix collapses its polygons to nothing.
            parts: (parts.into_iter().enumerate())
                .map(|(i, part)| {
                    if h.shown(i) {
                        view * part
                    } else {
                        engine::glam::Mat4::ZERO
                    }
                })
                .collect(),
        });
    }
    for (mesh, world) in loaded.game.misc.leaves() {
        models.push(Draw {
            model: loaded.meshes[&Arc::as_ptr(mesh)],
            parts: vec![view * world],
            sort: Sort::Other,
        });
    }
    let effects = &loaded.game.shared.effects;
    let mut sprites: Vec<_> = (effects.sprites.iter())
        .filter_map(|sprite| billboard(sprite, alpha, &view, loaded))
        .collect();
    let (trail, _) = loaded.images[usize::from(engine::effect::Images::of(effects.jp).trail)];
    // Japan's trail mirrors the image both ways.
    let trail_uv = if effects.jp {
        [1.0, 1.0, 0.0, 0.0]
    } else {
        FULL_UV
    };
    for (corners, [older, newer]) in (effects.trails.iter()).flat_map(|t| t.bands(view, alpha)) {
        let [older, newer] = [older, newer].map(|c| [texel(c); 3]);
        sprites.push(Billboard {
            texture: trail,
            corners,
            uv: trail_uv,
            colors: [older, newer, older, newer],
            blend: Blend::Add,
        });
    }
    let mut lines = |points: &[engine::glam::Vec3], color: [u8; 3], blend| {
        let points: Vec<_> = points.iter().map(|&p| view.transform_point3(p)).collect();
        for ab in points.windows(2) {
            if (ab[0].z <= 0.0) || (ab[1].z <= 0.0) {
                continue;
            }
            sprites.push(Billboard {
                texture: Renderer::WHITE,
                corners: engine::effect::strip(ab[0], ab[1]),
                uv: FULL_UV,
                colors: [color.map(unit); 4],
                blend,
            });
        }
    };
    for rope in &effects.ropes {
        let from = placed(rope.at, alpha, loaded).transform_point3(rope.from.as_vec3());
        let (points, hook) = rope.path(from);
        lines(&points, engine::effect::ROPE_COLOR, Blend::Opaque);
        models.push(Draw {
            model: loaded.hook,
            parts: vec![view * hook],
            sort: Sort::Other,
        });
    }
    for under in &effects.under {
        let part0 = loaded.game.humans[under.human].parts(alpha)[0]
            .w_axis
            .truncate();
        let Some(part) = under.placed(part0, view) else {
            continue;
        };
        let (model, part) = match under.kind {
            // Toward the eye along its rays, the same on screen: Japan's shadow lies in the floor's
            // plane, the PS1 puts it over the floor by the OT, a depth buffer by chance (EU's and
            // USA's float 16 over it).
            engine::effect::UnderKind::Shadow if jp => (
                loaded.shadow,
                engine::glam::Mat4::from_scale(engine::glam::Vec3::splat(SHADOW_TOWARD_EYE)) * part,
            ),
            engine::effect::UnderKind::Shadow => (loaded.shadow, part),
            engine::effect::UnderKind::BloodPool => (
                loaded
                    .blood_pool
                    .expect("only editions with pools of blood make them"),
                part,
            ),
        };
        models.push(Draw {
            model,
            parts: vec![part],
            sort: Sort::Other,
        });
    }
    for prop in &effects.props {
        let mut world = prop.world;
        world.w_axis = (prop.last.lerp(world.w_axis.truncate(), alpha)).extend(1.0);
        models.push(Draw {
            model: loaded.props[prop.kind as usize],
            parts: vec![view * placed(prop.at, alpha, loaded) * world],
            sort: Sort::Other,
        });
    }
    for bolt in &effects.bolts {
        let points: Vec<_> = bolt.iter().map(|p| p.as_vec3()).collect();
        lines(&points, engine::effect::BOLT_COLOR, Blend::Add);
    }
    Frame {
        models,
        scrolls: effects.scrolls(alpha),
        sprites,
        quads: hud_quads(loaded, aspect, canvas)
            .into_iter()
            .chain(scene_quads(loaded, aspect, canvas))
            .chain(pause_quad(loaded, canvas))
            .chain(loaded.leaving.map(|(fields, _)| {
                let share = item_select::fill_share(fields);
                Quad::fill(window_rect(aspect, canvas), [share; 3], Blend::Subtract)
            }))
            .collect(),
        division: Division::of(jp),
    }
}

/// An effect's sprite `alpha` of the way from the previous tick to the current one, its point in
/// `at`'s space; `None` — clipped far.
fn billboard(
    sprite: &engine::effect::Sprite,
    alpha: f32,
    view: &engine::glam::Mat4,
    loaded: &Loaded,
) -> Option<Billboard> {
    let pos = sprite.last.as_vec3().lerp(sprite.pos.as_vec3(), alpha);
    let at = (*view * placed(sprite.at, alpha, loaded)).transform_point3(pos);
    if sprite.hidden(at.z) {
        return None;
    }
    let (texture, size, color) = match sprite.image {
        Some(image) => {
            let (texture, size) = loaded.images[usize::from(image)];
            (texture, size, sprite.color.map(texel))
        }
        None => (Renderer::WHITE, (1, 1), sprite.color.map(unit)),
    };
    Some(Billboard {
        texture,
        corners: sprite.corners(at, size),
        uv: FULL_UV,
        colors: [color; 4],
        blend: sprite.blend,
    })
}

/// The world matrix of `at` `alpha` of the way from the previous tick to the current one.
fn placed(at: engine::effect::At, alpha: f32, loaded: &Loaded) -> engine::glam::Mat4 {
    use engine::effect::At;
    let humans = &loaded.game.humans;
    match at {
        At::World => engine::glam::Mat4::IDENTITY,
        At::Model { human } => humans[human].root(alpha),
        At::Part { human, part } => humans[human].parts(alpha)[part],
    }
}

/// The HUD of the last tick in the canvas, back to front: the map behind it (the window darker
/// under it), its marks between the order table's priority 1 and 0.
fn hud_quads(loaded: &Loaded, aspect: f32, canvas: Vec2) -> Vec<Quad> {
    let hud = &loaded.game.shared.hud;
    let middle = canvas / 2.0;
    let sprite = |s: &engine::hud::Sprite| sprite_quad(s, &loaded.images, Vec2::ONE, canvas);
    let mut quads = Vec::new();
    let mut marks = Vec::new();
    if let Some(map) = &hud.map {
        let shade = [unit(map.shade); 3];
        quads.push(Quad::fill(
            window_rect(aspect, canvas),
            shade,
            Blend::Subtract,
        ));
        let (texture, (width, height)) = loaded.map_image;
        // The middle at the point, by whole pixels.
        let (left, top) = (
            middle.x - (width / 2) as f32,
            middle.y - (height / 2) as f32,
        );
        let map_at = |x: i32, grey: u8| {
            let left = left + x as f32;
            let rect = [left, top, left + width as f32, top + height as f32];
            Quad::image(texture, rect, [[texel(grey); 3]; 4])
        };
        quads.extend(map.dim.map(|x| map_at(x, engine::hud::MAP_DIM)));
        quads.push(map_at(map.x, 0x80));
        // A cross: both diagonals, 2 pixels each way.
        for &(at, color) in &map.marks {
            let color = color.map(unit);
            for i in -2..=2 {
                for (x, y) in [(at.x + i, at.y + i), (at.x - i, at.y + i)] {
                    let (x, y) = (middle.x + x as f32, middle.y + y as f32);
                    marks.push(Quad::fill([x, y, x + 1.0, y + 1.0], color, Blend::Opaque));
                }
            }
        }
    }
    let drawn = |d: &engine::hud::Drawn| match *d {
        engine::hud::Drawn::Sprite(ref s) => sprite(s),
        engine::hud::Drawn::Fill { from, to, color } => {
            let (from, to) = (from.as_vec2() + middle, to.as_vec2() + middle);
            Quad::fill([from.x, from.y, to.x, to.y], color.map(unit), Blend::Opaque)
        }
    };
    quads.extend(hud.drawn(true).map(drawn));
    quads.extend(marks);
    quads.extend(hud.drawn(false).map(drawn));
    quads
}

/// `s` of `images` in `canvas`, its point `points` canvas pixels.
fn sprite_quad(s: &engine::hud::Sprite, images: &Images, points: Vec2, canvas: Vec2) -> Quad {
    let (texture, size) = images[usize::from(s.image)];
    let (corners, uv) = s.corners(size);
    Quad {
        texture,
        corners: corners.map(|c| c * points + canvas / 2.0),
        uv,
        colors: [s.color.map(texel); 4],
        blend: s.blend,
    }
}

/// The pause sign, EU's and USA's in the middle of the canvas, Japan's at the top right.
fn pause_quad(loaded: &Loaded, canvas: Vec2) -> Option<Quad> {
    let pause = loaded.game.pause.as_ref()?;
    let edition = loaded.game.shared.tables.edition;
    let image = engine::pause::image(edition);
    let (texture, (width, height)) = loaded.images[usize::from(image)];
    let [x, y] = engine::pause::sign_at(&loaded.game.images[usize::from(image)], edition);
    let (left, top) = (canvas.x / 2.0 + x as f32, canvas.y / 2.0 + y as f32);
    Some(Quad::image(
        texture,
        [left, top, left + width as f32, top + height as f32],
        pause.colors().map(|c| c.map(texel)),
    ))
}

/// The screen's flashes, then a scene's bars across the window and its line in the middle of the
/// lower one.
fn scene_quads(loaded: &Loaded, aspect: f32, canvas: Vec2) -> Vec<Quad> {
    let game = &loaded.game;
    let middle = canvas / 2.0;
    let [left, top, right, bottom] = window_rect(aspect, canvas);
    let mut quads: Vec<_> = (game.shared.effects.flashes.iter())
        .map(|c| {
            let color = c.map(unit);
            Quad::fill([left, top, right, bottom], color, Blend::Add)
        })
        .collect();
    if !game.scenes.playing {
        return quads;
    }
    let video = game.shared.tables.video();
    let bar = middle.y - video.of(engine::cad::BAR_FROM_MIDDLE);
    for rect in [
        [left, top, right, bar],
        [left, canvas.y - bar, right, bottom],
    ] {
        quads.push(Quad::fill(
            rect,
            [unit(engine::cad::BAR_GREY); 3],
            Blend::Opaque,
        ));
    }
    let text = &game.scenes.text;
    let y = middle.y as i32 + video.of(engine::cad::TEXT_Y);
    if let (Some(font), Some(texture)) = (&game.font, loaded.font) {
        let x = middle.x as i32 - font.width(text) / 2;
        quads.extend(Quad::text(font, texture, x, y, text));
    }
    if let Some(atlas) = loaded.kanji {
        let line = engine::kanji::line(text);
        let left = middle.x - (line.len() * KANJI_WIDTH / 2) as f32;
        quads.extend(line.iter().enumerate().map(|(i, &slot)| {
            let x = left + (i * KANJI_WIDTH) as f32;
            let rect = [
                x,
                y as f32,
                x + KANJI_WIDTH as f32,
                (y + engine::kanji::ROWS as i32) as f32,
            ];
            kanji_quad(atlas, slot, rect)
        }));
    }
    quads
}

/// The width of a glyph of `engine::kanji`; the atlas holds this many a row.
const KANJI_WIDTH: usize = 16;
const KANJI_COLUMNS: usize = 64;

/// Japan's glyphs side by side, by their slots: white dots (0x7FFF), the rest clear.
fn kanji_atlas(renderer: &mut Renderer, device: &wgpu::Device, queue: &wgpu::Queue) -> TextureId {
    let (width, height) = kanji_atlas_size();
    let mut rgba = vec![[0, 0, 0, engine::tim::TRANSPARENT]; width * height];
    for slot in 0..engine::kanji::COUNT {
        let (left, top) = kanji_at(slot);
        for (y, dots) in engine::kanji::rows(slot).into_iter().enumerate() {
            for x in (0..KANJI_WIDTH).filter(|x| dots & (0x8000 >> x) != 0) {
                rgba[(top + y) * width + left + x] = [0xff, 0xff, 0xff, engine::tim::OPAQUE];
            }
        }
    }
    renderer.picture(device, queue, width, height, &rgba)
}

fn kanji_atlas_size() -> (usize, usize) {
    let rows = engine::kanji::COUNT.div_ceil(KANJI_COLUMNS);
    (KANJI_COLUMNS * KANJI_WIDTH, rows * engine::kanji::ROWS)
}

/// The atlas's pixel of the glyph's top left.
fn kanji_at(slot: usize) -> (usize, usize) {
    (
        slot % KANJI_COLUMNS * KANJI_WIDTH,
        slot / KANJI_COLUMNS * engine::kanji::ROWS,
    )
}

/// The glyph at `slot` of the atlas over `rect`, opaque and untinted, as the original draws a
/// scene's text.
fn kanji_quad(atlas: TextureId, slot: usize, rect: [f32; 4]) -> Quad {
    let (width, height) = kanji_atlas_size();
    let (left, top) = kanji_at(slot);
    Quad {
        texture: atlas,
        corners: corners(rect),
        uv: [
            left as f32 / width as f32,
            top as f32 / height as f32,
            (left + KANJI_WIDTH) as f32 / width as f32,
            (top + engine::kanji::ROWS) as f32 / height as f32,
        ],
        colors: [[texel(0xff); 3]; 4],
        blend: Blend::Opaque,
    }
}

/// The whole window of `aspect` in `canvas` pixels, a pixel past each edge: the canvas sits on
/// whole window pixels.
fn window_rect(aspect: f32, canvas: Vec2) -> [f32; 4] {
    let middle = canvas / 2.0;
    let half = middle * engine::widen(aspect) + 1.0;
    [
        middle.x - half.x,
        middle.y - half.y,
        middle.x + half.x,
        middle.y + half.y,
    ]
}

/// The loading signs on the GPU: their textures and places, and whether they fade.
pub struct Signs {
    quads: Vec<(TextureId, [f32; 4])>,
    fades: bool,
}

impl Signs {
    pub fn new(
        loading: &Loading,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Self {
        let quads = (loading.signs.iter())
            .map(|sign| {
                let texture = renderer.texture(device, queue, sign.width, sign.height, &sign.image);
                let [left, top] = sign.at;
                let rect = [
                    left,
                    top,
                    left + sign.width as f32,
                    top + sign.height as f32,
                ];
                (texture, rect)
            })
            .collect();
        Self {
            quads,
            fades: loading.fades,
        }
    }

    /// The signs `shown` after they appeared.
    pub fn quads(&self, shown: Duration, video: edition::Video) -> Vec<Quad> {
        let level = Loading::level(self.fades, shown.as_secs_f32(), video);
        (self.quads.iter())
            .map(|&(texture, rect)| Quad::image(texture, rect, [[level; 3]; 4]))
            .collect()
    }

    pub fn free(self, renderer: &mut Renderer) {
        for (texture, _) in self.quads {
            renderer.free_texture(texture);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::canvas;

    /// At 4:3 the window is the canvas, at 2:1 it reaches 80 canvas pixels past each side; a pixel
    /// more each way.
    #[test]
    fn window_rect_covers_the_window() {
        let pal = canvas(edition::Video::Pal);
        assert_eq!(window_rect(4.0 / 3.0, pal), [-1.0, -1.0, 321.0, 257.0]);
        assert_eq!(window_rect(2.0, pal), [-81.0, -1.0, 401.0, 257.0]);
    }

    /// The atlas holds the glyphs by rows of 64: the last one inside it.
    #[test]
    fn kanji_atlas_holds_every_glyph() {
        assert_eq!(
            kanji_at(KANJI_COLUMNS + 1),
            (KANJI_WIDTH, engine::kanji::ROWS)
        );
        let (width, height) = kanji_atlas_size();
        let (left, top) = kanji_at(engine::kanji::COUNT - 1);
        assert!((left + KANJI_WIDTH <= width) && (top + engine::kanji::ROWS <= height));
    }
}
