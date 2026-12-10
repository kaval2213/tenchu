//! Renderer: models in 3D over the whole window, sprites among them, then textured and filled quads
//! on the 320×256 canvas over them; the canvas is the 4:3 rectangle in the middle, a quad reaching
//! past it covers the window there.

use std::collections::HashMap;
use std::ops::Range;

use engine::ASPECT;
use engine::edition::Video;
pub use engine::effect::Blend;
use engine::font::Font;
use engine::glam::{Mat4, Vec2, Vec3, Vec4};
use engine::texture::Textures;
use engine::tmd::{Mesh, Polygon};
use wgpu::util::{DeviceExt, TextureDataOrder};

pub const CANVAS_WIDTH: f32 = 320.0;
/// The edition's screen in canvas pixels.
pub fn canvas(video: Video) -> Vec2 {
    Vec2::new(CANVAS_WIDTH, f32::from(video.lines()))
}

/// The original's projection distance, in canvas pixels.
pub const PROJECTION_H: f32 = 300.0;
/// Nearest drawn view z: `H / 2`, where the GTE's divide overflows and the original's renderer
/// drops the polygon. Nearer, a part the eye passes through in first person fills the screen.
const NEAR: f32 = PROJECTION_H / 2.0;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// A quad's corners (as `Quad::corners`) in its two triangles, both clockwise on the screen.
const QUAD_TRIANGLES: [usize; 6] = [0, 1, 2, 2, 1, 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureId(Key);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelId(Key);

/// A resource's slot in `Slots` and the slot's generation when it went there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    slot: u32,
    generation: u32,
}

/// Resources by `Key`: a new one takes the first free slot; a slot's generation grows when it is
/// freed, so an old key finds nothing.
struct Slots<T>(Vec<(u32, Option<T>)>);

impl<T> Slots<T> {
    fn insert(&mut self, value: T) -> Key {
        let slot = match self.0.iter().position(|(_, held)| held.is_none()) {
            Some(slot) => slot,
            None => {
                self.0.push((0, None));
                self.0.len() - 1
            }
        };
        self.0[slot].1 = Some(value);
        Key {
            slot: slot as u32,
            generation: self.0[slot].0,
        }
    }

    fn get(&self, key: Key) -> Option<&T> {
        let (generation, held) = self.0.get(key.slot as usize)?;
        held.as_ref().filter(|_| *generation == key.generation)
    }

    fn remove(&mut self, key: Key) -> Option<T> {
        let (generation, held) = self.0.get_mut(key.slot as usize)?;
        if *generation != key.generation {
            return None;
        }
        *generation += 1;
        held.take()
    }

    fn live(&self) -> usize {
        self.0.iter().filter(|(_, held)| held.is_some()).count()
    }
}

/// An image bound with the sampler of each kind of user.
struct GpuTexture {
    texture: wgpu::Texture,
    quad: wgpu::BindGroup,
    model: wgpu::BindGroup,
}

/// A model's triangles in one vertex buffer, in runs of one texture and blend each.
struct GpuModel {
    vertices: wgpu::Buffer,
    runs: Vec<(TextureId, Blend, Range<u32>)>,
    /// The textures this model uploaded itself; the others of its runs are other models' of the
    /// same `models` call.
    uploaded: Vec<TextureId>,
}

/// A model in one frame: part-to-view matrices (PS1 view space: x right, y down, z forward).
pub struct Draw {
    pub model: ModelId,
    pub parts: Vec<Mat4>,
    pub sort: Sort,
}

/// Where the PS1 sorts a model's polygons in its OT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    /// A map object; `near` — in the map's nearest bin (`MapObject::near`).
    Map { near: bool },
    /// A body or a weapon in its hands: `i` — the body's place in the original's draw list, the
    /// player first; `zmax` — sorted by its far corner (the largest `SZ`).
    Body { i: u16, zmax: bool },
    /// Among the others by depth alone.
    Other,
}

impl Sort {
    /// Body `i` with its model's origin at view z `root`: the root's screen z (`SZ / 16`) from 300
    /// on sorts by the far corner.
    pub fn body(i: u16, root: f32) -> Self {
        Self::Body {
            i,
            zmax: root >= 300.0 * 16.0,
        }
    }

    /// `render.wgsl`'s `sorts`: `SORT_MAP`, `SORT_NEAR_MAP`, a body from `SORT_BODY` (`SORT_ZMAX`
    /// set if `zmax`), the others 0.
    fn code(self) -> u32 {
        match self {
            Self::Other => 0,
            Self::Map { near: false } => SORT_MAP,
            Self::Map { near: true } => SORT_NEAR_MAP,
            Self::Body { i, zmax } => (SORT_BODY + u32::from(i)) | if zmax { SORT_ZMAX } else { 0 },
        }
    }
}

const SORT_MAP: u32 = 1;
const SORT_NEAR_MAP: u32 = 2;
const SORT_BODY: u32 = 3;
const SORT_ZMAX: u32 = 1 << 16;
/// The key target where no map polygon is drawn: below every tag.
const NO_MAP: f32 = -1.0;
/// The map sorts its nearest bin this many tags farther.
const NEAR_MAP_TAGS: i32 = 55;
/// How many times the original's division quarters a polygon of the map at most.
const DIVISIONS: u32 = 2;
/// The OT key per pixel of map polygons.
const KEY: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// How the original divides a polygon of the nearest map bin: whole from `OTZ` (z̄ / 4) `otz` on,
/// below it into quarters while its screen box is `size` or more across. Default — never: no map.
#[derive(Clone, Copy, Debug, Default)]
pub struct Division {
    otz: i32,
    size: i32,
}

impl Division {
    /// MAIN's: a screen box of 512 is past the screen; Japan's GAME's.
    pub fn of(jp: bool) -> Self {
        match jp {
            false => Self {
                otz: 0x25A,
                size: 0x200,
            },
            true => Self {
                otz: 0x226,
                size: 16,
            },
        }
    }
}

/// The OT tag a map polygon (`sort` `Map`) puts at its point `st` (corners 0, 1, 2, 3 at (0, 0),
/// (1, 0), (0, 1), (1, 1)), as `render.wgsl`'s `map_key`: `corners` — a quad's four or a triangle's
/// three as PS1 screen x, y times view z, and view z (`SZ`). Far — the largest `SZ` of corners 0-2
/// / 16. Near — `OTZ` / 4 whole, else `SZ` of the last corner of the quarter holding `st` / 16,
/// then 55 tags farther.
#[cfg(test)]
fn map_key(near: bool, corners: &[Vec3], mut st: Vec2, division: Division) -> i32 {
    let sz = |q: &Vec3| q.z.floor() as i32;
    if !near {
        return corners[..3].iter().map(sz).max().expect("three corners") >> 4;
    }
    let sum: i32 = corners.iter().map(sz).sum();
    let otz = match corners.len() {
        4 => (sum * 0x100) >> 12,
        _ => (sum * 0x155) >> 12,
    };
    if otz >= division.otz {
        return (otz >> 2) + NEAR_MAP_TAGS;
    }
    let mut piece = corners.to_vec();
    for _ in 0..DIVISIONS {
        let screen = piece.iter().map(|q| (q.truncate() / q.z).floor());
        let (lo, hi) = screen.fold((Vec2::MAX, Vec2::MIN), |(lo, hi), s| (lo.min(s), hi.max(s)));
        let box_size = (hi - lo).as_ivec2();
        if (box_size.x < division.size) && (box_size.y < division.size) {
            break;
        }
        (piece, st) = quarter(&piece, st);
    }
    (sz(piece.last().expect("a corner")) >> 4) + NEAR_MAP_TAGS
}

/// Whether a polygon of body `i` (`corners` 0-2 as `map_key` takes them) shows over a map polygon
/// whose `map_key` is `map`, as `render.wgsl`'s `fs_body`: its tag (with `zmax` the largest `SZ` /
/// 16, else `((ΣSZ >> 2) + (ΣSZ >> 4)) >> 4`, then `−i`) drawn after the map's, a larger one —
/// before; at the same tag the map, sorted first, is on top.
#[cfg(test)]
fn over_map(i: u16, zmax: bool, corners: &[Vec3], map: i32) -> bool {
    let sz = corners[..3].iter().map(|q| q.z.floor() as i32);
    let key = match zmax {
        true => sz.max().expect("three corners") >> 4,
        false => {
            let sum: i32 = sz.sum();
            ((sum >> 2) + (sum >> 4)) >> 4
        }
    };
    key - i32::from(i) < map
}

/// The piece of the original's division of `p` holding `st`, and `st` in it. A quad: four, corners
/// at its corners, edge midpoints and the middle of its diagonal 0-3, in its turn. A triangle: at
/// corner 0 (0, m01, m02), the middle (m12, m01, m02), corner 1 (m12, m01, 1), corner 2 (m12, 2,
/// m02).
#[cfg(test)]
fn quarter(p: &[Vec3], st: Vec2) -> (Vec<Vec3>, Vec2) {
    let mid = |a: usize, b: usize| (p[a] + p[b]) / 2.0;
    if let [p0, p1, p2, p3] = *p {
        // Row by row, as the corners.
        let grid = [
            p0,
            mid(0, 1),
            p1,
            mid(0, 2),
            mid(0, 3),
            mid(1, 3),
            p2,
            mid(2, 3),
            p3,
        ];
        let at = st.cmpge(Vec2::splat(0.5));
        let (i, j) = (usize::from(at.x), usize::from(at.y));
        let k = i + 3 * j;
        let piece = vec![grid[k], grid[k + 1], grid[k + 3], grid[k + 4]];
        return (piece, st * 2.0 - Vec2::new(i as f32, j as f32));
    }
    let (m01, m02, m12) = (mid(0, 1), mid(0, 2), mid(1, 2));
    let rest = 2.0 - 2.0 * (st.x + st.y);
    if st.x >= 0.5 {
        (vec![m12, m01, p[1]], Vec2::new(rest, 2.0 * st.x - 1.0))
    } else if st.y >= 0.5 {
        (vec![m12, p[2], m02], Vec2::new(2.0 * st.y - 1.0, rest))
    } else if st.x + st.y <= 0.5 {
        (vec![p[0], m01, m02], st * 2.0)
    } else {
        (vec![m12, m01, m02], Vec2::ONE - 2.0 * Vec2::new(st.y, st.x))
    }
}

/// A textured quad in view space facing the eye: drawn after the models, depth-tested without
/// writing, far to near.
pub struct Billboard {
    pub texture: TextureId,
    /// Top left, top right, bottom left, bottom right.
    pub corners: [Vec3; 4],
    /// As `Quad::uv`.
    pub uv: [f32; 4],
    /// Texel multiplier per channel at each corner, as `Quad::colors`.
    pub colors: [[f32; 3]; 4],
    pub blend: Blend,
}

/// What one frame draws.
#[derive(Default)]
pub struct Frame {
    pub models: Vec<Draw>,
    /// `Effects::scrolls`: how far each scrolling image has moved under the models' polygons.
    pub scrolls: Vec<Vec2>,
    pub sprites: Vec<Billboard>,
    pub quads: Vec<Quad>,
    /// The edition's division of near map polygons.
    pub division: Division,
}

pub struct Quad {
    pub texture: TextureId,
    /// Canvas pixels: top left, top right, bottom left, bottom right; beyond the canvas — over the
    /// window's borders.
    pub corners: [Vec2; 4],
    /// Texture coordinates 0..1: left, top, right, bottom.
    pub uv: [f32; 4],
    /// Texel multiplier per channel at each corner: 1.0 leaves the texel as is (0x80 in the
    /// original).
    pub colors: [[f32; 3]; 4],
    pub blend: Blend,
}

/// The corners of a rectangle: left, top, right, bottom.
pub fn corners([left, top, right, bottom]: [f32; 4]) -> [Vec2; 4] {
    [
        Vec2::new(left, top),
        Vec2::new(right, top),
        Vec2::new(left, bottom),
        Vec2::new(right, bottom),
    ]
}

/// The whole texture, as `Quad::uv`.
pub const FULL_UV: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// A channel of a texel multiplier: 0x80 leaves the texel as is.
pub fn texel(c: u8) -> f32 {
    f32::from(c) / 128.0
}

/// A channel of an untextured colour: 0xFF is full.
pub fn unit(c: u8) -> f32 {
    f32::from(c) / 255.0
}

impl Quad {
    /// Untextured quad of one colour (1.0 = 255).
    pub fn fill(rect: [f32; 4], color: [f32; 3], blend: Blend) -> Self {
        Self {
            texture: Renderer::WHITE,
            corners: corners(rect),
            uv: FULL_UV,
            colors: [color; 4],
            blend,
        }
    }

    /// The whole of `texture` over `rect`, opaque.
    pub fn image(texture: TextureId, rect: [f32; 4], colors: [[f32; 3]; 4]) -> Self {
        Self {
            texture,
            corners: corners(rect),
            uv: FULL_UV,
            colors,
            blend: Blend::Opaque,
        }
    }

    /// `text` at `x`, `y` in `font`, its image `texture`.
    pub fn text(font: &Font, texture: TextureId, x: i32, y: i32, text: &[u8]) -> Vec<Self> {
        (font.print(x, y, text).into_iter())
            .map(|g| Self {
                texture,
                corners: corners(g.rect),
                uv: g.uv,
                colors: [[texel(engine::font::GREY); 3]; 4],
                blend: Blend::Opaque,
            })
            .collect()
    }
}

/// The pipelines of one kind of primitive: every texel of an opaque one; of a semi-transparent one,
/// the texels without STP, then those with STP blending.
struct Pipelines {
    all: wgpu::RenderPipeline,
    solid: wgpu::RenderPipeline,
    add: wgpu::RenderPipeline,
    subtract: wgpu::RenderPipeline,
    half: wgpu::RenderPipeline,
    quarter: wgpu::RenderPipeline,
}

impl Pipelines {
    /// `pipeline(texels, blend, STP_ALPHA)`, `texels` — the suffix of the fragment entry point
    /// (`all`, `solid`, `stp`).
    fn new(pipeline: impl Fn(&str, Option<wgpu::BlendState>, f64) -> wgpu::RenderPipeline) -> Self {
        use wgpu::{BlendFactor, BlendOperation};
        let blend = |src_factor, dst_factor, operation| {
            let component = wgpu::BlendComponent {
                src_factor,
                dst_factor,
                operation,
            };
            Some(wgpu::BlendState {
                color: component,
                alpha: component,
            })
        };
        let (one, alpha) = (BlendFactor::One, BlendFactor::SrcAlpha);
        Self {
            all: pipeline("all", None, 1.0),
            solid: pipeline("solid", None, 1.0),
            add: pipeline("stp", blend(one, one, BlendOperation::Add), 1.0),
            subtract: pipeline("stp", blend(one, one, BlendOperation::ReverseSubtract), 1.0),
            half: pipeline(
                "stp",
                blend(alpha, BlendFactor::OneMinusSrcAlpha, BlendOperation::Add),
                0.5,
            ),
            quarter: pipeline("stp", blend(alpha, one, BlendOperation::Add), 0.25),
        }
    }

    fn draw(
        &self,
        pass: &mut wgpu::RenderPass,
        blend: Blend,
        vertices: Range<u32>,
        instances: Range<u32>,
    ) {
        let stp = match blend {
            Blend::Opaque => None,
            Blend::Add => Some(&self.add),
            Blend::Subtract => Some(&self.subtract),
            Blend::Half => Some(&self.half),
            Blend::Quarter => Some(&self.quarter),
        };
        let first = if stp.is_some() {
            &self.solid
        } else {
            &self.all
        };
        for pipeline in [Some(first), stp].into_iter().flatten() {
            pass.set_pipeline(pipeline);
            pass.draw(vertices.clone(), instances.clone());
        }
    }
}

pub struct Renderer {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    /// Quads: nearest, level 0 only, as the PS1.
    nearest: wgpu::Sampler,
    /// Models: trilinear with 16× anisotropy; `fs_model` keeps texels square where they are larger
    /// than pixels.
    smooth: wgpu::Sampler,
    /// Models' scrolling images and whole pages (u across the page's edge): `smooth` round the
    /// edges.
    repeat: wgpu::Sampler,
    textures: Slots<GpuTexture>,
    quads: Pipelines,
    sprites: Pipelines,
    /// Part-to-clip matrices, one array for all models of a frame.
    parts_layout: wgpu::BindGroupLayout,
    model: wgpu::RenderPipeline,
    /// Opaque runs of bodies (`Sort::Body`), after the others', against the map's key.
    body: wgpu::RenderPipeline,
    /// The map's OT key and depth per sample (the second and third of `targets`), read by `body`.
    map_layout: wgpu::BindGroupLayout,
    /// Semi-transparent runs of models, sorted with the sprites.
    translucent: Pipelines,
    models: Slots<GpuModel>,
    /// Colour, map OT key and map depth (`KEY`) and depth of models, `samples` each; the colour
    /// resolved into the frame, unused at 1 sample.
    targets: Option<[wgpu::Texture; 4]>,
    /// MSAA of models: 4, which every renderable format supports, but 1 on GL, where wgpu-hal
    /// cannot sample multisampled textures (`map_layout`).
    samples: u32,
}

const VERTEX_FLOATS: usize = 7;
/// Clip position, uv, colour.
const SPRITE_FLOATS: usize = 4 + 2 + 3;
/// Position, uv, colour multiplier, part index, scroll index (0 — none, else
/// `Frame::scrolls[i − 1]`), the polygon's corners (a triangle's fourth unused), the vertex's
/// corner as `map_key`'s `st`, the polygon's corner count.
const MODEL_VERTEX_BYTES: usize = (3 + 2 + 3 + 1 + 1 + 4 * 3 + 2 + 1) * 4;
/// The corner of a polygon as `map_key`'s `st`.
const CORNER_ST: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];

impl Renderer {
    /// One white STP texel: untextured quads blend whole, as untextured semi-transparent primitives
    /// do.
    pub const WHITE: TextureId = TextureId(Key {
        slot: 0,
        generation: 0,
    });

    /// `format` must not be sRGB: the PS1 blends stored values, not linear light.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        backend: wgpu::Backend,
    ) -> Self {
        let samples = match backend {
            wgpu::Backend::Gl => 1,
            _ => 4,
        };
        let source = include_str!("render.wgsl");
        let source = match samples {
            1 => source.replace("texture_multisampled_2d", "texture_2d"),
            _ => source.to_owned(),
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.wgsl"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let storage = wgpu::BufferBindingType::Storage { read_only: true };
        let parts_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                buffer(0, storage),
                buffer(1, storage),
                buffer(2, storage),
                buffer(3, wgpu::BufferBindingType::Uniform),
            ],
        });
        let model_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout), Some(&parts_layout)],
            immediate_size: 0,
        });
        let map_target = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: samples > 1,
            },
            count: None,
        };
        let map_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[map_target(0), map_target(1)],
        });
        let body_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout), Some(&parts_layout), Some(&map_layout)],
            immediate_size: 0,
        });
        let quad_attributes =
            wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x3];
        let sprite_attributes =
            wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Float32x3];
        let model_attributes = wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x2,
            2 => Float32x3,
            3 => Uint32,
            4 => Uint32,
            5 => Float32x3,
            6 => Float32x3,
            7 => Float32x3,
            8 => Float32x3,
            9 => Float32x2,
            10 => Uint32,
        ];
        let pipeline = |spec: Spec| spec.build(device, &shader, format, samples);
        // Sprites: in the models' pass, behind what is nearer, texels as crisp as the models'.
        let pipelines = |sprite: bool| {
            Pipelines::new(|texels, blend, stp_alpha| {
                let (vertex, floats, attributes) = match sprite {
                    false => ("vs", VERTEX_FLOATS, &quad_attributes[..]),
                    true => ("vs_sprite", SPRITE_FLOATS, &sprite_attributes[..]),
                };
                pipeline(Spec {
                    layout: &pipeline_layout,
                    vertex,
                    stride: floats * size_of::<f32>(),
                    attributes,
                    primitive: wgpu::PrimitiveState::default(),
                    depth_write: sprite.then_some(false),
                    key: false,
                    fragment: &format!("fs_{texels}"),
                    constants: &[
                        ("CRISP", f64::from(u8::from(sprite))),
                        ("STP_ALPHA", stp_alpha),
                    ],
                    blend,
                })
            })
        };
        let model = |layout, fragment: &str, blend, stp_alpha, depth_write, key| {
            pipeline(Spec {
                layout,
                vertex: "vs_model",
                stride: MODEL_VERTEX_BYTES,
                attributes: &model_attributes,
                // The PS1 drops polygons whose screen corners 0-1-2 turn anticlockwise
                // (`nclip ≤ 0`).
                primitive: wgpu::PrimitiveState {
                    front_face: wgpu::FrontFace::Cw,
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_write: Some(depth_write),
                key,
                fragment,
                constants: &[
                    ("STP_ALPHA", stp_alpha),
                    ("SORT_MAP", f64::from(SORT_MAP)),
                    ("SORT_NEAR_MAP", f64::from(SORT_NEAR_MAP)),
                    ("SORT_BODY", f64::from(SORT_BODY)),
                    ("SORT_ZMAX", f64::from(SORT_ZMAX)),
                    ("NO_MAP", f64::from(NO_MAP)),
                    ("NEAR_MAP_TAGS", f64::from(NEAR_MAP_TAGS)),
                    ("DIVISIONS", f64::from(DIVISIONS)),
                ],
                blend,
            })
        };
        let smooth = wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            ..Default::default()
        };
        let mut renderer = Self {
            quads: pipelines(false),
            sprites: pipelines(true),
            model: model(&model_layout, "fs_model_all", None, 1.0, true, true),
            body: model(&body_layout, "fs_body", None, 1.0, true, false),
            translucent: Pipelines::new(|texels, blend, stp_alpha| {
                let fragment = format!("fs_model_{texels}");
                model(&model_layout, &fragment, blend, stp_alpha, false, false)
            }),
            nearest: device.create_sampler(&wgpu::SamplerDescriptor {
                lod_max_clamp: 0.0,
                ..Default::default()
            }),
            smooth: device.create_sampler(&smooth),
            repeat: device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                ..smooth
            }),
            format,
            layout,
            textures: Slots(Vec::new()),
            parts_layout,
            map_layout,
            models: Slots(Vec::new()),
            targets: None,
            samples,
        };
        let white = renderer.texture(device, queue, 1, 1, &[[0xff, 0xff, 0xff, engine::tim::STP]]);
        debug_assert_eq!(white, Self::WHITE);
        renderer
    }

    /// RGBA8 rows top to bottom, alpha as `engine::tim` decodes it.
    pub fn texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: usize,
        height: usize,
        rgba: &[[u8; 4]],
    ) -> TextureId {
        let levels = mips(width, height, rgba);
        self.upload(device, queue, (width, height), &levels, false)
    }

    /// `texture` without mips, for quads, that `write` rewrites.
    pub fn picture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: usize,
        height: usize,
        rgba: &[[u8; 4]],
    ) -> TextureId {
        self.upload(device, queue, (width, height), &[rgba.to_vec()], false)
    }

    /// New texels of a `picture`, all of them.
    pub fn write(&self, queue: &wgpu::Queue, picture: TextureId, rgba: &[[u8; 4]]) {
        let texture = &self.gpu_texture(picture).texture;
        let size = texture.size();
        queue.write_texture(
            texture.as_image_copy(),
            rgba.as_flattened(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 4),
                rows_per_image: None,
            },
            size,
        );
    }

    /// `levels` from level 0 down; `repeat` — models sample it round the edges.
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (width, height): (usize, usize),
        levels: &[Vec<[u8; 4]>],
        repeat: bool,
    ) -> TextureId {
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: width as u32,
                    height: height as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: levels.len() as u32,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            TextureDataOrder::LayerMajor,
            levels.concat().as_flattened(),
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = |sampler| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        };
        let texture = GpuTexture {
            quad: group(&self.nearest),
            model: group(if repeat { &self.repeat } else { &self.smooth }),
            texture,
        };
        TextureId(self.textures.insert(texture))
    }

    /// Frees a texture of `texture` or `picture`; drawing it after this panics.
    pub fn free_texture(&mut self, texture: TextureId) {
        assert_ne!(texture, Self::WHITE, "the white texture stays");
        self.textures
            .remove(texture.0)
            .expect("a texture is freed once");
    }

    /// Frees `models` and the textures they uploaded: all of one `models` call together, the others
    /// of it would draw freed textures.
    pub fn free_models(&mut self, models: &[ModelId]) {
        for &model in models {
            let model = self.models.remove(model.0).expect("a model is freed once");
            for texture in model.uploaded {
                self.free_texture(texture);
            }
        }
    }

    /// Textures and models not freed yet, `WHITE` among them.
    pub fn live(&self) -> usize {
        self.textures.live() + self.models.live()
    }

    fn gpu_texture(&self, texture: TextureId) -> &GpuTexture {
        self.textures
            .get(texture.0)
            .expect("a texture is drawn before it is freed")
    }

    fn gpu_model(&self, model: ModelId) -> &GpuModel {
        self.models
            .get(model.0)
            .expect("a model is drawn before it is freed")
    }

    /// Uploads each model once: a model is the meshes of its parts, their textured polygons must
    /// resolve in `textures`. Images the models share are uploaded once.
    pub fn models<'a, M: IntoIterator<Item = &'a Mesh>>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        textures: &Textures,
        models: impl IntoIterator<Item = M>,
    ) -> Vec<ModelId> {
        let mut uploaded = HashMap::new();
        models
            .into_iter()
            .map(|parts| self.model(device, queue, textures, &mut uploaded, parts))
            .collect()
    }

    /// Clears `target` (`size` in pixels) to black, draws the models and the sprites among them,
    /// then the quads in order, each over the previous ones; `canvas` — the edition's screen.
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (u32, u32),
        frame: &Frame,
        canvas: Vec2,
    ) {
        self.draw_models(device, encoder, target, size, frame, canvas);
        let quads = &frame.quads;
        if quads.is_empty() {
            return;
        }
        let ndc = canvas_to_ndc(size, canvas);
        let vertices: Vec<f32> = quads.iter().flat_map(|q| quad_vertices(q, ndc)).collect();
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &vertices
                .iter()
                .flat_map(|value| value.to_ne_bytes())
                .collect::<Vec<u8>>(),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_vertex_buffer(0, vertices.slice(..));
        for (quad, first) in quads.iter().zip((0..).step_by(QUAD_TRIANGLES.len())) {
            pass.set_bind_group(0, &self.gpu_texture(quad.texture).quad, &[]);
            let vertices = first..first + QUAD_TRIANGLES.len() as u32;
            self.quads.draw(&mut pass, quad.blend, vertices, 0..1);
        }
    }
}

/// The bytes of `key`'s run; a new key starts a run after the others, so runs keep the polygons'
/// order, as the OT does.
fn run<K: PartialEq>(runs: &mut Vec<(K, Vec<u8>)>, key: K) -> &mut Vec<u8> {
    let i = match runs.iter().position(|(k, _)| *k == key) {
        Some(i) => i,
        None => {
            runs.push((key, Vec::new()));
            runs.len() - 1
        }
    };
    &mut runs[i].1
}

/// The GPU blends only the texels with STP: a semi-transparent polygon of an image without them is
/// opaque.
fn drawn_blend(blend: Blend, texels: &[[u8; 4]]) -> Blend {
    match texels.iter().any(|t| t[3] == engine::tim::STP) {
        true => blend,
        false => Blend::Opaque,
    }
}

/// Whether `polygon` faces the eye from anywhere: the PS1 culls a quad whole by the turn of
/// corners 0-1-2 alone, and corners on one line never turn.
fn ever_faces(mesh: &Mesh, polygon: &Polygon) -> bool {
    let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(mesh.vertices[usize::from(polygon.vertices[i])]));
    (b - a).cross(c - a) != Vec3::ZERO
}

impl Renderer {
    fn model<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        textures: &Textures,
        uploaded: &mut HashMap<engine::texture::TextureKey, TextureId>,
        parts: impl IntoIterator<Item = &'a Mesh>,
    ) -> ModelId {
        let mut by_texture = Vec::new();
        for (part, mesh) in parts.into_iter().enumerate() {
            for polygon in mesh.polygons.iter().filter(|p| ever_faces(mesh, p)) {
                // The GPU modulates a texel by colour / 0x80 and draws an untextured colour as is.
                let (key, uv, one) = match polygon.texture {
                    None => (None, [[0.0; 2]; 4], 255.0),
                    Some(_) => {
                        let (key, uv) = textures
                            .resolve(polygon)
                            .expect("callers pass only models whose textures resolve");
                        (Some(key), uv, 128.0)
                    }
                };
                let corners: &[usize] = match polygon.quad {
                    true => &QUAD_TRIANGLES,
                    false => &QUAD_TRIANGLES[..3],
                };
                let scroll = key
                    .and_then(|key| textures.scroll(key))
                    .map_or(0, |i| i + 1);
                let bytes = run(&mut by_texture, (key, polygon.blend()));
                let count = if polygon.quad { 4 } else { 3 };
                let polygon_corners: Vec<f32> = (0..4)
                    .flat_map(|c| mesh.vertices[usize::from(polygon.vertices[c.min(count - 1)])])
                    .collect();
                for &c in corners {
                    let [x, y, z] = mesh.vertices[usize::from(polygon.vertices[c])];
                    let [u, v] = uv[c];
                    let [r, g, b] = polygon.colors[c].map(|v| f32::from(v) / one);
                    for value in [x, y, z, u, v, r, g, b] {
                        bytes.extend(value.to_ne_bytes());
                    }
                    bytes.extend((part as u32).to_ne_bytes());
                    bytes.extend((scroll as u32).to_ne_bytes());
                    for value in polygon_corners.iter().chain(&CORNER_ST[c]) {
                        bytes.extend(value.to_ne_bytes());
                    }
                    bytes.extend((count as u32).to_ne_bytes());
                }
            }
        }
        let mut vertices = Vec::new();
        let mut runs = Vec::new();
        let mut own = Vec::new();
        for ((key, blend), bytes) in by_texture {
            let blend = match key {
                Some(key) if blend != Blend::Opaque => drawn_blend(blend, &textures.image(key).2),
                _ => blend,
            };
            let texture = match key {
                None => Self::WHITE,
                Some(key) => match uploaded.get(&key) {
                    Some(&id) => id,
                    None => {
                        let (width, height, rgba) = textures.image(key);
                        let repeat = textures.scroll(key).is_some() || textures.whole_page(key);
                        let levels = mips(width, height, &rgba);
                        let id = self.upload(device, queue, (width, height), &levels, repeat);
                        uploaded.insert(key, id);
                        own.push(id);
                        id
                    }
                },
            };
            let first = (vertices.len() / MODEL_VERTEX_BYTES) as u32;
            vertices.extend(bytes);
            runs.push((
                texture,
                blend,
                first..(vertices.len() / MODEL_VERTEX_BYTES) as u32,
            ));
        }
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &vertices,
            usage: wgpu::BufferUsages::VERTEX,
        });
        ModelId(self.models.insert(GpuModel {
            vertices,
            runs,
            uploaded: own,
        }))
    }

    /// Clears `target` and the depth buffer, draws the opaque runs of `frame`'s models, bodies last
    /// over the map by their OT key (`fs_body`), then the semi-transparent runs and its sprites far
    /// to near (by the view z of a model's part 0 and a sprite's first corner).
    fn draw_models(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        (width, height): (u32, u32),
        frame: &Frame,
        canvas: Vec2,
    ) {
        let (models, sprites) = (&frame.models, &frame.sprites);
        let descriptor = |format| wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: self.samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: match format == KEY {
                true => {
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
                }
                false => wgpu::TextureUsages::RENDER_ATTACHMENT,
            },
            view_formats: &[],
        };
        if self
            .targets
            .as_ref()
            .is_none_or(|[color, ..]| (color.width(), color.height()) != (width, height))
        {
            self.targets =
                Some([self.format, KEY, KEY, DEPTH].map(|f| device.create_texture(&descriptor(f))));
        }
        let [color, key, map_depth, depth] = (self.targets.as_ref().unwrap())
            .each_ref()
            .map(|t| t.create_view(&Default::default()));
        let (color, resolve_target) = match self.samples {
            1 => (target, None),
            _ => (&color, Some(target)),
        };
        let attachment = |view, clear: f64| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: clear,
                        ..wgpu::Color::BLACK
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[
                attachment(color, 0.0),
                attachment(&key, f64::from(NO_MAP)),
                attachment(&map_depth, 0.0),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        let widen = engine::widen(width as f32 / height as f32);
        let projection = projection(widen, canvas);
        // Opaque runs of models but bodies, then bodies', then semi-transparent runs and the
        // sprites far to near.
        let mut bodies = Vec::new();
        let mut layers = Vec::new();
        let parts = (!models.is_empty())
            .then(|| self.parts(device, &projection, canvas / 2.0 * widen, frame));
        if let Some(parts) = &parts {
            pass.set_pipeline(&self.model);
            pass.set_bind_group(1, parts, &[]);
            let mut first_part = 0;
            for draw in models {
                let gpu = self.gpu_model(draw.model);
                pass.set_vertex_buffer(0, gpu.vertices.slice(..));
                // The instance index is where the model's matrices start.
                let instances = first_part..first_part + 1;
                for (run, (texture, blend, vertices)) in gpu.runs.iter().enumerate() {
                    if *blend != Blend::Opaque {
                        let z = draw.parts[0].w_axis.z;
                        layers.push((z, Layer::Model(gpu, run, instances.clone())));
                    } else if let Sort::Body { .. } = draw.sort {
                        bodies.push((gpu, run, instances.clone()));
                    } else {
                        pass.set_bind_group(0, &self.gpu_texture(*texture).model, &[]);
                        pass.draw(vertices.clone(), instances.clone());
                    }
                }
                first_part += draw.parts.len() as u32;
            }
        }
        drop(pass);
        let map = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.map_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&key),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&map_depth),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                resolve_target,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: match resolve_target {
                        Some(_) => wgpu::StoreOp::Discard,
                        None => wgpu::StoreOp::Store,
                    },
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        if let Some(parts) = &parts {
            pass.set_pipeline(&self.body);
            pass.set_bind_group(1, parts, &[]);
            pass.set_bind_group(2, &map, &[]);
            for (gpu, run, instances) in bodies {
                let (texture, _, vertices) = &gpu.runs[run];
                pass.set_vertex_buffer(0, gpu.vertices.slice(..));
                pass.set_bind_group(0, &self.gpu_texture(*texture).model, &[]);
                pass.draw(vertices.clone(), instances);
            }
        }
        layers
            .extend((sprites.iter().enumerate()).map(|(i, s)| (s.corners[0].z, Layer::Sprite(i))));
        layers.sort_by(|a, b| b.0.total_cmp(&a.0));
        let vertices: Vec<u8> = sprites
            .iter()
            .flat_map(|sprite| sprite_vertices(&projection, sprite))
            .flat_map(f32::to_ne_bytes)
            .collect();
        // Without sprites, a buffer of 4 bytes nothing reads.
        let sprite_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &vertices,
            usage: wgpu::BufferUsages::VERTEX,
        });
        for (_, layer) in layers {
            match layer {
                Layer::Sprite(i) => {
                    let sprite = &sprites[i];
                    let count = QUAD_TRIANGLES.len() as u32;
                    let first = count * i as u32;
                    pass.set_vertex_buffer(0, sprite_vertices.slice(..));
                    pass.set_bind_group(0, &self.gpu_texture(sprite.texture).model, &[]);
                    self.sprites
                        .draw(&mut pass, sprite.blend, first..first + count, 0..1);
                }
                Layer::Model(gpu, run, instances) => {
                    let (texture, blend, vertices) = &gpu.runs[run];
                    pass.set_vertex_buffer(0, gpu.vertices.slice(..));
                    pass.set_bind_group(0, &self.gpu_texture(*texture).model, &[]);
                    pass.set_bind_group(1, parts.as_ref().expect("a model's parts"), &[]);
                    self.translucent
                        .draw(&mut pass, *blend, vertices.clone(), instances);
                }
            }
        }
    }

    /// The part-to-clip matrices of `frame`'s models (not empty), in order, the uv shifts of the
    /// scroll indices, each part's `Sort::code` and `render.wgsl`'s `Ot`: `screen` — PS1 screen
    /// pixels per unit of normalized device coordinates.
    fn parts(
        &self,
        device: &wgpu::Device,
        projection: &Mat4,
        screen: Vec2,
        frame: &Frame,
    ) -> wgpu::BindGroup {
        let matrices = (frame.models)
            .iter()
            .flat_map(|draw| &draw.parts)
            .flat_map(|part| (*projection * *part).to_cols_array());
        let shifts = [Vec2::ZERO]
            .iter()
            .chain(&frame.scrolls)
            .flat_map(Vec2::to_array);
        let sorts = (frame.models)
            .iter()
            .flat_map(|draw| draw.parts.iter().map(|_| draw.sort.code()));
        let Division { otz, size } = frame.division;
        let ot = (screen.to_array().map(f32::to_ne_bytes))
            .into_iter()
            .chain([otz, size].map(i32::to_ne_bytes));
        let buffer = |contents: Vec<[u8; 4]>, usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: contents.as_flattened(),
                usage,
            })
        };
        let storage = wgpu::BufferUsages::STORAGE;
        let buffers = [
            buffer(matrices.map(f32::to_ne_bytes).collect(), storage),
            buffer(shifts.map(f32::to_ne_bytes).collect(), storage),
            buffer(sorts.map(u32::to_ne_bytes).collect(), storage),
            buffer(ot.collect(), wgpu::BufferUsages::UNIFORM),
        ];
        let entries: Vec<_> = (buffers.iter().zip(0..))
            .map(|(buffer, binding)| wgpu::BindGroupEntry {
                binding,
                resource: buffer.as_entire_binding(),
            })
            .collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.parts_layout,
            entries: &entries,
        })
    }
}

/// What the sorted pass draws: a sprite by its index, or a semi-transparent run of a model (its
/// index in the model's runs, the instances of its matrices).
enum Layer<'a> {
    Sprite(usize),
    Model(&'a GpuModel, usize, Range<u32>),
}

/// What differs between the pipelines of `render.wgsl`.
struct Spec<'a> {
    layout: &'a wgpu::PipelineLayout,
    vertex: &'a str,
    /// Of a vertex, in bytes.
    stride: usize,
    attributes: &'a [wgpu::VertexAttribute],
    primitive: wgpu::PrimitiveState,
    /// `Some` in the models' pass (multisampled, depth-tested): whether it writes depth.
    depth_write: Option<bool>,
    /// Whether it writes the map's OT key and depth: the opaque models' pass but bodies.
    key: bool,
    fragment: &'a str,
    /// The shader's overrides.
    constants: &'a [(&'a str, f64)],
    blend: Option<wgpu::BlendState>,
}

impl Spec<'_> {
    fn build(
        self,
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> wgpu::RenderPipeline {
        let targets = [
            Some(wgpu::ColorTargetState {
                format,
                blend: self.blend,
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: KEY,
                blend: None,
                write_mask: wgpu::ColorWrites::RED,
            }),
            Some(wgpu::ColorTargetState {
                format: KEY,
                blend: None,
                write_mask: wgpu::ColorWrites::RED,
            }),
        ];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(self.fragment),
            layout: Some(self.layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(self.vertex),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: self.stride as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: self.attributes,
                })],
            },
            primitive: self.primitive,
            depth_stencil: self.depth_write.map(|write| wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(write),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: match self.depth_write {
                    Some(_) => samples,
                    None => 1,
                },
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(self.fragment),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: self.constants,
                    ..Default::default()
                },
                targets: match self.key {
                    true => &targets,
                    false => &targets[..1],
                },
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

/// Mip levels down to 1×1. A texel of a smaller level is the mean of the drawn texels under it,
/// transparent if fewer than two are drawn. Transparent texels take the colour of their drawn
/// neighbours: filtering does not darken edges.
fn mips(mut width: usize, mut height: usize, rgba: &[[u8; 4]]) -> Vec<Vec<[u8; 4]>> {
    let mut levels = vec![bleed(width, rgba.to_vec())];
    while (width > 1) || (height > 1) {
        let (w, h) = ((width / 2).max(1), (height / 2).max(1));
        let above = &levels[levels.len() - 1];
        let level = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w * 2, i / w * 2);
                let drawn: Vec<_> = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)]
                    .into_iter()
                    .map(|(x, y)| above[y.min(height - 1) * width + x.min(width - 1)])
                    .filter(|texel| texel[3] != engine::tim::TRANSPARENT)
                    .collect();
                match drawn.len() {
                    0 | 1 => [0; 4],
                    _ => mean(&drawn),
                }
            })
            .collect();
        levels.push(bleed(w, level));
        (width, height) = (w, h);
    }
    levels
}

/// Colours each transparent texel as the mean of its drawn neighbours, leaving it transparent.
fn bleed(width: usize, mut rgba: Vec<[u8; 4]>) -> Vec<[u8; 4]> {
    let source = rgba.clone();
    let drawn = |x: Option<usize>, y: Option<usize>| {
        let (x, y) = (x.filter(|&x| x < width)?, y?);
        let texel = *source.get(y * width + x)?;
        Some(texel).filter(|texel| texel[3] != engine::tim::TRANSPARENT)
    };
    for (i, texel) in rgba.iter_mut().enumerate() {
        let (x, y) = (i % width, i / width);
        let around: Vec<_> = [
            drawn(x.checked_sub(1), Some(y)),
            drawn(Some(x + 1), Some(y)),
            drawn(Some(x), y.checked_sub(1)),
            drawn(Some(x), Some(y + 1)),
        ]
        .into_iter()
        .flatten()
        .collect();
        if (texel[3] == engine::tim::TRANSPARENT) && (!around.is_empty()) {
            let [r, g, b, _] = mean(&around);
            *texel = [r, g, b, engine::tim::TRANSPARENT];
        }
    }
    rgba
}

fn mean(texels: &[[u8; 4]]) -> [u8; 4] {
    std::array::from_fn(|c| {
        let sum: usize = texels.iter().map(|texel| usize::from(texel[c])).sum();
        (sum / texels.len()) as u8
    })
}

/// View to clip space as the PS1 projects: screen centre the middle of `canvas`, y down, the screen
/// scaled by `widen` (`engine::widen`); depth reversed (1 at `NEAR`, 0 at infinity).
fn projection(widen: Vec2, canvas: Vec2) -> Mat4 {
    Mat4::from_cols(
        Vec4::new(PROJECTION_H / (canvas.x / 2.0 * widen.x), 0.0, 0.0, 0.0),
        Vec4::new(0.0, -PROJECTION_H / (canvas.y / 2.0 * widen.y), 0.0, 0.0),
        Vec4::new(0.0, 0.0, 0.0, 1.0),
        Vec4::new(0.0, 0.0, NEAR, 0.0),
    )
}

/// Two triangles: clip position, uv, colour per vertex.
fn sprite_vertices(projection: &Mat4, sprite: &Billboard) -> Vec<f32> {
    (QUAD_TRIANGLES.into_iter())
        .flat_map(|corner| {
            let clip = *projection * sprite.corners[corner].extend(1.0);
            let [u, v] = corner_uv(sprite.uv, corner);
            let [r, g, b] = sprite.colors[corner];
            [clip.x, clip.y, clip.z, clip.w, u, v, r, g, b]
        })
        .collect()
}

/// Canvas pixels to the window's normalized device coordinates: scale and offset (x, y), the canvas
/// in `letterbox`.
fn canvas_to_ndc(size: (u32, u32), canvas: Vec2) -> [Vec2; 2] {
    let [x, y, width, height] = letterbox(size);
    let window = Vec2::new(size.0 as f32, size.1 as f32);
    let scale = Vec2::new(2.0, -2.0) * Vec2::new(width, height) / (window * canvas);
    let offset = Vec2::new(2.0 * x / window.x - 1.0, 1.0 - 2.0 * y / window.y);
    [scale, offset]
}

/// Two triangles: position (normalized device coordinates by `canvas_to_ndc`), uv, colour per
/// vertex.
fn quad_vertices(quad: &Quad, [scale, offset]: [Vec2; 2]) -> Vec<f32> {
    (QUAD_TRIANGLES.into_iter())
        .flat_map(|corner| {
            let p = quad.corners[corner] * scale + offset;
            let [u, v] = corner_uv(quad.uv, corner);
            let [r, g, b] = quad.colors[corner];
            [p.x, p.y, u, v, r, g, b]
        })
        .collect()
}

/// Of `uv` (as `Quad::uv`), the texture coordinates of `corner` (as `Quad::corners`).
fn corner_uv([left, top, right, bottom]: [f32; 4], corner: usize) -> [f32; 2] {
    match corner {
        0 => [left, top],
        1 => [right, top],
        2 => [left, bottom],
        _ => [right, bottom],
    }
}

/// The largest 4:3 rectangle centred in `size`, on whole pixels: x, y, width, height.
fn letterbox((width, height): (u32, u32)) -> [f32; 4] {
    let (width, height) = (width as f32, height as f32);
    let (w, h) = if width > height * ASPECT {
        ((height * ASPECT).round(), height)
    } else {
        (width, (width / ASPECT).round())
    };
    [
        ((width - w) / 2.0).floor(),
        ((height - h) / 2.0).floor(),
        w,
        h,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_freed_slot_takes_the_next_resource_and_forgets_the_old_key() {
        let mut slots = Slots(Vec::new());
        let (a, b) = (slots.insert('a'), slots.insert('b'));
        assert_eq!(slots.remove(a), Some('a'));
        assert_eq!(slots.get(a), None);
        let c = slots.insert('c');
        assert_eq!((c.slot, c.generation), (a.slot, a.generation + 1));
        assert_eq!(
            (slots.get(a), slots.get(b), slots.get(c)),
            (None, Some(&'b'), Some(&'c'))
        );
        assert_eq!(slots.remove(a), None);
        assert_eq!(slots.get(c), Some(&'c'));
        assert_eq!(slots.live(), 2);
    }

    #[test]
    fn runs_follow_the_first_polygon_of_each_texture() {
        let mut runs = Vec::new();
        for (key, byte) in [(3, 0), (1, 1), (2, 2), (1, 3), (3, 4)] {
            run(&mut runs, key).push(byte);
        }
        assert_eq!(runs, [(3, vec![0, 4]), (1, vec![1, 3]), (2, vec![2])]);
    }

    /// Both triangles turn as corners 0-1-2, the uv of each corner its own.
    /// Goo's back has a spike drawn as a quad whose corners 0 and 1 coincide: the PS1 never shows it.
    #[test]
    fn a_quad_with_corners_0_1_2_on_a_line_never_faces() {
        let mesh = Mesh {
            vertices: vec![
                [0.0; 3],
                [100.0, 0.0, 0.0],
                [0.0, 100.0, 0.0],
                [50.0, 0.0, 0.0],
            ],
            polygons: Vec::new(),
        };
        let quad = |vertices| Polygon {
            quad: true,
            vertices,
            colors: [[0x80; 3]; 4],
            uv: [[0; 2]; 4],
            texture: None,
            translucent: false,
        };
        assert!(ever_faces(&mesh, &quad([0, 1, 2, 3])));
        assert!(!ever_faces(&mesh, &quad([0, 0, 1, 2])));
        assert!(!ever_faces(&mesh, &quad([0, 3, 1, 2])));
    }

    #[test]
    fn a_semi_transparent_image_without_stp_texels_is_opaque() {
        use engine::tim::{OPAQUE, STP, TRANSPARENT};
        let solid = [[9, 9, 9, OPAQUE], [0, 0, 0, TRANSPARENT]];
        assert_eq!(drawn_blend(Blend::Half, &solid), Blend::Opaque);
        assert_eq!(
            drawn_blend(Blend::Half, &[solid[0], [9, 9, 9, STP]]),
            Blend::Half
        );
    }

    #[test]
    fn quads_are_two_clockwise_triangles() {
        let quad = Quad::image(Renderer::WHITE, [0.0, 0.0, 2.0, 2.0], [[1.0; 3]; 4]);
        let quad = Quad {
            uv: [0.1, 0.2, 0.3, 0.4],
            ..quad
        };
        let vertices = quad_vertices(&quad, [Vec2::ONE, Vec2::ZERO]);
        let points: Vec<_> = vertices
            .chunks(7)
            .map(|v| [v[0], v[1], v[2], v[3]])
            .collect();
        let [tl, tr, bl, br] = [
            [0.0, 0.0, 0.1, 0.2],
            [2.0, 0.0, 0.3, 0.2],
            [0.0, 2.0, 0.1, 0.4],
            [2.0, 2.0, 0.3, 0.4],
        ];
        assert_eq!(points, [tl, tr, bl, bl, tr, br]);
    }

    #[test]
    fn letterbox_keeps_four_by_three() {
        assert_eq!(letterbox((960, 720)), [0.0, 0.0, 960.0, 720.0]);
        assert_eq!(letterbox((1920, 1080)), [240.0, 0.0, 1440.0, 1080.0]);
        assert_eq!(letterbox((800, 1000)), [0.0, 200.0, 800.0, 600.0]);
    }

    /// At 16:9 the canvas's corners are those of the 4:3 rectangle in the middle; 53⅓ canvas pixels
    /// to the left is the window's edge.
    #[test]
    fn the_canvas_sits_in_the_middle_of_the_window() {
        let [scale, offset] = canvas_to_ndc((1920, 1080), canvas(Video::Pal));
        let ndc = |x, y| Vec2::new(x, y) * scale + offset;
        assert!(ndc(0.0, 0.0).abs_diff_eq(Vec2::new(-0.75, 1.0), 1e-6));
        assert!(ndc(320.0, 256.0).abs_diff_eq(Vec2::new(0.75, -1.0), 1e-6));
        assert!(ndc(-160.0 / 3.0, 128.0).abs_diff_eq(Vec2::new(-1.0, 0.0), 1e-6));
        // NTSC's 240 lines fill the same 4:3 rectangle.
        let [scale, offset] = canvas_to_ndc((1920, 1080), canvas(Video::Ntsc));
        assert!(
            (Vec2::new(320.0, 240.0) * scale + offset).abs_diff_eq(Vec2::new(0.75, -1.0), 1e-6)
        );
    }

    #[test]
    fn mips_average_drawn_texels() {
        use engine::tim::{OPAQUE, STP, TRANSPARENT};
        let rgba = [
            [200, 0, 0, OPAQUE],
            [0, 0, 0, TRANSPARENT],
            [0, 0, 0, TRANSPARENT],
            [100, 0, 0, STP],
            [40, 0, 0, OPAQUE],
            [0, 0, 0, TRANSPARENT],
        ];
        let levels = mips(3, 2, &rgba);
        assert_eq!(levels.len(), 2);
        // Transparent texels take the colour of drawn neighbours.
        assert_eq!(levels[0][1], [120, 0, 0, TRANSPARENT]);
        assert_eq!(levels[0][2], [0, 0, 0, TRANSPARENT]);
        assert_eq!(levels[0][5], [40, 0, 0, TRANSPARENT]);
        // (200 + 100 + 40) / 3, (255 + 128 + 255) / 3.
        assert_eq!(levels[1], [[113, 0, 0, 212]]);
    }

    /// Corners at screen points (x, y) and view z, as `map_key` takes them.
    fn at_screen(corners: &[(f32, f32, f32)]) -> Vec<Vec3> {
        corners
            .iter()
            .map(|&(x, y, z)| Vec3::new(x * z, y * z, z))
            .collect()
    }

    /// Far — the largest `SZ` of corners 0-2; near — `OTZ` / 4 from the division's `otz` on, below
    /// it the last corner of the piece, Japan's pieces down to 16 pixels across, two divisions at
    /// most.
    #[test]
    fn map_keys_follow_the_ot_of_their_bins() {
        let (eu, jp) = (Division::of(false), Division::of(true));
        let far = at_screen(&[
            (0.0, 0.0, 1000.0),
            (8.0, 0.0, 1600.0),
            (0.0, 8.0, 1200.0),
            (8.0, 8.0, 5000.0),
        ]);
        assert_eq!(map_key(false, &far, Vec2::ZERO, eu), 1600 >> 4);
        let flat = at_screen(&[
            (0.0, 0.0, 3200.0),
            (8.0, 0.0, 3200.0),
            (0.0, 8.0, 3200.0),
            (8.0, 8.0, 3200.0),
        ]);
        assert_eq!(map_key(true, &flat, Vec2::ZERO, eu), 3200 / 16 + 55);
        // z̄ 1200 < 4 · 0x25A, 64 pixels < 512: one piece, its last corner.
        let slope = at_screen(&[
            (0.0, 0.0, 800.0),
            (64.0, 0.0, 800.0),
            (0.0, 64.0, 1600.0),
            (64.0, 64.0, 1600.0),
        ]);
        assert_eq!(map_key(true, &slope, Vec2::splat(0.1), eu), 1600 / 16 + 55);
        // Japan's: corner 0's sixteenth ends halfway from corner 0 to the middle of the diagonal
        // 0-3, z 1000.
        assert_eq!(map_key(true, &slope, Vec2::splat(0.1), jp), 1000 / 16 + 55);
        assert_eq!(map_key(true, &slope, Vec2::splat(0.9), jp), 1600 / 16 + 55);
        // Corner 1's quarter is 32 pixels wide: its sixteenth ends halfway from corner 1 to the
        // middle of edge 1-3.
        assert_eq!(
            map_key(true, &slope, Vec2::new(0.9, 0.1), jp),
            1000 / 16 + 55
        );
        // A triangle's `OTZ` is ΣSZ · 0x155 >> 12; whole, its last corner is its third.
        let triangle = at_screen(&[(0.0, 0.0, 3000.0), (8.0, 0.0, 3000.0), (0.0, 8.0, 3000.0)]);
        assert_eq!(
            map_key(true, &triangle, Vec2::ZERO, eu),
            ((9000 * 0x155) >> 14) + 55
        );
        let triangle = at_screen(&[(0.0, 0.0, 1000.0), (64.0, 0.0, 1000.0), (0.0, 64.0, 2000.0)]);
        assert_eq!(map_key(true, &triangle, Vec2::ZERO, eu), 2000 / 16 + 55);
        // Japan's quarters of a triangle end at m02, m02, corner 1, m02 (z 1100, 1100, 2000, 1100).
        let triangle = at_screen(&[(0.0, 0.0, 1000.0), (20.0, 0.0, 2000.0), (0.0, 20.0, 1200.0)]);
        let key = |st| map_key(true, &triangle, st, jp);
        assert_eq!(key(Vec2::splat(0.1)), 1100 / 16 + 55);
        assert_eq!(key(Vec2::splat(0.3)), 1100 / 16 + 55);
        assert_eq!(key(Vec2::new(0.9, 0.05)), 2000 / 16 + 55);
        assert_eq!(key(Vec2::new(0.05, 0.9)), 1100 / 16 + 55);
        // Twice as large, corner 1's quarter splits again: its own corner 2 (corner 1) ends between
        // m12 and corner 1.
        let triangle = at_screen(&[(0.0, 0.0, 1000.0), (48.0, 0.0, 2000.0), (0.0, 48.0, 1200.0)]);
        assert_eq!(
            map_key(true, &triangle, Vec2::new(0.9, 0.05), jp),
            1800 / 16 + 55
        );
    }

    /// A near body shows through a near map polygon at z̄ below 1.0667 · its z + 939, a far one
    /// below its z + 880 + 16 · i; against the far bins, only with the lower tag.
    #[test]
    fn bodies_show_over_the_map_by_their_tags() {
        let eu = Division::of(false);
        let flat = |z| at_screen(&[(0.0, 0.0, z), (8.0, 0.0, z), (0.0, 8.0, z), (8.0, 8.0, z)]);
        let level = |z| flat(z)[..3].to_vec();
        // Facing a wall at 2000: a hand 1000 deep in it shows, 1100 deep — not.
        let wall = map_key(true, &flat(2000.0), Vec2::ZERO, eu);
        assert!(over_map(0, false, &level(3000.0), wall));
        assert!(!over_map(0, false, &level(3100.0), wall));
        // Along a wall from 1000 to 3000 the key is its far end's: a hand at 2500, behind the
        // wall's 2000 there, shows.
        let along = at_screen(&[
            (0.0, 0.0, 1000.0),
            (8.0, 0.0, 3000.0),
            (0.0, 8.0, 1000.0),
            (8.0, 8.0, 3000.0),
        ]);
        let along = map_key(true, &along, Vec2::splat(0.5), eu);
        assert!(over_map(0, false, &level(2500.0), along));
        // A far guard, second drawn, past the corner of a near wall at 5000: through it up to about
        // 880 + 16 deep.
        let corner = map_key(true, &flat(5000.0), Vec2::ZERO, eu);
        assert!(over_map(1, true, &level(5000.0 + 880.0), corner));
        assert!(!over_map(1, true, &level(5000.0 + 900.0), corner));
        // A far bin's wall: no 55 tags; the same tag — the map on top.
        let far = map_key(false, &flat(6000.0), Vec2::ZERO, eu);
        assert!(over_map(0, true, &level(5984.0), far));
        assert!(!over_map(0, true, &level(6000.0), far));
    }

    // Screen x = 160 + 300·x / z, y = 128 + 300·y / z, as the original projects.
    #[test]
    fn projection_matches_the_ps1_screen() {
        let clip = projection(Vec2::ONE, canvas(Video::Pal)) * Vec4::new(100.0, -64.0, 600.0, 1.0);
        let (x, y) = (clip.x / clip.w, clip.y / clip.w);
        assert_eq!(((x + 1.0) * 160.0, (1.0 - y) * 128.0), (210.0, 96.0));
        assert_eq!(clip.z / clip.w, NEAR / 600.0);
        // At 16:9 the edge of the window is x = 160 · 4/3 on the original screen.
        let clip = projection(engine::widen(16.0 / 9.0), canvas(Video::Pal))
            * Vec4::new(160.0 * 4.0 / 3.0, 0.0, 300.0, 1.0);
        assert!((clip.x / clip.w - 1.0).abs() < 1e-6);
    }
}
