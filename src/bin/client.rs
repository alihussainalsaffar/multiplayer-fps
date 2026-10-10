//! The game client: asks for the server and a name, then opens the game window.
//!
//! Run it with `cargo run --release` and answer the two questions.

use std::io::{self, Write};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use macroquad::prelude::*;
use maze_wars::maze::Maze;
use maze_wars::protocol::{ClientMsg, PlayerState, ServerMsg, PORT};

const MOVE_SPEED: f32 = 3.0; // cells per second
const TURN_SPEED: f32 = 2.5; // radians per second, with the arrow keys
const MOUSE_SPEED: f32 = 2.6;
const SEND_EVERY: Duration = Duration::from_millis(33); // about 30 times a second
/// The game draws exactly this many frames per second (the subject asks for more than 50).
const TARGET_FPS: f64 = 60.0;

fn main() {
    let mut address = ask("Enter IP Address: ");
    if address.is_empty() {
        address = "127.0.0.1".to_string();
    }
    if !address.contains(':') {
        address = format!("{address}:{PORT}");
    }
    // Spaces, commas and semicolons would break the messages.
    let name: String = ask("Enter Name: ").chars().map(|c| if c.is_whitespace() || c == ',' || c == ';' { '_' } else { c }).collect();
    let name = if name.is_empty() { "player".to_string() } else { name };
    println!("Starting...");

    let (socket, my_id, level) = match connect(&address, &name) {
        Ok(joined) => joined,
        Err(error) => {
            eprintln!("cannot join {address}: {error}");
            std::process::exit(1);
        }
    };
    println!("connected as {name} (id {my_id}), level {level}");

    let config = Conf {
        window_title: format!("Maze Wars - {name}"),
        window_width: 1280,
        window_height: 720,
        // No vsync: our own frame limiter keeps the frame rate steady at TARGET_FPS.
        platform: miniquad::conf::Platform { swap_interval: Some(0), ..Default::default() },
        ..Default::default()
    };
    macroquad::Window::from_config(config, game(socket, my_id, level));
}

/// Print a question and read one line from the console.
fn ask(question: &str) -> String {
    print!("{question}");
    io::stdout().flush().ok();
    let mut line = String::new();
    io::stdin().read_line(&mut line).ok();
    line.trim().to_string()
}

/// Send JOIN until the server answers WELCOME (or FULL).
fn connect(address: &str, name: &str) -> Result<(UdpSocket, u32, u32), String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket.connect(address).map_err(|e| e.to_string())?;
    socket.set_read_timeout(Some(Duration::from_millis(500))).map_err(|e| e.to_string())?;
    let join = ClientMsg::Join { name: name.to_string() }.encode();
    let mut buffer = [0u8; 4096];
    for _attempt in 0..10 {
        socket.send(join.as_bytes()).map_err(|e| e.to_string())?;
        if let Ok(length) = socket.recv(&mut buffer) {
            match ServerMsg::decode(&String::from_utf8_lossy(&buffer[..length])) {
                Some(ServerMsg::Welcome { id, level }) => {
                    socket.set_nonblocking(true).map_err(|e| e.to_string())?;
                    return Ok((socket, id, level));
                }
                Some(ServerMsg::Full) => return Err("the server is full".to_string()),
                _ => {}
            }
        }
    }
    Err("no answer from the server".to_string())
}

/// Where this player is and which way they look.
struct Me {
    x: f32,
    y: f32,
    yaw: f32,
    /// Which life we are on; when the server's number changes, we were shot.
    life: u32,
}

async fn game(socket: UdpSocket, my_id: u32, level: u32) {
    let maze = Maze::level(level);
    let mut me = Me { x: 1.5, y: 1.5, yaw: 0.0, life: 0 };
    let mut players: Vec<PlayerState> = Vec::new();
    let mut messages: Vec<(String, f64)> = Vec::new();
    let mut last_send = Instant::now();
    let mut mouse_grabbed = true;
    let frame_time = Duration::from_secs_f64(1.0 / TARGET_FPS);
    let mut next_deadline = Instant::now() + frame_time;
    let (mut frames, mut counted_since, mut fps) = (0, Instant::now(), 0.0);
    set_cursor_grab(true);
    show_mouse(false);

    loop {
        let dt = get_frame_time().min(0.1);

        // 1. Read what the server sent.
        let mut buffer = [0u8; 8192];
        while let Ok(length) = socket.recv(&mut buffer) {
            match ServerMsg::decode(&String::from_utf8_lossy(&buffer[..length])) {
                Some(ServerMsg::State(list)) => {
                    if let Some(mine) = list.iter().find(|p| p.id == my_id) {
                        // A new life means the server moved us to a new place.
                        if mine.life != me.life {
                            (me.x, me.y, me.yaw, me.life) = (mine.x, mine.y, mine.yaw, mine.life);
                        }
                    }
                    players = list;
                }
                Some(ServerMsg::Kill { shooter, victim }) => {
                    let name = |id: u32| players.iter().find(|p| p.id == id).map_or("?".to_string(), |p| p.name.clone());
                    messages.push((format!("{} shot {}", name(shooter), name(victim)), get_time()));
                }
                _ => {}
            }
        }

        // 2. Turn and move. Each axis on its own, so walls let you slide along them.
        if is_key_pressed(KeyCode::Escape) {
            mouse_grabbed = !mouse_grabbed;
            set_cursor_grab(mouse_grabbed);
            show_mouse(!mouse_grabbed);
        }
        if is_key_down(KeyCode::Left) {
            me.yaw -= TURN_SPEED * dt;
        }
        if is_key_down(KeyCode::Right) {
            me.yaw += TURN_SPEED * dt;
        }
        if mouse_grabbed {
            me.yaw -= mouse_delta_position().x * MOUSE_SPEED;
        }
        let forward = vec2(me.yaw.cos(), me.yaw.sin());
        let right = vec2(-me.yaw.sin(), me.yaw.cos());
        let mut step = Vec2::ZERO;
        if is_key_down(KeyCode::W) || is_key_down(KeyCode::Up) {
            step += forward;
        }
        if is_key_down(KeyCode::S) || is_key_down(KeyCode::Down) {
            step -= forward;
        }
        if is_key_down(KeyCode::D) {
            step += right;
        }
        if is_key_down(KeyCode::A) {
            step -= right;
        }
        let step = step.normalize_or_zero() * MOVE_SPEED * dt;
        if maze.is_free(me.x + step.x, me.y) {
            me.x += step.x;
        }
        if maze.is_free(me.x, me.y + step.y) {
            me.y += step.y;
        }

        // 3. Tell the server: shots right away, the position about 30 times a second.
        if is_key_pressed(KeyCode::Space) || is_mouse_button_pressed(MouseButton::Left) {
            let _ = socket.send(ClientMsg::Shoot.encode().as_bytes());
        }
        if last_send.elapsed() >= SEND_EVERY {
            last_send = Instant::now();
            let pos = ClientMsg::Pos { x: me.x, y: me.y, yaw: me.yaw, life: me.life };
            let _ = socket.send(pos.encode().as_bytes());
        }

        // 4. Draw the world, then the screen on top of it.
        draw_world(&maze, &me, &players, my_id);
        draw_minimap(&maze, &me, &players, my_id);
        draw_hud(fps, &players, &mut messages);

        // 5. Keep the frame rate steady: wait until this frame's time is up.
        //    Sleep most of the wait, then spin the last millisecond for accuracy.
        while Instant::now() + Duration::from_millis(2) < next_deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        while Instant::now() < next_deadline {
            std::hint::spin_loop();
        }
        next_deadline += frame_time;
        if Instant::now() > next_deadline {
            next_deadline = Instant::now() + frame_time; // we fell behind: start again from now
        }
        // The frame rate shown is the average over the last half second.
        frames += 1;
        if counted_since.elapsed() >= Duration::from_millis(500) {
            fps = frames as f64 / counted_since.elapsed().as_secs_f64();
            (frames, counted_since) = (0, Instant::now());
        }

        next_frame().await;
    }
}

/// The 3D view: walls as boxes, other players as floating eyeballs.
fn draw_world(maze: &Maze, me: &Me, players: &[PlayerState], my_id: u32) {
    clear_background(Color::new(0.02, 0.02, 0.05, 1.0));
    let eye = vec3(me.x, 0.5, me.y);
    set_camera(&Camera3D {
        position: eye,
        target: eye + vec3(me.yaw.cos(), 0.0, me.yaw.sin()),
        up: vec3(0.0, 1.0, 0.0),
        fovy: 70f32.to_radians(),
        ..Default::default()
    });

    // The floor, then every wall face that touches floor. East-west faces are
    // lighter than north-south ones, so corners are easy to see; dark edges
    // give the line-drawing look of the 1974 game.
    let (w, h) = (maze.width as f32, maze.height as f32);
    draw_plane(vec3(w / 2.0, 0.0, h / 2.0), vec2(w / 2.0, h / 2.0), None, Color::new(0.15, 0.15, 0.18, 1.0));
    let light = Color::new(0.80, 0.82, 0.86, 1.0);
    let dark = Color::new(0.58, 0.60, 0.66, 1.0);
    let up = vec3(0.0, 1.0, 0.0);
    for y in 0..maze.height as i32 {
        for x in 0..maze.width as i32 {
            if !maze.is_wall(x, y) {
                continue;
            }
            let (fx, fy) = (x as f32, y as f32);
            if !maze.is_wall(x - 1, y) {
                draw_affine_parallelogram(vec3(fx, 0.0, fy), vec3(0.0, 0.0, 1.0), up, None, light);
            }
            if !maze.is_wall(x + 1, y) {
                draw_affine_parallelogram(vec3(fx + 1.0, 0.0, fy), vec3(0.0, 0.0, 1.0), up, None, light);
            }
            if !maze.is_wall(x, y - 1) {
                draw_affine_parallelogram(vec3(fx, 0.0, fy), vec3(1.0, 0.0, 0.0), up, None, dark);
            }
            if !maze.is_wall(x, y + 1) {
                draw_affine_parallelogram(vec3(fx, 0.0, fy + 1.0), vec3(1.0, 0.0, 0.0), up, None, dark);
            }
            draw_cube_wires(vec3(fx + 0.5, 0.5, fy + 0.5), vec3(1.0, 1.0, 1.0), Color::new(0.1, 0.1, 0.15, 1.0));
        }
    }

    // Everyone else: a white eyeball that looks where the player looks.
    for p in players.iter().filter(|p| p.id != my_id) {
        let centre = vec3(p.x, 0.5, p.y);
        let look = vec3(p.yaw.cos(), 0.0, p.yaw.sin());
        draw_sphere(centre, 0.25, None, WHITE);
        draw_sphere(centre + look * 0.2, 0.1, None, Color::new(0.1, 0.2, 0.6, 1.0));
        draw_sphere(centre + look * 0.27, 0.05, None, BLACK);
    }
}

/// The whole maze from above, with you (green, with your direction) and everyone else (red).
fn draw_minimap(maze: &Maze, me: &Me, players: &[PlayerState], my_id: u32) {
    set_default_camera();
    let cell = (200.0 / maze.width.max(maze.height) as f32).floor();
    let (left, top) = (10.0, 10.0);
    draw_rectangle(left - 4.0, top - 4.0, cell * maze.width as f32 + 8.0, cell * maze.height as f32 + 8.0, Color::new(0.0, 0.0, 0.0, 0.7));
    for y in 0..maze.height as i32 {
        for x in 0..maze.width as i32 {
            if maze.is_wall(x, y) {
                draw_rectangle(left + x as f32 * cell, top + y as f32 * cell, cell, cell, GRAY);
            }
        }
    }
    for p in players.iter().filter(|p| p.id != my_id) {
        draw_circle(left + p.x * cell, top + p.y * cell, cell * 0.35, RED);
    }
    let (mx, my) = (left + me.x * cell, top + me.y * cell);
    draw_line(mx, my, mx + me.yaw.cos() * cell * 1.5, my + me.yaw.sin() * cell * 1.5, 2.0, GREEN);
    draw_circle(mx, my, cell * 0.4, GREEN);
}

/// Frame rate, scores, the crosshair and who shot whom.
fn draw_hud(fps: f64, players: &[PlayerState], messages: &mut Vec<(String, f64)>) {
    let (w, h) = (screen_width(), screen_height());
    draw_text(format!("FPS: {fps:.0}"), w - 130.0, 30.0, 30.0, YELLOW);
    for (i, p) in players.iter().enumerate() {
        draw_text(format!("{}: {}", p.name, p.score), w - 200.0, 65.0 + i as f32 * 24.0, 24.0, WHITE);
    }
    draw_line(w / 2.0 - 10.0, h / 2.0, w / 2.0 + 10.0, h / 2.0, 2.0, WHITE);
    draw_line(w / 2.0, h / 2.0 - 10.0, w / 2.0, h / 2.0 + 10.0, 2.0, WHITE);
    messages.retain(|(_, at)| get_time() - at < 4.0);
    for (i, (text, _)) in messages.iter().enumerate() {
        draw_text(text, 20.0, h - 30.0 - i as f32 * 26.0, 26.0, ORANGE);
    }
    draw_text("WASD move, mouse/arrows turn, Space shoot, Esc mouse", 20.0, h - 8.0, 18.0, GRAY);
}
