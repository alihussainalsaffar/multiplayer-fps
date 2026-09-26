# multiplayer-fps: Maze Wars, polished

A multiplayer re-creation of [Maze Wars](https://en.wikipedia.org/wiki/Maze_War)
(1974), taken well past the original: first-person combat in 3D mazes and
arenas, over a client-server **UDP** protocol, in Rust with
[macroquad](https://github.com/not-fl3/macroquad).

> This is the `polished` branch. `main` holds the audit submission: the
> subject's requirements and bonuses with the classic floating eyeballs.
> Everything below builds on it. See [HOW_TO_RUN.md](HOW_TO_RUN.md) for a
> step-by-step start.

## Quick start

```console
cargo build --release
cargo run --release --bin client
```

The client opens on the **main menu**:
- **Play vs bots** opens the match setup screen. Pick the map from a list with a live preview (arenas, maze levels, the hand-made maps and your own), the look, the mode, the number of bots and their skill, the score to win, the time limit and your name. Start runs a private server with bots and drops you in.
- **Multiplayer → Join a game** shows a login screen that lists the games on your network automatically. You can also type an address, and saved servers are remembered.
- **Multiplayer → Host a game** uses the same setup screen, runs the server on the standard port for others, and shows the address they join at.
- **Settings** has three tabs: General (display, video, sound, HUD), Controls and Gamepad.

**Windowed or fullscreen:** Settings → General → Display, or **F11** at any
time. The choice is remembered.

The console login from the subject is still there:

```console
# terminal 1: a server with 5 bots on a generated arena
cargo run --release --bin server -- --arena medium --bots 5

# terminal 2..n: one per player
cargo run --release --bin client -- --console
Enter IP Address: 127.0.0.1
Enter Name: alice
```

## What is in the game

**Combat**
- Five weapons with their own feel. Picking one up adds it to your arsenal.

  | Weapon | Damage | Notes |
  |---|---|---|
  | Pistol | 22 | Semi-automatic, never runs dry, headshots do double damage |
  | SMG | 10 per bullet | Fully automatic, with slight spread |
  | Shotgun | 10 pellets × 8 | Spread; deadly up close |
  | Railgun | 80 | Instant beam that goes through everyone in its line |
  | Rocket launcher | 90 direct, up to 75 splash | A real projectile; splashes and hurts you too if you're close |

- **Aim down sights** (right mouse button / LT, hold or toggle):
  - The view zooms, the gun comes up to your eye, and the crosshair gives way to the sights.
  - Every gun carries a real optic (CC0 models): a **red dot** on the pistol and SMG, a **holographic sight** on the shotgun and rocket launcher, and a **sniper scope** on the railgun. Each has a glowing reticle on the aim point.
  - The railgun's 3× scope view has mil-dots, a soft lens edge, a charge arc and a breath bar.
  - The scope **sways**, less crouched and prone. **Hold breath** (Shift / L3) steadies it for 4 s, and running out leaves you shaky for a moment.
  - Enemy snipers show a **scope glint** when their railgun is aimed at you.
  - You hear aim-in and aim-out gear sounds, a scope click, and breathing.
  - On a gamepad, aim assist is a little stronger while aimed, and raising the sights near a target settles onto it.
  - Once the sights are fully up, spread tightens (the SMG to 35%, the shotgun to 70%), and you move slower while aimed.
  - Each weapon has its own aim-in time (0.15–0.3 s) and zoom:

    | Weapon | Zoom |
    |---|---|
    | Pistol | 1.3× |
    | SMG | 1.35× |
    | Shotgun | 1.2× |
    | Railgun | 3× |
    | Rocket | 1.25× |

  - Look sensitivity is matched to the zoom, with its own multiplier in Settings → Controls.
  - The server times the aim-in itself, so the tighter spread can't be faked.
  - Other players (bots included) visibly raise their guns when they aim.
- **Mount** (Mouse 4 or X / R3 while aiming), Call of Duty style:
  - Aim beside a wall edge (a doorway, a corridor corner) with a view past it and brace the gun on the edge.
  - Mounted, you stay put, your aim is limited to an arc, the scope barely sways, the gun hardly kicks, and shots tighten further.
  - The server checks the edge itself, so it can't be faked.
  - A prompt shows when a mount is possible. Moving, jumping, sprinting or lowering the sights unmounts.
- **Melee** (V or Mouse 5 / R3): a quick strike with the gun and a short lunge. Two hits from the front kill; one from behind kills outright, and a melee kill earns **Humiliation**. Bots use it too.
- **Frag grenades** (G / RB). They arc, bounce off walls and go off after 2.4 s. You carry up to 4, and ammo pickups give one more.
- **Walk, run, sprint, slide, jump, crouch and prone:**
  - **Sprint** (Shift / L3) is 1.5× speed, standing and moving forward. You can't shoot mid-sprint, and the gun takes a moment to come up.
  - **Crouch while sprinting to slide:** a burst of speed at crouch height (and hitbox) that eases off over 0.75 s, then a short cooldown.
  - **Walk** (Alt) is half speed and **silent**: nobody hears your footsteps.
  - Crouching moves at 55% speed and prone at 28%; both make you a smaller target.
  - The server checks every speed, so none of it can be faked.
  - Other players visibly sprint, slide, crouch, crawl and jump.
- Health, mega health (overheal to 150) and armour (absorbs two thirds of damage), weapon and ammo pickups.
- **Fair spawns:**
  - **Spawn protection** lasts 3 s and ends the moment you fire.
  - You never come back in an enemy's sight or next to one if there is any other choice.
  - In team modes you spawn on your team's side.
  - The pick is random among the safe spots, so spawns can't be camped.
- **Modes**:
  - Deathmatch
  - Team Deathmatch
  - Last Man Standing (in rounds)

  Each mode has a frag limit, a time limit and a results screen.
- **Warmup** before every match: 30 s by default (15–90 s in match setup, `--warmup` on the server). Fight freely while everyone arrives; kills don't count, respawns are quick and protected, and the countdown is announced.
- **Smarter bots:** they spread over the map instead of bunching up. In team modes they take roles (flanker, holder, roamer) and don't all chase the same enemy. They sprint, slide and walk like players.

**The world**
- Themed 3D levels: **facility**, **dungeon**, **neon**, and **classic** (the 1974 green vector look, also on F1 at any time). Each theme has its own textures, fog, lights and props.
- Humanoid characters in 18 skins (or the classic eyeball), animated for walking, aiming, crouching, going prone, crawling, jumping and dying. A 3D weapon is shown in first person, with bob, sway, recoil, reload and raise animations.
- Visible shots:
  - pistol and SMG: tracers
  - shotgun: pellet sprays
  - railgun: beams
  - rockets: flame trails
  - grenades: tumbling, with a blinking fuse
  - explosions: fireballs, shockwaves and camera shake

  Every shot leaves a **mark on the wall**: bullet holes, rail burns or blast scorches.
- **Maps**: three generated maze levels, generated **symmetric arenas** (`--arena`), and three hand-made maps (`mazes/reactor.map`, `crypt.map`, `grid.map`). There is also a full map editor.

**Feedback**
- HUD:
  - health, armour and ammo, with the grenade count and your current stance
  - weapon bar, minimap and kill feed
  - hit markers, damage numbers and damage-direction arrows
  - scoreboard, death screen (who killed you, and with what) and chat
- **Medals** with an **announcer**: First Blood, Double/Triple/Multi Kill, Killing Spree, Rampage, Unstoppable, Godlike, Humiliation, Headshot. You also hear the countdown, "Fight!" and the result.
- An **end-of-match summary**: frag ratio, accuracy per weapon, best streak and medals. Lifetime stats are kept in `~/.maze-wars/stats.txt`.
- Positional sound with occlusion, music, and a **network graph** (F3) showing ping, packet loss, jitter and frame times.

**Controls, fully configurable**
- Keyboard and mouse, or a **gamepad** (XInput on Windows, native on macOS).
- **Every action can be rebound**: two keys each, plus a pad button.
- Hold or toggle crouch. Stick deadzones, response curve and sensitivity are adjustable, and you can swap the sticks.
- Aim assist (off/low/high, sticks only), vibration, and four quick-chat lines.
- All menus work with mouse, keyboard or pad.

| Action | Keyboard / mouse | Gamepad |
|---|---|---|
| Move / look | WASD + mouse (arrows turn) | left / right stick |
| Fire | left mouse button | RT |
| Aim down sights | right mouse button | LT |
| Mount on a wall edge (aimed) | Mouse 4 or X | R3 while aiming at an edge |
| Melee | V or Mouse 5 | R3 |
| Hold breath (scoped) | Left Shift | L3 (click left stick) |
| Jump | Space | A |
| Sprint (crouch while sprinting to slide) | Left Shift | L3 |
| Walk quietly | Left Alt | push the stick part way |
| Crouch / prone | C or Left Ctrl / Z | B: tap to crouch, hold to go prone |
| Grenade | G or middle mouse | RB |
| Reload | R | X |
| Weapons | 1–5, mouse wheel, Q = last | Y = next, LB = previous |
| Scoreboard / chat | Tab / T or Enter (`/t ` = team) | View |
| Quick chat | F5–F8 | D-pad |
| Vector look / FPS and graph | F1 / F3 | |
| Windowed / fullscreen | F11 | |
| Pause menu (Resume, Settings, Main menu, Quit game) | Esc | Start |

**Networking**
- The server is authoritative. It runs the simulation at 60 Hz and sends snapshots 30 times a second.
- Client-side **prediction** keeps your own movement, firing and ammo instant. Other players are **interpolated** 100 ms behind, so they move smoothly.
- **Lag compensation**: the server judges each shot against what the shooter saw, rewinding up to 200 ms.
- **Stance-aware hitboxes**, with a head sphere that follows crouch and prone.
- Important events (kills, hits, pickups, chat) are repeated in every snapshot for half a second, so packet loss never loses them.
- **LAN browser**: the login screen lists servers on your network.
- **Bad-network simulator** for testing: `client --sim-lag 80 --sim-jitter 20 --sim-loss 5`.
- A steady **120 fps** cap by default (60–240 or uncapped in Settings, or vsync). In release builds the renderer runs at thousands of fps, so the cap is the limit.

## Server options

```text
--mode dm|tdm|lms          --bots 0..15      --bot-skill easy|normal|hard
--level 1..3               --arena small|medium|large [--seed N]
--maze FILE                --theme classic|facility|dungeon|neon
--frag-limit N             --time-limit MIN  --port PORT
```

Bots move, crouch, jump, pick weapons for the range and throw grenades. They
can't see through walls, and they steer around each other.

## Client options

```text
(default)        the main menu: play vs bots, multiplayer (join / host), settings
--console        ask for the server address and name on the console instead
--skin 0..18     0 = the classic floating eyeball
--classic        start in the 1974 vector look
--autoplay       the client plays itself (demo and end-to-end testing)
--sim-lag MS  --sim-jitter MS  --sim-loss PCT
```

Settings, including key bindings, are saved to `~/.maze-wars/settings.txt`, a
plain text file you can edit. Saved servers are kept in `~/.maze-wars/hosts.tsv`.

## Map editor

```console
cargo run --release --bin editor -- mazes/custom.map
cargo run --release --bin server -- --maze mazes/custom.map
```

- **Draw the maze:** paint walls and floor.
- **Place items:** spawns, pickups (health, mega, armor, ammo and each weapon) and props.
- **Change the look:** switch themes.
- **Generate:** an arena or a graded level. It can also decorate with props, or place spawns and pickups automatically.
- **Save:** saving is refused unless every open cell is reachable and every item stands on open floor. The server applies the same rule when it loads a map.

`--help` lists every key.

## Protocol (version 6)

One plain-text message per UDP datagram, readable in any packet capture.

| Direction | Message | Meaning |
|---|---|---|
| C→S | `JOIN name skin` | Ask to join |
| C→S | `POS seq x y yaw pitch stance lift aim gait mount` | Where I am, 30/s. The server drops stale sequence numbers, walls, speeds that are too fast, and moves into other players. |
| C→S | `FIRE yaw pitch view` | Trigger pulled. `view` = the server time my screen showed, for lag compensation. |
| C→S | `THROW yaw pitch` | Frag grenade |
| C→S | `SWITCH w`, `RELOAD`, `CHAT team text`, `PING stamp rtt`, `DISCOVER`, `BYE` | |
| S→C | `WELCOME protocol id mode <map>` | Accepted, with the whole map (grid, theme, spawns, pickups, props) |
| S→C | `SNAP seq ms phase time scores players pickups projectiles events` | World state, 30/s |
| S→C | `SHOT shooter weapon seed x y z yaw pitch aimed` | For drawing; pellets are rebuilt from the seed (tighter when aimed) |
| S→C | `PONG`, `INFO`, `FULL`, `REFUSED reason` | |

The client never decides anything. `FIRE` carries an aim, never a victim: the
server traces the shot itself.

## Tests

```console
cargo test
```

474 tests:
- **Server:** combat, rockets, grenades, lag compensation, pickups, spawns, match flow, bots and movement validation.
- **Protocol:** round-trips, hostile input, and a fuzz test.
- **Client core:** prediction, interpolation, the network simulator and the loss meter, the LAN scanner, and the autopilot.
- **Input:** bindings, sticks, stance and aim assist.
- **Other:** HUD, effects, renderer geometry, rig poses against the hitboxes, maps and arenas, the editor, and assets.

`tests/network.rs` starts the real server and drives it over UDP, including
**12 clients at once**.

## Layout

```
src/game/      shared rules: weapons, movement, traces and hitboxes, grenades, maps, arenas
src/server/    the authoritative world (combat, projectiles, history, pickups, bots, match flow)
src/client/    net, interp, local (prediction), input/, menu/, render/, effects/, hud/,
               audio, announcer, stats, lan, autopilot, session
src/protocol.rs  the wire format
src/rig.rs     humanoid animation
src/bin/       client, server, editor
assets/        models, textures, sounds, music, fonts (all credited)
mazes/         hand-made maps and their previews
examples/      render, HUD, input and rig previews, and screenshots
```

## Assets and credits

All third-party media is free-licensed. Most of it is CC0 (Kenney,
ambientCG, OpenGameArt). Three gunshots and the kill-streak announcer lines are
CC-BY 3.0, and the fonts are under the SIL Open Font License. Every file's
source, author, licence and changes are recorded in `assets/models/CREDITS.md`
and `assets/CREDITS-media.md`. Run the client from the repository root so the
asset paths resolve. Missing assets fall back to generated ones.
