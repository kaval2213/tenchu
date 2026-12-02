# tenchu

A reimplementation of the engine of *Tenchu: Stealth Assassins* (PlayStation, 1998) in Rust, with SDL3 and wgpu.
The game logic runs at the original's tick rate and is drawn with interpolation at the monitor's refresh rate, in
floating point, without the console's vertex jitter and affine texture warping.

The repository holds no game assets. You need your own disc of one of the supported editions:

- Europe (SLES-01374)
- USA and USA Rev 1 (SLUS-00706)
- Japan and Japan Rev 1 (SLPS-01272)

Several editions can be imported side by side and picked in the menu.

## Download

Builds for Linux (x86_64), Windows (x86_64) and macOS (Apple silicon) are on the Releases page. Unpack the archive and
run `tenchu` (on macOS, `Tenchu.app`).

- Linux needs a Vulkan driver: `sudo apt install mesa-vulkan-drivers` on Debian/Ubuntu. For a menu entry with the
  icon, put `tenchu` in `~/.local/bin`, `tenchu.desktop` in `~/.local/share/applications` and `tenchu.png` in
  `~/.local/share/icons/hicolor/256x256/apps`.
- macOS: the build is not signed, so on the first run open it with Open from the context menu.

## Build on Linux

Debian/Ubuntu, with Rust installed through [rustup](https://rustup.rs):

```
sudo apt install libsdl3-dev mesa-vulkan-drivers
cargo run --release
```

## Build for Windows

Cross-compiled from Linux; SDL3 is built from source:

```
sudo apt install rustup gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 cmake
rustup target add x86_64-pc-windows-gnu
cargo build --release -p tenchu --target x86_64-pc-windows-gnu --features sdl3/build-from-source-static --target-dir target/win
```

`target/win/x86_64-pc-windows-gnu/release/tenchu.exe` needs nothing else on Windows 10 or later.

## Import a disc

The first run opens the menu's Data section. Import the disc from a CD drive (Linux) or from an image (`.cue`, `.ccd`,
`.bin`, `.img`, `.chd`), or use a folder that already holds the disc's files. Each imported edition is listed there to
pick. An image or a drive given as an argument is imported and played:

```
cargo run --release -- path/to/disc.cue
cargo run --release -- /dev/sr0
```

## Files

Everything lives in the user's data directory: `~/.local/share/tenchu/` on Linux, `%APPDATA%\tenchu\` on Windows,
`~/Library/Application Support/tenchu/` on macOS.

- `data/<edition>/` — the imported disc (`eu`, `us`, `jp`, `jp1`).
- `saves/<edition>.toml` — the save.
- `mods/<edition>/` — files that replace the game volume's, by their path in it, e.g. `mods/eu/IMAGE/font.tim`.
- `settings.toml` — controls, display, sound and the chosen edition; written with the defaults on the first run and by
  the menu.

`TENCHU_DATA=<dir>` plays the disc files in `<dir>` instead.

## Controls

Esc pauses the game and opens the menu: Controls (bindings and sensitivity), Display (fullscreen, vsync), Sound
(stereo, music and effects volume) and Data. On the game's screens where △ goes back (character and stage select,
options, results, a memory card question), Esc is △.

| Action | Keyboard | Mouse | Gamepad |
|---|---|---|---|
| Move | W, S, ↑, ↓ | | D-pad |
| Turn | ←, → | move (click to capture) | right stick |
| Sidestep | A, D | | |
| Jump (×) | Space | | South |
| Strike (□) | F | left button | West |
| Use an item (△) | G | right button | North |
| Crouch (○) | Ctrl | | East |
| R1 | Left Shift | | right shoulder |
| Look (L1) | R | | left shoulder |
| Pick an item | Q, E | wheel | triggers |
| Start | Return | | Start |
| Select (map) | Tab | | Back |

In the item select, Backspace gives an item back.

## Tests

```
cargo test --release
```

Tests that read the game's files pass untested unless `TENCHU_DATA` names the disc files of an edition, and the tests
of disc images also need `TENCHU_IMAGE` naming that disc's image:

```
TENCHU_DATA=~/.local/share/tenchu/data/eu TENCHU_IMAGE=path/to/disc.cue cargo test --release
```

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

The Japanese font in `engine/src/kanji.bin` and the icon in `tenchu/res` are made from Shinonome 16, which is in the
public domain.
