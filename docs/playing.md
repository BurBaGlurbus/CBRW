# Playing CBRW

[Back to the README](../README.md)

## Main Menu (`level0`)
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

## Playing with others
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
- The console says what happens on the way into a lobby: which map the host names, who is connected, and why a connection fails. [NOTES.md](../NOTES.md#the-first-test-with-the-original) ("The first test with the original") explains the lines.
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

## Alone: Dorm, Map Explorer & Noclip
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
