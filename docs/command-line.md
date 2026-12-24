# Command-line options

[Back to the README](../README.md)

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

## Convert all maps at once

Maps are converted when they are first needed. To convert all 67 beforehand:

```powershell
uv run --no-project --with UnityPy==1.25.4 --with numpy --with pillow python importers/import_map.py "C:\Program Files (x86)\Steam\steamapps\common\Crab Game\Crab Game_Data" --all target/maps
```
