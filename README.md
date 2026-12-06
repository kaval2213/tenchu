# tenchu

A reimplementation of the engine of *Tenchu: Stealth Assassins* (PlayStation, 1998) in Rust, with SDL3 and wgpu.
It plays the original's missions, cutscenes and menus with the same timings, and fixes the original's bugs.

The repository holds no game assets. You need your own disc of one of the supported editions:

- Europe (SLES-01374)
- USA and USA Rev 1 (SLUS-00706)
- Japan and Japan Rev 1 (SLPS-01272)

Several editions can be imported side by side and picked in the menu.

## Differences from the original

Graphics:

- The game logic runs at the edition's tick rate (25 per second in Europe, 30 elsewhere) and is drawn with
  interpolation at the monitor's refresh rate.
- 3D in floating point at the window's resolution: no vertex jitter, perspective-correct textures, filtered with
  mipmaps, 16× anisotropy and 4× MSAA.
- A depth buffer instead of the ordering table: no polygons drawn in the wrong order, no near polygons thrown away, no
  limit of 100 map objects. Polygons that cross the near plane are clipped instead of dropped whole.
- Fog per pixel instead of per polygon.
- Any window shape: wider than 4:3 shows more at the sides, narrower more above and below. 2D screens stay 4:3 with
  black bars.
- Smooth motion where the original stepped: animation curves, flowing water, fades.

Sound:

- A floating-point mixer with smooth panning; starts in stereo.
- Music and speech loop without a gap; the volume sliders change playing music and speech at once.

Everything else:

- Keyboard and mouse besides the gamepad, with rebinding.
- Loading is near-instant: there is no CD to wait for.
- The memory card is a file: no inserting or formatting, saving is instant.
- A folder of mods that replace the game's files.
- The options screen leaves stereo, volume, button layout and vibration to the window's menu.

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

## Bugs of the original fixed

Graphics:

- Nearby map objects had no fog, so a step of brightness ran along the edge of each map cell and jumped as the camera
  moved.
- Semi-transparent polygons (water, glass) turned opaque with distance.
- Large map objects such as floors vanished at the bottom and sides of the screen.
- Half of Echigoya's face showed the whole texture page backwards in a stripe; seams on Tengu and Hikone did the same
  in thin slivers.
- The top-left tile of the character select background was copied from the row below.
- A medicine lying on the ground shrank for good once the player had drunk one.
- Some arrows stuck in a body at an angle unrelated to it, as they flew.
- Weather particles that left the box around the camera came back in the middle, in front of the camera, instead of at
  the opposite edge.
- The ki indicator could show a negative distance as garbled digits.

Animation and camera:

- Slow moves in long animations (stances, idling) followed the wrong curve and jerked at the end of a segment.
- The camera jerked into fast motion when it reversed (climbing a ledge, turning at a corner) instead of starting
  smoothly.
- The cutscene camera spiralled in towards its target instead of circling it.

Gameplay:

- On a 10-unit strip at the far edge of some floor areas the floor was looked up in the wrong place: a character could
  fall through or an item fail to land.
- A character landed on from above staggered forward or back by the height of the floor, not by the side the other
  came from.
- The recoil of clashing blades depended on the number of characters and items on the map, not on the strength of the
  blow.
- A severed head or arm flying off a roof edge or over a pit vanished in mid-air.
- A reinforcement could hop at the moment it appeared.
- The grappling hook could end the pull a tick early or late at the edge of a roof or wall.
- A shot, arrow, shuriken or mine aimed at a character who was striking at that moment sometimes did no harm.

Enemies and allies:

- An enemy could step back into water or off a drop when the points in front of and behind it were in the same floor
  area.
- A guard eating bait could turn his head towards the level's origin point.
- The dog with nothing to fight stood still and put away its weapon again every 0.6 seconds instead of following its
  owner.

Sound:

- After a long time in the menus, ambient sounds of a mission started only minutes later.
- Footsteps behind and to the side drifted back to the centre four times per turn instead of panning by direction.

Menus:

- A mission replayed with Start and then left from the results screen made the next mission start without its
  briefing.
- A press in the last field of the title's fade-out opened the title menu again.
- A press in the last field of the character select's fade-out changed the choice: Rikimaru picked, Ayame played.
- With a language other than English picked at the first start, the menus spoke English until the first mission.

Japanese editions:

- A guard without a patrol route, pushed away from home, turned towards a garbage point instead of home.
- The body's hit box lagged behind in a dash, stayed a tick at the old place after teleporting, and kept the old shape
  for a tick after putting on a disguise.
- The kill from behind or in front was picked by where the victim was looking, which for a victim looking at nothing
  was garbage memory.
- A body killed at a floor edge, and a character pressed to a wall that vanished, could jerk to a random point or
  angle.
- Rev 1 removed an ally's dog that an enemy was fighting; a deflected arrow was drawn a frame after it was gone; the
  first frame of rain started from garbage memory; some memory was freed twice.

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
