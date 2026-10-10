# Maze Wars — basic version

A small multiplayer first-person maze shooter in Rust, after
[Maze War](https://en.wikipedia.org/wiki/Maze_War) (1974). Players connect to
a central server over **UDP**, walk a 3D maze, see each other as floating
eyeballs and shoot each other.

This branch (`main`) is the **minimal version**: only what the subject asks
for, no bonus features, in about 850 lines of code. The full version, with
many extras, is on the `polished` branch.

## What the subject asks, and where it is

| Requirement | Where |
|---|---|
| Client-server architecture over UDP | `src/bin/server.rs`, `src/bin/client.rs`, `src/protocol.rs` |
| The server accepts many players (at least 10) | `MAX_PLAYERS = 16` in `src/protocol.rs` |
| The client asks for the server IP and a username | `main` in `src/bin/client.rs` |
| Mini map with your position and the whole maze | `draw_minimap` in `src/bin/client.rs` |
| Graphics like the original (walls, eyeball players) | `draw_world` in `src/bin/client.rs` |
| Frame rate shown on screen, above 50 | `draw_hud`; the client keeps a steady 60 FPS |
| 3 levels, harder each time (more dead ends) | `src/maze.rs` (tested in `each_level_is_bigger_and_has_more_dead_ends`) |
| Server and one client on the same machine, others from other machines | the server listens on `0.0.0.0:34254` |

## How to run

You only need [Rust](https://rustup.rs).

**The easy way (Windows):** double-click `Play Maze Wars.bat` and pick a
number from the menu. It builds the game the first time.

**From a terminal:**

```console
cargo build --release

# terminal 1: the server (level 1, 2 or 3)
cargo run --release --bin server -- --level 1

# terminal 2, 3, ...: one per player
cargo run --release
Enter IP Address: 127.0.0.1
Enter Name: Ali
Starting...
```

- Pressing Enter at the IP prompt means this computer (`127.0.0.1`), and the
  port `34254` is added for you.
- To play from another computer, type the server computer's address, for
  example `192.168.1.20`. If it can't connect, allow UDP port 34254 in the
  firewall.

**Controls:**

| Key | Action |
|---|---|
| W A S D | Move |
| Mouse or arrow keys | Turn |
| Space or left click | Shoot |
| Esc | Free the mouse |

## The code

| File | Lines | What it does |
|---|---|---|
| `src/maze.rs` | ~180 | The three levels (drawn by hand), wall checks, dead-end count |
| `src/protocol.rs` | ~170 | The text messages: `JOIN`, `POS`, `SHOOT` / `WELCOME`, `FULL`, `STATE`, `KILL` |
| `src/bin/server.rs` | ~220 | One UDP socket and one loop: joins, positions, shots, timeouts, state 30 times a second |
| `src/bin/client.rs` | ~280 | Console login, then the game loop: network, movement, 3D view, mini map, HUD |

The server decides who was hit: a client only says `SHOOT`. When a player is
shot, the server moves them to a new spot and gives them a new `life` number,
so their client knows to jump there.

```console
cargo test     # 6 tests: levels, connectivity, messages
```
