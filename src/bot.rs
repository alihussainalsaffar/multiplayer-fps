//! AI opponents: a self-contained bot brain.
//!
//! No sockets, no clock and no world state live here, so the brain can be
//! unit tested on a hand-made maze. The server hands a bot a [`BotView`] of
//! what it can know, and applies the [`BotAction`] it returns through the
//! same code paths as a human's messages: a bot asks to fire along an aim,
//! exactly like a client's FIRE, and never deals damage itself.
//!
//! Per tick: react to an enemy in sight (with a reaction delay and
//! skill-dependent aim error), pick the weapon for the range, strafe while
//! fighting, go for health when hurt, hunt where an enemy was last seen, and
//! otherwise follow its [`Role`] over BFS routes through the maze. Now and
//! then a bot crouches to shoot at range, lobs a grenade at someone at middle
//! distance, or hops; it sprints to far goals, slides into a fight met at a
//! sprint, and walks quietly while guarding.
//!
//! Playing as a team: the server tells each bot where its friends are, where
//! their routes end and whom they are fighting. A bot picks destinations away
//! from all of that and towards parts of the map nobody has walked lately,
//! goes another way rather than trail a friend down a corridor, and leaves an
//! enemy two friends are already fighting to them, working round to a flank
//! instead - unless it is being shot at, which always comes first.

use std::collections::VecDeque;

use crate::game::mount::MELEE_COOLDOWN;
use crate::game::movement::slide;
use crate::game::projectile::{GRENADE_SPEED, THROW_LIFT};
use crate::game::rng::Rng;
use crate::game::trace::{clear_line, Target, BODY_RADIUS};
use crate::game::{
    Gait, Stance, Weapon, GRAVITY, JUMP_VELOCITY, MAX_HEALTH, SLIDE_COOLDOWN, SLIDE_SPEED,
    SLIDE_TIME, SPRINT_SPEED, SPRINT_TO_FIRE, WALK_SPEED,
};
use crate::maze::Maze;
use crate::server::WeaponSlot;
use macroquad::math::vec2;

/// Tiles per second at a run. Below the human MOVE_SPEED of 3.2 so a player
/// can always break away from a bot that is chasing them; the gaits scale it
/// exactly as they scale a player's speed.
const BOT_SPEED: f32 = 2.4;
/// Sideways speed while fighting: enough to spoil a lazy shot.
const STRAFE_SPEED: f32 = 1.8;
/// Half-angle of what a bot sees in front of it...
const VIEW_HALF_ANGLE: f32 = 1.75;
/// ...and how close an enemy behind it has to be for it to notice anyway.
const HEARING: f32 = 3.0;
/// Below this health a bot goes looking for a health pickup.
const LOW_HEALTH: i32 = 45;
/// Aim height on a target, as a share of its body's height: the middle of
/// the body, the biggest part (0.35 on someone standing).
const BODY_AIM: f32 = 0.58;
/// Rockets go at the feet, where the splash still lands on a near miss.
const FEET_AIM: f32 = 0.08;
/// Re-walk a route from where the bot stands after this long: a path can go
/// stale when the bot was pushed off it, and a stuck bot is worse than a
/// lost one. Re-walking is one BFS to the same goal.
const PATH_LIFETIME: f32 = 4.0;
/// A roaming goal is given up for a fresh one after this long.
const GOAL_LIFETIME: f32 = 16.0;
/// How often a fresh roaming goal may be the nearest enemy's cell rather
/// than a quiet corner or a pickup. Twisty mazes are big: without this, bots
/// rarely meet.
const HUNT_CHANCE: f32 = 0.6;
/// Random cells weighed per roaming re-plan (pickups and the hunt come on
/// top of these).
const CANDIDATES: usize = 12;
/// Tiles beyond which a friend, or the end of a friend's route, no longer
/// makes a destination crowded.
const SPACING: f32 = 9.0;
/// Weights of a roaming destination's score.
const SPACING_WEIGHT: f32 = 2.0;
const STALE_WEIGHT: f32 = 1.0;
const ITEM_BONUS: f32 = 0.6;
const HUNT_BONUS: f32 = 1.2;
const TRAVEL_COST: f32 = 0.02;
/// Destinations nearer than this are not worth a route.
const MIN_TRAVEL: f32 = 2.5;
/// Seconds a map sector must go unwalked to be as inviting as it gets.
pub const STALE_TIME: f32 = 45.0;
/// Tiles per side of a coverage sector.
const SECTOR: usize = 4;
/// A friend this close (tiles), standing on one of the next few cells of the
/// route, means following them down a corridor: go another way.
const TAILGATE: f32 = 3.0;
const TAILGATE_CELLS: usize = 4;
/// Seconds between those checks.
const TAILGATE_CHECK: f32 = 0.5;
/// A way round a friend this many cells longer than the route it replaces
/// is no way round: pick another destination instead.
const DETOUR_LIMIT: usize = 12;
/// At most this many bots take on one enemy face to face; the others work
/// round to a flank, or stay on their post.
pub const MAX_ENGAGERS: usize = 2;
/// Seconds a supporting bot spends getting to its flank before it joins in
/// anyway, so that nobody watches a fight from the side for ever.
const FLANK_TIME: f32 = 4.0;
/// Tiles off the line to the enemy that a flank goes.
const FLANK_OFFSET: f32 = 3.5;
/// An enemy this close is fought whoever else is on them.
const POINT_BLANK: f32 = 4.0;
/// Seconds after taking damage during which a bot looks all round and
/// fights back at whatever it sees first.
const HURT_ALERT: f32 = 1.5;
/// An enemy looking this straight at the bot (radians off) is a threat, and
/// fought whoever else is on them.
const THREAT_ANGLE: f32 = 0.2;
/// Sprint only with this many cells of route left, roughly facing the way
/// it goes, after this long at a run (nobody sprints from a standstill).
const SPRINT_MIN_CELLS: usize = 6;
const SPRINT_FACING: f32 = 0.5;
const SPRINT_WINDUP: f32 = 0.3;
/// A fight met at a sprint in this range is sometimes entered at a slide...
const SLIDE_RANGE: (f32, f32) = (2.5, 8.0);
const SLIDE_CHANCE: f32 = 0.4;
/// ...and now and then a corner is taken at one.
const CORNER_SLIDE_CHANCE: f32 = 0.15;
/// A slide blocked down to this share of its step is over.
const SLIDE_BLOCKED: f32 = 0.4;
/// A holder patrols within this many cells of its post, pausing to watch.
const GUARD_RADIUS: i32 = 2;
const GUARD_PAUSE: (f32, f32) = (1.0, 3.5);
/// Enemy sightings further than this from a holder's post are left to others.
const POST_LEASH: f32 = 8.0;
/// How far off the line between two cell centres a bot may be and still
/// head straight for the next one: its body (PLAYER_RADIUS) then stays
/// inside the corridor the two cells make.
const ON_LINE: f32 = 0.25;
/// Seconds a bot may try to move and get nowhere (a friend in a narrow
/// corridor, most likely) before it goes another way...
const STUCK_TIME: f32 = 0.6;
/// ...avoiding the cell it could not get into for this long.
const BLOCKED_MEMORY: f32 = 4.0;
/// Seconds between weapon changes, so a target at a boundary distance does
/// not make the bot flick between two guns and never fire.
const WEAPON_HOLD: f32 = 1.0;
/// Guards against a huge `dt` after a stall teleporting bots across the maze.
const MAX_STEP: f32 = 0.25;
/// Beyond this range a bot may take a knee to shoot...
const CROUCH_RANGE: f32 = 6.0;
/// ...on this share of the enemies it engages there.
const CROUCH_CHANCE: f32 = 0.4;
/// Bots strike instead of shooting at enemies closer than this.
const MELEE_REACH: f32 = 1.1;
/// Bots aim down the sights at enemies further than this.
const ADS_RANGE: f32 = 6.0;
/// Grenades go at enemies this far away: well beyond its own blast (a
/// grenade bounces, and one that rolls back is a suicide), near enough to
/// land the throw.
const GRENADE_MIN_RANGE: f32 = 5.0;
const GRENADE_MAX_RANGE: f32 = 9.0;
/// Seconds between a bot's throws, give or take a couple.
const THROW_PAUSE: f32 = 12.0;
/// Hops per second on average, roaming and fighting.
const JUMP_RATE_ROAMING: f32 = 0.04;
const JUMP_RATE_FIGHTING: f32 = 0.08;

/// How well bots play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BotSkill {
    Easy,
    #[default]
    Normal,
    Hard,
}

/// The knobs a skill level turns.
struct Profile {
    /// Spread of the random error added to each shot's aim, radians.
    aim_error: f32,
    /// Seconds between spotting someone and the first shot at them.
    reaction: f32,
    /// How far off target (beyond the target's own width) it still fires.
    slack: f32,
    /// Radians per second it can turn.
    turn_speed: f32,
    /// Extra pause after each shot: fire discipline.
    trigger_pause: f32,
    /// How far it can see, tiles.
    sight: f32,
}

impl BotSkill {
    pub fn code(self) -> &'static str {
        match self {
            BotSkill::Easy => "easy",
            BotSkill::Normal => "normal",
            BotSkill::Hard => "hard",
        }
    }

    pub fn from_code(code: &str) -> Option<BotSkill> {
        [BotSkill::Easy, BotSkill::Normal, BotSkill::Hard]
            .into_iter()
            .find(|s| s.code() == code)
    }

    fn profile(self) -> Profile {
        match self {
            BotSkill::Easy => Profile {
                aim_error: 0.09,
                reaction: 0.65,
                slack: 0.10,
                turn_speed: 3.0,
                trigger_pause: 0.35,
                sight: 12.0,
            },
            BotSkill::Normal => Profile {
                aim_error: 0.045,
                reaction: 0.38,
                slack: 0.05,
                turn_speed: 5.0,
                trigger_pause: 0.12,
                sight: 16.0,
            },
            BotSkill::Hard => Profile {
                aim_error: 0.018,
                reaction: 0.2,
                slack: 0.015,
                turn_speed: 8.0,
                trigger_pause: 0.0,
                sight: 22.0,
            },
        }
    }
}

/// A bot's job in its team, handed out (and rotated) by the server. Roles
/// only shape where a bot goes when nobody is in sight; anyone fights back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    /// Hunts pickups and enemies, and patrols the quiet parts of the map.
    #[default]
    Roamer,
    /// Heads for the enemy's side through a lane of its own, off the line
    /// the rest of the team takes.
    Flanker,
    /// Guards a power item or a chokepoint on its team's half, at a walk.
    Holder { post: (usize, usize) },
}

/// When each part of the map was last walked, in coarse sectors, so bots can
/// prefer the parts nobody has been to for a while. The server keeps one per
/// team, marks everyone's position every tick and sets the clock.
#[derive(Debug, Clone)]
pub struct Coverage {
    cols: usize,
    visited: Vec<f32>,
    now: f32,
}

impl Coverage {
    /// Every sector starts as stale as it gets.
    pub fn new(maze: &Maze) -> Coverage {
        let cols = maze.width.div_ceil(SECTOR).max(1);
        let rows = maze.height.div_ceil(SECTOR).max(1);
        Coverage {
            cols,
            visited: vec![-STALE_TIME; cols * rows],
            now: 0.0,
        }
    }

    pub fn set_time(&mut self, now: f32) {
        self.now = now;
    }

    fn sector(&self, x: f32, y: f32) -> Option<usize> {
        if x < 0.0 || y < 0.0 {
            return None;
        }
        let (col, row) = (x as usize / SECTOR, y as usize / SECTOR);
        let index = row * self.cols + col;
        (col < self.cols && index < self.visited.len()).then_some(index)
    }

    /// Someone is standing at (x, y) now.
    pub fn visit(&mut self, x: f32, y: f32) {
        if let Some(i) = self.sector(x, y) {
            self.visited[i] = self.now;
        }
    }

    /// 0 for a sector walked just now, up to 1 for one nobody has walked for
    /// STALE_TIME or longer.
    pub fn staleness(&self, x: f32, y: f32) -> f32 {
        self.sector(x, y).map_or(0.0, |i| {
            ((self.now - self.visited[i]) / STALE_TIME).clamp(0.0, 1.0)
        })
    }
}

/// What a bot may know this tick, gathered by the server.
pub struct BotView<'a> {
    pub maze: &'a Maze,
    /// The maze's open cells, listed once for the whole match.
    pub open_cells: &'a [(usize, usize)],
    pub x: f32,
    pub y: f32,
    pub health: i32,
    pub weapon: Weapon,
    pub slots: &'a [WeaponSlot; 5],
    pub reloading: bool,
    /// A trigger pull now would be accepted (not reloading, raising or
    /// inside the weapon's interval); ammo aside.
    pub ready: bool,
    /// Living enemies only, in their current pose: teammates and the bot
    /// itself are left out.
    pub enemies: &'a [Target],
    /// Centres of health pickups that are there to be taken.
    pub health_pickups: &'a [(f32, f32)],
    /// Cells of the pickups there to be taken that would do this bot good.
    pub items: &'a [(usize, usize)],
    /// Frag grenades carried.
    pub grenades: u8,
    /// Living teammates, humans too, to keep apart from (empty without teams).
    pub allies: &'a [(f32, f32)],
    /// Where the friendly bots' routes end (every other bot without teams),
    /// so two do not head for the same place.
    pub claimed: &'a [(usize, usize)],
    /// The enemy each friendly bot is fighting, one entry per fighting bot.
    pub engaged: &'a [u32],
    /// Roughly where this bot's team, and the other one, come into the map.
    /// None without teams.
    pub home: Option<(f32, f32)>,
    pub enemy_home: Option<(f32, f32)>,
    /// Which parts of the map the bot's side has walked lately.
    pub coverage: Option<&'a Coverage>,
}

impl BotView<'_> {
    fn slot(&self, weapon: Weapon) -> &WeaponSlot {
        &self.slots[weapon.index() as usize]
    }

    fn usable(&self, weapon: Weapon) -> bool {
        let slot = self.slot(weapon);
        slot.owned && slot.has_ammo(weapon)
    }

    /// How many friends are already fighting `id`.
    fn engagers(&self, id: u32) -> usize {
        self.engaged.iter().filter(|&&t| t == id).count()
    }

    /// Tiles from (x, y) to the nearest friend or friend's destination,
    /// SPACING at most.
    fn crowding(&self, (x, y): (f32, f32)) -> f32 {
        let friends = self.allies.iter().copied();
        let ends = self.claimed.iter().map(|&c| center(c));
        friends
            .chain(ends)
            .map(|(fx, fy)| (fx - x).hypot(fy - y))
            .fold(SPACING, f32::min)
    }

    /// A friend's route already ends on or next to `cell`.
    fn claimed(&self, cell: (usize, usize)) -> bool {
        self.claimed
            .iter()
            .any(|c| c.0.abs_diff(cell.0) <= 1 && c.1.abs_diff(cell.1) <= 1)
    }

    /// The open cell nearest (x, y) that no friend is heading for.
    fn nearest_free(&self, (x, y): (f32, f32)) -> Option<(usize, usize)> {
        self.open_cells
            .iter()
            .copied()
            .filter(|&c| !self.claimed(c))
            .min_by(|&a, &b| {
                let (ax, ay) = center(a);
                let (bx, by) = center(b);
                ((ax - x).powi(2) + (ay - y).powi(2))
                    .total_cmp(&((bx - x).powi(2) + (by - y).powi(2)))
            })
    }
}

/// What the brain decided; the server applies it like client input.
#[derive(Debug, Clone, PartialEq)]
pub struct BotAction {
    pub x: f32,
    pub y: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// Pull the trigger along `yaw`/`pitch`.
    pub fire: bool,
    /// Throw a grenade along `yaw`/`pitch` (never together with `fire`).
    pub throw: bool,
    pub switch_to: Option<Weapon>,
    pub reload: bool,
    /// How the bot holds itself, and its feet off the floor mid-hop.
    pub stance: Stance,
    pub lift: f32,
    /// Aiming down the sights (at range, with anything but the rocket).
    pub aim: bool,
    /// Walking, running, sprinting or sliding. The server gives the gait the
    /// same rules and speed limits as a player's, and (x, y) keeps to them.
    pub gait: Gait,
    /// A melee strike along `yaw` (an enemy at arm's length).
    pub melee: bool,
}

pub struct Bot {
    pub id: u32,
    skill: BotSkill,
    role: Role,
    yaw: f32,
    pitch: f32,
    /// Remaining cells of the current route.
    path: VecDeque<(usize, usize)>,
    path_age: f32,
    /// Where the route ends, and how long the bot has been heading there.
    goal: Option<(usize, usize)>,
    goal_age: f32,
    /// A flanker's lane: its route runs through here.
    via: Option<(usize, usize)>,
    /// The enemy being fought, and how long until the bot reacts to them.
    target: Option<u32>,
    reaction_left: f32,
    trigger_pause: f32,
    weapon_hold: f32,
    /// Where the last enemy was seen, to go and look.
    last_seen: Option<(f32, f32)>,
    strafe_dir: f32,
    strafe_left: f32,
    stance: Stance,
    /// Seconds since take-off, mid-hop.
    airborne: Option<f32>,
    /// Whether to take a knee against the current target.
    crouch_on_target: bool,
    throw_wait: f32,
    /// Seconds until the next melee strike.
    melee_wait: f32,
    /// An enemy friends are already fighting, which this bot is working
    /// round to flank, and how long it keeps at that before joining in.
    flank: Option<u32>,
    flank_left: f32,
    /// Health last tick, to notice being shot, and how long the alarm lasts.
    last_health: Option<i32>,
    hurt_left: f32,
    /// The gait it last asked for, and how long it has been on the move at
    /// a run or faster.
    gait: Gait,
    running: f32,
    /// Seconds into the current slide (None: not sliding), the heading of a
    /// slide into a fight, and the wait before the next slide.
    slide: Option<f32>,
    slide_heading: f32,
    slide_wait: f32,
    /// The last corner a corner slide was weighed for, to weigh each once.
    corner_seen: Option<(usize, usize)>,
    tailgate_wait: f32,
    /// A holder's pause on a guard spot, and where it looks meanwhile.
    guard_wait: f32,
    look_yaw: f32,
    /// Where it stood last tick and whether it meant to move: not moving
    /// when it meant to adds up to being stuck.
    last_pos: (f32, f32),
    wanted_move: bool,
    stuck: f32,
    /// A cell it could not get into, avoided for a while.
    blocked: Option<(usize, usize)>,
    blocked_left: f32,
    finder: Pathfinder,
    /// Cells to route around, reused.
    avoid: Vec<(usize, usize)>,
    rng: Rng,
}

impl Bot {
    /// `seed` is mixed with the id so every bot plays differently, yet a
    /// given match replays identically.
    pub fn new(id: u32, skill: BotSkill, seed: u64) -> Bot {
        Bot {
            id,
            skill,
            role: Role::Roamer,
            yaw: 0.0,
            pitch: 0.0,
            path: VecDeque::new(),
            path_age: PATH_LIFETIME, // force a route on the first tick
            goal: None,
            goal_age: 0.0,
            via: None,
            target: None,
            reaction_left: 0.0,
            trigger_pause: 0.0,
            weapon_hold: 0.0,
            last_seen: None,
            strafe_dir: 1.0,
            strafe_left: 0.0,
            stance: Stance::Stand,
            airborne: None,
            crouch_on_target: false,
            throw_wait: THROW_PAUSE * 0.5,
            melee_wait: 0.0,
            flank: None,
            flank_left: 0.0,
            last_health: None,
            hurt_left: 0.0,
            gait: Gait::Run,
            running: 0.0,
            slide: None,
            slide_heading: 0.0,
            slide_wait: 0.0,
            corner_seen: None,
            tailgate_wait: 0.0,
            guard_wait: 0.0,
            look_yaw: 0.0,
            last_pos: (0.0, 0.0),
            wanted_move: false,
            stuck: 0.0,
            blocked: None,
            blocked_left: 0.0,
            finder: Pathfinder::default(),
            avoid: Vec::new(),
            rng: Rng::new(seed ^ (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)),
        }
    }

    pub fn role(&self) -> Role {
        self.role
    }

    /// A new job: the current plan goes with the old one.
    pub fn set_role(&mut self, role: Role) {
        if role != self.role {
            self.role = role;
            self.drop_route();
            self.guard_wait = 0.0;
        }
    }

    /// Where the current route ends, if it has one.
    pub fn goal(&self) -> Option<(usize, usize)> {
        self.goal.filter(|_| !self.path.is_empty())
    }

    /// The enemy it is fighting face to face.
    pub fn engaged(&self) -> Option<u32> {
        self.target
    }

    /// Feet above the floor: a hop is the same arc a player's jump makes.
    fn lift(&self) -> f32 {
        self.airborne.map_or(0.0, |t| {
            (JUMP_VELOCITY * t - 0.5 * GRAVITY * t * t).max(0.0)
        })
    }

    /// Where its shots leave from.
    fn eye_height(&self) -> f32 {
        self.stance.eye_height() + self.lift()
    }

    /// Hop now and then, only from its feet and not mid-hop already.
    fn maybe_jump(&mut self, rate: f32, dt: f32) {
        if self.stance == Stance::Stand
            && self.airborne.is_none()
            && self.slide.is_none()
            && self.rng.next_f32() < rate * dt
        {
            self.airborne = Some(0.0);
        }
    }

    /// Back from the dead somewhere else: every plan is void.
    pub fn respawn(&mut self) {
        self.drop_route();
        self.target = None;
        self.last_seen = None;
        self.trigger_pause = 0.0;
        self.stance = Stance::Stand;
        self.airborne = None;
        self.flank = None;
        self.last_health = None;
        self.hurt_left = 0.0;
        self.gait = Gait::Run;
        self.running = 0.0;
        self.slide = None;
        self.slide_wait = 0.0;
        self.guard_wait = 0.0;
        self.wanted_move = false;
        self.stuck = 0.0;
        self.blocked = None;
    }

    fn drop_route(&mut self) {
        self.path.clear();
        self.path_age = PATH_LIFETIME;
        self.goal = None;
        self.via = None;
    }

    /// Advance one server tick.
    pub fn think(&mut self, view: &BotView, dt: f32) -> BotAction {
        let dt = dt.clamp(0.0, MAX_STEP);
        let profile = self.skill.profile();
        self.path_age += dt;
        self.goal_age += dt;
        self.reaction_left -= dt;
        self.trigger_pause -= dt;
        self.weapon_hold -= dt;
        self.throw_wait -= dt;
        self.melee_wait -= dt;
        self.flank_left -= dt;
        self.hurt_left -= dt;
        self.slide_wait -= dt;
        self.tailgate_wait -= dt;
        self.guard_wait -= dt;
        if let Some(t) = self.airborne.as_mut() {
            *t += dt;
            if *t >= 2.0 * JUMP_VELOCITY / GRAVITY {
                self.airborne = None;
            }
        }
        if let Some(t) = self.slide.as_mut() {
            *t += dt;
            if *t >= SLIDE_TIME {
                self.end_slide();
            }
        }
        let budged = (view.x - self.last_pos.0).hypot(view.y - self.last_pos.1) > 1e-3;
        self.stuck = if self.wanted_move && !budged {
            self.stuck + dt
        } else {
            0.0
        };
        self.blocked_left -= dt;
        if self.blocked_left <= 0.0 {
            self.blocked = None;
        }
        // Shot at: look all round and answer, whatever the plan was. (Mega
        // health's overheal draining away a point at a time is no shot.)
        let shot = |before: i32| {
            view.health < before && !(before > MAX_HEALTH && before - view.health == 1)
        };
        if self.last_health.is_some_and(shot) {
            self.hurt_left = HURT_ALERT;
        }
        self.last_health = Some(view.health);

        let mut action = BotAction {
            x: view.x,
            y: view.y,
            yaw: self.yaw,
            pitch: self.pitch,
            fire: false,
            throw: false,
            switch_to: None,
            reload: false,
            stance: self.stance,
            lift: 0.0,
            aim: false,
            gait: Gait::Run,
            melee: false,
        };
        let wants_health = view.health < LOW_HEALTH && !view.health_pickups.is_empty();

        match self.spot(view, &profile) {
            Some(enemy) if self.engages(view, &enemy) => {
                self.fight(view, &profile, enemy, wants_health, dt, &mut action)
            }
            Some(enemy) => {
                // Two friends have them: come at them from the side instead.
                self.support(view, &enemy);
                self.roam(view, &profile, wants_health, false, dt, &mut action)
            }
            None => self.roam(view, &profile, wants_health, true, dt, &mut action),
        }
        action.reload = self.wants_reload(view);
        if action.switch_to.is_none() && !view.usable(view.weapon) {
            action.switch_to = self.best_weapon(view, None);
        }
        action.stance = self.stance;
        action.lift = self.lift();
        action.gait = self.gait;
        self.wanted_move = (action.x - view.x).abs() + (action.y - view.y).abs() > 1e-4;
        self.last_pos = (view.x, view.y);
        action
    }

    /// Take `enemy` on face to face? Yes if already doing so, if they are
    /// close, looking this way, or the bot has just been hit; otherwise only
    /// when fewer than MAX_ENGAGERS friends have them, or a flank round to
    /// them has run its course.
    fn engages(&self, view: &BotView, enemy: &Target) -> bool {
        let (dx, dy) = (view.x - enemy.x, view.y - enemy.y);
        let distance = dx.hypot(dy);
        let threat = angle_difference(dy.atan2(dx), enemy.yaw).abs() <= THREAT_ANGLE;
        if self.target == Some(enemy.id)
            || self.hurt_left > 0.0
            || distance <= POINT_BLANK
            || threat
            || view.engagers(enemy.id) < MAX_ENGAGERS
        {
            return true;
        }
        match self.role {
            // A holder keeps its post unless the fight comes to it.
            Role::Holder { post } => {
                (center(post).0 - enemy.x).hypot(center(post).1 - enemy.y) < 3.0
            }
            _ => self.flank == Some(enemy.id) && (self.flank_left <= 0.0 || self.path.is_empty()),
        }
    }

    /// Route to a spot off to the side of an enemy friends are fighting,
    /// on the side further from those friends. Holders stay on their post.
    fn support(&mut self, view: &BotView, enemy: &Target) {
        if matches!(self.role, Role::Holder { .. }) || self.flank == Some(enemy.id) {
            return;
        }
        self.flank = Some(enemy.id);
        self.flank_left = FLANK_TIME * self.rng.range(0.8, 1.2);
        let (dx, dy) = (enemy.x - view.x, enemy.y - view.y);
        let d = dx.hypot(dy).max(0.01);
        let (ux, uy) = (dx / d, dy / d);
        // Square to the line of fire, a little short of the enemy.
        let spot = |side: f32| {
            (
                enemy.x - ux - uy * side * FLANK_OFFSET,
                enemy.y - uy + ux * side * FLANK_OFFSET,
            )
        };
        let (left, right) = (spot(1.0), spot(-1.0));
        let side = match view.crowding(left).total_cmp(&view.crowding(right)) {
            std::cmp::Ordering::Greater => left,
            std::cmp::Ordering::Less => right,
            std::cmp::Ordering::Equal if self.rng.next_f32() < 0.5 => left,
            std::cmp::Ordering::Equal => right,
        };
        if let Some(cell) = view.nearest_free(side) {
            self.route_to(view.maze, (view.x, view.y), cell);
        }
    }

    fn fight(
        &mut self,
        view: &BotView,
        profile: &Profile,
        enemy: Target,
        wants_health: bool,
        dt: f32,
        action: &mut BotAction,
    ) {
        let (dx, dy) = (enemy.x - view.x, enemy.y - view.y);
        let distance = dx.hypot(dy).max(0.01);
        self.flank = None;
        if self.target != Some(enemy.id) {
            self.target = Some(enemy.id);
            self.reaction_left = profile.reaction * self.rng.range(0.8, 1.2);
            self.crouch_on_target = distance > CROUCH_RANGE && self.rng.next_f32() < CROUCH_CHANCE;
            // Met at a sprint: sometimes slide on into it, low and fast.
            if self.gait == Gait::Sprint
                && self.can_slide()
                && (SLIDE_RANGE.0..=SLIDE_RANGE.1).contains(&distance)
                && self.rng.next_f32() < SLIDE_CHANCE
            {
                self.start_slide(self.yaw);
            }
        }
        self.last_seen = Some((enemy.x, enemy.y));
        // Down on one knee for a steadier, smaller profile at range; up again
        // to run for health or when the enemy closes in.
        let kneel = self.crouch_on_target && !wants_health && distance > CROUCH_RANGE - 2.0;
        if self.slide.is_some() || (kneel && self.airborne.is_none()) {
            self.stance = Stance::Crouch;
        } else if !kneel {
            self.stance = Stance::Stand;
            self.maybe_jump(JUMP_RATE_FIGHTING, dt);
        }

        if self.weapon_hold <= 0.0 {
            let best = self.best_weapon(view, Some(distance));
            if best.is_some_and(|w| w != view.weapon) {
                action.switch_to = best;
                self.weapon_hold = WEAPON_HOLD;
            }
        }
        let aim_height = if view.weapon == Weapon::Rocket {
            FEET_AIM
        } else {
            enemy.lift + enemy.stance.body_top() * BODY_AIM
        };
        let want_yaw = dy.atan2(dx);
        let want_pitch = (aim_height - self.eye_height()).atan2(distance);
        self.turn_toward(want_yaw, want_pitch, profile.turn_speed * dt);

        self.running = 0.0;
        let moved = if self.slide.is_some() {
            self.set_gait(Gait::Slide);
            self.slide_step(view, dt)
        } else if wants_health {
            // Wounded: keep shooting, but head for the health.
            self.set_gait(Gait::Run);
            self.head_for_health(view);
            self.walk((view.x, view.y), BOT_SPEED * self.stance.speed() * dt)
        } else {
            self.set_gait(Gait::Run);
            self.path.clear();
            self.goal = None;
            let speed = self.stance.speed();
            self.strafe(view, want_yaw, speed, dt)
        };
        (action.x, action.y) = moved;

        // Sights up for a fight at range, the way a player would.
        action.aim = distance > ADS_RANGE
            && view.weapon != Weapon::Rocket
            && !wants_health
            && self.slide.is_none();

        let on_target = angle_difference(want_yaw, self.yaw).abs()
            <= (BODY_RADIUS / distance).atan() + profile.slack
            && (want_pitch - self.pitch).abs() <= 0.12 + profile.slack;
        if self.reaction_left <= 0.0
            && self.trigger_pause <= 0.0
            && self.wants_to_throw(view, distance, want_yaw)
        {
            action.throw = true;
            action.yaw = self.yaw;
            action.pitch = throw_pitch(distance);
            self.throw_wait = THROW_PAUSE * self.rng.range(0.8, 1.2);
            return;
        }
        // At arm's length, strike rather than shoot: it is quicker and, from
        // behind, final.
        if self.reaction_left <= 0.0
            && self.melee_wait <= 0.0
            && distance < MELEE_REACH
            && angle_difference(want_yaw, self.yaw).abs() < 0.5
        {
            action.melee = true;
            (action.yaw, action.pitch) = (want_yaw, self.pitch);
            self.melee_wait = MELEE_COOLDOWN * self.rng.range(1.2, 1.8);
            return;
        }
        let loaded = view.slot(view.weapon).mag > 0;
        if self.reaction_left <= 0.0
            && self.trigger_pause <= 0.0
            && view.ready
            && loaded
            && on_target
            && action.switch_to.is_none()
        {
            action.fire = true;
            // The error is per shot: a wobble of the hand, not a bias.
            let spread = profile.aim_error;
            action.yaw = wrap_angle(
                self.yaw + (self.rng.next_f32() + self.rng.next_f32() - 1.0) * spread * 2.0,
            );
            action.pitch = self.pitch + (self.rng.next_f32() + self.rng.next_f32() - 1.0) * spread;
            self.trigger_pause = profile.trigger_pause;
        } else {
            (action.yaw, action.pitch) = (self.yaw, self.pitch);
        }
    }

    /// A grenade for an enemy at middle range it is facing, if it has one
    /// and has not thrown for a while.
    fn wants_to_throw(&self, view: &BotView, distance: f32, want_yaw: f32) -> bool {
        view.grenades > 0
            && self.throw_wait <= 0.0
            && (GRENADE_MIN_RANGE..=GRENADE_MAX_RANGE).contains(&distance)
            && angle_difference(want_yaw, self.yaw).abs() < 0.3
    }

    /// Nobody to fight (or someone others are fighting): follow the plan.
    /// `calm` is false while an enemy is in sight, which rules out sprinting.
    fn roam(
        &mut self,
        view: &BotView,
        profile: &Profile,
        wants_health: bool,
        calm: bool,
        dt: f32,
        action: &mut BotAction,
    ) {
        self.target = None;
        if self.slide.is_none() {
            self.stance = Stance::Stand;
            self.maybe_jump(JUMP_RATE_ROAMING, dt);
        }
        let from = (view.x, view.y);
        if wants_health {
            self.head_for_health(view);
        } else {
            self.plan(view);
        }
        let pace = self.roam_gait(view, calm);
        let moved = self.walk(from, BOT_SPEED * pace * dt);
        let (dx, dy) = (moved.0 - view.x, moved.1 - view.y);
        if dx.abs() + dy.abs() > 1e-4 {
            self.turn_toward(dy.atan2(dx), 0.0, profile.turn_speed * dt);
            self.running = if self.gait == Gait::Slide {
                0.0
            } else {
                self.running + dt
            };
        } else {
            self.running = 0.0;
            if self.guarding() {
                // On guard: sweep the view over the approaches.
                if self.rng.next_f32() < 0.6 * dt {
                    self.look_yaw = self.guard_look(view);
                }
                self.turn_toward(self.look_yaw, 0.0, profile.turn_speed * 0.5 * dt);
            }
        }
        (action.x, action.y) = moved;
        (action.yaw, action.pitch) = (self.yaw, self.pitch);
    }

    /// Walk while guarding, sprint to a far goal it faces, slide now and
    /// then round a corner at a sprint, run otherwise. Returns the pace, as
    /// a share of BOT_SPEED.
    fn roam_gait(&mut self, view: &BotView, calm: bool) -> f32 {
        if let Some(t) = self.slide {
            self.set_gait(Gait::Slide);
            return slide_pace(t);
        }
        if self.guarding() {
            self.set_gait(Gait::Walk);
            return WALK_SPEED;
        }
        let here = (view.x as usize, view.y as usize);
        let Some(&next) = self.path.iter().find(|&&c| c != here) else {
            self.set_gait(Gait::Run);
            return 1.0;
        };
        let (nx, ny) = center(next);
        let heading = (ny - view.y).atan2(nx - view.x);
        let facing = angle_difference(heading, self.yaw).abs() <= SPRINT_FACING;
        let far = self.path.len() >= SPRINT_MIN_CELLS;
        if !(calm && far && facing && self.stance == Stance::Stand && self.running >= SPRINT_WINDUP)
        {
            self.set_gait(Gait::Run);
            return 1.0;
        }
        // A corner coming up at a sprint: now and then, take it low.
        if self.gait == Gait::Sprint && self.can_slide() && self.corner_seen != Some(next) {
            let after = self.path.iter().skip_while(|&&c| c != next).nth(1);
            let turns = after.is_some_and(|&a| {
                (a.0 as i32 - next.0 as i32, a.1 as i32 - next.1 as i32)
                    != (next.0 as i32 - here.0 as i32, next.1 as i32 - here.1 as i32)
            });
            if turns && (nx - view.x).hypot(ny - view.y) < 1.2 {
                self.corner_seen = Some(next);
                if self.rng.next_f32() < CORNER_SLIDE_CHANCE {
                    self.start_slide(heading);
                    self.set_gait(Gait::Slide);
                    return slide_pace(0.0);
                }
            }
        }
        self.set_gait(Gait::Sprint);
        SPRINT_SPEED
    }

    fn set_gait(&mut self, gait: Gait) {
        // Out of a sprint the gun takes a moment to come up.
        if self.gait == Gait::Sprint && gait != Gait::Sprint {
            self.trigger_pause = self.trigger_pause.max(SPRINT_TO_FIRE);
        }
        self.gait = gait;
    }

    /// Only straight out of a sprint, on its feet, and not too soon after
    /// the last one.
    fn can_slide(&self) -> bool {
        self.gait == Gait::Sprint
            && self.stance == Stance::Stand
            && self.airborne.is_none()
            && self.slide.is_none()
            && self.slide_wait <= 0.0
    }

    fn start_slide(&mut self, heading: f32) {
        self.slide = Some(0.0);
        self.slide_heading = heading;
        self.stance = Stance::Crouch;
    }

    fn end_slide(&mut self) {
        self.slide = None;
        self.slide_wait = SLIDE_COOLDOWN;
        self.running = 0.0;
    }

    /// A slide in a fight carries straight on, sliding along walls, and
    /// ends early against one.
    fn slide_step(&mut self, view: &BotView, dt: f32) -> (f32, f32) {
        let step = BOT_SPEED * slide_pace(self.slide.unwrap_or(SLIDE_TIME)) * dt;
        let (sin, cos) = self.slide_heading.sin_cos();
        let to = slide(view.maze, view.x, view.y, cos * step, sin * step);
        if (to.0 - view.x).hypot(to.1 - view.y) < step * SLIDE_BLOCKED {
            self.end_slide();
        }
        to
    }

    /// A holder on its patch: walking between guard spots or watching.
    fn guarding(&self) -> bool {
        matches!(self.role, Role::Holder { post } if self.goal.is_none_or(|g| near_post(g, post)) && self.path.len() <= 2 * GUARD_RADIUS as usize + 2)
    }

    /// Somewhere to look while on guard: the enemy's side, give or take.
    fn guard_look(&mut self, view: &BotView) -> f32 {
        let spread = self.rng.range(-1.2, 1.2);
        match view.enemy_home {
            Some((ex, ey)) => (ey - view.y).atan2(ex - view.x) + spread,
            None => self.rng.range(-std::f32::consts::PI, std::f32::consts::PI),
        }
    }

    /// Keep the route fresh: chase a sighting, pick a new goal when there,
    /// re-walk a stale route, and go round a friend ahead in a corridor.
    fn plan(&mut self, view: &BotView) {
        let from = (view.x, view.y);
        if let Some(spot) = self.last_seen.take() {
            let cell = (spot.0 as usize, spot.1 as usize);
            if self.worth_chasing(view, cell) {
                // Go and look where the enemy vanished.
                self.route_to(view.maze, from, cell);
            }
        }
        if self.stuck >= STUCK_TIME {
            self.unstick(view);
        } else if self.path.is_empty() || self.goal_age >= GOAL_LIFETIME {
            self.pick_route(view);
        } else if self.path_age >= PATH_LIFETIME {
            self.repath(view);
        } else if self.tailgate_wait <= 0.0 {
            self.tailgate_wait = TAILGATE_CHECK;
            if self.tailgating(view) {
                self.go_round(view);
            }
        }
    }

    /// Something is in the way of the next cell - a friend in a corridor
    /// one wide, most likely, who may be standing guard there. Keep off that
    /// cell for a while: the same goal another way, or somewhere else.
    fn unstick(&mut self, view: &BotView) {
        self.stuck = 0.0;
        let here = (view.x as usize, view.y as usize);
        if let Some(&ahead) = self.path.iter().find(|&&c| c != here) {
            self.blocked = Some(ahead);
            self.blocked_left = BLOCKED_MEMORY;
        }
        match self.goal {
            Some(goal) => self.route_to(view.maze, (view.x, view.y), goal),
            None => self.path.clear(),
        }
        if self.path.is_empty() {
            self.drop_route();
            self.pick_route(view);
        }
    }

    /// Chase a sighting unless friends are already there or on their way,
    /// or it would pull a holder off its post.
    fn worth_chasing(&self, view: &BotView, cell: (usize, usize)) -> bool {
        if let Role::Holder { post } = self.role {
            let (px, py) = center(post);
            let (cx, cy) = center(cell);
            if (px - cx).hypot(py - cy) > POST_LEASH {
                return false;
            }
        }
        view.crowding(center(cell)) >= MIN_TRAVEL
    }

    fn pick_route(&mut self, view: &BotView) {
        match self.role {
            Role::Holder { post } => self.hold(view, post),
            Role::Flanker if view.enemy_home.is_some() => {
                self.flank_route(view);
                if self.path.is_empty() {
                    // No way through to that side just now.
                    self.roam_route(view);
                }
            }
            _ => self.roam_route(view),
        }
    }

    /// Get to the post, then walk between spots around it, pausing on each.
    fn hold(&mut self, view: &BotView, post: (usize, usize)) {
        let from = (view.x, view.y);
        let (px, py) = center(post);
        if (px - from.0).hypot(py - from.1) > GUARD_RADIUS as f32 + 1.5 {
            self.route_to(view.maze, from, post);
            return;
        }
        if self.goal.take().is_some() {
            // Just got to a spot: watch from it a while.
            self.path.clear();
            self.guard_wait = self.rng.range(GUARD_PAUSE.0, GUARD_PAUSE.1);
            self.look_yaw = self.guard_look(view);
            return;
        }
        if self.guard_wait > 0.0 {
            return;
        }
        // The next spot: any open cell within GUARD_RADIUS of the post.
        let side = 2 * GUARD_RADIUS + 1;
        for _ in 0..8 {
            let offset = self.rng.below((side * side) as usize) as i32;
            let (x, y) = (
                post.0 as i32 + offset % side - GUARD_RADIUS,
                post.1 as i32 + offset / side - GUARD_RADIUS,
            );
            let here = (from.0 as i32, from.1 as i32);
            if !view.maze.is_wall(x, y) && (x, y) != here && !view.claimed((x as usize, y as usize))
            {
                self.route_to(view.maze, from, (x as usize, y as usize));
                if !self.path.is_empty() {
                    return;
                }
            }
        }
        self.guard_wait = GUARD_PAUSE.0;
    }

    /// To the enemy's side, through a lane off the straight line, on the
    /// side away from friends.
    fn flank_route(&mut self, view: &BotView) {
        let Some((ex, ey)) = view.enemy_home else {
            return self.roam_route(view);
        };
        let from = (view.x, view.y);
        // Already over there: hunt about like a roamer.
        if (ex - from.0).hypot(ey - from.1) < 6.0 {
            return self.roam_route(view);
        }
        let aim = (
            ex + self.rng.range(-3.0, 3.0),
            ey + self.rng.range(-3.0, 3.0),
        );
        let Some(goal) = view.nearest_free(aim) else {
            return self.roam_route(view);
        };
        let (gx, gy) = center(goal);
        let (dx, dy) = (gx - from.0, gy - from.1);
        let d = dx.hypot(dy).max(0.01);
        let (nx, ny) = (-dy / d, dx / d);
        let mid = (from.0 + dx * 0.5, from.1 + dy * 0.5);
        // Friends' lean across the line: the lane goes the other way.
        let lean: f32 = view
            .allies
            .iter()
            .map(|&(ax, ay)| (ax - mid.0) * nx + (ay - mid.1) * ny)
            .sum();
        let side = if lean > 0.0 {
            -1.0
        } else if lean < 0.0 || self.rng.next_f32() < 0.5 {
            1.0
        } else {
            -1.0
        };
        let lane = (d * 0.3).clamp(3.0, 8.0) * side;
        let via = nearest_open(view.open_cells, (mid.0 + nx * lane, mid.1 + ny * lane));
        self.route_via(view.maze, from, via, goal);
    }

    /// Weigh a handful of destinations - random cells, pickups it could use,
    /// and now and then the nearest enemy - and take the best: away from
    /// friends and their destinations, in a part of the map nobody has
    /// walked lately, not too far.
    fn roam_route(&mut self, view: &BotView) {
        let from = (view.x, view.y);
        let mut best: Option<((usize, usize), f32)> = None;
        if !view.open_cells.is_empty() {
            for _ in 0..CANDIDATES {
                let cell = view.open_cells[self.rng.below(view.open_cells.len())];
                self.weigh(view, cell, 0.0, &mut best);
            }
        }
        for &cell in view.items {
            self.weigh(view, cell, ITEM_BONUS, &mut best);
        }
        let nearest = view
            .enemies
            .iter()
            .filter(|e| e.id != self.id)
            .min_by(|a, b| {
                let da = (a.x - from.0).hypot(a.y - from.1);
                let db = (b.x - from.0).hypot(b.y - from.1);
                da.total_cmp(&db)
            });
        if let Some(enemy) = nearest {
            if self.rng.next_f32() < HUNT_CHANCE {
                self.weigh(
                    view,
                    (enemy.x as usize, enemy.y as usize),
                    HUNT_BONUS,
                    &mut best,
                );
            }
        }
        if let Some((goal, _)) = best {
            self.route_to(view.maze, from, goal);
        }
    }

    fn weigh(
        &mut self,
        view: &BotView,
        cell: (usize, usize),
        bonus: f32,
        best: &mut Option<((usize, usize), f32)>,
    ) {
        let at = center(cell);
        let travel = (at.0 - view.x).hypot(at.1 - view.y);
        // Never where a friend is already going.
        if travel < MIN_TRAVEL
            || view.maze.is_wall(cell.0 as i32, cell.1 as i32)
            || view.claimed(cell)
        {
            return;
        }
        let spacing = view.crowding(at) / SPACING;
        let stale = view.coverage.map_or(0.5, |c| c.staleness(at.0, at.1));
        let score = SPACING_WEIGHT * spacing + STALE_WEIGHT * stale + bonus - TRAVEL_COST * travel
            + 0.3 * self.rng.next_f32();
        if best.is_none_or(|(_, b)| score > b) {
            *best = Some((cell, score));
        }
    }

    /// A friend on one of the next few cells of the route, close by.
    fn tailgating(&self, view: &BotView) -> bool {
        self.path.iter().take(TAILGATE_CELLS).any(|&cell| {
            let (cx, cy) = center(cell);
            view.allies.iter().any(|&(ax, ay)| {
                (ax - cx).hypot(ay - cy) < 0.8 && (ax - view.x).hypot(ay - view.y) <= TAILGATE
            })
        })
    }

    /// The same goal another way, round the friends close by; or, if that
    /// is a long way round, a new goal.
    fn go_round(&mut self, view: &BotView) {
        let Some(goal) = self.goal else {
            return;
        };
        let here = (view.x as usize, view.y as usize);
        self.avoid.clear();
        for &(ax, ay) in view.allies {
            let cell = (ax as usize, ay as usize);
            if (ax - view.x).hypot(ay - view.y) <= TAILGATE + 1.0 && cell != here && cell != goal {
                self.avoid.push(cell);
            }
        }
        self.avoid
            .extend(self.blocked.filter(|&b| b != here && b != goal));
        let before = self.path.len();
        let found = self
            .finder
            .find(view.maze, here, goal, &self.avoid, &mut self.path);
        self.path_age = 0.0;
        self.via = None;
        self.skip_own_cell((view.x, view.y));
        if !found || self.path.len() > before + DETOUR_LIMIT + 1 {
            if matches!(self.role, Role::Holder { .. }) {
                // The post is the post: take the plain route after all.
                self.route_to(view.maze, (view.x, view.y), goal);
            } else {
                self.drop_route();
                self.pick_route(view);
            }
        }
    }

    /// Walk the route afresh from here, through the lane if one is ahead.
    fn repath(&mut self, view: &BotView) {
        let Some(goal) = self.goal else {
            return self.pick_route(view);
        };
        let via = self.via.filter(|v| self.path.contains(v));
        self.route_via(view.maze, (view.x, view.y), via, goal);
    }

    /// The nearest enemy in view: in range, in front (all round just after
    /// being hit, or close enough to be heard), and not behind a wall. One
    /// that friends are not yet fighting is preferred if it is not much
    /// further away.
    fn spot(&self, view: &BotView, profile: &Profile) -> Option<Target> {
        let alert = self.hurt_left > 0.0;
        let mut nearest: Option<(Target, f32)> = None;
        let mut free: Option<(Target, f32)> = None;
        for e in view.enemies.iter().filter(|e| e.id != self.id) {
            let d = (e.x - view.x).hypot(e.y - view.y);
            let bearing = (e.y - view.y).atan2(e.x - view.x);
            let in_front = angle_difference(bearing, self.yaw).abs() <= VIEW_HALF_ANGLE;
            if d > profile.sight
                || !(in_front || alert || d <= HEARING || Some(e.id) == self.target)
                || !clear_line(view.maze, vec2(view.x, view.y), vec2(e.x, e.y))
            {
                continue;
            }
            if nearest.is_none_or(|(_, n)| d < n) {
                nearest = Some((*e, d));
            }
            if view.engagers(e.id) < MAX_ENGAGERS && free.is_none_or(|(_, n)| d < n) {
                free = Some((*e, d));
            }
        }
        match (nearest, free) {
            (Some((n, nd)), Some((f, fd)))
                if Some(n.id) != self.target && !alert && fd <= nd + 4.0 =>
            {
                Some(f)
            }
            (nearest, _) => nearest.map(|(e, _)| e),
        }
    }

    /// The best weapon it has ammo for: by range when fighting, otherwise
    /// the best all-rounder.
    fn best_weapon(&self, view: &BotView, distance: Option<f32>) -> Option<Weapon> {
        use Weapon::*;
        let order: &[Weapon] = match distance {
            // Close: the rocket would hurt its owner.
            Some(d) if d < 3.0 => &[Shotgun, Smg, Railgun, Pistol, Rocket],
            Some(d) if d < 5.0 => &[Rocket, Shotgun, Smg, Railgun, Pistol],
            Some(d) if d < 9.0 => &[Rocket, Smg, Railgun, Shotgun, Pistol],
            Some(_) => &[Railgun, Smg, Rocket, Pistol, Shotgun],
            None => &[Smg, Railgun, Rocket, Shotgun, Pistol],
        };
        order.iter().copied().find(|&w| view.usable(w))
    }

    /// Reload an empty gun at once, and a half-empty one when nobody is around.
    fn wants_reload(&self, view: &BotView) -> bool {
        let spec = view.weapon.spec();
        let slot = view.slot(view.weapon);
        let spare = slot.reserve > 0 || spec.infinite_reserve;
        let calm = self.target.is_none() && slot.mag < spec.magazine / 2;
        !view.reloading && spare && (slot.mag == 0 || calm)
    }

    fn turn_toward(&mut self, yaw: f32, pitch: f32, max: f32) {
        let delta = angle_difference(yaw, self.yaw).clamp(-max, max);
        self.yaw = wrap_angle(self.yaw + delta);
        self.pitch += (pitch - self.pitch).clamp(-max, max);
    }

    /// Side-step across the line of fire, turning back when blocked. Uses
    /// the shared wall sliding, so it can never end up inside a wall.
    fn strafe(&mut self, view: &BotView, facing: f32, speed: f32, dt: f32) -> (f32, f32) {
        self.strafe_left -= dt;
        if self.strafe_left <= 0.0 {
            self.strafe_left = self.rng.range(0.6, 1.4);
            if self.rng.next_f32() < 0.5 {
                self.strafe_dir = -self.strafe_dir;
            }
        }
        let side = facing + std::f32::consts::FRAC_PI_2 * self.strafe_dir;
        let step = STRAFE_SPEED * speed * dt;
        let to = slide(
            view.maze,
            view.x,
            view.y,
            side.cos() * step,
            side.sin() * step,
        );
        if (to.0 - view.x).hypot(to.1 - view.y) < step * 0.5 {
            self.strafe_dir = -self.strafe_dir;
        }
        to
    }

    /// Route to the nearest health pickup no friend is heading for (the
    /// nearest of all if they all are), unless already on the way.
    fn head_for_health(&mut self, view: &BotView) {
        let cell = |&(x, y): &(f32, f32)| (x as usize, y as usize);
        let free = view.health_pickups.iter().any(|h| !view.claimed(cell(h)));
        let nearest = view
            .health_pickups
            .iter()
            .filter(|h| !free || !view.claimed(cell(h)))
            .min_by(|a, b| {
                let da = (a.0 - view.x).hypot(a.1 - view.y);
                let db = (b.0 - view.x).hypot(b.1 - view.y);
                da.total_cmp(&db)
            })
            .map(|&(x, y)| (x as usize, y as usize));
        let heading_there = self.path.back().copied() == nearest;
        if let Some(goal) = nearest.filter(|_| !heading_there || self.path_age >= PATH_LIFETIME) {
            self.route_to(view.maze, (view.x, view.y), goal);
        }
    }

    /// Follow the current route for one tick, covering at most `budget`.
    fn walk(&mut self, (mut x, mut y): (f32, f32), mut budget: f32) -> (f32, f32) {
        while budget > 0.0 {
            let Some(&(cx, cy)) = self.path.front() else {
                break;
            };
            let (tx, ty) = (cx as f32 + 0.5, cy as f32 + 0.5);
            let distance = (tx - x).hypot(ty - y);
            if distance > budget {
                x += (tx - x) / distance * budget;
                y += (ty - y) / distance * budget;
                break;
            }
            // Snap onto the waypoint: consecutive waypoints are neighbouring
            // open cells, so the segment between them never crosses a wall.
            (x, y) = (tx, ty);
            self.path.pop_front();
            // max() keeps the loop finite when already on the centre.
            budget -= distance.max(1e-4);
        }
        (x, y)
    }

    fn route_to(&mut self, maze: &Maze, from: (f32, f32), goal: (usize, usize)) {
        self.route_via(maze, from, None, goal);
    }

    /// A route to `goal`, through `via` if given (and reachable).
    fn route_via(
        &mut self,
        maze: &Maze,
        from: (f32, f32),
        via: Option<(usize, usize)>,
        goal: (usize, usize),
    ) {
        if self.goal != Some(goal) {
            self.goal_age = 0.0;
        }
        self.path_age = 0.0;
        self.goal = Some(goal);
        self.via = None;
        let start = (from.0 as usize, from.1 as usize);
        let blocked = self.blocked.filter(|&b| b != start && b != goal);
        let avoid = blocked.as_slice();
        if let Some(via) = via.filter(|&v| v != start && v != goal && Some(v) != blocked) {
            if self.finder.find(maze, start, via, avoid, &mut self.path) {
                // The second leg starts where the first ends.
                self.path.pop_back();
                if self.finder.extend(maze, via, goal, avoid, &mut self.path) {
                    self.via = Some(via);
                    self.skip_own_cell(from);
                    return;
                }
            }
        }
        if !self.finder.find(maze, start, goal, avoid, &mut self.path) {
            self.goal = None;
        }
        self.skip_own_cell(from);
    }

    /// A route starts on the cell the bot stands in. Walking back to that
    /// cell's centre first would turn it round whenever it re-plans mid-cell
    /// (and a bot re-planning every few ticks would never get anywhere), so
    /// when it is already on the line to the next cell it heads straight
    /// there. Near that line its body clears the walls beside both cells.
    fn skip_own_cell(&mut self, (x, y): (f32, f32)) {
        let (Some(&here), Some(&next)) = (self.path.front(), self.path.get(1)) else {
            return;
        };
        let (cx, cy) = center(next);
        let on_line = if here.0 == next.0 {
            (x - cx).abs() <= ON_LINE
        } else {
            (y - cy).abs() <= ON_LINE
        };
        if here == (x as usize, y as usize) && on_line {
            self.path.pop_front();
        }
    }
}

/// Breadth-first search over the maze's open cells with buffers kept
/// between searches, so re-planning allocates nothing once they have grown.
#[derive(Default)]
struct Pathfinder {
    /// Per cell: the next cell towards the goal (the search runs from the
    /// goal, so a route reads forwards from the start), or u32::MAX.
    next: Vec<u32>,
    queue: VecDeque<u32>,
}

impl Pathfinder {
    /// Replace `out` with the shortest route from `start` to `goal`, both
    /// ends included, never through `avoid`. False (and `out` empty) if
    /// there is none.
    fn find(
        &mut self,
        maze: &Maze,
        start: (usize, usize),
        goal: (usize, usize),
        avoid: &[(usize, usize)],
        out: &mut VecDeque<(usize, usize)>,
    ) -> bool {
        out.clear();
        self.search(maze, start, goal, avoid, out)
    }

    /// Append the route from `start` to `goal` to `out`. False (and `out`
    /// untouched) if there is none.
    fn extend(
        &mut self,
        maze: &Maze,
        start: (usize, usize),
        goal: (usize, usize),
        avoid: &[(usize, usize)],
        out: &mut VecDeque<(usize, usize)>,
    ) -> bool {
        self.search(maze, start, goal, avoid, out)
    }

    fn search(
        &mut self,
        maze: &Maze,
        start: (usize, usize),
        goal: (usize, usize),
        avoid: &[(usize, usize)],
        out: &mut VecDeque<(usize, usize)>,
    ) -> bool {
        let open = |(x, y): (usize, usize)| !maze.is_wall(x as i32, y as i32);
        if !open(start) || !open(goal) {
            return false;
        }
        let width = maze.width;
        let index = |(x, y): (usize, usize)| (y * width + x) as u32;
        let cell = |i: u32| (i as usize % width, i as usize / width);
        self.next.clear();
        self.next.resize(width * maze.height, u32::MAX);
        self.queue.clear();
        self.next[index(goal) as usize] = index(goal);
        self.queue.push_back(index(goal));
        let from = index(start);
        while let Some(current) = self.queue.pop_front() {
            if current == from {
                let mut at = from;
                out.push_back(cell(at));
                while at != index(goal) {
                    at = self.next[at as usize];
                    out.push_back(cell(at));
                }
                return true;
            }
            let (x, y) = cell(current);
            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if maze.is_wall(nx, ny) {
                    continue;
                }
                let neighbour = (nx as usize, ny as usize);
                let i = index(neighbour);
                if self.next[i as usize] == u32::MAX
                    && (neighbour == start || !avoid.contains(&neighbour))
                {
                    self.next[i as usize] = current;
                    self.queue.push_back(i);
                }
            }
        }
        false
    }
}

/// Shortest cell path including both ends, or None if the goal is walled off.
#[cfg(test)]
fn shortest_path(
    maze: &Maze,
    start: (usize, usize),
    goal: (usize, usize),
) -> Option<Vec<(usize, usize)>> {
    let mut route = VecDeque::new();
    Pathfinder::default()
        .find(maze, start, goal, &[], &mut route)
        .then(|| route.into())
}

fn center((x, y): (usize, usize)) -> (f32, f32) {
    (x as f32 + 0.5, y as f32 + 0.5)
}

/// Is `cell` on the patch a holder guards round `post`?
fn near_post(cell: (usize, usize), post: (usize, usize)) -> bool {
    cell.0.abs_diff(post.0) as i32 <= GUARD_RADIUS && cell.1.abs_diff(post.1) as i32 <= GUARD_RADIUS
}

/// The open cell whose centre is nearest (x, y).
fn nearest_open(open: &[(usize, usize)], (x, y): (f32, f32)) -> Option<(usize, usize)> {
    open.iter().copied().min_by(|&a, &b| {
        let (ax, ay) = center(a);
        let (bx, by) = center(b);
        ((ax - x).powi(2) + (ay - y).powi(2)).total_cmp(&((bx - x).powi(2) + (by - y).powi(2)))
    })
}

/// A slide's speed, as a share of the run: from SLIDE_SPEED at the start
/// down to a crouch's by the end.
fn slide_pace(elapsed: f32) -> f32 {
    let t = (elapsed / SLIDE_TIME).clamp(0.0, 1.0);
    SLIDE_SPEED + (Stance::Crouch.speed() - SLIDE_SPEED) * t
}

/// The pitch that lobs a grenade about `distance` before its first bounce
/// (the textbook range of a throw from the floor; the rest is rolling).
/// Out of reach, it goes at 45 degrees and rolls the rest of the way.
fn throw_pitch(distance: f32) -> f32 {
    let reach = (distance * GRAVITY / (GRENADE_SPEED * GRENADE_SPEED)).clamp(0.0, 1.0);
    0.5 * reach.asin() - THROW_LIFT
}

/// Shortest signed rotation from `b` to `a`, in -PI..=PI.
fn angle_difference(a: f32, b: f32) -> f32 {
    wrap_angle(a - b)
}

fn wrap_angle(angle: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let mut angle = angle % tau;
    if angle > std::f32::consts::PI {
        angle -= tau;
    } else if angle < -std::f32::consts::PI {
        angle += tau;
    }
    angle
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::movement::collides;
    use crate::game::MOVE_SPEED;
    use crate::maze::generate;

    /// 7x3 grid: an open corridor on row 1 with a single wall pillar at x=3.
    fn corridor_with_pillar() -> Maze {
        Maze::decode("#######|#..#..#|#######").unwrap()
    }

    fn open_room() -> Maze {
        Maze::decode("############|#..........#|#..........#|#..........#|############").unwrap()
    }

    fn loadout(weapons: &[Weapon]) -> [WeaponSlot; 5] {
        let mut slots = [WeaponSlot::default(); 5];
        for &w in weapons {
            slots[w.index() as usize] = WeaponSlot {
                owned: true,
                mag: w.spec().magazine,
                reserve: w.spec().reserve_pickup,
            };
        }
        slots
    }

    /// A little world for one bot: it moves where it says (walls allowing).
    struct Sim {
        maze: Maze,
        x: f32,
        y: f32,
        health: i32,
        weapon: Weapon,
        slots: [WeaponSlot; 5],
        enemies: Vec<Target>,
        health_pickups: Vec<(f32, f32)>,
        grenades: u8,
        open: Vec<(usize, usize)>,
        allies: Vec<(f32, f32)>,
        claimed: Vec<(usize, usize)>,
        engaged: Vec<u32>,
        items: Vec<(usize, usize)>,
        role: Role,
        enemy_home: Option<(f32, f32)>,
    }

    impl Sim {
        fn new(maze: Maze, at: (f32, f32)) -> Sim {
            Sim {
                open: maze.open_cells(),
                maze,
                x: at.0,
                y: at.1,
                health: 100,
                weapon: Weapon::Smg,
                slots: loadout(&[Weapon::Pistol, Weapon::Smg]),
                enemies: Vec::new(),
                health_pickups: Vec::new(),
                grenades: 0,
                allies: Vec::new(),
                claimed: Vec::new(),
                engaged: Vec::new(),
                items: Vec::new(),
                role: Role::Roamer,
                enemy_home: None,
            }
        }

        fn step(&mut self, bot: &mut Bot, dt: f32) -> BotAction {
            bot.set_role(self.role);
            let view = BotView {
                maze: &self.maze,
                open_cells: &self.open,
                x: self.x,
                y: self.y,
                health: self.health,
                weapon: self.weapon,
                slots: &self.slots,
                reloading: false,
                ready: true,
                enemies: &self.enemies,
                health_pickups: &self.health_pickups,
                items: &self.items,
                grenades: self.grenades,
                allies: &self.allies,
                claimed: &self.claimed,
                engaged: &self.engaged,
                home: None,
                enemy_home: self.enemy_home,
                coverage: None,
            };
            let action = bot.think(&view, dt);
            if !collides(&self.maze, action.x, action.y) {
                (self.x, self.y) = (action.x, action.y);
            }
            if let Some(weapon) = action.switch_to {
                self.weapon = weapon;
            }
            action
        }
    }

    fn enemy(id: u32, x: f32, y: f32) -> Target {
        Target::standing(id, x, y)
    }

    #[test]
    fn a_patrolling_bot_never_walks_into_a_wall() {
        let maze = generate(2);
        let start = maze.open_cells()[0];
        let mut sim = Sim::new(maze, (start.0 as f32 + 0.5, start.1 as f32 + 0.5));
        let mut bot = Bot::new(1, BotSkill::Normal, 7);
        for tick in 0..4000 {
            let action = sim.step(&mut bot, 0.05);
            assert!(
                !collides(&sim.maze, action.x, action.y),
                "tick {tick}: bot walked into a wall at {},{}",
                action.x,
                action.y
            );
        }
    }

    #[test]
    fn a_bot_fires_at_a_visible_enemy_but_only_after_reacting() {
        for skill in [BotSkill::Easy, BotSkill::Normal, BotSkill::Hard] {
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.enemies = vec![enemy(9, 6.5, 2.5)];
            let mut bot = Bot::new(4, skill, 3);
            let first_shot = (1..200).find(|_| sim.step(&mut bot, 0.02).fire);
            let tick = first_shot.unwrap_or_else(|| panic!("{skill:?} bot never fired"));
            let reaction = skill.profile().reaction;
            assert!(
                tick as f32 * 0.02 >= reaction * 0.8,
                "{skill:?} fired after {tick} ticks"
            );
        }
    }

    #[test]
    fn a_bot_holds_fire_when_a_wall_hides_the_enemy() {
        let mut sim = Sim::new(corridor_with_pillar(), (1.5, 1.5));
        sim.enemies = vec![enemy(2, 5.5, 1.5)];
        let mut bot = Bot::new(1, BotSkill::Hard, 11);
        for _ in 0..100 {
            // Pinned, so it cannot walk around the pillar to look.
            (sim.x, sim.y) = (1.5, 1.5);
            assert!(!sim.step(&mut bot, 0.05).fire);
        }
    }

    #[test]
    fn a_bot_aims_worse_on_easy_than_on_hard() {
        let error = |skill: BotSkill| {
            let mut total = 0.0;
            let mut shots = 0;
            let mut bot = Bot::new(4, skill, 99);
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.enemies = vec![enemy(9, 8.5, 2.5)];
            for _ in 0..3000 {
                (sim.x, sim.y) = (1.5, 2.5);
                let action = sim.step(&mut bot, 0.02);
                if action.fire {
                    total += angle_difference(action.yaw, 0.0).abs();
                    shots += 1;
                }
            }
            assert!(shots > 10, "{skill:?} fired {shots} times");
            total / shots as f32
        };
        let (easy, hard) = (error(BotSkill::Easy), error(BotSkill::Hard));
        assert!(easy > hard * 2.0, "easy {easy} vs hard {hard}");
    }

    #[test]
    fn a_bot_takes_the_shotgun_close_the_rocket_mid_and_the_railgun_far() {
        let all = [
            Weapon::Pistol,
            Weapon::Smg,
            Weapon::Shotgun,
            Weapon::Railgun,
            Weapon::Rocket,
        ];
        for (distance, wanted) in [
            (1.5, Weapon::Shotgun),
            (6.0, Weapon::Rocket),
            (9.5, Weapon::Railgun),
        ] {
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.slots = loadout(&all);
            sim.enemies = vec![enemy(9, 1.5 + distance, 2.5)];
            let mut bot = Bot::new(4, BotSkill::Normal, 3);
            let switched = (0..20).find_map(|_| sim.step(&mut bot, 0.05).switch_to);
            assert_eq!(switched, Some(wanted), "at {distance} tiles");
        }
    }

    #[test]
    fn an_empty_gun_is_reloaded_or_swapped() {
        let mut sim = Sim::new(open_room(), (1.5, 2.5));
        sim.slots[Weapon::Smg.index() as usize].mag = 0;
        let mut bot = Bot::new(4, BotSkill::Normal, 3);
        assert!(sim.step(&mut bot, 0.05).reload);

        // Nothing left at all: change weapon instead.
        sim.slots[Weapon::Smg.index() as usize].reserve = 0;
        let action = sim.step(&mut bot, 0.05);
        assert!(!action.reload);
        assert_eq!(action.switch_to, Some(Weapon::Pistol));
    }

    #[test]
    fn a_hurt_bot_walks_to_the_health() {
        let mut sim = Sim::new(open_room(), (1.5, 1.5));
        sim.health = 20;
        sim.health_pickups = vec![(9.5, 3.5)];
        let mut bot = Bot::new(4, BotSkill::Normal, 3);
        for _ in 0..200 {
            sim.step(&mut bot, 0.05);
        }
        assert!(
            (sim.x - 9.5).abs() < 0.1 && (sim.y - 3.5).abs() < 0.1,
            "at {} {}",
            sim.x,
            sim.y
        );
    }

    #[test]
    fn bfs_pathing_reaches_a_target() {
        let maze = generate(1);
        let open = maze.open_cells();
        let (start, goal) = (open[0], open[open.len() - 1]);
        let route = shortest_path(&maze, start, goal).expect("a generated maze is connected");
        assert_eq!(route.first(), Some(&start));
        assert_eq!(route.last(), Some(&goal));
        for window in route.windows(2) {
            let (a, b) = (window[0], window[1]);
            assert_eq!(
                a.0.abs_diff(b.0) + a.1.abs_diff(b.1),
                1,
                "one cell at a time"
            );
            assert!(!maze.is_wall(b.0 as i32, b.1 as i32));
        }
    }

    #[test]
    fn a_bot_is_slower_than_a_player_and_forgets_its_route_on_respawn() {
        let maze = generate(1);
        let start = maze.open_cells()[0];
        let at = (start.0 as f32 + 0.5, start.1 as f32 + 0.5);
        let mut sim = Sim::new(maze, at);
        let mut bot = Bot::new(2, BotSkill::Normal, 5);
        let action = sim.step(&mut bot, 0.25);
        let travelled = (action.x - at.0).hypot(action.y - at.1);
        assert!(
            travelled <= BOT_SPEED * 0.25 + 1e-3,
            "moved {travelled} in a quarter second"
        );
        const { assert!(BOT_SPEED < MOVE_SPEED, "a bot must be outrunnable") };

        bot.respawn();
        assert!(bot.path.is_empty() && bot.target.is_none());
    }

    #[test]
    fn a_bot_throws_a_grenade_at_middle_range_now_and_then() {
        let mut sim = Sim::new(open_room(), (1.5, 2.5));
        sim.enemies = vec![enemy(9, 6.5, 2.5)];
        sim.grenades = 2;
        let mut bot = Bot::new(4, BotSkill::Normal, 3);
        let mut throws = Vec::new();
        for tick in 0..1500 {
            // Pinned, facing the enemy five tiles away, for 30 s.
            (sim.x, sim.y) = (1.5, 2.5);
            let action = sim.step(&mut bot, 0.02);
            assert!(!(action.throw && action.fire), "throw and fire at once");
            if action.throw {
                assert!(
                    action.pitch > -0.3 && action.pitch < 1.0,
                    "lobbed at {}",
                    action.pitch
                );
                throws.push(tick as f32 * 0.02);
            }
        }
        assert!(
            (1..=4).contains(&throws.len()),
            "{} throws in 30 s: {throws:?}",
            throws.len()
        );
        for pair in throws.windows(2) {
            assert!(pair[1] - pair[0] >= THROW_PAUSE * 0.75, "{throws:?}");
        }

        // None left, or the enemy too close: no throw.
        for (grenades, x) in [(0, 6.5), (2, 2.5)] {
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.enemies = vec![enemy(9, x, 2.5)];
            sim.grenades = grenades;
            let mut bot = Bot::new(4, BotSkill::Normal, 3);
            for _ in 0..1500 {
                (sim.x, sim.y) = (1.5, 2.5);
                assert!(!sim.step(&mut bot, 0.02).throw);
            }
        }
    }

    #[test]
    fn a_bot_sometimes_kneels_at_range_but_never_up_close() {
        let mut kneeled = 0;
        for seed in 0..20 {
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.enemies = vec![enemy(9, 9.5, 2.5)];
            let mut bot = Bot::new(4, BotSkill::Hard, seed);
            for _ in 0..100 {
                (sim.x, sim.y) = (1.5, 2.5);
                let action = sim.step(&mut bot, 0.02);
                if action.stance == Stance::Crouch {
                    kneeled += 1;
                    assert_eq!(action.lift, 0.0, "nobody hops on one knee");
                    break;
                }
            }
        }
        assert!((1..20).contains(&kneeled), "{kneeled} of 20 bots kneeled");

        // Close in, nobody kneels.
        for seed in 0..20 {
            let mut sim = Sim::new(open_room(), (1.5, 2.5));
            sim.enemies = vec![enemy(9, 3.5, 2.5)];
            let mut bot = Bot::new(4, BotSkill::Hard, seed);
            for _ in 0..100 {
                (sim.x, sim.y) = (1.5, 2.5);
                assert_eq!(sim.step(&mut bot, 0.02).stance, Stance::Stand);
            }
        }
    }

    #[test]
    fn a_roaming_bot_hops_rarely_and_lands_again() {
        let maze = generate(2);
        let start = maze.open_cells()[0];
        let mut sim = Sim::new(maze, (start.0 as f32 + 0.5, start.1 as f32 + 0.5));
        let mut bot = Bot::new(1, BotSkill::Normal, 7);
        let (mut airborne_ticks, mut hops, mut was_up) = (0, 0, false);
        for _ in 0..6000 {
            let action = sim.step(&mut bot, 0.05);
            assert!(action.lift <= crate::game::MAX_JUMP_HEIGHT + 1e-3);
            let up = action.lift > 0.0;
            if up && !was_up {
                hops += 1;
            }
            airborne_ticks += up as usize;
            was_up = up;
        }
        // 300 s of roaming at 0.04 hops a second: about a dozen.
        assert!((2..=40).contains(&hops), "{hops} hops");
        assert!(
            airborne_ticks < 6000 / 10,
            "in the air {airborne_ticks} of 6000 ticks"
        );
    }

    #[test]
    fn skills_parse_from_their_codes() {
        for skill in [BotSkill::Easy, BotSkill::Normal, BotSkill::Hard] {
            assert_eq!(BotSkill::from_code(skill.code()), Some(skill));
        }
        assert_eq!(BotSkill::from_code("godlike"), None);
    }

    /// 22x9: one open room, big enough to be out of point-blank range.
    fn hall() -> Maze {
        let wall = "#".repeat(22);
        let row = format!("#{}#", ".".repeat(20));
        let rows: Vec<&str> = std::iter::once(wall.as_str())
            .chain(std::iter::repeat_n(row.as_str(), 7))
            .chain(std::iter::once(wall.as_str()))
            .collect();
        Maze::decode(&rows.join("|")).unwrap()
    }

    /// The most a gait lets a bot cover per second, in the stance it is in.
    fn top_speed(gait: Gait, stance: Stance) -> f32 {
        BOT_SPEED
            * match gait {
                Gait::Walk => WALK_SPEED,
                Gait::Run => stance.speed(),
                Gait::Sprint => SPRINT_SPEED,
                Gait::Slide => SLIDE_SPEED,
            }
    }

    #[test]
    fn a_bot_leaves_an_enemy_two_friends_are_fighting_and_works_round_to_a_flank() {
        let mut sim = Sim::new(hall(), (2.5, 4.5));
        // Seven tiles ahead, looking away: no threat, not point blank.
        sim.enemies = vec![enemy(9, 9.5, 4.5)];
        sim.engaged = vec![9, 9];
        let mut bot = Bot::new(4, BotSkill::Hard, 3);
        let start = (sim.x, sim.y);
        for tick in 0..90 {
            let action = sim.step(&mut bot, 1.0 / 60.0);
            assert!(!action.fire, "tick {tick}: joined the pile-up");
            assert_eq!(bot.engaged(), None);
        }
        let goal = bot.goal().expect("a flanking route");
        let (gx, gy) = center(goal);
        assert!(
            (gy - 4.5).abs() >= 2.0,
            "the flank {goal:?} is off the line of fire"
        );
        assert!((sim.x - start.0).hypot(sim.y - start.1) > 0.5, "it moved");
        assert!((gx - 9.5).hypot(gy - 4.5) < 5.0, "and closes in: {goal:?}");
        // The flank runs its course (or gets there), and then it joins in.
        let fired = (0..400).any(|_| sim.step(&mut bot, 1.0 / 60.0).fire);
        assert!(fired, "it never joined the fight");

        // With a single friend on the enemy, it takes them on at once.
        let mut sim = Sim::new(hall(), (2.5, 4.5));
        sim.enemies = vec![enemy(9, 9.5, 4.5)];
        sim.engaged = vec![9];
        let mut bot = Bot::new(4, BotSkill::Hard, 3);
        assert!((0..60).any(|_| sim.step(&mut bot, 1.0 / 60.0).fire));
    }

    #[test]
    fn a_bot_that_is_shot_fights_back_whoever_else_is_on_the_enemy() {
        let mut sim = Sim::new(hall(), (12.5, 4.5));
        // Behind it, beyond earshot, and already fought by two friends.
        sim.enemies = vec![enemy(9, 5.5, 4.5)];
        sim.engaged = vec![9, 9];
        let mut bot = Bot::new(4, BotSkill::Normal, 3);
        for _ in 0..30 {
            (sim.x, sim.y) = (12.5, 4.5);
            assert!(!sim.step(&mut bot, 1.0 / 60.0).fire);
        }
        sim.health -= 20;
        let answered = (0..90).any(|_| {
            (sim.x, sim.y) = (12.5, 4.5);
            sim.step(&mut bot, 1.0 / 60.0).fire
        });
        assert!(answered, "shot in the back and never answered");
        assert_eq!(bot.engaged(), Some(9));
    }

    #[test]
    fn a_bot_goes_round_a_friend_ahead_of_it_in_a_corridor() {
        // A ring: two equally short ways from one corner to the other.
        let ring = Maze::decode("#######|#.....#|#.###.#|#.....#|#######").unwrap();
        let mut sim = Sim::new(ring, (1.5, 1.5));
        let mut bot = Bot::new(4, BotSkill::Normal, 3);
        bot.route_to(&sim.maze, (1.5, 1.5), (5, 3));
        let blocked = bot.path[2];
        // A friend stands two cells down that way.
        sim.allies = vec![center(blocked)];
        for _ in 0..10 {
            (sim.x, sim.y) = (1.5, 1.5);
            sim.step(&mut bot, 1.0 / 60.0);
        }
        assert_eq!(bot.goal(), Some((5, 3)), "same place");
        assert!(
            !bot.path.contains(&blocked),
            "still queued behind the friend: {:?}",
            bot.path
        );
    }

    #[test]
    fn a_roaming_bot_heads_away_from_friends_and_their_destinations() {
        for seed in 0..20 {
            let mut sim = Sim::new(hall(), (10.5, 4.5));
            // Friends on the west side, and one heading east.
            sim.allies = vec![(2.5, 2.5), (3.5, 6.5)];
            sim.claimed = vec![(18, 4)];
            let mut bot = Bot::new(4, BotSkill::Normal, seed);
            sim.step(&mut bot, 1.0 / 60.0);
            let goal = bot.goal().expect("somewhere to go");
            let (gx, gy) = center(goal);
            let nearest = [(2.5f32, 2.5f32), (3.5, 6.5), (18.5, 4.5)]
                .iter()
                .map(|&(x, y)| (x - gx).hypot(y - gy))
                .fold(f32::MAX, f32::min);
            assert!(
                nearest >= 3.0,
                "seed {seed}: {goal:?} is {nearest} from a friend"
            );
        }
    }

    #[test]
    fn a_bot_sprints_to_far_goals_and_slides_only_out_of_a_sprint() {
        let maze = generate(3);
        let start = maze.open_cells()[0];
        let mut sim = Sim::new(maze, (start.0 as f32 + 0.5, start.1 as f32 + 0.5));
        let mut bot = Bot::new(1, BotSkill::Hard, 5);
        let dt = 1.0 / 60.0;
        let (mut sprints, mut slides, mut slide_ticks) = (0, 0, 0);
        let mut before = Gait::Run;
        for tick in 0..60 * 240 {
            let from = (sim.x, sim.y);
            let action = sim.step(&mut bot, dt);
            let moved = (action.x - from.0).hypot(action.y - from.1);
            assert!(
                moved <= top_speed(action.gait, action.stance) * dt + 1e-4,
                "tick {tick}: {moved} at {:?} {:?}",
                action.gait,
                action.stance
            );
            match action.gait {
                Gait::Sprint => {
                    assert_eq!(
                        action.stance,
                        Stance::Stand,
                        "tick {tick}: sprint off its feet"
                    );
                    sprints += 1;
                }
                Gait::Slide => {
                    assert_eq!(action.stance, Stance::Crouch, "tick {tick}");
                    assert!(
                        matches!(before, Gait::Sprint | Gait::Slide),
                        "tick {tick}: a slide out of a {before:?}"
                    );
                    slides += (before == Gait::Sprint) as usize;
                    slide_ticks += 1;
                }
                Gait::Walk | Gait::Run => {}
            }
            before = action.gait;
        }
        assert!(sprints > 60 * 20, "sprinted {sprints} ticks in 4 minutes");
        assert!(slides > 0, "never slid round a corner");
        assert!(
            slide_ticks as f32 * dt <= slides as f32 * (SLIDE_TIME + 2.0 * dt),
            "slides too long: {slide_ticks} ticks for {slides}"
        );
    }

    #[test]
    fn a_holder_gets_to_its_post_and_walks_its_patch() {
        let mut sim = Sim::new(hall(), (1.5, 1.5));
        sim.role = Role::Holder { post: (16, 5) };
        let mut bot = Bot::new(4, BotSkill::Normal, 3);
        for _ in 0..60 * 12 {
            sim.step(&mut bot, 1.0 / 60.0);
        }
        let (mut near, mut walked) = (0, 0);
        for _ in 0..60 * 20 {
            let action = sim.step(&mut bot, 1.0 / 60.0);
            near += ((sim.x - 16.5).abs() <= 3.0 && (sim.y - 5.5).abs() <= 3.0) as usize;
            walked += (action.gait == Gait::Walk) as usize;
        }
        assert_eq!(near, 60 * 20, "wandered off its post");
        assert!(
            walked > 60,
            "never walked quietly on guard ({walked} ticks)"
        );
    }

    #[test]
    fn coverage_goes_stale_until_someone_walks_there() {
        let mut coverage = Coverage::new(&open_room());
        assert_eq!(
            coverage.staleness(2.5, 2.5),
            1.0,
            "nobody has been anywhere"
        );
        coverage.set_time(100.0);
        coverage.visit(2.5, 2.5);
        assert_eq!(coverage.staleness(2.5, 2.5), 0.0);
        assert_eq!(coverage.staleness(9.5, 2.5), 1.0, "another sector");
        coverage.set_time(100.0 + STALE_TIME / 2.0);
        assert!((coverage.staleness(2.5, 2.5) - 0.5).abs() < 1e-4);
        // Off the map is never inviting.
        assert_eq!(coverage.staleness(-1.0, 2.5), 0.0);
    }
}
