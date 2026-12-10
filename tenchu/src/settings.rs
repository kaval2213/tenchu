//! The player's settings: `settings.toml` beside the data directory.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Debug;
use std::path::{Path, PathBuf};

use engine::Input;
use engine::edition::Edition;
use engine::human::Buttons;
use engine::pad::{PAD_SELECT, PAD_START};

use sdl3::gamepad::{Axis, Button};
use sdl3::keyboard::Scancode;
use sdl3::mouse::{MouseButton, MouseWheelDirection};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// The pad shakes as the original's did with its vibration on.
    pub vibration: bool,
    pub video: Video,
    pub sound: Sound,
    pub data: Data,
    pub sensitivity: Sensitivity,
    /// An action the file leaves out keeps its default controls; `[]` unbinds it.
    pub keyboard: Bindings<Scancode>,
    pub mouse: Bindings<MouseControl>,
    pub gamepad: Bindings<PadControl>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Video {
    pub fullscreen: bool,
    pub vsync: bool,
    /// The GPU backend that passed its probe, as `wgpu::Backends::from_comma_list` reads it; none
    /// or one this system lacks: the probes run again.
    pub backend: Option<String>,
}

/// The original's Stereo and Volume options, and the audio driver.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Sound {
    pub stereo: bool,
    /// 0–127, as the save holds it.
    pub music: u8,
    pub effects: u8,
    /// The SDL audio driver that passed its probe; none or one this build lacks: the probes run
    /// again.
    pub driver: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Data {
    /// The game's files, unless `TENCHU_DATA` names them; by default, `edition`'s in `data` of the
    /// preference directory.
    pub path: Option<PathBuf>,
    /// The imported edition played; by default, the first imported.
    pub edition: Option<Edition>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Sensitivity {
    /// Radians a point of mouse movement turns the player or the view.
    pub mouse: f64,
    /// The right stick's speed: at 1, full tilt turns twice as fast as the arrows and looks as fast
    /// as them.
    pub right_stick: f64,
    /// The mouse looks up as it goes down.
    pub invert_y: bool,
    /// The right stick looks up as it goes up (the arrows look up as it goes down).
    pub stick_invert_y: bool,
}

pub type Bindings<T> = BTreeMap<Action, Vec<Named<T>>>;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Forward,
    Back,
    /// The original's ← and →: they turn where the original turns.
    Left,
    Right,
    /// Only sideways moves: armed, a strafe; twice quickly — a side jump.
    SideLeft,
    SideRight,
    Attack,
    Jump,
    Crouch,
    Item,
    /// R1 (`Buttons::R1`): in the game a crouch, as ○; held through codes.
    CrouchR1,
    Look,
    ItemPrev,
    ItemNext,
    /// Start: pauses; with `Map` held, quits the stage.
    Pause,
    /// Select, held.
    Map,
}

impl Action {
    pub const ALL: [Self; 16] = [
        Self::Forward,
        Self::Back,
        Self::Left,
        Self::Right,
        Self::SideLeft,
        Self::SideRight,
        Self::Attack,
        Self::Jump,
        Self::Crouch,
        Self::Item,
        Self::CrouchR1,
        Self::Look,
        Self::ItemPrev,
        Self::ItemNext,
        Self::Pause,
        Self::Map,
    ];

    pub fn press(self, input: &mut Input) {
        let bit = match self {
            Self::SideLeft => {
                input.side |= Buttons::LEFT;
                return;
            }
            Self::SideRight => {
                input.side |= Buttons::RIGHT;
                return;
            }
            Self::Forward => Buttons::FORWARD,
            Self::Back => Buttons::BACK,
            Self::Left => Buttons::LEFT,
            Self::Right => Buttons::RIGHT,
            Self::Attack => Buttons::ATTACK,
            Self::Jump => Buttons::JUMP,
            Self::Crouch => Buttons::CROUCH,
            Self::Item => Buttons::ITEM,
            Self::CrouchR1 => Buttons::R1,
            Self::Look => Buttons::LOOK,
            Self::ItemPrev => Buttons::ITEM_PREV,
            Self::ItemNext => Buttons::ITEM_NEXT,
            Self::Pause => Buttons::from_bits_retain(PAD_START),
            Self::Map => Buttons::from_bits_retain(PAD_SELECT),
        };
        input.held |= bit.bits();
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MouseControl {
    Button(MouseButton),
    WheelUp,
    WheelDown,
}

impl MouseControl {
    /// The wheel's turn in a `MouseWheel` event.
    pub fn wheel(y: f32, direction: MouseWheelDirection) -> Option<Self> {
        let up = (y > 0.0) != (direction == MouseWheelDirection::Flipped);
        match () {
            _ if y == 0.0 => None,
            _ if up => Some(Self::WheelUp),
            _ => Some(Self::WheelDown),
        }
    }
}

const MOUSE_CONTROLS: [MouseControl; 7] = [
    MouseControl::Button(MouseButton::Left),
    MouseControl::Button(MouseButton::Middle),
    MouseControl::Button(MouseButton::Right),
    MouseControl::Button(MouseButton::X1),
    MouseControl::Button(MouseButton::X2),
    MouseControl::WheelUp,
    MouseControl::WheelDown,
];

/// Buttons by their places, as on the original pad.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PadControl {
    Button(Button),
    Trigger(Axis),
}

const PAD_CONTROLS: [PadControl; 21] = [
    PadControl::Button(Button::South),
    PadControl::Button(Button::East),
    PadControl::Button(Button::West),
    PadControl::Button(Button::North),
    PadControl::Button(Button::LeftShoulder),
    PadControl::Button(Button::RightShoulder),
    PadControl::Trigger(Axis::TriggerLeft),
    PadControl::Trigger(Axis::TriggerRight),
    PadControl::Button(Button::LeftStick),
    PadControl::Button(Button::RightStick),
    PadControl::Button(Button::DPadUp),
    PadControl::Button(Button::DPadDown),
    PadControl::Button(Button::DPadLeft),
    PadControl::Button(Button::DPadRight),
    PadControl::Button(Button::Back),
    PadControl::Button(Button::Start),
    PadControl::Button(Button::Misc1),
    PadControl::Button(Button::LeftPaddle1),
    PadControl::Button(Button::RightPaddle1),
    PadControl::Button(Button::LeftPaddle2),
    PadControl::Button(Button::RightPaddle2),
];

/// A key, a button or a wheel in the file, by its name.
pub trait Control: Sized + Copy + PartialEq {
    const KIND: &str;
    fn name(self) -> String;
    /// Any letter case.
    fn from_name(name: &str) -> Option<Self>;
    /// Whether the file can hold it: some SDL controls have no name the file knows.
    fn named(self) -> bool {
        Self::from_name(&self.name()) == Some(self)
    }
}

impl Control for Scancode {
    const KIND: &str = "key";
    fn name(self) -> String {
        Scancode::name(self).to_owned()
    }
    fn from_name(name: &str) -> Option<Self> {
        Scancode::from_name(name)
    }
}

impl Control for MouseControl {
    const KIND: &str = "mouse control";
    fn name(self) -> String {
        match self {
            Self::Button(button) => format!("{button:?}"),
            wheel => format!("{wheel:?}"),
        }
    }
    fn from_name(name: &str) -> Option<Self> {
        find(&MOUSE_CONTROLS, name)
    }
}

impl Control for PadControl {
    const KIND: &str = "gamepad control";
    fn name(self) -> String {
        match self {
            Self::Button(button) => format!("{button:?}"),
            Self::Trigger(axis) => format!("{axis:?}"),
        }
    }
    fn from_name(name: &str) -> Option<Self> {
        find(&PAD_CONTROLS, name)
    }
}

fn find<T: Control>(controls: &[T], name: &str) -> Option<T> {
    (controls.iter().copied()).find(|control| control.name().eq_ignore_ascii_case(name))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Named<T>(pub T);

impl<T: Control> Serialize for Named<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.name())
    }
}

impl<'de, T: Control> Deserialize<'de> for Named<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        T::from_name(&name)
            .map(Named)
            .ok_or_else(|| D::Error::custom(format!("unknown {} {name:?}", T::KIND)))
    }
}

impl Default for Video {
    fn default() -> Self {
        Self {
            fullscreen: false,
            vsync: true,
            backend: None,
        }
    }
}

impl Default for Sound {
    /// The original's new game, but in stereo.
    fn default() -> Self {
        let volume = engine::sound::Volume::default();
        Self {
            stereo: true,
            music: volume.music,
            effects: volume.effects,
            driver: None,
        }
    }
}

impl Sound {
    pub fn volume(&self) -> engine::sound::Volume {
        engine::sound::Volume {
            music: self.music,
            effects: self.effects,
        }
    }
}

impl Default for Sensitivity {
    fn default() -> Self {
        Self {
            mouse: 0.002,
            right_stick: 1.0,
            invert_y: false,
            stick_invert_y: false,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        use Action::*;
        use MouseControl::{WheelDown, WheelUp};
        let pad = PadControl::Button;
        let mouse = MouseControl::Button;
        Self {
            // Off, as the original's new game.
            vibration: false,
            video: Video::default(),
            sound: Sound::default(),
            data: Data::default(),
            sensitivity: Sensitivity::default(),
            keyboard: bindings([
                (Forward, vec![Scancode::W, Scancode::Up]),
                (Back, vec![Scancode::S, Scancode::Down]),
                (Left, vec![Scancode::Left]),
                (Right, vec![Scancode::Right]),
                (SideLeft, vec![Scancode::A]),
                (SideRight, vec![Scancode::D]),
                (Jump, vec![Scancode::Space]),
                (Attack, vec![Scancode::F]),
                (Crouch, vec![Scancode::LCtrl, Scancode::RCtrl]),
                (Item, vec![Scancode::G]),
                (CrouchR1, vec![Scancode::LShift]),
                (Look, vec![Scancode::R]),
                (ItemPrev, vec![Scancode::Q]),
                (ItemNext, vec![Scancode::E]),
                (Pause, vec![Scancode::Return]),
                (Map, vec![Scancode::Tab]),
            ]),
            mouse: bindings([
                (Attack, vec![mouse(MouseButton::Left)]),
                (Item, vec![mouse(MouseButton::Right)]),
                (ItemPrev, vec![WheelUp]),
                (ItemNext, vec![WheelDown]),
            ]),
            gamepad: bindings([
                (Forward, vec![pad(Button::DPadUp)]),
                (Back, vec![pad(Button::DPadDown)]),
                (Left, vec![pad(Button::DPadLeft)]),
                (Right, vec![pad(Button::DPadRight)]),
                (Jump, vec![pad(Button::South)]),
                (Attack, vec![pad(Button::West)]),
                (Item, vec![pad(Button::North)]),
                (Crouch, vec![pad(Button::East)]),
                (CrouchR1, vec![pad(Button::RightShoulder)]),
                (Look, vec![pad(Button::LeftShoulder)]),
                (ItemPrev, vec![PadControl::Trigger(Axis::TriggerRight)]),
                (ItemNext, vec![PadControl::Trigger(Axis::TriggerLeft)]),
                (Pause, vec![pad(Button::Start)]),
                (Map, vec![pad(Button::Back)]),
            ]),
        }
    }
}

fn bindings<T, const N: usize>(table: [(Action, Vec<T>); N]) -> Bindings<T> {
    (table.into_iter())
        .map(|(action, controls)| (action, controls.into_iter().map(Named).collect()))
        .collect()
}

impl Settings {
    /// `control` does `action` and nothing else of its device does.
    pub fn bind<T: PartialEq>(bindings: &mut Bindings<T>, action: Action, control: T) {
        for controls in bindings.values_mut() {
            controls.retain(|c| c.0 != control);
        }
        bindings.entry(action).or_default().push(Named(control));
    }

    /// The file, or the defaults, which it then holds for the player to edit.
    pub fn load(path: &Path) -> Result<Self, Box<dyn Error>> {
        match std::fs::read_to_string(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let settings = Self::default();
                settings.save(path)?;
                Ok(settings)
            }
            Err(error) => Err(in_file(path, &error).into()),
            Ok(text) => Self::parse(&text).map_err(|e| in_file(path, &e).into()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), Box<dyn Error>> {
        std::fs::write(path, toml::to_string(self)?).map_err(|e| in_file(path, &e).into())
    }

    fn parse(text: &str) -> Result<Self, toml::de::Error> {
        let file: Self = toml::from_str(text)?;
        let defaults = Self::default();
        let mut settings = Self {
            keyboard: defaults.keyboard,
            mouse: defaults.mouse,
            gamepad: defaults.gamepad,
            ..file
        };
        merge(&mut settings.keyboard, file.keyboard);
        merge(&mut settings.mouse, file.mouse);
        merge(&mut settings.gamepad, file.gamepad);
        Ok(settings)
    }
}

/// The file's bindings over the defaults; a control the file binds leaves the actions it does not
/// name, so an older file keeps what its controls do.
fn merge<T: PartialEq>(defaults: &mut Bindings<T>, file: Bindings<T>) {
    for controls in defaults.values_mut() {
        controls.retain(|c| !file.values().flatten().any(|f| f.0 == c.0));
    }
    defaults.extend(file);
}

fn in_file(path: &Path, error: &dyn Error) -> String {
    format!("{}: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_go_through_the_file_unchanged() {
        let text = toml::to_string(&Settings::default()).unwrap();
        assert_eq!(
            Settings::parse(&text).unwrap(),
            Settings::default(),
            "{text}"
        );
    }

    #[test]
    fn a_rebound_action_leaves_the_others() {
        let settings = Settings::parse("[mouse]\nattack = [\"middle\"]\nitem = []\n").unwrap();
        let mut expected = Settings::default();
        expected.mouse.insert(
            Action::Attack,
            vec![Named(MouseControl::Button(MouseButton::Middle))],
        );
        expected.mouse.insert(Action::Item, vec![]);
        assert_eq!(settings, expected);
    }

    #[test]
    fn vibration_sound_and_stick_invert_go_through_the_file() {
        let mut settings = Settings::default();
        settings.vibration = !settings.vibration;
        settings.sensitivity.stick_invert_y = !settings.sensitivity.stick_invert_y;
        settings.sound.stereo = !settings.sound.stereo;
        settings.sound.music ^= 1;
        settings.sound.effects ^= 1;
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(Settings::parse(&text).unwrap(), settings, "{text}");
    }

    #[test]
    fn the_data_folder_goes_through_the_file() {
        let settings =
            Settings::parse("[data]\npath = \"/games/tenchu\"\nedition = \"jp1\"\n").unwrap();
        assert_eq!(settings.data.path, Some(PathBuf::from("/games/tenchu")));
        assert_eq!(settings.data.edition, Some(Edition::Jp1));
    }

    #[test]
    fn binding_a_used_control_moves_it() {
        let mut keyboard = Settings::default().keyboard;
        Settings::bind(&mut keyboard, Action::Attack, Scancode::Space);
        assert_eq!(
            keyboard[&Action::Attack],
            [Named(Scancode::F), Named(Scancode::Space)]
        );
        assert_eq!(keyboard[&Action::Jump], []);
    }

    #[test]
    fn r1_of_an_older_file_stays_a_crouch() {
        let settings =
            Settings::parse("[gamepad]\ncrouch = [\"East\", \"RightShoulder\"]\n").unwrap();
        let mut expected = Settings::default();
        let r1 = Named(PadControl::Button(Button::RightShoulder));
        expected.gamepad.get_mut(&Action::Crouch).unwrap().push(r1);
        expected.gamepad.insert(Action::CrouchR1, vec![]);
        assert_eq!(settings, expected);
    }

    fn held<T: PartialEq>(bindings: &Bindings<T>, control: T) -> Buttons {
        let mut input = Input::default();
        for (action, controls) in bindings {
            if controls.iter().any(|c| c.0 == control) {
                action.press(&mut input);
            }
        }
        Buttons::from_bits_retain(input.held)
    }

    #[test]
    fn the_keyboard_and_the_gamepad_hold_r1() {
        let settings = Settings::default();
        let r1 = PadControl::Button(Button::RightShoulder);
        assert_eq!(held(&settings.keyboard, Scancode::LShift), Buttons::R1);
        assert_eq!(held(&settings.gamepad, r1), Buttons::R1);
    }

    #[test]
    fn the_keyboard_alone_enters_the_codes() {
        // The all-stages code: R1 held, → ↑ △ □.
        let keyboard = Settings::default().keyboard;
        let keys = [
            (Scancode::LShift, Buttons::R1),
            (Scancode::Right, Buttons::RIGHT),
            (Scancode::Up, Buttons::FORWARD),
            (Scancode::G, Buttons::ITEM),
            (Scancode::F, Buttons::ATTACK),
        ];
        for (key, bit) in keys {
            assert_eq!(held(&keyboard, key), bit, "{key:?}");
        }
    }

    #[test]
    fn an_unknown_control_names_its_line() {
        let error =
            Settings::parse("[sensitivity]\nmouse = 0.003\n\n[gamepad]\njump = [\"Cross\"]\n")
                .unwrap_err()
                .to_string();
        assert!(error.contains("line 5"), "{error}");
        assert!(
            error.contains("unknown gamepad control \"Cross\""),
            "{error}"
        );
    }
}
