//! Front-end preview: the main menu, the multiplayer menu and the match setup
//! screen (vs bots and hosting), saved as PNGs.
//!
//!   cargo run --example menu_preview -- [--shots DIR] [--size WxH]
//!
//! Without `--shots` it cycles the screens every few seconds for a look.
//! With it, each screen is drawn for a moment, saved, and the program exits.

use macroquad::prelude::*;
use mfps::client::menu::{MainMenu, MultiplayerMenu, SetupScreen};
use mfps::client::practice::{Hosting, MapChoice};
use mfps::client::settings::Settings;
use mfps::game::arena::ArenaSize;
use mfps::game::Theme;

fn arg(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn conf() -> Conf {
    let (w, h) = arg("--size")
        .and_then(|s| s.split_once('x').map(|(w, h)| (w.parse().ok(), h.parse().ok())))
        .and_then(|(w, h)| Some((w?, h?)))
        .unwrap_or((1280, 720));
    Conf {
        window_title: "menu preview".into(),
        window_width: w,
        window_height: h,
        ..Default::default()
    }
}

#[macroquad::main(conf)]
async fn main() {
    let shots = arg("--shots");
    // A scratch settings value: nothing here is saved over the player's own.
    let mut settings = Settings {
        name: "alice".into(),
        ..Settings::default()
    };
    let mut crypt = settings.clone();
    crypt.last_match.map = MapChoice::File("mazes/crypt.map".into());
    crypt.last_match.theme = Some(Theme::Dungeon);
    crypt.last_match.bots = 8;
    let mut arena = settings.clone();
    arena.last_match.map = MapChoice::Arena(ArenaSize::Large);
    arena.last_match.seed = 4242;

    let mut main_menu = MainMenu::new();
    let mut multiplayer = MultiplayerMenu::new();
    let mut bots = SetupScreen::new(&settings, Hosting::Private);
    let mut crypt_screen = SetupScreen::new(&crypt, Hosting::Private);
    let mut host = SetupScreen::new(&arena, Hosting::Public);

    let names = ["menu-main", "menu-multiplayer", "menu-setup-bots", "menu-setup-crypt", "menu-host"];
    let mut scene = 0;
    let mut frames = 0;
    loop {
        let t = get_time() as f32;
        // The setup screens save the settings file when Start is pressed; a
        // preview never presses it.
        match scene {
            0 => {
                main_menu.frame(t);
            }
            1 => {
                multiplayer.frame(t);
            }
            2 => {
                bots.frame(&mut settings);
            }
            3 => {
                crypt_screen.frame(&mut crypt);
            }
            _ => {
                host.frame(&mut arena);
            }
        }
        frames += 1;
        let hold = if shots.is_some() { 20 } else { 240 };
        if frames >= hold {
            if let Some(dir) = &shots {
                let path = format!("{dir}/{}.png", names[scene]);
                get_screen_data().export_png(&path);
                println!("saved {path}");
                if scene + 1 == names.len() {
                    return;
                }
            }
            frames = 0;
            scene = (scene + 1) % names.len();
        }
        next_frame().await;
    }
}
