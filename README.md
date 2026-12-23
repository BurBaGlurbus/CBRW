# CBRW — Crab Game Rust Rewrite

A 1:1 Rust rewrite of **Crab Game** built on **Bevy 0.20** and **Avian 0.8**, porting the measured physics controller, Main Menu (`level0`), full 5-tab Settings system, winter Dorm, movement audio/particles, all 67 playable maps, and online play over Steam in the original's own network protocol from a legally owned local Steam install.

Every movement constant, camera shake preset, UI transform, and settings default was reverse engineered from `GameAssembly.dll` and Unity scene assets; see [NOTES.md](NOTES.md) for the complete RVA-to-Rust evidence table and [CONTRIBUTING.md](CONTRIBUTING.md) for development workflow.

## Quick start

1. Install the stable [Rust toolchain](https://rustup.rs) and [uv](https://docs.astral.sh/uv/).
2. Install **Crab Game** via Steam (default path `C:\Program Files (x86)\Steam\steamapps\common\Crab Game`), or set `CRAB_GAME_DIR` to the folder containing `Crab Game.exe`.
3. Build and launch **`target/release/CBRW.exe`**:

```powershell
build.bat run
# or
cargo run --release
```

On first launch, `CBRW.exe` invokes the Python importers under `importers/` via `uv` (UnityPy 1.25.4 + NumPy) to convert assets from your local Steam install into the git-ignored `target/` cache. Proprietary game files are never committed to the repository.

Online play needs the running Steam client, and is part of the default build. `cargo build --release --no-default-features` builds a program that does not know Steam; only practice and the made-up lobby of `--demo-lobby` work there.

## Project structure

```text
CBRW/
├── Cargo.toml                   # Builds target/release/CBRW.exe + fps_controller library
├── build.rs                     # Loads steam_api64.dll late and copies it next to CBRW.exe
├── build.bat                    # Windows helper: build.bat [run | test]
├── README.md                    # Project overview, controls, CLI, and architecture
├── NOTES.md                     # Reverse-engineered RVAs, constants, and approximations
├── CONTRIBUTING.md              # Contributor workflow and testing standards
├── importers/                   # Local UnityPy importers (Steam Crab Game -> target/)
│   ├── import_menu.py           # Main Menu scene, skinned character, fonts, and music
│   ├── menu_snow.py             #   the snow of the Main Menu and the room where it lies
│   ├── import_dorm.py           # Winter Dorm geometry, PBR maps, colliders, and HUD
│   ├── import_map.py            # Universal importer for all 67 playable maps and the win screen
│   ├── map_rules.py             #   what rules need of a map: zones, moving parts, shared objects
│   ├── map_signs.py             #   clocks and score boards on the walls
│   ├── map_sky.py, map_grass.py, map_air.py       #   sky, grass, and what floats in the air
│   ├── map_sounds.py            #   ambience, radios and other sounds that a map has of its own
│   ├── map_screens.py, map_loose.py               #   films on screens, and the swinging doors of the saloons
│   ├── import_online.py         # Pictures, fonts, texts, and sounds of online play
│   ├── import_models.py         # Players, crab, items, particle effects, and animations
│   ├── import_fx.py             # Movement SFX clips and smoke particle mesh
│   ├── import_picture.py        # Dirt on the lens, noise, and the tables for smooth edges
│   ├── check_sky.py             # Compares pictures of our sky with the game's files
│   └── unity_*.py               # Shared readers: scenes, animations, fonts, particle systems, films
├── tests/
│   ├── sim.rs                   # Deterministic headless physics regression suite
│   ├── net.rs                   # Bytes of the packets
│   ├── net_session.rs           # One player's way through a lobby
│   ├── net_host.rs              # Whole games of every mode, host and seven players in one process
│   ├── online.rs                # The running game in a lobby in memory
│   ├── online_modes.rs          # The map parts and rules of every mode in the running game
│   └── online_doors.rs          # The swinging doors of the saloons
└── source/
    ├── main.rs                  # CBRW.exe entrypoint, AppMode state machine, CLI routing
    ├── lib.rs                   # Reusable fps_controller library root
    ├── player/                  # First-person physics, noclip, camera shake, capsule mesh
    │   ├── controller.rs        # Movement, sliding, ice, ladders, water, noclip, rebinds
    │   ├── shake.rs             # MilkShake Perlin camera shake solver and presets
    │   └── capsule_mesh.rs      # Unity capsule primitive geometry for exact collider shape
    ├── settings/                # All 5 Crab Game settings tabs + live engine sync
    │   ├── config.rs            # GameSettings, KeyBindings, SettingsPlugin, JSON persistence
    │   ├── delay.rs, textures.rs  # "Input Delay" and "Texture Resolution"
    │   └── ui.rs                # Gameplay, Controls, Graphics, Video, and Audio UI tabs
    ├── net/                     # Crab Game's network protocol, without Bevy's schedules (library)
    │   ├── wire.rs, packet.rs   # Byte layout and every packet
    │   ├── transport.rs         # What the protocol needs of a network; a lobby in memory
    │   ├── steam.rs, lobby.rs   # The real thing: Steam lobbies and messages, server list
    │   ├── outfit.rs            # What everybody wears, as lists that Steam has signed
    │   ├── wardrobe.rs, loot.rs # What this player owns; what others got out of crates
    │   ├── journal.rs           # Writes down every message, for tests with the original
    │   ├── session.rs           # Join, load, spawn, follow the host from map to map
    │   ├── client.rs, round.rs  # One player: what they may do, and what they know of the round
    │   ├── movement.rs          # When movement is sent, and how that of others is smoothed
    │   └── host/                # The lobby owner: rounds, spawns, items, rules of all modes
    ├── voice/                   # Voice chat, without Bevy's schedules (library)
    │   ├── wire.rs, session.rs  # Its messages, and who takes part
    │   ├── speech.rs            # Packing and unpacking of speech (Opus)
    │   ├── microphone.rs, ...   # Listens to the own voice and cleans it
    │   └── playback.rs          # Puts the voices of others back in order
    ├── online/                  # Connects net/ and voice/ to the running game, headless (library)
    │   ├── own.rs, others.rs    # The bodies of this player and of the others
    │   ├── view.rs, controls.rs # The camera in life and death, and the keys
    │   ├── combat.rs, things.rs # Punches, weapons, snowballs, and what can be picked up
    │   ├── level.rs, motion.rs  # Solid ground, moving parts, and the shared clock
    │   ├── hazards.rs           # Jump pads, hammers, lava, deadly zones
    │   ├── doors.rs             # The swinging doors of the saloons
    │   ├── voice.rs             # Who hears whom, and from where
    │   └── modes/               # Stones, tiles, platforms, blocks, stage, statue, boulders, crab
    ├── lobby/                   # Online play as the player sees it
    │   ├── browser.rs, hosting.rs, pause.rs, chat.rs, ...  # The windows
    │   ├── journey.rs, loading.rs, winner.rs               # From map to map to the win screen
    │   ├── waiting.rs           # The film that runs while something loads
    │   ├── hud/                 # Health, clock, items, panels of the modes, player list
    │   ├── inventory/           # The page to choose what to wear
    │   ├── portraits.rs, goods.rs, drops.rs                # Steam's pictures of players, and news about items
    │   ├── figures/             # Players and their clothes, items, name tags, crab, bodies
    │   ├── effects/             # Music, sounds, shots, damage numbers, steps of others
    │   ├── demo.rs, preview.rs  # The made-up lobby and the automatic tour
    │   └── monkey.rs, pace.rs   # A player who acts at random; what automatic runs log about frames
    ├── sound/                   # Shared PCM audio decoding, UI SFX, and menu music handles
    │   ├── loudspeaker.rs       # The sound device, also when it changes or goes away
    │   ├── placed.rs            # Sounds in the world: distance, direction, Doppler effect
    │   ├── filters.rs, reverb.rs  # High and low passes, and the echo of rooms
    │   └── listener.rs          # The ears of the player, dull under water
    ├── light/                   # Unity's light, shine and distance fog for all surfaces
    ├── shadow/                  # Unity's shadows of the sun
    ├── effect/                  # Visual effects
    │   ├── movement.rs          # Smoke bursts, wood/grass footsteps, slide loop, fall cues
    │   ├── particles/           # Unity's particle systems and trails
    │   └── picture/             # What is done to a whole picture: dark corners, bloom, smooth edges, focus, motion blur
    ├── ui/                      # Main Menu (level0) scene, character preview, and SDF text
    │   ├── menu.rs, hover.rs, ...
    │   ├── snow.rs, song.rs     # The snow of the Main Menu, and its music
    │   ├── fade.rs, shaders.rs  # The black curtain, which waits for the graphics card
    │   ├── caption.rs           # Texts of windows
    │   └── writing.rs           # Texts in the world
    ├── world/                   # Built-in playable worlds
    │   ├── dorm/                # Winter Dorm (scene, HUD, ready board)
    │   └── test_level.rs        # Diagnostic movement test level (ramps, ice, ladder, water)
    └── map/                     # Universal 67-map loader, picker UI, Pause Menu, and HUD
        ├── explorer.rs          # Map Explorer
        ├── import.rs, scene.rs  # Runs the importer; reads a map and puts it into the world
        ├── paint.rs, shield.rs  # Materials, meshes, panes, and walls of light
        ├── sky.rs, water.rs, grass.rs, air.rs  # Sky; water, lava and milk; grass; snow, dust and wind
        ├── screen.rs            # Films on screens
        └── sounds/              # Ambience, radios, the hum of walls of light, the music of a film
```

## Features & controls

### Main Menu (`level0`)
- Plays Crab Game's `MainTheme` soundtrack (`sa0#597`) alongside `Lobby` wind ambience (`sa0#591`), as loud as there, and lets the song fade when the next scene is there.
- **Start Game**: open a lobby of your own, or practice on a map of your choice.
- **Find Game**: the list of open lobbies.
- **Settings**: open the 5-tab Settings window (**Gameplay**, **Controls**, **Graphics**, **Video**, **Audio**), saved to `target/settings.json`:
  - **Gameplay**: Camera Shake, FOV (`50..120`), Sensitivity (`0..500`), Input Delay, Invert Horizontal/Vertical, Chat, Streamer Mode, Reset Save File.
  - **Controls**: Click-to-rebind keyboard and mouse inputs for 12 bindings plus Hold to crouch.
  - **Graphics**: Live Shadow Quality, Shadow Resolution, Shadow Distance, Shadow Cascades, Texture Resolution, Anti Aliasing (MSAA), Soft Particles, Bloom, Motion Blur, and Ambient Occlusion.
  - **Video**: Resolution + Apply, Fullscreen, Fullscreen Mode, VSync (off, always, half), and Max FPS (`30..500`).
  - **Audio**: Master volume, Music volume, Microphone usage and key, the microphone in use, and Deafen Voice Chat.
- **Inventory**: everything that belongs to you, with tabs, sorting, pictures, colours and tags as in the original. A click on a thing lets you put it on, take it off, or look at it from all sides; drag the figure to spin it. The list comes from Steam, which is only asked when you open this page or play online. Opening, selling and recycling are left out: this program never changes what belongs to you.

### Playing with others
Online play speaks the protocol of Crab Game 1.362 over Steam, so this program and the original can meet in one lobby. Steam must be running with an account that owns Crab Game. It is contacted when you open **Find Game** or **Inventory**, or open a lobby or a practice under **Start Game**, and from then on shows your friends that you play Crab Game.

The program reads what online play needs from your copy of the game, in the background. Pictures and sounds follow the first start, with the question about your microphone; until they are there, letters stand in for crosses, arrows and ticks, and the other pictures are missing. Players and all maps follow when you open **Find Game** or **Start Game** for the first time. That takes a few minutes, and until then a round on a map that is still missing starts late.

- **Join**: choose a lobby in the list, or enter its number. **Host**: choose a name, the number of players, who can see the lobby, and the maps and modes to draw from. The pause menu copies the lobby's number and invites friends.
- In the dorm, everybody presses the red button to be ready. Then one round follows the other until one player is left.
- **Practice** is a lobby for one map without rounds. Friends on Steam can join it; without Steam it works alone. Its host chooses another map with **Map Selection** in the pause menu.
- All 17 game modes, the practice lobby, items, chat, spectating, the player list with kick and ban, and the win screen work for players and for the host. Money does not exist here.
- The player list shows the Steam pictures of the players. The chat says what somebody got out of a crate, and the win screen lists what Steam gave to players. This program only shows what others report and never asks Steam to give you items.
- **Voice chat**: hold `V` to speak, and those near you hear you, as you hear them. The program asks at its first start how it may use your microphone. The microphone is only open in a lobby with voice chat while somebody else takes part, and nothing leaves this computer before you press the key. **Settings > Audio** changes the key, opens the line by voice instead, switches the microphone off, or makes you deaf to everybody (then you do not speak either). To mute one player, open the player list with `Tab` and click the three dots in their row.
- Everybody wears their Steam items. You wear what you have put on in the original until you choose something here, on the page **Inventory** of the main menu or of the pause menu. Your choice is saved in `target/wardrobe.json`; the save of the original is only read. **Reset Save File** in the settings deletes it, and the choice of the original counts again.
- **This is an unofficial client, and it says so.** The original separates installations with and without changed files (`AllMaps` in the lobby's data), and this program counts as changed: lobbies of unchanged hosts are hidden in the list unless you ask for them, and joining one needs a confirmation. Only do that when the host knows and agrees. The program also never sends the packets that hosts answer with an automatic ban (shots of the Rifle and the Double Barrel).
- The console says what happens on the way into a lobby: which map the host names, who is connected, and why a connection fails. `NOTES.md` ("The first test with the original") explains the lines.
- What was tested: the protocol against the decompiled original, and whole games between copies of this program. A lobby shared with the original has not been tested yet; start with a private one among friends. The page **Inventory** has only been tried with made-up things, never with an answer of Steam.

Without Steam or other people, `--demo-lobby` shows the same windows and rounds with a made-up lobby.

| Input in a lobby | Action |
|---|---|
| `E` | Pick up, or press the button, that has the white outline |
| Left click | Punch, strike, shoot, or throw what you hold |
| `1` `2` `3` `4` / `Q` | Choose an item / drop it |
| `Enter` | Write into the chat (`Enter` sends, `Esc` closes) |
| `V` (hold) | Speak (needs a lobby with voice chat) |
| `Tab` (hold) | List of players |
| `Esc` | Pause menu: number of the lobby, friends, inventory, settings, leave |
| Left / right click, movement keys | While watching: the last / next player, or fly freely |
| `LeftShift` + `U` + `I` | Hide or show everything that lies over the picture |

### Alone: Dorm, Map Explorer & Noclip
The Dorm (`--dorm`) and the 67-Map Explorer (`--map`, or `M` in the Dorm) work without a lobby and load any playable Crab Game scene (`level2..level69`, excluding `WinScreen`).

| Input | Action |
|---|---|
| Left click | Capture mouse cursor (or throw carried snowball in Dorm) |
| `W` `A` `S` `D` | Move (rebindable in Controls) |
| `LeftShift` | Sprint (3x turbo while in Noclip) |
| `Space` | Jump (fly up while in Noclip) |
| `C` | Crouch / slide (fly down while in Noclip, or `LeftControl`) |
| `E` | Interact (Dorm ready pedestal / snowball piles) |
| `N` | Toggle **Noclip** free-fly inspection (mouse wheel adjusts speed `4..180 m/s`) |
| `M` | Open the 67-Map Explorer picker |
| `[` / `]` | Cycle to previous / next map |
| `R` | Respawn at map spawn |
| `P` | Test front knockback push + camera shake |
| `Esc` | Open / close Pause Menu (Resume, Explore Maps, Toggle Noclip, Settings, Main Menu, Exit) |

## Command-line options

Run with `target\release\CBRW.exe [FLAGS]` or `cargo run --release -- [FLAGS]`:

| Flag | Description |
|---|---|
| *(none)* | Launch the Crab Game Main Menu (`level0`) |
| `--dorm` | Launch directly into the winter Dorm sandbox |
| `--map <id\|name>` | Launch directly into any of the 67 maps (e.g. `--map 3`, `--map Karlson`) |
| `--test-level` | Launch the diagnostic physics level (crates, 15/35/60 deg ramps, low ceiling, ice, ladder, water) |
| `--controller-only` | Launch the diagnostic level without Steam assets or imported effects |
| `--menu-preview` | Capture `target/menu.png` and `target/menu-cosmetics.png` |
| `--settings-preview` | Capture all 5 Settings tab previews (`target/settings-*.png`) |
| `--dorm-preview` | Capture the winter Dorm from the six places where the recording's camera stood, and once after a throw, under `target/` |
| `--map-preview <id\|name>` | Capture `target/map-<id>.png` for any imported map |
| `--from x,y,z,yaw,pitch,fov` | With `--map-preview` or `--dorm-preview`: the camera stands there (Bevy's axes, degrees, vertical field of view), for comparisons with a picture of the original. The Dorm then only writes `target/dorm.png` |
| `--sky-preview` | With `--map-preview <id>`: ten pictures of nothing but the sky (`target/sky-<id>-<n>.png`) for `importers/check_sky.py` |
| `--fx-preview` | Run a 180-frame step and slide particle preview |
| `--light-preview` | Draw 44 plates of all kinds of materials, compare them with the formulas of the original's light, and write `target/light.png` |
| `+connect_lobby <number>` | Join this Steam lobby right after the start |
| `--record-packets` | Write every message between the players of a lobby, and the lines of the console between them, into `target/packets-<time>.txt`, to compare this program with the original. The chat is in it, voices are not |
| `--demo-lobby` | Online play in a made-up lobby inside the program, without Steam and other people |
| `--demo-mode <n>` `--demo-map <n>` | What its host chooses (the numbers of `source/net/tables.rs`) |
| `--demo-ping <ms>` | Messages in the made-up lobby need so long there and back, and one of twenty unreliable ones gets lost |
| `--lobby-preview` | An automatic tour through the made-up lobby that writes `target/lobby-*.png`. One more flag chooses what it visits instead of a normal round: `--demo-sights` (signs and moving parts of the map), `--demo-weapons`, `--demo-effects`, `--demo-deaths`, `--demo-winner` (the win screen with gifts of Steam, and a crate that somebody opens), or `--demo-wardrobe` (everything that can be worn) |
| `--demo-outfits` | Everybody in the made-up lobby has clothes of their own |
| `--demo-inventory <n>` | The page **Inventory** shows `n` made-up things (up to 125) instead of asking Steam; with 0, Steam does not answer. With `--lobby-preview` the tour visits that page and writes `target/lobby-things*.png` |
| `--demo-voices` | The guests of the made-up lobby babble, and so does your own made-up microphone. The real one stays closed |
| `--demo-crowd <n>` | So many guests come into the made-up lobby (up to 38 instead of 4). In automatic runs neither the frame limit nor the display holds the frames back then. They log how many frames per second each screen had, what the game, the drawing and the graphics card spent their time on, and when something was missing in the picture because its shaders were not ready |
| `--pace <seconds>` | The program ends after so many seconds and logs how many frames per second its first screen had, without the frame limit. For measurements, with `--hidden` |
| `--hidden` | The window stays invisible and the program silent, for the previews and tours that write pictures |
| `--record-sound` | A run with `--hidden` writes everything that would have been heard to `target/sound.wav` |
| `--sound-preview` | With `--map <id>` the camera goes to the sounds of the map, with `--dorm` the player walks; for `--hidden --record-sound` |
| `--demo-monkey <minutes>` | An automatic player who presses random keys and buttons in made-up lobbies, while guests come and go, lines break and hosts vanish. Its window is invisible, and it changes no settings. The exit code is 0 if nothing went wrong |

Pre-export all 67 maps at once with:

```powershell
uv run --no-project --with UnityPy==1.25.4 --with numpy --with pillow python importers/import_map.py "C:\Program Files (x86)\Steam\steamapps\common\Crab Game\Crab Game_Data" --all target/maps
```

## Testing & verification

```powershell
cargo fmt --all -- --check
cargo test --release -- --include-ignored --test-threads=1
cargo test --release --test sim -- --nocapture
```

`tests/sim.rs` runs deterministic headless physics checks verifying walk speed, sprint speed, stop time, jump apex and airtime across render rates, slide boost, ice surfaces, ladder climbing, water drag, and push recovery.

The tests of online play need neither Steam nor the game's files: `tests/net*.rs` run the protocol with its own clock and a lobby in memory, up to whole games of every mode with a host and seven players; `tests/online*.rs` run the game itself without a window in such a lobby.

## Using the player controller as a library

The core physics controller, camera shake, settings, and everything of online play that needs no window (`net`, `online`, `voice`) live in the `fps_controller` library crate (`source/lib.rs`):

```rust
use fps_controller::player::controller::*;
use fps_controller::settings::SettingsPlugin;

app.add_plugins((
    DefaultPlugins,
    physics_plugins(),
    FpsControllerPlugin,
    SettingsPlugin,
));

let player = commands
    .spawn(player_bundle(FpsTuning::default(), Vec3::new(0.0, 3.0, 0.0)))
    .id();
commands.spawn((
    Camera3d::default(),
    Transform::default(),
    FpsCamera::new(player),
));
```

- **World markers**: `Surface::Ice` / `Surface::IceButNotThatIcy` on ground colliders; `Water` + `Sensor` for sea zones; `Ladder` + `Sensor` (`-Z` facing away from the wall; below its origin one always climbs); `PlayerLayer` on other players. Keep stacked ground colliders at least `0.5 m` apart because speculative contacts match the original game.
- **Hazards & shakes**: `push_player`, `bounce_player`, `reset_player`, `push_shake`, `damage_shake`, `gun_shake`, and `shake_camera(ShakePreset::HEAVY)`.
- **Messages**: `Footstep`, `Landed` (with fall damage), `Jumped`, and `SlideStarted`.
