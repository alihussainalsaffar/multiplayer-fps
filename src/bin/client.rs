//! Game client: asks for the server address and a username on the console
//! (or on a graphical launcher with `--gui`), connects, and opens the game.
//! The game itself lives in `mfps::client`.

use std::io::{self, Write as _};

use macroquad::prelude::*;

use mfps::client::menu::{settings_screen_frame, MainChoice, MainMenu, SettingsScreen};
use mfps::client::net::{connect, Connection, LinkSim};
use mfps::client::practice::{LocalServer, PracticeOptions};
use mfps::client::session::{self, SessionOptions};
use mfps::client::settings::{Settings, CHARACTER_SKINS};
use mfps::hosts::History;
use mfps::launcher;
use mfps::protocol::DEFAULT_PORT;

struct Args {
    gui: bool,
    skin: Option<u8>,
    classic: bool,
    autoplay: bool,
    /// A deliberately bad network, for trying out lag handling.
    link: LinkSim,
}

fn main() {
    let args = parse_args();
    let mut settings = Settings::load();
    if let Some(skin) = args.skin {
        settings.skin = skin;
    }
    if args.classic {
        settings.classic_render = true;
    }
    let mut history = History::load();

    if args.gui {
        // The launcher draws inside the game window, so it opens straight away.
        let conf = window_conf("maze wars", &settings);
        let options = SessionOptions {
            autoplay: args.autoplay,
            link: args.link,
        };
        macroquad::Window::from_config(conf, gui_session(history, settings, options));
        return;
    }

    // Console login: the minimum the subject asks for, and what the README shows.
    let (address, name) = console_login(&mut history);
    settings.name.clone_from(&name);
    settings.save();
    println!("Starting...");

    let connection = match connect(&address, &name, settings.skin) {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("cannot join {address}: {error}");
            std::process::exit(1);
        }
    };
    println!(
        "connected as {name} (id {}), {} on {}",
        connection.my_id,
        connection.mode.title(),
        connection.map.name
    );

    let conf = window_conf(&format!("maze wars - {name}"), &settings);
    let options = SessionOptions {
        autoplay: args.autoplay,
        link: args.link,
    };
    macroquad::Window::from_config(conf, play(connection, settings, options));
}

async fn play(connection: Connection, mut settings: Settings, options: SessionOptions) {
    // Either way out of a console session ends the program.
    let _ = session::run(connection, &mut settings, options).await;
    std::process::exit(0);
}

fn parse_args() -> Args {
    let mut args = Args {
        gui: false,
        skin: None,
        classic: false,
        autoplay: false,
        link: LinkSim::default(),
    };
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        match word.as_str() {
            "--gui" | "-g" => args.gui = true,
            "--classic" => args.classic = true,
            "--autoplay" => args.autoplay = true,
            "--sim-lag" => args.link.lag_ms = number(words.next(), "--sim-lag", "milliseconds", 0.0, 2000.0) as u32,
            "--sim-jitter" => {
                args.link.jitter_ms = number(words.next(), "--sim-jitter", "milliseconds", 0.0, 1000.0) as u32;
            }
            "--sim-loss" => args.link.loss = number(words.next(), "--sim-loss", "a percentage", 0.0, 100.0) / 100.0,
            "--skin" | "-s" => {
                args.skin = words
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|&s| s <= CHARACTER_SKINS);
                if args.skin.is_none() {
                    eprintln!("--skin expects 0 (classic eyeball) to {CHARACTER_SKINS}");
                    std::process::exit(1);
                }
            }
            "--help" | "-h" => {
                println!("usage: client [--gui] [--skin 0..={CHARACTER_SKINS}] [--classic]");
                println!();
                println!("  --gui, -g      log in on a graphical screen with saved servers");
                println!("  --skin, -s     0 is the classic floating eyeball, 1..{CHARACTER_SKINS} a character");
                println!("  --classic      draw the world as 1974-style glowing vector lines (F1 in game)");
                println!("  --autoplay     the client plays itself (a demo; also used for testing)");
                println!("  --sim-lag MS   add MS of delay each way, to try the game on a bad network");
                println!("  --sim-jitter MS  vary that delay by up to MS (reorders datagrams)");
                println!("  --sim-loss PCT   drop PCT percent of datagrams each way");
                println!("  --help, -h     show this message");
                println!();
                println!("without --gui the address and name are asked on the console.");
                println!("settings live in {}", Settings::path().display());
                println!("saved servers live in {}", History::path().display());
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown argument '{other}' (try --help)");
                std::process::exit(1);
            }
        }
    }
    args
}

/// A numeric flag value within `min..=max`, or exit with a clear message.
fn number(value: Option<String>, flag: &str, what: &str, min: f32, max: f32) -> f32 {
    value
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite() && (min..=max).contains(v))
        .unwrap_or_else(|| {
            eprintln!("{flag} expects {what} from {min} to {max}");
            std::process::exit(1);
        })
}

fn window_conf(title: &str, settings: &Settings) -> Conf {
    Conf {
        window_title: title.to_string(),
        window_width: 1280,
        window_height: 720,
        window_resizable: true,
        platform: macroquad::miniquad::conf::Platform {
            // With vsync the monitor paces the frames; without it the game's
            // own frame cap does (see client::frame).
            swap_interval: Some(if settings.vsync { 1 } else { 0 }),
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

/// The `--gui` path: a main menu, then the game. Disconnecting (or a failed
/// connection) comes back to the menu instead of ending the program.
async fn gui_session(mut history: History, mut settings: Settings, options: SessionOptions) {
    let mut main_menu = MainMenu::new();
    let mut settings_screen = SettingsScreen::new();
    loop {
        let choice = loop {
            if let Some(choice) = main_menu.frame(get_time() as f32) {
                break choice;
            }
            next_frame().await;
        };
        // Let the click that chose go, so it is not also read by the next screen.
        next_frame().await;

        match choice {
            MainChoice::Quit => std::process::exit(0),
            MainChoice::Settings => loop {
                if settings_screen_frame(&mut settings, &mut settings_screen) {
                    next_frame().await;
                    break;
                }
                next_frame().await;
            },
            MainChoice::Online => {
                let Some(launch) = launcher::run(&mut history).await else {
                    continue;
                };
                settings.name.clone_from(&launch.name);
                settings.save();
                join(&launch.address, &mut settings, options).await;
            }
            MainChoice::Practice => {
                status_frame("starting a practice server ...").await;
                let practice = PracticeOptions::default();
                match LocalServer::start(&practice) {
                    Ok(mut server) => {
                        if settings.name.is_empty() {
                            settings.name = "player".into();
                        }
                        let address = server.address.clone();
                        join(&address, &mut settings, options).await;
                        server.stop();
                    }
                    Err(error) => message_screen("cannot start a practice game", &error).await,
                }
            }
        }
    }
}

/// Connect and play until the player disconnects. Quitting ends the program.
async fn join(address: &str, settings: &mut Settings, options: SessionOptions) {
    status_frame(&format!("connecting to {address} ...")).await;
    // A freshly started practice server may need a moment to open its port;
    // connect() retries for several seconds, which covers it.
    let name = settings.name.clone();
    match connect(address, &name, settings.skin) {
        Ok(connection) => {
            if let session::Exit::Quit = session::run(connection, settings, options).await {
                std::process::exit(0);
            }
        }
        Err(error) => message_screen(&format!("cannot join {address}"), &error).await,
    }
}

/// One frame of a centred status line, painted before a blocking call.
async fn status_frame(text: &str) {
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

/// Show a message until the player presses a key (used for connection errors).
async fn message_screen(title: &str, detail: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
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
            || std::time::Instant::now() > deadline
        {
            return;
        }
    }
}
