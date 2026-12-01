//! The HUD: the lives of the ones last hit, the camera owner's life and items, the ki.

use glam::{IVec2, IVec3, Vec2};

use crate::ONE;
use crate::edition::Edition;
use crate::effect::Blend;
use crate::human::item::ItemKind;
use crate::human::{AI_KI_NONE, Human, ai, item};
use crate::sound::{LOUD, SE_KI_ALERT, SE_MAP, Sound};
use crate::stage::Stage;

/// Which of `BARS`.
#[derive(Clone, Copy)]
enum Bar {
    /// The camera's owner's.
    Own,
    /// A shown enemy's.
    Shown,
}

/// The fill's height `h0 + len · hp / max_hp` texels, where the number of hp is from the bar.
const BARS: [(i32, i32, IVec2); 2] = [(33, 44, IVec2::new(93, -5)), (1, 47, IVec2::new(65, 3))];
/// The frame's and the fill's images.
const BAR_IMAGES: [[u8; 2]; 2] = [[16, 17], [18, 19]];
/// The bars lie turned by 270°, from their top left.
const BAR_ROTATE: i32 = 0x10_e000;
/// Japan's bars: the bar's top left and size from the frame's point, the number's last digit's
/// point from it (of 3 digits), the frame's image.
const JP_BARS: [(IVec2, IVec2, IVec2, u8); 2] = [
    (
        IVec2::new(-27, 2),
        IVec2::new(58, 4),
        IVec2::new(28 + 18, -2),
        6,
    ),
    (
        IVec2::new(-27, -3),
        IVec2::new(54, 6),
        IVec2::new(25 + 18, -8),
        7,
    ),
];
/// Japan's colour of the bar's empty part, over the frame.
const JP_BAR_EMPTY: [u8; 3] = [24, 20, 16];
/// The item arrow, turned by `ARROW_TURN` each tick drawn; Japan's.
const ARROW_IMAGE: u8 = 50;
const JP_ARROW_IMAGE: u8 = 18;
const ARROW_TURN: i32 = -0x6000;
/// Digits 0 to 9, each `DIGIT_WIDTH` texels; Japan's.
const DIGITS_IMAGE: u8 = 51;
const JP_DIGITS_IMAGE: u8 = 19;
const DIGIT_WIDTH: i32 = 4;
/// The ki: calm, alarm, fight, strong alarm.
const KI_IMAGES: [u8; 4] = [46, 47, 48, 49];
/// Japan's ki: calm, alarm, fight.
const JP_KI_IMAGES: [u8; 3] = [20, 38, 39];
/// Japan's farthest ki shown, the most [`Hud::ki_dist`] comes to it a tick.
const JP_KI_FAR: i32 = 20000;
const JP_KI_STEP: i32 = 2000;
/// The item sight.
const SIGHT_IMAGE: u8 = 0x34;
const JP_SIGHT_IMAGE: u8 = 0x15;
/// The scale of the items that are not under the cursor.
const ITEM_SCALE: i32 = 0xaaa;
/// A stage's map: world units a map pixel, the map's turn, the map pixel of the world's middle.
#[derive(Clone, Copy, Debug)]
pub struct MapView {
    pub scale: i32,
    pub turn: i32,
    pub middle: IVec2,
}

impl MapView {
    const fn new(scale: i32, turn: i32, x: i32, y: i32) -> Self {
        Self {
            scale,
            turn,
            middle: IVec2::new(x, y),
        }
    }
}

/// By `Stage`.
pub const MAP_VIEWS: [MapView; Stage::ALL.len()] = [
    MapView::new(790, 1024, -20, 8),
    MapView::new(946, 0, 19, 24),
    MapView::new(1073, 1024, -48, 8),
    MapView::new(750, 1024, 2, -25),
    MapView::new(880, 0, 37, 8),
    MapView::new(820, 1024, -111, 12),
    MapView::new(609, -1024, -9, -24),
    MapView::new(1344, 1024, -68, -40),
    MapView::new(487, 0, -39, 52),
    MapView::new(1222, -1024, 60, -18),
    MapView::new(703, 0, -8, -27),
];
/// The map's middle slides in from `MAP_FROM` right of the screen's to it, `MAP_STEP` a tick.
const MAP_FROM: i32 = 160;
const MAP_STEP: i32 = 40;
/// The grey of the map left where it was the tick before.
pub const MAP_DIM: u8 = 60;
/// The mark of the camera's owner, of its `ItemKind::Gosikimai`s.
const MARK_OWNER: [u8; 3] = [0xc8, 0x14, 0x14];
const MARK_GOSIKIMAI: [u8; 3] = [0x14, 0x14, 0xc8];

/// One sprite of the HUD: `w` × `h` texels of the image from `u, v`, its point `pivot` (texels from
/// the drawn part's top left; `None` — the middle of the whole image) at `at` canvas pixels from
/// the canvas's middle, scaled, then turned round it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    pub image: u8,
    pub u: i32,
    pub v: i32,
    /// `None` — the image's.
    pub w: Option<i32>,
    pub h: Option<i32>,
    pub pivot: Option<IVec2>,
    pub at: IVec2,
    pub scale: Vec2,
    /// Radians, clockwise on the screen.
    pub rotate: f32,
    /// Texel multiplier, 0x80 = 1.0.
    pub color: [u8; 3],
    pub blend: Blend,
}

impl Sprite {
    /// All of `image`, its middle at `at`.
    pub(crate) fn new(image: u8, at: IVec2, blend: Blend) -> Self {
        Self {
            image,
            u: 0,
            v: 0,
            w: None,
            h: None,
            pivot: None,
            at,
            scale: Vec2::ONE,
            rotate: 0.0,
            color: [0x80; 3],
            blend,
        }
    }

    /// With an image of `size` texels: the corners (top left, top right, bottom left, bottom right)
    /// in canvas pixels from the canvas's middle and the texture coordinates 0..1 (left, top,
    /// right, bottom).
    pub fn corners(&self, (width, height): (usize, usize)) -> ([Vec2; 4], [f32; 4]) {
        let size = Vec2::new(width as f32, height as f32);
        let drawn = Vec2::new(
            self.w.map_or(size.x, |w| w as f32),
            self.h.map_or(size.y, |h| h as f32),
        );
        let pivot = self.pivot.map_or((size / 2.0).floor(), |p| p.as_vec2());
        let (sin, cos) = self.rotate.sin_cos();
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| {
            let d = (Vec2::new(x, y) * drawn - pivot) * self.scale;
            self.at.as_vec2() + Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos)
        });
        let (u, v) = (self.u as f32, self.v as f32);
        (
            corners,
            [
                u / size.x,
                v / size.y,
                (u + drawn.x) / size.x,
                (v + drawn.y) / size.y,
            ],
        )
    }
}

/// The original's sprite turn, 4096ths of a degree, in radians.
pub(crate) fn rotate(units: i32) -> f32 {
    (units as f32 / ONE as f32).to_radians()
}

/// What the HUD sorted into its order table.
#[derive(Clone, Debug, PartialEq)]
pub enum Drawn {
    Sprite(Sprite),
    /// An opaque quad from `from` to `to`, canvas pixels from the canvas's middle.
    Fill {
        from: IVec2,
        to: IVec2,
        color: [u8; 3],
    },
}

/// A life [`Hud::show`] keeps: as it was then, not as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// `Human::id`.
    pub human: usize,
    pub hp: i16,
    /// EU's and USA's at least 1.
    pub max_hp: i16,
    /// Ticks left to show; up to 0 the place is free.
    pub timer: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MapState {
    #[default]
    Open,
    Slide,
    Shown,
}

/// What the map drew in the tick, back to front.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapDrawn {
    /// Taken from the whole screen (B − F), 255 = 1.0.
    pub shade: u8,
    /// The map's middle the tick before, `x` canvas pixels right of the canvas's middle, in
    /// `MAP_DIM` grey.
    pub dim: Option<i32>,
    /// The map's middle, as `dim`.
    pub x: i32,
    /// Crosses of 5 pixels at these canvas pixels from the canvas's middle.
    pub marks: Vec<(IVec2, [u8; 3])>,
}

/// The HUD's state between ticks and what it drew in the last one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hud {
    /// Japan's HUD.
    pub(crate) jp: bool,
    /// Japan's — the first 4.
    pub shown: [Shown; 5],
    pub ki_phase: u16,
    /// Japan's: the distance the ki shows.
    pub ki_dist: i32,
    /// The arrow's turn.
    pub arrow: i32,
    /// The order table: whether behind (priority 1), what; in the order sorted.
    pub(crate) sorted: Vec<(bool, Drawn)>,
    pub(crate) map_state: MapState,
    pub(crate) map_x: i32,
    /// The map, behind the HUD; the marks are between priority 1 and 0.
    pub map: Option<MapDrawn>,
}

impl Hud {
    /// The places of `shown`.
    fn places(&self) -> usize {
        if self.jp { 4 } else { self.shown.len() }
    }

    /// `h`'s life in its place or the first free one, for 300 ticks (EU's and USA's dead — 100);
    /// with no place — not.
    pub fn show(&mut self, h: &Human) {
        let shown = &self.shown[..self.places()];
        let place = (shown.iter())
            .position(|s| (s.timer > 0) && (s.human == h.id))
            .or_else(|| shown.iter().position(|s| s.timer <= 0));
        if let Some(i) = place {
            let (max_hp, timer) = match self.jp {
                true => (h.max_hp, 300),
                false => (h.max_hp.max(1), if h.hp != 0 { 300 } else { 100 }),
            };
            self.shown[i] = Shown {
                human: h.id,
                hp: h.hp,
                max_hp,
                timer,
            };
        }
    }

    /// The sprites the tick drew, back to front: the order table's priority 1, then 0, each the
    /// last sorted first.
    pub fn sprites(&self) -> impl Iterator<Item = &Sprite> {
        self.layer(true).chain(self.layer(false))
    }

    /// The sprites of `drawn(behind)`.
    pub fn layer(&self, behind: bool) -> impl Iterator<Item = &Sprite> {
        self.drawn(behind).filter_map(|d| match d {
            Drawn::Sprite(s) => Some(s),
            Drawn::Fill { .. } => None,
        })
    }

    /// What the tick drew in the order table's priority 1 (`behind`) or 0, back to front.
    pub fn drawn(&self, behind: bool) -> impl Iterator<Item = &Drawn> {
        (self.sorted.iter().rev())
            .filter(move |(b, _)| *b == behind)
            .map(|(_, d)| d)
    }

    /// `s`, `behind` — in priority 1.
    pub(crate) fn sort(&mut self, behind: bool, s: Sprite) {
        self.sorted.push((behind, Drawn::Sprite(s)));
    }

    /// The tick's start: nothing drawn yet.
    pub fn clear_drawn(&mut self) {
        self.sorted.clear();
        self.map = None;
    }

    /// The end of the HUD's tick: while Select is held (`open`), the map with the marks in `view`
    /// (`MAP_VIEWS`) at the camera owner's `owner` and its `gosikimai` (Japan's has none); else the
    /// map opens anew next time.
    pub fn map(
        &mut self,
        open: bool,
        view: MapView,
        owner: IVec3,
        gosikimai: impl Iterator<Item = IVec3>,
        sound: &mut Sound,
    ) {
        if !open {
            self.map_state = MapState::Open;
            return;
        }
        let mut drawn = MapDrawn {
            shade: ((MAP_FROM - self.map_x) / 4) as u8,
            ..MapDrawn::default()
        };
        match self.map_state {
            MapState::Open => {
                sound.key_on(SE_MAP, LOUD);
                self.map_x = MAP_FROM;
                self.map_state = MapState::Slide;
                drawn.shade = 0;
            }
            MapState::Slide => {
                drawn.dim = Some(self.map_x);
                self.map_x -= MAP_STEP;
                if self.map_x <= 0 {
                    self.map_state = MapState::Shown;
                }
            }
            MapState::Shown if self.jp => self.map_x = 0,
            MapState::Shown => {
                self.map_x = 0;
                let marks = std::iter::once((owner, MARK_OWNER))
                    .chain(gosikimai.map(|p| (p, MARK_GOSIKIMAI)));
                drawn.marks = marks.map(|(p, color)| (map_mark(view, p), color)).collect();
            }
        }
        drawn.x = self.map_x;
        self.map = Some(drawn);
    }

    /// The sight in the middle, while aiming, looking or grappling.
    pub fn sight(&mut self) {
        let image = if self.jp { JP_SIGHT_IMAGE } else { SIGHT_IMAGE };
        self.sort(false, Sprite::new(image, IVec2::ZERO, Blend::Add));
    }

    /// After the cursor (`item::select`) for the camera's `owner` in tick `frame`: its items under
    /// the cursor, its life, the lives shown, counting down, the ki of the nearest enemy; EU's and
    /// USA's bars and ki by the bottom and the top of `edition`'s screen, Japan's bars.
    pub fn update(
        &mut self,
        owner: &Human,
        cursor: usize,
        ki: i32,
        frame: u32,
        edition: Edition,
        sound: &mut Sound,
    ) {
        self.items(owner, cursor, edition);
        let own = (owner.hp.into(), owner.max_hp.into());
        let half = edition.video().half_lines();
        let (own_at, shown_x) = match self.jp {
            true => (IVec2::new(-110, half - 23), (70, -120)),
            false => (IVec2::new(-148, half - 15), (60, -140)),
        };
        self.bar(own_at, own, Bar::Own, frame);
        for i in 0..self.places() {
            let s = self.shown[i];
            if s.timer > 0 {
                let at = IVec2::new(i as i32 * shown_x.0 + shown_x.1, 30 - half);
                self.bar(at, (s.hp.into(), s.max_hp.into()), Bar::Shown, frame);
                self.shown[i].timer -= 1;
            }
        }
        match self.jp {
            true => self.ki_jp(ki, frame, sound),
            false => self.ki(IVec2::new(-134, half - 28), ki, frame, sound),
        }
    }

    /// `n` digit by digit from `at` leftwards, 6 apart.
    pub(crate) fn number(&mut self, mut at: IVec2, mut n: i32) {
        let image = if self.jp {
            JP_DIGITS_IMAGE
        } else {
            DIGITS_IMAGE
        };
        loop {
            let digit = Sprite {
                u: n % 10 * DIGIT_WIDTH,
                w: Some(DIGIT_WIDTH),
                ..Sprite::new(image, at, Blend::Opaque)
            };
            self.sort(false, digit);
            at.x -= 6;
            n /= 10;
            if n == 0 {
                return;
            }
        }
    }

    /// `bar` with its number: under a quarter of `max_hp` the fill blinks on odd ticks. Japan's:
    /// the frame, the empty part dark over it; at most a seventh of `max_hp` all of it on odd
    /// ticks.
    fn bar(&mut self, at: IVec2, (hp, max_hp): (i32, i32), bar: Bar, frame: u32) {
        if self.jp {
            let (from, size, number, image) = JP_BARS[bar as usize];
            let max_hp = if max_hp == 0 { 1 } else { max_hp };
            let w = match (hp <= max_hp / 7) && (frame & 1 != 0) {
                true => 0,
                false => size.x * hp / max_hp,
            };
            let from = at + from;
            let to = from + size;
            let from = IVec2::new(from.x + w, from.y);
            let color = JP_BAR_EMPTY;
            self.sorted.push((false, Drawn::Fill { from, to, color }));
            self.number(at + number, hp);
            self.sort(false, Sprite::new(image, at, Blend::Opaque));
            return;
        }
        let (h0, len, number) = BARS[bar as usize];
        self.number(at + number, hp);
        let [frame_image, fill] = BAR_IMAGES[bar as usize];
        let turned = |image, blend| Sprite {
            pivot: Some(IVec2::ZERO),
            rotate: rotate(BAR_ROTATE),
            ..Sprite::new(image, at, blend)
        };
        self.sort(true, turned(frame_image, Blend::Half));
        let c = match (max_hp / 4 < hp) || (frame & 1 == 0) {
            true => 0x80,
            false => 0xe6,
        };
        let fill = Sprite {
            h: Some(h0 + len * hp / max_hp),
            color: [c; 3],
            ..turned(fill, Blend::Add)
        };
        self.sort(false, fill);
    }

    /// The counted items right to left with their counts (not `item::INFINITE`'s); the one under
    /// the cursor larger, under the turning arrow. Japan's lower.
    fn items(&mut self, owner: &Human, cursor: usize, edition: Edition) {
        let (y, number_y) = if self.jp { (100, 108) } else { (92, 100) };
        let mut x = 140;
        for (i, &kind) in edition.items().iter().enumerate() {
            let n = owner.items[kind];
            if n == 0 {
                continue;
            }
            if n != item::INFINITE {
                self.number(IVec2::new(x + 22, number_y), n.into());
            }
            let at = IVec2::new(x, y);
            let scale = if cursor == i {
                self.arrow(at, ONE, ARROW_TURN);
                ONE
            } else {
                ITEM_SCALE
            };
            self.item(kind, at, scale, edition);
            x -= 20;
        }
    }

    /// The image of item `kind` at `at`, `scale` 4096ths.
    pub(crate) fn item(&mut self, kind: ItemKind, at: IVec2, scale: i32, edition: Edition) {
        let it = Sprite {
            scale: Vec2::splat(scale as f32 / ONE as f32),
            ..Sprite::new(item::image(kind, edition), at, Blend::Opaque)
        };
        self.sort(false, it);
    }

    /// The arrow at `at`, `scale` 4096ths, turned by `turn` more first.
    pub(crate) fn arrow(&mut self, at: IVec2, scale: i32, turn: i32) {
        self.arrow += turn;
        let image = if self.jp { JP_ARROW_IMAGE } else { ARROW_IMAGE };
        let arrow = Sprite {
            scale: Vec2::splat(scale as f32 / ONE as f32),
            rotate: rotate(self.arrow),
            ..Sprite::new(image, at, Blend::Add)
        };
        self.sort(true, arrow);
    }

    /// By `ki` — calm, with the distance / 200 beside it, alarm, fight or strong alarm; it pulses
    /// the faster and the larger the nearer the enemy.
    fn ki(&mut self, at: IVec2, ki: i32, frame: u32, sound: &mut Sound) {
        if ki == AI_KI_NONE {
            return;
        }
        let (k, ki) = if ki == 0 {
            (2, ki)
        } else if ki < -20000 {
            (3, 0)
        } else if ki < 0 {
            if frame.is_multiple_of(30) {
                sound.key_on(SE_KI_ALERT, LOUD);
            }
            (1, 0)
        } else {
            // The original's goes below 0 past 20000.
            self.number(at + IVec2::new(34, 8), ((20000 - ki) / 200).max(0));
            (0, ki)
        };
        let t = 20000 - ki;
        self.ki_phase = self.ki_phase.wrapping_add((t / 32) as u16);
        let c = (ai::rsin(self.ki_phase.into()) * 96 / ONE + 127) as u8;
        let scale = ((t << 11) / 20000 + ONE / 2) as f32 / ONE as f32;
        let sprite = Sprite {
            scale: Vec2::splat(scale),
            color: [c; 3],
            ..Sprite::new(KI_IMAGES[k], at, Blend::Add)
        };
        self.sort(false, sprite);
    }

    /// Japan's: calm, alarm or fight by `ki`; the smaller the farther `ki_dist`, which comes to the
    /// enemy's distance; it flickers dark to light every 16 ticks.
    fn ki_jp(&mut self, ki: i32, frame: u32, sound: &mut Sound) {
        let (k, far) = if ki == 0 {
            (2, 0)
        } else if ki < 0 {
            if frame.is_multiple_of(30) {
                sound.key_on(SE_KI_ALERT, LOUD);
            }
            (1, -ki)
        } else {
            (0, ki)
        };
        let far = far.min(JP_KI_FAR);
        self.ki_dist = match self.ki_dist < far {
            true => (self.ki_dist + JP_KI_STEP).min(far),
            false => (self.ki_dist - JP_KI_STEP).max(far),
        };
        let size = 255 - self.ki_dist * 255 / JP_KI_FAR;
        let c = ((!frame & 15) << 4) as u8;
        let sprite = Sprite {
            scale: Vec2::splat(((size << 12) / 255) as f32 / ONE as f32),
            color: [c; 3],
            ..Sprite::new(JP_KI_IMAGES[k], IVec2::new(-54, 100), Blend::Opaque)
        };
        self.sort(false, sprite);
    }
}

/// The map pixel of world point `p` in `view`.
fn map_mark(view: MapView, p: IVec3) -> IVec2 {
    let scale = view.scale.max(1);
    let (s, c) = (ai::rsin(view.turn), ai::rcos(view.turn));
    let (x, z) = (p.x / scale, p.z / scale);
    IVec2::new((x * c + z * s) / ONE, (x * s - z * c) / ONE) + view.middle
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edition::Edition;

    /// Select held: the map's middle from 160 by 40 a tick to 0, the screen darker by a quarter of
    /// the way it came, the tick before's place grey behind it; at 0 the marks — of akindo's start
    /// at `(z / 790 − 20, x / 790 + 8)`. `SE_MAP` as it opens.
    #[test]
    fn the_map_slides_in_and_marks_the_owner() {
        let mut hud = Hud::default();
        let mut sound = Sound::default();
        let start = Stage::Akindo.info(Edition::Eu).start.as_ivec3();
        let mut held = || {
            hud.map(true, MAP_VIEWS[0], start, std::iter::empty(), &mut sound);
            let m = hud.map.clone().unwrap();
            (m.x, m.shade, m.dim, m.marks)
        };
        let ticks: Vec<_> = (0..7).map(|_| held()).collect();
        let akindo = vec![(IVec2::new(-74, -49), MARK_OWNER)];
        assert_eq!(
            ticks,
            [
                (160, 0, None, vec![]),
                (120, 0, Some(160), vec![]),
                (80, 10, Some(120), vec![]),
                (40, 20, Some(80), vec![]),
                (0, 30, Some(40), vec![]),
                (0, 40, None, akindo.clone()),
                (0, 40, None, akindo),
            ]
        );
        assert_eq!(sound.commands.len(), 1);
        hud.map(false, MAP_VIEWS[0], start, std::iter::empty(), &mut sound);
        hud.map(true, MAP_VIEWS[0], start, std::iter::empty(), &mut sound);
        assert_eq!(hud.map.as_ref().map(|m| m.x), Some(160));
        assert_eq!(sound.commands.len(), 2);
    }

    /// An enemy past 20000 (`dokudango`'s 32184 from the original's square root wrapped) shows 0,
    /// not −24's digits off the strip.
    #[test]
    fn the_ki_number_stops_at_0() {
        let mut hud = Hud::default();
        hud.ki(IVec2::ZERO, 32184, 1, &mut Sound::default());
        let digits: Vec<_> = (hud.drawn(false))
            .filter_map(|d| match d {
                Drawn::Sprite(s) if s.image == DIGITS_IMAGE => Some(s.u),
                _ => None,
            })
            .collect();
        assert_eq!(digits, [0]);
    }

    /// Japan's sight is its own image: EU's 0x34 is past its 52 images.
    #[test]
    fn japan_s_sight_is_its_own_image() {
        let mut hud = Hud {
            jp: true,
            ..Hud::default()
        };
        hud.sight();
        let images: Vec<_> = hud.sprites().map(|s| s.image).collect();
        assert_eq!(images, [JP_SIGHT_IMAGE]);
    }

    /// Japan's own bar: the frame, its number from 3 digits right, the dark empty part over them;
    /// at a seventh of the life the whole bar dark on odd ticks. The ki comes to the enemy by 2000
    /// a tick, flickering.
    #[test]
    fn japan_s_bar_darkens_its_empty_part_and_the_ki_comes_near() {
        let mut hud = Hud {
            jp: true,
            ..Hud::default()
        };
        let mut bar = |hp, frame| {
            hud.clear_drawn();
            hud.bar(IVec2::new(-110, 97), (hp, 70), Bar::Own, frame);
            let fill = (hud.drawn(false).last()).map(|d| match d {
                Drawn::Fill { from, to, .. } => (from.x, to.x, from.y, to.y),
                Drawn::Sprite(_) => panic!("the frame over the bar"),
            });
            let images: Vec<_> = hud.sprites().map(|s| (s.image, s.at)).collect();
            (fill, images)
        };
        let frame_at = (6, IVec2::new(-110, 97));
        let digit = |at| (JP_DIGITS_IMAGE, at);
        assert_eq!(
            bar(35, 1),
            (
                Some((-137 + 29, -79, 99, 103)),
                vec![
                    frame_at,
                    digit(IVec2::new(-70, 95)),
                    digit(IVec2::new(-64, 95))
                ],
            )
        );
        assert_eq!(bar(10, 0).0, Some((-137 + 8, -79, 99, 103)));
        assert_eq!(bar(10, 1).0, Some((-137, -79, 99, 103)));
        let mut sound = Sound::default();
        let ki: Vec<_> = [(30000, 0), (-3000, 30), (0, 31)]
            .map(|(ki, frame)| {
                hud.clear_drawn();
                hud.ki_jp(ki, frame, &mut sound);
                let s = hud.sprites().next().unwrap();
                (
                    hud.ki_dist,
                    s.image,
                    s.color[0],
                    (s.scale.x * ONE as f32) as i32,
                )
            })
            .into();
        assert_eq!(
            ki,
            [
                (2000, 20, 0xf0, 3694),
                (3000, 38, 0x10, 3485),
                (1000, 39, 0, 3903)
            ]
        );
        assert_eq!(sound.commands.len(), 1);
    }

    /// A digit is its 4 texels of the image, the image's middle at its point; a bar lies to the
    /// right of its top left.
    #[test]
    fn sprites_lie_as_gs_sort_sprite_puts_them() {
        let digit = Sprite {
            u: 3 * DIGIT_WIDTH,
            w: Some(DIGIT_WIDTH),
            ..Sprite::new(DIGITS_IMAGE, IVec2::new(10, 20), Blend::Opaque)
        };
        let ([tl, _, _, br], uv) = digit.corners((40, 7));
        assert_eq!((tl, br), (Vec2::new(-10.0, 17.0), Vec2::new(-6.0, 24.0)));
        assert_eq!(uv, [0.3, 0.0, 0.4, 1.0]);
        let bar = Sprite {
            pivot: Some(IVec2::ZERO),
            h: Some(10),
            rotate: rotate(BAR_ROTATE),
            ..Sprite::new(17, IVec2::ZERO, Blend::Add)
        };
        let ([tl, tr, bl, _], uv) = bar.corners((8, 80));
        assert!(tl.abs_diff_eq(Vec2::ZERO, 1e-4), "{tl}");
        assert!(tr.abs_diff_eq(Vec2::new(0.0, -8.0), 1e-4), "{tr}");
        assert!(bl.abs_diff_eq(Vec2::new(10.0, 0.0), 1e-4), "{bl}");
        assert_eq!(uv, [0.0, 0.0, 1.0, 0.125]);
    }
}
