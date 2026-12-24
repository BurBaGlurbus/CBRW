# Project structure

[Back to the README](../README.md)

```text
CBRW/
├── Cargo.toml                   # Builds target/release/CBRW.exe + fps_controller library
├── build.rs                     # Loads steam_api64.dll late and copies it next to CBRW.exe
├── build.bat                    # Windows helper: build.bat [run | test]
├── package.ps1                  # Packs target/CBRW-<version>-windows.zip for other PCs
├── packaging/                   # README.txt and licence of uv for the zip
├── README.md                    # Overview and quick start
├── docs/                        # Playing, command line, project structure, library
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
    ├── files.rs                 # Where importers, generated data, and the game are (library)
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
