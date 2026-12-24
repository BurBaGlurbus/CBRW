<div align="center">

# 🦀 CBRW

**Crab Game, rewritten from scratch in Rust.**

![Rust](https://img.shields.io/badge/Rust-stable-b7410e?logo=rust&logoColor=white)
![Bevy 0.20](https://img.shields.io/badge/Bevy-0.20-232326)
![Avian 0.8](https://img.shields.io/badge/Avian-0.8-3b6ea5)
![Windows](https://img.shields.io/badge/platform-Windows-0078d4)

[Quick start](#quick-start) · [Playing](docs/playing.md) · [Command line](docs/command-line.md) · [Research notes](NOTES.md) · [Contributing](CONTRIBUTING.md)

</div>

CBRW aims to be a faithful 1:1 rewrite of Crab Game 1.362. Its movement constants, camera shakes, menu layouts and settings defaults were measured in the original game instead of guessed, and [NOTES.md](NOTES.md) records where they come from.

> [!NOTE]
> **This project was written with AI.** Expect mistakes, and check the code yourself before you rely on it.

You need your own copy of Crab Game on Steam. CBRW reads the models, maps and sounds from that installation, and this repository contains none of them.

## What works

| | |
|---|---|
| 🏃 **Movement** | Sprinting, sliding, ice, ladders, water, pushes and camera shake, checked by simulated physics tests |
| 🗺️ **Maps** | All 67 playable maps with their sky, grass, water, sounds and moving parts, plus the winter Dorm |
| 🎮 **Game modes** | 17 modes for players and hosts, from the first round to the win screen |
| 🌐 **Online play** | Lobbies over Steam in the original's own network protocol, with chat, spectating, kick and ban |
| 🎙️ **Voice chat** | Push to talk or open by voice, heard from where the speaker stands |
| 🧢 **Cosmetics** | Everybody wears their Steam items, and you choose yours on the inventory page |
| ⚙️ **Menus** | The main menu and all five settings tabs, including key rebinding |

> [!IMPORTANT]
> **Online play has not been tested with the original game yet.** Whole games run between copies of CBRW in automated tests, but no lobby has been shared with an original client. For a first try, use a private lobby with friends who know about it.
>
> CBRW is an unofficial client and marks itself as one. It hides lobbies of unchanged hosts by default and asks before joining one. [More about playing with others](docs/playing.md#playing-with-others)

## Quick start

You need Windows, [Rust](https://rustup.rs) (stable), [uv](https://docs.astral.sh/uv/) and Crab Game installed through Steam.

```powershell
git clone https://github.com/BurBaGlurbus/CBRW.git
cd CBRW
.\build.bat run
```

This builds `target/release/CBRW.exe` and starts it. `cargo run --release` does the same.

- **The first start takes longer**, because CBRW converts what it needs from your installation into the ignored `target/` folder. Players and maps follow when you first open **Find Game** or **Start Game**, which takes a few minutes.
- **Crab Game is somewhere else?** Set `CRAB_GAME_DIR` to the folder that contains `Crab Game.exe`. The default is `C:\Program Files (x86)\Steam\steamapps\common\Crab Game`.
- **Online play** needs the running Steam client. To build without Steam, use `cargo build --release --no-default-features`.

## Ways to play

| I want to... | Do this |
|---|---|
| Play with others | **Find Game** or **Start Game** in the main menu |
| Try the rounds without Steam or friends | `cargo run --release -- --demo-lobby` |
| Walk around the Dorm | `cargo run --release -- --dorm` |
| Explore one map | `cargo run --release -- --map Karlson` |
| Test the movement | `cargo run --release -- --test-level` |

All other flags are in [Command-line options](docs/command-line.md).

## Controls

| Key | Action |
|---|---|
| `W` `A` `S` `D` | Move |
| `Space` | Jump |
| `LeftShift` | Sprint |
| `C` | Crouch and slide |
| `E` | Pick up or press a button |
| Left click | Punch, shoot or throw |
| `1` to `4`, `Q` | Choose an item, drop it |
| `V` (hold) | Speak |
| `Enter` | Chat |
| `Tab` (hold) | List of players |
| `Esc` | Pause menu |

The movement keys can be changed under **Settings > Controls**. The keys for spectating, Noclip and the Map Explorer are in [Playing CBRW](docs/playing.md).

## Documentation

| Page | What is in it |
|---|---|
| [Playing CBRW](docs/playing.md) | Menus, settings, online play, voice chat and all controls |
| [Command-line options](docs/command-line.md) | Every flag, including previews, recordings and automatic runs |
| [Project structure](docs/project-structure.md) | Where everything is in the code |
| [Using the player controller as a library](docs/library.md) | The movement in your own Bevy project |
| [Research notes](NOTES.md) | Measurements, function maps, approximations and known differences |
| [Contributing](CONTRIBUTING.md) | Workflow, checks and where changes belong |

## Development

```powershell
cargo fmt --all -- --check
cargo test --release -- --include-ignored --test-threads=1
```

The tests of movement and online play need neither Steam nor the game's files. `tests/sim.rs` checks the physics, `tests/net*.rs` play whole games between a host and seven players in memory, and `tests/online*.rs` run the game itself without a window.

Work that is still open is in the [issues](https://github.com/BurBaGlurbus/CBRW/issues), and what differs from the original is under [Known differences](NOTES.md#known-differences).

## Legal

CBRW is a fan project and is not affiliated with or endorsed by the makers of Crab Game. The game's files belong to their owners. Do not commit them, extracted assets or recordings to this repository.
