//! The player's commands from the keyboard, the mouse and the first gamepad connected.

use engine::Input;
use engine::camera::LOOK_STEP;
use engine::glam::Vec2;
use engine::human::Buttons;
use engine::pad::PAD_START;
use sdl3::GamepadSubsystem;
use sdl3::event::Event;
use sdl3::gamepad::{Axis, Gamepad};
use sdl3::keyboard::{KeyboardState, Scancode};
use sdl3::mouse::{MouseState, MouseUtil};
use sdl3::video::Window;

use crate::settings::{Action, Bindings, MouseControl, PadControl, Sensitivity, Settings};

/// Of a stick's or a trigger's travel, what counts as nothing.
const DEAD_ZONE: f32 = 0.25;

/// The devices and what they did between ticks.
pub struct Controls {
    gamepads: GamepadSubsystem,
    mouse: MouseUtil,
    gamepad: Option<Gamepad>,
    sensitivity: Sensitivity,
    keys: Vec<(Scancode, Action)>,
    mouse_controls: Vec<(MouseControl, Action)>,
    pad_controls: Vec<(PadControl, Action)>,
    /// The mouse in relative mode: it turns, its buttons strike and use items.
    captured: bool,
    /// Mouse movement since the last tick, in points.
    moved: Vec2,
    /// Wheel turns since the last tick: they press their controls for one tick.
    wheel: Vec<MouseControl>,
    /// The last commands came from the gamepad, and it was pulled out since: the next tick presses
    /// Start, as the original pauses on a lost pad.
    pad_playing: bool,
    pad_lost: bool,
}

impl Controls {
    pub fn new(gamepads: GamepadSubsystem, mouse: MouseUtil, settings: &Settings) -> Self {
        let mut controls = Self {
            gamepads,
            mouse,
            gamepad: None,
            sensitivity: settings.sensitivity,
            keys: Vec::new(),
            mouse_controls: Vec::new(),
            pad_controls: Vec::new(),
            captured: false,
            moved: Vec2::ZERO,
            wheel: Vec::new(),
            pad_playing: false,
            pad_lost: false,
        };
        controls.set(settings);
        controls
    }

    /// Takes the bindings and the sensitivity anew.
    pub fn set(&mut self, settings: &Settings) {
        self.sensitivity = settings.sensitivity;
        self.keys = flatten(&settings.keyboard);
        self.mouse_controls = flatten(&settings.mouse);
        self.pad_controls = flatten(&settings.gamepad);
    }

    /// Takes the mouse into the window, or lets it go; what it did before goes.
    pub fn capture(&mut self, window: &Window, on: bool) {
        if on == self.captured {
            return;
        }
        self.mouse.set_relative_mouse_mode(window, on);
        self.captured = on;
        self.moved = Vec2::ZERO;
        self.wheel.clear();
    }

    pub fn event(&mut self, event: &Event) {
        match *event {
            Event::MouseMotion { xrel, yrel, .. } if self.captured => {
                self.moved += Vec2::new(xrel, yrel);
            }
            Event::MouseWheel { y, direction, .. } if self.captured => {
                self.wheel.extend(MouseControl::wheel(y, direction));
            }
            Event::GamepadAdded { which, .. } if self.gamepad.is_none() => {
                self.gamepad = self.gamepads.open(which).ok();
            }
            Event::GamepadRemoved { which, .. }
                if self.gamepad.as_ref().and_then(|g| g.id().ok()) == Some(which) =>
            {
                self.pad_lost = self.pad_playing;
                self.gamepad = (self.gamepads.gamepads().ok())
                    .and_then(|ids| ids.into_iter().find_map(|id| self.gamepads.open(id).ok()));
            }
            _ => {}
        }
    }

    /// Runs the gamepad's motors for a tick of `hz` a second: the small one on or off, the large
    /// one by 0–255 (`Vibration::motors`).
    pub fn rumble(&mut self, (small, large): (bool, u8), hz: u32) {
        if let Some(pad) = &mut self.gamepad {
            // A gamepad without motors has nothing to run.
            let _ = pad.set_rumble(
                u16::from(large) * 257,
                if small { u16::MAX } else { 0 },
                1000 / hz,
            );
        }
    }

    /// The commands for the next tick; `turn` — the player's `Human::turn`, which the right stick's
    /// full tilt doubles; `pause_on_loss` — the edition pauses when the gamepad is pulled out
    /// (Japan's does not).
    pub fn take(
        &mut self,
        keys: &KeyboardState,
        mouse: MouseState,
        turn: f32,
        pause_on_loss: bool,
    ) -> Input {
        let mut input = Input::default();
        if std::mem::take(&mut self.pad_lost) {
            self.pad_playing = false;
            if pause_on_loss {
                input.held = PAD_START;
                return input;
            }
        }
        for &(key, action) in &self.keys {
            if keys.is_scancode_pressed(key) {
                action.press(&mut input);
            }
        }
        let moved = std::mem::take(&mut self.moved) * self.sensitivity.mouse as f32;
        let wheel = std::mem::take(&mut self.wheel);
        if self.captured {
            for &(control, action) in &self.mouse_controls {
                let pressed = match control {
                    MouseControl::Button(button) => mouse.is_mouse_button_pressed(button),
                    MouseControl::WheelUp | MouseControl::WheelDown => wheel.contains(&control),
                };
                if pressed {
                    action.press(&mut input);
                }
            }
            input.turn = moved.x;
            // Mouse down looks down: the arrows are the other way round (↓ looks up), the right
            // stick by default as them.
            input.look = match self.sensitivity.invert_y {
                true => Vec2::new(moved.x, -moved.y),
                false => moved,
            };
        }
        if let Some(pad) = &self.gamepad {
            let before = (input.held, input.side);
            for &(control, action) in &self.pad_controls {
                let pressed = match control {
                    PadControl::Button(button) => pad.button(button),
                    PadControl::Trigger(axis) => stick(pad.axis(axis)) > 0.0,
                };
                if pressed {
                    action.press(&mut input);
                }
            }
            let (x, y) = (stick(pad.axis(Axis::LeftX)), stick(pad.axis(Axis::LeftY)));
            input.held |= direction(y, Buttons::BACK, Buttons::FORWARD).bits();
            input.side |= direction(x, Buttons::RIGHT, Buttons::LEFT);
            let (x, y) = (stick(pad.axis(Axis::RightX)), stick(pad.axis(Axis::RightY)));
            let speed = self.sensitivity.right_stick as f32;
            input.turn += x * speed * 2.0 * turn;
            let y = if self.sensitivity.stick_invert_y {
                y
            } else {
                -y
            };
            input.look += Vec2::new(x, y) * speed * engine::angle(LOOK_STEP);
            if (input.held, input.side) != before {
                self.pad_playing = true;
            } else if before != (0, Buttons::empty()) {
                self.pad_playing = false;
            }
        }
        input
    }
}

fn flatten<T: Copy>(bindings: &Bindings<T>) -> Vec<(T, Action)> {
    (bindings.iter())
        .flat_map(|(&action, controls)| controls.iter().map(move |control| (control.0, action)))
        .collect()
}

/// An axis from −1 to 1, 0 within the dead zone and full travel past it.
pub fn stick(value: i16) -> f32 {
    let v = (value as f32 / i16::MAX as f32).clamp(-1.0, 1.0);
    (v.abs() - DEAD_ZONE).max(0.0) / (1.0 - DEAD_ZONE) * v.signum()
}

fn direction(v: f32, plus: Buttons, minus: Buttons) -> Buttons {
    match () {
        _ if v > 0.0 => plus,
        _ if v < 0.0 => minus,
        _ => Buttons::empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticks_start_past_the_dead_zone() {
        assert_eq!(stick(0), 0.0);
        assert_eq!(stick((0.2 * i16::MAX as f32) as i16), 0.0);
        assert_eq!(stick(i16::MAX), 1.0);
        assert_eq!(stick(i16::MIN), -1.0);
        let half = stick((0.625 * i16::MAX as f32) as i16);
        assert!((half - 0.5).abs() < 1e-3, "{half}");
    }
}
