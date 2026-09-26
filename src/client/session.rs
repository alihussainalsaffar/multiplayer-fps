//! One connected game: the main loop.
//!
//! Each frame: read input, take in whatever the network delivered, move the
//! local player, place everyone else, then hand the frame's events to effects,
//! HUD and sound and draw. The order matters: input before the network so a
//! shot fired this frame is predicted against this frame's world, and the
//! network before interpolation so remote players use the newest snapshot.

use std::time::Instant;

use macroquad::math::{vec2, vec3};
use macroquad::prelude::*;

use super::announcer::{outcome, Announcer, Outcome};
use super::audio::Audio;
use super::autopilot::Autopilot;
use super::effects::Effects;
use super::frame::FramePacer;
use super::hud::{Hud, MatchSummary};
use super::input::{Action, Input};
use super::interp::Interp;
use super::local::LocalControl;
use super::menu::{MenuAction, PauseMenu};
use super::music::{self, Track};
use super::net::{Connection, Incoming, LinkSim, Net};
use super::render::Renderer;
use super::settings::Settings;
use super::state::{ClientState, FxEvent};
use super::stats::Stats;
use crate::game::MatchPhase;
use crate::protocol::{ClientMessage, Event, Snapshot};

/// If our predicted position and the server's disagree by more than this for
/// longer than `DRIFT_GRACE`, the server has refused our movement (a wall we
/// clipped, a validation we failed): snap back to where it says we are.
const DRIFT_LIMIT: f32 = 1.5;
const DRIFT_GRACE: f32 = 0.5;

/// How to run a session, beyond the connection and the settings.
#[derive(Debug, Clone, Copy, Default)]
pub struct SessionOptions {
    /// The client plays itself (see `autopilot`): demos, footage, and
    /// end-to-end tests that do not depend on real keyboard focus.
    pub autoplay: bool,
    /// Simulated lag and loss (`--sim-lag`, `--sim-loss`); inactive by default.
    pub link: LinkSim,
}

pub enum Exit {
    /// The window was closed, or Quit game was chosen.
    Quit,
    /// The player chose Main menu in the pause menu.
    MainMenu,
}

pub async fn run(connection: Connection, settings: &mut Settings, options: SessionOptions) -> Exit {
    // macroquad batches geometry into a 10k-vertex buffer by default and
    // silently truncates anything larger; a level's wall mesh is bigger.
    gl_set_drawcall_buffer_capacity(65536, 98304);
    // Closing the window should still say BYE, so the server frees the slot
    // at once instead of after its timeout.
    prevent_quit();

    let Connection {
        socket,
        my_id,
        mode,
        map,
    } = connection;
    let mut state = ClientState::new(my_id, mode, map);
    let mut net = Net::new(socket);
    net.simulate(options.link);
    let mut interp = Interp::new();
    let mut local = LocalControl::new();
    let mut input = Input::new();
    let mut renderer = Renderer::load(&state.map, settings).await;
    let mut effects = Effects::new();
    let mut hud = Hud::load().await;
    let mut audio = Audio::load().await;
    let mut announcer = Announcer::load().await;
    music::load().await;
    let mut pacer = FramePacer::new(if settings.vsync { 0 } else { settings.fps_cap });
    let clock = Instant::now();
    let mut positioned = false;
    let mut drifting_for = 0.0f32;
    let mut fx: Vec<FxEvent> = Vec::new();
    let mut menu = PauseMenu::new();
    let mut autopilot = options.autoplay.then(Autopilot::default);
    let mut stats = Stats::load();

    input.grab_mouse(true);

    loop {
        let dt = get_frame_time().min(0.05);
        state.time += dt;
        let local_ms = clock.elapsed().as_secs_f64() * 1000.0;
        fx.clear();

        // With the menu open the game keeps running (it is multiplayer), but
        // the keyboard and mouse belong to the menu.
        let mut intent = if menu.is_open() {
            Default::default()
        } else if let Some(pilot) = autopilot.as_mut() {
            // Escape and the window still belong to the person watching.
            let mut intent = pilot.intent(&state, dt);
            intent.escape = is_key_pressed(KeyCode::Escape);
            intent
        } else {
            input.read(settings, &mut state.chat_input, dt)
        };
        // Only ever nudges stick aim; a mouse is never assisted.
        input.apply_aim_assist(&mut intent, &state);
        // Looking while aimed: slowed with the zoom so it feels the same.
        let look = state.me.look_scale(settings.ads_sensitivity);
        intent.turn *= look;
        intent.look_up *= look;
        if intent.escape {
            menu.open();
            input.grab_mouse(false);
        }
        crate::client::display::handle_toggle_key(settings);
        if intent.toggle_classic {
            settings.classic_render = !settings.classic_render;
            settings.save();
        }
        if intent.toggle_fps {
            // F3 cycles: FPS counter, FPS plus the network graph, nothing.
            (settings.show_fps, settings.show_net_graph) = match (settings.show_fps, settings.show_net_graph) {
                (false, _) => (true, false),
                (true, false) => (true, true),
                (true, true) => (false, false),
            };
            settings.save();
        }

        for incoming in net.poll() {
            match incoming {
                Incoming::Snapshot(snapshot) => {
                    apply_snapshot(&mut state, &mut net, &mut local, &snapshot, &mut positioned, &mut fx);
                    interp.push(snapshot, local_ms);
                }
                // Our own shots were drawn when fired; the echo would double them.
                Incoming::Shot(shot) if shot.shooter != state.my_id => {
                    interp.recoil(shot.shooter);
                    fx.push(FxEvent::Shot { shot, mine: false });
                }
                Incoming::Shot(_) => {}
            }
        }

        local.update(&mut state, &intent, dt, &net, &mut fx);
        correct_drift(&mut state, &mut drifting_for, dt);
        interp.update(&mut state, local_ms, dt, &mut fx);

        // The phase clock only arrives with snapshots; count it down between them.
        state.time_left = (state.time_left - dt).max(0.0);
        state.ping_ms = net.rtt_ms();
        state.packet_loss = net.loss_percent();
        state.stalled = net.stalled();
        // Sent dead or alive: the server ignores a dead player's position,
        // and the stream is what keeps the connection from timing out.
        net.tick(&state.me);

        for event in &fx {
            if let FxEvent::Melee { player } = event {
                interp.melee(*player);
            }
            input.on_fx(event, &state);
            // A toggled crouch does not follow the player into the next life.
            if matches!(event, FxEvent::Spawn { player, .. } if *player == state.my_id) {
                input.reset_stance();
            }
            // Warmup kills are practice: no medals, no stats.
            if state.phase == MatchPhase::Live || matches!(event, FxEvent::PhaseChanged { .. }) {
                stats.handle(event, &state);
            }
            if matches!(event, FxEvent::PhaseChanged { phase: MatchPhase::Ended }) {
                stats.save_match(outcome(&state) == Outcome::Win);
            }
            effects.handle(event, &state);
            hud.handle(event, &state);
            audio.handle(event, &state, settings);
        }
        let medals = stats.take_medals();
        announcer.medals(&medals);
        for medal in medals {
            hud.medal(medal);
        }
        announcer.follow_match(&state);
        announcer.update(dt, settings);
        if state.phase == MatchPhase::Ended {
            hud.set_stats(MatchSummary::from_tally(&stats.this_match));
        }
        hud.show_net_graph = settings.show_net_graph;
        hud.throw_key = input.label(Action::ThrowGrenade);
        hud.mount_key = input.label(Action::Mount);
        effects.update(dt, &state);
        hud.update(dt);
        audio.update(dt, &state, settings);

        renderer.draw(&state, &effects, settings);
        hud.draw(&state, settings, intent.show_scores);

        match menu.frame(settings) {
            Some(MenuAction::Resume) => input.grab_mouse(true),
            Some(MenuAction::QuitGame) => {
                net.send(&ClientMessage::Bye);
                return Exit::Quit;
            }
            Some(MenuAction::MainMenu) => {
                net.send(&ClientMessage::Bye);
                input.grab_mouse(false);
                return Exit::MainMenu;
            }
            Some(MenuAction::SettingsChanged) => {
                pacer.set_cap(if settings.vsync { 0 } else { settings.fps_cap });
            }
            None => {}
        }

        if is_quit_requested() {
            net.send(&ClientMessage::Bye);
            return Exit::Quit;
        }

        // The battle track in play, quieter in warmup and on the results;
        // the pause menu has its own, calmer one.
        music::set_volume(settings.music());
        if menu.is_open() {
            music::play(Some(Track::Pause), 1.0);
        } else {
            let level = match state.phase {
                MatchPhase::Live => 1.0,
                MatchPhase::Warmup => 0.75,
                MatchPhase::Ended => 0.6,
            };
            music::play(Some(Track::Battle), level);
        }
        music::update(dt);

        pacer.end_frame();
        state.fps = pacer.fps();
        next_frame().await;
    }
}

/// Fold a fresh snapshot into the state and turn its new events into
/// `FxEvent`s for effects, HUD and sound.
fn apply_snapshot(
    state: &mut ClientState,
    net: &mut Net,
    local: &mut LocalControl,
    snapshot: &Snapshot,
    positioned: &mut bool,
    fx: &mut Vec<FxEvent>,
) {
    if snapshot.phase != state.phase {
        fx.push(FxEvent::PhaseChanged {
            phase: snapshot.phase,
        });
    }
    state.phase = snapshot.phase;
    state.time_left = snapshot.time_left;
    state.team_score = snapshot.team_score;
    state.pickups.clone_from(&snapshot.pickups);
    state.scoreboard.clone_from(&snapshot.players);
    state.my_snap = snapshot.players.iter().find(|p| p.id == state.my_id).cloned();

    // Start where the server put us, the first time we hear of ourselves alive.
    if !*positioned {
        if let Some(me) = state.my_snap.clone().filter(|m| m.alive()) {
            local.respawned(state, me.x, me.y);
            state.me.yaw = me.yaw;
            *positioned = true;
        }
    }

    for event in net.fresh_events(snapshot) {
        match event {
            Event::Kill {
                killer,
                victim,
                weapon,
                headshot,
                grenade,
                melee,
            } => fx.push(FxEvent::Kill {
                killer,
                victim,
                weapon,
                headshot,
                grenade,
                melee,
            }),
            // Our own strike was shown the moment we swung.
            Event::Swing { player } if player != state.my_id => fx.push(FxEvent::Melee { player }),
            Event::Swing { .. } => {}
            Event::Hit {
                shooter,
                victim,
                damage,
                headshot,
            } => {
                if shooter == state.my_id && victim != state.my_id {
                    fx.push(FxEvent::HitConfirmed {
                        victim,
                        damage,
                        headshot,
                    });
                }
                if victim == state.my_id {
                    // Our own rocket has no direction to point at.
                    let from = (shooter != state.my_id)
                        .then(|| state.position_of(shooter))
                        .flatten();
                    fx.push(FxEvent::Hurt { from, damage });
                }
            }
            Event::Pickup { player, spot } => {
                if let Some(p) = state.map.pickups.get(spot as usize) {
                    fx.push(FxEvent::Pickup {
                        player,
                        spot,
                        kind: p.kind,
                    });
                }
            }
            Event::Spawn { player, x, y, yaw } => {
                if player == state.my_id {
                    local.respawned(state, x, y);
                    state.me.yaw = yaw;
                    *positioned = true;
                }
                fx.push(FxEvent::Spawn { player, x, y });
            }
            Event::Explosion { x, y, z } => fx.push(FxEvent::Explosion { pos: vec3(x, y, z) }),
            Event::Chat { player, team, text } => {
                // Team lines are for the speaker's team; everyone else skips them.
                let same_team = state.player(player).map(|p| p.team) == state.my_snap.as_ref().map(|m| m.team);
                if !team || same_team {
                    let text = if team { format!("(team) {text}") } else { text };
                    fx.push(FxEvent::Chat { player, text });
                }
            }
            Event::Announce { text } => fx.push(FxEvent::Announce { text }),
        }
    }
}

/// Snap back to the server's position if ours has wandered off for too long.
fn correct_drift(state: &mut ClientState, drifting_for: &mut f32, dt: f32) {
    let Some(server) = state.my_snap.as_ref().filter(|s| s.alive() && state.me.alive) else {
        *drifting_for = 0.0;
        return;
    };
    let apart = vec2(server.x - state.me.x, server.y - state.me.y).length();
    if apart > DRIFT_LIMIT {
        *drifting_for += dt;
        if *drifting_for > DRIFT_GRACE {
            state.me.x = server.x;
            state.me.y = server.y;
            *drifting_for = 0.0;
        }
    } else {
        *drifting_for = 0.0;
    }
}
