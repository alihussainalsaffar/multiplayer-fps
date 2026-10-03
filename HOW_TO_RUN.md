# How to run

Everything here is run from the **repository root** (the folder holding
`Cargo.toml`). Nothing needs installing beyond Rust itself.

## 1. Requirements

- **Rust** (stable). Built and tested with `rustc 1.94.1` / `cargo 1.94.1`;
  anything reasonably recent works. Install from <https://rustup.rs>.
- A GPU/driver that can open an OpenGL window — any normal desktop is fine.
- No database, no external services, no crates to fetch by hand: `cargo`
  downloads the one dependency (`macroquad`) on the first build.

Check Rust is there:

```bash
cargo --version
```

## 2. Build

The first build compiles `macroquad` and takes a minute or two. Later builds
are seconds.

```bash
cargo build --release
```

`--release` matters: the debug build runs, but the release build is what gives
the frame rate the subject asks for.

## 3. Play

On Windows, double-click **`Play Maze Wars.bat`** to build the client and local
server, then open the main menu. Choose a level and play solo, play against
bots, or open Multiplayer to join a server. Use the **FPS LIMIT** row to cap
gameplay at 60 or 120 FPS, or remove the cap. The chosen limit is saved between
launches. This sets a maximum, not a guarantee: actual FPS can be lower if the
computer cannot render frames quickly enough. Rust must be installed; later
incremental builds should be quick. You can also open the main menu from a
terminal:

```bash
cargo run --release --bin client -- --gui
```

The FPS limit defaults to 60. In the main menu, select **FPS LIMIT** and use
the left/right arrows or the on-screen buttons to choose 60 FPS, 120 FPS, or
No limit. The setting is saved in the user's `.maze-wars` folder and is also
used when logging in from the console.

You need **two terminals**: one for the server, one for each player.

### Terminal 1 — the server

```bash
cargo run --release --bin server -- --level 1
```

It prints the port it is listening on and stays running:

```
maze-wars server: level 1, listening on 0.0.0.0:34254
```

Leave it running. It logs every join, frag and disconnect.

### Terminal 2 — a player

```bash
cargo run --release --bin client
```

It asks three questions on the console:

```
Enter IP Address: 127.0.0.1
Enter Name: alice
Save this server as (alias, blank to skip):
```

- **IP Address** — `127.0.0.1` when the server is on this same machine.
  Press Enter to accept that default. The port is added automatically
  (`:34254`) unless you type one yourself.
- **Name** — anything; spaces become underscores.
- **Alias** — optional. Type e.g. `home` and next time you can just answer
  `home` (or its number) instead of the address. Blank skips it.

The game window opens and you are in the maze.

### More players

Open another terminal and run the client again with a different name. Repeat
for as many players as you want — the server accepts **16 at once**.

```bash
cargo run --release --bin client
```

## 4. Controls

| Input | Action |
| --- | --- |
| `W` / `S` (or `↑` / `↓`) | move forward / backward |
| `A` / `D` | strafe left / right |
| mouse (or `←` / `→`) | look around |
| left click or `Space` | shoot whoever is under the crosshair |
| `Tab` | hold for the scoreboard |
| `Esc` or `M` | release the mouse (click in the window to take it back) |

Three hits eliminate a player: they respawn elsewhere and the shooter scores a
frag. The crosshair turns **red** when an opponent is actually in your sights.

## 5. Playing across two machines

1. On the machine that will host, find its address on the local network:
   - Windows: `ipconfig` → the IPv4 address, e.g. `192.168.1.20`
   - macOS / Linux: `ip addr` or `ifconfig`
2. Start the server there as usual. It binds `0.0.0.0`, so it already accepts
   connections from anywhere on the network — nothing extra to configure.
3. On the other machine, run the client and answer the **host's** address:

```
Enter IP Address: 192.168.1.20
Enter Name: bob
```

If it cannot connect, the firewall is almost always the reason: allow UDP port
`34254` (or run the server on another port with `--port`).

## 6. Options

### Server

```
usage: server [--level 1|2|3] [--maze FILE] [--port 34254] [--bots 0..=15]

  --level, -l  which generated maze to play, 1 (easy) to 3 (hard)
  --maze,  -m  play a maze saved by the editor instead of a generated level
  --port,  -p  the UDP port to listen on
  --bots,  -b  how many AI opponents to seat
  --help,  -h  show this message
```

The three levels are the three difficulties: `1` is a small, open maze, `3` is
large with every dead end intact.

```bash
cargo run --release --bin server -- --level 3
```

**Play on your own** by giving the server AI opponents:

```bash
cargo run --release --bin server -- --level 2 --bots 5
```

**Run two servers at once** by giving them different ports:

```bash
cargo run --release --bin server -- --level 1 --port 34254
cargo run --release --bin server -- --level 3 --port 34255
```

### Client

```
usage: client [--gui]

  --gui, -g   log in on a graphical screen with saved servers
  --help, -h  show this message
```

`--gui` replaces the three console questions with a login screen: address,
alias and name fields, the list of saved servers, `Tab` between fields, `Enter`
to connect, `1`-`9` to pick a saved server.

```bash
cargo run --release --bin client -- --gui
```

Saved servers live in `~/.maze-wars/hosts.tsv` (on Windows,
`C:\Users\<you>\.maze-wars\hosts.tsv`). Delete that file to forget them all.

### Maze editor

```bash
cargo run --release --bin editor -- mazes/custom.maze
```

| Input | Action |
| --- | --- |
| left click / drag | paint floor |
| right click / drag | paint wall |
| `S` or `Ctrl+S` | save |
| `L` | load / reload the file |
| `G`, or `1` / `2` / `3` | generate a level into the canvas |
| `C` / `F` | clear to all walls / fill with floor |
| `+` / `-` | grow / shrink the grid by 2 |
| `Esc` | quit |

The status bar shows the grid size, the open-cell count and whether the maze is
**VALID**. Saving is refused while any open area cannot be reached, because the
server refuses such a maze too — otherwise a player could spawn in a sealed
room. Then play it:

```bash
cargo run --release --bin server -- --maze mazes/custom.maze
```

`mazes/arena.maze` is a ready-made 17x17 deathmatch arena you can try straight
away.

## 7. Tests

```bash
cargo test
```

56 tests. The interesting ones are in `tests/network.rs`: they start the **real
server binary** as a separate process and drive it over **real UDP sockets** —
including **12 clients connected at the same time**, which is the subject's
"at least 10 simultaneous connections" requirement proven automatically rather
than asserted.

To watch just those:

```bash
cargo test --test network -- --nocapture --test-threads=1
```

Check the build is warning-free:

```bash
cargo build --all-targets
cargo clippy --all-targets
```

Both produce no output beyond the compile lines — zero warnings.

## 8. If something goes wrong

| Symptom | Cause and fix |
| --- | --- |
| `cannot join ...: no answer from the server` | The server is not running, the address or port is wrong, or a firewall is blocking UDP `34254`. |
| `cannot bind the server port` | A server is already running on that port. Stop it, or use `--port`. |
| `server is full` | 16 players are already in. Note that bots take slots too. |
| The frame rate looks low | You are running the debug build. Use `--release`. |
| The mouse will not look around | Press `Esc` or `M` to toggle the mouse grab, then click in the window. |
| A player vanishes on their own | Clients silent for 5 seconds are dropped. That is the timeout working. |

## 9. Branches

- **`polished`** — the default branch and the version presented: everything
  here and a great deal more (see its README and audit checklist).
- **`basic-version`** — this branch: the first version, the project as the
  subject specifies it, with all four bonuses (algorithmic generation, AI
  opponents, maze editor, host history with aliases), kept for comparison.

See [README.md](README.md) for how the game is built internally — the protocol,
the maze generation, the renderer and the tests.
