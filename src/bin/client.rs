//! Game client: asks for the server address and a username (on the console by
//! default, or on a graphical launcher with `--gui`), then opens the game
//! window: a real 3D renderer, a minimap and a frame-rate display.
//!
//! The world is drawn as actual geometry through macroquad's `Camera3D`, so
//! the depth buffer sorts walls against players for free. Opponents and the
//! weapon are 3D models loaded from `assets/models`, and every shot spawns a
//! tracer that each player can see, not just the one who pulled the trigger.

use std::io::{self, Write as _};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use macroquad::audio::{play_sound, play_sound_once, PlaySoundParams, Sound};
use macroquad::models::Mesh;
use macroquad::prelude::*;

use mfps::assets::Assets;
use mfps::hosts::History;
use mfps::launcher;
use mfps::maze::Maze;
use mfps::mesh3d::{self, Model, EYE_HEIGHT, WALL_HEIGHT};
use mfps::obj;
use mfps::protocol::*;

const FOV_Y: f32 = 1.05; // vertical field of view, radians
const MOVE_SPEED: f32 = 3.2; // tiles per second
const TURN_SPEED: f32 = 2.6; // radians per second
const MOUSE_SENSITIVITY: f32 = 2.6;
/// Any single-frame mouse delta bigger than this is the cursor being warped
/// back to the centre by the grab, not the player moving their hand.
const MOUSE_WARP_JUMP: f32 = 0.12;
const PITCH_LIMIT: f32 = 0.9;
const PLAYER_RADIUS: f32 = 0.22;
/// The eyeball's radius in world units, used for drawing and for aiming.
const EYE_RADIUS: f32 = 0.22;
const POSITION_RATE: Duration = Duration::from_millis(50);
const BANNER_TIME: f32 = 2.0;

/// How tall an opponent stands, and how far up their gun sits.
const PLAYER_HEIGHT: f32 = 0.78;
const MUZZLE_HEIGHT: f32 = 0.55;

/// Damage is hitscan, so the tracer is pure spectacle and its speed is chosen
/// to be *seen*: at 34 tiles/s a shot at a nearby wall lived 60ms, which is
/// under two frames at 30fps and invisible to a player.
const BULLET_SPEED: f32 = 16.0;
const BULLET_LENGTH: f32 = 0.72;
/// Scaled separately from the length: at the same scale the dart is a fat
/// lozenge that fills the view on the first frame after the muzzle.
const BULLET_WIDTH: f32 = 0.12;
/// Long enough to register: a point-blank shot is all impact and no flight.
const IMPACT_TIME: f32 = 0.3;
/// Matches the server's SHOT_RANGE, so a tracer stops where damage stops.
const BULLET_RANGE: f32 = 25.0;

/// The weapon sits closer to the camera than a wall can ever be: collision
/// keeps the player's centre at least PLAYER_RADIUS from any wall face, so a
/// muzzle inside that radius never pokes through one.
const GUN_SCALE: f32 = 0.085;
const GUN_FORWARD: f32 = 0.15;
const GUN_RIGHT: f32 = 0.038;
const GUN_DOWN: f32 = 0.038;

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

/// A tracer in flight. Damage is still resolved server-side the instant the
/// shot is taken; this is purely what everyone sees.
struct Bullet {
    from: Vec3,
    dir: Vec3,
    travelled: f32,
    range: f32,
}

impl Bullet {
    /// Work out where this shot stops: the first wall, the floor or ceiling if
    /// it was fired at an angle, or the weapon's range, whichever comes first.
    fn new(maze: &Maze, from: Vec3, dir: Vec3) -> Bullet {
        let dir = dir.normalize_or_zero();
        let mut range = BULLET_RANGE;

        // The grid cast is horizontal, so convert that distance into a
        // distance along a ray that may be pitched up or down.
        let horizontal = vec2(dir.x, dir.z);
        if horizontal.length() > 1e-4 {
            let flat = horizontal.normalize();
            let wall = wall_distance(maze, vec2(from.x, from.z), flat);
            range = range.min(wall / horizontal.length());
        }
        if dir.y.abs() > 1e-4 {
            let plane = if dir.y < 0.0 { 0.0 } else { WALL_HEIGHT };
            range = range.min((plane - from.y) / dir.y);
        }

        Bullet {
            from,
            dir,
            travelled: 0.0,
            range: range.max(0.05),
        }
    }
}

/// The flash where a tracer stopped.
struct Impact {
    at: Vec3,
    age: f32,
}

/// Distance from `from` to the first wall along `dir`, by DDA over the grid.
fn wall_distance(maze: &Maze, from: Vec2, dir: Vec2) -> f32 {
    let mut cell = ivec2(from.x.floor() as i32, from.y.floor() as i32);
    let step = ivec2(
        if dir.x < 0.0 { -1 } else { 1 },
        if dir.y < 0.0 { -1 } else { 1 },
    );
    // How far along the ray one whole cell of travel costs on each axis.
    let delta = vec2(
        if dir.x == 0.0 { f32::MAX } else { (1.0 / dir.x).abs() },
        if dir.y == 0.0 { f32::MAX } else { (1.0 / dir.y).abs() },
    );
    let mut side = vec2(
        if dir.x < 0.0 {
            (from.x - cell.x as f32) * delta.x
        } else {
            (cell.x as f32 + 1.0 - from.x) * delta.x
        },
        if dir.y < 0.0 {
            (from.y - cell.y as f32) * delta.y
        } else {
            (cell.y as f32 + 1.0 - from.y) * delta.y
        },
    );

    for _ in 0..256 {
        let travelled = if side.x < side.y {
            cell.x += step.x;
            let d = side.x;
            side.x += delta.x;
            d
        } else {
            cell.y += step.y;
            let d = side.y;
            side.y += delta.y;
            d
        };
        if maze.is_wall(cell.x, cell.y) {
            return travelled;
        }
    }
    BULLET_RANGE
}

/// Where our own shots leave the weapon.
///
/// Offset well out to the right and down, onto the muzzle of the weapon we can
/// actually see. A tracer started at the eye travels straight down the view
/// axis and is just a dot behind the crosshair; started at the gun it visibly
/// crosses the screen towards the crosshair, which is the whole point of it.
fn muzzle_point(me: &Me) -> Vec3 {
    let look = me.look();
    let forward = vec3(look.x, 0.0, look.z).normalize_or_zero();
    let right = forward.cross(Vec3::Y);
    me.eye() + look * 0.30 + right * 0.16 - Vec3::Y * 0.11
}

/// A downloaded model plus the texture its material referenced.
struct Art {
    model: Model,
    texture: Option<Texture2D>,
}

/// Read an OBJ and its MTL, and load whatever texture the MTL points at.
/// `None` on any failure, which is the signal to fall back to a generated
/// model, so the game still runs from a checkout with no models in it.
async fn load_art(name: &str) -> Option<Art> {
    let obj_path = format!("assets/models/{name}.obj");
    let Ok(source) = load_string(&obj_path).await else {
        println!("no model at {obj_path}, using the generated one");
        return None;
    };
    let material = load_string(&format!("assets/models/{name}.mtl")).await.ok();

    let loaded = match obj::load(&source, material.as_deref()) {
        Ok(loaded) => loaded,
        Err(error) => {
            eprintln!("cannot use {obj_path}: {error}");
            return None;
        }
    };

    // These models carry their colour in a palette atlas, so nearest filtering
    // keeps neighbouring palette cells from bleeding into each other.
    let mut texture = None;
    if let Some(file) = loaded.info.textures.first() {
        match load_texture(&format!("assets/models/{file}")).await {
            Ok(image) => {
                image.set_filter(FilterMode::Nearest);
                texture = Some(image);
            }
            Err(error) => eprintln!("cannot load the texture for {name}: {error}"),
        }
    }
    println!("loaded {obj_path}: {} triangles", loaded.info.triangles);
    Some(Art {
        model: loaded.model,
        texture,
    })
}

/// Bake a transform into a model once, at load time.
fn pre_transform(model: &mut Model, transform: Mat4) {
    for vertex in &mut model.vertices {
        vertex.position = transform.transform_point3(vertex.position);
    }
}

fn bounds(model: &Model) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    for vertex in &model.vertices {
        min = min.min(vertex.position);
        max = max.max(vertex.position);
    }
    (min, max)
}

/// Turn a prop by `spin`, then centre it and scale it so its longest axis
/// measures `size`. The props are modelled on their author's axes - the
/// blaster points +Z, the dart runs along +Y - and this puts both onto ours.
fn fit_prop(model: &mut Model, size: f32, spin: Quat) {
    pre_transform(model, Mat4::from_quat(spin));
    let (min, max) = bounds(model);
    let extent = max - min;
    let longest = extent.x.max(extent.y).max(extent.z).max(1e-4);
    let centre = (min + max) * 0.5;
    pre_transform(
        model,
        Mat4::from_scale(Vec3::splat(size / longest)) * Mat4::from_translation(-centre),
    );
}

/// Stand a figure on the floor, centred on x/z, exactly `height` tall.
fn fit_figure(model: &mut Model, height: f32) {
    let (min, max) = bounds(model);
    let extent = max - min;
    let scale = height / extent.y.max(1e-4);
    let centre = (min + max) * 0.5;
    pre_transform(
        model,
        Mat4::from_scale(Vec3::splat(scale))
            * Mat4::from_translation(vec3(-centre.x, -min.y, -centre.z)),
    );
}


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

async fn game(connection: Connection) {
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

    // Downloaded models where we have them, generated ones where we do not, so
    // the game still runs from a checkout without the assets.
    let character = load_art("character").await;
    let blaster = load_art("weapon").await;
    let dart = load_art("bullet").await;

    let humanoid = character.is_some();
    let (player_model, player_texture) = match character {
        Some(mut art) => {
            // The figure is modelled facing +Z - its left limbs sit at +X,
            // which with Y up puts its front at +Z - and everything here
            // points -Z, so turn it around once at load time.
            pre_transform(
                &mut art.model,
                Mat4::from_rotation_y(std::f32::consts::PI),
            );
            fit_figure(&mut art.model, PLAYER_HEIGHT);
            (art.model, art.texture)
        }
        None => (mesh3d::sphere_model(14, 22), Some(assets.eye_sphere.clone())),
    };
    let (gun_model, gun_texture) = match blaster {
        // The blaster's muzzle is its +Z end - that end is a clean octagonal
        // tip, while -Z carries the rear notch - and everything here points
        // -Z, so turn it around.
        Some(mut art) => {
            fit_prop(&mut art.model, 1.0, Quat::from_rotation_y(std::f32::consts::PI));
            (art.model, art.texture)
        }
        None => (mesh3d::gun_model(), None),
    };
    let (bullet_model, bullet_texture) = match dart {
        // The dart runs along +Y; lay it down to fly along -Z.
        Some(mut art) => {
            fit_prop(
                &mut art.model,
                1.0,
                Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
            );
            (art.model, art.texture)
        }
        None => (mesh3d::bullet_model(), None),
    };
    let impact_model = mesh3d::impact_model();
    // Every opponent goes into one batch, so all of them cost a single call.
    let mut eye_batch = Mesh {
        vertices: Vec::new(),
        indices: Vec::new(),
        texture: player_texture,
    };
    // One texture per mesh, so the tracers and their impact flashes - which
    // are untextured - have to be two batches.
    let mut tracer_batch = Mesh {
        vertices: Vec::new(),
        indices: Vec::new(),
        texture: bullet_texture,
    };
    let mut impact_batch = Mesh {
        vertices: Vec::new(),
        indices: Vec::new(),
        texture: None,
    };
    let mut gun_batch = Mesh {
        vertices: Vec::new(),
        indices: Vec::new(),
        texture: gun_texture,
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
    let mut bullets: Vec<Bullet> = Vec::new();
    let mut impacts: Vec<Impact> = Vec::new();

    // Mouse look is the comfortable way to aim; Escape hands the cursor back.
    let mut mouse_look = true;
    set_cursor_grab(true);
    show_mouse(false);

    loop {
        let dt = get_frame_time().min(0.05);

        // ---------------------------------------------------------- network
        while let Ok(length) = socket.recv(&mut buffer) {
            let text = std::str::from_utf8(&buffer[..length]).unwrap_or("");
            match ServerMessage::decode(text) {
                // Somebody else fired: show their tracer. Our own shot was
                // already drawn when we pulled the trigger, so skip the echo.
                Some(ServerMessage::Fire { shooter }) if shooter != my_id => {
                    if let Some(player) = players.iter().find(|p| p.id == shooter) {
                        let (sin, cos) = player.angle.sin_cos();
                        let from = vec3(player.x, MUZZLE_HEIGHT, player.y);
                        let dir = vec3(cos, 0.0, sin);
                        bullets.push(Bullet::new(&maze, from, dir));
                        let distance = (from - me.eye()).length();
                        play_at(&assets.shoot, distance);
                    }
                    continue;
                }
                Some(ServerMessage::State { players: state }) => {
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
                _ => {}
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
            // Grabbing the cursor warps it back to the middle, and each warp
            // reports as one huge delta. Real movement between two frames at
            // this frame rate is tiny, so anything this big is a warp, not the
            // player, and following it made the view drift to the floor.
            if delta.length() < MOUSE_WARP_JUMP {
                me.angle -= delta.x * MOUSE_SENSITIVITY;
                me.pitch =
                    (me.pitch + delta.y * MOUSE_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
            }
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
            && mouse_look
        {
            play(&assets.shoot);
            muzzle_flash = 0.07;
            recoil = 1.0;
            // Victim 0 means "hit nothing": the server still broadcasts the
            // shot so everyone sees the tracer, it just deals no damage.
            let victim = target.unwrap_or(0);
            let _ = socket.send(ClientMessage::Shoot { victim }.encode().as_bytes());
            // Drawn straight away rather than waiting for the echo, so our own
            // shot never feels like it lags behind the trigger.
            let muzzle = muzzle_point(&me);
            let mut shot = Bullet::new(&maze, muzzle, me.look());
            // On a hit the tracer should stop on the target, not sail through
            // them to the wall behind.
            if let Some(hit) = target.and_then(|id| players.iter().find(|p| p.id == id)) {
                shot.range = shot
                    .range
                    .min((vec3(hit.x, MUZZLE_HEIGHT, hit.y) - muzzle).length());
            }
            bullets.push(shot);
        }
        muzzle_flash = (muzzle_flash - dt).max(0.0);
        recoil = (recoil - dt * 4.0).max(0.0);

        // A tracer that reaches its range leaves a flash behind it.
        for bullet in &mut bullets {
            bullet.travelled += BULLET_SPEED * dt;
            if bullet.travelled >= bullet.range {
                impacts.push(Impact {
                    at: bullet.from + bullet.dir * bullet.range,
                    age: 0.0,
                });
            }
        }
        bullets.retain(|b| b.travelled < b.range);
        for impact in &mut impacts {
            impact.age += dt;
        }
        impacts.retain(|i| i.age < IMPACT_TIME);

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
        draw_players(&mut eye_batch, &player_model, humanoid, &players, my_id);
        draw_tracers(&mut tracer_batch, &bullet_model, &bullets);
        draw_impacts(&mut impact_batch, &impact_model, &impacts);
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

/// Somebody else's shot, quieter the further away it was fired.
fn play_at(sound: &Option<Sound>, distance: f32) {
    if let Some(sound) = sound {
        let volume = (1.0 - distance / BULLET_RANGE).clamp(0.08, 1.0) * 0.7;
        play_sound(
            sound,
            PlaySoundParams {
                looped: false,
                volume,
            },
        );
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
fn draw_players(
    batch: &mut Mesh,
    model: &Model,
    humanoid: bool,
    players: &[PlayerState],
    my_id: u32,
) {
    batch.vertices.clear();
    batch.indices.clear();

    for player in players.iter().filter(|p| p.id != my_id) {
        // Both models are built facing local -Z, so the same yaw turns either
        // onto the player's heading: a figure faces you, an eyeball looks at
        // you, and you can tell at a glance whether they have seen you.
        let yaw = -player.angle - std::f32::consts::FRAC_PI_2;
        let transform = if humanoid {
            // normalise() already put the figure on y = 0 at the right height,
            // so it only needs turning and placing on the floor.
            Mat4::from_rotation_translation(
                Quat::from_rotation_y(yaw),
                vec3(player.x, 0.0, player.y),
            )
        } else {
            Mat4::from_scale_rotation_translation(
                Vec3::splat(EYE_RADIUS),
                Quat::from_rotation_y(yaw),
                vec3(player.x, EYE_HEIGHT, player.y),
            )
        };
        model.append_to(batch, transform, player_tint(player.id));
    }

    if !batch.vertices.is_empty() {
        draw_mesh(batch);
    }
}

/// Stable, well-separated colours from a player id, kept close to white so a
/// textured model still shows its own colours through the tint.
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

/// The tracers in flight, batched into one draw.
fn draw_tracers(batch: &mut Mesh, bullet: &Model, bullets: &[Bullet]) {
    batch.vertices.clear();
    batch.indices.clear();

    for shot in bullets {
        let at = shot.from + shot.dir * shot.travelled;
        // A slug fired straight up has no horizontal component to build a
        // basis from, so fall back to X in that case.
        let mut right = shot.dir.cross(Vec3::Y);
        if right.length_squared() < 1e-6 {
            right = Vec3::X;
        }
        right = right.normalize();
        let up = right.cross(shot.dir).normalize();
        // The slug is one unit long pointing at local -Z, and is left a little
        // fatter than it is scaled long so it stays visible at speed.
        let basis = Mat4::from_cols(
            (right * BULLET_WIDTH).extend(0.0),
            (up * BULLET_WIDTH).extend(0.0),
            (-shot.dir * BULLET_LENGTH).extend(0.0),
            at.extend(1.0),
        );
        bullet.append_to(batch, basis, WHITE);
    }

    if !batch.vertices.is_empty() {
        draw_mesh(batch);
    }
}

/// The flashes where tracers landed.
fn draw_impacts(batch: &mut Mesh, impact: &Model, impacts: &[Impact]) {
    batch.vertices.clear();
    batch.indices.clear();

    for flash in impacts {
        // Snap outward and fade by shrinking: alpha blending against the depth
        // buffer would need sorting, and this reads the same in three frames.
        let life = flash.age / IMPACT_TIME;
        let size = 0.12 + 0.30 * life;
        let fade = (1.0 - life).max(0.25);
        impact.append_to(
            batch,
            Mat4::from_scale_rotation_translation(
                Vec3::splat(size * fade),
                Quat::IDENTITY,
                flash.at,
            ),
            WHITE,
        );
    }

    if !batch.vertices.is_empty() {
        draw_mesh(batch);
    }
}

/// Place the weapon model in front of the camera, bobbing with the walk.
///
/// The model is centred on its own origin by `fit_prop`, so this is a plain
/// basis change: its axes onto the camera's, at a point just off the centre
/// of the view.
fn draw_weapon(batch: &mut Mesh, model: &Model, me: &Me, walk: f32, recoil: f32) {
    let look = me.look();
    let forward = vec3(look.x, 0.0, look.z).normalize_or_zero();
    let right = forward.cross(Vec3::Y);
    let up = Vec3::Y;

    let bob = vec2(walk.sin() * 0.004, (walk * 2.0).cos() * 0.003);
    let origin = me.eye() + look * (GUN_FORWARD - recoil * 0.025)
        + right * (GUN_RIGHT + bob.x)
        - up * (GUN_DOWN - bob.y - recoil * 0.012);

    // Columns map the model's axes onto the camera's: it was turned to point
    // -Z at load, so local +Z is the camera's backward direction.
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
