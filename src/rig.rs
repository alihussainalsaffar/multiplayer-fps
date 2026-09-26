//! Procedural animation for the humanoid characters.
//!
//! macroquad has no skeletal animation and the project takes no dependency
//! for one, but a Kenney-style character keeps each body part as its own
//! OBJ group. That is enough for a rig: every part is a rigid piece that
//! rotates about one joint, and a pose is six matrices. The joints are read
//! off the group bounds rather than hard-coded, so a re-exported model with
//! different proportions still bends in the right places.
//!
//! The one exception is the knee. A crouch needs a leg that folds, so each
//! leg is cut in two at build time and the shin below the cut gets a seventh
//! and eighth matrix of its own. Standing, the knees stay straight and the
//! leg is still one rigid piece.
//!
//! Model space conventions, shared with the rest of the game: Y is up, the
//! character faces -Z, so its own right is +X. A positive rotation about X
//! swings a hanging limb forward (towards -Z) and tilts the face up; the
//! tests pin both down rather than trusting this comment.
//!
//! Every stance is a set of joint angles, and a blend between stances is a
//! blend of angles, so a stance change the client eases in is a smooth
//! movement. After the joints are posed the whole body is dropped (or
//! raised) until its lowest point touches the floor: that one rule keeps the
//! feet planted in a walk, a crouch and a waddle, lays a prone body on its
//! belly and a dead one on its back, without per-pose height tables.

use std::f32::consts::{FRAC_PI_2, PI};

use macroquad::models::{Mesh, Vertex};
use macroquad::prelude::*;

use crate::game::{Stance, PLAYER_HEIGHT};
use crate::mesh3d::Model;
use crate::obj;

pub const PART_COUNT: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    LegLeft,
    LegRight,
    Torso,
    ArmLeft,
    ArmRight,
    Head,
}

impl Part {
    pub const ALL: [Part; PART_COUNT] = [
        Part::LegLeft,
        Part::LegRight,
        Part::Torso,
        Part::ArmLeft,
        Part::ArmRight,
        Part::Head,
    ];

    /// The OBJ group name Kenney's exporter gives this part.
    pub fn group_name(self) -> &'static str {
        match self {
            Part::LegLeft => "leg-left",
            Part::LegRight => "leg-right",
            Part::Torso => "torso",
            Part::ArmLeft => "arm-left",
            Part::ArmRight => "arm-right",
            Part::Head => "head",
        }
    }

    /// Which of the two knees this part has, if it is a leg.
    fn leg(self) -> Option<usize> {
        match self {
            Part::LegLeft => Some(0),
            Part::LegRight => Some(1),
            _ => None,
        }
    }
}

const fn deg(degrees: f32) -> f32 {
    degrees * PI / 180.0
}

/// Leg swing either side of vertical at full run speed.
const LEG_SWING: f32 = deg(35.0);
/// Arm counter-swing at full speed. The gun arm is always aiming, so only
/// the support arm swings, and only by `SUPPORT_SWING_SHARE` of this: it is
/// holding the gun too.
const ARM_SWING: f32 = deg(25.0);
const SUPPORT_SWING_SHARE: f32 = 0.3;
/// How far the gun arm is raised from hanging. A touch under a right angle
/// reads as a relaxed aim rather than a salute; the hand frame undoes it, so
/// the gun itself still points exactly along the aim.
const AIM_RAISE: f32 = deg(85.0);
/// The support arm reaches forward a little less than the gun arm ...
const SUPPORT_RAISE: f32 = deg(70.0);
/// ... and turns in across the chest towards the gun.
const SUPPORT_TURN_IN: f32 = deg(25.0);
/// Past these the arms would pass through the head or the legs.
const ARM_PITCH_LIMIT: f32 = deg(60.0);
const HEAD_PITCH_LIMIT: f32 = deg(35.0);
/// Gun arm kick at full recoil, and how far the shoulder is shoved back, as a
/// fraction of height.
const RECOIL_KICK: f32 = deg(14.0);
const RECOIL_SHOVE: f32 = 0.012;
/// The melee strike: the lean into it, the gun arm's lift, the shoulders'
/// drive forward (a share of the height) and the gun's turn in the hand.
const MELEE_LEAN: f32 = deg(14.0);
const MELEE_RAISE: f32 = deg(22.0);
const MELEE_THRUST: f32 = 0.09;
const MELEE_GUN_YAW: f32 = deg(-50.0);
const MELEE_GUN_PITCH: f32 = deg(10.0);
const MELEE_GUN_ROLL: f32 = deg(-35.0);

/// How far out a melee strike is, 0..1, from `AnimState::melee` (1 as it
/// starts, falling to 0): out in the first third, back over the rest.
fn strike_arc(melee: f32) -> f32 {
    if melee <= 0.0 {
        return 0.0;
    }
    let p = 1.0 - melee.clamp(0.0, 1.0);
    let t = if p < 0.35 { p / 0.35 } else { 1.0 - (p - 0.35) / 0.65 };
    smoothstep(t)
}
/// Idle breathing: amplitude as a fraction of height (a few millimetres on a
/// person), and rate in radians per second (about one breath in four).
const BREATH: f32 = 0.0015;
const BREATH_RATE: f32 = 1.6;
/// How far the body topples backward when it dies.
const FALL: f32 = FRAC_PI_2;
/// Where the arms end up once fallen: thrown up past the head, nearly in
/// line with the body so the corpse lies flat instead of reaching up.
const DEATH_ARM: f32 = deg(165.0);
/// Amplitude of the arm flail while falling.
const FLAIL: f32 = deg(18.0);
/// Grip height above the bottom of the hanging arm, as a fraction of the
/// arm's length: the fist, not the fingertips.
const GRIP: f32 = 0.12;

/// Aiming down the sights (`AnimState::aim`): the gun arm comes up a little
/// further and turns in across the chest, which brings the hand to shoulder
/// height in front of the face with the sights at the eye; the support arm
/// rises and turns in under the gun; the head nods and leans over onto the
/// stock. The hand frame undoes all of it, so the gun still points exactly
/// along the aim.
const ADS_RAISE: f32 = deg(10.0);
const ADS_TURN_IN: f32 = deg(24.0);
const ADS_SUPPORT_RAISE: f32 = deg(16.0);
const ADS_SUPPORT_TURN_IN: f32 = deg(8.0);
const ADS_HEAD_NOD: f32 = deg(6.0);
const ADS_HEAD_TILT: f32 = deg(11.0);
/// Prone the sights come up lower and tighter: barely any raise, more turn
/// in (about the torso's forward axis, as the prone support arm turns).
const PRONE_ADS_RAISE: f32 = deg(3.0);
const PRONE_ADS_TURN_IN: f32 = deg(16.0);
const PRONE_ADS_SUPPORT_TURN_IN: f32 = deg(6.0);

/// Where the knee is, as a fraction of the leg down from the hip.
const KNEE_AT: f32 = 0.5;

/// The full crouch, before it is scaled to fit the hitbox: the thigh swings
/// forward to about level, the shin tips back from vertical (so the knee is
/// ahead of the foot and the heel comes up), and the back leans in. The
/// build solves one depth factor for all three so the head lands where
/// `Stance::Crouch` says it is.
const CROUCH_THIGH: f32 = deg(88.0);
const CROUCH_SHIN: f32 = deg(38.0);
const CROUCH_LEAN: f32 = deg(26.0);
/// Crouched, the knees turn out either side of the chest, as they do in a
/// real squat (and so they show past the arms).
const CROUCH_KNEES_OUT: f32 = deg(16.0);
/// Leg swing of a crouched walk: a short shuffle, not a stride. The leg that
/// swings back also sinks into its knee, which keeps the waddle low instead
/// of vaulting the body over the planted foot.
const CROUCH_SWING: f32 = deg(16.0);
const CROUCH_SINK: f32 = deg(24.0);

/// Lying on the belly the legs tip down a touch, so the toes rest on the
/// floor rather than the legs floating over the thicker chest.
const PRONE_LEG: f32 = deg(4.0);
/// Where the arms point prone, measured like `AIM_RAISE` from hanging in the
/// world: the gun arm near level, the support arm a little lower, turned in
/// towards the gun along the floor.
const PRONE_AIM_RAISE: f32 = deg(94.0);
const PRONE_SUPPORT_RAISE: f32 = deg(88.0);
const PRONE_TURN_IN: f32 = deg(12.0);
/// Prone, the aim only nods the head, arms and gun: this share of the pitch,
/// and no further than the limit.
const PRONE_PITCH_SHARE: f32 = 0.5;
const PRONE_PITCH_LIMIT: f32 = deg(12.0);
/// A prone body goes limp face down, arms out in front along the floor.
const PRONE_DEATH_ARM: f32 = deg(172.0);
/// Crawling: each knee in turn draws up and out, the arms take turns to
/// reach, by these angles and this fraction of height.
const CRAWL_KNEE: f32 = deg(40.0);
const CRAWL_SPLAY: f32 = deg(14.0);
const CRAWL_ARM: f32 = deg(6.0);
const CRAWL_REACH: f32 = 0.03;

/// Mid-jump the legs tuck, fully once the feet are this fraction of the
/// height off the floor: the thighs come up and the knees fold. The arms
/// rise a little for balance (the gun still aims true).
const TUCK_AT: f32 = 0.2;
const TUCK_THIGH: f32 = deg(45.0);
const TUCK_KNEE: f32 = deg(80.0);
const TUCK_ARMS: f32 = deg(10.0);

/// Sprinting (`AnimState::sprint`): a longer stride with the knees driven
/// forward and the recovering leg's heel kicked up behind; the kick peaks
/// this far (radians of phase) before the thigh passes vertical.
const SPRINT_SWING: f32 = deg(44.0);
const SPRINT_DRIVE: f32 = deg(6.0);
const SPRINT_KICK: f32 = deg(95.0);
const SPRINT_KICK_LAG: f32 = 0.35;
/// The body leans into a sprint ...
const SPRINT_LEAN: f32 = deg(16.0);
/// ... and the gun is carried low across the chest: the gun arm hangs this
/// far forward of vertical (in the world, whatever the lean) and turns in,
/// the support arm reaches across to the fore-end, and the gun itself turns
/// its muzzle across the body to the left, down, and cants over. The pair
/// bounce with the stride.
const SPRINT_GUN_RAISE: f32 = deg(50.0);
const SPRINT_GUN_TURN: f32 = deg(40.0);
const SPRINT_SUPPORT_RAISE: f32 = deg(66.0);
const SPRINT_SUPPORT_TURN: f32 = deg(46.0);
const SPRINT_CARRY_YAW: f32 = deg(42.0);
const SPRINT_CARRY_PITCH: f32 = deg(-24.0);
const SPRINT_CARRY_ROLL: f32 = deg(-28.0);
const SPRINT_BOUNCE: f32 = deg(5.0);

/// A slide (`AnimState::slide`): sat back on the left hip, the right leg
/// out in front and nearly straight, the left folded under and turned out,
/// the back leaned well back and the free left hand trailing by the floor
/// (hanging a touch behind the shoulder, out to the side). The gun arm
/// keeps aiming.
const SLIDE_LEAN: f32 = deg(30.0);
const SLIDE_LEAD_THIGH: f32 = deg(76.0);
const SLIDE_LEAD_KNEE: f32 = deg(8.0);
const SLIDE_TUCK_THIGH: f32 = deg(62.0);
const SLIDE_TUCK_KNEE: f32 = deg(128.0);
const SLIDE_TUCK_OUT: f32 = deg(38.0);
const SLIDE_TUCK_SPLAY: f32 = deg(10.0);
const SLIDE_HAND: f32 = deg(-14.0);
const SLIDE_HAND_OUT: f32 = deg(24.0);

/// Crouch and prone targets are taken from the gameplay stances, which are
/// in metres for a `PLAYER_HEIGHT` player; a rig of another height scales
/// them the same way the model itself is scaled.
fn stance_height(stance_metres: f32, height: f32) -> f32 {
    stance_metres / PLAYER_HEIGHT * height
}

/// A character split into parts, normalised so it stands on y = 0, is centred
/// on x/z, is exactly `height` tall and faces -Z (the convention everything
/// in this game uses). Each part carries the joint it rotates about.
pub struct HumanoidRig {
    /// Indexed by `Part as usize`. Each leg is cut at the knee: its thigh's
    /// vertices come first, then its shin's.
    pub parts: [Model; PART_COUNT],
    /// Hip for legs, shoulder for arms, neck for head, waist for torso.
    pub joints: [Vec3; PART_COUNT],
    pub height: f32,
    /// Right-hand grip point with the arm hanging at rest.
    grip: Vec3,
    /// The two halves of each leg (left, right), drawn with their own
    /// transforms, and the knee each shin hinges about: the front of the
    /// cut, so the kneecap stays closed and the fold is inside the leg.
    thighs: [Model; 2],
    shins: [Model; 2],
    knees: [Vec3; 2],
    /// Back of the heels: the pivot the body topples over when it dies.
    heel: Vec3,
    /// Every distinct vertex position of each rigid piece (the six parts,
    /// thighs standing in for the legs, then the two shins), for finding the
    /// lowest point of a pose.
    points: [Vec<Vec3>; PART_COUNT + 2],
    /// Centre of the head's bounds at rest.
    head_centre: Vec3,
    /// Solved once at build time against the stance hitboxes: how deep the
    /// crouch goes (scales the `CROUCH_*` angles), how far a prone body
    /// props its chest up, and how far it slides along its length so that it
    /// lies centred over where the player is.
    crouch_depth: f32,
    prone_raise: f32,
    prone_shift: f32,
    /// How far a sliding body moves forward along its facing so its head
    /// (leaned back) is over the crouch head hitbox a slide keeps.
    slide_shift: f32,
}

/// Everything that drives a pose. Plain data so the client can fill it from
/// the network.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimState {
    /// Radians, advances with distance travelled.
    pub walk_phase: f32,
    /// 0 = standing still, 1 = full run speed (blends walk in/out).
    pub speed: f32,
    /// Radians, + looks up; the arms and head follow it.
    pub aim_pitch: f32,
    /// 0..1, spikes to 1 on a shot and decays.
    pub recoil: f32,
    /// 0 = alive, 1 = fully fallen.
    pub death: f32,
    /// Seconds, for idle breathing.
    pub time: f32,
    /// 0..1 blends toward the crouched and the prone pose (eased by the
    /// client, so a stance change is a movement, not a snap). Never both
    /// above zero for long: one fades out as the other fades in.
    pub crouch: f32,
    pub prone: f32,
    /// Feet above the floor mid-jump; the whole body is raised by this and
    /// the legs tuck while it is above zero.
    pub lift: f32,
    /// 0..1 blend toward aiming down the sights: the gun comes up to the
    /// eye, the head tilts to it.
    pub aim: f32,
    /// 0..1 blend toward sprinting: a longer, faster stride, the body
    /// leaning in, the gun held low across the chest.
    pub sprint: f32,
    /// 0..1 blend toward a slide: sat back low, the leading leg out in
    /// front, the other folded under, one hand down.
    pub slide: f32,
    /// Melee strike progress: 1 as the strike starts, falling to 0 over
    /// `game::mount::MELEE_TIME` (a butt-stroke with the gun).
    pub melee: f32,
}

/// A solved pose: one transform per part (the thigh's, for a leg), one per
/// shin, and the rotation the hand frame applies after the gun arm's, which
/// undoes everything in the arm but the aim itself.
struct Solved {
    parts: [Mat4; PART_COUNT],
    shins: [Mat4; 2],
    hand: Mat4,
}

/// The joint angles of a pose, before they become matrices.
struct Angles {
    /// Whole-body pitch of the stance (prone lies it down) and how far it
    /// slides along its own length, and the topple of a death.
    lie: f32,
    shift: f32,
    fall: f32,
    /// Back bend at the waist, + leans back.
    torso: f32,
    breath: f32,
    /// Per leg (left, right): thigh swing forward, knee fold, splay out to
    /// the side (+ towards +X), and turn out about the vertical (+ turns
    /// the knee of a raised thigh towards -X).
    thigh: [f32; 2],
    knee: [f32; 2],
    splay: [f32; 2],
    turn_out: [f32; 2],
    gun_raise: f32,
    support_raise: f32,
    /// Support arm turn-in about the torso's up axis (standing) and about
    /// its forward axis (prone, where the arm lies along the up axis).
    turn_in: f32,
    turn_in_prone: f32,
    /// The gun arm's turn-in the same two ways: aiming down the sights.
    gun_turn: f32,
    gun_turn_prone: f32,
    /// Shoulders shoved back by recoil, in the torso's frame, and the
    /// crawling reach of the gun arm (the support arm does the opposite).
    shove: Vec3,
    reach: f32,
    head: f32,
    /// The head's lean onto the stock, about its own facing.
    head_tilt: f32,
    undo: f32,
    /// The gun's own turn in the hand, after the aim: yaw (+ swings the
    /// muzzle to the left), pitch (+ up) and roll, for the sprint carry.
    carry: Vec3,
}

impl HumanoidRig {
    /// Build from `obj::load_groups` output. Err if any of the six parts is
    /// missing. `faces_plus_z` says the source model faces +Z (Kenney's do);
    /// it is turned half a turn about Y so the rig faces -Z.
    pub fn from_groups(
        groups: Vec<obj::Group>,
        height: f32,
        faces_plus_z: bool,
    ) -> Result<HumanoidRig, String> {
        let mut found: [Option<obj::Group>; PART_COUNT] = Default::default();
        for group in groups {
            if let Some(part) = Part::ALL
                .iter()
                .find(|part| part.group_name() == group.name)
            {
                found[*part as usize] = Some(group);
            }
        }
        let missing: Vec<&str> = Part::ALL
            .iter()
            .filter(|part| found[**part as usize].is_none())
            .map(|part| part.group_name())
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "character model is missing the group(s): {}",
                missing.join(", ")
            ));
        }
        let groups = found.map(|group| group.expect("checked above"));

        // Overall bounds, raw. The whole figure takes one scale and one
        // offset, or the parts would come apart at the joints.
        let (min, max) = groups.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(min, max), group| (min.min(group.min), max.max(group.max)),
        );
        let size = max - min;
        let scale = if size.y > f32::EPSILON {
            height / size.y
        } else {
            1.0
        };
        let origin = vec3((min.x + max.x) * 0.5, min.y, (min.z + max.z) * 0.5);
        // A half turn about Y is a sign flip on x and z: it maps boxes to
        // boxes, so bounds can be moved by their corners.
        let turn = if faces_plus_z {
            vec3(-1.0, 1.0, -1.0)
        } else {
            Vec3::ONE
        };
        let place = |p: Vec3| (p - origin) * scale * turn;
        let bounds = groups.each_ref().map(|group| {
            let (a, b) = (place(group.min), place(group.max));
            (a.min(b), a.max(b))
        });

        let joint = |part: Part| {
            let (lo, hi) = bounds[part as usize];
            let centre = (lo + hi) * 0.5;
            match part {
                // Hips and shoulders hang their limb from the top.
                Part::LegLeft | Part::LegRight | Part::ArmLeft | Part::ArmRight => {
                    vec3(centre.x, hi.y, centre.z)
                }
                // Head and torso pivot where they sit on what is below.
                Part::Torso | Part::Head => vec3(centre.x, lo.y, centre.z),
            }
        };
        let joints = Part::ALL.map(joint);

        let mut parts = groups.map(|group| {
            let mut model = group.model;
            for vertex in &mut model.vertices {
                vertex.position = place(vertex.position);
                // Uniform scale and a rotation: normals only rotate.
                vertex.normal = (vertex.normal.truncate() * turn).extend(vertex.normal.w);
            }
            model
        });

        // Cut each leg at the knee. The leg part keeps both halves, thigh
        // first, so it still draws and measures as the whole leg.
        let legs = [Part::LegLeft, Part::LegRight];
        let knees = legs.map(|leg| {
            let (lo, hi) = bounds[leg as usize];
            let hip = joints[leg as usize];
            vec3(hip.x, hip.y - (hip.y - lo.y) * KNEE_AT, lo.z.min(hi.z))
        });
        let halves = legs.map(|leg| {
            let model = &parts[leg as usize];
            let knee_y = knees[leg.leg().expect("a leg")].y;
            (clip(model, knee_y, true), clip(model, knee_y, false))
        });
        let [(thigh_left, shin_left), (thigh_right, shin_right)] = halves;
        parts[Part::LegLeft as usize] = joined(&thigh_left, &shin_left);
        parts[Part::LegRight as usize] = joined(&thigh_right, &shin_right);
        let thighs = [thigh_left, thigh_right];
        let shins = [shin_left, shin_right];

        let points = std::array::from_fn(|piece| match piece {
            0 | 1 => unique_points(&thighs[piece]),
            p if p < PART_COUNT => unique_points(&parts[p]),
            p => unique_points(&shins[p - PART_COUNT]),
        });

        let (arm_lo, arm_hi) = bounds[Part::ArmRight as usize];
        let shoulder = joints[Part::ArmRight as usize];
        let grip = vec3(
            shoulder.x,
            arm_lo.y + (arm_hi.y - arm_lo.y) * GRIP,
            shoulder.z,
        );
        let heel_z = bounds[Part::LegLeft as usize]
            .1
            .z
            .max(bounds[Part::LegRight as usize].1.z);
        let (head_lo, head_hi) = bounds[Part::Head as usize];

        let mut rig = HumanoidRig {
            parts,
            joints,
            height,
            grip,
            thighs,
            shins,
            knees,
            heel: vec3(0.0, 0.0, heel_z),
            points,
            head_centre: (head_lo + head_hi) * 0.5,
            crouch_depth: 1.0,
            prone_raise: 0.0,
            prone_shift: 0.0,
            slide_shift: 0.0,
        };
        rig.fit_stances();
        Ok(rig)
    }

    /// Fit the crouch and prone poses to their hitboxes: the stances say
    /// where the head centre is, and each pose has one free parameter that
    /// moves the head monotonically, so a bisection finds it.
    fn fit_stances(&mut self) {
        let crouched = AnimState {
            crouch: 1.0,
            ..AnimState::default()
        };
        let prone = AnimState {
            prone: 1.0,
            ..AnimState::default()
        };
        let target = stance_height(Stance::Crouch.head_center(), self.height);
        // Deeper is lower.
        self.crouch_depth = bisect(0.0, 1.5, |depth| {
            self.crouch_depth = depth;
            self.head_centre(&crouched).y > target
        });
        let target = stance_height(Stance::Prone.head_center(), self.height);
        // More raise is higher.
        self.prone_raise = bisect(deg(-10.0), deg(40.0), |raise| {
            self.prone_raise = raise;
            self.head_centre(&prone).y < target
        });
        // Centre the lying body (arms aside: they reach past the head) over
        // the spot the player stands on, which is where the hitbox is.
        let solved = self.solve(&prone);
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for piece in [0, 1, Part::Torso as usize, Part::Head as usize, 6, 7] {
            let pose = self.piece_pose(&solved, piece);
            for p in &self.points[piece] {
                let z = pose.transform_point3(*p).z;
                lo = lo.min(z);
                hi = hi.max(z);
            }
        }
        if lo.is_finite() {
            self.prone_shift = -(lo + hi) * 0.5;
        }
        // A slide is in the crouch stance, and has its hitbox: lean back
        // as it may, its head goes where the crouched head would be.
        let sliding = AnimState {
            crouch: 1.0,
            slide: 1.0,
            ..AnimState::default()
        };
        let want = -stance_height(Stance::Crouch.head_forward(), self.height);
        self.slide_shift = want - self.head_centre(&sliding).z;
    }

    /// Where the centre of the head is in this pose.
    fn head_centre(&self, state: &AnimState) -> Vec3 {
        self.solve(state).parts[Part::Head as usize].transform_point3(self.head_centre)
    }

    /// Local transform of each part for this state (joint-relative rotations,
    /// in model space). A leg's transform is its thigh's; below the knee the
    /// shin also folds by the knee angle, which only `append_posed` applies.
    pub fn pose(&self, state: &AnimState) -> [Mat4; PART_COUNT] {
        self.solve(state).parts
    }

    /// Stamp the posed character into `mesh` under `world` (position + yaw),
    /// tinted. Called every frame per opponent, so it allocates nothing: the
    /// pose is a few matrices on the stack and each part appends in place.
    pub fn append_posed(&self, mesh: &mut Mesh, world: Mat4, state: &AnimState, tint: Color) {
        let solved = self.solve(state);
        for (part, (model, pose)) in Part::ALL.iter().zip(self.parts.iter().zip(solved.parts)) {
            match part.leg() {
                // Same vertices in the same order as the joined leg part.
                Some(leg) => {
                    self.thighs[leg].append_to(mesh, world * pose, tint);
                    self.shins[leg].append_to(mesh, world * solved.shins[leg], tint);
                }
                None => model.append_to(mesh, world * pose, tint),
            }
        }
    }

    /// Where a held weapon attaches in model space for this pose: a transform
    /// whose -Z points along the aim and whose origin sits in the right hand.
    pub fn right_hand(&self, state: &AnimState) -> Mat4 {
        let solved = self.solve(state);
        // At rest the grip frame's -Z runs (nearly) down the hanging arm,
        // tipped by exactly the fixed part of the raise, so once the arm is
        // raised the gun follows only the aim and the recoil kick, not the
        // relaxed 85° (nor the crouch lean, the prone lie, or the turn in
        // and extra raise of aiming down the sights).
        solved.parts[Part::ArmRight as usize] * Mat4::from_translation(self.grip) * solved.hand
    }

    /// The transform of one rigid piece of a solved pose (see `points`).
    fn piece_pose(&self, solved: &Solved, piece: usize) -> Mat4 {
        if piece < PART_COUNT {
            solved.parts[piece]
        } else {
            solved.shins[piece - PART_COUNT]
        }
    }

    /// The pose, grounded, plus the gun arm's fixed raise the hand frame has
    /// to undo.
    fn solve(&self, state: &AnimState) -> Solved {
        let death = state.death.clamp(0.0, 1.0);
        let lift = state.lift.max(0.0);
        let tuck = smoothstep((lift / (TUCK_AT * self.height)).min(1.0));
        let angles = self.angles(state);
        // Feet on the floor: the lowest point of the pose goes to y = 0. The
        // tuck is left out of that, or tucking the feet up would drop the
        // body to meet the floor instead of lifting the feet off it.
        let mut solved = self.articulate(&angles, 0.0);
        let lowest = self.lowest(&solved);
        if tuck > 0.0 {
            solved = self.articulate(&angles, tuck);
        }
        // Standing, a stride's swung sole rolls *down* a centimetre or so
        // early in the swing, which is not worth lifting the whole body for.
        // Every other pose (and a dying one) rests on whatever touches: a
        // sprint's folded legs and a slide's too.
        let crouch = state.crouch.clamp(0.0, 1.0);
        let prone = state.prone.clamp(0.0, 1.0);
        let gait = state.sprint.clamp(0.0, 1.0).max(state.slide.clamp(0.0, 1.0));
        let allowance = self.height * crouch.max(prone).max(death).max(gait);
        let ground = (-lowest).min(allowance) + lift;
        let up = Mat4::from_translation(vec3(0.0, ground, 0.0));
        for pose in solved.parts.iter_mut().chain(solved.shins.iter_mut()) {
            *pose = up * *pose;
        }
        solved
    }

    /// Lowest y of every vertex of a pose.
    fn lowest(&self, solved: &Solved) -> f32 {
        let mut lowest = f32::INFINITY;
        for (piece, points) in self.points.iter().enumerate() {
            let pose = self.piece_pose(solved, piece);
            for p in points {
                lowest = lowest.min(pose.transform_point3(*p).y);
            }
        }
        if lowest.is_finite() {
            lowest
        } else {
            0.0
        }
    }

    /// The joint angles for a state: each stance is a set of angles, and the
    /// blends between them are blends of angles, so easing `crouch` or
    /// `prone` in moves the body continuously.
    fn angles(&self, state: &AnimState) -> Angles {
        let death = state.death.clamp(0.0, 1.0);
        let alive = 1.0 - death;
        // Ease-out: the fall starts fast and settles, which reads as a
        // collapse rather than a slow tree-fall.
        let fall = 1.0 - (1.0 - death) * (1.0 - death);
        // A crouched body straightens out as it topples; a prone one stays
        // down and goes limp where it lies.
        let crouch = state.crouch.clamp(0.0, 1.0) * (1.0 - fall);
        let prone = state.prone.clamp(0.0, 1.0);
        let stand = 1.0 - prone;
        let speed = state.speed.clamp(0.0, 1.0) * alive;
        let recoil = state.recoil.clamp(0.0, 1.0) * alive;
        let pitch = state.aim_pitch * alive;
        let phase = state.walk_phase.sin();
        let swing = phase * speed;
        let crawl = speed * prone;
        let depth = self.crouch_depth * crouch;
        // Sprinting and sliding are on the feet only, and like a crouch they
        // straighten out as the body topples.
        let sprint = state.sprint.clamp(0.0, 1.0) * (1.0 - fall) * stand;
        let slide = smoothstep(state.slide.clamp(0.0, 1.0)) * (1.0 - fall) * stand;
        // Sights up wins over the sprint carry and the slide's trailing hand.
        let ads = smoothstep(state.aim.clamp(0.0, 1.0)) * alive;
        let carry = smoothstep(sprint) * (1.0 - ads);
        let trail = slide * (1.0 - ads);

        // Legs: opposite phase. Walking the legs stay straight and the
        // grounding drops the hips by whatever keeps the swung sole on the
        // floor; that drop is the bob, and it comes round twice a stride by
        // itself. Crouched the stride shortens and the back leg sinks into
        // its knee, which is the waddle. A slide stops the stride.
        let striding = 1.0 - slide;
        let leg = lerp(LEG_SWING, CROUCH_SWING, crouch) * swing * stand * (1.0 - sprint) * striding;
        let thigh = lerp(CROUCH_THIGH * depth, PRONE_LEG, prone);
        let knee = (CROUCH_THIGH + CROUCH_SHIN) * depth * stand;
        let sink = CROUCH_SINK * crouch * stand * speed * striding;
        // Sprinting, the thighs swing further about a forward-driven middle
        // and the leg coming through kicks its heel up behind. The leg on
        // the floor stays straight: a blocky leg folds about the front of
        // its knee, so a bent one would only drop the body further.
        let run = sprint * speed * striding;
        let drive = [SPRINT_DRIVE + SPRINT_SWING * phase, SPRINT_DRIVE - SPRINT_SWING * phase];
        let recover = (state.walk_phase + SPRINT_KICK_LAG).cos();
        let kick = [recover.max(0.0).powi(2), (-recover).max(0.0).powi(2)];
        let fold = kick.map(|k| run * SPRINT_KICK * k);
        // Crawling, each knee in turn draws up and out.
        let draw = [phase.max(0.0), (-phase).max(0.0)].map(|d| d * crawl);
        let thigh = [thigh + leg + run * drive[0], thigh - leg + run * drive[1]];
        // The left leg swings back while the phase is negative.
        let knee = [
            knee + sink * (-phase).max(0.0) + CRAWL_KNEE * draw[0] + fold[0],
            knee + sink * phase.max(0.0) + CRAWL_KNEE * draw[1] + fold[1],
        ];
        // The left leg is at -X, so out is -X for it.
        let splay = [-CRAWL_SPLAY * draw[0], CRAWL_SPLAY * draw[1]];
        let turn_out = [CROUCH_KNEES_OUT * depth, -CROUCH_KNEES_OUT * depth];
        // Sliding: the left leg tucked under and turned out, the right out
        // in front.
        let thigh = [
            lerp(thigh[0], SLIDE_TUCK_THIGH, slide),
            lerp(thigh[1], SLIDE_LEAD_THIGH, slide),
        ];
        let knee = [
            lerp(knee[0], SLIDE_TUCK_KNEE, slide),
            lerp(knee[1], SLIDE_LEAD_KNEE, slide),
        ];
        let splay = [lerp(splay[0], -SLIDE_TUCK_SPLAY, slide), splay[1] * striding];
        let turn_out = [lerp(turn_out[0], SLIDE_TUCK_OUT, slide), turn_out[1] * striding];

        // The body: lie down (prone), lean in (crouch, sprint) or back
        // (slide). `bend` is the sum of the stance's rotations above the
        // arms and head, which they turn back out so the face and the gun
        // stay level whatever the stance.
        // A melee strike: out fast, back slower, gone with life.
        let strike = strike_arc(state.melee) * alive;
        let lie = -FRAC_PI_2 * prone;
        let torso = lerp(-CROUCH_LEAN * depth, self.prone_raise * (1.0 - fall), prone)
            - SPRINT_LEAN * sprint
            - MELEE_LEAN * strike * (1.0 - prone);
        let torso = lerp(torso, SLIDE_LEAN, slide);
        let bend = lie + torso;
        let breath = BREATH * self.height * (state.time * BREATH_RATE).sin() * alive;

        // Arms flail on the way down and are still once it lands. Prone,
        // the aim only nods.
        let flail = FLAIL * (death * PI * 3.0).sin() * (1.0 - death) * stand;
        let share = lerp(1.0, PRONE_PITCH_SHARE, prone);
        let arm_limit = lerp(ARM_PITCH_LIMIT, PRONE_PITCH_LIMIT, prone);
        let head_limit = lerp(HEAD_PITCH_LIMIT, PRONE_PITCH_LIMIT, prone);
        let arm_pitch = (pitch * share).clamp(-arm_limit, arm_limit);
        let head = (pitch * share).clamp(-head_limit, head_limit);
        let kick = RECOIL_KICK * recoil;
        let death_arm = lerp(DEATH_ARM, PRONE_DEATH_ARM, prone);
        let crawl_arm = CRAWL_ARM * crawl * phase;
        let gun_rest = lerp(AIM_RAISE, PRONE_AIM_RAISE, prone) + crawl_arm;
        // Aiming, the support arm holds the gun up instead of swinging.
        let steady = 1.0 - smoothstep(state.aim.clamp(0.0, 1.0));
        let support_rest = lerp(SUPPORT_RAISE, PRONE_SUPPORT_RAISE, prone)
            - crawl_arm
            - ARM_SWING * SUPPORT_SWING_SHARE * swing * stand * steady;
        // Sights up: the arms come higher and in, eased, and gone with life.
        // Aiming high already has the arm up; the extra raise gives way so
        // the hand does not climb over the head.
        let high = (arm_pitch / arm_limit).max(0.0);
        let ads_raise = lerp(ADS_RAISE, PRONE_ADS_RAISE, prone) * ads * (1.0 - 0.6 * high);
        // The sprint carry ignores the aim: the arms hang to fixed angles in
        // the world, bouncing twice a stride.
        let bounce = SPRINT_BOUNCE * (state.walk_phase * 2.0).cos() * speed;
        let gun_raise = lerp(
            lerp(
                gun_rest + arm_pitch + kick - bend + ads_raise,
                SPRINT_GUN_RAISE + bounce - bend,
                carry,
            ),
            death_arm,
            fall,
        ) + flail
            + MELEE_RAISE * strike;
        let support_raise = lerp(
            lerp(
                lerp(
                    support_rest + arm_pitch - bend + ADS_SUPPORT_RAISE * ads * stand,
                    SPRINT_SUPPORT_RAISE + bounce - bend,
                    carry,
                ),
                SLIDE_HAND - bend,
                trail,
            ),
            death_arm,
            fall,
        ) - flail;
        // Turn in: the left arm sits at -X, so its hand must move towards +X.
        // A negative turn about Y does that to an arm pointing along -Z, and
        // a negative turn about Z to one lying along +Y (or out to -X, for
        // one hanging down, which is how the slide's hand trails wide). The
        // gun arm, at +X, turns the other way.
        let turn_in = lerp(
            -(SUPPORT_TURN_IN + ADS_SUPPORT_TURN_IN * ads) * alive * stand,
            -SPRINT_SUPPORT_TURN * alive * stand,
            carry,
        ) * (1.0 - trail);
        let turn_in_prone = lerp(
            -(PRONE_TURN_IN + PRONE_ADS_SUPPORT_TURN_IN * ads) * alive * prone,
            -SLIDE_HAND_OUT,
            trail,
        );
        let gun_turn = lerp(ADS_TURN_IN * ads, SPRINT_GUN_TURN, carry) * stand;
        let gun_turn_prone = PRONE_ADS_TURN_IN * ads * prone;
        // What of the aim and the kick the gun shows: all of it, but none
        // of it in the sprint carry.
        let gun_pitch = (arm_pitch + kick) * (1.0 - carry);
        // Recoil shoves the shoulders back along the aim, which for a lying
        // torso is along its own up axis.
        // A strike drives them forward (the body faces -Z).
        let shove = Mat4::from_rotation_x(-bend).transform_vector3(vec3(
            0.0,
            0.0,
            (RECOIL_SHOVE * recoil - MELEE_THRUST * strike) * self.height,
        ));

        Angles {
            lie,
            shift: self.prone_shift * prone + self.slide_shift * slide,
            fall: FALL * fall * stand,
            torso,
            breath,
            thigh,
            knee,
            splay,
            // The left leg is at -X, so its knee turns out towards -X.
            turn_out,
            gun_raise,
            support_raise,
            turn_in,
            turn_in_prone,
            gun_turn,
            gun_turn_prone,
            shove,
            reach: CRAWL_REACH * self.height * crawl * phase,
            head: head - bend * (1.0 - fall) - ADS_HEAD_NOD * ads * stand,
            // Toward the gun, at +X: a negative turn about the facing. Lying
            // down the head only just leans: it is already on the stock.
            head_tilt: -ADS_HEAD_TILT * ads * (1.0 - 0.75 * prone),
            // What the hand frame must undo is everything in the arm's chain
            // but the aim itself: the relaxed 85° while alive, blending into
            // the death pose so the gun goes limp with the arm. The carry
            // then turns the gun across the body.
            undo: gun_raise + bend - gun_pitch,
            // The butt-stroke turns the gun in the hand: the stock swings
            // round to lead, canted over.
            carry: vec3(SPRINT_CARRY_YAW, SPRINT_CARRY_PITCH, SPRINT_CARRY_ROLL) * carry
                + vec3(MELEE_GUN_YAW, MELEE_GUN_PITCH, MELEE_GUN_ROLL) * strike,
        }
    }

    /// Turn joint angles into part transforms, ungrounded. `tuck` folds the
    /// legs up and lifts the arms for a jump.
    fn articulate(&self, a: &Angles, tuck: f32) -> Solved {
        let j = |part: Part| self.joints[part as usize];
        let waist = j(Part::Torso);
        // Lie down about the waist and slide along the body, then topple
        // over the heels if dying.
        let body = about(self.heel, Mat4::from_rotation_x(a.fall))
            * Mat4::from_translation(vec3(0.0, 0.0, a.shift))
            * about(waist, Mat4::from_rotation_x(a.lie));
        let upper = body
            * about(waist, Mat4::from_rotation_x(a.torso))
            * Mat4::from_translation(vec3(0.0, a.breath, 0.0));

        let mut parts = [Mat4::IDENTITY; PART_COUNT];
        let mut shins = [Mat4::IDENTITY; 2];
        for (leg, part) in [Part::LegLeft, Part::LegRight].into_iter().enumerate() {
            let thigh = body
                * about(
                    j(part),
                    Mat4::from_rotation_z(a.splay[leg])
                        * Mat4::from_rotation_y(a.turn_out[leg])
                        * Mat4::from_rotation_x(a.thigh[leg] + TUCK_THIGH * tuck),
                );
            parts[part as usize] = thigh;
            shins[leg] = thigh
                * about(
                    self.knees[leg],
                    Mat4::from_rotation_x(-(a.knee[leg] + TUCK_KNEE * tuck)),
                );
        }
        parts[Part::Torso as usize] = upper;
        let arms = TUCK_ARMS * tuck;
        let reach = |r: f32| Mat4::from_translation(vec3(0.0, r, 0.0));
        let raise = a.gun_raise + arms;
        parts[Part::ArmRight as usize] = upper
            * Mat4::from_translation(a.shove)
            * reach(a.reach)
            * about(
                j(Part::ArmRight),
                Mat4::from_rotation_y(a.gun_turn)
                    * Mat4::from_rotation_z(a.gun_turn_prone)
                    * Mat4::from_rotation_x(raise),
            );
        parts[Part::ArmLeft as usize] = upper
            * reach(-a.reach)
            * about(
                j(Part::ArmLeft),
                Mat4::from_rotation_y(a.turn_in)
                    * Mat4::from_rotation_z(a.turn_in_prone)
                    * Mat4::from_rotation_x(a.support_raise + arms),
            );
        parts[Part::Head as usize] = upper
            * about(
                j(Part::Head),
                Mat4::from_rotation_x(a.head) * Mat4::from_rotation_z(a.head_tilt),
            );
        // The hand frame takes back the arm's raise and turns, then puts
        // back only what the gun should show: the aim and the kick (and the
        // death pose, as the arm goes limp).
        let undo = a.undo + arms;
        let hand = Mat4::from_rotation_x(-raise)
            * Mat4::from_rotation_z(-a.gun_turn_prone)
            * Mat4::from_rotation_y(-a.gun_turn)
            * Mat4::from_rotation_x(raise - undo)
            * Mat4::from_rotation_y(a.carry.x)
            * Mat4::from_rotation_x(a.carry.y)
            * Mat4::from_rotation_z(a.carry.z);
        Solved { parts, shins, hand }
    }
}

/// `rotation` applied about `pivot` instead of the origin.
fn about(pivot: Vec3, rotation: Mat4) -> Mat4 {
    Mat4::from_translation(pivot) * rotation * Mat4::from_translation(-pivot)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The boundary between where `below` holds and where it does not, on
/// `lo..hi`, assuming it holds at one end and not the other.
fn bisect(mut lo: f32, mut hi: f32, mut below: impl FnMut(f32) -> bool) -> f32 {
    for _ in 0..40 {
        let mid = (lo + hi) * 0.5;
        if below(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) * 0.5
}

/// Each distinct vertex position of a model.
fn unique_points(model: &Model) -> Vec<Vec3> {
    let mut points: Vec<Vec3> = Vec::new();
    for vertex in &model.vertices {
        if !points.contains(&vertex.position) {
            points.push(vertex.position);
        }
    }
    points
}

/// The part of `model` above (`keep_above`) or below the plane y = `cut`,
/// with the triangles that cross it cut along it. Winding is kept.
fn clip(model: &Model, cut: f32, keep_above: bool) -> Model {
    let inside = |v: &Vertex| {
        if keep_above {
            v.position.y >= cut
        } else {
            v.position.y <= cut
        }
    };
    let mut out = Model::new();
    // Uncut vertices are shared as in the source; cut ones are new.
    let mut kept: Vec<Option<u16>> = vec![None; model.vertices.len()];
    let mut keep = |out: &mut Model, index: usize| -> u16 {
        *kept[index].get_or_insert_with(|| {
            out.vertices.push(model.vertices[index]);
            (out.vertices.len() - 1) as u16
        })
    };
    for triangle in model.indices.chunks_exact(3) {
        let corners = [0, 1, 2].map(|k| triangle[k] as usize);
        let inside_at = corners.map(|i| inside(&model.vertices[i]));
        if !inside_at.contains(&true) {
            continue;
        }
        // Sutherland-Hodgman against one plane: at most a quad comes out.
        let mut polygon = [0u16; 4];
        let mut count = 0;
        for k in 0..3 {
            let (a, b) = (corners[k], corners[(k + 1) % 3]);
            if inside_at[k] {
                polygon[count] = keep(&mut out, a);
                count += 1;
            }
            if inside_at[k] != inside_at[(k + 1) % 3] {
                let (va, vb) = (&model.vertices[a], &model.vertices[b]);
                let t = (cut - va.position.y) / (vb.position.y - va.position.y);
                out.vertices.push(mix(va, vb, t));
                polygon[count] = (out.vertices.len() - 1) as u16;
                count += 1;
            }
        }
        for k in 1..count.saturating_sub(1) {
            out.indices.extend([polygon[0], polygon[k], polygon[k + 1]]);
        }
    }
    out
}

/// A vertex `t` of the way from `a` to `b`.
fn mix(a: &Vertex, b: &Vertex, t: f32) -> Vertex {
    let channel = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Vertex {
        position: a.position.lerp(b.position, t),
        uv: a.uv.lerp(b.uv, t),
        color: [0, 1, 2, 3].map(|k| channel(a.color[k], b.color[k])),
        normal: a.normal.lerp(b.normal, t),
    }
}

/// Two models as one, `first`'s vertices first.
fn joined(first: &Model, second: &Model) -> Model {
    let mut model = Model::new();
    model.vertices.extend_from_slice(&first.vertices);
    model.vertices.extend_from_slice(&second.vertices);
    model.indices.extend_from_slice(&first.indices);
    let base = first.vertices.len() as u16;
    model
        .indices
        .extend(second.indices.iter().map(|i| i + base));
    model
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box figure laid out like Kenney's: faces +Z, 2.7 tall, left limbs at
    /// +X, arms hanging slightly behind the torso centre.
    fn box_obj() -> String {
        use std::fmt::Write;
        let boxes: [(&str, [f32; 3], [f32; 3]); PART_COUNT] = [
            ("leg-left", [0.0, 0.0, -0.2], [0.4, 1.0, 0.2]),
            ("leg-right", [-0.4, 0.0, -0.2], [0.0, 1.0, 0.2]),
            ("torso", [-0.4, 1.0, -0.3], [0.4, 1.9, 0.3]),
            ("arm-left", [0.4, 0.8, -0.3], [0.8, 1.9, 0.1]),
            ("arm-right", [-0.8, 0.8, -0.3], [-0.4, 1.9, 0.1]),
            ("head", [-0.4, 1.9, -0.4], [0.4, 2.7, 0.4]),
        ];
        let mut obj = String::from("# box figure\n");
        for (index, (name, lo, hi)) in boxes.iter().enumerate() {
            writeln!(obj, "g {name}").unwrap();
            for corner in 0..8 {
                let x = if corner & 1 == 0 { lo[0] } else { hi[0] };
                let y = if corner & 2 == 0 { lo[1] } else { hi[1] };
                let z = if corner & 4 == 0 { lo[2] } else { hi[2] };
                writeln!(obj, "v {x} {y} {z}").unwrap();
            }
            let b = index * 8 + 1;
            // Six quads; winding does not matter to these tests.
            for [p, q, r, s] in [
                [0, 1, 3, 2],
                [4, 6, 7, 5],
                [0, 4, 5, 1],
                [2, 3, 7, 6],
                [0, 2, 6, 4],
                [1, 5, 7, 3],
            ] {
                writeln!(obj, "f {} {} {} {}", b + p, b + q, b + r, b + s).unwrap();
            }
        }
        obj
    }

    fn rig() -> HumanoidRig {
        let groups = obj::load_groups(&box_obj(), None).expect("fixture parses");
        HumanoidRig::from_groups(groups, 2.7, true).expect("fixture rigs")
    }

    /// The game's own character, at the game's height.
    fn real_rig() -> HumanoidRig {
        let groups = obj::load_groups(include_str!("../assets/models/character.obj"), None)
            .expect("character.obj parses");
        HumanoidRig::from_groups(groups, PLAYER_HEIGHT, true).expect("character rigs")
    }

    /// Every vertex of the posed character, as `append_posed` draws it
    /// (shins and all), tagged with its part.
    fn posed(rig: &HumanoidRig, state: &AnimState) -> Vec<(Part, Vec3)> {
        let mut mesh = Mesh {
            vertices: Vec::new(),
            indices: Vec::new(),
            texture: None,
        };
        rig.append_posed(&mut mesh, Mat4::IDENTITY, state, WHITE);
        let mut out = Vec::with_capacity(mesh.vertices.len());
        let mut at = 0;
        for part in Part::ALL {
            let count = rig.parts[part as usize].vertices.len();
            out.extend(
                mesh.vertices[at..at + count]
                    .iter()
                    .map(|v| (part, v.position)),
            );
            at += count;
        }
        out
    }

    fn bounds_of(points: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
        points.fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(p), hi.max(p)),
        )
    }

    /// Bounds of one posed part.
    fn posed_bounds(rig: &HumanoidRig, part: Part, state: &AnimState) -> (Vec3, Vec3) {
        bounds_of(
            posed(rig, state)
                .into_iter()
                .filter(|(p, _)| *p == part)
                .map(|(_, v)| v),
        )
    }

    fn whole_bounds(rig: &HumanoidRig, state: &AnimState) -> (Vec3, Vec3) {
        bounds_of(posed(rig, state).into_iter().map(|(_, v)| v))
    }

    /// A stance height in metres, in the fixture's (or any rig's) units.
    fn metres(rig: &HumanoidRig, metres: f32) -> f32 {
        stance_height(metres, rig.height)
    }

    /// The largest distance any vertex moves between two states.
    fn largest_move(rig: &HumanoidRig, a: &AnimState, b: &AnimState) -> f32 {
        posed(rig, a)
            .into_iter()
            .zip(posed(rig, b))
            .map(|((_, p), (_, q))| (p - q).length())
            .fold(0.0, f32::max)
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn joints_come_from_the_bounds_after_the_turn() {
        let rig = rig();
        let j = |part: Part| rig.joints[part as usize];
        // Turned to face -Z, the character's own right is +X, and the
        // arms that hung behind (-Z) now hang behind at +Z.
        assert!(
            close(j(Part::LegRight), vec3(0.2, 1.0, 0.0)),
            "{}",
            j(Part::LegRight)
        );
        assert!(
            close(j(Part::LegLeft), vec3(-0.2, 1.0, 0.0)),
            "{}",
            j(Part::LegLeft)
        );
        assert!(
            close(j(Part::ArmRight), vec3(0.6, 1.9, 0.1)),
            "{}",
            j(Part::ArmRight)
        );
        assert!(
            close(j(Part::ArmLeft), vec3(-0.6, 1.9, 0.1)),
            "{}",
            j(Part::ArmLeft)
        );
        assert!(
            close(j(Part::Head), vec3(0.0, 1.9, 0.0)),
            "{}",
            j(Part::Head)
        );
        assert!(
            close(j(Part::Torso), vec3(0.0, 1.0, 0.0)),
            "{}",
            j(Part::Torso)
        );
        // The right arm's geometry is where its joint says it is.
        let (lo, hi) = posed_bounds(&rig, Part::ArmRight, &AnimState::default());
        assert!(
            lo.x > 0.3 && hi.x < 0.9,
            "right arm is at x {}..{}",
            lo.x,
            hi.x
        );
    }

    #[test]
    fn scale_and_placement_apply_to_parts_and_joints_alike() {
        let groups = obj::load_groups(&box_obj(), None).unwrap();
        let rig = HumanoidRig::from_groups(groups, 1.35, false).unwrap();
        // The rest geometry, unposed: any pose raises the arms.
        let (lo, hi) = rig.parts.iter().flat_map(|m| &m.vertices).fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), v| (lo.min(v.position), hi.max(v.position)),
        );
        assert!(lo.y.abs() < 1e-5 && (hi.y - 1.35).abs() < 1e-5, "{lo} {hi}");
        assert!((lo.x + hi.x).abs() < 1e-5 && (lo.z + hi.z).abs() < 1e-5);
        // Unturned, Kenney's left stays at +X; half scale halves the joint.
        assert!(close(
            rig.joints[Part::ArmLeft as usize],
            vec3(0.3, 0.95, -0.05)
        ));
    }

    #[test]
    fn missing_parts_are_named() {
        let obj = box_obj().replace("g head", "g hat");
        let groups = obj::load_groups(&obj, None).unwrap();
        let error = HumanoidRig::from_groups(groups, 2.7, true)
            .err()
            .expect("no head, no rig");
        assert!(error.contains("head"), "{error}");
    }

    #[test]
    fn default_state_leaves_the_legs_alone() {
        let rig = rig();
        let poses = rig.pose(&AnimState::default());
        for part in [Part::LegLeft, Part::LegRight] {
            assert!(
                poses[part as usize].abs_diff_eq(Mat4::IDENTITY, 1e-6),
                "{part:?} moved: {}",
                poses[part as usize]
            );
        }
        // Torso and head only breathe, and at t = 0 the breath is zero.
        assert!(poses[Part::Torso as usize].abs_diff_eq(Mat4::IDENTITY, 1e-6));
        assert!(poses[Part::Head as usize].abs_diff_eq(Mat4::IDENTITY, 1e-6));
    }

    #[test]
    fn walking_puts_the_left_foot_forward_and_keeps_feet_down() {
        let rig = rig();
        let state = AnimState {
            walk_phase: FRAC_PI_2,
            speed: 1.0,
            ..AnimState::default()
        };
        let (left_lo, _) = posed_bounds(&rig, Part::LegLeft, &state);
        let (right_lo, _) = posed_bounds(&rig, Part::LegRight, &state);
        // Forward is -Z.
        assert!(
            left_lo.z < right_lo.z - 0.3,
            "left foot z {} is not ahead of right {}",
            left_lo.z,
            right_lo.z
        );
        // The bob keeps the swung soles on the floor, not in the air or under
        // it. A box foot tilts, so its heel or toe corner is the lowest point.
        for lo in [left_lo, right_lo] {
            assert!(lo.y.abs() < 1e-4, "sole at {}", lo.y);
        }
        // Anywhere in the stride, no more than the small early-swing roll.
        for step in 0..32 {
            let state = AnimState {
                walk_phase: step as f32 * PI / 16.0,
                ..state
            };
            let (lo, _) = whole_bounds(&rig, &state);
            assert!(
                lo.y > -0.03 && lo.y < 1e-4,
                "phase {}: sole at {}",
                state.walk_phase,
                lo.y
            );
        }
        // Half a stride later the legs have traded places.
        let later = AnimState {
            walk_phase: FRAC_PI_2 + PI,
            ..state
        };
        let (left_lo, _) = posed_bounds(&rig, Part::LegLeft, &later);
        let (right_lo, _) = posed_bounds(&rig, Part::LegRight, &later);
        assert!(right_lo.z < left_lo.z - 0.3);
        // Standing still, the phase does nothing.
        let still = AnimState {
            speed: 0.0,
            ..state
        };
        assert!(rig.pose(&still)[Part::LegLeft as usize].abs_diff_eq(Mat4::IDENTITY, 1e-6));
    }

    #[test]
    fn the_body_bobs_twice_a_stride() {
        let rig = rig();
        let torso_y = |phase: f32| {
            let state = AnimState {
                walk_phase: phase,
                speed: 1.0,
                ..AnimState::default()
            };
            rig.pose(&state)[Part::Torso as usize]
                .transform_point3(Vec3::ZERO)
                .y
        };
        // Highest with the legs passing, lowest at either full stride.
        assert!(torso_y(0.0).abs() < 1e-6);
        assert!(torso_y(PI).abs() < 1e-5);
        assert!(torso_y(FRAC_PI_2) < -0.05);
        assert!((torso_y(FRAC_PI_2) - torso_y(3.0 * FRAC_PI_2)).abs() < 1e-5);
    }

    #[test]
    fn the_aimed_right_hand_is_in_front_of_the_chest_at_shoulder_height() {
        let rig = rig();
        let state = AnimState::default();
        let hand = rig.right_hand(&state);
        let grip = hand.transform_point3(Vec3::ZERO);
        let shoulder = rig.joints[Part::ArmRight as usize];
        assert!(
            grip.z < shoulder.z - 0.7,
            "hand z {} vs shoulder {}",
            grip.z,
            shoulder.z
        );
        assert!(
            (grip.y - shoulder.y).abs() < 0.2,
            "hand y {} vs {}",
            grip.y,
            shoulder.y
        );
        assert!(grip.x > 0.0, "the gun hand is on the character's right, +X");
        // Level aim: the gun points straight down -Z.
        let forward = hand.transform_vector3(Vec3::NEG_Z);
        assert!(close(forward, Vec3::NEG_Z), "gun points {forward}");
        // And the frame is upright, not rolled.
        assert!(close(hand.transform_vector3(Vec3::Y), Vec3::Y));

        // The arm geometry agrees with the hand: it reaches forward.
        let (lo, _) = posed_bounds(&rig, Part::ArmRight, &state);
        assert!(lo.z < -0.8, "right arm only reaches z {}", lo.z);
    }

    #[test]
    fn the_support_arm_reaches_forward_and_in() {
        let rig = rig();
        let state = AnimState::default();
        let shoulder = rig.joints[Part::ArmLeft as usize];
        let (lo, hi) = posed_bounds(&rig, Part::ArmLeft, &state);
        assert!(lo.z < shoulder.z - 0.6, "left arm reaches z {}", lo.z);
        // Turned in across the chest, towards the gun at +X.
        assert!(
            hi.x > shoulder.x + 0.3,
            "left arm spans x {}..{}",
            lo.x,
            hi.x
        );
        // But not as high as the gun arm.
        let (gun_lo, _) = posed_bounds(&rig, Part::ArmRight, &state);
        assert!(gun_lo.y > lo.y);
    }

    #[test]
    fn aiming_up_raises_the_gun_and_the_head() {
        let rig = rig();
        let up = AnimState {
            aim_pitch: 0.5,
            ..AnimState::default()
        };
        let forward = rig.right_hand(&up).transform_vector3(Vec3::NEG_Z);
        let expected = vec3(0.0, 0.5f32.sin(), -0.5f32.cos());
        assert!(
            close(forward, expected),
            "gun points {forward}, wanted {expected}"
        );
        // The face (-Z side of the head) tips up.
        let face = rig.pose(&up)[Part::Head as usize].transform_vector3(Vec3::NEG_Z);
        assert!(face.y > 0.3, "head faces {face}");
        // Looking straight up, the head stops at its limit.
        let sky = AnimState {
            aim_pitch: 1.5,
            ..AnimState::default()
        };
        let face = rig.pose(&sky)[Part::Head as usize].transform_vector3(Vec3::NEG_Z);
        assert!(
            (face.y - HEAD_PITCH_LIMIT.sin()).abs() < 1e-4,
            "head faces {face}"
        );
    }

    #[test]
    fn recoil_kicks_the_gun_up_and_back() {
        let rig = rig();
        let calm = rig.right_hand(&AnimState::default());
        let shot = rig.right_hand(&AnimState {
            recoil: 1.0,
            ..AnimState::default()
        });
        let (calm_at, shot_at) = (
            calm.transform_point3(Vec3::ZERO),
            shot.transform_point3(Vec3::ZERO),
        );
        assert!(
            shot_at.y > calm_at.y + 0.1,
            "no kick: {calm_at} -> {shot_at}"
        );
        assert!(
            shot_at.z > calm_at.z,
            "no shove back: {calm_at} -> {shot_at}"
        );
        assert!(
            shot.transform_vector3(Vec3::NEG_Z).y > 0.2,
            "muzzle did not rise"
        );
    }

    #[test]
    fn idle_breathing_is_a_few_millimetres() {
        let rig = rig();
        let torso = |time: f32| {
            let state = AnimState {
                time,
                ..AnimState::default()
            };
            rig.pose(&state)[Part::Torso as usize]
                .transform_point3(Vec3::ZERO)
                .y
        };
        let peak = torso(FRAC_PI_2 / BREATH_RATE);
        assert!(peak > 0.001 && peak < 0.01, "breath lifts {peak}");
        // The feet do not breathe.
        let state = AnimState {
            time: 1.0,
            ..AnimState::default()
        };
        assert!(rig.pose(&state)[Part::LegLeft as usize].abs_diff_eq(Mat4::IDENTITY, 1e-6));
    }

    #[test]
    fn death_lays_the_body_on_the_floor() {
        let rig = rig();
        // Whatever it was doing when it died, it ends up the same way.
        for alive in [
            AnimState::default(),
            AnimState {
                walk_phase: 1.0,
                speed: 1.0,
                aim_pitch: -0.8,
                recoil: 1.0,
                time: 3.0,
                ..AnimState::default()
            },
        ] {
            let dead = AnimState {
                death: 1.0,
                ..alive
            };
            let (lo, hi) = whole_bounds(&rig, &dead);
            assert!(lo.y >= -0.01, "clips the floor at {}", lo.y);
            assert!(lo.y < 0.01, "floats at {}", lo.y);
            assert!(hi.y < 0.4 * rig.height, "still {} tall", hi.y);
            // It fell backward: the head is behind (+Z) where it stood.
            let (head_lo, _) = posed_bounds(&rig, Part::Head, &dead);
            assert!(head_lo.z > 1.0, "head at z {}", head_lo.z);
        }
        // On the way down it stays roughly above the floor.
        for step in 0..=20 {
            let state = AnimState {
                death: step as f32 / 20.0,
                ..AnimState::default()
            };
            let (lo, _) = whole_bounds(&rig, &state);
            assert!(lo.y > -0.15, "at death {} clips to {}", state.death, lo.y);
        }
    }

    #[test]
    fn append_posed_matches_pose() {
        let rig = rig();
        let state = AnimState {
            walk_phase: 0.7,
            speed: 0.6,
            aim_pitch: 0.2,
            ..AnimState::default()
        };
        let world = Mat4::from_translation(vec3(5.0, 0.0, -3.0)) * Mat4::from_rotation_y(0.4);
        let mut mesh = Mesh {
            vertices: Vec::new(),
            indices: Vec::new(),
            texture: None,
        };
        rig.append_posed(&mut mesh, world, &state, WHITE);
        let poses = rig.pose(&state);
        let mut at = 0;
        for (model, pose) in rig.parts.iter().zip(poses) {
            for vertex in &model.vertices {
                let want = (world * pose).transform_point3(vertex.position);
                assert!(close(mesh.vertices[at].position, want));
                at += 1;
            }
        }
        assert_eq!(at, mesh.vertices.len());
        let total: usize = rig.parts.iter().map(|m| m.indices.len()).sum();
        assert_eq!(mesh.indices.len(), total);
    }

    #[test]
    fn the_real_character_rigs() {
        let groups = obj::load_groups(include_str!("../assets/models/character.obj"), None)
            .expect("character.obj parses");
        for part in Part::ALL {
            assert!(
                groups.iter().any(|g| g.name == part.group_name()),
                "no `{}` group",
                part.group_name()
            );
        }
        let rig = HumanoidRig::from_groups(groups, 2.7, true).expect("character rigs");
        let j = |part: Part| rig.joints[part as usize];
        // Right is +X once it faces -Z, and the shoulders sit above the hips.
        assert!(j(Part::ArmRight).x > 0.3 && j(Part::ArmLeft).x < -0.3);
        assert!(j(Part::LegRight).x > 0.0 && j(Part::LegLeft).x < 0.0);
        assert!(j(Part::ArmRight).y > j(Part::LegRight).y);
        let aim = rig
            .right_hand(&AnimState::default())
            .transform_point3(Vec3::ZERO);
        assert!(aim.z < j(Part::ArmRight).z - 0.5, "hand at {aim}");
        let (lo, hi) = whole_bounds(
            &rig,
            &AnimState {
                death: 1.0,
                ..AnimState::default()
            },
        );
        assert!(lo.y >= -0.01 && hi.y < 0.4 * 2.7, "fallen {lo} {hi}");
    }

    #[test]
    fn a_crouched_head_sits_on_the_crouch_hitbox() {
        use crate::game::trace::HEAD_RADIUS;
        let rig = rig();
        let crouched = AnimState {
            crouch: 1.0,
            ..AnimState::default()
        };
        let centre = rig.head_centre(&crouched);
        let want = metres(&rig, Stance::Crouch.head_center());
        assert!(
            (centre.y - want).abs() < metres(&rig, 0.01),
            "head centre {} vs hitbox {want}",
            centre.y
        );
        // Its top is about where the head sphere's top is.
        let (_, top) = posed_bounds(&rig, Part::Head, &crouched);
        let want_top = metres(&rig, Stance::Crouch.head_center() + HEAD_RADIUS);
        assert!(
            (top.y - want_top).abs() < metres(&rig, 0.03),
            "head top {} vs {want_top}",
            top.y
        );
        // Knees bent: the thigh reaches forward of the hip, the shin comes
        // back from the knee, the hips are well down and the back leans in.
        let hip = rig.joints[Part::LegLeft as usize];
        let solved = rig.solve(&crouched);
        let thigh = solved.parts[Part::LegLeft as usize];
        let (knee, hip_now) = (
            thigh.transform_point3(rig.knees[0]),
            thigh.transform_point3(hip),
        );
        let ankle = solved.shins[0].transform_point3(vec3(hip.x, 0.0, hip.z));
        assert!(knee.z < hip_now.z - 0.3, "knee {knee} hip {hip_now}");
        assert!(ankle.z > knee.z, "ankle {ankle} knee {knee}");
        assert!(hip_now.y < hip.y * 0.6, "hips only down to {}", hip_now.y);
        let up = solved.parts[Part::Torso as usize].transform_vector3(Vec3::Y);
        assert!(up.z < -0.2, "torso up is {up}");
        // The gun is still level, lower, and still in front of the chest.
        let hand = rig.right_hand(&crouched);
        assert!(close(hand.transform_vector3(Vec3::NEG_Z), Vec3::NEG_Z));
        let standing = rig
            .right_hand(&AnimState::default())
            .transform_point3(Vec3::ZERO);
        let grip = hand.transform_point3(Vec3::ZERO);
        assert!(grip.y < standing.y - 0.3 && grip.z < -0.5, "grip {grip}");
    }

    #[test]
    fn crouched_feet_stay_on_the_floor_walking_or_not() {
        let rig = rig();
        for speed in [0.0, 0.55, 1.0] {
            for step in 0..32 {
                let state = AnimState {
                    crouch: 1.0,
                    speed,
                    walk_phase: step as f32 * PI / 16.0,
                    ..AnimState::default()
                };
                let (lo, _) = whole_bounds(&rig, &state);
                assert!(
                    lo.y.abs() < 1e-3,
                    "speed {speed} step {step}: lowest {}",
                    lo.y
                );
                // And what touches is a foot.
                let feet =
                    [Part::LegLeft, Part::LegRight].map(|leg| posed_bounds(&rig, leg, &state).0.y);
                let foot = feet[0].min(feet[1]);
                assert!(
                    foot.abs() < 1e-3,
                    "speed {speed} step {step}: feet at {feet:?}"
                );
            }
        }
        // Standing still both feet are down.
        let still = AnimState {
            crouch: 1.0,
            ..AnimState::default()
        };
        for leg in [Part::LegLeft, Part::LegRight] {
            let (lo, _) = posed_bounds(&rig, leg, &still);
            assert!(lo.y.abs() < 0.02 * rig.height, "{leg:?} at {}", lo.y);
        }
        // A waddle keeps the head low and still takes steps.
        let walking = |phase: f32| AnimState {
            walk_phase: phase,
            speed: 0.55,
            ..still
        };
        let highest = (0..32)
            .map(|step| rig.head_centre(&walking(step as f32 * PI / 16.0)).y)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            highest < metres(&rig, Stance::Crouch.head_center() + 0.03),
            "waddle head up to {highest}"
        );
        let hip = rig.joints[Part::LegLeft as usize];
        let sole = |phase: f32| {
            rig.solve(&walking(phase)).shins[0]
                .transform_point3(vec3(hip.x, 0.0, hip.z))
                .z
        };
        let step = sole(3.0 * FRAC_PI_2) - sole(FRAC_PI_2);
        assert!(step > 0.05 * rig.height, "the left foot only steps {step}");
    }

    #[test]
    fn prone_lies_flat_along_the_facing_below_the_prone_hitbox() {
        let rig = rig();
        let prone = AnimState {
            prone: 1.0,
            ..AnimState::default()
        };
        let (lo, hi) = whole_bounds(&rig, &prone);
        assert!(lo.y.abs() < 1e-3, "lies at {}", lo.y);
        assert!(hi.y < metres(&rig, 0.35), "still {} tall", hi.y);
        let centre = rig.head_centre(&prone);
        assert!(
            (centre.y - metres(&rig, Stance::Prone.head_center())).abs() < metres(&rig, 0.01),
            "head centre at {}",
            centre.y
        );
        // Along the facing: the torso's up axis points (nearly) forward, the
        // head is forward of the torso and the legs are behind it.
        let solved = rig.solve(&prone);
        let up = solved.parts[Part::Torso as usize].transform_vector3(Vec3::Y);
        assert!(up.z < -0.95, "torso up is {up}");
        let middle = |part: Part| {
            let (lo, hi) = posed_bounds(&rig, part, &prone);
            (lo + hi) * 0.5
        };
        let torso = middle(Part::Torso);
        assert!(centre.z < torso.z - 0.3, "head {centre} torso {torso}");
        for leg in [Part::LegLeft, Part::LegRight] {
            assert!(middle(leg).z > torso.z + 0.5, "{leg:?} at {}", middle(leg));
        }
        // Lying over the spot the hitbox is on: the body (arms aside) is
        // centred on the origin, and its middle, the torso, is inside the
        // prone cylinder.
        let body = bounds_of(
            posed(&rig, &prone)
                .into_iter()
                .filter(|(p, _)| !matches!(p, Part::ArmLeft | Part::ArmRight))
                .map(|(_, v)| v),
        );
        assert!(
            (body.0.z + body.1.z).abs() < 0.02 * rig.height,
            "body z {body:?}"
        );
        let radius = metres(&rig, crate::game::trace::BODY_RADIUS * 1.2);
        assert!(torso.z.abs() < radius, "torso centre at {torso}");
        // Arms forward, holding the gun level out in front of the head.
        let hand = rig.right_hand(&prone);
        assert!(close(hand.transform_vector3(Vec3::NEG_Z), Vec3::NEG_Z));
        let grip = hand.transform_point3(Vec3::ZERO);
        assert!(
            grip.z < centre.z && grip.y < metres(&rig, 0.3),
            "grip {grip}"
        );
    }

    #[test]
    fn prone_aim_only_nods_and_crawling_stays_low() {
        let rig = rig();
        let prone = AnimState {
            prone: 1.0,
            aim_pitch: 0.8,
            ..AnimState::default()
        };
        let gun = rig.right_hand(&prone).transform_vector3(Vec3::NEG_Z);
        assert!(
            (gun.y - PRONE_PITCH_LIMIT.sin()).abs() < 1e-3,
            "prone gun points {gun}"
        );
        let face = rig.pose(&prone)[Part::Head as usize].transform_vector3(Vec3::NEG_Z);
        assert!(face.y > 0.05 && face.y < 0.3, "face points {face}");
        // Crawling moves the limbs in turn, a little, and stays down.
        let crawl = |phase: f32| AnimState {
            prone: 1.0,
            speed: 1.0,
            walk_phase: phase,
            ..AnimState::default()
        };
        let still = AnimState {
            prone: 1.0,
            ..AnimState::default()
        };
        for phase in [FRAC_PI_2, 3.0 * FRAC_PI_2] {
            let moved = largest_move(&rig, &still, &crawl(phase));
            assert!(
                moved > 0.05 && moved < 0.25 * rig.height,
                "crawl moves {moved}"
            );
            let (lo, hi) = whole_bounds(&rig, &crawl(phase));
            assert!(lo.y.abs() < 1e-3 && hi.y < metres(&rig, 0.35), "{lo} {hi}");
        }
        let heel = |leg: Part, phase: f32| posed_bounds(&rig, leg, &crawl(phase)).1.y;
        assert!(heel(Part::LegLeft, FRAC_PI_2) > heel(Part::LegLeft, 3.0 * FRAC_PI_2));
        assert!(heel(Part::LegRight, 3.0 * FRAC_PI_2) > heel(Part::LegRight, FRAC_PI_2));
    }

    #[test]
    fn a_jump_lifts_the_body_and_tucks_the_legs() {
        let rig = rig();
        for base in [
            AnimState::default(),
            AnimState {
                crouch: 1.0,
                ..AnimState::default()
            },
        ] {
            let lift = 0.3 * rig.height;
            let jumping = AnimState { lift, ..base };
            let (lo, _) = whole_bounds(&rig, &jumping);
            // The lowest point leaves the floor by the lift; tucking only
            // takes the feet higher.
            assert!(lo.y >= lift - 1e-4, "lowest {} for lift {lift}", lo.y);
            assert!(lo.y < lift + 0.25 * rig.height, "lowest {}", lo.y);
            // Everything above the hips rises by exactly the lift.
            let head = |state: &AnimState| rig.head_centre(state);
            assert!((head(&jumping) - head(&base) - Vec3::Y * lift).length() < 1e-4);
            // Knees up: they come up towards the chest.
            let knee = |state: &AnimState| {
                let solved = rig.solve(state);
                let knee = solved.parts[Part::LegLeft as usize].transform_point3(rig.knees[0]);
                knee.y
                    - solved.parts[Part::Torso as usize]
                        .transform_point3(Vec3::ZERO)
                        .y
            };
            assert!(knee(&jumping) > knee(&base) + 0.1);
            // The arms rise, but the gun still aims level.
            let grip = |state: &AnimState| rig.right_hand(state).transform_point3(Vec3::ZERO);
            assert!(grip(&jumping).y > grip(&base).y + lift);
            let gun = rig.right_hand(&jumping).transform_vector3(Vec3::NEG_Z);
            assert!(close(gun, Vec3::NEG_Z), "gun points {gun}");
        }
        // No lift, no tuck.
        let tiny = AnimState {
            lift: 1e-6,
            ..AnimState::default()
        };
        assert!(largest_move(&rig, &tiny, &AnimState::default()) < 1e-4);
    }

    #[test]
    fn stance_blends_are_continuous() {
        let rig = rig();
        let base = AnimState {
            walk_phase: 1.1,
            speed: 0.5,
            aim_pitch: 0.3,
            ..AnimState::default()
        };
        let with = |crouch: f32, prone: f32, lift: f32| AnimState {
            crouch,
            prone,
            lift,
            ..base
        };
        // Right where the blends are halfway.
        let step = largest_move(&rig, &with(0.49, 0.0, 0.0), &with(0.51, 0.0, 0.0));
        assert!(step < 0.03 * rig.height, "crouch 0.49 -> 0.51 moves {step}");
        let step = largest_move(&rig, &with(0.0, 0.49, 0.0), &with(0.0, 0.51, 0.0));
        assert!(step < 0.04 * rig.height, "prone 0.49 -> 0.51 moves {step}");
        // And all the way along each blend (including crouch into prone, as
        // the client eases one out while the other comes in), no step jumps.
        // (crouch, prone, lift) along a blend parameter 0..1.
        type Path = fn(f32) -> (f32, f32, f32);
        let paths: [Path; 4] = [
            |t| (t, 0.0, 0.0),
            |t| (0.0, t, 0.0),
            |t| (1.0 - t, t, 0.0),
            |t| (0.0, 0.0, t * 0.5),
        ];
        for (index, path) in paths.iter().enumerate() {
            for k in 0..100 {
                let (a, b) = (path(k as f32 / 100.0), path((k + 1) as f32 / 100.0));
                let step = largest_move(&rig, &with(a.0, a.1, a.2), &with(b.0, b.1, b.2));
                assert!(
                    step < 0.04 * rig.height,
                    "path {index} step {k} moves {step}"
                );
            }
        }
    }

    #[test]
    fn death_works_from_every_stance() {
        let rig = rig();
        for alive in [
            AnimState {
                crouch: 1.0,
                speed: 0.5,
                walk_phase: 0.7,
                ..AnimState::default()
            },
            AnimState {
                prone: 1.0,
                speed: 1.0,
                walk_phase: 2.0,
                aim_pitch: 0.4,
                ..AnimState::default()
            },
        ] {
            let mut previous = alive;
            // Fine steps: the fall starts fast (an ease-out), but smoothly.
            for step in 0..=200 {
                let state = AnimState {
                    death: step as f32 / 200.0,
                    ..alive
                };
                let (lo, _) = whole_bounds(&rig, &state);
                assert!(lo.y.abs() < 1e-3, "death {}: lowest {}", state.death, lo.y);
                let moved = largest_move(&rig, &previous, &state);
                assert!(
                    moved < 0.04 * rig.height,
                    "death {}: jumps {moved}",
                    state.death
                );
                previous = state;
            }
            let dead = AnimState {
                death: 1.0,
                ..alive
            };
            let (_, hi) = whole_bounds(&rig, &dead);
            assert!(hi.y < 0.4 * rig.height, "still {} tall", hi.y);
            let (head_lo, head_hi) = posed_bounds(&rig, Part::Head, &dead);
            if alive.prone > 0.0 {
                // Face down where it lay: the head is still in front.
                assert!(head_hi.z < 0.0, "head at z {head_hi}");
            } else {
                // A crouched body straightens and falls backward.
                assert!(head_lo.z > 1.0, "head at z {head_lo}");
            }
        }
    }

    #[test]
    fn the_real_character_fits_the_stance_hitboxes() {
        use crate::game::trace::HEAD_RADIUS;
        let groups = obj::load_groups(include_str!("../assets/models/character.obj"), None)
            .expect("character.obj parses");
        let rig = HumanoidRig::from_groups(groups, PLAYER_HEIGHT, true).expect("character rigs");
        let crouched = AnimState {
            crouch: 1.0,
            ..AnimState::default()
        };
        let prone = AnimState {
            prone: 1.0,
            ..AnimState::default()
        };
        let crouch_head = rig.head_centre(&crouched).y;
        let want = Stance::Crouch.head_center();
        assert!((crouch_head - want).abs() < 0.01, "{crouch_head}");
        let prone_head = rig.head_centre(&prone).y;
        let want = Stance::Prone.head_center();
        assert!((prone_head - want).abs() < 0.01, "{prone_head}");
        let (_, top) = whole_bounds(&rig, &prone);
        assert!(top.y < 0.35, "prone top {}", top.y);
        let (_, top) = posed_bounds(&rig, Part::Head, &crouched);
        let want = Stance::Crouch.head_center() + HEAD_RADIUS;
        assert!(
            (top.y - want).abs() < 0.03,
            "crouched head top {} vs {want}",
            top.y
        );
    }
    /// Where the grip is and which way the gun points.
    fn grip_and_gun(rig: &HumanoidRig, state: &AnimState) -> (Vec3, Vec3) {
        let hand = rig.right_hand(state);
        (
            hand.transform_point3(Vec3::ZERO),
            hand.transform_vector3(Vec3::NEG_Z),
        )
    }

    #[test]
    fn aiming_down_the_sights_brings_the_gun_up_in_front_of_the_face() {
        let rig = rig();
        let hip = AnimState::default();
        let aimed = AnimState { aim: 1.0, ..hip };
        let (at_hip, _) = grip_and_gun(&rig, &hip);
        let (up, gun) = grip_and_gun(&rig, &aimed);
        let shoulder = rig.joints[Part::ArmRight as usize];
        let (head_lo, head_hi) = posed_bounds(&rig, Part::Head, &aimed);
        // Up toward the eye: above the shoulder, below the top of the head,
        // and higher than at the hip.
        assert!(up.y > at_hip.y + 0.1, "hand {up} vs {at_hip} at the hip");
        assert!(up.y > shoulder.y && up.y < head_hi.y, "hand at {up}");
        // In across the chest toward the face, but still on the right.
        assert!(up.x < at_hip.x - 0.2 && up.x > 0.0, "hand {up} vs {at_hip}");
        assert!(up.x < head_hi.x, "hand {up} outside the head {head_hi}");
        // In front of the face.
        assert!(up.z < head_lo.z - 0.2, "hand {up} vs face at {}", head_lo.z);
        // The gun still points exactly along the aim, upright.
        assert!(close(gun, Vec3::NEG_Z), "gun points {gun}");
        assert!(close(
            rig.right_hand(&aimed).transform_vector3(Vec3::Y),
            Vec3::Y
        ));
        // The support arm comes up and in under the gun.
        let (support_hip, _) = posed_bounds(&rig, Part::ArmLeft, &hip);
        let (_, support_hi) = posed_bounds(&rig, Part::ArmLeft, &aimed);
        let (support_lo, _) = posed_bounds(&rig, Part::ArmLeft, &aimed);
        assert!(
            support_lo.y > support_hip.y,
            "{support_lo} vs {support_hip}"
        );
        assert!(support_hi.x > 0.0, "support arm reaches x {}", support_hi.x);
        // The head leans over toward the gun and nods a little.
        let head = rig.pose(&aimed)[Part::Head as usize];
        let up_axis = head.transform_vector3(Vec3::Y);
        assert!(up_axis.x > 0.1, "head up is {up_axis}");
        assert!(head.transform_vector3(Vec3::NEG_Z).y < -0.05);
    }

    #[test]
    fn the_aimed_gun_stays_level_along_the_aim_at_any_pitch() {
        let rig = rig();
        for pitch in [-0.6f32, -0.2, 0.0, 0.3, 0.8] {
            for aim in [0.0, 0.3, 0.5, 0.8, 1.0] {
                let state = AnimState {
                    aim,
                    aim_pitch: pitch,
                    ..AnimState::default()
                };
                let (_, gun) = grip_and_gun(&rig, &state);
                let limited = pitch.clamp(-ARM_PITCH_LIMIT, ARM_PITCH_LIMIT);
                let want = vec3(0.0, limited.sin(), -limited.cos());
                assert!(
                    close(gun, want),
                    "pitch {pitch} aim {aim}: gun points {gun}"
                );
                // Not rolled: the gun's right stays level.
                let right = rig.right_hand(&state).transform_vector3(Vec3::X);
                assert!(
                    right.y.abs() < 1e-4,
                    "pitch {pitch} aim {aim}: rolled {right}"
                );
            }
        }
    }

    #[test]
    fn aim_blends_are_continuous() {
        let rig = rig();
        for base in [
            AnimState {
                walk_phase: 1.1,
                speed: 0.5,
                aim_pitch: 0.3,
                ..AnimState::default()
            },
            AnimState {
                crouch: 1.0,
                ..AnimState::default()
            },
            AnimState {
                prone: 1.0,
                aim_pitch: -0.2,
                ..AnimState::default()
            },
        ] {
            let with = |aim: f32| AnimState { aim, ..base };
            let step = largest_move(&rig, &with(0.49), &with(0.51));
            assert!(step < 0.01 * rig.height, "aim 0.49 -> 0.51 moves {step}");
            for k in 0..50 {
                let (a, b) = (k as f32 / 50.0, (k + 1) as f32 / 50.0);
                let step = largest_move(&rig, &with(a), &with(b));
                assert!(step < 0.02 * rig.height, "aim {a} -> {b} moves {step}");
            }
            // And the hand frame moves smoothly with it.
            let (p, q) = (
                grip_and_gun(&rig, &with(0.49)).0,
                grip_and_gun(&rig, &with(0.51)).0,
            );
            assert!((p - q).length() < 0.01 * rig.height);
        }
    }

    fn sprinting(phase: f32) -> AnimState {
        AnimState {
            walk_phase: phase,
            speed: 1.0,
            sprint: 1.0,
            ..AnimState::default()
        }
    }

    /// Mid-slide, as a remote one arrives: in the crouch stance.
    fn sliding() -> AnimState {
        AnimState {
            crouch: 1.0,
            slide: 1.0,
            speed: 1.0,
            walk_phase: 0.8,
            ..AnimState::default()
        }
    }

    /// The lowest point of a pose, and whether a leg is what touches.
    fn on_a_foot(rig: &HumanoidRig, state: &AnimState) -> (f32, bool) {
        let (lo, _) = whole_bounds(rig, state);
        let feet = [Part::LegLeft, Part::LegRight].map(|leg| posed_bounds(rig, leg, state).0.y);
        (lo.y, (feet[0].min(feet[1]) - lo.y).abs() < 1e-4)
    }

    #[test]
    fn sprinting_leans_in_and_carries_the_gun_low_across_the_chest() {
        for rig in [rig(), real_rig()] {
            let h = rig.height;
            let run = AnimState {
                speed: 1.0,
                ..AnimState::default()
            };
            let sprint = sprinting(0.0);
            // Leaning into it.
            let solved = rig.solve(&sprint);
            let up = solved.parts[Part::Torso as usize].transform_vector3(Vec3::Y);
            assert!(up.z < -0.2, "torso up is {up}");
            // The gun hand lower and further in than the hip carry, still in
            // front of the body, and below the shoulder.
            let (hip, _) = grip_and_gun(&rig, &run);
            let (low, gun) = grip_and_gun(&rig, &sprint);
            let shoulder = solved.parts[Part::ArmRight as usize]
                .transform_point3(rig.joints[Part::ArmRight as usize]);
            assert!(low.y < hip.y - 0.08 * h, "hand {low} vs {hip} at the hip");
            assert!(low.y < shoulder.y - 0.1 * h, "hand {low} shoulder {shoulder}");
            assert!(low.x < hip.x - 0.05 * h, "hand {low} vs {hip}");
            assert!(low.z < shoulder.z - 0.08 * h, "hand {low} shoulder {shoulder}");
            // The muzzle across the body to the left, and down.
            assert!(gun.x < -0.4 && gun.y < -0.15 && gun.z < 0.0, "gun points {gun}");
            // The support hand reaches across the chest for the fore-end.
            let (_, support_hi) = posed_bounds(&rig, Part::ArmLeft, &sprint);
            assert!(support_hi.x > 0.0, "support arm reaches x {}", support_hi.x);
        }
    }

    #[test]
    fn the_sprint_stride_is_longer_and_keeps_its_feet_on_the_floor() {
        for rig in [rig(), real_rig()] {
            let h = rig.height;
            for step in 0..64 {
                let phase = step as f32 * PI / 32.0;
                let (lowest, foot) = on_a_foot(&rig, &sprinting(phase));
                assert!(lowest.abs() < 1e-3, "phase {phase}: lowest {lowest}");
                assert!(foot, "phase {phase}: something other than a foot is lowest");
            }
            // The knees travel further than in a run.
            let reach = |state: &dyn Fn(f32) -> AnimState| {
                let knee = |phase: f32| {
                    rig.solve(&state(phase)).parts[Part::LegLeft as usize]
                        .transform_point3(rig.knees[0])
                        .z
                };
                (0..32)
                    .map(|k| knee(k as f32 * PI / 16.0))
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), z| {
                        (lo.min(z), hi.max(z))
                    })
            };
            let running = |phase: f32| AnimState {
                walk_phase: phase,
                speed: 1.0,
                ..AnimState::default()
            };
            let (run_lo, run_hi) = reach(&running);
            let (lo, hi) = reach(&sprinting);
            assert!(
                hi - lo > (run_hi - run_lo) * 1.1,
                "sprint stride {} vs run {}",
                hi - lo,
                run_hi - run_lo
            );
            // The leg coming through kicks its heel up behind.
            let heel = posed_bounds(&rig, Part::LegLeft, &sprinting(-SPRINT_KICK_LAG)).0.y;
            assert!(heel > 0.1 * h, "heel only up {heel}");
            // The body bobs, but not by the whole swing.
            let torso_y = |phase: f32| {
                rig.solve(&sprinting(phase)).parts[Part::Torso as usize]
                    .transform_point3(Vec3::ZERO)
                    .y
            };
            let (lo, hi) = (0..32)
                .map(|k| torso_y(k as f32 * PI / 16.0))
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), y| {
                    (lo.min(y), hi.max(y))
                });
            assert!(hi - lo > 0.005 * h && hi - lo < 0.1 * h, "bob {}", hi - lo);
        }
    }

    #[test]
    fn a_slide_sits_back_low_with_one_leg_out_and_a_hand_down() {
        use crate::game::trace::HEAD_RADIUS;
        for rig in [rig(), real_rig()] {
            let h = rig.height;
            let slide = sliding();
            // On the floor, on its legs.
            let (lowest, foot) = on_a_foot(&rig, &slide);
            assert!(lowest.abs() < 1e-3 && foot, "lowest {lowest}, on a foot: {foot}");
            // Leaned back.
            let solved = rig.solve(&slide);
            let up = solved.parts[Part::Torso as usize].transform_vector3(Vec3::Y);
            assert!(up.z > 0.3, "torso up is {up}");
            // The head where the crouch hitbox says, give or take.
            let head = rig.head_centre(&slide);
            let want = vec3(
                0.0,
                metres(&rig, Stance::Crouch.head_center()),
                -metres(&rig, Stance::Crouch.head_forward()),
            );
            assert!(
                (head - want).length() < metres(&rig, HEAD_RADIUS * 1.5),
                "head at {head}, hitbox at {want}"
            );
            // The right leg out in front, its sole well ahead of the hips;
            // the left folded under, its sole back behind its knee.
            let hip = rig.joints[Part::LegRight as usize];
            let hips = solved.parts[Part::LegRight as usize].transform_point3(hip);
            let (right_lo, _) = posed_bounds(&rig, Part::LegRight, &slide);
            assert!(
                right_lo.z < hips.z - 0.25 * h,
                "right leg reaches {right_lo}, hips {hips}"
            );
            let left_knee = solved.parts[Part::LegLeft as usize].transform_point3(rig.knees[0]);
            let left_sole = solved.shins[0].transform_point3(vec3(-hip.x, 0.0, hip.z));
            assert!(left_sole.z > left_knee.z, "left sole {left_sole} knee {left_knee}");
            // The free hand trails down by the floor, out to the side.
            let (hand_lo, _) = posed_bounds(&rig, Part::ArmLeft, &slide);
            assert!(hand_lo.y < 0.15 * h, "hand only down to {}", hand_lo.y);
            let shoulder = solved.parts[Part::ArmLeft as usize]
                .transform_point3(rig.joints[Part::ArmLeft as usize]);
            assert!(hand_lo.x < shoulder.x, "hand {hand_lo} shoulder {shoulder}");
            // The gun still aims true.
            let (_, gun) = grip_and_gun(&rig, &slide);
            assert!(close(gun, Vec3::NEG_Z), "gun points {gun}");
            // No taller than a crouch.
            let crouched = AnimState {
                crouch: 1.0,
                ..AnimState::default()
            };
            let (_, top) = whole_bounds(&rig, &slide);
            let (_, crouch_top) = whole_bounds(&rig, &crouched);
            assert!(
                top.y < crouch_top.y + 0.02 * h,
                "slide top {} vs crouch {}",
                top.y,
                crouch_top.y
            );
        }
    }

    #[test]
    fn sights_up_win_over_the_sprint_carry_and_the_trailing_hand() {
        let rig = rig();
        for state in [sprinting(0.7), sliding()] {
            let aimed = AnimState { aim: 1.0, ..state };
            let (_, gun) = grip_and_gun(&rig, &aimed);
            assert!(close(gun, Vec3::NEG_Z), "gun points {gun}");
            let right = rig.right_hand(&aimed).transform_vector3(Vec3::X);
            assert!(right.y.abs() < 1e-4, "rolled {right}");
            // The support arm holds the gun up again.
            let (support, _) = posed_bounds(&rig, Part::ArmLeft, &aimed);
            let (trailing, _) = posed_bounds(&rig, Part::ArmLeft, &state);
            assert!(support.y > trailing.y - 1e-4, "{support} vs {trailing}");
        }
    }

    #[test]
    fn gait_blends_are_continuous() {
        let rig = rig();
        // (sprint, slide, crouch, aim) along a blend parameter 0..1.
        type Path = fn(f32) -> (f32, f32, f32, f32);
        let paths: [Path; 6] = [
            |t| (t, 0.0, 0.0, 0.0),
            |t| (0.0, t, t, 0.0),
            |t| (0.0, t, 1.0, 0.0),
            // Sprint into a slide, the stance easing down with it.
            |t| (1.0 - t, t, t, 0.0),
            // Out of a sprint into the sights.
            |t| (1.0 - t, 0.0, 0.0, t),
            |t| (0.0, 1.0, 1.0, t),
        ];
        for phase in [0.3, 2.0, 4.4] {
            let with = |(sprint, slide, crouch, aim): (f32, f32, f32, f32)| AnimState {
                walk_phase: phase,
                speed: 1.0,
                aim_pitch: 0.2,
                sprint,
                slide,
                crouch,
                aim,
                ..AnimState::default()
            };
            for (index, path) in paths.iter().enumerate() {
                for k in 0..100 {
                    let a = with(path(k as f32 / 100.0));
                    let b = with(path((k + 1) as f32 / 100.0));
                    let step = largest_move(&rig, &a, &b);
                    assert!(step < 0.04 * rig.height, "path {index} step {k} moves {step}");
                    let (p, q) = (grip_and_gun(&rig, &a).0, grip_and_gun(&rig, &b).0);
                    assert!(
                        (p - q).length() < 0.03 * rig.height,
                        "path {index} step {k}: the hand jumps"
                    );
                }
            }
        }
        // And along the stride itself.
        for k in 0..128 {
            let (a, b) = (k as f32 * PI / 64.0, (k + 1) as f32 * PI / 64.0);
            let step = largest_move(&rig, &sprinting(a), &sprinting(b));
            assert!(step < 0.04 * rig.height, "stride step {k} moves {step}");
        }
    }

    #[test]
    fn jumping_and_dying_work_from_a_sprint_and_a_slide() {
        let rig = rig();
        for alive in [sprinting(1.1), sliding()] {
            // A jump lifts it clear.
            let lift = 0.3 * rig.height;
            let jumping = AnimState { lift, ..alive };
            let (lo, _) = whole_bounds(&rig, &jumping);
            assert!(lo.y >= lift - 1e-3, "lowest {} for lift {lift}", lo.y);
            // Dying: grounded and smooth all the way, and it ends the way
            // any death does.
            let mut previous = alive;
            for step in 0..=200 {
                let state = AnimState {
                    death: step as f32 / 200.0,
                    ..alive
                };
                let (lo, _) = whole_bounds(&rig, &state);
                assert!(lo.y.abs() < 1e-3, "death {}: lowest {}", state.death, lo.y);
                let moved = largest_move(&rig, &previous, &state);
                assert!(moved < 0.04 * rig.height, "death {}: jumps {moved}", state.death);
                previous = state;
            }
            let dead = AnimState {
                death: 1.0,
                ..alive
            };
            let plain = AnimState {
                sprint: 0.0,
                slide: 0.0,
                ..dead
            };
            let moved = largest_move(&rig, &dead, &plain);
            assert!(moved < 1e-4, "dead bodies differ by {moved}");
        }
    }

    #[test]
    fn the_aimed_pose_works_in_every_stance() {
        let rig = rig();
        let stances = [
            ("stand", AnimState::default()),
            (
                "walk",
                AnimState {
                    walk_phase: 1.3,
                    speed: 1.0,
                    ..AnimState::default()
                },
            ),
            (
                "crouch",
                AnimState {
                    crouch: 1.0,
                    ..AnimState::default()
                },
            ),
            (
                "crouch walk",
                AnimState {
                    crouch: 1.0,
                    speed: 0.55,
                    walk_phase: 2.0,
                    ..AnimState::default()
                },
            ),
            (
                "prone",
                AnimState {
                    prone: 1.0,
                    ..AnimState::default()
                },
            ),
            (
                "crawl",
                AnimState {
                    prone: 1.0,
                    speed: 1.0,
                    walk_phase: 0.9,
                    ..AnimState::default()
                },
            ),
            (
                "jump",
                AnimState {
                    lift: 0.3 * 2.7,
                    ..AnimState::default()
                },
            ),
        ];
        for (name, hip) in stances {
            let aimed = AnimState { aim: 1.0, ..hip };
            // Still on the floor (or off it by exactly the jump).
            let (lo, hi) = whole_bounds(&rig, &aimed);
            let (hip_lo, _) = whole_bounds(&rig, &hip);
            assert!(
                (lo.y - hip_lo.y).abs() < 1e-3,
                "{name}: lowest {} vs {}",
                lo.y,
                hip_lo.y
            );
            // The gun level along the aim, and higher and further in.
            let (at_hip, _) = grip_and_gun(&rig, &hip);
            let (up, gun) = grip_and_gun(&rig, &aimed);
            assert!(close(gun, Vec3::NEG_Z), "{name}: gun points {gun}");
            assert!(up.x < at_hip.x - 0.1, "{name}: hand {up} vs {at_hip}");
            assert!(up.y >= at_hip.y - 1e-4, "{name}: hand {up} vs {at_hip}");
            // In front of the head, under the top of it.
            let (head_lo, head_hi) = posed_bounds(&rig, Part::Head, &aimed);
            assert!(up.z < head_lo.z, "{name}: hand {up} head {head_lo}");
            assert!(up.y < head_hi.y, "{name}: hand {up} head {head_hi}");
            if hip.prone > 0.0 {
                // Lower and tighter: still under the prone hitbox top, and
                // the hand barely rises.
                assert!(hi.y < metres(&rig, 0.35), "{name}: {} tall", hi.y);
                assert!(up.y < at_hip.y + 0.1, "{name}: hand {up} vs {at_hip}");
            }
            // And dying from it ends the same as dying from the hip.
            let dead = |state: AnimState| AnimState {
                death: 1.0,
                ..state
            };
            let moved = largest_move(&rig, &dead(aimed), &dead(hip));
            assert!(moved < 1e-4, "{name}: dead bodies differ by {moved}");
        }
    }

    #[test]
    fn a_melee_strike_drives_the_gun_hand_forward_and_blends_smoothly() {
        let rig = rig();
        let hand = |melee: f32| {
            let state = AnimState {
                melee,
                ..AnimState::default()
            };
            rig.right_hand(&state).transform_point3(Vec3::ZERO)
        };
        let rest = hand(0.0);
        let out = hand(0.65);
        // Forward is -Z.
        assert!(out.z < rest.z - 0.02 * rig.height, "the strike did not reach forward: {rest:?} -> {out:?}");
        // Continuous through the strike, and home again at the end.
        for k in 0..100 {
            let (a, b) = (hand(k as f32 / 100.0), hand((k + 1) as f32 / 100.0));
            assert!((a - b).length() < 0.05 * rig.height, "jump at {k}");
        }
        assert!((hand(0.0) - hand(0.0001)).length() < 0.01 * rig.height);
        // It works from every stance, and not once dead.
        for (crouch, prone) in [(1.0, 0.0), (0.0, 1.0)] {
            let state = AnimState { melee: 0.65, crouch, prone, ..AnimState::default() };
            assert!(rig.right_hand(&state).transform_point3(Vec3::ZERO).is_finite());
        }
    }
}
