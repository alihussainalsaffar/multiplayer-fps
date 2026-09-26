//! Input preview: the live `Intent`, the connected pads, the stick
//! visualiser, and the real Settings / Controls / Gamepad menus.
//!
//!   cargo run --example input_preview
//!   cargo run --example input_preview -- --shots examples/screenshots
//!
//! Keys: everything the game binds (WASD, mouse, Space, C, Z, G, R, 1-5,
//! wheel, Q, Tab, T, F1, F3, F5-F8), or a gamepad. Esc / Start opens the
//! pause menu as in the game; F9, F10 and F11 open the General, Controls and
//! Gamepad settings directly; F12 shows the title screen.
//!
//! Interactive runs read and save the real settings file, so what is set
//! here is what the game uses. `--shots DIR` instead plays a script with a
//! simulated pad (so no real one is needed), saves a PNG per step into DIR
//! and exits, using a scratch settings file.

// See src/lib.rs: `as_chunks` would need Rust 1.88.
#![allow(clippy::chunks_exact_to_as_chunks)]

use std::collections::VecDeque;

use macroquad::prelude::*;
use mfps::client::input::gamepad::{self, PadInput, PadState};
use mfps::client::input::{Action, Device, Input, Intent};
use mfps::client::menu::pad_page::draw_visualiser;
use mfps::client::menu::{MainMenu, MenuAction, PauseMenu, TAB_CONTROLS, TAB_GAMEPAD, TAB_GENERAL};
use mfps::client::settings::Settings;

const TITLE: &str = "Input Preview";

const PANEL: Color = Color::new(0.06, 0.07, 0.10, 0.95);
const EDGE: Color = Color::new(0.30, 0.85, 0.55, 0.9);
const TEXT: Color = Color::new(0.92, 0.94, 0.97, 1.0);
const DIM: Color = Color::new(0.58, 0.62, 0.70, 1.0);
const FAINT: Color = Color::new(0.36, 0.40, 0.47, 1.0);
const ON: Color = Color::new(0.30, 0.85, 0.55, 1.0);

fn arg_value(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn conf() -> Conf {
    Conf {
        window_title: TITLE.to_string(),
        window_width: 1280,
        window_height: 720,
        window_resizable: true,
        platform: macroquad::miniquad::conf::Platform {
            swap_interval: Some(1),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// One step of the screenshot script.
enum Cmd {
    /// Hold this simulated pad for some frames.
    Pad(PadState, u32),
    OpenSettings(usize),
    TitleScreen,
    Shot(&'static str),
}

fn pad(buttons: &[(PadInput, f32)], left: Vec2, right: Vec2) -> PadState {
    let mut p = PadState {
        left,
        right,
        ..Default::default()
    };
    for (b, v) in buttons {
        p.set(*b, *v);
    }
    p
}

/// A tap: two frames down, three up.
fn tap(b: PadInput) -> [Cmd; 2] {
    [Cmd::Pad(pad(&[(b, 1.0)], Vec2::ZERO, Vec2::ZERO), 2), Cmd::Pad(PadState::default(), 3)]
}

fn script() -> Vec<Cmd> {
    let mut s = Vec::new();
    s.push(Cmd::Pad(PadState::default(), 10));
    // Tap B (crouch), then move, look right, hold RT to fire. The look is
    // held long enough for the turn boost to ramp in.
    s.extend(tap(PadInput::East));
    s.push(Cmd::Pad(
        pad(&[(PadInput::RightTrigger, 1.0)], vec2(0.42, 0.66), vec2(0.97, 0.12)),
        50,
    ));
    s.push(Cmd::Shot("input-intent-gamepad"));

    // The controls table, walked with the D-pad to the Reload row's pad cell.
    s.push(Cmd::Pad(PadState::default(), 3));
    s.push(Cmd::OpenSettings(TAB_CONTROLS));
    s.push(Cmd::Pad(PadState::default(), 4));
    for _ in 0..11 {
        s.extend(tap(PadInput::DPadDown));
    }
    for _ in 0..2 {
        s.extend(tap(PadInput::DPadRight));
    }
    s.push(Cmd::Shot("input-controls"));
    // A starts the capture...
    s.extend(tap(PadInput::South));
    s.push(Cmd::Pad(PadState::default(), 20));
    s.push(Cmd::Shot("input-controls-capture"));
    // ...and RB, the next-weapon button, lands in it: the two swap.
    s.extend(tap(PadInput::RightBumper));
    s.push(Cmd::Pad(PadState::default(), 6));
    s.push(Cmd::Shot("input-controls-rebound"));

    // The Gamepad tab, with both sticks and a trigger in use.
    s.push(Cmd::OpenSettings(TAB_GAMEPAD));
    for _ in 0..2 {
        s.extend(tap(PadInput::DPadDown));
    }
    s.push(Cmd::Pad(
        pad(
            &[(PadInput::LeftTrigger, 0.45), (PadInput::South, 1.0)],
            vec2(-0.55, 0.48),
            vec2(0.07, -0.05),
        ),
        8,
    ));
    s.push(Cmd::Shot("input-gamepad"));

    s.push(Cmd::OpenSettings(TAB_GENERAL));
    s.push(Cmd::Pad(PadState::default(), 3));
    for _ in 0..2 {
        s.extend(tap(PadInput::DPadDown));
    }
    s.extend(tap(PadInput::DPadRight));
    s.push(Cmd::Shot("input-general"));

    // Start leaves the menus; Start again opens the pause menu.
    s.extend(tap(PadInput::Start));
    s.push(Cmd::Pad(PadState::default(), 15));
    s.extend(tap(PadInput::Start));
    s.push(Cmd::Pad(PadState::default(), 15));
    s.extend(tap(PadInput::DPadDown));
    s.push(Cmd::Shot("input-pause"));

    s.push(Cmd::TitleScreen);
    s.push(Cmd::Pad(PadState::default(), 15));
    s.extend(tap(PadInput::DPadDown));
    s.push(Cmd::Shot("input-main-menu"));
    s
}

struct App {
    input: Input,
    settings: Settings,
    menu: PauseMenu,
    title: Option<MainMenu>,
    chat: Option<String>,
    intent: Intent,
    yaw: f32,
    pitch: f32,
    log: VecDeque<String>,
}

impl App {
    fn note(&mut self, line: String) {
        self.log.push_front(line);
        self.log.truncate(9);
    }

    fn frame(&mut self, dt: f32, time: f32) {
        clear_background(Color::new(0.03, 0.035, 0.05, 1.0));
        if let Some(title) = &mut self.title {
            if title.frame(time).is_some() {
                self.title = None;
            }
            return;
        }

        let intent = if self.menu.is_open() {
            Intent::default()
        } else {
            self.input.read(&self.settings, &mut self.chat, dt)
        };
        if intent.escape {
            self.menu.open();
            self.input.grab_mouse(false);
        }
        if intent.toggle_classic {
            self.settings.classic_render = !self.settings.classic_render;
        }
        if intent.toggle_fps {
            self.settings.show_fps = !self.settings.show_fps;
        }
        self.yaw = (self.yaw + intent.turn).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + intent.look_up).clamp(-1.2, 1.2);
        self.log_events(&intent);
        if !self.menu.is_open() {
            self.intent = intent;
        }

        self.draw();

        for (key, tab) in [(KeyCode::F9, TAB_GENERAL), (KeyCode::F10, TAB_CONTROLS), (KeyCode::F11, TAB_GAMEPAD)] {
            if is_key_pressed(key) && self.chat.is_none() {
                self.menu.open_settings(tab);
                self.input.grab_mouse(false);
            }
        }
        if is_key_pressed(KeyCode::F12) && !self.menu.is_open() {
            self.title = Some(MainMenu::new());
        }
        match self.menu.frame(&mut self.settings) {
            Some(MenuAction::Resume) => {}
            Some(MenuAction::MainMenu) | Some(MenuAction::QuitGame) => self.title = Some(MainMenu::new()),
            _ => {}
        }
    }

    fn log_events(&mut self, i: &Intent) {
        let mut events = Vec::new();
        for (on, what) in [
            (i.jump, "jump"),
            (i.fire_pressed, "fire"),
            (i.reload, "reload"),
            (i.throw_grenade, "throw grenade"),
            (i.last_weapon, "last weapon"),
            (i.escape, "pause"),
            (i.toggle_classic, "toggle vector look"),
            (i.toggle_fps, "toggle stats"),
        ] {
            if on {
                events.push(what.to_string());
            }
        }
        if let Some(w) = i.select {
            events.push(format!("select {}", w.code()));
        }
        if i.cycle != 0 {
            events.push(format!("cycle {:+}", i.cycle));
        }
        if let Some(text) = &i.quick_chat {
            events.push(format!("quick chat \"{text}\""));
        }
        if let Some(text) = &i.chat {
            events.push(format!("chat \"{text}\""));
        }
        for e in events {
            self.note(e);
        }
    }

    fn draw(&self) {
        let (sw, sh) = (screen_width(), screen_height());
        let i = &self.intent;
        let device = self.input.last_device();

        // Left: the intent, every field.
        let (x, y, w) = (16.0, 16.0, 420.0);
        let h = sh - 32.0;
        draw_rectangle(x, y, w, h, PANEL);
        draw_rectangle_lines(x, y, w, h, 2.0, EDGE);
        draw_text("INTENT", x + 18.0, y + 34.0, 28.0, ON);
        let device_name = match device {
            Device::Gamepad => "gamepad",
            Device::KeyboardMouse => "keyboard + mouse",
        };
        draw_text(format!("last device: {device_name}"), x + 170.0, y + 32.0, 18.0, DIM);
        let mut ly = y + 64.0;
        for (name, v, scale) in [
            ("forward", i.forward, 1.0),
            ("strafe", i.strafe, 1.0),
            ("turn (rad/frame)", i.turn, 0.08),
            ("look_up (rad/frame)", i.look_up, 0.08),
        ] {
            analog(x + 18.0, ly, w - 36.0, name, v, scale);
            ly += 30.0;
        }
        ly += 6.0;
        let flags = [
            ("fire_pressed", i.fire_pressed),
            ("fire_held", i.fire_held),
            ("reload", i.reload),
            ("jump", i.jump),
            ("crouch", i.crouch),
            ("prone", i.prone),
            ("throw_grenade", i.throw_grenade),
            ("last_weapon", i.last_weapon),
            ("show_scores", i.show_scores),
            ("toggle_classic", i.toggle_classic),
            ("toggle_fps", i.toggle_fps),
            ("escape", i.escape),
            ("using_gamepad", i.using_gamepad),
        ];
        for (n, (name, on)) in flags.iter().enumerate() {
            let cx = x + 18.0 + (n % 2) as f32 * 196.0;
            let cy = ly + (n / 2) as f32 * 26.0;
            lamp(cx, cy, name, *on);
        }
        ly += flags.len().div_ceil(2) as f32 * 26.0 + 10.0;
        let select = i.select.map_or("-".to_string(), |w| w.code().to_string());
        for line in [
            format!("select        {select}"),
            format!("cycle         {:+}", i.cycle),
            format!("chat          {}", i.chat.as_deref().unwrap_or("-")),
            format!("quick_chat    {}", i.quick_chat.as_deref().unwrap_or("-")),
        ] {
            draw_text(&line, x + 18.0, ly, 19.0, TEXT);
            ly += 24.0;
        }
        if let Some(line) = &self.chat {
            draw_text(format!("typing: {line}_"), x + 18.0, ly, 19.0, ON);
        }
        ly += 30.0;
        draw_text("recent", x + 18.0, ly, 18.0, DIM);
        for (n, e) in self.log.iter().enumerate() {
            let fade = 1.0 - n as f32 * 0.09;
            draw_text(e, x + 18.0, ly + 22.0 + n as f32 * 20.0, 18.0, Color::new(0.92, 0.94, 0.97, fade));
        }

        // Middle: view angles and in-game prompts for the device in use.
        let mx = x + w + 16.0;
        let mw = 300.0;
        draw_rectangle(mx, y, mw, h, PANEL);
        draw_rectangle_lines(mx, y, mw, h, 2.0, EDGE);
        draw_text("VIEW", mx + 18.0, y + 34.0, 28.0, ON);
        let (cx, cy, r) = (mx + mw / 2.0, y + 130.0, 70.0);
        draw_circle_lines(cx, cy, r, 1.5, DIM);
        draw_line(cx, cy, cx + self.yaw.cos() * r, cy + self.yaw.sin() * r, 3.0, ON);
        draw_text(format!("yaw {:>6.1} deg", self.yaw.to_degrees()), mx + 18.0, cy + r + 30.0, 18.0, TEXT);
        let pbar = cy + r + 44.0;
        draw_rectangle(mx + 18.0, pbar, mw - 36.0, 8.0, Color::new(0.0, 0.0, 0.0, 0.4));
        let pf = (self.pitch / 1.2 + 1.0) / 2.0;
        draw_circle(mx + 18.0 + (mw - 36.0) * pf, pbar + 4.0, 7.0, ON);
        draw_text(format!("pitch {:>5.1} deg", self.pitch.to_degrees()), mx + 18.0, pbar + 30.0, 18.0, TEXT);
        let stance = if i.prone {
            "PRONE"
        } else if i.crouch {
            "CROUCH"
        } else {
            "STAND"
        };
        draw_text(format!("stance  {stance}"), mx + 18.0, pbar + 58.0, 20.0, ON);

        let mut py = pbar + 100.0;
        draw_text("PROMPTS", mx + 18.0, py, 22.0, ON);
        py += 28.0;
        for (action, what) in [
            (Action::Reload, "reload"),
            (Action::Fire, "fire"),
            (Action::Jump, "jump"),
            (Action::Crouch, "crouch"),
            (Action::ThrowGrenade, "grenade"),
            (Action::NextWeapon, "next weapon"),
            (Action::Scoreboard, "scores"),
            (Action::MoveForward, "move"),
        ] {
            draw_text(format!("[{}] {what}", self.input.label(action)), mx + 18.0, py, 19.0, TEXT);
            py += 23.0;
        }

        // Right: pads and the sticks.
        let rx = mx + mw + 16.0;
        let rw = sw - rx - 16.0;
        draw_rectangle(rx, y, rw, h, PANEL);
        draw_rectangle_lines(rx, y, rw, h, 2.0, EDGE);
        draw_text("GAMEPADS", rx + 18.0, y + 34.0, 28.0, ON);
        let pads = gamepad::connected();
        let mut gy = y + 62.0;
        if pads.is_empty() {
            let why = if gamepad::available() {
                "none connected - plug one in"
            } else {
                "no gamepad support in this build"
            };
            draw_text(why, rx + 18.0, gy, 19.0, DIM);
            gy += 24.0;
        }
        for p in &pads {
            let tag = if p.active { "  (in use)" } else { "" };
            let rumble = if p.vibration { "  vibration" } else { "" };
            draw_text(format!("{}{tag}{rumble}", p.name), rx + 18.0, gy, 19.0, if p.active { ON } else { TEXT });
            gy += 24.0;
        }
        let raw = gamepad::poll();
        let style = self
            .settings
            .gamepad
            .button_style
            .resolve(gamepad::active_name().as_deref());
        draw_visualiser(rx + 10.0, gy + 6.0, rw - 20.0, raw.as_ref(), &self.settings.gamepad, style);

        let hint = "Esc/Start menu   F9 general   F10 controls   F11 gamepad   F12 title screen";
        let m = measure_text(hint, None, 16, 1.0);
        draw_text(hint, (sw - m.width) / 2.0, sh - 4.0, 16.0, FAINT);
    }
}

fn analog(x: f32, y: f32, w: f32, name: &str, v: f32, scale: f32) {
    draw_text(name, x, y + 14.0, 18.0, DIM);
    let bx = x + 170.0;
    let bw = w - 230.0;
    let mid = bx + bw / 2.0;
    draw_rectangle(bx, y + 4.0, bw, 12.0, Color::new(0.0, 0.0, 0.0, 0.4));
    let f = (v / scale).clamp(-1.0, 1.0);
    let (from, to) = if f >= 0.0 { (mid, mid + f * bw / 2.0) } else { (mid + f * bw / 2.0, mid) };
    draw_rectangle(from, y + 4.0, to - from, 12.0, ON);
    draw_line(mid, y + 1.0, mid, y + 19.0, 1.0, FAINT);
    draw_text(format!("{v:+.3}"), bx + bw + 8.0, y + 15.0, 18.0, TEXT);
}

fn lamp(x: f32, y: f32, name: &str, on: bool) {
    draw_circle(x + 6.0, y + 8.0, 6.0, if on { ON } else { Color::new(0.0, 0.0, 0.0, 0.5) });
    draw_circle_lines(x + 6.0, y + 8.0, 6.0, 1.0, if on { ON } else { FAINT });
    draw_text(name, x + 18.0, y + 14.0, 18.0, if on { TEXT } else { DIM });
}

fn save_png(path: &str) {
    let mut image = get_screen_data();
    // The default framebuffer has no meaningful alpha; make it opaque.
    for px in image.bytes.chunks_exact_mut(4) {
        px[3] = 255;
    }
    image.export_png(path);
    println!("saved {path}");
}

#[macroquad::main(conf)]
async fn main() {
    let shots = arg_value("--shots");
    if shots.is_some() {
        // Never touch the player's real settings from a scripted run.
        let scratch = std::env::temp_dir().join("maze-wars-input-preview");
        std::env::set_var("HOME", &scratch);
        std::env::set_var("USERPROFILE", &scratch);
    }
    let mut app = App {
        input: Input::new(),
        settings: if shots.is_some() { Settings::default() } else { Settings::load() },
        menu: PauseMenu::new(),
        title: None,
        chat: None,
        intent: Intent::default(),
        yaw: 0.0,
        pitch: 0.0,
        log: VecDeque::new(),
    };
    println!("settings: {}", Settings::path().display());

    let mut plan = script().into_iter();
    let mut holding: Option<(PadState, u32)> = None;
    let mut pending_shot: Option<&str> = None;
    let mut time = 0.0f32;
    loop {
        let dt = if shots.is_some() { 1.0 / 60.0 } else { get_frame_time().min(0.05) };
        time += dt;

        if shots.is_some() {
            // Advance the script until a step needs frames to pass.
            while holding.is_none() && pending_shot.is_none() {
                match plan.next() {
                    None => {
                        gamepad::simulate(None);
                        return;
                    }
                    Some(Cmd::Pad(state, frames)) => {
                        gamepad::simulate(Some(("Xbox Wireless Controller (simulated)", state)));
                        holding = Some((state, frames));
                    }
                    Some(Cmd::OpenSettings(tab)) => app.menu.open_settings(tab),
                    Some(Cmd::TitleScreen) => {
                        app.menu.close();
                        app.title = Some(MainMenu::new());
                    }
                    // Drawn once more with the same pad, then saved.
                    Some(Cmd::Shot(name)) => pending_shot = Some(name),
                }
            }
        }

        app.frame(dt, time);
        if let (Some(dir), Some(name)) = (&shots, pending_shot.take()) {
            let _ = std::fs::create_dir_all(dir);
            save_png(&format!("{dir}/{name}.png"));
        }

        if let Some((state, frames)) = holding {
            holding = (frames > 1).then_some((state, frames - 1));
        }
        next_frame().await;
    }
}
