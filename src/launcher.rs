//! Graphical start screen: server address, alias and player name, plus the
//! games found on the local network and the saved host list, so the game
//! never has to be started from a console.
//!
//! It runs inside the window the caller already opened and draws its own
//! frames until the player connects or leaves.

use macroquad::prelude::*;

use crate::client::lan::{LanScanner, LanServer};
use crate::hosts::History;

/// What the caller needs to join a game.
pub struct Launch {
    pub address: String,
    pub name: String,
}

/// Long enough for `some-host.example.com:65535`, short enough to stay inside
/// its box.
const MAX_INPUT: usize = 48;
const FIELD_HEIGHT: f32 = 40.0;
const ROW_HEIGHT: f32 = 26.0;
const TEXT_SIZE: u16 = 24;

/// One line of the list under the form: a game found on the LAN, or a
/// saved host.
struct Row {
    /// Left column: the alias, or the LAN game's map and mode.
    label: String,
    /// Right column: the address, or the LAN game's players and ping.
    detail: String,
    /// What picking the row puts in the address box.
    address: String,
    alias: String,
    lan: bool,
    /// A LAN server speaking another protocol version cannot be joined.
    joinable: bool,
}

impl Row {
    fn lan(server: &LanServer) -> Row {
        let version = if server.compatible {
            String::new()
        } else {
            format!("  (v{})", server.info.protocol)
        };
        Row {
            label: format!(
                "LAN  {} - {}{version}",
                server.info.map_name,
                server.info.mode.title()
            ),
            detail: format!(
                "{}/{}  {} ms",
                server.info.players, server.info.max_players, server.ping_ms
            ),
            address: server.address.to_string(),
            alias: String::new(),
            lan: true,
            joinable: server.compatible,
        }
    }
}

/// The saved hosts behave like a fourth widget: while they hold the focus the
/// number keys pick one instead of being typed into a field.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Address,
    Alias,
    Name,
    Hosts,
}

impl Focus {
    fn next(self) -> Focus {
        match self {
            Focus::Address => Focus::Alias,
            Focus::Alias => Focus::Name,
            Focus::Name => Focus::Hosts,
            Focus::Hosts => Focus::Address,
        }
    }
}

const DIGIT_KEYS: [KeyCode; 9] = [
    KeyCode::Key1,
    KeyCode::Key2,
    KeyCode::Key3,
    KeyCode::Key4,
    KeyCode::Key5,
    KeyCode::Key6,
    KeyCode::Key7,
    KeyCode::Key8,
    KeyCode::Key9,
];

fn background() -> Color {
    Color::new(0.06, 0.07, 0.09, 1.0)
}
fn panel() -> Color {
    Color::new(0.10, 0.11, 0.14, 1.0)
}
fn field() -> Color {
    Color::new(0.15, 0.16, 0.20, 1.0)
}
fn accent() -> Color {
    Color::new(0.35, 0.82, 0.76, 1.0)
}
fn muted() -> Color {
    Color::new(0.55, 0.58, 0.65, 1.0)
}
fn border() -> Color {
    Color::new(0.24, 0.26, 0.31, 1.0)
}

/// Draw the start screen until the player connects (`Some`) or presses Escape
/// (`None`).
pub async fn run(history: &mut History) -> Option<Launch> {
    // The last host we joined is the one we most likely want again.
    let (mut address, mut alias) = match history.entries().first() {
        Some(host) => (
            host.address.clone(),
            // A host saved without a name uses its address as alias; do not
            // echo that back into the alias box.
            if host.alias == host.address {
                String::new()
            } else {
                host.alias.clone()
            },
        ),
        None => (String::new(), String::new()),
    };
    let mut name = String::new();
    let mut focus = if address.is_empty() {
        Focus::Address
    } else {
        Focus::Hosts
    };
    let mut error = String::new();
    let mut scanner = LanScanner::new();

    loop {
        // The menus' music carries on here; closing the window quits.
        crate::client::music::update(get_frame_time());
        if is_quit_requested() {
            std::process::exit(0);
        }
        if is_key_pressed(KeyCode::Escape) {
            return None;
        }

        // A snapshot of the list: we draw it and mutate the history in the
        // same frame, and the borrow checker rightly objects otherwise.
        // Games found on the network come first: they are running right now.
        let rows: Vec<Row> = scanner
            .poll()
            .iter()
            .map(Row::lan)
            .chain(history.entries().iter().map(|host| Row {
                label: host.alias.clone(),
                detail: host.address.clone(),
                address: host.address.clone(),
                alias: host.alias.clone(),
                lan: false,
                joinable: true,
            }))
            .collect();

        // ------------------------------------------------------ keyboard
        while let Some(character) = get_char_pressed() {
            if character.is_control() {
                continue;
            }
            // While the list has the focus the digits are its shortcut; any
            // other character means the player started typing their name, so
            // send the focus (and the character) there.
            if focus == Focus::Hosts {
                if character.is_ascii_digit() {
                    continue;
                }
                focus = Focus::Name;
            }
            if let Some(value) = value_mut(focus, &mut address, &mut alias, &mut name) {
                if value.chars().count() < MAX_INPUT {
                    value.push(character);
                }
            }
        }
        if is_key_pressed(KeyCode::Backspace) {
            if let Some(value) = value_mut(focus, &mut address, &mut alias, &mut name) {
                value.pop();
            }
        }
        if is_key_pressed(KeyCode::Tab) {
            focus = focus.next();
        }
        if focus == Focus::Hosts {
            for (index, key) in DIGIT_KEYS.iter().enumerate() {
                if is_key_pressed(*key) {
                    if let Some(row) = rows.get(index).filter(|r| r.joinable) {
                        address = row.address.clone();
                        alias = row.alias.clone();
                        error.clear();
                    }
                }
            }
        }
        let mut connect = is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter);

        // -------------------------------------------------------- layout
        let width = screen_width();
        let height = screen_height();
        let panel_width = 660.0f32.min(width - 24.0);
        let panel_x = ((width - panel_width) / 2.0).max(12.0);
        let panel_y = 12.0f32;
        let panel_height = height - 24.0;
        let inner_x = panel_x + 24.0;
        let inner_width = panel_width - 48.0;

        let address_box = Rect::new(inner_x, panel_y + 132.0, inner_width, FIELD_HEIGHT);
        let alias_box = Rect::new(inner_x, panel_y + 198.0, inner_width, FIELD_HEIGHT);
        let name_box = Rect::new(inner_x, panel_y + 264.0, inner_width, FIELD_HEIGHT);
        let button = Rect::new(inner_x, panel_y + 322.0, inner_width, 44.0);
        let rows_top = panel_y + 424.0;
        let hosts_bottom = panel_y + panel_height - 52.0;

        // --------------------------------------------------------- mouse
        let pointer = Vec2::from(mouse_position());
        let clicked = is_mouse_button_pressed(MouseButton::Left);
        if clicked {
            if address_box.contains(pointer) {
                focus = Focus::Address;
            } else if alias_box.contains(pointer) {
                focus = Focus::Alias;
            } else if name_box.contains(pointer) {
                focus = Focus::Name;
            } else if button.contains(pointer) {
                connect = true;
            } else if pointer.y >= rows_top {
                focus = Focus::Hosts;
            }
        }

        // --------------------------------------------------------- draw
        clear_background(background());
        draw_rectangle(panel_x, panel_y, panel_width, panel_height, panel());
        draw_rectangle_lines(panel_x, panel_y, panel_width, panel_height, 2.0, border());

        draw_text("MAZE WARS", inner_x, panel_y + 74.0, 54.0, accent());
        draw_text(
            "pick a game on your network, a saved host, or type an address",
            inner_x,
            panel_y + 102.0,
            20.0,
            muted(),
        );

        draw_field(
            address_box,
            "Server address",
            &address,
            "192.168.1.5  or  lan",
            focus == Focus::Address,
        );
        draw_field(
            alias_box,
            "Alias for this server (optional)",
            &alias,
            "lan",
            focus == Focus::Alias,
        );
        draw_field(
            name_box,
            "Player name",
            &name,
            "your nickname",
            focus == Focus::Name,
        );

        let hovered = button.contains(pointer);
        draw_rectangle(
            button.x,
            button.y,
            button.w,
            button.h,
            if hovered {
                Color::new(0.24, 0.62, 0.58, 1.0)
            } else {
                Color::new(0.18, 0.46, 0.44, 1.0)
            },
        );
        draw_rectangle_lines(button.x, button.y, button.w, button.h, 2.0, accent());
        centred_text("CONNECT", button, 28, WHITE);

        if !error.is_empty() {
            draw_text(&error, inner_x, panel_y + 392.0, 22.0, RED);
        }

        draw_text(
            "Network games and saved hosts (press 1-9)",
            inner_x,
            panel_y + 414.0,
            20.0,
            if focus == Focus::Hosts { accent() } else { muted() },
        );

        if rows.is_empty() {
            draw_text(
                "searching the network... servers you join are remembered here",
                inner_x,
                rows_top + 20.0,
                20.0,
                muted(),
            );
        }

        // Only draw the rows that fit; the rest stay in the file.
        let visible = (((hosts_bottom - rows_top) / ROW_HEIGHT) as usize).min(rows.len());
        let mut pick: Option<usize> = None;
        let mut remove: Option<usize> = None;
        for (index, entry) in rows.iter().take(visible).enumerate() {
            let row = Rect::new(
                inner_x,
                rows_top + index as f32 * ROW_HEIGHT,
                inner_width,
                ROW_HEIGHT - 3.0,
            );
            let close = Rect::new(row.x + row.w - 22.0, row.y + 2.0, 18.0, row.h - 4.0);
            let over_row = row.contains(pointer);
            draw_rectangle(
                row.x,
                row.y,
                row.w,
                row.h,
                if over_row {
                    Color::new(0.18, 0.20, 0.25, 1.0)
                } else {
                    Color::new(0.13, 0.14, 0.18, 1.0)
                },
            );
            if index < DIGIT_KEYS.len() {
                draw_text(
                    format!("{}", index + 1),
                    row.x + 8.0,
                    row.y + 17.0,
                    20.0,
                    accent(),
                );
            }
            let measured = measure_text(&entry.detail, None, 20, 1.0);
            let address_x = row.x + row.w - 34.0 - measured.width;
            let alias_x = row.x + 28.0;
            // Keep the alias clear of the address on the right.
            let shown = head_that_fits(&entry.label, address_x - alias_x - 12.0, 20);
            let label_color = match (entry.lan, entry.joinable) {
                (_, false) => muted(),
                (true, true) => accent(),
                (false, true) => WHITE,
            };
            draw_text(&shown, alias_x, row.y + 17.0, 20.0, label_color);
            draw_text(&entry.detail, address_x, row.y + 17.0, 20.0, muted());
            // Only saved hosts can be forgotten; LAN games vanish by themselves.
            if !entry.lan {
                draw_text(
                    "x",
                    close.x + 5.0,
                    close.y + 15.0,
                    20.0,
                    if close.contains(pointer) { RED } else { muted() },
                );
            }

            if clicked && over_row {
                if !entry.lan && close.contains(pointer) {
                    remove = Some(index);
                } else if entry.joinable {
                    pick = Some(index);
                }
            }
        }
        if let Some(index) = remove {
            history.forget(&rows[index].alias);
            history.save();
        } else if let Some(index) = pick {
            address = rows[index].address.clone();
            alias = rows[index].alias.clone();
            error.clear();
        }

        draw_text(
            "Tab: next field    Enter: connect    Esc: quit",
            inner_x,
            panel_y + panel_height - 28.0,
            18.0,
            muted(),
        );
        draw_text(
            "1-9 picks a game or host while the list is selected, x forgets a host",
            inner_x,
            panel_y + panel_height - 10.0,
            18.0,
            muted(),
        );

        // ------------------------------------------------------- connect
        if connect {
            match attempt(history, &address, &alias, &name) {
                Ok(launch) => return Some(launch),
                Err(message) => error = message,
            }
        }

        next_frame().await;
    }
}

/// Validate the form and, on success, record the host before handing the
/// resolved address back to the caller.
fn attempt(history: &mut History, address: &str, alias: &str, name: &str) -> Result<Launch, String> {
    // The client uses these three characters as protocol separators.
    let name = name.trim().replace([' ', ':', ';'], "_");
    if name.is_empty() {
        return Err("enter a player name".to_string());
    }
    let address = history
        .resolve(address)
        .ok_or_else(|| "unknown alias, or not a valid address".to_string())?;

    history.remember(alias, &address);
    history.save();
    Ok(Launch { address, name })
}

fn value_mut<'a>(
    focus: Focus,
    address: &'a mut String,
    alias: &'a mut String,
    name: &'a mut String,
) -> Option<&'a mut String> {
    match focus {
        Focus::Address => Some(address),
        Focus::Alias => Some(alias),
        Focus::Name => Some(name),
        Focus::Hosts => None,
    }
}

fn draw_field(rect: Rect, label: &str, value: &str, placeholder: &str, focused: bool) {
    draw_text(label, rect.x, rect.y - 8.0, 20.0, muted());
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, field());
    draw_rectangle_lines(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        2.0,
        if focused { accent() } else { border() },
    );

    let text_x = rect.x + 10.0;
    let baseline = rect.y + rect.h / 2.0 + 8.0;
    let shown = tail_that_fits(value, rect.w - 24.0);
    if value.is_empty() {
        draw_text(placeholder, text_x, baseline, TEXT_SIZE as f32, border());
    } else {
        draw_text(&shown, text_x, baseline, TEXT_SIZE as f32, WHITE);
    }

    if focused && blink() {
        let width = measure_text(&shown, None, TEXT_SIZE, 1.0).width;
        draw_rectangle(
            text_x + width + 2.0,
            rect.y + 8.0,
            2.0,
            rect.h - 16.0,
            accent(),
        );
    }
}

/// Long input scrolls: keep the end visible, that is where the caret is.
fn tail_that_fits(value: &str, room: f32) -> String {
    let mut start = 0;
    while start < value.len() {
        let slice = &value[start..];
        if measure_text(slice, None, TEXT_SIZE, 1.0).width <= room {
            return slice.to_string();
        }
        // Step over one character, never into the middle of one.
        start += value[start..].chars().next().map_or(1, char::len_utf8);
    }
    String::new()
}

/// Same idea the other way round: drop the end of a label that is too wide.
fn head_that_fits(value: &str, room: f32, size: u16) -> String {
    let mut end = value.len();
    while end > 0 {
        let slice = &value[..end];
        if measure_text(slice, None, size, 1.0).width <= room {
            return slice.to_string();
        }
        end -= value[..end].chars().next_back().map_or(1, char::len_utf8);
    }
    String::new()
}

fn centred_text(text: &str, rect: Rect, size: u16, color: Color) {
    let measured = measure_text(text, None, size, 1.0);
    draw_text(
        text,
        rect.x + (rect.w - measured.width) / 2.0,
        rect.y + rect.h / 2.0 + measured.height / 2.0,
        size as f32,
        color,
    );
}

/// Half a second on, half a second off.
fn blink() -> bool {
    (get_time() * 2.0) as i64 % 2 == 0
}
