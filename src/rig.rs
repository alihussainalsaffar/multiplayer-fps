//! Procedural animation for the humanoid characters.
//!
//! macroquad has no skeletal animation and the project takes no dependency
//! for one, but a Kenney-style character keeps each body part as its own
//! OBJ group. That is enough for a rig: every part is a rigid piece that
//! rotates about one joint, and a pose is six matrices. The joints are read
//! off the group bounds rather than hard-coded, so a re-exported model with
//! different proportions still bends in the right places.
//!
//! Model space conventions, shared with the rest of the game: Y is up, the
//! character faces -Z, so its own right is +X. A positive rotation about X
//! swings a hanging limb forward (towards -Z) and tilts the face up; the
//! tests pin both down rather than trusting this comment.

use std::f32::consts::{FRAC_PI_2, PI};

use macroquad::models::Mesh;
use macroquad::prelude::*;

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
}

/// Leg swing either side of vertical at full run speed.
const LEG_SWING: f32 = 35.0 * PI / 180.0;
/// Arm counter-swing at full speed. The gun arm is always aiming, so only
/// the support arm swings, and only by `SUPPORT_SWING_SHARE` of this: it is
/// holding the gun too.
const ARM_SWING: f32 = 25.0 * PI / 180.0;
const SUPPORT_SWING_SHARE: f32 = 0.3;
/// How far the gun arm is raised from hanging. A touch under a right angle
/// reads as a relaxed aim rather than a salute; the hand frame undoes it, so
/// the gun itself still points exactly along the aim.
const AIM_RAISE: f32 = 85.0 * PI / 180.0;
/// The support arm reaches forward a little less than the gun arm ...
const SUPPORT_RAISE: f32 = 70.0 * PI / 180.0;
/// ... and turns in across the chest towards the gun.
const SUPPORT_TURN_IN: f32 = 25.0 * PI / 180.0;
/// Past these the arms would pass through the head or the legs.
const ARM_PITCH_LIMIT: f32 = 60.0 * PI / 180.0;
const HEAD_PITCH_LIMIT: f32 = 35.0 * PI / 180.0;
/// Gun arm kick at full recoil, and how far the shoulder is shoved back, as a
/// fraction of height.
const RECOIL_KICK: f32 = 14.0 * PI / 180.0;
const RECOIL_SHOVE: f32 = 0.012;
/// Idle breathing: amplitude as a fraction of height (a few millimetres on a
/// person), and rate in radians per second (about one breath in four).
const BREATH: f32 = 0.0015;
const BREATH_RATE: f32 = 1.6;
/// How far the body topples backward when it dies.
const FALL: f32 = FRAC_PI_2;
/// Where the arms end up once fallen: thrown up past the head, nearly in
/// line with the body so the corpse lies flat instead of reaching up.
const DEATH_ARM: f32 = 165.0 * PI / 180.0;
/// Amplitude of the arm flail while falling.
const FLAIL: f32 = 18.0 * PI / 180.0;
/// Grip height above the bottom of the hanging arm, as a fraction of the
/// arm's length: the fist, not the fingertips.
const GRIP: f32 = 0.12;

/// A character split into parts, normalised so it stands on y = 0, is centred
/// on x/z, is exactly `height` tall and faces -Z (the convention everything
/// in this game uses). Each part carries the joint it rotates about.
pub struct HumanoidRig {
    /// Indexed by `Part as usize`.
    pub parts: [Model; PART_COUNT],
    /// Hip for legs, shoulder for arms, neck for head, waist for torso.
    pub joints: [Vec3; PART_COUNT],
    pub height: f32,
    /// Right-hand grip point with the arm hanging at rest.
    grip: Vec3,
    /// Hip to sole, and half the sole's front-to-back depth: together they
    /// say how low a swung leg reaches, which sets the walk bob.
    leg_length: f32,
    sole_half_depth: f32,
    /// Back of the heels: the pivot the body topples over when it dies.
    heel: Vec3,
    /// Lift applied at full death so the lying body rests on the floor
    /// exactly. Measured once at build time from the fallen pose.
    death_lift: f32,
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

        let parts = groups.map(|group| {
            let mut model = group.model;
            for vertex in &mut model.vertices {
                vertex.position = place(vertex.position);
                // Uniform scale and a rotation: normals only rotate.
                vertex.normal = (vertex.normal.truncate() * turn).extend(vertex.normal.w);
            }
            model
        });

        let (arm_lo, arm_hi) = bounds[Part::ArmRight as usize];
        let shoulder = joints[Part::ArmRight as usize];
        let grip = vec3(
            shoulder.x,
            arm_lo.y + (arm_hi.y - arm_lo.y) * GRIP,
            shoulder.z,
        );
        let (leg_lo, leg_hi) = bounds[Part::LegLeft as usize];
        let leg_length = joints[Part::LegLeft as usize].y - leg_lo.y;
        let sole_half_depth = (leg_hi.z - leg_lo.z) * 0.5;
        let heel_z = leg_hi.z.max(bounds[Part::LegRight as usize].1.z);

        let mut rig = HumanoidRig {
            parts,
            joints,
            height,
            grip,
            leg_length,
            sole_half_depth,
            heel: vec3(0.0, 0.0, heel_z),
            death_lift: 0.0,
        };
        // The fallen pose depends on nothing but the rig (walk, aim and
        // breathing all fade out as it dies), so its lowest point can be
        // measured once and the body lifted or sunk onto the floor by that.
        let fallen = rig.pose(&AnimState {
            death: 1.0,
            ..AnimState::default()
        });
        let lowest = rig
            .parts
            .iter()
            .zip(fallen)
            .flat_map(|(model, pose)| {
                model
                    .vertices
                    .iter()
                    .map(move |v| pose.transform_point3(v.position).y)
            })
            .fold(f32::INFINITY, f32::min);
        if lowest.is_finite() {
            rig.death_lift = -lowest;
        }
        Ok(rig)
    }

    /// Local transform of each part for this state (joint-relative rotations,
    /// in model space).
    pub fn pose(&self, state: &AnimState) -> [Mat4; PART_COUNT] {
        self.solve(state).0
    }

    /// Stamp the posed character into `mesh` under `world` (position + yaw),
    /// tinted. Called every frame per opponent, so it allocates nothing: the
    /// pose is six matrices on the stack and each part appends in place.
    pub fn append_posed(&self, mesh: &mut Mesh, world: Mat4, state: &AnimState, tint: Color) {
        let poses = self.pose(state);
        for (model, pose) in self.parts.iter().zip(poses) {
            model.append_to(mesh, world * pose, tint);
        }
    }

    /// Where a held weapon attaches in model space for this pose: a transform
    /// whose -Z points along the aim and whose origin sits in the right hand.
    pub fn right_hand(&self, state: &AnimState) -> Mat4 {
        let (poses, raise) = self.solve(state);
        // At rest the grip frame's -Z runs (nearly) down the hanging arm,
        // tipped by exactly the fixed part of the raise, so once the arm is
        // raised the gun follows only the aim and the recoil kick, not the
        // relaxed 85°.
        poses[Part::ArmRight as usize]
            * Mat4::from_translation(self.grip)
            * Mat4::from_rotation_x(-raise)
    }

    /// The pose, plus the gun arm's fixed raise the hand frame has to undo.
    fn solve(&self, state: &AnimState) -> ([Mat4; PART_COUNT], f32) {
        let death = state.death.clamp(0.0, 1.0);
        let alive = 1.0 - death;
        // Ease-out: the fall starts fast and settles, which reads as a
        // collapse rather than a slow tree-fall.
        let fall = 1.0 - (1.0 - death) * (1.0 - death);
        let speed = state.speed.clamp(0.0, 1.0) * alive;
        let recoil = state.recoil.clamp(0.0, 1.0) * alive;
        let pitch = state.aim_pitch * alive;
        let swing = state.walk_phase.sin() * speed;

        // Legs: opposite phase. The legs are rigid, so the hips drop by
        // whatever keeps the lowest corner of a swung sole on the floor
        // rather than floating the feet at full stride; that drop is the bob,
        // and it comes round twice a stride by itself. Early in a swing the
        // corner rolls *down* a centimetre or so, which is not worth lifting
        // the whole body for, hence the clamp.
        let leg = LEG_SWING * swing;
        let bob = (self.leg_length * leg.cos() + self.sole_half_depth * leg.sin().abs()
            - self.leg_length)
            .min(0.0);
        let breath = BREATH * self.height * (state.time * BREATH_RATE).sin() * alive;

        // The whole body: topple backward over the heels, then settle onto
        // the floor. +X rotation sends up towards +Z, which is backward.
        let body = Mat4::from_translation(vec3(0.0, bob + self.death_lift * fall, 0.0))
            * about(self.heel, Mat4::from_rotation_x(FALL * fall));
        let upper = body * Mat4::from_translation(vec3(0.0, breath, 0.0));

        // Arms flail on the way down and are still once it lands.
        let flail = FLAIL * (death * PI * 3.0).sin() * (1.0 - death);
        let arm_pitch = pitch.clamp(-ARM_PITCH_LIMIT, ARM_PITCH_LIMIT);
        let kick = RECOIL_KICK * recoil;
        let gun_raise = lerp(AIM_RAISE + arm_pitch + kick, DEATH_ARM, fall) + flail;
        let support_raise = lerp(
            SUPPORT_RAISE + arm_pitch - ARM_SWING * SUPPORT_SWING_SHARE * swing,
            DEATH_ARM,
            fall,
        ) - flail;
        // Turn in: the left arm sits at -X, so its hand must move towards +X.
        // A negative turn about Y does that to an arm pointing along -Z.
        let turn_in = -SUPPORT_TURN_IN * alive;
        let shove = Mat4::from_translation(vec3(0.0, 0.0, RECOIL_SHOVE * self.height * recoil));

        let head = pitch.clamp(-HEAD_PITCH_LIMIT, HEAD_PITCH_LIMIT);

        let j = |part: Part| self.joints[part as usize];
        let mut poses = [Mat4::IDENTITY; PART_COUNT];
        poses[Part::LegLeft as usize] = body * about(j(Part::LegLeft), Mat4::from_rotation_x(leg));
        poses[Part::LegRight as usize] =
            body * about(j(Part::LegRight), Mat4::from_rotation_x(-leg));
        poses[Part::Torso as usize] = upper;
        poses[Part::ArmRight as usize] =
            upper * shove * about(j(Part::ArmRight), Mat4::from_rotation_x(gun_raise));
        poses[Part::ArmLeft as usize] = upper
            * about(
                j(Part::ArmLeft),
                Mat4::from_rotation_y(turn_in) * Mat4::from_rotation_x(support_raise),
            );
        poses[Part::Head as usize] = upper * about(j(Part::Head), Mat4::from_rotation_x(head));
        // What the hand frame must undo is everything in the raise but the
        // aim itself: the relaxed 85° while alive, blending into the death
        // pose so the gun goes limp with the arm.
        (poses, gun_raise - arm_pitch - kick)
    }
}

/// `rotation` applied about `pivot` instead of the origin.
fn about(pivot: Vec3, rotation: Mat4) -> Mat4 {
    Mat4::from_translation(pivot) * rotation * Mat4::from_translation(-pivot)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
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

    /// Bounds of one posed part.
    fn posed_bounds(rig: &HumanoidRig, part: Part, state: &AnimState) -> (Vec3, Vec3) {
        let pose = rig.pose(state)[part as usize];
        rig.parts[part as usize].vertices.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), v| {
                let p = pose.transform_point3(v.position);
                (lo.min(p), hi.max(p))
            },
        )
    }

    fn whole_bounds(rig: &HumanoidRig, state: &AnimState) -> (Vec3, Vec3) {
        Part::ALL.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), part| {
                let (a, b) = posed_bounds(rig, *part, state);
                (lo.min(a), hi.max(b))
            },
        )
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
}
