# multiplayer-fps

A multiplayer re-creation of [Maze Wars](https://en.wikipedia.org/wiki/Maze_War)
(1974): first-person maze combat against other players rendered as the classic
floating eyeballs. Written in Rust with a client-server architecture over
**UDP** and a real-time **3D renderer** built on
[macroquad](https://github.com/not-fl3/macroquad).

## Run

```console
# terminal 1 - the server (level 1..3, default port 34254)
cargo run --bin server -- --level 2

# terminal 2..n - one per player (also plain `cargo run`)
cargo run --bin client
Enter IP Address: 127.0.0.1
Enter Name: alice
Save this server as (alias, blank to skip): home
Starting...
```

The server binds `0.0.0.0`, so clients on other machines connect with the
server's LAN IP (`cargo run --bin client` then `192.168.1.20`). It accepts up
to 16 simultaneous players.

Want opponents without other people? Give the server bots:

```console
cargo run --bin server -- --level 2 --bots 5
```

For smooth play, build with optimisations: `cargo run --release --bin client`.

## Controls

| Key | Action |
| --- | ------ |
| `W` / `S` (or `↑` / `↓`) | move forward / backward |
| `A` / `D` | strafe |
| mouse (or `←` / `→`) | look around |
| `Space` or left click | shoot the player under the crosshair |
| `Tab` | scoreboard |
| `Esc` or `M` | release / recapture the mouse |

Three hits eliminate a player: they respawn elsewhere and the shooter scores
a frag.

## User interface

- **Minimap** (top left): the whole maze, your position and heading in green
  with your field of view drawn as a cone, everyone else in red.
- **First-person view**: real 3D geometry through a perspective camera. The
  maze is built once into three meshes (walls, floor, ceiling) with the faces
  between two wall cells culled at build time, so a level is three draw calls
  no matter how big it is. The depth buffer sorts everything, so a wall hides
  part of an opponent for free.
- **Opponents are humanoid 3D models** (Kenney's CC0 blocky character) that
  turn to face the way that player is heading, so you can tell at a glance
  whether one has seen you. Their name and health float above them.
- **The weapon** is a CC0 blaster model placed in front of the camera each
  frame, with walk bob and recoil. It sits closer to the eye than collision
  allows a wall to get, so it never pokes through one.
- **Shots are visible.** Every trigger pull spawns a tracer that travels at 34
  tiles/s and bursts where it lands. The server broadcasts each shot, so you
  see other players' fire and hear it, quieter the further away it was — not
  just your own. Damage itself is still resolved instantly and server-side;
  the tracer is what everyone watches.
- **Aiming** is a real cone test against the opponent's sphere, backed by a
  line-of-sight check: the crosshair has to actually be on them.
- **Minimap and HUD stay 2D** on purpose: they are instruments, not part of
  the world, and they are drawn after the 3D pass with the depth test off.
- **FPS counter** (top right) — vsync is switched off on purpose so the number
  is the renderer's real throughput, not the monitor's refresh rate. It turns
  orange if it ever drops below 50.
- **HUD**: health bar, score, players online, and hit/frag/elimination
  feedback. Getting shot flashes the screen red.
- **Sound**: shooting, taking a hit, elimination and footsteps.

## Levels

`--level 1|2|3` picks the maze. Levels are **generated algorithmically**
(bonus): a recursive-backtracker maze on a 13/17/23-sized grid. Difficulty
rises with the level — level 1 is small and heavily braided (60% of dead
ends opened into loops), level 3 is large and a *perfect* maze where every
dead end stays. `cargo test` proves the dead-end count strictly increases.

`--maze <file>` loads a hand-made maze instead (see the editor below).

## Bonus features

All four bonuses listed in the subject are implemented.

### Algorithmic level generation

See [Levels](#levels) above: nothing is hand-placed, and a fixed seed per
level means the server and every client agree on the same maze.

### AI opponents

`--bots N` seats up to 15 bots. Each one patrols the maze along a BFS path to
a random open cell, and switches to hunting when a player comes within 8 tiles
**with a clear line of sight** — a bot cannot see through walls. It turns to
face its target, fires on a cooldown, and moves at 2.4 tiles/s against your
3.2, so you can always outrun one. Bots are ordinary players as far as the
protocol is concerned: the client needs no special case for them.

### Maze editor

```console
cargo run --bin editor -- mazes/custom.maze
cargo run --bin server -- --maze mazes/custom.maze
```

Paint floor with the left button and walls with the right, drag to draw.
`G`/`1`/`2`/`3` generate a level into the canvas, `C` clears, `F` fills,
`+`/`-` resize, `S` saves, `L` reloads. The status bar re-checks validity on
every frame and **saving is refused while any open area is unreachable** —
the same rule the server applies when it loads the file, so you cannot ship a
maze that strands a player in a sealed room. `mazes/arena.maze` is a ready-made
17x17 deathmatch arena.

### Connection history with aliases

Every successful login can be saved under a short alias, in
`~/.maze-wars/hosts.tsv`. Next time, type the alias (or its number) instead of
the address:

```console
Saved servers (type the number or the alias):
  1) home         127.0.0.1:34254
  2) lan          192.168.1.20:34254
Enter IP Address: lan
```

### Graphical login (extra)

`cargo run --bin client -- --gui` replaces the console prompts with a login
screen: address, alias and name fields, the saved-server list with per-row
delete, `Tab` to move between fields, `Enter` to connect, `1`-`9` to pick a
saved server. A failed connection returns to the screen instead of exiting.

## Protocol

One plain-text message per UDP datagram:

| Direction | Message | Meaning |
| --------- | ------- | ------- |
| C -> S | `JOIN name` | ask to join (server answers `WELCOME id level maze` or `FULL`) |
| C -> S | `POS x y angle` | movement update, 20/s (wall positions rejected) |
| C -> S | `SHOOT victim` | fired; `0` means at nothing. Hits validated server-side (range, line of sight, self-shots) |
| C -> S | `BYE` | leave |
| S -> C | `WELCOME id level maze` | accepted, here is the whole maze |
| S -> C | `STATE id:name:x:y:angle:health:score;...` | world broadcast, 20/s |
| S -> C | `FIRE shooter` | somebody fired, so every client can draw the tracer |
| S -> C | `FULL` | no free slot |

The server never trusts the client: a `POS` inside a wall is dropped, and a
`SHOOT` is only honoured after the server checks the range, the **line of
sight** (no shooting through walls, whatever the client claims) and that the
shooter is not the victim. Damage, scoring and respawning are the server's
decisions alone.

Clients that stay silent for 5 seconds are dropped. The `WELCOME` handshake
is retried up to ten times, so a lost datagram does not break joining — the
one place where UDP's unreliability had to be handled explicitly. A lost
`POS` or `STATE` needs no handling at all: the next one, 50 ms later,
supersedes it.

## Tests

```console
cargo test
```

- **Maze**: every level fully connected, borders sealed, deterministic
  generation, encode/decode round-trip, difficulty strictly increasing.
- **Protocol**: encode/decode round-trips and junk rejection.
- **Bots**: line of sight blocked by walls and clear down corridors, a
  patrolling bot never ends a tick inside a wall, bots never shoot themselves,
  BFS reaches its target.
- **Hosts**: save/load round-trip, alias resolution, default port, history cap,
  corrupt lines skipped.
- **Assets**: the wall texture tiles seamlessly, the eyeball texture is
  seamless around the sphere and its iris is centred, generation is
  deterministic.
- **OBJ loader**: all four face reference forms, negative indices, n-gon
  triangulation, material colours, vertex de-duplication, and a bad index
  reported as an error rather than a panic.
- **Geometry**: faces between two wall cells are culled, a lone wall block
  emits exactly four faces, every mesh index is in range, no mesh can overflow
  the 16-bit index limit at any level size, and transforms tint and translate
  as expected.
- **Network** (`tests/network.rs`): starts the real server binary and drives it
  over real UDP sockets — **12 clients connected at once** (the subject asks
  for 10), a 17th turned away with `FULL`, a leaving client dropped, movement
  broadcast while wall positions are rejected, and a repeated `JOIN` answered
  with the same id instead of taking a second slot.

## Layout

```
src/
  lib.rs        shared modules
  maze.rs       generation, validation, save/load
  protocol.rs   the UDP messages
  bot.rs        AI opponents (pathing, line of sight, aiming)
  mesh3d.rs     the 3D geometry: maze meshes and the generated fallbacks
  obj.rs        a Wavefront OBJ/MTL loader, written here rather than pulled in
  hosts.rs      server history with aliases
  launcher.rs   the graphical login screen
  assets.rs     procedurally generated textures, and the sound effects
  bin/server.rs the authoritative game server
  bin/client.rs the renderer and the player
  bin/editor.rs the maze editor
assets/         generated WAV sound effects + the script that makes them
assets/models/  the downloaded CC0 models, with CREDITS.md
mazes/          hand-made mazes
tests/network.rs end-to-end UDP tests
```

## Assets

The character, weapon and projectile models in `assets/models/` are
third-party art by [Kenney](https://kenney.nl), released under **CC0 1.0
Universal** (public domain). `assets/models/CREDITS.md` records, for each file,
the pack it came from, the exact download URL, the author, the licence, and
what was changed. CC0 does not require attribution; it is given anyway.

They are loaded by `src/obj.rs`, a Wavefront OBJ/MTL parser written for this
project — macroquad has no model loader and adding a crate for one was not
worth it for a format this simple.

Everything else is generated rather than downloaded: the wall, floor, ceiling
and eyeball textures are built pixel by pixel at startup, the maze geometry and
the fallback models are built vertex by vertex in `src/mesh3d.rs`, and the four
sound effects are synthesised by `assets/make_sounds.py`.

If `assets/models/` is missing the game still runs — it falls back to the
generated models, so a bare checkout is never broken by a missing asset. Run
the client from the repository root so the relative paths resolve.
