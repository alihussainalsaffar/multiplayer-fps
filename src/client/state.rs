//! What the client knows this frame, and what happened this frame.
//!
//! This is the seam between the two halves of the client. The core (network,
//! interpolation, local movement, input) fills `ClientState` and emits
//! `FxEvent`s; the presentation (rendering, effects, HUD, sound) only ever
//! reads them. Neither half reaches into the other, which is what lets them
//! be built and tested separately.

use macroquad::math::{vec3, Vec2, Vec3};

use crate::game::mount::MountSide;
use crate::game::weapons::aim_dir;
use crate::game::projectile::GRENADES_START;
use crate::game::{GameMode, Gait, Map, MatchPhase, PickupKind, Stance, Weapon, EYE_HEIGHT};
use crate::protocol::{PlayerSnap, ProjectileKind, Shot};
use crate::rig::AnimState;

/// The player at this keyboard. Position and aim are predicted locally, so
/// moving never waits for the network; everything the server owns (health,
/// ammo, score) comes from `ClientState::my_snap`.
#[derive(Debug, Clone)]
pub struct LocalPlayer {
    pub x: f32,
    pub y: f32,
    pub yaw: f32,
    /// Up positive, clamped to the look limit.
    pub pitch: f32,
    pub alive: bool,
    /// Weapon in hand. Changes the moment a switch key is pressed; the server
    /// confirms it a moment later.
    pub weapon: Weapon,
    /// Advances with distance walked: drives the view bob and footsteps.
    pub walk_phase: f32,
    /// 0 = standing, 1 = full speed, smoothed so the bob eases in and out.
    pub speed: f32,
    /// 0..1, spikes on each shot and decays: the viewmodel kick.
    pub recoil: f32,
    /// Seconds since this player last fired.
    pub since_fire: f32,
    /// 0..1 while a reload runs.
    pub reload: Option<f32>,
    /// 0..1 while a newly selected weapon is being raised.
    pub raise: Option<f32>,
    /// Seconds until respawn while dead.
    pub respawn_in: f32,
    pub protected: bool,
    /// Standing, crouched or prone, as predicted.
    pub stance: Stance,
    /// The eye's height above the feet, easing toward the stance's so that
    /// ducking is a quick glide rather than a jump cut.
    pub eye_height: f32,
    /// Feet above the floor while jumping, and the vertical speed.
    pub lift: f32,
    pub vertical_speed: f32,
    /// Frag grenades carried, predicted between snapshots.
    pub grenades: u8,
    /// Seconds since the last grenade left this hand.
    pub since_throw: f32,
    /// Aiming down the sights: 0 at the hip, 1 with the sights fully up.
    /// Eases over the weapon's `ads_time`.
    pub aim: f32,
    /// The aim button is held and aiming is allowed right now (not while
    /// reloading, raising a weapon or dead). Sent to the server.
    pub aiming: bool,
    /// How much a scope is swaying right now, 0 (steady) to 1 (winded).
    pub sway: f32,
    /// Breath left for steadying a scope, 0..1.
    pub breath: f32,
    /// Holding breath this frame (the scope is steady).
    pub holding_breath: bool,
    /// Ran out of breath: shaky until this many seconds have passed.
    pub winded: f32,
    /// Walking, running, sprinting or sliding.
    pub gait: Gait,
    /// 0..1 eased blend toward the sprint pose (gun lowered), for drawing.
    pub sprint: f32,
    /// Slide progress: 1 as a slide starts, falling to 0 as it ends.
    pub slide: f32,
    /// Braced on a wall edge, and on which side the edge is (for the lean).
    pub mounted: Option<MountSide>,
    /// 0..1 eased blend toward the mounted pose, for drawing.
    pub mount: f32,
    /// Aimed at an edge that can take a mount right now (the HUD's prompt).
    pub can_mount: bool,
    /// Melee strike progress: 1 as a strike starts, falling to 0 over
    /// MELEE_TIME, for the viewmodel.
    pub melee: f32,
}

impl LocalPlayer {
    pub fn new(x: f32, y: f32) -> LocalPlayer {
        LocalPlayer {
            x,
            y,
            yaw: 0.0,
            pitch: 0.0,
            alive: false,
            weapon: Weapon::Pistol,
            walk_phase: 0.0,
            speed: 0.0,
            recoil: 0.0,
            since_fire: 10.0,
            reload: None,
            raise: None,
            respawn_in: 0.0,
            protected: false,
            stance: Stance::Stand,
            eye_height: EYE_HEIGHT,
            lift: 0.0,
            vertical_speed: 0.0,
            grenades: GRENADES_START,
            since_throw: 10.0,
            aim: 0.0,
            aiming: false,
            sway: 0.0,
            breath: 1.0,
            holding_breath: false,
            winded: 0.0,
            gait: Gait::Run,
            sprint: 0.0,
            slide: 0.0,
            mounted: None,
            mount: 0.0,
            can_mount: false,
            melee: 0.0,
        }
    }

    /// The camera position: follows crouching, going prone and jumping.
    pub fn eye(&self) -> Vec3 {
        vec3(self.x, self.eye_height + self.lift, self.y)
    }

    /// How far aim-down-sights has zoomed the view: 1 at the hip, the
    /// weapon's `ads_zoom` fully aimed, eased in between. Divide the field
    /// of view by this (see `zoomed_fov`).
    pub fn zoom(&self) -> f32 {
        let t = self.aim * self.aim * (3.0 - 2.0 * self.aim);
        1.0 + (self.weapon.spec().ads_zoom - 1.0) * t
    }

    /// The vertical field of view (radians) for a hip-fire field of view,
    /// narrowed by the current zoom so the image magnifies by exactly it.
    pub fn zoomed_fov(&self, hip_fov: f32) -> f32 {
        2.0 * ((hip_fov * 0.5).tan() / self.zoom()).atan()
    }

    /// How much to scale look input while aiming: matched to the zoom, so
    /// the view moves the same distance on screen at any magnification,
    /// times the player's ADS sensitivity (1.0 = exactly matched).
    pub fn look_scale(&self, ads_sensitivity: f32) -> f32 {
        (1.0 + (ads_sensitivity - 1.0) * self.aim) / self.zoom()
    }

    /// Sights fully up: shots get the aimed spread.
    pub fn aimed(&self) -> bool {
        self.aim >= 0.999
    }

    /// Is this player off the ground?
    pub fn airborne(&self) -> bool {
        self.lift > 0.0
    }

    /// Unit look direction.
    pub fn look(&self) -> Vec3 {
        aim_dir(self.yaw, self.pitch)
    }
}

/// Another player, ready to draw.
#[derive(Debug, Clone)]
pub struct RemotePlayer {
    /// The latest authoritative data: name, health, weapon, skin, team, flags.
    pub snap: PlayerSnap,
    /// Interpolated between snapshots for smooth drawing.
    pub x: f32,
    pub y: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// Walk, aim, recoil and death, ready to hand to `HumanoidRig::append_posed`.
    pub anim: AnimState,
}

/// A rocket in flight, interpolated for drawing.
#[derive(Debug, Clone, Copy)]
pub struct RocketView {
    /// A rocket or a frag grenade.
    pub kind: ProjectileKind,
    pub id: u32,
    pub pos: Vec3,
    pub dir: Vec3,
    pub owner: u32,
}

#[derive(Debug, Clone)]
pub struct ClientState {
    pub my_id: u32,
    pub mode: GameMode,
    pub map: Map,
    pub me: LocalPlayer,
    /// The server's latest word on this player (None until the first snapshot).
    pub my_snap: Option<PlayerSnap>,
    /// Everyone else, interpolated.
    pub remotes: Vec<RemotePlayer>,
    /// Every player including this one, latest snapshot, for the scoreboard.
    pub scoreboard: Vec<PlayerSnap>,
    /// Availability of each pickup spot, same order as `map.pickups`.
    pub pickups: Vec<bool>,
    pub rockets: Vec<RocketView>,
    pub phase: MatchPhase,
    /// Seconds left in the current phase, counted down between snapshots.
    pub time_left: f32,
    pub team_score: (i32, i32),
    /// Round trip to the server in milliseconds.
    pub ping_ms: u32,
    /// The server time (ms) that other players are drawn at this frame:
    /// what a shot is aimed at, sent with FIRE for lag compensation.
    pub view_ms: u32,
    /// Share of recent snapshots lost on the way, 0..100, for the net graph.
    pub packet_loss: f32,
    /// Frames per second, smoothed so the number is readable.
    pub fps: f32,
    /// Seconds since the game window opened; drives idle animations.
    pub time: f32,
    /// Some while the chat line is open for typing.
    pub chat_input: Option<String>,
    /// True while the connection looks lost (no snapshot for a while).
    pub stalled: bool,
}

impl ClientState {
    pub fn new(my_id: u32, mode: GameMode, map: Map) -> ClientState {
        let pickups = vec![true; map.pickups.len()];
        ClientState {
            my_id,
            mode,
            map,
            me: LocalPlayer::new(1.5, 1.5),
            my_snap: None,
            remotes: Vec::new(),
            scoreboard: Vec::new(),
            pickups,
            rockets: Vec::new(),
            phase: MatchPhase::Warmup,
            time_left: 0.0,
            team_score: (0, 0),
            ping_ms: 0,
            view_ms: 0,
            packet_loss: 0.0,
            fps: 0.0,
            time: 0.0,
            chat_input: None,
            stalled: false,
        }
    }

    /// Anyone's latest data by id, this player included.
    pub fn player(&self, id: u32) -> Option<&PlayerSnap> {
        self.scoreboard.iter().find(|p| p.id == id)
    }

    /// A player's display name, or a placeholder for someone who left.
    pub fn name_of(&self, id: u32) -> String {
        self.player(id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| if id == 0 { "world".into() } else { format!("#{id}") })
    }

    /// Where a player is right now, as drawn: predicted for us, interpolated
    /// for everyone else.
    pub fn position_of(&self, id: u32) -> Option<Vec2> {
        if id == self.my_id {
            return Some(Vec2::new(self.me.x, self.me.y));
        }
        self.remotes
            .iter()
            .find(|r| r.snap.id == id)
            .map(|r| Vec2::new(r.x, r.y))
    }
}

/// Something that happened this frame. The core emits these; effects, the
/// HUD and sound each react to the ones they care about.
#[derive(Debug, Clone, PartialEq)]
pub enum FxEvent {
    /// A shot to draw and hear. `mine` is true for this player's own shots,
    /// which are emitted locally the moment the trigger is pulled (the server's
    /// echo of them is dropped, so there is never a double tracer).
    Shot { shot: Shot, mine: bool },
    /// One of our shots landed.
    HitConfirmed {
        victim: u32,
        damage: i32,
        headshot: bool,
    },
    /// We were hit. `from` is where the shooter stood, for the direction arrow.
    Hurt { from: Option<Vec2>, damage: i32 },
    Kill {
        killer: u32,
        victim: u32,
        weapon: Weapon,
        headshot: bool,
        /// A frag grenade did it.
        grenade: bool,
        /// A melee strike did it.
        melee: bool,
    },
    /// Someone swung a melee strike (ours is emitted the moment we swing).
    Melee { player: u32 },
    Pickup {
        player: u32,
        spot: u16,
        kind: PickupKind,
    },
    Spawn { player: u32, x: f32, y: f32 },
    Explosion { pos: Vec3 },
    Chat { player: u32, text: String },
    Announce { text: String },
    /// Local: this player started reloading.
    Reload { weapon: Weapon },
    /// Local: this player selected another weapon.
    Switch { weapon: Weapon },
    /// Local: the trigger was pulled on an empty weapon.
    DryFire,
    /// A step, for footstep sounds. `mine` for this player's own feet.
    Footstep { pos: Vec3, mine: bool },
    PhaseChanged { phase: MatchPhase },
}
