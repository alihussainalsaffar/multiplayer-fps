//! Game client: asks for the server address and a username (on the console by
//! default, or on a graphical launcher with `--gui`), then opens the game
//! window: a real 3D renderer, a minimap and a frame-rate display.
//!
//! The world is drawn as actual geometry through macroquad's `Camera3D`, so
//! the depth buffer sorts walls against players for free and opponents are
//! spheres you can walk around rather than flat sprites.

use std::io::{self, Write as _};
use std::net::UdpSocket;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use macroquad::audio::{play_sound_once, Sound};
use macroquad::models::Mesh;
use macroquad::prelude::*;

use mfps::assets::Assets;
use mfps::hosts::History;
use mfps::launcher;
use mfps::maze::Maze;
use mfps::mesh3d::{self, Model, EYE_HEIGHT};
use mfps::protocol::*;

#[path = "client/main_menu.rs"]
mod main_menu;

const FOV_Y: f32 = 1.05; // vertical field of view, radians
const MOVE_SPEED: f32 = 3.2; // tiles per second
const TURN_SPEED: f32 = 2.6; // radians per second
const MOUSE_SENSITIVITY: f32 = 2.6;
const PITCH_LIMIT: f32 = 0.9;
const PLAYER_RADIUS: f32 = 0.22;
/// The eyeball's radius in world units, used for drawing and for aiming.
const EYE_RADIUS: f32 = 0.22;
const POSITION_RATE: Duration = Duration::from_millis(50);
const BANNER_TIME: f32 = 2.0;

/// The weapon sits closer to the camera than a wall can ever be: collision
/// keeps the player's centre at least PLAYER_RADIUS from any wall face, so a
/// muzzle inside that radius never pokes through one.
const GUN_SCALE: f32 = 0.26;
const GUN_FORWARD: f32 = 0.035;
const GUN_RIGHT: f32 = 0.055;
const GUN_DOWN: f32 = 0.045;

fn main() {
    let gui = parse_args();
    let mut history = History::load();
    let fps_cap = main_menu::FpsCap::load();

    if gui {
        // The launcher draws inside the game window, so it opens straight away.
        macroquad::Window::from_config(window_conf("maze wars"), gui_session(history, fps_cap));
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
        game(connection, fps_cap),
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

/// Vsync is off so the selectable 60/120 FPS cap is independent of monitor
/// refresh rate. The cap is an upper limit; slower hardware may deliver less.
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

/// The `--gui` path: main menu, then local practice or multiplayer.
async fn gui_session(mut history: History, mut fps_cap: main_menu::FpsCap) {
    let mut level = 1;
    let mut bots = 5;
    loop {
        match main_menu::run(&mut level, &mut bots, &mut fps_cap).await {
            main_menu::Choice::Quit => return,
            main_menu::Choice::Solo { level } => {
                start_local_game(level, 0, fps_cap).await;
            }
            main_menu::Choice::Bots { level, count } => {
                start_local_game(level, count, fps_cap).await;
            }
            main_menu::Choice::Multiplayer => {
                let Some(launch) = launcher::run(&mut history).await else {
                    continue;
                };
                status_screen(&format!("connecting to {} ...", launch.address)).await;
                match connect(&launch.address, &launch.name) {
                    Ok(connection) => game(connection, fps_cap).await,
                    Err(error) => {
                        message_screen(&format!("cannot join {}", launch.address), &error).await
                    }
                }
            }
        }
    }
}

async fn start_local_game(level: u32, bots: usize, fps_cap: main_menu::FpsCap) {
    status_screen("starting your match ...").await;
    match LocalServer::start(level, bots) {
        Ok(mut server) => {
            status_screen("connecting to your match ...").await;
            match connect(&server.address, "player") {
                Ok(connection) => game(connection, fps_cap).await,
                Err(error) => message_screen("cannot join the local match", &error).await,
            }
            if let Err(error) = server.stop() {
                message_screen("could not stop the local server", &error).await;
            }
        }
        Err(error) => message_screen("cannot start the local match", &error).await,
    }
}

async fn status_screen(text: &str) {
    clear_background(Color::new(0.05, 0.06, 0.09, 1.0));
    let size = measure_text(text, None, 30, 1.0);
    draw_text(
        text,
        (screen_width() - size.width) / 2.0,
        screen_height() / 2.0,
        30.0,
        WHITE,
    );
    next_frame().await;
}

struct LocalServer {
    child: Child,
    address: String,
}

impl LocalServer {
    fn start(level: u32, bots: usize) -> Result<Self, String> {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let server_name = if cfg!(windows) {
            "server.exe"
        } else {
            "server"
        };
        let server_path = executable
            .parent()
            .ok_or_else(|| "the client executable has no parent folder".to_string())?
            .join(server_name);
        if !server_path.is_file() {
            return Err(format!(
                "{} is missing; rebuild the client and server",
                server_path.display()
            ));
        }

        let port = UdpSocket::bind("127.0.0.1:0")
            .and_then(|socket| socket.local_addr())
            .map_err(|error| format!("cannot find a free local port: {error}"))?
            .port();
        let mut command = Command::new(&server_path);
        command
            .args([
                "--level",
                &level.to_string(),
                "--port",
                &port.to_string(),
                "--bots",
                &bots.to_string(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("cannot start {}: {error}", server_path.display()))?;

        let deadline = Instant::now() + Duration::from_millis(400);
        while Instant::now() < deadline {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return Err(format!("the local server stopped immediately ({status})"));
                }
                Ok(None) => {}
                Err(error) => {
                    let mut message = format!("cannot check the local server: {error}");
                    if let Err(cleanup_error) = child.kill() {
                        message.push_str(&format!("; could not stop it: {cleanup_error}"));
                    }
                    if let Err(cleanup_error) = child.wait() {
                        message.push_str(&format!("; could not wait for it: {cleanup_error}"));
                    }
                    return Err(message);
                }
            }
            std::thread::sleep(Duration::from_millis(40));
        }

        Ok(Self {
            child,
            address: format!("127.0.0.1:{port}"),
        })
    }

    fn stop(&mut self) -> Result<(), String> {
        match self.child.try_wait() {
            Ok(Some(_)) => Ok(()),
            Ok(None) => {
                self.child
                    .kill()
                    .map_err(|error| format!("could not stop local server: {error}"))?;
                self.child
                    .wait()
                    .map(|_| ())
                    .map_err(|error| format!("could not wait for local server: {error}"))
            }
            Err(error) => Err(format!("could not check local server status: {error}")),
        }
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("{error}");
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
    pitch: f32,
}

impl Me {
    /// Where the camera sits, at eye height above our map position.
    fn eye(&self) -> Vec3 {
        vec3(self.x, EYE_HEIGHT, self.y)
    }

    /// The unit vector we are looking along, pitch included.
    fn look(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.angle.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        vec3(cos_yaw * cos_pitch, sin_pitch, sin_yaw * cos_pitch)
    }
}

async fn game(connection: Connection, fps_cap: main_menu::FpsCap) {
    let Connection {
        socket,
        my_id,
        level,
        maze,
    } = connection;
    let assets = Assets::load().await;

    // macroquad batches into a 10k-vertex buffer by default and silently
    // truncates anything bigger, which quietly ate half of the maze. One
    // 16-bit index space is the most a single mesh can hold, so size the
    // buffer for exactly that and nothing can be dropped again.
    gl_set_drawcall_buffer_capacity(u16::MAX as usize + 1, (u16::MAX as usize + 1) * 3 / 2);

    // The maze never changes, so its geometry is built once and then it is
    // three draw calls a frame no matter how big the level is.
    let mut walls = mesh3d::wall_mesh(&maze);
    walls.texture = Some(assets.wall.clone());
    let mut floor = mesh3d::floor_mesh(&maze);
    floor.texture = Some(assets.floor.clone());
    let mut ceiling = mesh3d::ceiling_mesh(&maze);
    ceiling.texture = Some(assets.ceiling.clone());

    let eye_model = mesh3d::sphere_model(14, 22);
    let gun_model = mesh3d::gun_model();
    // Every opponent goes into one batch, so all of them cost a single call.
    let mut eye_batch = Mesh {
        vertices: Vec::new(),
        indices: Vec::new(),
        texture: Some(assets.eye_sphere.clone()),
    };
    let mut gun_batch = Mesh {
        vertices: Vec::new(),
        indices: Vec::new(),
        texture: None,
    };

    // Everyone the server knows about, including ourselves.
    let mut players: Vec<PlayerState> = Vec::new();
    let mut me = Me {
        x: 1.5,
        y: 1.5,
        angle: 0.0,
        pitch: 0.0,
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

    // Mouse look is the comfortable way to aim; Escape hands the cursor back.
    let mut mouse_look = true;
    set_cursor_grab(true);
    show_mouse(false);

    loop {
        let frame_start = Instant::now();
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
            let delta = mouse_delta_position();
            me.angle -= delta.x * MOUSE_SENSITIVITY;
            me.pitch = (me.pitch + delta.y * MOUSE_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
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

        // Who is under the crosshair: a real cone test against the opponent's
        // sphere, so you have to be aiming at them rather than merely near.
        let target = aim(&maze, &me, &players, my_id);

        if (is_key_pressed(KeyCode::Space) || is_mouse_button_pressed(MouseButton::Left))
            && mouse_look {
                play(&assets.shoot);
                muzzle_flash = 0.07;
                recoil = 1.0;
                if let Some(victim) = target {
                    let _ = socket.send(ClientMessage::Shoot { victim }.encode().as_bytes());
                }
            }
        muzzle_flash = (muzzle_flash - dt).max(0.0);
        recoil = (recoil - dt * 4.0).max(0.0);

        // ---------------------------------------------------- 3D rendering
        clear_background(Color::new(0.04, 0.05, 0.07, 1.0));
        let eye = me.eye();
        set_camera(&Camera3D {
            position: eye,
            target: eye + me.look(),
            up: Vec3::Y,
            fovy: FOV_Y,
            z_near: 0.01,
            z_far: 80.0,
            ..Default::default()
        });

        draw_mesh(&floor);
        draw_mesh(&ceiling);
        draw_mesh(&walls);
        draw_players(&mut eye_batch, &eye_model, &players, my_id);
        draw_weapon(&mut gun_batch, &gun_model, &me, walk_cycle, recoil);

        // ------------------------------------------------------ 2D overlay
        set_default_camera();
        let width = screen_width();
        let height = screen_height();

        if muzzle_flash > 0.0 {
            draw_rectangle(0.0, 0.0, width, height, Color::new(1.0, 0.9, 0.5, 0.07));
        }
        draw_crosshair(width, height, target.is_some());

        if hit_flash > 0.0 {
            hit_flash -= dt;
            draw_rectangle(0.0, 0.0, width, height, Color::new(0.8, 0.1, 0.1, hit_flash));
        }

        draw_names(&me, &players, my_id, width, height);
        draw_minimap(&maze, &me, &players, my_id);
        draw_hud(&players, my_id, last_health, level, mouse_look, fps_cap);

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

        main_menu::limit_frame_rate(frame_start, fps_cap);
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

/// The nearest opponent whose sphere the view ray actually passes through,
/// and who is not hidden behind a wall.
fn aim(maze: &Maze, me: &Me, players: &[PlayerState], my_id: u32) -> Option<u32> {
    let eye = me.eye();
    let look = me.look();
    let mut best: Option<(u32, f32)> = None;

    for player in players.iter().filter(|p| p.id != my_id) {
        let to_target = vec3(player.x, EYE_HEIGHT, player.y) - eye;
        let distance = to_target.length();
        if distance < 0.001 {
            continue;
        }
        // The sphere covers this half-angle from here; inside it is a hit.
        let angular_radius = (EYE_RADIUS / distance).clamp(-1.0, 1.0).asin();
        let angle = look.dot(to_target / distance).clamp(-1.0, 1.0).acos();
        if angle > angular_radius {
            continue;
        }
        if !mfps::bot::line_of_sight(maze, (me.x, me.y), (player.x, player.y)) {
            continue;
        }
        if best.is_none_or(|(_, d)| distance < d) {
            best = Some((player.id, distance));
        }
    }
    best.map(|(id, _)| id)
}

// ------------------------------------------------------------ 3D rendering

/// Stamp every opponent into one mesh and draw it in a single call.
fn draw_players(batch: &mut Mesh, model: &Model, players: &[PlayerState], my_id: u32) {
    batch.vertices.clear();
    batch.indices.clear();

    for player in players.iter().filter(|p| p.id != my_id) {
        // The sphere's iris looks along local -Z, so this yaw turns it onto
        // the player's heading and you can see who is looking at you.
        let yaw = -player.angle - std::f32::consts::FRAC_PI_2;
        let transform = Mat4::from_scale_rotation_translation(
            Vec3::splat(EYE_RADIUS),
            Quat::from_rotation_y(yaw),
            vec3(player.x, EYE_HEIGHT, player.y),
        );
        model.append_to(batch, transform, player_tint(player.id));
    }

    if !batch.vertices.is_empty() {
        draw_mesh(batch);
    }
}

/// Stable, well-separated colours from a player id, kept close to white so an
/// eyeball still reads as an eyeball.
fn player_tint(id: u32) -> Color {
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

/// Place the weapon model in front of the camera, bobbing with the walk.
fn draw_weapon(batch: &mut Mesh, model: &Model, me: &Me, walk: f32, recoil: f32) {
    let look = me.look();
    let forward = vec3(look.x, 0.0, look.z).normalize_or_zero();
    let right = forward.cross(Vec3::Y);
    let up = Vec3::Y;

    let bob = vec2(walk.sin() * 0.006, (walk * 2.0).cos() * 0.004);
    let origin = me.eye()
        + forward * (GUN_FORWARD - recoil * 0.02)
        + right * (GUN_RIGHT + bob.x)
        - up * (GUN_DOWN - bob.y - recoil * 0.012);

    // Columns map the model's axes onto the camera's: it is modelled with -Z
    // forward, so local +Z becomes the camera's backward direction.
    let basis = Mat4::from_cols(
        (right * GUN_SCALE).extend(0.0),
        (up * GUN_SCALE).extend(0.0),
        (-look * GUN_SCALE).extend(0.0),
        origin.extend(1.0),
    );

    batch.vertices.clear();
    batch.indices.clear();
    model.append_to(batch, basis, WHITE);
    draw_mesh(batch);
}

// ------------------------------------------------------------- 2D overlay

/// Names and health bars float above opponents. They are drawn in screen space
/// after the 3D pass, so the world position has to be projected by hand.
fn draw_names(me: &Me, players: &[PlayerState], my_id: u32, width: f32, height: f32) {
    let eye = me.eye();
    let look = me.look();
    let right = look.cross(Vec3::Y).normalize_or_zero();
    let up = right.cross(look).normalize_or_zero();
    let tan_half = (FOV_Y / 2.0).tan();
    let aspect = width / height;

    for player in players.iter().filter(|p| p.id != my_id) {
        let to_target = vec3(player.x, EYE_HEIGHT + EYE_RADIUS * 1.6, player.y) - eye;
        let depth = to_target.dot(look);
        if !(0.25..=22.0).contains(&depth) {
            continue; // behind us, or too far to be worth the clutter
        }
        let sx = to_target.dot(right) / (depth * tan_half * aspect);
        let sy = to_target.dot(up) / (depth * tan_half);
        if sx.abs() > 1.0 || sy.abs() > 1.0 {
            continue;
        }
        let x = (sx * 0.5 + 0.5) * width;
        let y = (0.5 - sy * 0.5) * height;

        let label = format!("{} [{}]", player.name, player.health.max(0));
        let text = measure_text(&label, None, 20, 1.0);
        let bar = (90.0 / depth).clamp(28.0, 150.0);
        draw_rectangle(x - bar / 2.0, y, bar, 6.0, Color::new(0.0, 0.0, 0.0, 0.6));
        draw_rectangle(
            x - bar / 2.0,
            y,
            bar * (player.health.max(0) as f32 / 100.0),
            6.0,
            Color::new(0.9, 0.3, 0.3, 0.9),
        );
        draw_text(&label, x - text.width / 2.0, y - 6.0, 20.0, WHITE);
    }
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

/// Minimap: the whole maze, our position and the other players. Deliberately
/// still 2D - it is a map, not part of the world.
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
    let half_fov = (FOV_Y / 2.0).tan().atan() * 1.35;
    for edge in [-half_fov, half_fov] {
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

fn draw_hud(
    players: &[PlayerState],
    my_id: u32,
    health: i32,
    level: u32,
    mouse_look: bool,
    fps_cap: main_menu::FpsCap,
) {
    let width = screen_width();
    let height = screen_height();

    // Frame rate (required by the subject).
    let fps = get_fps();
    let color = if fps >= 50 { GREEN } else { ORANGE };
    let fps_text = match fps_cap {
        main_menu::FpsCap::Fps60 => format!("FPS: {fps} / 60"),
        main_menu::FpsCap::Fps120 => format!("FPS: {fps} / 120"),
        main_menu::FpsCap::Unlimited => format!("FPS: {fps}"),
    };
    let fps_width = measure_text(&fps_text, None, 28, 1.0).width;
    draw_text(&fps_text, width - fps_width - 18.0, 30.0, 28.0, color);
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
