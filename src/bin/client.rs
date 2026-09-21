//! Game client: asks for the server address and a username (on the console by
//! default, or on a graphical launcher with `--gui`), then opens the game
//! window: a textured raycasting renderer, a minimap and a frame-rate display.

use std::io::{self, Write as _};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use macroquad::audio::{play_sound_once, Sound};
use macroquad::prelude::*;

use mfps::assets::{Assets, TEX_SIZE};
use mfps::hosts::History;
use mfps::launcher;
use mfps::maze::Maze;
use mfps::protocol::*;

const FOV: f32 = std::f32::consts::FRAC_PI_3; // 60 degrees
const MOVE_SPEED: f32 = 3.2; // tiles per second
const TURN_SPEED: f32 = 2.6; // radians per second
const MOUSE_SENSITIVITY: f32 = 2.6;
const PLAYER_RADIUS: f32 = 0.22;
const COLUMN_WIDTH: f32 = 2.0;
const POSITION_RATE: Duration = Duration::from_millis(50);
const BANNER_TIME: f32 = 2.0;

fn main() {
    let gui = parse_args();
    let mut history = History::load();

    if gui {
        // The launcher draws inside the game window, so it opens straight away.
        macroquad::Window::from_config(window_conf("maze wars"), gui_session(history));
        return;
    }

    // Console login: the minimum the subject asks for, and what the README shows.
    let (address, name) = console_login(&mut history);
    println!("Starting...");

    let connection = match connect(&address, &name) {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("cannot join {address}: {error}");
            std::process::exit(1);
        }
    };
    match connection.level {
        0 => println!("connected as {} (id {}), custom maze", name, connection.my_id),
        level => println!("connected as {} (id {}), level {level}", name, connection.my_id),
    }

    macroquad::Window::from_config(
        window_conf(&format!("maze wars - {name}")),
        game(connection),
    );
}

fn parse_args() -> bool {
    let mut gui = false;
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--gui" | "-g" => gui = true,
            "--help" | "-h" => {
                println!("usage: client [--gui]");
                println!();
                println!("  --gui, -g   log in on a graphical screen with saved servers");
                println!("  --help, -h  show this message");
                println!();
                println!("without --gui the address and name are asked on the console.");
                println!("saved servers live in {}", History::path().display());
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown argument '{other}' (try --help)");
                std::process::exit(1);
            }
        }
    }
    gui
}

/// vsync off: the subject wants a frame rate comfortably above 50, and a
/// capped 60 tells us nothing about the renderer's real headroom.
fn window_conf(title: &str) -> Conf {
    Conf {
        window_title: title.to_string(),
        window_width: 1024,
        window_height: 768,
        window_resizable: false,
        platform: macroquad::miniquad::conf::Platform {
            swap_interval: Some(0),
            ..Default::default()
        },
        ..Default::default()
    }
}

// --------------------------------------------------------------------- login

fn prompt(text: &str) -> String {
    print!("{text}");
    io::stdout().flush().ok();
    let mut line = String::new();
    io::stdin().read_line(&mut line).ok();
    line.trim().to_string()
}

/// Ask for the server and the player name, offering the saved servers
/// (bonus: connection history with aliases) as shortcuts.
fn console_login(history: &mut History) -> (String, String) {
    if !history.entries().is_empty() {
        println!("Saved servers (type the number or the alias):");
        for (index, host) in history.entries().iter().enumerate() {
            println!("  {}) {:<12} {}", index + 1, host.alias, host.address);
        }
    }

    let raw = prompt("Enter IP Address: ");
    let address = if raw.is_empty() {
        format!("127.0.0.1:{DEFAULT_PORT}")
    } else if let Some(host) = raw
        .parse::<usize>()
        .ok()
        .filter(|&n| n >= 1)
        .and_then(|n| history.entries().get(n - 1))
    {
        // A number picks a saved server.
        host.address.clone()
    } else {
        history.resolve(&raw).unwrap_or_else(|| {
            eprintln!("'{raw}' is not a usable address");
            std::process::exit(1);
        })
    };

    let name = {
        let name = prompt("Enter Name: ");
        if name.is_empty() {
            "player".to_string()
        } else {
            name.replace([' ', ':', ';'], "_")
        }
    };

    let alias = prompt("Save this server as (alias, blank to skip): ");
    if !alias.is_empty() {
        history.remember(&alias, &address);
        history.save();
        println!("saved '{alias}' in {}", History::path().display());
    }

    (address, name)
}

/// The `--gui` path: launcher screen, then the game, returning to the launcher
/// if the connection fails so a typo does not cost a restart.
async fn gui_session(mut history: History) {
    loop {
        let Some(launch) = launcher::run(&mut history).await else {
            return;
        };

        // connect() blocks, so paint one frame saying so before it runs.
        clear_background(Color::new(0.05, 0.06, 0.09, 1.0));
        let text = format!("connecting to {} ...", launch.address);
        let size = measure_text(&text, None, 30, 1.0);
        draw_text(
            &text,
            (screen_width() - size.width) / 2.0,
            screen_height() / 2.0,
            30.0,
            WHITE,
        );
        next_frame().await;

        match connect(&launch.address, &launch.name) {
            Ok(connection) => {
                game(connection).await;
                return;
            }
            Err(error) => message_screen(&format!("cannot join {}", launch.address), &error).await,
        }
    }
}

/// Show a message until the player presses a key (used for connection errors).
async fn message_screen(title: &str, detail: &str) {
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        clear_background(Color::new(0.05, 0.06, 0.09, 1.0));
        for (index, (line, color, size)) in [
            (title, RED, 34.0f32),
            (detail, LIGHTGRAY, 24.0),
            ("press any key to go back", GRAY, 20.0),
        ]
        .iter()
        .enumerate()
        {
            let measured = measure_text(line, None, *size as u16, 1.0);
            draw_text(
                line,
                (screen_width() - measured.width) / 2.0,
                screen_height() / 2.0 - 40.0 + index as f32 * 44.0,
                *size,
                *color,
            );
        }
        next_frame().await;
        if get_last_key_pressed().is_some()
            || is_mouse_button_pressed(MouseButton::Left)
            || Instant::now() > deadline
        {
            return;
        }
    }
}

// ----------------------------------------------------------------- networking

struct Connection {
    socket: UdpSocket,
    my_id: u32,
    level: u32,
    maze: Maze,
}

/// Send JOIN and wait for WELCOME (retrying, UDP may drop packets).
fn connect(address: &str, name: &str) -> Result<Connection, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket.connect(address).map_err(|e| e.to_string())?;
    socket
        .set_read_timeout(Some(Duration::from_millis(500)))
        .map_err(|e| e.to_string())?;

    let join = ClientMessage::Join {
        name: name.to_string(),
    }
    .encode();
    let mut buffer = [0u8; 65536];

    for _attempt in 0..10 {
        socket.send(join.as_bytes()).map_err(|e| e.to_string())?;
        match socket.recv(&mut buffer) {
            Ok(length) => {
                let text = std::str::from_utf8(&buffer[..length]).unwrap_or("");
                match ServerMessage::decode(text) {
                    Some(ServerMessage::Welcome { id, level, maze }) => {
                        let maze = Maze::decode(&maze).ok_or("bad maze data")?;
                        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
                        return Ok(Connection {
                            socket,
                            my_id: id,
                            level,
                            maze,
                        });
                    }
                    Some(ServerMessage::Full) => return Err("server is full".to_string()),
                    _ => {}
                }
            }
            Err(_) => continue, // timeout, retry
        }
    }
    Err("no answer from the server".to_string())
}

// ----------------------------------------------------------------- game loop

struct Me {
    x: f32,
    y: f32,
    angle: f32,
}

/// What a ray hit, with everything the texture mapper needs.
struct Hit {
    /// Euclidean distance along the ray.
    distance: f32,
    /// 0 = a wall face perpendicular to X, 1 = perpendicular to Y.
    side: i32,
    /// Where along the wall face we landed, in 0..1.
    wall_x: f32,
}

async fn game(connection: Connection) {
    let Connection {
        socket,
        my_id,
        level,
        maze,
    } = connection;
    let assets = Assets::load().await;

    // Everyone the server knows about, including ourselves.
    let mut players: Vec<PlayerState> = Vec::new();
    let mut me = Me {
        x: 1.5,
        y: 1.5,
        angle: 0.0,
    };
    let mut spawned = false;
    let mut last_health = 100;
    let mut last_score = 0;
    let mut hit_flash = 0.0f32;
    let mut banner: Option<(String, Color, f32)> = None;
    let mut muzzle_flash = 0.0f32;
    let mut recoil = 0.0f32;
    let mut walk_cycle = 0.0f32;
    let mut step_timer = 0.0f32;
    let mut last_position_sent = Instant::now();
    let mut buffer = [0u8; 65536];
    let mut zbuffer: Vec<f32> = Vec::new();

    // Mouse look is the comfortable way to aim; Escape hands the cursor back.
    let mut mouse_look = true;
    set_cursor_grab(true);
    show_mouse(false);

    loop {
        let dt = get_frame_time().min(0.05);

        // ---------------------------------------------------------- network
        while let Ok(length) = socket.recv(&mut buffer) {
            let text = std::str::from_utf8(&buffer[..length]).unwrap_or("");
            if let Some(ServerMessage::State { players: state }) = ServerMessage::decode(text) {
                if let Some(mine) = state.iter().find(|p| p.id == my_id) {
                    if !spawned {
                        // First state: adopt the server spawn point.
                        me.x = mine.x;
                        me.y = mine.y;
                        spawned = true;
                        last_score = mine.score;
                    }
                    if mine.health > last_health {
                        // Back to full health: we were eliminated, respawn.
                        me.x = mine.x;
                        me.y = mine.y;
                        play(&assets.death);
                        banner = Some(("ELIMINATED".to_string(), RED, BANNER_TIME));
                    } else if mine.health < last_health {
                        hit_flash = 0.35;
                        play(&assets.hit);
                    }
                    if mine.score > last_score {
                        let frags = mine.score - last_score;
                        banner = Some((
                            if frags > 1 {
                                format!("{frags} FRAGS")
                            } else {
                                "FRAG".to_string()
                            },
                            GOLD,
                            BANNER_TIME,
                        ));
                    }
                    last_health = mine.health;
                    last_score = mine.score;
                }
                players = state;
            }
        }

        // ----------------------------------------------------------- input
        if is_key_pressed(KeyCode::Escape) || is_key_pressed(KeyCode::M) {
            mouse_look = !mouse_look;
            set_cursor_grab(mouse_look);
            show_mouse(!mouse_look);
        }
        if !mouse_look && is_mouse_button_pressed(MouseButton::Left) {
            mouse_look = true;
            set_cursor_grab(true);
            show_mouse(false);
        }
        if mouse_look {
            // mouse_delta_position is in normalised screen units and already
            // frame-relative, so it must not be scaled by dt.
            me.angle -= mouse_delta_position().x * MOUSE_SENSITIVITY;
        }

        let (mut forward, mut strafe) = (0.0f32, 0.0f32);
        if is_key_down(KeyCode::W) || is_key_down(KeyCode::Up) {
            forward += 1.0;
        }
        if is_key_down(KeyCode::S) || is_key_down(KeyCode::Down) {
            forward -= 1.0;
        }
        if is_key_down(KeyCode::A) {
            strafe -= 1.0;
        }
        if is_key_down(KeyCode::D) {
            strafe += 1.0;
        }
        if is_key_down(KeyCode::Left) {
            me.angle -= TURN_SPEED * dt;
        }
        if is_key_down(KeyCode::Right) {
            me.angle += TURN_SPEED * dt;
        }

        let (sin, cos) = me.angle.sin_cos();
        let vx = (cos * forward - sin * strafe) * MOVE_SPEED * dt;
        let vy = (sin * forward + cos * strafe) * MOVE_SPEED * dt;
        let before = (me.x, me.y);
        slide(&maze, &mut me, vx, vy);

        // Weapon bob and footsteps follow the distance actually travelled, so
        // walking into a wall does not keep the animation running.
        let travelled = ((me.x - before.0).powi(2) + (me.y - before.1).powi(2)).sqrt();
        walk_cycle += travelled * 9.0;
        step_timer -= travelled;
        if step_timer <= 0.0 {
            step_timer = 0.55;
            if travelled > 0.0 {
                play(&assets.step);
            }
        }

        if last_position_sent.elapsed() >= POSITION_RATE {
            last_position_sent = Instant::now();
            let message = ClientMessage::Position {
                x: me.x,
                y: me.y,
                angle: me.angle,
            };
            let _ = socket.send(message.encode().as_bytes());
        }

        // ------------------------------------------------------- rendering
        clear_background(BLACK);
        let width = screen_width();
        let height = screen_height();
        let horizon = height / 2.0;

        draw_sky_and_floor(width, height, horizon);

        // Walls, one textured vertical stripe per column (DDA raycasting).
        let columns = (width / COLUMN_WIDTH) as usize;
        zbuffer.clear();
        zbuffer.resize(columns, f32::INFINITY);
        for (column, depth) in zbuffer.iter_mut().enumerate() {
            let ray_angle = me.angle + ((column as f32 + 0.5) / columns as f32 - 0.5) * FOV;
            let hit = cast_ray(&maze, me.x, me.y, ray_angle);
            // Remove the fisheye effect: the DDA measures along the ray.
            let corrected = hit.distance * (ray_angle - me.angle).cos();
            *depth = corrected;
            if !corrected.is_finite() {
                continue;
            }

            let wall_height = (height / corrected).min(height * 4.0);
            // Distance shading, plus a flat darkening on one axis so corners
            // read even where two faces meet at the same distance.
            let shade = (1.0 / (1.0 + corrected * corrected * 0.05)).clamp(0.16, 1.0)
                * if hit.side == 0 { 0.68 } else { 1.0 };
            let tex_x = (hit.wall_x * TEX_SIZE as f32).clamp(0.0, TEX_SIZE as f32 - 1.0);
            draw_texture_ex(
                &assets.wall,
                column as f32 * COLUMN_WIDTH,
                (height - wall_height) / 2.0,
                Color::new(shade, shade, shade, 1.0),
                DrawTextureParams {
                    dest_size: Some(vec2(COLUMN_WIDTH, wall_height)),
                    source: Some(Rect::new(tex_x, 0.0, 1.0, TEX_SIZE as f32)),
                    ..Default::default()
                },
            );
        }

        // Other players: Maze Wars eyeballs, drawn far to near and clipped
        // column by column against the wall depths.
        let mut target: Option<(u32, f32)> = None; // (id, distance) under the crosshair
        let mut order: Vec<&PlayerState> = players.iter().filter(|p| p.id != my_id).collect();
        order.sort_by(|a, b| {
            let da = (a.x - me.x).powi(2) + (a.y - me.y).powi(2);
            let db = (b.x - me.x).powi(2) + (b.y - me.y).powi(2);
            db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
        });
        for player in order {
            let dx = player.x - me.x;
            let dy = player.y - me.y;
            let distance = (dx * dx + dy * dy).sqrt().max(0.001);
            let mut relative = (dy.atan2(dx) - me.angle).rem_euclid(std::f32::consts::TAU);
            if relative > std::f32::consts::PI {
                relative -= std::f32::consts::TAU;
            }
            if relative.abs() > FOV / 2.0 + 0.5 {
                continue;
            }
            let screen_x = (0.5 + relative / FOV) * width;
            let size = ((height / distance) * 0.35).min(height * 2.0);
            if draw_eyeball(&assets, &zbuffer, columns, screen_x, horizon, size, distance, player)
                && relative.abs() < (0.07 / distance.sqrt()).max(0.035)
                && target.is_none_or(|(_, d)| distance < d)
            {
                target = Some((player.id, distance));
            }
        }

        // Shooting.
        if (is_key_pressed(KeyCode::Space) || is_mouse_button_pressed(MouseButton::Left))
            && mouse_look {
                play(&assets.shoot);
                muzzle_flash = 0.07;
                recoil = 1.0;
                if let Some((victim, _)) = target {
                    let _ = socket.send(ClientMessage::Shoot { victim }.encode().as_bytes());
                }
            }
        muzzle_flash = (muzzle_flash - dt).max(0.0);
        recoil = (recoil - dt * 4.0).max(0.0);

        draw_weapon(&assets, width, height, walk_cycle, recoil, muzzle_flash);
        draw_crosshair(width, height, target.is_some());

        // Hit feedback.
        if hit_flash > 0.0 {
            hit_flash -= dt;
            draw_rectangle(0.0, 0.0, width, height, Color::new(0.8, 0.1, 0.1, hit_flash));
        }

        draw_minimap(&maze, &me, &players, my_id);
        draw_hud(&players, my_id, last_health, level, mouse_look);

        if let Some((text, color, remaining)) = banner.as_mut() {
            *remaining -= dt;
            let alpha = (*remaining / BANNER_TIME).clamp(0.0, 1.0);
            let measured = measure_text(text.as_str(), None, 52, 1.0);
            draw_text(
                text.as_str(),
                (width - measured.width) / 2.0,
                height * 0.28,
                52.0,
                Color::new(color.r, color.g, color.b, alpha),
            );
            if *remaining <= 0.0 {
                banner = None;
            }
        }

        if is_key_down(KeyCode::Tab) {
            draw_scoreboard(&players, my_id, width, height);
        }

        next_frame().await;
    }
}

fn play(sound: &Option<Sound>) {
    if let Some(sound) = sound {
        play_sound_once(sound);
    }
}

/// Move with wall sliding: X and Y are resolved independently.
fn slide(maze: &Maze, me: &mut Me, vx: f32, vy: f32) {
    let nx = me.x + vx;
    if !collides(maze, nx, me.y) {
        me.x = nx;
    }
    let ny = me.y + vy;
    if !collides(maze, me.x, ny) {
        me.y = ny;
    }
}

fn collides(maze: &Maze, x: f32, y: f32) -> bool {
    for (ox, oy) in [
        (-PLAYER_RADIUS, -PLAYER_RADIUS),
        (PLAYER_RADIUS, -PLAYER_RADIUS),
        (-PLAYER_RADIUS, PLAYER_RADIUS),
        (PLAYER_RADIUS, PLAYER_RADIUS),
    ] {
        if maze.is_wall((x + ox) as i32, (y + oy) as i32) {
            return true;
        }
    }
    false
}

/// Classic DDA grid traversal; returns the first wall hit with its texture
/// coordinate.
fn cast_ray(maze: &Maze, ox: f32, oy: f32, angle: f32) -> Hit {
    let (dir_y, dir_x) = angle.sin_cos();
    let mut map_x = ox as i32;
    let mut map_y = oy as i32;

    let delta_x = if dir_x == 0.0 {
        f32::MAX
    } else {
        (1.0 / dir_x).abs()
    };
    let delta_y = if dir_y == 0.0 {
        f32::MAX
    } else {
        (1.0 / dir_y).abs()
    };

    let (step_x, mut side_x) = if dir_x < 0.0 {
        (-1, (ox - map_x as f32) * delta_x)
    } else {
        (1, (map_x as f32 + 1.0 - ox) * delta_x)
    };
    let (step_y, mut side_y) = if dir_y < 0.0 {
        (-1, (oy - map_y as f32) * delta_y)
    } else {
        (1, (map_y as f32 + 1.0 - oy) * delta_y)
    };

    for _ in 0..256 {
        let side = if side_x < side_y {
            map_x += step_x;
            side_x += delta_x;
            0
        } else {
            map_y += step_y;
            side_y += delta_y;
            1
        };
        if maze.is_wall(map_x, map_y) {
            let distance = if side == 0 {
                side_x - delta_x
            } else {
                side_y - delta_y
            };
            // The texture runs along the face we hit, and is flipped on two of
            // the four orientations so neighbouring faces line up.
            let mut wall_x = if side == 0 {
                oy + distance * dir_y
            } else {
                ox + distance * dir_x
            };
            wall_x -= wall_x.floor();
            if (side == 0 && dir_x > 0.0) || (side == 1 && dir_y < 0.0) {
                wall_x = 1.0 - wall_x;
            }
            return Hit {
                distance,
                side,
                wall_x,
            };
        }
    }
    Hit {
        distance: f32::MAX,
        side: 0,
        wall_x: 0.0,
    }
}

// ------------------------------------------------------------------ drawing

/// A banded gradient stands in for ceiling and floor: it gives the corridor a
/// sense of depth for a handful of rectangles, instead of per-pixel floor
/// casting that would cost far more than it is worth here.
fn draw_sky_and_floor(width: f32, height: f32, horizon: f32) {
    const BANDS: usize = 16;
    let band = horizon / BANDS as f32;
    for i in 0..BANDS {
        let t = i as f32 / BANDS as f32;
        let ceiling = 0.06 + 0.13 * t;
        draw_rectangle(
            0.0,
            i as f32 * band,
            width,
            band + 1.0,
            Color::new(ceiling * 0.8, ceiling * 0.9, ceiling * 1.25, 1.0),
        );
        let floor = 0.19 - 0.13 * t;
        draw_rectangle(
            0.0,
            horizon + (BANDS - 1 - i) as f32 * band,
            width,
            band + 1.0,
            Color::new(floor * 1.05, floor, floor * 0.9, 1.0),
        );
    }
    draw_rectangle(0.0, horizon - 1.0, width, 2.0, Color::new(0.0, 0.0, 0.0, 0.5));
    let _ = height;
}

/// Draw one player's eyeball in vertical slices so walls can cut it in half.
/// Returns false when every slice was hidden.
#[allow(clippy::too_many_arguments)]
fn draw_eyeball(
    assets: &Assets,
    zbuffer: &[f32],
    columns: usize,
    screen_x: f32,
    horizon: f32,
    size: f32,
    distance: f32,
    player: &PlayerState,
) -> bool {
    let left = screen_x - size;
    let top = horizon - size;
    let slices = ((size * 2.0 / COLUMN_WIDTH) as usize).max(1);
    let shade = (1.0 / (1.0 + distance * distance * 0.035)).clamp(0.25, 1.0);
    // A little colour per player so two eyeballs are told apart at a glance.
    let tint = player_tint(player.id);
    let mut visible = false;

    for slice in 0..slices {
        let x = left + slice as f32 * COLUMN_WIDTH;
        if x + COLUMN_WIDTH < 0.0 || x > screen_width() {
            continue;
        }
        let column = (x / COLUMN_WIDTH) as usize;
        if column >= columns || zbuffer[column] < distance - 0.12 {
            continue; // behind a wall
        }
        visible = true;
        let u = slice as f32 / slices as f32 * assets.eye.width();
        draw_texture_ex(
            &assets.eye,
            x,
            top,
            Color::new(tint.r * shade, tint.g * shade, tint.b * shade, 1.0),
            DrawTextureParams {
                dest_size: Some(vec2(COLUMN_WIDTH + 0.5, size * 2.0)),
                source: Some(Rect::new(
                    u,
                    0.0,
                    assets.eye.width() / slices as f32,
                    assets.eye.height(),
                )),
                ..Default::default()
            },
        );
    }

    if visible {
        let label = format!("{} [{}]", player.name, player.health.max(0));
        let text = measure_text(&label, None, 20, 1.0);
        let bar_width = size.clamp(30.0, 160.0);
        let bar_y = top - 22.0;
        draw_rectangle(
            screen_x - bar_width / 2.0,
            bar_y,
            bar_width,
            6.0,
            Color::new(0.0, 0.0, 0.0, 0.6),
        );
        draw_rectangle(
            screen_x - bar_width / 2.0,
            bar_y,
            bar_width * (player.health.max(0) as f32 / 100.0),
            6.0,
            Color::new(0.9, 0.3, 0.3, 0.9),
        );
        draw_text(&label, screen_x - text.width / 2.0, bar_y - 6.0, 20.0, WHITE);
    }
    visible
}

/// Stable, well-separated colours from a player id.
fn player_tint(id: u32) -> Color {
    // Kept close to white: the eyeball should still read as an eyeball, the
    // tint is only there to tell two of them apart at a glance.
    const TINTS: [(f32, f32, f32); 6] = [
        (1.0, 1.0, 1.0),
        (1.0, 0.94, 0.90),
        (0.91, 1.0, 0.95),
        (0.92, 0.96, 1.0),
        (1.0, 0.99, 0.89),
        (1.0, 0.93, 0.98),
    ];
    let (r, g, b) = TINTS[id as usize % TINTS.len()];
    Color::new(r, g, b, 1.0)
}

fn draw_weapon(assets: &Assets, width: f32, height: f32, walk: f32, recoil: f32, flash: f32) {
    // Bottom right and fairly small: the corridor ahead is what matters, and a
    // centred viewmodel hides exactly where opponents appear.
    let scale = height * 0.32 / assets.gun.height();
    let w = assets.gun.width() * scale;
    let h = assets.gun.height() * scale;
    let bob_x = walk.sin() * 8.0;
    let bob_y = (walk * 2.0).cos() * 5.0;
    let x = width - w * 0.86 + bob_x;
    let y = height - h + bob_y + recoil * 22.0;

    if flash > 0.0 {
        // A short flare at the muzzle, plus a wash over the scene.
        let muzzle = vec2(x + w * 0.42, y + h * 0.06);
        draw_circle(muzzle.x, muzzle.y, 34.0, Color::new(1.0, 0.85, 0.35, 0.85));
        draw_circle(muzzle.x, muzzle.y, 18.0, Color::new(1.0, 1.0, 0.8, 0.95));
        draw_rectangle(0.0, 0.0, width, height, Color::new(1.0, 0.9, 0.5, 0.06));
    }
    draw_texture_ex(
        &assets.gun,
        x,
        y,
        WHITE,
        DrawTextureParams {
            dest_size: Some(vec2(w, h)),
            ..Default::default()
        },
    );
}

fn draw_crosshair(width: f32, height: f32, on_target: bool) {
    let color = if on_target { RED } else { WHITE };
    let (cx, cy) = (width / 2.0, height / 2.0);
    for (dx, dy) in [(1.0f32, 0.0f32), (0.0, 1.0)] {
        draw_line(
            cx - dx * 11.0,
            cy - dy * 11.0,
            cx - dx * 4.0,
            cy - dy * 4.0,
            2.0,
            color,
        );
        draw_line(
            cx + dx * 4.0,
            cy + dy * 4.0,
            cx + dx * 11.0,
            cy + dy * 11.0,
            2.0,
            color,
        );
    }
    if on_target {
        draw_circle_lines(cx, cy, 16.0, 1.5, Color::new(1.0, 0.2, 0.2, 0.7));
    }
}

/// Minimap: the whole maze, our position and the other players.
fn draw_minimap(maze: &Maze, me: &Me, players: &[PlayerState], my_id: u32) {
    let scale = (220.0 / maze.width as f32).min(220.0 / maze.height as f32);
    let (left, top) = (12.0, 12.0);
    let (w, h) = (maze.width as f32 * scale, maze.height as f32 * scale);

    draw_rectangle(left - 5.0, top - 5.0, w + 10.0, h + 10.0, Color::new(0.0, 0.0, 0.0, 0.7));
    draw_rectangle_lines(
        left - 5.0,
        top - 5.0,
        w + 10.0,
        h + 10.0,
        2.0,
        Color::new(0.45, 0.85, 0.55, 0.8),
    );
    for y in 0..maze.height {
        for x in 0..maze.width {
            if maze.is_wall(x as i32, y as i32) {
                draw_rectangle(
                    left + x as f32 * scale,
                    top + y as f32 * scale,
                    scale,
                    scale,
                    Color::new(0.7, 0.75, 0.85, 0.9),
                );
            }
        }
    }
    for player in players {
        if player.id == my_id {
            continue;
        }
        draw_circle(left + player.x * scale, top + player.y * scale, scale * 0.3, RED);
    }
    // Us: a dot, our heading, and the field of view we actually see.
    let (mx, my_) = (left + me.x * scale, top + me.y * scale);
    for edge in [-FOV / 2.0, FOV / 2.0] {
        draw_line(
            mx,
            my_,
            mx + (me.angle + edge).cos() * scale * 2.2,
            my_ + (me.angle + edge).sin() * scale * 2.2,
            1.0,
            Color::new(0.4, 1.0, 0.5, 0.45),
        );
    }
    draw_circle(mx, my_, scale * 0.35, GREEN);
    draw_line(
        mx,
        my_,
        mx + me.angle.cos() * scale * 1.3,
        my_ + me.angle.sin() * scale * 1.3,
        2.0,
        GREEN,
    );
}

fn draw_hud(players: &[PlayerState], my_id: u32, health: i32, level: u32, mouse_look: bool) {
    let width = screen_width();
    let height = screen_height();

    // Frame rate (required by the subject).
    let fps = get_fps();
    let color = if fps >= 50 { GREEN } else { ORANGE };
    draw_text(format!("FPS: {fps}"), width - 132.0, 30.0, 28.0, color);
    // The server sends level 0 when it is running a maze made in the editor.
    let where_we_are = if level == 0 {
        "custom maze".to_string()
    } else {
        format!("level {level}")
    };
    draw_text(where_we_are, width - 132.0, 58.0, 22.0, LIGHTGRAY);

    let score = players.iter().find(|p| p.id == my_id).map_or(0, |p| p.score);
    draw_rectangle(0.0, height - 44.0, width, 44.0, Color::new(0.0, 0.0, 0.0, 0.62));

    // Health bar, because a bare number is hard to read mid-fight.
    let bar = 190.0f32;
    draw_rectangle(12.0, height - 32.0, bar, 20.0, Color::new(0.2, 0.05, 0.05, 0.9));
    draw_rectangle(
        12.0,
        height - 32.0,
        bar * (health.max(0) as f32 / 100.0),
        20.0,
        Color::new(0.85, 0.25, 0.25, 0.95),
    );
    draw_text(format!("{health} HP"), 20.0, height - 16.0, 20.0, WHITE);
    draw_text(
        format!("score: {score}    players online: {}", players.len()),
        222.0,
        height - 16.0,
        22.0,
        WHITE,
    );
    draw_text(
        if mouse_look {
            "TAB scores   ESC free the mouse"
        } else {
            "TAB scores   click to aim again"
        },
        width - 330.0,
        height - 16.0,
        20.0,
        GRAY,
    );
}

fn draw_scoreboard(players: &[PlayerState], my_id: u32, width: f32, height: f32) {
    let mut ranked: Vec<&PlayerState> = players.iter().collect();
    ranked.sort_by(|a, b| b.score.cmp(&a.score).then(a.name.cmp(&b.name)));

    let panel_w = 440.0f32;
    let panel_h = 72.0 + ranked.len() as f32 * 30.0;
    let (left, top) = ((width - panel_w) / 2.0, (height - panel_h) / 2.0);
    draw_rectangle(left, top, panel_w, panel_h, Color::new(0.0, 0.0, 0.0, 0.85));
    draw_rectangle_lines(left, top, panel_w, panel_h, 2.0, Color::new(0.5, 0.9, 0.6, 0.9));
    draw_text("SCOREBOARD", left + 18.0, top + 34.0, 30.0, GREEN);
    draw_text("frags", left + panel_w - 90.0, top + 34.0, 22.0, LIGHTGRAY);

    for (index, player) in ranked.iter().enumerate() {
        let y = top + 68.0 + index as f32 * 30.0;
        let color = if player.id == my_id { GOLD } else { WHITE };
        draw_text(
            format!("{}. {}", index + 1, player.name),
            left + 18.0,
            y,
            24.0,
            color,
        );
        draw_text(player.score.to_string(), left + panel_w - 80.0, y, 24.0, color);
    }
}
