# How to run (polished branch)

Run everything from the **repository root** (the folder holding `Cargo.toml`).
Rust is the only thing to install.

## 1. Requirements

- **Rust**, stable. Built and tested with `rustc 1.94.1`. Install it from <https://rustup.rs>.
- A GPU and driver that can open an OpenGL window. Any normal desktop will do.
- Optional: a gamepad (Xbox or PlayStation style). It works out of the box on
  Windows and macOS. On Linux, build with `--features gamepad-linux`, which
  needs `libudev-dev` installed.

```bash
cargo --version
```

## 2. Build

```bash
cargo build --release
```

The first build downloads and compiles the dependencies (macroquad, and gilrs
for gamepads) and takes a couple of minutes. After that, builds take seconds.
Always play the `--release` build: the debug build runs, but the release build
is the one with the smooth frame rate.

## 3. The main menu (quickest)

On Windows, double-click **`Play Maze Wars.bat`** in the project folder. It
builds the game the first time and then opens the main menu. Or from a
terminal:

```bash
cargo run --release -- --menu
```

(Plain `cargo run` asks for the server's address and your name on the console,
the way the subject describes it: see section 4.)

The game opens on the main menu:

- **Play vs bots**: the match setup screen.
  - **Map**: pick one from the list with a live preview of its layout. There are generated arenas ("New layout" rerolls one), three maze levels, the hand-made maps in `mazes/`, and any map you make in the editor.
  - **Look**: the map's own theme, or classic, facility, dungeon or neon.
  - **Mode**: deathmatch, team deathmatch or last man standing.
  - **Bots**: 0–15, and their skill.
  - **Score to win**, **time limit** and **warmup** (15–90 s: free play before the match, where kills don't count and respawns are quick and protected).
  - **Your name**: type to edit.

  **Start** runs a private server and puts you in the match. It remembers your choices for next time.
- **Multiplayer**
  - **Join a game**: games running on your network appear in the list by themselves. You can also type an address; saved servers are listed with 1–9.
  - **Host a game**: the same setup screen. **Host** runs the server on the standard port (`34254`), so others can join. The screen shows the address to give them, and the game also appears in their LAN list.
- **Settings**: General (display, video, sound, HUD), Controls and Gamepad, where you rebind keys and buttons.
- **Quit**

Escape never closes the game from the main menu. Quit it with the **Quit**
button or **Alt+F4**.

**Music:** the main menu has its own theme, the pause menu another, and the
match its own battle track, crossfading as you move between them.

The pause menu (Esc or Start) has **Resume**, **Settings**, **Main menu** and
**Quit game**. Main menu leaves the match and stops any server the menu
started.

**Windowed or fullscreen:** Settings → General → Display, or press **F11**
anywhere, in the menus or in game. The choice is saved.

## 4. Play with others

You need **two terminals**, one for the server and one for each player.

### Terminal 1: the server

```bash
cargo run --release --bin server -- --arena medium --bots 4
```

It prints one line with the mode, the map and the port (default `34254`). Leave
it running; it logs every join, kill, chat line and match result.

More server examples:

```bash
cargo run --release --bin server -- --level 2                        # a generated maze level (1..3)
cargo run --release --bin server -- --maze mazes/reactor.map         # a hand-made map
cargo run --release --bin server -- --mode tdm --bots 6 --theme neon # team deathmatch
cargo run --release --bin server -- --mode lms --bots 5              # last man standing
cargo run --release --bin server -- --help                           # every option
```

### Terminal 2: a player

Console login, the way the subject describes it (the default):

```bash
cargo run --release
```

```
Enter IP Address: 127.0.0.1
Enter Name: alice
Save this server as (alias, blank to skip):
```

- **IP Address**: use `127.0.0.1` for a server on this machine, or the host's LAN
  address (e.g. `192.168.1.20`). The port `:34254` is added for you.
- **Alias**: optional. Next time you can type the alias instead of the address.

Or run `cargo run --release -- --menu` and choose **Multiplayer → Join a game**.
Servers running on your network appear in the list automatically; click one
and connect.

### More players and other machines

Run the client again with another name, as many times as you like. The server
takes **16 players**, and bots count towards that. The server listens on every
interface, so other machines connect using the host's LAN address. If a machine
can't connect, allow UDP port `34254` through the firewall.

## 5. Controls

| Action | Keyboard / mouse | Gamepad |
|---|---|---|
| Move / look | WASD + mouse (arrow keys turn) | left / right stick |
| Fire | left mouse button | RT |
| Aim down sights (hold; toggle in Settings) | right mouse button | LT |
| Mount on a wall edge while aiming (Call of Duty style) | Mouse 4 or X | R3 while aiming at an edge |
| Melee (a strike from behind kills) | V or Mouse 5 | R3 |
| Hold breath (steadies the railgun scope) | Left Shift | L3 (click left stick) |
| Jump | Space | A |
| Sprint (crouch while sprinting to slide) | Left Shift | L3 |
| Walk quietly (no footsteps) | Left Alt | push the stick part way |
| Crouch / prone | C or Left Ctrl / Z | B: tap to crouch, hold to go prone |
| Frag grenade | G or middle mouse | RB |
| Reload | R | X |
| Weapons | 1–5, mouse wheel, Q = last weapon | Y = next, LB = previous |
| Scoreboard | Tab (hold) | View |
| Chat | T or Enter; start with `/t ` for team only | |
| Quick chat | F5–F8 | D-pad |
| 1974 vector look | F1 | |
| FPS, then network graph | F3 | |
| Windowed / fullscreen | F11 | |
| Pause menu | Esc | Start |

The side mouse buttons (Mouse 4 and Mouse 5) are read on Windows; on other
systems use the key bound beside them (X for mount, V for melee).

You can change all of these under **Settings → Controls** (pause menu or main
menu). Each action can have two keys and a pad button. Crouch and aim can each
be hold or toggle, and **Aiming sensitivity** sets how fast you look while
aimed. At 100% it is matched to the zoom, so the view moves the same on
screen at any zoom level.

## 6. Map editor

```bash
cargo run --release --bin editor -- mazes/custom.map
cargo run --release --bin server -- --maze mazes/custom.map
```

- **B, N, I, O, E**: tools (walls, spawns, pickups, props, erase).
- **Mouse:** left places and right removes. Tab changes the kind of item.
- **T**: change the theme.
- **A**: generate an arena. **1–3**: generate a maze level.
- **D**: add props. **P**: place spawns and pickups automatically.
- **S**: save. Saving is refused while the map is invalid, and the status bar says why.

`--help` lists every key.

## 7. Demo and testing aids

```bash
cargo run --release --bin client -- --autoplay                          # the client plays itself
cargo run --release --bin client -- --sim-lag 80 --sim-jitter 20 --sim-loss 5   # a bad network
cargo run --release --example render_preview                           # renderer sandbox
cargo run --release --example hud_preview                              # HUD scenes
cargo run --release --example input_preview                            # settings and controls
cargo run --release --example menu_preview                             # main menu and match setup
```

## 8. Tests

```bash
cargo test
cargo clippy --all-targets
```

There are 528 tests, and clippy reports nothing. `tests/network.rs` starts the
real server and connects **12 clients at once** over UDP.

## 9. If something goes wrong

| Symptom | Fix |
|---|---|
| `cannot join ...: no answer from the server` | The server isn't running, the address or port is wrong, or a firewall is blocking UDP `34254`. |
| `the server speaks protocol 5, this client 6` | Client and server come from different branches. Build both from this one. |
| `cannot bind UDP port` | A server is already on that port. Stop it or use `--port`. |
| `the server is full` | 16 seats are taken, bots included. |
| Low frame rate | You're running the debug build; add `--release`. Check the FPS cap under Settings → General. |
| The mouse won't look around | Click in the window. Esc opens the pause menu and frees the mouse. |
| No gamepad on Linux | Build with `--features gamepad-linux` (needs `libudev-dev`). |
| Missing textures or sounds | Run from the repository root so `assets/` is found. |

## 10. Branches

- **`polished`** (the default branch): this version. The subject's requirements
  and all four bonuses, and everything in [README.md](README.md). Its audit
  checklist maps each audit question to how to check it.
- **`basic-version`**: the first, basic version: the requirements and bonuses with the
  classic floating eyeballs, kept for comparison.
- **`models-and-bullets`**: an intermediate step (3D models and visible bullets
  on top of the basic version).
