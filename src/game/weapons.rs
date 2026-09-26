//! The weapon table and the shot geometry every weapon shares.
//!
//! Stats live in one table so balancing is a one-line change and the server,
//! the bots and the HUD all read the same numbers.

use macroquad::math::{vec3, Vec3};

use super::rng::Rng;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weapon {
    Pistol,
    Smg,
    Shotgun,
    Railgun,
    Rocket,
}

/// In slot order: key 1 is the pistol, key 5 the rocket launcher.
pub const ALL_WEAPONS: [Weapon; 5] = [
    Weapon::Pistol,
    Weapon::Smg,
    Weapon::Shotgun,
    Weapon::Railgun,
    Weapon::Rocket,
];

pub struct WeaponSpec {
    pub name: &'static str,
    /// Damage per pellet, or per direct hit for the rocket.
    pub damage: i32,
    pub pellets: u32,
    /// Half-angle of the cone pellets land in, radians.
    pub spread: f32,
    /// Seconds between shots.
    pub interval: f32,
    pub range: f32,
    pub magazine: u32,
    /// Most spare ammo a player can carry. Ignored when `infinite_reserve`.
    pub reserve_max: u32,
    /// Spare ammo a player gets when they pick the weapon up.
    pub reserve_pickup: u32,
    /// The sidearm never runs dry, so nobody is ever left with nothing to fire.
    pub infinite_reserve: bool,
    pub reload_time: f32,
    pub headshot_multiplier: f32,
    /// Railgun slugs carry on through everyone in the line of fire.
    pub pierce: bool,
    /// Rockets are real projectiles that fly and explode, not instant traces.
    pub projectile_speed: f32,
    pub splash_radius: f32,
    pub splash_damage: i32,
    /// How much of its own splash the shooter takes.
    pub self_damage: f32,
    /// Aiming down the sights: how much the view zooms (field of view is
    /// divided by this), how long it takes to bring the sights up, what
    /// share of the hip-fire spread is left once aimed, and what share of
    /// the walking speed. A scoped weapon shows a scope instead of its sights.
    pub ads_zoom: f32,
    pub ads_time: f32,
    pub ads_spread: f32,
    pub ads_move: f32,
    pub scoped: bool,
}

impl Weapon {
    pub fn spec(self) -> &'static WeaponSpec {
        match self {
            Weapon::Pistol => &PISTOL,
            Weapon::Smg => &SMG,
            Weapon::Shotgun => &SHOTGUN,
            Weapon::Railgun => &RAILGUN,
            Weapon::Rocket => &ROCKET,
        }
    }

    /// 0..=4, used on the wire and as a bit index in the "owned" mask.
    pub fn index(self) -> u8 {
        match self {
            Weapon::Pistol => 0,
            Weapon::Smg => 1,
            Weapon::Shotgun => 2,
            Weapon::Railgun => 3,
            Weapon::Rocket => 4,
        }
    }

    pub fn from_index(index: u8) -> Option<Weapon> {
        ALL_WEAPONS.get(index as usize).copied()
    }

    /// The number key that selects it.
    pub fn slot(self) -> u8 {
        self.index() + 1
    }

    /// Readable short name, used in maps and pickups on the wire.
    pub fn code(self) -> &'static str {
        match self {
            Weapon::Pistol => "pistol",
            Weapon::Smg => "smg",
            Weapon::Shotgun => "shotgun",
            Weapon::Railgun => "railgun",
            Weapon::Rocket => "rocket",
        }
    }

    pub fn from_code(code: &str) -> Option<Weapon> {
        ALL_WEAPONS.iter().copied().find(|w| w.code() == code)
    }

    pub fn is_projectile(self) -> bool {
        self.spec().projectile_speed > 0.0
    }

    pub fn bit(self) -> u8 {
        1 << self.index()
    }
}

const PISTOL: WeaponSpec = WeaponSpec {
    name: "Pistol",
    damage: 22,
    pellets: 1,
    spread: 0.008,
    interval: 0.28,
    range: 40.0,
    magazine: 12,
    reserve_max: 0,
    reserve_pickup: 0,
    infinite_reserve: true,
    reload_time: 1.1,
    headshot_multiplier: 2.0,
    pierce: false,
    projectile_speed: 0.0,
    splash_radius: 0.0,
    splash_damage: 0,
    self_damage: 0.0,
    ads_zoom: 1.3,
    ads_time: 0.15,
    ads_spread: 0.4,
    ads_move: 0.8,
    scoped: false,
};

const SMG: WeaponSpec = WeaponSpec {
    name: "SMG",
    damage: 10,
    pellets: 1,
    spread: 0.04,
    interval: 0.085,
    range: 28.0,
    magazine: 30,
    reserve_max: 180,
    reserve_pickup: 60,
    infinite_reserve: false,
    reload_time: 1.5,
    headshot_multiplier: 1.5,
    pierce: false,
    projectile_speed: 0.0,
    splash_radius: 0.0,
    splash_damage: 0,
    self_damage: 0.0,
    ads_zoom: 1.35,
    ads_time: 0.18,
    ads_spread: 0.35,
    ads_move: 0.75,
    scoped: false,
};

const SHOTGUN: WeaponSpec = WeaponSpec {
    name: "Shotgun",
    damage: 8,
    pellets: 10,
    spread: 0.11,
    interval: 0.8,
    range: 14.0,
    magazine: 6,
    reserve_max: 36,
    reserve_pickup: 12,
    infinite_reserve: false,
    reload_time: 1.9,
    headshot_multiplier: 1.25,
    pierce: false,
    projectile_speed: 0.0,
    splash_radius: 0.0,
    splash_damage: 0,
    self_damage: 0.0,
    ads_zoom: 1.2,
    ads_time: 0.2,
    ads_spread: 0.7,
    ads_move: 0.75,
    scoped: false,
};

const RAILGUN: WeaponSpec = WeaponSpec {
    name: "Railgun",
    damage: 80,
    pellets: 1,
    spread: 0.0,
    interval: 1.3,
    range: 80.0,
    magazine: 4,
    reserve_max: 20,
    reserve_pickup: 8,
    infinite_reserve: false,
    reload_time: 2.1,
    headshot_multiplier: 1.5,
    pierce: true,
    projectile_speed: 0.0,
    splash_radius: 0.0,
    splash_damage: 0,
    self_damage: 0.0,
    ads_zoom: 3.0,
    ads_time: 0.3,
    ads_spread: 1.0,
    ads_move: 0.55,
    scoped: true,
};

const ROCKET: WeaponSpec = WeaponSpec {
    name: "Rocket Launcher",
    damage: 90,
    pellets: 1,
    spread: 0.0,
    interval: 0.9,
    range: 60.0,
    magazine: 4,
    reserve_max: 20,
    reserve_pickup: 8,
    infinite_reserve: false,
    reload_time: 2.0,
    headshot_multiplier: 1.0,
    pierce: false,
    projectile_speed: 11.0,
    splash_radius: 1.9,
    splash_damage: 75,
    self_damage: 0.5,
    ads_zoom: 1.25,
    ads_time: 0.25,
    ads_spread: 1.0,
    ads_move: 0.7,
    scoped: false,
};

/// Unit vector for a yaw/pitch aim. Yaw turns in the ground plane with the
/// maze's x on world X and the maze's y on world Z; pitch is up positive.
pub fn aim_dir(yaw: f32, pitch: f32) -> Vec3 {
    let (sin_yaw, cos_yaw) = yaw.sin_cos();
    let (sin_pitch, cos_pitch) = pitch.sin_cos();
    vec3(cos_yaw * cos_pitch, sin_pitch, sin_yaw * cos_pitch)
}

/// The direction of every pellet in one shot.
///
/// Deterministic in `seed` and `aimed` (fired with the sights fully up,
/// which tightens the cone): the server resolves damage with it and each
/// client draws the same pattern of tracers from it.
pub fn pellet_directions(weapon: Weapon, yaw: f32, pitch: f32, seed: u64, aimed: bool) -> Vec<Vec3> {
    pellets_held(weapon, yaw, pitch, seed, aimed, false)
}

/// `pellet_directions` for a shot fired aimed and braced on a mount, which
/// tightens the aimed cone further (MOUNT_SPREAD).
pub fn pellets_held(weapon: Weapon, yaw: f32, pitch: f32, seed: u64, aimed: bool, mounted: bool) -> Vec<Vec3> {
    let spec = weapon.spec();
    let dir = aim_dir(yaw, pitch);
    let hold = match (aimed, mounted) {
        (true, true) => spec.ads_spread * super::mount::MOUNT_SPREAD,
        (true, false) => spec.ads_spread,
        _ => 1.0,
    };
    let spread = spec.spread * hold;
    if spread <= 0.0 {
        return vec![dir; spec.pellets as usize];
    }

    // An orthonormal frame around the aim, so the cone is the same shape
    // whether the shot is level or pitched steeply.
    let right = dir.cross(Vec3::Y).normalize_or_zero();
    let right = if right == Vec3::ZERO { Vec3::X } else { right };
    let up = right.cross(dir).normalize();

    let mut rng = Rng::new(seed);
    (0..spec.pellets)
        .map(|_| {
            // sqrt spreads pellets evenly over the disc instead of bunching
            // them in the middle.
            let radius = spread * rng.next_f32().sqrt();
            let around = rng.range(0.0, std::f32::consts::TAU);
            let offset = radius.tan();
            (dir + right * offset * around.cos() + up * offset * around.sin()).normalize()
        })
        .collect()
}

/// Splash damage from an explosion at `distance` from the target, falling
/// off linearly to nothing at the edge of the blast.
pub fn splash_damage(spec: &WeaponSpec, distance: f32) -> i32 {
    if spec.splash_radius <= 0.0 || distance >= spec.splash_radius {
        return 0;
    }
    let falloff = 1.0 - distance / spec.splash_radius;
    (spec.splash_damage as f32 * falloff).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_codes_and_slots_round_trip() {
        for (position, weapon) in ALL_WEAPONS.iter().enumerate() {
            assert_eq!(weapon.index() as usize, position);
            assert_eq!(Weapon::from_index(weapon.index()), Some(*weapon));
            assert_eq!(Weapon::from_code(weapon.code()), Some(*weapon));
            assert_eq!(weapon.slot() as usize, position + 1);
        }
        assert_eq!(Weapon::from_index(9), None);
        assert_eq!(Weapon::from_code("bfg"), None);
    }

    #[test]
    fn aim_dir_follows_yaw_and_pitch() {
        assert!((aim_dir(0.0, 0.0) - Vec3::X).length() < 1e-6);
        assert!((aim_dir(std::f32::consts::FRAC_PI_2, 0.0) - Vec3::Z).length() < 1e-6);
        let up = aim_dir(0.0, 0.5);
        assert!(up.y > 0.4 && (up.length() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_same_seed_gives_the_same_pellets() {
        let a = pellet_directions(Weapon::Shotgun, 0.3, 0.1, 99, false);
        let b = pellet_directions(Weapon::Shotgun, 0.3, 0.1, 99, false);
        assert_eq!(a, b);
        assert_eq!(a.len(), 10);
        let c = pellet_directions(Weapon::Shotgun, 0.3, 0.1, 100, false);
        assert_ne!(a, c);
    }

    #[test]
    fn pellets_stay_inside_the_cone() {
        let aim = aim_dir(1.0, -0.2);
        let spread = Weapon::Shotgun.spec().spread;
        for seed in 0..50 {
            for pellet in pellet_directions(Weapon::Shotgun, 1.0, -0.2, seed, false) {
                let angle = aim.dot(pellet).clamp(-1.0, 1.0).acos();
                assert!(angle <= spread + 1e-4, "pellet {angle} outside {spread}");
                assert!((pellet.length() - 1.0).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn a_zero_spread_weapon_shoots_straight() {
        let dirs = pellet_directions(Weapon::Railgun, 0.7, 0.2, 5, false);
        assert_eq!(dirs.len(), 1);
        assert!((dirs[0] - aim_dir(0.7, 0.2)).length() < 1e-6);
    }

    #[test]
    fn pellets_do_not_bunch_on_a_vertical_shot() {
        // Straight up, the aim is parallel to Y and the cross product used to
        // build the frame collapses; the fallback axis must still work.
        let dirs = pellet_directions(Weapon::Smg, 0.0, std::f32::consts::FRAC_PI_2, 3, false);
        assert!(dirs.iter().all(|d| d.is_finite()));
    }

    #[test]
    fn splash_falls_off_to_nothing_at_the_edge() {
        let spec = Weapon::Rocket.spec();
        assert_eq!(splash_damage(spec, 0.0), spec.splash_damage);
        let half = splash_damage(spec, spec.splash_radius / 2.0);
        assert!(half > 0 && half < spec.splash_damage);
        assert_eq!(splash_damage(spec, spec.splash_radius), 0);
        assert_eq!(splash_damage(Weapon::Pistol.spec(), 0.0), 0);
    }

    #[test]
    fn only_the_rocket_is_a_projectile_and_only_the_pistol_is_bottomless() {
        for weapon in ALL_WEAPONS {
            assert_eq!(weapon.is_projectile(), weapon == Weapon::Rocket);
            assert_eq!(weapon.spec().infinite_reserve, weapon == Weapon::Pistol);
            assert!(weapon.spec().interval > 0.0 && weapon.spec().magazine > 0);
        }
    }

    #[test]
    fn aimed_shots_land_in_a_tighter_cone() {
        let widest = |aimed: bool| {
            pellet_directions(Weapon::Shotgun, 0.0, 0.0, 99, aimed)
                .iter()
                .map(|d| d.angle_between(aim_dir(0.0, 0.0)))
                .fold(0.0f32, f32::max)
        };
        let spec = Weapon::Shotgun.spec();
        assert!(widest(true) <= spec.spread * spec.ads_spread + 1e-4);
        assert!(widest(true) < widest(false));
        // Every weapon zooms and takes a moment to aim.
        for weapon in ALL_WEAPONS {
            let spec = weapon.spec();
            assert!(spec.ads_zoom > 1.0 && spec.ads_time > 0.0 && spec.ads_move <= 1.0, "{weapon:?}");
        }
    }
}
