use super::*;
use crate::game::projectile::{GRENADES_MAX, GRENADES_START};
use crate::game::{PickupKind, MAX_ARMOR, MAX_HEALTH, OVERHEAL_HEALTH};

/// One player in a room with a single pickup of `kind` at cell (4, 1).
fn with_pickup(kind: PickupKind) -> (World, u32) {
    let map = arena_with(vec![PickupSpot { kind, cell: (4, 1) }]);
    let mut w = World::new(map, config(GameMode::Deathmatch));
    let id = join(&mut w, 1, "picker", 0.0);
    place(&mut w, id, 2.5, 4.5);
    (w, id)
}

fn step_on(w: &mut World, id: u32, now: f64) -> Vec<Outgoing> {
    place(w, id, 4.5, 1.5);
    run(w, now, now + STEP)
}

fn available(w: &mut World, now: f64) -> bool {
    w.snapshot(now).pickups[0]
}

#[test]
fn health_is_left_alone_at_full_health_and_taken_when_hurt() {
    let (mut w, id) = with_pickup(PickupKind::Health);
    step_on(&mut w, id, 1.0);
    assert!(available(&mut w, 1.1), "useless at full health");
    assert_eq!(health(&w, id), MAX_HEALTH);

    w.players.get_mut(&id).unwrap().health = 50;
    step_on(&mut w, id, 1.1);
    assert_eq!(health(&w, id), 75);
    assert!(!available(&mut w, 1.2));
    assert!(events(&mut w, 1.2)
        .iter()
        .any(|e| matches!(e, Event::Pickup { player, spot: 0 } if *player == id)));

    // Hurt again, but it is gone until its respawn time is up.
    w.players.get_mut(&id).unwrap().health = 50;
    let back = 1.1 + STEP + PickupKind::Health.respawn_time() as f64;
    run(&mut w, 1.2, back - 0.1);
    assert!(!available(&mut w, back - 0.1));
    assert_eq!(health(&w, id), 50);
    run(&mut w, back - 0.1, back + 0.1);
    assert_eq!(health(&w, id), 75, "taken again the moment it came back");
}

#[test]
fn a_pickup_just_out_of_reach_stays_put() {
    let (mut w, id) = with_pickup(PickupKind::Health);
    w.players.get_mut(&id).unwrap().health = 50;
    place(&mut w, id, 5.3, 1.5);
    run(&mut w, 1.0, 1.1);
    assert!(available(&mut w, 1.1));
}

#[test]
fn health_never_goes_past_the_maximum_but_mega_health_overheals_then_drains() {
    let (mut w, id) = with_pickup(PickupKind::Health);
    w.players.get_mut(&id).unwrap().health = 90;
    step_on(&mut w, id, 1.0);
    assert_eq!(health(&w, id), MAX_HEALTH);

    let (mut w, id) = with_pickup(PickupKind::MegaHealth);
    step_on(&mut w, id, 1.0);
    assert_eq!(health(&w, id), MAX_HEALTH + 50);
    place(&mut w, id, 2.5, 4.5);
    run(&mut w, 1.0 + STEP, 11.5 + STEP);
    assert_eq!(health(&w, id), MAX_HEALTH + 40, "one point a second");
    w.players.get_mut(&id).unwrap().health = OVERHEAL_HEALTH;
    step_on(&mut w, id, 60.0);
    assert_eq!(
        health(&w, id),
        OVERHEAL_HEALTH,
        "mega health is useless at the cap"
    );
}

#[test]
fn armour_is_taken_below_the_maximum_only() {
    let (mut w, id) = with_pickup(PickupKind::Armor);
    w.players.get_mut(&id).unwrap().armor = MAX_ARMOR;
    step_on(&mut w, id, 1.0);
    assert!(available(&mut w, 1.1));
    w.players.get_mut(&id).unwrap().armor = 70;
    step_on(&mut w, id, 1.1);
    assert_eq!(w.players[&id].armor, MAX_ARMOR);
    assert!(!available(&mut w, 1.2));
}

#[test]
fn a_new_weapon_comes_loaded_and_a_known_one_gives_ammo() {
    let (mut w, id) = with_pickup(PickupKind::Weapon(Weapon::Railgun));
    step_on(&mut w, id, 1.0);
    let spec = Weapon::Railgun.spec();
    let slot = *w.players[&id].slot(Weapon::Railgun);
    assert!(slot.owned);
    assert_eq!(
        (slot.mag, slot.reserve),
        (spec.magazine, spec.reserve_pickup)
    );
    assert_eq!(w.players[&id].weapon, Weapon::Smg, "no forced switch");

    // Back after its respawn time: now it only tops up the reserve.
    let back = 1.0 + STEP + PickupKind::Weapon(Weapon::Railgun).respawn_time() as f64;
    run(&mut w, 1.0 + STEP, back + 0.1);
    let slot = *w.players[&id].slot(Weapon::Railgun);
    assert_eq!(
        slot.reserve,
        (spec.reserve_pickup * 2).min(spec.reserve_max)
    );
}

#[test]
fn ammo_is_taken_only_when_some_weapon_has_room() {
    let (mut w, id) = with_pickup(PickupKind::Ammo);
    let smg = Weapon::Smg.spec();
    let player = w.players.get_mut(&id).unwrap();
    player.slot_mut(Weapon::Smg).reserve = smg.reserve_max;
    player.grenades = GRENADES_MAX;
    step_on(&mut w, id, 1.0);
    assert!(
        available(&mut w, 1.1),
        "the bottomless pistol never needs ammo"
    );

    w.players
        .get_mut(&id)
        .unwrap()
        .slot_mut(Weapon::Smg)
        .reserve = 10;
    step_on(&mut w, id, 1.1);
    assert_eq!(
        w.players[&id].slot(Weapon::Smg).reserve,
        10 + smg.reserve_pickup
    );
    assert!(!available(&mut w, 1.2));
}

#[test]
fn an_ammo_box_carries_a_grenade_up_to_the_most_a_player_can_hold() {
    let (mut w, id) = with_pickup(PickupKind::Ammo);
    assert_eq!(w.players[&id].grenades, GRENADES_START);
    // Every gun is full: the grenade alone makes the box worth taking.
    let smg = Weapon::Smg.spec();
    w.players
        .get_mut(&id)
        .unwrap()
        .slot_mut(Weapon::Smg)
        .reserve = smg.reserve_max;
    step_on(&mut w, id, 1.0);
    assert!(!available(&mut w, 1.1));
    assert_eq!(w.players[&id].grenades, GRENADES_START + 1);

    // Topped up one at a time, never past the cap.
    let mut t = 1.1;
    for _ in 0..(GRENADES_MAX + 2) {
        t += PickupKind::Ammo.respawn_time() as f64 + 0.1;
        w.players
            .get_mut(&id)
            .unwrap()
            .slot_mut(Weapon::Smg)
            .reserve = 0;
        step_on(&mut w, id, t);
    }
    assert_eq!(w.players[&id].grenades, GRENADES_MAX);
}
