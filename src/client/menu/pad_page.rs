//! The Gamepad tab: look speed, deadzones, response curve, aim assist,
//! vibration and crouch mode, next to a live view of both sticks so the
//! deadzone can be tuned against the player's own pad.

use macroquad::math::{vec2, Rect, Vec2};
use macroquad::prelude::*;

use super::ui::{row_label, text, text_centered, Ui, DIM, FAINT, FILL, SHADE, TEXT, WARN};
use crate::client::input::config::{
    AimAssist, ButtonStyle, GamepadSettings, BOOST_RANGE, CURVE_RANGE, INNER_RANGE, LOOK_RANGE, OUTER_RANGE,
};
use crate::client::input::gamepad::{self, PadInput, PadState, PadStyle};
use crate::client::input::stick::{radial_deadzone, response_curve};
use crate::client::input::{process_sticks, CrouchMode};

pub const ROW_H: f32 = 34.0;

pub struct Outcome {
    pub changed: bool,
    pub back: bool,
    pub content_h: f32,
}

fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

fn times(v: f32) -> String {
    format!("{v:.2}x")
}

/// The settings rows in `x..x+w` from `top` (scrolled), and the fixed
/// buttons at `footer_y`.
pub fn page(ui: &mut Ui, g: &mut GamepadSettings, (x, top, w): (f32, f32, f32), footer_y: f32) -> Outcome {
    let mut changed = false;
    let mut row = 0;
    let mut y = top;

    // Which pad, or why there is none.
    let pads = gamepad::connected();
    let info = Rect::new(x, y, w, ROW_H - 4.0);
    if ui.visible(&info) {
        row_label(info, "Controller", true);
        let (shown, color) = match pads.iter().find(|p| p.active) {
            Some(p) => (p.name.clone(), FILL),
            None if gamepad::available() => ("none connected - plug one in any time".to_string(), DIM),
            None => ("no gamepad support in this build".to_string(), WARN),
        };
        text(&shown, x + w * 0.5, y + info.h / 2.0 + 7.0, 19.0, color);
    }
    y += ROW_H;

    let mut next = |h: f32| {
        let r = Rect::new(x, y, w, h - 4.0);
        y += h;
        row += 1;
        (r, row - 1)
    };

    let (r, i) = next(ROW_H);
    changed |= ui.slider_row(r, i, "Look speed, horizontal", &mut g.look_x, LOOK_RANGE, 0.05, true, times);
    let (r, i) = next(ROW_H);
    changed |= ui.slider_row(r, i, "Look speed, vertical", &mut g.look_y, LOOK_RANGE, 0.05, true, times);
    let (r, i) = next(ROW_H);
    changed |= ui.slider_row(r, i, "Inner deadzone", &mut g.deadzone_inner, INNER_RANGE, 0.01, true, percent);
    let (r, i) = next(ROW_H);
    changed |= ui.slider_row(r, i, "Outer deadzone", &mut g.deadzone_outer, OUTER_RANGE, 0.01, true, percent);
    let (r, i) = next(ROW_H);
    changed |= ui.slider_row(r, i, "Response curve", &mut g.curve, CURVE_RANGE, 0.05, true, |v| {
        if v < 1.025 {
            "linear".to_string()
        } else {
            format!("{v:.2}")
        }
    });
    let (r, i) = next(ROW_H);
    changed |= ui.slider_row(r, i, "Turn boost at the edge", &mut g.turn_boost, BOOST_RANGE, 0.05, true, |v| {
        format!("+{:.0}%", v * 100.0)
    });
    let (r, i) = next(ROW_H);
    changed |= ui.toggle_row(r, i, "Invert look Y", &mut g.invert_y);
    let (r, i) = next(ROW_H);
    changed |= ui.toggle_row(r, i, "Southpaw (swap sticks)", &mut g.southpaw);

    let (r, i) = next(ROW_H);
    let assists: Vec<String> = ["Off", "Low", "High"].map(String::from).to_vec();
    let mut a = AimAssist::ALL.iter().position(|x| *x == g.aim_assist).unwrap_or(1);
    if ui.cycler_row(r, i, "Aim assist", &assists, &mut a) {
        g.aim_assist = AimAssist::ALL[a];
        changed = true;
    }
    let (r, i) = next(ROW_H);
    changed |= ui.toggle_row(r, i, "Vibration", &mut g.vibration);
    let (r, i) = next(ROW_H);
    let before = g.vibration_strength;
    let strength_on = g.vibration;
    changed |= ui.slider_row(r, i, "Vibration strength", &mut g.vibration_strength, (0.0, 1.0), 0.05, strength_on, percent);
    if g.vibration && (g.vibration_strength - before).abs() > 0.02 {
        // Feel the new strength at once.
        gamepad::rumble(0.6 * g.vibration_strength, 0.4 * g.vibration_strength, 140);
    }

    let (r, i) = next(ROW_H);
    let modes = vec!["Hold".to_string(), "Toggle".to_string()];
    let mut m = (g.crouch_mode == CrouchMode::Toggle) as usize;
    if ui.cycler_row(r, i, "Crouch / prone button", &modes, &mut m) {
        g.crouch_mode = if m == 1 { CrouchMode::Toggle } else { CrouchMode::Hold };
        changed = true;
    }
    let (r, i) = next(ROW_H);
    let styles: Vec<String> = ["Automatic", "Xbox", "PlayStation"].map(String::from).to_vec();
    let mut s = ButtonStyle::ALL.iter().position(|x| *x == g.button_style).unwrap_or(0);
    if ui.cycler_row(r, i, "Button names", &styles, &mut s) {
        g.button_style = ButtonStyle::ALL[s];
        changed = true;
    }
    let content_h = y - top;

    ui.set_clip(None);
    let bw = ((w - 16.0) / 3.0).min(220.0);
    let mut back = false;
    if ui.button(Rect::new(x, footer_y, bw, 40.0), 1000, 0, "Test vibration") {
        gamepad::rumble(0.8 * g.vibration_strength, 0.6 * g.vibration_strength, 350);
    }
    if ui.button(Rect::new(x + bw + 8.0, footer_y, bw, 40.0), 1000, 1, "Reset gamepad") {
        *g = GamepadSettings::default();
        changed = true;
    }
    if ui.button(Rect::new(x + 2.0 * (bw + 8.0), footer_y, bw, 40.0), 1000, 2, "Back") {
        back = true;
    }
    if changed {
        g.sanitize();
    }
    Outcome {
        changed,
        back,
        content_h,
    }
}

/// Both sticks, the response curve and every button, live. `pad` is the raw
/// state (None when nothing is connected).
pub fn draw_visualiser(x: f32, y: f32, w: f32, pad: Option<&PadState>, g: &GamepadSettings, style: PadStyle) {
    let state = pad.copied().unwrap_or_default();
    let sticks = process_sticks(&state, g);
    let radius = ((w - 40.0) / 4.0).min(78.0);
    let cy = y + radius + 26.0;
    let (left_label, right_label) = if g.southpaw {
        ("LOOK (left)", "MOVE (right)")
    } else {
        ("MOVE (left)", "LOOK (right)")
    };
    let lx = x + w * 0.25;
    let rx = x + w * 0.75;
    let (left_out, right_out) = if g.southpaw {
        (sticks.look_out, sticks.move_out)
    } else {
        (sticks.move_out, sticks.look_out)
    };
    draw_stick(lx, cy, radius, state.left, left_out, g, left_label);
    draw_stick(rx, cy, radius, state.right, right_out, g, right_label);

    // The response curve: raw push along the bottom, look output up the side.
    let gy = cy + radius + 44.0;
    let gw = w - 60.0;
    let gh = 96.0;
    let gx = x + 40.0;
    draw_rectangle(gx, gy, gw, gh, SHADE);
    draw_rectangle_lines(gx, gy, gw, gh, 1.0, FAINT);
    for zone in [g.deadzone_inner, g.deadzone_outer] {
        let zx = gx + gw * zone;
        draw_line(zx, gy, zx, gy + gh, 1.0, Color::new(1.0, 0.62, 0.22, 0.5));
    }
    let curve_at = |m: f32| {
        response_curve(radial_deadzone(vec2(m, 0.0), g.deadzone_inner, g.deadzone_outer), g.curve).x
    };
    let mut last = vec2(gx, gy + gh);
    for i in 1..=60 {
        let m = i as f32 / 60.0;
        let p = vec2(gx + gw * m, gy + gh - gh * curve_at(m));
        draw_line(last.x, last.y, p.x, p.y, 2.0, FILL);
        last = p;
    }
    let look_raw = sticks.look_raw.length().min(1.0);
    let look_out = sticks.look_out.length();
    draw_circle(gx + gw * look_raw, gy + gh - gh * look_out, 5.0, TEXT);
    text("look response", gx, gy - 6.0, 17.0, DIM);
    text_centered("stick push", gx + gw / 2.0, gy + gh + 18.0, 16.0, FAINT);

    // Triggers and buttons light up as they are pressed.
    let by = gy + gh + 34.0;
    for (i, input) in [PadInput::LeftTrigger, PadInput::RightTrigger].into_iter().enumerate() {
        let tx = x + 20.0 + i as f32 * (w / 2.0);
        let tw = w / 2.0 - 40.0;
        let v = state.value(input);
        draw_rectangle(tx, by, tw, 10.0, SHADE);
        draw_rectangle(tx, by, tw * v, 10.0, if state.held(input) { FILL } else { DIM });
        text(input.label(style), tx, by - 4.0, 16.0, DIM);
    }
    let buttons = [
        PadInput::South,
        PadInput::East,
        PadInput::West,
        PadInput::North,
        PadInput::LeftBumper,
        PadInput::RightBumper,
        PadInput::Back,
        PadInput::Start,
        PadInput::LeftStick,
        PadInput::RightStick,
        PadInput::DPadUp,
        PadInput::DPadDown,
        PadInput::DPadLeft,
        PadInput::DPadRight,
    ];
    let per_row = 7;
    let cell = (w - 20.0) / per_row as f32;
    for (i, input) in buttons.iter().enumerate() {
        let bx = x + 10.0 + (i % per_row) as f32 * cell;
        let byy = by + 22.0 + (i / per_row) as f32 * 30.0;
        let on = state.held(*input);
        draw_rectangle(bx + 2.0, byy, cell - 4.0, 24.0, if on { FILL } else { SHADE });
        let name = match input {
            PadInput::DPadUp => "Up",
            PadInput::DPadDown => "Down",
            PadInput::DPadLeft => "Left",
            PadInput::DPadRight => "Right",
            other => other.label(style),
        };
        text_centered(name, bx + cell / 2.0, byy + 17.0, 15.0, if on { Color::new(0.02, 0.05, 0.04, 1.0) } else { DIM });
    }
    if pad.is_none() {
        text_centered("no controller: showing a resting pad", x + w / 2.0, by + 100.0, 16.0, FAINT);
    }
}

/// One stick: full range, the two deadzone rings, the raw position (hollow)
/// and what the game gets from it (filled).
fn draw_stick(cx: f32, cy: f32, r: f32, raw: Vec2, out: Vec2, g: &GamepadSettings, label: &str) {
    draw_circle(cx, cy, r, SHADE);
    draw_circle_lines(cx, cy, r, 1.5, DIM);
    // Inside the inner ring nothing happens: shade it.
    draw_circle(cx, cy, r * g.deadzone_inner, Color::new(1.0, 0.62, 0.22, 0.22));
    draw_circle_lines(cx, cy, r * g.deadzone_inner, 1.0, WARN);
    draw_circle_lines(cx, cy, r * g.deadzone_outer, 1.0, Color::new(1.0, 0.62, 0.22, 0.6));
    draw_line(cx - r, cy, cx + r, cy, 1.0, FAINT);
    draw_line(cx, cy - r, cx, cy + r, 1.0, FAINT);
    // Screen y grows down; stick y is up positive.
    let raw_p = vec2(cx + raw.x.clamp(-1.2, 1.2) * r, cy - raw.y.clamp(-1.2, 1.2) * r);
    let out_p = vec2(cx + out.x * r, cy - out.y * r);
    draw_line(cx, cy, out_p.x, out_p.y, 2.0, Color::new(0.30, 0.85, 0.55, 0.6));
    draw_circle_lines(raw_p.x, raw_p.y, 7.0, 2.0, TEXT);
    draw_circle(out_p.x, out_p.y, 5.5, FILL);
    text_centered(label, cx, cy - r - 8.0, 17.0, DIM);
    text_centered(
        &format!("raw {:.2}   out {:.2}", raw.length(), out.length()),
        cx,
        cy + r + 20.0,
        16.0,
        FAINT,
    );
}
