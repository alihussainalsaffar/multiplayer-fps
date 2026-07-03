# multiplayer-fps

A multiplayer re-creation of [Maze Wars](https://en.wikipedia.org/wiki/Maze_War)
(1974): first-person maze combat against other players rendered as the classic
floating eyeballs. Written in Rust with a client-server architecture over
**UDP** and a [macroquad](https://github.com/not-fl3/macroquad) raycasting
renderer.

## Run

```console
# terminal 1 - the server (level 1..3, default port 34254)
cargo run --bin server -- --level 2

# terminal 2..n - one per player (also plain `cargo run`)
cargo run --bin client
Enter IP Address: 127.0.0.1:34254
Enter Name: alice
Starting...
```

The server binds `0.0.0.0`, so clients from other machines connect with the
server's LAN IP. It accepts up to 16 simultaneous players.

## Controls

| Key | Action |
| --- | ------ |
| `W` / `S` (or `↑` / `↓`) | move forward / backward |
| `A` / `D` | strafe |
| `←` / `→` | turn |
| `Space` or left click | shoot the player under the crosshair |

Three hits eliminate a player: they respawn elsewhere and the shooter scores
a frag.

## User interface

- **Minimap** (top left): the whole maze, your position and heading in
  green, everyone else in red.
- **First-person view**: DDA raycasting over the maze grid — one vertical
  wall stripe per 2-px column with distance shading, plus depth-tested
  eyeball sprites for other players with their name and health above.
- **FPS counter** (top right) — comfortably above 50 fps; the renderer is a
  few hundred rectangles per frame.
- **Status bar**: health, score, players online. Getting shot flashes the
  screen red.

## Levels

`--level 1|2|3` picks the maze. Levels are **generated algorithmically**
(bonus): a recursive-backtracker maze on a 13/17/23-sized grid. Difficulty
rises with the level — level 1 is small and heavily braided (60% of dead
ends opened into loops), level 3 is large and a *perfect* maze where every
dead end stays. `cargo test` proves the dead-end count strictly increases.

## Protocol

One plain-text message per UDP datagram:

| Direction | Message | Meaning |
| --------- | ------- | ------- |
| C -> S | `JOIN name` | ask to join (server answers `WELCOME id level maze` or `FULL`) |
| C -> S | `POS x y angle` | movement update, 20/s (wall positions rejected) |
| C -> S | `SHOOT victim` | hit claim, validated server-side (range, self-shots) |
| C -> S | `BYE` | leave |
| S -> C | `STATE id:name:x:y:angle:health:score;...` | world broadcast, 20/s |

Clients that stay silent for 5 seconds are dropped. The `WELCOME` handshake
is retried, so a lost datagram does not break joining.

## Tests

```console
cargo test          # maze generation + protocol round-trips
```

Maze tests: full connectivity of every level, sealed borders, deterministic
generation, encode/decode round-trip, increasing difficulty. Protocol tests:
encode/decode round-trips and junk rejection.
