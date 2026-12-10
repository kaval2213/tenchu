//! The window's menu: an egui overlay over the paused game.

use std::sync::atomic::Ordering;
use std::thread::{self, JoinHandle};
use std::time::Instant;

use egui::{
    Align2, Button, CursorIcon, Event as UiEvent, Key, Modifiers, MouseWheelUnit, PointerButton,
    ProgressBar, RawInput, Slider,
};
use engine::disc;
use engine::sound::MAX_VOLUME;
use sdl3::VideoSubsystem;
use sdl3::clipboard::ClipboardUtil;
use sdl3::event::Event;
use sdl3::keyboard::{Keycode, Mod, Scancode, TextInputUtil};
use sdl3::mouse::{Cursor, MouseButton, MouseWheelDirection, SystemCursor};
use sdl3::video::Window;
use wgpu::Backend;

use crate::data::{self, DataDir, Job, Pick};
use crate::input::stick;
use crate::settings::{Action, Bindings, Control, MouseControl, PadControl, Settings};
use crate::{BACKENDS, drivers, probe, remembered, remembered_driver};

pub enum Choice {
    Resume,
    Quit,
    /// The GPU backend changed: the game runs again on it.
    Restart,
}

/// What the menu keeps between frames.
struct State {
    tab: Tab,
    /// The action whose "+" waits for the next press of its device.
    waiting: Option<(Action, Device)>,
    backend: Probed,
    driver: Probed,
}

/// A choice whose probe runs before it is taken.
#[derive(Default)]
struct Probed {
    running: Option<(&'static str, JoinHandle<Result<(), String>>)>,
    failed: Option<String>,
}

impl Probed {
    fn start(&mut self, args: [&'static str; 2]) {
        self.failed = None;
        self.running = Some((args[1], thread::spawn(move || probe(&args))));
    }

    /// The probed choice once its probe passes.
    fn passed(&mut self) -> Option<&'static str> {
        if !self.running.as_ref()?.1.is_finished() {
            return None;
        }
        let (name, thread) = self.running.take()?;
        let outcome = thread
            .join()
            .unwrap_or_else(|_| Err("the probe thread panicked".to_owned()));
        match outcome {
            Ok(()) => Some(name),
            Err(why) => {
                self.failed = Some(why);
                None
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Controls,
    Display,
    Sound,
    Data,
}

#[derive(Clone, Copy, PartialEq)]
enum Device {
    Keyboard,
    Mouse,
    Gamepad,
}

/// A control pressed for an action that waits for one.
enum Caught {
    Key(Scancode),
    Mouse(MouseControl),
    Pad(PadControl),
}

pub struct Ui {
    ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
    input: RawInput,
    modifiers: Modifiers,
    clipboard: ClipboardUtil,
    text: TextInputUtil,
    start: Instant,
    state: State,
    caught: Option<(Action, Caught)>,
    /// SDL shows the cursor only while it lives.
    cursor: Option<(SystemCursor, Cursor)>,
}

impl Ui {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, video: &VideoSubsystem) -> Self {
        Self {
            ctx: egui::Context::default(),
            renderer: egui_wgpu::Renderer::new(device, format, Default::default()),
            input: RawInput::default(),
            modifiers: Modifiers::NONE,
            clipboard: video.clipboard(),
            text: video.text_input(),
            start: Instant::now(),
            state: State {
                tab: Tab::Controls,
                waiting: None,
                backend: Probed::default(),
                driver: Probed::default(),
            },
            caught: None,
            cursor: None,
        }
    }

    pub fn show_data(&mut self) {
        self.state.tab = Tab::Data;
    }

    /// Waiting for a control to bind: Esc cancels it rather than closing the menu.
    pub fn capturing(&self) -> bool {
        self.state.waiting.is_some()
    }

    pub fn event(&mut self, event: &Event, window: &Window) {
        if let Some((action, device)) = self.state.waiting {
            if let Event::KeyDown {
                scancode: Some(Scancode::Escape),
                ..
            } = event
            {
                self.state.waiting = None;
            } else if let Some(control) = caught(event, device) {
                self.state.waiting = None;
                self.caught = Some((action, control));
            }
            return;
        }
        // SDL gives the mouse in window coordinates; egui wants points.
        let at =
            |x: f32, y: f32| egui::pos2(x, y) * window.pixel_density() / window.display_scale();
        let modifiers = self.modifiers;
        let ui_event = match *event {
            Event::MouseMotion { x, y, .. } => UiEvent::PointerMoved(at(x, y)),
            Event::MouseButtonDown {
                mouse_btn, x, y, ..
            }
            | Event::MouseButtonUp {
                mouse_btn, x, y, ..
            } => {
                let Some(button) = pointer_button(mouse_btn) else {
                    return;
                };
                UiEvent::PointerButton {
                    pos: at(x, y),
                    button,
                    pressed: matches!(event, Event::MouseButtonDown { .. }),
                    modifiers,
                }
            }
            Event::MouseWheel {
                x, y, direction, ..
            } => {
                let sign = if direction == MouseWheelDirection::Flipped {
                    -1.0
                } else {
                    1.0
                };
                UiEvent::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: egui::vec2(x, y) * sign,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers,
                }
            }
            Event::TextInput { ref text, .. } => UiEvent::Text(text.clone()),
            Event::KeyDown {
                keycode: Some(keycode),
                keymod,
                repeat,
                ..
            }
            | Event::KeyUp {
                keycode: Some(keycode),
                keymod,
                repeat,
                ..
            } => {
                if self.modifiers != egui_modifiers(keymod) {
                    self.modifiers = egui_modifiers(keymod);
                    self.input
                        .events
                        .push(UiEvent::ModifiersChanged(self.modifiers));
                }
                let pressed = matches!(event, Event::KeyDown { .. });
                let modifiers = self.modifiers;
                match keycode {
                    Keycode::V if (pressed && modifiers.command) => {
                        let Ok(text) = self.clipboard.clipboard_text() else {
                            return;
                        };
                        UiEvent::Paste(text)
                    }
                    Keycode::C if (pressed && modifiers.command) => UiEvent::Copy,
                    Keycode::X if (pressed && modifiers.command) => UiEvent::Cut,
                    _ => {
                        let Some(key) = Key::from_name(&keycode.name()) else {
                            return;
                        };
                        UiEvent::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat,
                            modifiers,
                        }
                    }
                }
            }
            _ => return,
        };
        self.input.events.push(ui_event);
    }

    /// Runs the menu for a frame; `paint` draws its output. `playing`: a restart would end the
    /// stage.
    pub fn run(
        &mut self,
        window: &Window,
        settings: &mut Settings,
        data: &mut DataDir,
        playing: bool,
    ) -> (Option<Choice>, egui::FullOutput) {
        match self.caught.take() {
            Some((action, Caught::Key(key))) => Settings::bind(&mut settings.keyboard, action, key),
            Some((action, Caught::Mouse(control))) => {
                Settings::bind(&mut settings.mouse, action, control);
            }
            Some((action, Caught::Pad(control))) => {
                Settings::bind(&mut settings.gamepad, action, control);
            }
            None => {}
        }
        let (width, height) = window.size_in_pixels();
        let scale = window.display_scale();
        let mut input = std::mem::take(&mut self.input);
        input.time = Some(self.start.elapsed().as_secs_f64());
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width as f32, height as f32) / scale,
        ));
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);
        let mut choice = None;
        let output = self.ctx.run_pass(input, |ctx| {
            choice = menu(ctx, window, settings, data, &mut self.state, playing);
        });

        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                let _ = self.clipboard.set_clipboard_text(text);
            }
        }
        let shape = system_cursor(output.platform_output.cursor_icon);
        if (self.cursor.as_ref().map(|(set, _)| *set) != Some(shape))
            && let Ok(cursor) = Cursor::from_system(shape)
        {
            cursor.set();
            self.cursor = Some((shape, cursor));
        }
        match self.ctx.egui_wants_keyboard_input() {
            true if !self.text.is_active(window) => self.text.start(window),
            false if self.text.is_active(window) => self.text.stop(window),
            _ => {}
        }
        (choice, output)
    }

    /// Draws `output` of `run` over `target`.
    pub fn paint(
        &mut self,
        window: &Window,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        output: egui::FullOutput,
    ) {
        let (width, height) = window.size_in_pixels();
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [width, height],
            pixels_per_point: output.pixels_per_point,
        };
        let shapes = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let mut textures = output.textures_delta;
        for (id, deltas) in textures.set.drain() {
            for delta in deltas {
                self.renderer.update_texture(device, queue, id, &delta);
            }
        }
        let uploads = self
            .renderer
            .update_buffers(device, queue, encoder, &shapes, &screen);
        queue.submit(uploads);
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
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
            })
            .forget_lifetime();
        self.renderer.render(&mut pass, &shapes, &screen);
        drop(pass);
        for id in textures.free.drain() {
            self.renderer.free_texture(&id);
        }
    }
}

fn menu(
    ctx: &egui::Context,
    window: &Window,
    settings: &mut Settings,
    data: &mut DataDir,
    state: &mut State,
    playing: bool,
) -> Option<Choice> {
    let State {
        tab,
        waiting,
        backend,
        driver,
    } = state;
    let mut choice = None;
    if let Some(name) = backend.passed() {
        settings.video.backend = Some(name.to_owned());
        choice = Some(Choice::Restart);
    }
    if let Some(name) = driver.passed() {
        settings.sound.driver = Some(name.to_owned());
    }
    egui::Window::new("Tenchu")
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(tab, Tab::Controls, "Controls");
                ui.selectable_value(tab, Tab::Display, "Display");
                ui.selectable_value(tab, Tab::Sound, "Sound");
                ui.selectable_value(tab, Tab::Data, "Data");
            });
            ui.separator();
            match tab {
                Tab::Controls => controls(ui, settings, waiting),
                Tab::Display => {
                    ui.checkbox(&mut settings.video.fullscreen, "Fullscreen");
                    ui.checkbox(&mut settings.video.vsync, "VSync");
                    probed_choice(
                        ui,
                        "GPU backend",
                        "gpu",
                        BACKENDS.iter().map(|option| option.to_str()),
                        remembered(settings.video.backend.as_deref()).map(Backend::to_str),
                        backend,
                    );
                    if playing {
                        ui.label("Changing it restarts the game: the stage ends.");
                    }
                }
                Tab::Sound => {
                    let sound = &mut settings.sound;
                    ui.checkbox(&mut sound.stereo, "Stereo");
                    ui.add(volume(&mut sound.music, "Music"));
                    ui.add(volume(&mut sound.effects, "Effects"));
                    probed_choice(
                        ui,
                        "Audio driver",
                        "audio",
                        drivers(),
                        remembered_driver(sound.driver.as_deref()),
                        driver,
                    );
                }
                Tab::Data => data_tab(ui, window, data),
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(data.opened.is_some(), Button::new("Resume"))
                    .clicked()
                {
                    choice = Some(Choice::Resume);
                }
                if ui.button("Quit").clicked() {
                    choice = Some(Choice::Quit);
                }
            });
        });
    choice
}

/// `options` of the probe `kind`, `current` checked; another one picked is probed.
fn probed_choice(
    ui: &mut egui::Ui,
    label: &str,
    kind: &'static str,
    options: impl Iterator<Item = &'static str>,
    current: Option<&'static str>,
    probed: &mut Probed,
) {
    let mut picked = current;
    ui.horizontal(|ui| {
        ui.add_enabled_ui(probed.running.is_none(), |ui| {
            egui::ComboBox::from_label(label)
                .selected_text(current.unwrap_or(""))
                .show_ui(ui, |ui| {
                    for option in options {
                        ui.selectable_value(&mut picked, Some(option), option);
                    }
                });
        });
        if probed.running.is_some() {
            ui.spinner();
            ui.label("Checking…");
        }
    });
    if let Some(option) = picked
        && (picked != current)
    {
        probed.start([kind, option]);
    }
    if let Some(why) = &probed.failed {
        ui.colored_label(ui.visuals().error_fg_color, why);
    }
}

/// 0..=`MAX_VOLUME` shown as 0–100 %.
fn volume<'a>(value: &'a mut u8, text: &str) -> Slider<'a> {
    let max = f64::from(MAX_VOLUME);
    Slider::new(value, 0..=MAX_VOLUME)
        .text(text)
        .custom_formatter(move |v, _| format!("{:.0} %", v * 100.0 / max))
        .custom_parser(move |s| {
            let percent: f64 = s.trim_end_matches(['%', ' ']).parse().ok()?;
            Some((percent * max / 100.0).round())
        })
}

fn controls(ui: &mut egui::Ui, settings: &mut Settings, waiting: &mut Option<(Action, Device)>) {
    egui::Grid::new("bindings").striped(true).show(ui, |ui| {
        ui.label("");
        ui.strong("Keyboard");
        ui.strong("Mouse");
        ui.strong("Gamepad");
        ui.end_row();
        for action in Action::ALL {
            ui.label(format!("{action:?}"));
            cell(
                ui,
                &mut settings.keyboard,
                action,
                Device::Keyboard,
                waiting,
            );
            cell(ui, &mut settings.mouse, action, Device::Mouse, waiting);
            cell(ui, &mut settings.gamepad, action, Device::Gamepad, waiting);
            ui.end_row();
        }
    });
    ui.separator();
    let sensitivity = &mut settings.sensitivity;
    ui.add(
        Slider::new(&mut sensitivity.mouse, 0.0005..=0.01)
            .logarithmic(true)
            .text("Mouse sensitivity"),
    );
    ui.add(Slider::new(&mut sensitivity.right_stick, 0.25..=4.0).text("Right stick sensitivity"));
    ui.checkbox(&mut sensitivity.invert_y, "Invert mouse Y");
    ui.checkbox(&mut sensitivity.stick_invert_y, "Invert right stick Y");
    ui.checkbox(&mut settings.vibration, "Vibration");
    if ui.button("Defaults").clicked() {
        *settings = Settings {
            video: settings.video.clone(),
            sound: settings.sound.clone(),
            data: settings.data.clone(),
            ..Settings::default()
        };
        *waiting = None;
    }
}

fn data_tab(ui: &mut egui::Ui, window: &Window, data: &mut DataDir) {
    ui.label(format!("Folder: {}", data.path.display()));
    let playing = data.opened.as_ref().map(|opened| opened.edition());
    ui.add_enabled_ui(data.job.is_none(), |ui| {
        ui.horizontal(|ui| {
            for edition in data.imported() {
                if ui
                    .selectable_label(playing == Some(edition), data::name(edition))
                    .clicked()
                {
                    data.select(edition);
                }
            }
        });
    });
    match &data.job {
        Some(Job::Choosing(..)) => {
            ui.label("Choosing...");
        }
        Some(Job::Checking(dir, _)) => {
            ui.label(format!("Checking {}...", dir.display()));
        }
        Some(Job::Importing(progress, _)) => {
            let done = progress.done.load(Ordering::Relaxed) as f32;
            let total = progress.total.load(Ordering::Relaxed).max(1) as f32;
            let part = done / total;
            ui.add(ProgressBar::new(part).text(format!("Importing: {:.0}%", part * 100.0)));
        }
        None if data.opened.is_some() => {
            ui.label("Ready");
        }
        None => {
            ui.label("No game data: import it from a Tenchu disc.");
        }
    }
    if let Some(error) = &data.error {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    ui.add_enabled_ui(data.job.is_none(), |ui| {
        if ui.button("Use existing folder...").clicked() {
            data.pick(Pick::Folder, window);
        }
        for drive in disc::drives() {
            if ui
                .button(format!("Import from the disc in {}", drive.display()))
                .clicked()
            {
                data.import(drive);
            }
        }
        if ui.button("Import from a disc image...").clicked() {
            data.pick(Pick::Image, window);
        }
    });
}

/// An action's controls of a device: a click on one unbinds it, "+" binds the device's next press.
fn cell<T: Control>(
    ui: &mut egui::Ui,
    bindings: &mut Bindings<T>,
    action: Action,
    device: Device,
    waiting: &mut Option<(Action, Device)>,
) {
    ui.horizontal(|ui| {
        if let Some(controls) = bindings.get_mut(&action) {
            controls.retain(|control| {
                !ui.button(control.0.name())
                    .on_hover_text("Unbind")
                    .clicked()
            });
        }
        if *waiting == Some((action, device)) {
            ui.label("Press...").on_hover_text("Esc cancels");
        } else if ui.button("+").on_hover_text("Bind").clicked() {
            *waiting = Some((action, device));
        }
    });
}

/// The press `device` makes in `event`, if the file can name it.
fn caught(event: &Event, device: Device) -> Option<Caught> {
    match (device, event) {
        (
            Device::Keyboard,
            &Event::KeyDown {
                scancode: Some(key),
                repeat: false,
                ..
            },
        ) => named(key).map(Caught::Key),
        (Device::Mouse, &Event::MouseButtonDown { mouse_btn, .. }) => {
            named(MouseControl::Button(mouse_btn)).map(Caught::Mouse)
        }
        (Device::Mouse, &Event::MouseWheel { y, direction, .. }) => {
            MouseControl::wheel(y, direction).map(Caught::Mouse)
        }
        (Device::Gamepad, &Event::GamepadButtonDown { button, .. }) => {
            named(PadControl::Button(button)).map(Caught::Pad)
        }
        (Device::Gamepad, &Event::GamepadAxisMotion { axis, value, .. }) if stick(value) > 0.0 => {
            named(PadControl::Trigger(axis)).map(Caught::Pad)
        }
        _ => None,
    }
}

fn named<T: Control>(control: T) -> Option<T> {
    control.named().then_some(control)
}

fn pointer_button(button: MouseButton) -> Option<PointerButton> {
    Some(match button {
        MouseButton::Left => PointerButton::Primary,
        MouseButton::Right => PointerButton::Secondary,
        MouseButton::Middle => PointerButton::Middle,
        MouseButton::X1 => PointerButton::Extra1,
        MouseButton::X2 => PointerButton::Extra2,
        MouseButton::Unknown => return None,
    })
}

fn system_cursor(icon: CursorIcon) -> SystemCursor {
    use CursorIcon as I;
    match icon {
        I::PointingHand | I::Grab | I::Grabbing => SystemCursor::Hand,
        I::Text | I::VerticalText => SystemCursor::IBeam,
        I::Wait => SystemCursor::Wait,
        I::Progress => SystemCursor::WaitArrow,
        I::Crosshair => SystemCursor::Crosshair,
        I::Move | I::AllScroll => SystemCursor::SizeAll,
        I::NoDrop | I::NotAllowed => SystemCursor::No,
        I::ResizeHorizontal | I::ResizeEast | I::ResizeWest | I::ResizeColumn => {
            SystemCursor::SizeWE
        }
        I::ResizeVertical | I::ResizeNorth | I::ResizeSouth | I::ResizeRow => SystemCursor::SizeNS,
        I::ResizeNeSw | I::ResizeNorthEast | I::ResizeSouthWest => SystemCursor::SizeNESW,
        I::ResizeNwSe | I::ResizeNorthWest | I::ResizeSouthEast => SystemCursor::SizeNWSE,
        _ => SystemCursor::Arrow,
    }
}

fn egui_modifiers(keymod: Mod) -> Modifiers {
    let ctrl = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
    let gui = keymod.intersects(Mod::LGUIMOD | Mod::RGUIMOD);
    Modifiers {
        alt: keymod.intersects(Mod::LALTMOD | Mod::RALTMOD),
        ctrl,
        shift: keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD),
        mac_cmd: cfg!(target_os = "macos") && gui,
        command: if cfg!(target_os = "macos") { gui } else { ctrl },
    }
}
