#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod data;
mod input;
mod intro;
mod render;
mod scene;
mod settings;
mod ui;

use std::collections::VecDeque;
use std::error::Error;
use std::fs::File;
use std::io::{self, Read, Write};
use std::panic::resume_unwind;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::OnceLock;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use engine::briefing::Briefing;
use engine::card::{self, Card, ClearSave};
use engine::data::Data;
use engine::event::Outcome;
use engine::game_over;
use engine::glam::Vec2;
use engine::human::Buttons;
use engine::item_select;
use engine::loading::Loading;
use engine::results::{self, Next, Screen};
use engine::save::{self, Save};
use engine::sound::{self, Mixer};
use engine::{FixedStep, Game, edition};
use sdl3::audio::{AudioFormat, AudioSpec, AudioStreamOwner};
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::Scancode;
use sdl3::messagebox::{MessageBoxFlag, show_simple_message_box};
use sdl3::video::Window;
use wgpu::rwh::{DisplayHandle, HandleError, HasDisplayHandle, RawDisplayHandle};
use wgpu::{Backend, Backends};

use data::DataDir;
use input::Controls;
use intro::{Intro, Launch, Start};
use render::{Frame, Renderer, canvas};
use scene::{Images, Loaded, Signs, free, pictures, scene, screen_frame, upload_humans};
use settings::{Settings, Video};
use ui::{Choice, Ui};

const USAGE: &str = "usage: tenchu [disc image to import]";
/// Frames of sound queued for the device ahead of the mixer: 50 ms.
const SOUND_AHEAD: usize = sound::RATE as usize / 20;
/// The mixer's stereo.
const CHANNELS: usize = 2;
/// The hidden flag running this program as a probe of a backend: the parent survives a driver
/// that crashes it.
const PROBE: &str = "--probe";
/// A probe that has not exited by then has hung in the driver.
const PROBE_TIME: Duration = Duration::from_secs(10);
/// The GPU backends to probe, best first: the system's own API first.
const BACKENDS: &[Backend] = if cfg!(windows) {
    &[Backend::Dx12, Backend::Vulkan, Backend::Gl]
} else if cfg!(target_os = "macos") {
    &[Backend::Metal]
} else {
    &[Backend::Vulkan, Backend::Gl]
};
/// The SDL audio drivers to probe, best first; those this build of SDL lacks are skipped.
const DRIVERS: &[&str] = if cfg!(windows) {
    &["wasapi", "directsound"]
} else if cfg!(target_os = "macos") {
    &["coreaudio"]
} else {
    &["pipewire", "pulseaudio", "alsa"]
};
/// The SDL hint, and the environment variable over it, naming the audio driver.
const AUDIO_DRIVER: &str = "SDL_AUDIO_DRIVER";

/// `tenchu.log` in the pref directory, rewritten each launch; unbuffered: a line is on disk before
/// a crash that may follow it.
static LOG: OnceLock<File> = OnceLock::new();

/// Where the window goes next.
enum To {
    /// MENU: the title.
    Title,
    /// `save`'s stage.
    Stage,
    /// ENDING with the game's `rand` seed.
    Ending(u32),
}

/// `Game::new` in its thread, the signs drawn meanwhile and when it appeared.
type Stage = (JoinHandle<io::Result<Game>>, Signs, Instant);

/// A screen over the game; the queue's front ticks and shows.
enum Overlay {
    /// Alone: SLES, MENU or ENDING.
    Intro(Intro),
    /// While the stage loads, then the items.
    Briefing(Briefing, Images),
    /// The stage starts after it.
    Items(Box<dyn Screen<Pick = item_select::Pick>>, Images),
    /// `Outcome::Results` or `Outcome::GameOver`.
    Results(Box<dyn Screen<Pick = Next>>, Images, Outcome),
    /// The auto save after the results, then their pick.
    Saving(Box<dyn Screen<Pick = ()>>, Images, Next),
}

impl Overlay {
    fn free(self, renderer: &mut Renderer) {
        match self {
            Overlay::Intro(shown) => shown.free(renderer),
            Overlay::Briefing(_, images)
            | Overlay::Items(_, images)
            | Overlay::Results(_, images, _)
            | Overlay::Saving(_, images, _) => free(renderer, &images),
        }
    }

    fn sound(&mut self) -> Option<&mut sound::Sound> {
        match self {
            Overlay::Intro(shown) => shown.sound(),
            Overlay::Briefing(shown, _) => Some(shown.sound()),
            Overlay::Items(shown, _) => Some(shown.sound()),
            Overlay::Results(shown, ..) => Some(shown.sound()),
            Overlay::Saving(shown, ..) => Some(shown.sound()),
        }
    }

    /// `Screen::backs`.
    fn backs(&self) -> bool {
        match self {
            Overlay::Intro(shown) => shown.backs(),
            Overlay::Briefing(shown, _) => shown.backs(),
            Overlay::Items(shown, _) => shown.backs(),
            Overlay::Results(shown, ..) => shown.backs(),
            Overlay::Saving(shown, ..) => shown.backs(),
        }
    }

    fn frame(&self, alpha: f32, canvas: Vec2) -> Frame {
        match self {
            Overlay::Intro(shown) => shown.frame(alpha, canvas),
            Overlay::Briefing(shown, images) => screen_frame(shown, images, canvas),
            Overlay::Items(shown, images) => screen_frame(shown.as_ref(), images, canvas),
            Overlay::Results(shown, images, _) => screen_frame(shown.as_ref(), images, canvas),
            Overlay::Saving(shown, images, _) => screen_frame(shown.as_ref(), images, canvas),
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, kind, name] = &args[..]
        && (flag == PROBE)
    {
        let probed = match kind.as_str() {
            "gpu" => probe_gpu(Backends::from_comma_list(name)),
            "audio" => probe_audio(name),
            _ => Err(USAGE.into()),
        };
        let Err(error) = probed else {
            return ExitCode::SUCCESS;
        };
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    let Err(error) = run(args) else {
        return ExitCode::SUCCESS;
    };
    // Logged first: the message box blocks until the user closes it.
    log(&format!("Error: {error}"));
    let _ = show_simple_message_box(MessageBoxFlag::ERROR, "Tenchu", &error.to_string(), None);
    ExitCode::FAILURE
}

fn run(args: Vec<String>) -> Result<(), Box<dyn Error>> {
    let mut image = None;
    for arg in args {
        match arg.as_str() {
            _ if (image.is_none()) && (!arg.starts_with('-')) => image = Some(PathBuf::from(arg)),
            _ => return Err(USAGE.into()),
        }
    }

    let sdl = sdl3::init()?;
    let pref = sdl3::filesystem::get_pref_path("", "tenchu")?;
    let _ = LOG.set(File::create(pref.join("tenchu.log"))?);
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write_log(&info.to_string());
        default_hook(info);
    }));
    let settings_path = pref.join("settings.toml");
    let mut settings = Settings::load(&settings_path)?;
    let backends = match Backends::from_env() {
        Some(backends) => backends,
        None => match remembered(settings.video.backend.as_deref()) {
            Some(backend) => backend.into(),
            None => {
                let name = first_probed("gpu", BACKENDS.iter().map(|backend| backend.to_str()))?;
                settings.video.backend = Some(name.to_owned());
                settings.save(&settings_path)?;
                Backends::from_comma_list(name)
            }
        },
    };
    log(&format!("GPU backends: {backends:?}"));
    let video = sdl.video()?;
    let driver = match std::env::var_os(AUDIO_DRIVER) {
        Some(_) => Ok(None),
        None => match remembered_driver(settings.sound.driver.as_deref()) {
            Some(driver) => Ok(Some(driver)),
            None => {
                let probed = first_probed("audio", drivers());
                if let Ok(driver) = probed {
                    settings.sound.driver = Some(driver.to_owned());
                    settings.save(&settings_path)?;
                }
                probed.map(Some)
            }
        },
    };
    // No sound device: the game plays silent.
    let mut audio = driver
        .and_then(|driver| open_audio(&sdl, driver).map_err(|e| e.to_string()))
        .inspect_err(|e| log(&format!("no sound: {e}")))
        .ok();
    let mut mixer = Mixer::default();
    let mut mixed = Vec::new();
    let mut window = video
        .window("Tenchu", 960, 720)
        .resizable()
        .high_pixel_density()
        .build()?;

    // SAFETY: `window` is declared before the GPU and is dropped after it.
    let Gpu {
        surface,
        adapter,
        device,
        queue,
        mut config,
    } = unsafe {
        Gpu::new(&window, backends, |info| {
            log(&format!(
                "GPU adapter: {} ({}, driver {} {})",
                info.name,
                info.backend.to_str(),
                info.driver,
                info.driver_info,
            ));
        })?
    };
    apply(&settings.video, &mut window, &surface, &device, &mut config)?;

    let mut renderer = Renderer::new(&device, &queue, config.format, adapter.get_info().backend);
    let mut ui = Ui::new(&device, config.format, &video);
    data::migrate(&pref)?;
    let mut data = DataDir::open(image, &settings, &pref);
    let mut menu = data.opened.is_none();
    if menu {
        ui.show_data();
    }
    let mut game: Option<Loaded> = None;
    let mut loading: Option<Stage> = None;
    // The opened data's: PAL until it opens, when nothing runs yet.
    let mut edition_video = edition::Video::Pal;
    let mut clock = FixedStep::new(edition_video.hz());
    let mut last_frame = Instant::now();
    let launched = last_frame;
    // The game's `rand` seed: each stage adds the fields so far, as the original's graphics setup
    // does.
    let mut rand_seed = 0u32;
    let mut fps_since = last_frame;
    let mut fps_frames = 0u32;
    let mut events = sdl.event_pump()?;
    let mut controls = Controls::new(sdl.gamepad()?, sdl.mouse(), &settings);
    let mut ended = None;
    // The opened data's edition's, read as it opens.
    let (mut save_path, mut save, mut launch) = (PathBuf::new(), Save::default(), Launch::New);
    let mut overlays = VecDeque::new();
    // The stage's first tick is still to come: `save`'s items, codes and layout go to it then.
    let mut starting = false;
    // Esc held as △ on a screen where △ goes back.
    let mut esc_back = false;
    loop {
        for event in events.poll_iter() {
            match event {
                Event::Quit { .. } => return Ok(()),
                Event::KeyDown {
                    scancode: Some(Scancode::Escape),
                    repeat: false,
                    ..
                } if (!ui.capturing()) && data.opened.is_some() => {
                    if (!menu) && overlays.front().is_some_and(Overlay::backs) {
                        esc_back = true;
                    } else {
                        menu = !menu;
                    }
                }
                Event::KeyUp {
                    scancode: Some(Scancode::Escape),
                    ..
                } if esc_back => esc_back = false,
                Event::Window {
                    win_event: WindowEvent::FocusLost,
                    ..
                } if !menu => {
                    esc_back = false;
                    menu = true;
                }
                Event::Window {
                    win_event: WindowEvent::PixelSizeChanged(w, h),
                    ..
                } => {
                    config.width = w as u32;
                    config.height = h as u32;
                    surface.configure(&device, &config);
                }
                _ => {
                    // Also in the menu: a gamepad plugged in then is the one to bind.
                    controls.event(&event);
                    if menu {
                        ui.event(&event, &window);
                    }
                }
            }
        }

        let before = settings.clone();
        let fresh = data.poll(&mut settings);
        if fresh {
            edition_video = data.opened().edition().video();
            clock = FixedStep::new(edition_video.hz());
            save_path = data.save_path();
            // As the original's boot: a file that does not read shows its message after the movies,
            // and the game is a new one; the file's flags are cleared (Japan's boot too).
            (save, launch) = match Save::read(&save_path) {
                Ok(Some(save)) => {
                    let flags = save::Flags::empty();
                    (Save { flags, ..save }, Launch::Read)
                }
                Ok(None) => (Save::new(data.opened().edition()), Launch::New),
                Err(e) => {
                    log(&e.to_string());
                    (Save::new(data.opened().edition()), Launch::Broken)
                }
            };
        }
        // Launched with the data ready: SLES first; a new data directory later — MENU.
        let boot = fresh && game.is_none() && loading.is_none() && overlays.is_empty();
        let to = match fresh {
            true => Some(To::Title),
            false => ended.take(),
        };
        if to.is_some() {
            free_all(&mut loading, &mut overlays, &mut game, &mut renderer);
            // The sound bank closed and the sound reset, as the next module or stage does.
            mixer = Mixer::default();
            if let Some(stream) = &audio {
                stream.clear()?;
            }
        }
        if let Some(to @ (To::Title | To::Ending(_))) = to {
            // MAIN is loaded again after MENU.
            save.costume = save::Costume::Off;
            let start = match to {
                To::Ending(seed) => Start::Ending(seed),
                _ if boot => Start::Launch(launch),
                _ => Start::Title,
            };
            overlays.push_back(Overlay::Intro(Intro::new(
                data.opened(),
                &save_path,
                &save,
                start,
                &mut renderer,
                &device,
                &queue,
            )?));
        } else if let Some(To::Stage) = to {
            let fields =
                launched.elapsed().as_millis() * u128::from(edition_video.fields_hz()) / 1000;
            rand_seed = rand_seed.wrapping_add(fields as u32);
            loading = Some(load_stage(
                data.opened(),
                &mut save,
                rand_seed,
                &mut overlays,
                &mut renderer,
                &device,
                &queue,
            )?);
            starting = true;
        }
        if let Some((thread, signs, _)) = loading.take_if(|(thread, ..)| thread.is_finished()) {
            signs.free(&mut renderer);
            game = Some(Loaded::new(joined(thread)?, &mut renderer, &device, &queue));
        }
        controls.capture(&window, (!menu) && game.is_some());

        let now = Instant::now();
        let frame_time = now - last_frame;
        last_frame = now;
        if (!menu)
            && (game.is_some()
                || matches!(
                    overlays.front(),
                    Some(Overlay::Intro(_) | Overlay::Briefing(..))
                ))
        {
            let aspect = config.width as f32 / config.height as f32;
            for _ in 0..clock.advance(frame_time) {
                // Before the tick: a screen that has just come plays at the settings' volume.
                for sound in sounds(&mut game, &mut overlays) {
                    sound.set_volume(settings.sound.volume());
                }
                let turn = game
                    .as_ref()
                    .map_or(0.0, |loaded| loaded.game.humans[0].turn);
                let mut input = controls.take(
                    &events.keyboard_state(),
                    events.mouse_state(),
                    turn,
                    !data.opened().edition().japan(),
                );
                if esc_back {
                    input.held |= Buttons::ITEM.bits();
                }
                let to = |pick| match pick {
                    Next::Menu => To::Title,
                    Next::Next | Next::Retry => To::Stage,
                };
                match overlays.front_mut() {
                    Some(Overlay::Intro(shown)) => {
                        if shown
                            .tick(data.opened(), &mut save, input.held, &mut renderer)?
                            .is_some()
                        {
                            ended = Some(To::Stage);
                            break;
                        }
                        continue;
                    }
                    Some(Overlay::Briefing(shown, _)) => match shown.frame(input.held) {
                        None => continue,
                        Some(Next::Menu) => {
                            save.quit_to_menu(data.opened().edition());
                            ended = Some(To::Title);
                            break;
                        }
                        Some(_) => {
                            // The next file load stops the XA.
                            mixer.command(sound::Command::XaStop)?;
                            if let Some(shown) = overlays.pop_front() {
                                shown.free(&mut renderer);
                            }
                            continue;
                        }
                    },
                    Some(Overlay::Items(shown, _)) => {
                        // Backspace held as the item's back: Japan's ×, the others' △.
                        if events
                            .keyboard_state()
                            .is_scancode_pressed(Scancode::Backspace)
                        {
                            input.held |= match data.opened().edition().japan() {
                                true => engine::pad::PAD_CROSS,
                                false => Buttons::ITEM.bits(),
                            };
                        }
                        let Some(pick) = shown.frame(input.held) else {
                            continue;
                        };
                        save = pick.save;
                        if let Some(shown) = overlays.pop_front() {
                            shown.free(&mut renderer);
                        }
                        if pick.menu {
                            ended = Some(To::Title);
                            break;
                        }
                        continue;
                    }
                    Some(Overlay::Saving(shown, _, pick)) => {
                        if shown.frame(input.held).is_none() {
                            continue;
                        }
                        save.after_pick(data.opened().edition(), *pick);
                        ended = Some(to(*pick));
                        break;
                    }
                    Some(Overlay::Results(..)) | None => {}
                }
                let Some(Loaded {
                    game,
                    humans,
                    leaving,
                    ..
                }) = &mut game
                else {
                    break;
                };
                if std::mem::take(&mut starting) {
                    game.dress(data.opened(), &mut save)?;
                    upload_humans(&mut renderer, &device, &queue, game, humans);
                    // The stage's load writes the layout it picked.
                    save.layout = Some(game.stage.layout);
                }
                let stage = game.shared.stage;
                if let Some(Overlay::Results(shown, _, outcome)) = overlays.front_mut() {
                    let Some(pick) = shown.frame(input.held) else {
                        continue;
                    };
                    if *outcome == Outcome::GameOver {
                        save.after_game_over(data.opened().edition(), pick);
                    } else {
                        save.after_results(
                            data.opened().edition(),
                            &game.humans[0].items,
                            &mut game.shared.rand,
                        );
                        if save.auto_save {
                            let shown: Box<dyn Screen<Pick = ()>> = if data
                                .opened()
                                .edition()
                                .japan()
                            {
                                Box::new(ClearSave::new(data.opened(), &save_path, &save)?)
                            } else {
                                let mut card =
                                    Card::new(data.opened(), &save_path, &save, card::Mode::Save)?;
                                // The stage's clear save plays its sounds from the stage's bank.
                                card.sound().bank = std::mem::take(&mut game.shared.sound.bank);
                                Box::new(card)
                            };
                            let images = pictures(&mut renderer, &device, &queue, shown.images());
                            if let Some(results) = overlays.pop_front() {
                                results.free(&mut renderer);
                            }
                            overlays.push_front(Overlay::Saving(shown, images, pick));
                            continue;
                        }
                        save.after_pick(data.opened().edition(), pick);
                    }
                    ended = Some(to(pick));
                    break;
                }
                let outcome = match leaving {
                    Some(leaving) => match leave(leaving) {
                        Some(outcome) => outcome,
                        None => continue,
                    },
                    None => {
                        let Some(outcome) = game.tick(&input, &mut save.cheat_history, aspect)
                        else {
                            if settings.vibration {
                                controls.rumble(game.shared.vibration.motors, edition_video.hz());
                            }
                            continue;
                        };
                        if outcome != Outcome::Quit {
                            controls.rumble((false, 0), edition_video.hz());
                        }
                        *leaving = Some((0, outcome));
                        continue;
                    }
                };
                match outcome {
                    Outcome::Results if stage.is_last(data.opened().edition()) => {
                        let shared = &mut game.shared;
                        save.after_last_stage(
                            data.opened().edition(),
                            &shared.tally,
                            shared.frame,
                            &game.humans[0].items,
                            &mut shared.rand,
                        );
                        ended = Some(To::Ending(shared.rand.seed));
                    }
                    Outcome::Results | Outcome::GameOver => {
                        let shown: Box<dyn Screen<Pick = Next>> = match outcome {
                            Outcome::Results => {
                                let new = save.record(
                                    data.opened().edition(),
                                    &game.shared.tally,
                                    game.shared.frame,
                                );
                                results::screen(data.opened(), &save, new, &game.images)?
                            }
                            _ => game_over::screen(data.opened(), &save)?,
                        };
                        let images = pictures(&mut renderer, &device, &queue, shown.images());
                        overlays.push_back(Overlay::Results(shown, images, outcome));
                    }
                    Outcome::Quit => {
                        save.quit_to_menu(data.opened().edition());
                        ended = Some(To::Title);
                    }
                }
                break;
            }
        }

        // Also with the menu open, where no tick goes.
        for sound in sounds(&mut game, &mut overlays) {
            sound.set_volume(settings.sound.volume());
            for command in sound.commands.drain(..) {
                mixer.command(command)?;
            }
        }
        mixer.mono = !settings.sound.stereo;
        if let Some(stream) = &audio {
            // The port's menu stops the ticks: the sound waits with them.
            if menu {
                stream.pause()?;
            } else {
                stream.resume()?;
                let queued = stream.queued_bytes()? as usize / (CHANNELS * size_of::<f32>());
                mixed.resize(SOUND_AHEAD.saturating_sub(queued) * CHANNELS, 0.0);
                mixer.mix(&mut mixed)?;
                stream.put_data_f32(&mixed)?;
            }
        }

        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                continue;
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&device, &config);
                continue;
            }
            other => return Err(format!("cannot get a frame to draw: {other:?}").into()),
        };
        if let Some(Overlay::Intro(intro)) = overlays.front_mut() {
            intro.upload(&mut renderer, &device, &queue);
        }
        let canvas = canvas(edition_video);
        let drawn = match (&game, &loading) {
            _ if let Some(shown) = overlays.front() => shown.frame(clock.alpha(), canvas),
            (Some(loaded), _) => scene(
                // The pause, the hold of 60 fields after a scene and the stage's end hold the
                // tick's frame.
                match (&loaded.game.pause, loaded.game.scenes.hold, loaded.leaving) {
                    (None, 0, None) => clock.alpha(),
                    _ => 1.0,
                },
                loaded,
                config.width as f32 / config.height as f32,
                canvas,
            ),
            (None, Some((_, signs, since))) => Frame {
                quads: signs.quads(now - *since, edition_video),
                ..Frame::default()
            },
            (None, None) => Frame::default(),
        };
        let choice = {
            let view = frame
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let mut encoder =
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            renderer.draw(
                &device,
                &mut encoder,
                &view,
                (config.width, config.height),
                &drawn,
                canvas,
            );
            let choice = match menu {
                true => {
                    let (choice, output) =
                        ui.run(&window, &mut settings, &mut data, game.is_some());
                    ui.paint(&window, &device, &queue, &mut encoder, &view, output);
                    choice
                }
                false => None,
            };
            queue.submit([encoder.finish()]);
            choice
        };
        queue.present(frame);
        if settings.video != before.video {
            apply(&settings.video, &mut window, &surface, &device, &mut config)?;
        }
        if settings.sound.driver != before.sound.driver {
            // The subsystem closes with the last stream: the next one opens on the new driver.
            drop(audio.take());
            audio = open_audio(&sdl, settings.sound.driver.as_deref())
                .inspect_err(|e| log(&format!("no sound: {e}")))
                .ok();
        }
        if settings != before {
            settings.save(&settings_path)?;
            controls.set(&settings);
        }
        match choice {
            Some(Choice::Quit) => return Ok(()),
            Some(Choice::Resume) => menu = false,
            Some(Choice::Restart) => {
                Command::new(std::env::current_exe()?).spawn()?;
                return Ok(());
            }
            None => {}
        }

        fps_frames += 1;
        if now - fps_since >= Duration::from_secs(1) {
            let fps = fps_frames as f32 / (now - fps_since).as_secs_f32();
            window.set_title(&format!("Tenchu - {fps:.0} fps"))?;
            fps_since = now;
            fps_frames = 0;
        }
    }
}

/// The GPU presenting to a window.
struct Gpu {
    surface: wgpu::Surface<'static>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
}

impl Gpu {
    /// `backends` presenting to `window`, the instance's flags from `wgpu`'s environment variables.
    ///
    /// # Safety
    ///
    /// `window` outlives the returned GPU.
    unsafe fn new(
        window: &Window,
        backends: Backends,
        on_adapter: impl FnOnce(&wgpu::AdapterInfo),
    ) -> Result<Self, Box<dyn Error>> {
        let display = Box::new(Display(window.display_handle()?.as_raw()));
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_with_display_handle_from_env(display)
        });
        // SAFETY: the caller's.
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::from_display_and_window(
                window, window,
            )?)?
        };
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))?;
        on_adapter(&adapter.get_info());
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;

        let (width, height) = window.size_in_pixels();
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or("the GPU cannot present to this window")?;
        let caps = surface.get_capabilities(&adapter);
        config.format = *caps
            .formats
            .iter()
            .find(|format| !format.is_srgb())
            .ok_or("the GPU has no non-sRGB format for this window")?;
        Ok(Self {
            surface,
            adapter,
            device,
            queue,
            config,
        })
    }
}

/// The window's display connection, which the GL backend needs and `wgpu` takes owned.
#[derive(Debug)]
struct Display(RawDisplayHandle);

// SAFETY: the connection is the process's and `wgpu` only reads the handle.
unsafe impl Send for Display {}
// SAFETY: as `Send`.
unsafe impl Sync for Display {}

impl HasDisplayHandle for Display {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: `Gpu::new`'s caller keeps the window, and with it the connection, open.
        Ok(unsafe { DisplayHandle::borrow_raw(self.0) })
    }
}

/// The backend `name` remembers, if this system probes it.
fn remembered(name: Option<&str>) -> Option<Backend> {
    let named = Backends::from_comma_list(name?);
    BACKENDS
        .iter()
        .copied()
        .find(|&backend| named.contains(backend.into()))
}

/// `DRIVERS` this build of SDL has.
fn drivers() -> impl Iterator<Item = &'static str> {
    DRIVERS
        .iter()
        .copied()
        .filter(|&driver| sdl3::audio::drivers().any(|built| built == driver))
}

/// The driver `name` remembers, if this build probes it.
fn remembered_driver(name: Option<&str>) -> Option<&'static str> {
    let name = name?;
    drivers().find(|driver| driver.eq_ignore_ascii_case(name))
}

/// The first of `names` whose probe of `kind` passes; none: why each failed.
fn first_probed(
    kind: &str,
    names: impl IntoIterator<Item = &'static str>,
) -> Result<&'static str, String> {
    let mut failed = format!("no {kind} backend works:");
    for name in names {
        match probe(&[kind, name]) {
            Ok(()) => return Ok(name),
            Err(why) => failed += &format!("\n{name}: {why}"),
        }
    }
    Err(failed)
}

/// This program run as the probe `args` (after `PROBE`), logged: passed if it exits with success
/// in `PROBE_TIME`; else its stderr, or its exit status if it wrote nothing.
fn probe(args: &[&str]) -> Result<(), String> {
    let probed = run_probe(args);
    let outcome = probed.as_ref().err().map_or("passed", String::as_str);
    log(&format!("probe {}: {outcome}", args.join(" ")));
    probed
}

fn run_probe(args: &[&str]) -> Result<(), String> {
    let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .arg(PROBE)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let since = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if since.elapsed() >= PROBE_TIME {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("no answer in {} s", PROBE_TIME.as_secs()));
        }
        thread::sleep(Duration::from_millis(50));
    };
    if status.success() {
        return Ok(());
    }
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }
    match stderr.trim() {
        "" => Err(status.to_string()),
        why => Err(why.to_owned()),
    }
}

/// The probe of `backends`: what the game does with the GPU before its first frame, on a hidden
/// window.
fn probe_gpu(backends: Backends) -> Result<(), Box<dyn Error>> {
    let sdl = sdl3::init()?;
    let video = sdl.video()?;
    let window = video.window("Tenchu", 64, 64).hidden().build()?;
    // SAFETY: `window` is declared before the GPU and is dropped after it.
    let gpu = unsafe { Gpu::new(&window, backends, |_| ())? };
    gpu.surface.configure(&gpu.device, &gpu.config);
    let backend = gpu.adapter.get_info().backend;
    let _renderer = Renderer::new(&gpu.device, &gpu.queue, gpu.config.format, backend);
    let _ui = Ui::new(&gpu.device, gpu.config.format, &video);
    gpu.queue.submit([]);
    Ok(())
}

/// `line` to stderr and the log.
fn log(line: &str) {
    eprintln!("{line}");
    write_log(line);
}

/// `line` to the log, once it is open.
fn write_log(line: &str) {
    if let Some(mut file) = LOG.get() {
        // One write: lines from other threads do not interleave.
        let _ = file.write_all(format!("{line}\n").as_bytes());
    }
}

/// The probe of the audio driver `driver`: the game's stream on it.
fn probe_audio(driver: &str) -> Result<(), Box<dyn Error>> {
    let sdl = sdl3::init()?;
    open_audio(&sdl, Some(driver))?;
    Ok(())
}

/// The sound of the game and the screens over it.
fn sounds<'a>(
    game: &'a mut Option<Loaded>,
    overlays: &'a mut VecDeque<Overlay>,
) -> impl Iterator<Item = &'a mut sound::Sound> {
    (game
        .as_mut()
        .map(|loaded| &mut loaded.game.shared.sound)
        .into_iter())
    .chain(overlays.iter_mut().filter_map(Overlay::sound))
}

/// A stereo `f32` stream of the default device of `driver` (none: SDL's choice) at the mixer's
/// rate, playing.
fn open_audio(sdl: &sdl3::Sdl, driver: Option<&str>) -> Result<AudioStreamOwner, sdl3::Error> {
    if let Some(driver) = driver {
        sdl3::hint::set(AUDIO_DRIVER, driver);
    }
    let spec = AudioSpec::new(
        Some(sound::RATE as i32),
        Some(CHANNELS as i32),
        Some(AudioFormat::f32_sys()),
    );
    let stream = (sdl.audio()?)
        .default_playback_device()
        .open_device_stream(Some(&spec))?;
    stream.resume()?;
    log(&format!(
        "audio driver: {}",
        sdl.audio()?.current_audio_driver()
    ));
    Ok(stream)
}

/// Frees what the GPU holds for the game, the screens over it and the loading signs.
fn free_all(
    loading: &mut Option<Stage>,
    overlays: &mut VecDeque<Overlay>,
    game: &mut Option<Loaded>,
    renderer: &mut Renderer,
) {
    if let Some((_, signs, _)) = loading.take() {
        signs.free(renderer);
    }
    for shown in overlays.drain(..) {
        shown.free(renderer);
    }
    // Frees the old game before the next.
    if let Some(loaded) = game.take() {
        loaded.free(renderer);
    }
    debug_assert_eq!(
        renderer.live(),
        1,
        "only the white texture outlives its owner"
    );
}

/// `save`'s stage loading in its thread, its briefing and items queued in `overlays`.
fn load_stage(
    data: &Data,
    save: &mut Save,
    seed: u32,
    overlays: &mut VecDeque<Overlay>,
    renderer: &mut Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> Result<Stage, Box<dyn Error>> {
    let signs = Signs::new(&Loading::new(data)?, renderer, device, queue);
    let path = data.clone();
    // The item select starts before its briefing.
    let items = item_select::new(data, save)?.map(|shown| {
        let images = pictures(renderer, device, queue, shown.images());
        Overlay::Items(shown, images)
    });
    let loads = save.clone();
    if !save.flags.contains(save::Flags::NO_BRIEFING) {
        overlays.extend(Briefing::new(data, save)?.map(|b| {
            let images = pictures(renderer, device, queue, b.images());
            Overlay::Briefing(b, images)
        }));
    }
    overlays.extend(items);
    Ok((
        thread::spawn(move || Game::new(&path, &loads, seed)),
        signs,
        Instant::now(),
    ))
}

/// `thread`'s result; its panic goes on in the caller.
fn joined<T>(thread: JoinHandle<T>) -> T {
    thread.join().unwrap_or_else(|panic| resume_unwind(panic))
}

fn apply(
    video: &Video,
    window: &mut sdl3::video::Window,
    surface: &wgpu::Surface,
    device: &wgpu::Device,
    config: &mut wgpu::SurfaceConfiguration,
) -> Result<(), Box<dyn Error>> {
    window.set_fullscreen(video.fullscreen)?;
    config.present_mode = match video.vsync {
        true => wgpu::PresentMode::AutoVsync,
        false => wgpu::PresentMode::AutoNoVsync,
    };
    surface.configure(device, config);
    Ok(())
}

/// A tick of the fade at the stage's end, two fields: the outcome once the screen is black.
fn leave((fields, outcome): &mut (u8, Outcome)) -> Option<Outcome> {
    *fields += 2;
    (*fields >= item_select::FILL_FIELDS).then_some(*outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stage_s_end_fades_its_last_frame_for_16_ticks() {
        let mut leaving = (0, Outcome::GameOver);
        for tick in 1..16 {
            assert_eq!(leave(&mut leaving), None, "tick {tick}");
        }
        assert!(
            item_select::fill_share(leaving.0) < 1.0,
            "the last frame drawn is not black yet",
        );
        assert_eq!(leave(&mut leaving), Some(Outcome::GameOver));
    }

    #[test]
    fn a_remembered_backend_of_this_system_is_kept_and_any_other_probes_again() {
        for &backend in BACKENDS {
            assert_eq!(remembered(Some(backend.to_str())), Some(backend));
        }
        assert_eq!(remembered(None), None);
        assert_eq!(remembered(Some("")), None);
        assert_eq!(remembered(Some("glide")), None);
        assert_eq!(remembered(Some("webgpu")), None, "not probed natively");
    }

    #[test]
    fn a_remembered_driver_of_this_build_is_kept_and_any_other_probes_again() {
        for driver in drivers() {
            assert_eq!(remembered_driver(Some(driver)), Some(driver));
        }
        assert_eq!(remembered_driver(None), None);
        assert_eq!(remembered_driver(Some("")), None);
        assert_eq!(
            remembered_driver(Some("dummy")),
            None,
            "built, but not probed"
        );
    }
}
