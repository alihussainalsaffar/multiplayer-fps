//! The 2D overlay drawn over the 3D view.
//!
//! `model` holds everything that ages (pure, tested), `style` the palette,
//! type scale and drawn icons, and the drawing is split by screen region:
//! `combat` (the crosshair area), `panels` (the corners and edges),
//! `overlays` (full-screen states) and `minimap`.

mod combat;
mod minimap;
pub mod model;
mod overlays;
mod panels;
pub mod style;

use std::cell::Cell;

use macroquad::prelude::*;

use crate::client::settings::Settings;
use crate::client::state::{ClientState, FxEvent};
use crate::game::{MatchPhase, PickupKind, Team, Weapon};

use model::*;
use style::*;

const CHAT_MAX: usize = 6;
const CHAT_LIFE: f32 = 8.0;
const NOTICE_MAX: usize = 3;
const NOTICE_LIFE: f32 = 4.5;
const TOAST_MAX: usize = 3;
const TOAST_LIFE: f32 = 1.8;
const BANNER_LIFE: f32 = 2.2;
const FRAG_LIFE: f32 = 1.6;
const SWITCH_LIFE: f32 = 1.2;

#[derive(Debug, Clone)]
struct ChatLine {
    name: String,
    team: Team,
    mine: bool,
    text: String,
}

#[derive(Debug, Clone)]
struct DeathInfo {
    killer: u32,
    killer_name: String,
    weapon: Weapon,
    headshot: bool,
    kind: FeedKind,
}

#[derive(Debug, Clone)]
struct FragConfirm {
    victim: String,
    headshot: bool,
    age: f32,
}

#[derive(Debug, Clone)]
struct Banner {
    title: &'static str,
    subtitle: &'static str,
    color: Color,
    age: f32,
}

pub struct Hud {
    fonts: Fonts,
    vignette: Texture2D,
    minimap: minimap::Minimap,
    feed: TimedLog<FeedEntry>,
    marker: HitMarker,
    numbers: DamageNumbers,
    arrows: TimedLog<DamageArrow>,
    chat: TimedLog<ChatLine>,
    notices: TimedLog<String>,
    toasts: TimedLog<PickupKind>,
    frag: Option<FragConfirm>,
    death: Option<DeathInfo>,
    banner: Option<Banner>,
    /// 1 right after being hit, decaying: the red edge flash.
    hurt_flash: f32,
    /// 1 after a dry fire, decaying: the ammo counter blinks red.
    dry_flash: f32,
    /// Seconds since the last weapon switch.
    switch_age: f32,
    /// Trailing "damage taken" segment on the health bar: (value, frame time).
    /// Held in a Cell because `draw` takes `&self` by contract.
    ghost: Cell<(f32, f32)>,
}

impl Hud {
    /// Load fonts (assets/fonts/hud.ttf, ui.ttf) falling back to macroquad's default font.
    pub async fn load() -> Hud {
        Hud {
            fonts: Fonts::load().await,
            vignette: vignette_texture(),
            minimap: minimap::Minimap::default(),
            feed: new_feed(),
            marker: HitMarker::default(),
            numbers: DamageNumbers::default(),
            arrows: TimedLog::new(ARROWS_MAX, ARROW_LIFE),
            chat: TimedLog::new(CHAT_MAX, CHAT_LIFE),
            notices: TimedLog::new(NOTICE_MAX, NOTICE_LIFE),
            toasts: TimedLog::new(TOAST_MAX, TOAST_LIFE),
            frag: None,
            death: None,
            banner: None,
            hurt_flash: 0.0,
            dry_flash: 0.0,
            switch_age: 10.0,
            ghost: Cell::new((100.0, 0.0)),
        }
    }

    /// Which of the two font files loaded (hud, ui); the preview reports it.
    pub fn fonts_loaded(&self) -> (bool, bool) {
        self.fonts.loaded()
    }

    pub fn handle(&mut self, event: &FxEvent, state: &ClientState) {
        let me = state.my_id;
        match event {
            FxEvent::HitConfirmed { damage, headshot, .. } => {
                self.marker.hit(*headshot);
                self.numbers.add(*damage, *headshot);
            }
            FxEvent::Hurt { from, damage } => {
                if let Some(from) = from {
                    self.arrows.push(DamageArrow {
                        from: *from,
                        damage: *damage,
                    });
                }
                self.hurt_flash = (self.hurt_flash + 0.35 + *damage as f32 / 60.0).min(1.0);
            }
            FxEvent::Kill {
                killer,
                victim,
                weapon,
                headshot,
            } => {
                let team_of = |id: u32| state.player(id).map(|p| p.team).unwrap_or(Team::None);
                let kind = FeedEntry::classify(*killer, *victim);
                self.feed.push(FeedEntry {
                    kind,
                    killer: state.name_of(*killer),
                    killer_team: team_of(*killer),
                    victim: state.name_of(*victim),
                    victim_team: team_of(*victim),
                    weapon: *weapon,
                    headshot: *headshot,
                    by_me: *killer == me && *victim != me,
                    on_me: *victim == me,
                    widths: Cell::new((0, 0.0, 0.0)),
                });
                if *victim == me {
                    self.death = Some(DeathInfo {
                        killer: *killer,
                        killer_name: state.name_of(*killer),
                        weapon: *weapon,
                        headshot: *headshot,
                        kind,
                    });
                    self.arrows.clear();
                    self.frag = None;
                } else if *killer == me {
                    self.marker.confirm_kill(*headshot);
                    self.frag = Some(FragConfirm {
                        victim: state.name_of(*victim),
                        headshot: *headshot,
                        age: 0.0,
                    });
                }
            }
            FxEvent::Pickup { player, kind, .. } if *player == me => self.toasts.push(*kind),
            FxEvent::Spawn { player, .. } if *player == me => {
                self.arrows.clear();
                self.hurt_flash = 0.0;
                self.ghost.set((f32::MAX, 0.0));
            }
            FxEvent::Chat { player, text } => {
                let snap = state.player(*player);
                self.chat.push(ChatLine {
                    name: state.name_of(*player),
                    team: snap.map(|p| p.team).unwrap_or(Team::None),
                    mine: *player == me,
                    text: text.chars().filter(|c| !c.is_control()).take(120).collect(),
                });
            }
            FxEvent::Announce { text } => self.notices.push(text.clone()),
            FxEvent::Switch { .. } => self.switch_age = 0.0,
            FxEvent::DryFire => self.dry_flash = 1.0,
            FxEvent::PhaseChanged { phase } => {
                self.banner = match phase {
                    MatchPhase::Live => Some(Banner {
                        title: "FIGHT",
                        subtitle: "the match is live",
                        color: ACCENT,
                        age: 0.0,
                    }),
                    MatchPhase::Warmup => Some(Banner {
                        title: "WARMUP",
                        subtitle: "frags do not count yet",
                        color: WARN,
                        age: 0.0,
                    }),
                    // The end screen carries itself; a banner would sit on it.
                    MatchPhase::Ended => None,
                };
                if *phase == MatchPhase::Live {
                    self.feed.clear();
                }
            }
            _ => {}
        }
    }

    pub fn update(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.25);
        self.feed.tick(dt);
        self.marker.tick(dt);
        self.numbers.log.tick(dt);
        self.arrows.tick(dt);
        self.chat.tick(dt);
        self.notices.tick(dt);
        self.toasts.tick(dt);
        self.hurt_flash = (self.hurt_flash - dt * 2.2).max(0.0);
        self.dry_flash = (self.dry_flash - dt * 3.0).max(0.0);
        self.switch_age += dt;
        if let Some(frag) = &mut self.frag {
            frag.age += dt;
            if frag.age > FRAG_LIFE {
                self.frag = None;
            }
        }
        if let Some(banner) = &mut self.banner {
            banner.age += dt;
            if banner.age > BANNER_LIFE {
                self.banner = None;
            }
        }
    }

    /// Draw the whole 2D overlay. Called after the 3D pass with the default camera set.
    /// `show_scores` is true while Tab is held.
    pub fn draw(&self, state: &ClientState, settings: &Settings, show_scores: bool) {
        let ui = Ui::now();
        let ended = state.phase == MatchPhase::Ended;
        let alive = state.me.alive;
        let dead_screen = !alive && !ended && state.my_snap.is_some();

        // Screen-edge washes first, under everything else.
        self.draw_washes(&ui, state);

        self.minimap.draw(&ui, state, settings);
        self.draw_match_info(&ui, state);
        self.draw_stats(&ui, state, settings);
        self.draw_feed(&ui, state);

        if alive && !ended {
            // The scoreboard sits over the crosshair; drawing both is noise.
            if !show_scores {
                self.draw_combat(&ui, state, settings);
            }
            self.draw_vitals(&ui, state);
            self.draw_ammo(&ui, state);
            self.draw_weapon_bar(&ui, state);
            self.draw_toasts(&ui);
        }
        if dead_screen {
            self.draw_death(&ui, state);
        }
        if !ended {
            self.draw_banner(&ui, state);
        }
        if show_scores || ended {
            self.draw_scoreboard(&ui, state);
        }
        self.draw_chat(&ui, state);
        if state.stalled {
            self.draw_stalled(&ui, state);
        }
    }
}
