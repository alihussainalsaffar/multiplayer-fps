//! Game client: asks for the server address and a username on the console,
//! then opens the graphical interface (raycasting renderer, minimap and
//! frame-rate display).

use std::io::{self, Write as _};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use macroquad::prelude::*;

use mfps::maze::Maze;
use mfps::protocol::*;

const FOV: f32 = std::f32::consts::FRAC_PI_3; // 60 degrees
const MOVE_SPEED: f32 = 3.2; // tiles per second
const TURN_SPEED: f32 = 2.6; // radians per second
const PLAYER_RADIUS: f32 = 0.22;
const COLUMN_WIDTH: f32 = 2.0;
const POSITION_RATE: Duration = Duration::from_millis(50);

fn main() {
    // The console part happens before the window opens.
    let address = prompt("Enter IP Address: ");
    let address = if address.is_empty() {
        format!("127.0.0.1:{DEFAULT_PORT}")
    } else if address.contains(':') {
        address
    } else {
        format!("{address}:{DEFAULT_PORT}")
    };
    let name = {
        let name = prompt("Enter Name: ");
        if name.is_empty() {
            "player".to_string()
        } else {
            name.replace([' ', ':', ';'], "_")
        }
    };
    println!("Starting...");

    let connection = match connect(&address, &name) {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("cannot join {address}: {error}");
            std::process::exit(1);
        }
    };
    println!(
        "connected as {} (id {}), level {}",
        name, connection.my_id, connection.level
    );

    macroquad::Window::from_config(
        Conf {
            window_title: format!("maze wars - {name}"),
            window_width: 1024,
            window_height: 768,
            window_resizable: false,
            ..Default::default()
        },
        game(connection),
    );
}

fn prompt(text: &str) -> String {
    print!("{text}");
    io::stdout().flush().ok();
    let mut line = String::new();
    io::stdin().read_line(&mut line).ok();
    line.trim().to_string()
}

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

struct Me {
    x: f32,
    y: f32,
    angle: f32,
}

async fn game(connection: Connection) {
    let Connection {
        socket,
        my_id,
        maze,
        ..
    } = connection;

    // Everyone the server knows about, including ourselves.
    let mut players: Vec<PlayerState> = Vec::new();
    let mut me = Me {
        x: 1.5,
        y: 1.5,
        angle: 0.0,
    };
    let mut spawned = false;
    let mut last_health = 100;
    let mut hit_flash = 0.0f32;
    let mut last_position_sent = Instant::now();
    let mut buffer = [0u8; 65536];
    let mut zbuffer: Vec<f32> = Vec::new();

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
                    }
                    if mine.health > last_health {
                        // Back to full health: we were eliminated, respawn.
                        me.x = mine.x;
                        me.y = mine.y;
                    } else if mine.health < last_health {
                        hit_flash = 0.35;
                    }
                    last_health = mine.health;
                }
                players = state;
            }
        }

        // ----------------------------------------------------------- input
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
        slide(&maze, &mut me, vx, vy);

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

        // Ceiling and floor.
        draw_rectangle(0.0, 0.0, width, height / 2.0, Color::new(0.13, 0.14, 0.18, 1.0));
        draw_rectangle(
            0.0,
            height / 2.0,
            width,
            height / 2.0,
            Color::new(0.09, 0.09, 0.10, 1.0),
        );

        // Walls, one vertical stripe per column (DDA raycasting).
        let columns = (width / COLUMN_WIDTH) as usize;
        zbuffer.clear();
        zbuffer.resize(columns, f32::INFINITY);
        for column in 0..columns {
            let ray_angle = me.angle + ((column as f32 + 0.5) / columns as f32 - 0.5) * FOV;
            let distance = cast_ray(&maze, me.x, me.y, ray_angle);
            // Remove the fisheye effect.
            let corrected = distance * (ray_angle - me.angle).cos();
            zbuffer[column] = corrected;

            let wall_height = (height / corrected).min(height * 3.0);
            let shade = (1.0 / (1.0 + corrected * corrected * 0.06)).clamp(0.12, 1.0);
            let color = Color::new(0.55 * shade, 0.62 * shade, 0.75 * shade, 1.0);
            draw_rectangle(
                column as f32 * COLUMN_WIDTH,
                (height - wall_height) / 2.0,
                COLUMN_WIDTH,
                wall_height,
                color,
            );
        }

        // Other players, drawn back to front as maze-wars style eyeballs.
        let mut target: Option<(u32, f32)> = None; // (id, distance) under the crosshair
        let mut order: Vec<&PlayerState> = players.iter().filter(|p| p.id != my_id).collect();
        order.sort_by(|a, b| {
            let da = (a.x - me.x).powi(2) + (a.y - me.y).powi(2);
            let db = (b.x - me.x).powi(2) + (b.y - me.y).powi(2);
            db.partial_cmp(&da).unwrap()
        });
        for player in order {
            let dx = player.x - me.x;
            let dy = player.y - me.y;
            let distance = (dx * dx + dy * dy).sqrt().max(0.001);
            let mut relative = (dy.atan2(dx) - me.angle).rem_euclid(std::f32::consts::TAU);
            if relative > std::f32::consts::PI {
                relative -= std::f32::consts::TAU;
            }
            if relative.abs() > FOV / 2.0 + 0.3 {
                continue;
            }
            let screen_x = (0.5 + relative / FOV) * width;
            let column = ((screen_x / COLUMN_WIDTH) as usize).min(columns - 1);
            if zbuffer[column] < distance - 0.15 {
                continue; // behind a wall
            }

            let size = (height / distance) * 0.35;
            let eye_y = height / 2.0;
            draw_circle(screen_x, eye_y, size, Color::new(0.95, 0.95, 0.92, 1.0));
            draw_circle(
                screen_x + size * 0.25 * (player.angle - me.angle).cos(),
                eye_y,
                size * 0.55,
                Color::new(0.25, 0.45, 0.8, 1.0),
            );
            draw_circle(screen_x + size * 0.2, eye_y, size * 0.28, BLACK);
            let label = format!("{} ({})", player.name, player.health);
            let text = measure_text(&label, None, 20, 1.0);
            draw_text(
                &label,
                screen_x - text.width / 2.0,
                eye_y - size - 8.0,
                20.0,
                WHITE,
            );

            // Is this player under the crosshair and closer than the rest?
            if relative.abs() < (0.06 / distance.sqrt()).max(0.03)
                && target.map_or(true, |(_, d)| distance < d)
            {
                target = Some((player.id, distance));
            }
        }

        // Shooting.
        if is_key_pressed(KeyCode::Space) || is_mouse_button_pressed(MouseButton::Left) {
            if let Some((victim, _)) = target {
                let _ = socket.send(ClientMessage::Shoot { victim }.encode().as_bytes());
            }
        }

        // Crosshair (highlighted over a target).
        let crosshair = if target.is_some() { RED } else { WHITE };
        draw_line(
            width / 2.0 - 9.0,
            height / 2.0,
            width / 2.0 + 9.0,
            height / 2.0,
            2.0,
            crosshair,
        );
        draw_line(
            width / 2.0,
            height / 2.0 - 9.0,
            width / 2.0,
            height / 2.0 + 9.0,
            2.0,
            crosshair,
        );

        // Hit feedback.
        if hit_flash > 0.0 {
            hit_flash -= dt;
            draw_rectangle(0.0, 0.0, width, height, Color::new(0.8, 0.1, 0.1, hit_flash));
        }

        draw_minimap(&maze, &me, &players, my_id);
        draw_hud(&players, my_id, last_health);

        next_frame().await;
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

/// Classic DDA grid traversal; returns the distance to the first wall.
fn cast_ray(maze: &Maze, ox: f32, oy: f32, angle: f32) -> f32 {
    let (dir_y, dir_x) = angle.sin_cos();
    let mut map_x = ox as i32;
    let mut map_y = oy as i32;

    let delta_x = if dir_x == 0.0 { f32::MAX } else { (1.0 / dir_x).abs() };
    let delta_y = if dir_y == 0.0 { f32::MAX } else { (1.0 / dir_y).abs() };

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
            return if side == 0 {
                side_x - delta_x
            } else {
                side_y - delta_y
            };
        }
    }
    f32::MAX
}

/// Minimap: the whole maze, our position and the other players.
fn draw_minimap(maze: &Maze, me: &Me, players: &[PlayerState], my_id: u32) {
    let scale = (220.0 / maze.width as f32).min(220.0 / maze.height as f32);
    let (left, top) = (12.0, 12.0);

    draw_rectangle(
        left - 4.0,
        top - 4.0,
        maze.width as f32 * scale + 8.0,
        maze.height as f32 * scale + 8.0,
        Color::new(0.0, 0.0, 0.0, 0.65),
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
        draw_circle(
            left + player.x * scale,
            top + player.y * scale,
            scale * 0.3,
            RED,
        );
    }
    // Us: a dot plus a small facing line.
    let (mx, my_) = (left + me.x * scale, top + me.y * scale);
    draw_circle(mx, my_, scale * 0.35, GREEN);
    draw_line(
        mx,
        my_,
        mx + me.angle.cos() * scale,
        my_ + me.angle.sin() * scale,
        2.0,
        GREEN,
    );
}

fn draw_hud(players: &[PlayerState], my_id: u32, health: i32) {
    let width = screen_width();
    let height = screen_height();

    // Frame rate (required by the subject).
    draw_text(&format!("FPS: {}", get_fps()), width - 110.0, 26.0, 26.0, GREEN);

    let me = players.iter().find(|p| p.id == my_id);
    let score = me.map_or(0, |p| p.score);
    draw_rectangle(0.0, height - 34.0, width, 34.0, Color::new(0.0, 0.0, 0.0, 0.6));
    draw_text(
        &format!(
            "health: {health}    score: {score}    players online: {}",
            players.len()
        ),
        12.0,
        height - 11.0,
        24.0,
        WHITE,
    );
}
