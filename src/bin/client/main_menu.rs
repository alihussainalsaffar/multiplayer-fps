//! Main menu for local practice and multiplayer.

use macroquad::prelude::*;

const BACKGROUND: Color = Color::new(0.035, 0.045, 0.065, 1.0);
const PANEL: Color = Color::new(0.08, 0.10, 0.14, 1.0);
const ACCENT: Color = Color::new(0.35, 0.88, 0.70, 1.0);
const MUTED: Color = Color::new(0.62, 0.68, 0.76, 1.0);
const MAX_BOTS: usize = 15;

pub enum Choice {
    Solo { level: u32 },
    Bots { level: u32, count: usize },
    Multiplayer,
    Quit,
}

const UP: KeyCode = KeyCode::Up;
const DOWN: KeyCode = KeyCode::Down;

pub async fn run(level: &mut u32, bots: &mut usize) -> Choice {
    let mut selected = 2usize;

    loop {
        let width = screen_width();
        let height = screen_height();
        let panel_width = 620.0f32.min(width - 32.0);
        let panel_x = (width - panel_width) / 2.0;
        let center_x = width / 2.0;
        let pointer = Vec2::from(mouse_position());
        let clicked = is_mouse_button_pressed(MouseButton::Left);

        let level_row = Rect::new(center_x - 260.0, height * 0.35, 520.0, 54.0);
        let level_left = Rect::new(level_row.x + 350.0, level_row.y, 52.0, level_row.h);
        let level_right = Rect::new(level_row.x + 462.0, level_row.y, 52.0, level_row.h);
        let bot_row = Rect::new(center_x - 260.0, height * 0.45, 520.0, 54.0);
        let bot_left = Rect::new(bot_row.x + 350.0, bot_row.y, 52.0, bot_row.h);
        let bot_right = Rect::new(bot_row.x + 462.0, bot_row.y, 52.0, bot_row.h);

        if is_key_pressed(KeyCode::Escape) {
            return Choice::Quit;
        }
        if is_key_pressed(UP) {
            selected = selected.saturating_sub(1);
        }
        if is_key_pressed(DOWN) {
            selected = (selected + 1).min(5);
        }
        if is_key_pressed(KeyCode::Left) {
            match selected {
                0 => *level = level.saturating_sub(1).max(1),
                1 => *bots = bots.saturating_sub(1),
                _ => {}
            }
        }
        if is_key_pressed(KeyCode::Right) {
            match selected {
                0 => *level = (*level + 1).min(3),
                1 => *bots = (*bots + 1).min(MAX_BOTS),
                _ => {}
            }
        }
        if clicked {
            if level_left.contains(pointer) {
                *level = level.saturating_sub(1).max(1);
            } else if level_right.contains(pointer) {
                *level = (*level + 1).min(3);
            } else if bot_left.contains(pointer) {
                *bots = bots.saturating_sub(1);
            } else if bot_right.contains(pointer) {
                *bots = (*bots + 1).min(MAX_BOTS);
            }
        }

        clear_background(BACKGROUND);
        draw_rectangle(panel_x, 22.0, panel_width, height - 44.0, PANEL);
        draw_rectangle_lines(
            panel_x,
            22.0,
            panel_width,
            height - 44.0,
            2.0,
            Color::new(0.17, 0.23, 0.29, 1.0),
        );
        centered("MAZE WARS", center_x, height * 0.17, 64.0, ACCENT);
        centered(
            "Choose a maze, then play solo or against bots",
            center_x,
            height * 0.23,
            21.0,
            MUTED,
        );

        draw_setting_row(
            level_row,
            "MAZE LEVEL",
            &format!("{level}  ·  {}", level_label(*level)),
            selected == 0,
        );
        draw_adjust_button(level_left, "−", pointer, *level > 1);
        draw_adjust_button(level_right, "+", pointer, *level < 3);

        draw_setting_row(bot_row, "BOT OPPONENTS", &bots.to_string(), selected == 1);
        draw_adjust_button(bot_left, "−", pointer, *bots > 0);
        draw_adjust_button(bot_right, "+", pointer, *bots < MAX_BOTS);

        let button_width = 380.0f32.min(panel_width - 48.0);
        let button_x = center_x - button_width / 2.0;
        let first_y = height * 0.59;
        let button_height = 50.0;
        let gap = 12.0;
        let solo_button = Rect::new(button_x, first_y, button_width, button_height);
        let bots_button = Rect::new(
            button_x,
            first_y + button_height + gap,
            button_width,
            button_height,
        );
        let multiplayer_button = Rect::new(
            button_x,
            first_y + (button_height + gap) * 2.0,
            button_width,
            button_height,
        );
        let quit_button = Rect::new(
            button_x,
            first_y + (button_height + gap) * 3.0,
            button_width,
            button_height,
        );
        let buttons = [
            (solo_button, "PLAY SOLO", 2usize),
            (bots_button, "PLAY VS BOTS", 3usize),
            (multiplayer_button, "MULTIPLAYER", 4usize),
            (quit_button, "QUIT", 5usize),
        ];

        let mut choice = None;
        for (rect, label, index) in buttons {
            let hovered = rect.contains(pointer);
            let active = selected == index || hovered;
            let fill = if active {
                Color::new(0.12, 0.34, 0.30, 1.0)
            } else {
                Color::new(0.11, 0.14, 0.19, 1.0)
            };
            draw_rectangle(rect.x, rect.y, rect.w, rect.h, fill);
            draw_rectangle_lines(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                2.0,
                if active {
                    ACCENT
                } else {
                    Color::new(0.20, 0.25, 0.31, 1.0)
                },
            );
            centered(
                label,
                center_x,
                rect.y + 33.0,
                24.0,
                if active { WHITE } else { MUTED },
            );
            if clicked && hovered {
                choice = Some(index);
            }
        }

        if clicked {
            if level_row.contains(pointer) {
                selected = 0;
            } else if bot_row.contains(pointer) {
                selected = 1;
            } else if let Some(index) = choice {
                selected = index;
            }
        }

        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
            choice = Some(selected);
        }
        if let Some(action) = choice {
            match action {
                2 => return Choice::Solo { level: *level },
                3 => {
                    if *bots == 0 {
                        *bots = 1;
                    }
                    return Choice::Bots {
                        level: *level,
                        count: *bots,
                    };
                }
                4 => return Choice::Multiplayer,
                5 => return Choice::Quit,
                _ => {}
            }
        }

        centered(
            "↑/↓ select    ←/→ change    Enter confirm    Esc quit",
            center_x,
            height - 52.0,
            18.0,
            MUTED,
        );
        next_frame().await;
    }
}

fn level_label(level: u32) -> &'static str {
    match level {
        1 => "Easy",
        2 => "Medium",
        _ => "Hard",
    }
}

fn draw_setting_row(rect: Rect, label: &str, value: &str, focused: bool) {
    let outline = if focused {
        ACCENT
    } else {
        Color::new(0.20, 0.25, 0.31, 1.0)
    };
    draw_rectangle(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        Color::new(0.06, 0.08, 0.11, 1.0),
    );
    draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 2.0, outline);
    draw_text(label, rect.x + 16.0, rect.y + 33.0, 20.0, MUTED);
    draw_text(value, rect.x + 205.0, rect.y + 34.0, 22.0, WHITE);
}

fn draw_adjust_button(rect: Rect, label: &str, pointer: Vec2, enabled: bool) {
    let hovered = rect.contains(pointer) && enabled;
    draw_rectangle(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        if hovered {
            Color::new(0.16, 0.40, 0.35, 1.0)
        } else {
            Color::new(0.10, 0.13, 0.17, 1.0)
        },
    );
    draw_rectangle_lines(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        1.0,
        if hovered {
            ACCENT
        } else {
            Color::new(0.20, 0.25, 0.31, 1.0)
        },
    );
    centered(
        label,
        rect.x + rect.w / 2.0,
        rect.y + 35.0,
        28.0,
        if enabled {
            WHITE
        } else {
            Color::new(0.35, 0.38, 0.42, 1.0)
        },
    );
}

fn centered(text: &str, x: f32, y: f32, size: f32, color: Color) {
    let measured = measure_text(text, None, size as u16, 1.0);
    draw_text(text, x - measured.width / 2.0, y, size, color);
}
