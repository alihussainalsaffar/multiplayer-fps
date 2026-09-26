//! The 2D overlay drawn over the 3D view.
//!
//! `model` holds everything that ages (pure, tested), `style` the palette,
//! type scale and drawn icons, and the drawing is split by screen region:
//! `combat` (the crosshair area), `panels` (the corners and edges),
//! `status` (grenades, stance, net graph), `medals` (the medal banner),
//! `overlays` (full-screen states), `summary` (the personal end-of-match
//! panel), `minimap` and `scope` (a scoped gun's view once it is up).

mod combat;
mod medals;
mod minimap;
pub mod model;
mod overlays;
mod panels;
pub mod scope;
mod status;
pub mod style;
mod summary;

use std::cell::{Cell, RefCell};

use macroquad::prelude::*;

use crate::client::settings::Settings;
use crate::client::state::{ClientState, FxEvent};
use crate::client::stats::Medal;
use crate::game::{MatchPhase, PickupKind, Team, Weapon};

pub use model::MatchSummary;
use model::*;
use style::*;

const CHAT_MAX: usize = 6;
const CHAT_LIFE: f32 = 8.0;
const NOTICE_MAX: usize = 3;
const NOTICE_LIFE: f32 = 4.5;
const TOAST_MAX: usize = 3;
const TOAST_LIFE: f32 = 1.8;
const BANNER_LIFE: f32 = 2.2;
/// The scope lens drifts at most this far off the reticle (design pixels).
const DRIFT_LIMIT_PX: f32 = scope::DRIFT_LIMIT;
const FRAG_LIFE: f32 = 1.6;
const SWITCH_LIFE: f32 = 1.2;

#[derive(Debug, Clone)]
struct ChatLine {
    name: String,
    team: Team,
    mine: bool,
    /// Sent to the team only ("(team) " stripped from `text`).
    team_only: bool,
    text: String,
}

#[derive(Debug, Clone)]
struct DeathInfo {
    killer: u32,
    killer_name: String,
    weapon: Weapon,
    headshot: bool,
    grenade: bool,
    melee: bool,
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
    scope: scope::Scope,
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
    /// Medal banners waiting their turn, and every medal this match.
    medals: MedalQueue,
    medal_tally: MedalTally,
    /// This player's numbers for the results screen, from `set_stats`.
    summary: Option<MatchSummary>,
    /// The match is over: medals still count but no longer pop up.
    match_over: bool,
    /// Grenade count last drawn, when it last changed, and whether it rose.
    grenade_seen: Cell<(u8, f32, bool)>,
    /// The scope's parallax: the view's yaw and pitch and the time last
    /// drawn, and how far the lens has drifted off the reticle (pixels).
    scope_drift: Cell<(f32, f32, f32, Vec2)>,
    /// When spawn protection was first seen on (HUD clock), for its ring.
    protected_since: Cell<Option<f32>>,
    /// The breath bar's fade (0..1) and the time it was last eased.
    breath_fade: Cell<(f32, f32)>,
    /// Ping and frame history, sampled every frame in `draw`.
    net: RefCell<NetGraph>,
    /// The small top-right panel with ping, loss, FPS and snapshot health.
    pub show_net_graph: bool,
    /// What the grenade counter's key cap says.
    pub throw_key: String,
    /// What the "mount" prompt's key cap says (shown when a mount is possible).
    pub mount_key: String,
    /// The mount prompt and tag fade in and out: (prompt, tag), 0..1.
    mount_fade: Cell<(f32, f32)>,
}

impl Hud {
    /// Load fonts (assets/fonts/hud.ttf, ui.ttf) falling back to macroquad's default font.
    pub async fn load() -> Hud {
        Hud {
            fonts: Fonts::load().await,
            vignette: vignette_texture(),
            scope: scope::Scope::new(),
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
            medals: MedalQueue::default(),
            medal_tally: MedalTally::default(),
            summary: None,
            match_over: false,
            grenade_seen: Cell::new((u8::MAX, f32::NEG_INFINITY, false)),
            scope_drift: Cell::new((0.0, 0.0, f32::NEG_INFINITY, Vec2::ZERO)),
            breath_fade: Cell::new((0.0, f32::NEG_INFINITY)),
            protected_since: Cell::new(None),
            net: RefCell::new(NetGraph::default()),
            show_net_graph: false,
            throw_key: "G".to_string(),
            mount_key: "Mouse 4".to_string(),
            mount_fade: Cell::new((0.0, 0.0)),
        }
    }

    /// Queue a medal banner (and count it for the results screen).
    pub fn medal(&mut self, medal: Medal) {
        self.medal_tally.add(medal);
        if !self.match_over {
            self.medals.push(medal);
        }
    }

    /// This player's match numbers for the results screen. Cheap: call it
    /// every frame while the match is over, or once when it ends.
    pub fn set_stats(&mut self, summary: MatchSummary) {
        self.summary = Some(summary);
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
                grenade,
                melee,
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
                    grenade: *grenade,
                    melee: *melee,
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
                        grenade: *grenade,
                        melee: *melee,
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
                let (team_only, text) = team_chat(text);
                self.chat.push(ChatLine {
                    name: state.name_of(*player),
                    team: snap.map(|p| p.team).unwrap_or(Team::None),
                    mine: *player == me,
                    team_only,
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
                        subtitle: panels::WARMUP_NOTE,
                        color: WARN,
                        age: 0.0,
                    }),
                    // The end screen carries itself; a banner would sit on it.
                    MatchPhase::Ended => None,
                };
                self.match_over = *phase == MatchPhase::Ended;
                match phase {
                    MatchPhase::Live => {
                        self.feed.clear();
                        // A fresh match: the last one's medals and numbers go.
                        self.medals.clear();
                        self.medal_tally.clear();
                        self.summary = None;
                    }
                    // Banners still waiting would pop up on the next match.
                    MatchPhase::Ended => self.medals.clear(),
                    MatchPhase::Warmup => {}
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
        self.medals.tick(dt);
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

    /// Just the scope overlay, as `draw` puts it under everything else, for
    /// a caller that draws no other HUD (the render preview).
    pub fn draw_scope(&self, state: &ClientState) {
        self.draw_scope_with(&Ui::now(), state);
    }

    fn draw_scope_with(&self, ui: &Ui, state: &ClientState) {
        let me = &state.me;
        let spec = me.weapon.spec();
        let s = scope_alpha(spec.scoped, me.aim);
        let drift = self.scope_drift(ui, state, s > 0.0);
        if s <= 0.0 {
            self.breath_fade.set((0.0, state.time));
            return;
        }
        self.scope.draw(ui, s, drift);
        let r = scope::radius(ui, s);
        // The next shot charging.
        let ready = me.since_fire / spec.interval.max(1e-3);
        scope::draw_readiness(ui, r, ready, me.since_fire - spec.interval, s);
        // Breath, while it is held or coming back.
        let breath = scope::Breath {
            left: me.breath,
            holding: me.holding_breath,
            winded: me.winded > 0.0,
        };
        let wanted = breath.holding || breath.winded || breath.left < 0.995;
        let (fade, last) = self.breath_fade.get();
        let dt = (state.time - last).clamp(0.0, 0.25);
        let fade = if wanted { (fade + dt * 6.0).min(1.0) } else { (fade - dt * 2.5).max(0.0) };
        self.breath_fade.set((fade, state.time));
        scope::draw_breath(ui, r, breath, fade * s);
    }

    /// How far the scope's lens trails the view as it turns, screen pixels:
    /// the lens swings against the turn, a little, and settles back. Only
    /// tracked while `scoped`; otherwise it rests at zero.
    fn scope_drift(&self, ui: &Ui, state: &ClientState, scoped: bool) -> Vec2 {
        let me = &state.me;
        let (yaw, pitch, last, drift) = self.scope_drift.get();
        let dt = state.time - last;
        let drift = if scoped && dt > 0.0 && dt < 0.25 {
            let turn = vec2(
                crate::client::render::viewmodel::angle_delta(me.yaw, yaw),
                me.pitch - pitch,
            ) / dt;
            // Turning right the lens lags left; looking up it lags down.
            let limit = ui.px(DRIFT_LIMIT_PX);
            let want = (vec2(-turn.x, turn.y) * ui.px(9.0)).clamp_length_max(limit);
            drift + (want - drift) * (1.0 - (-dt * 9.0).exp())
        } else if scoped {
            drift
        } else {
            Vec2::ZERO
        };
        self.scope_drift.set((me.yaw, me.pitch, state.time, drift));
        drift
    }

    /// Draw the whole 2D overlay. Called after the 3D pass with the default camera set.
    /// `show_scores` is true while Tab is held.
    pub fn draw(&self, state: &ClientState, settings: &Settings, show_scores: bool) {
        let ui = Ui::now();
        let ended = state.phase == MatchPhase::Ended;
        let alive = state.me.alive;
        let dead_screen = !alive && !ended && state.my_snap.is_some();
        // Sampled whether shown or not, so turning the graph on shows history.
        self.net.borrow_mut().sample(state.time, state.ping_ms, state.stalled);

        // A scoped gun's view first: everything else reads over its black
        // surround, the hurt washes included.
        if alive && !ended {
            self.draw_scope_with(&ui, state);
        }
        // Screen-edge washes next, under everything else.
        self.draw_washes(&ui, state);

        self.minimap.draw(&ui, state, settings);
        self.draw_match_info(&ui, state);
        if !self.show_net_graph {
            self.draw_stats(&ui, state, settings);
        }
        self.draw_feed(&ui, state);

        if alive && !ended {
            // The scoreboard sits over the crosshair; drawing both is noise.
            if !show_scores {
                self.draw_combat(&ui, state, settings);
                self.draw_mount(&ui, state);
            }
            self.draw_vitals(&ui, state);
            self.draw_stance(&ui, state);
            self.draw_ammo(&ui, state);
            self.draw_grenades(&ui, state);
            self.draw_weapon_bar(&ui, state);
            self.draw_toasts(&ui);
        }
        if dead_screen {
            self.draw_death(&ui, state);
        }
        if !ended {
            self.draw_medal(&ui, state.time);
            self.draw_banner(&ui, state);
        }
        if show_scores || ended {
            self.draw_scoreboard(&ui, state);
        }
        self.draw_chat(&ui, state);
        if state.stalled {
            self.draw_stalled(&ui, state);
        }
        if self.show_net_graph {
            self.draw_net_graph(&ui, state);
        }
    }
}
