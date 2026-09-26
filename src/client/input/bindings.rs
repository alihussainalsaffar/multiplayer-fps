//! The binding table: two keyboard/mouse inputs and one gamepad input per
//! action, the defaults, rebinding with conflict resolution, and the
//! settings-file lines (`bind.jump = Space, MouseMiddle`, `pad.jump = South`).

use macroquad::prelude::KeyCode;

use super::actions::{Action, ACTION_COUNT, ALL_ACTIONS};
use super::gamepad::{PadInput, PadStyle};
use super::keyboard::{KeyInput, Mouse};

/// A cell of the controls table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    Primary,
    Secondary,
    Pad,
}

impl Slot {
    pub fn title(self) -> &'static str {
        match self {
            Slot::Primary => "primary",
            Slot::Secondary => "secondary",
            Slot::Pad => "gamepad",
        }
    }

    fn key_index(self) -> Option<usize> {
        match self {
            Slot::Primary => Some(0),
            Slot::Secondary => Some(1),
            Slot::Pad => None,
        }
    }
}

/// Something bound in a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bound {
    Key(KeyInput),
    Pad(PadInput),
}

impl Bound {
    pub fn label(self, style: PadStyle) -> String {
        match self {
            Bound::Key(k) => k.label(),
            Bound::Pad(p) => p.label(style).to_string(),
        }
    }
}

/// What a rebind did to the rest of the table, for the notice under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Displaced {
    /// The input was on `action`/`slot`, which now holds `took` (the target
    /// cell's old input) instead.
    Swapped {
        action: Action,
        slot: Slot,
        took: Bound,
    },
    /// The input was on `action`/`slot`, which is now empty.
    Cleared { action: Action, slot: Slot },
    /// Crouch and prone now share the input: tap for one, hold for the other.
    SharedStance,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bindings {
    keys: [[Option<KeyInput>; 2]; ACTION_COUNT],
    pad: [Option<PadInput>; ACTION_COUNT],
}

impl Default for Bindings {
    fn default() -> Self {
        Bindings {
            keys: default_keys(),
            pad: default_pad(),
        }
    }
}

fn default_keys() -> [[Option<KeyInput>; 2]; ACTION_COUNT] {
    use Action::*;
    use KeyCode as K;
    let key = |k: KeyCode| Some(KeyInput::Key(k));
    let mut table = [[None; 2]; ACTION_COUNT];
    let mut set = |a: Action, first: Option<KeyInput>, second: Option<KeyInput>| table[a.index()] = [first, second];
    set(MoveForward, key(K::W), key(K::Up));
    set(MoveBack, key(K::S), key(K::Down));
    set(StrafeLeft, key(K::A), None);
    set(StrafeRight, key(K::D), None);
    set(TurnLeft, key(K::Left), None);
    set(TurnRight, key(K::Right), None);
    set(Jump, key(K::Space), None);
    set(Crouch, key(K::C), key(K::LeftControl));
    set(Prone, key(K::Z), None);
    set(Sprint, key(K::LeftShift), None);
    set(Walk, key(K::LeftAlt), None);
    set(Fire, Some(KeyInput::Mouse(Mouse::Left)), None);
    set(AimDownSights, Some(KeyInput::Mouse(Mouse::Right)), None);
    set(HoldBreath, key(K::LeftShift), None);
    // Mount on the thumb button, as many players set it in Call of Duty;
    // melee on V, the long-standing PC default.
    set(Mount, Some(KeyInput::Mouse(Mouse::Back)), key(K::X));
    set(Melee, key(K::V), Some(KeyInput::Mouse(Mouse::Forward)));
    set(Reload, key(K::R), None);
    set(ThrowGrenade, key(K::G), Some(KeyInput::Mouse(Mouse::Middle)));
    set(Weapon1, key(K::Key1), None);
    set(Weapon2, key(K::Key2), None);
    set(Weapon3, key(K::Key3), None);
    set(Weapon4, key(K::Key4), None);
    set(Weapon5, key(K::Key5), None);
    // Wheel down is "next", as the game always had it.
    set(NextWeapon, Some(KeyInput::WheelDown), None);
    set(PrevWeapon, Some(KeyInput::WheelUp), None);
    set(LastWeapon, key(K::Q), None);
    set(Scoreboard, key(K::Tab), None);
    set(Chat, key(K::T), key(K::Enter));
    set(QuickChat1, key(K::F5), None);
    set(QuickChat2, key(K::F6), None);
    set(QuickChat3, key(K::F7), None);
    set(QuickChat4, key(K::F8), None);
    set(Pause, Some(PAUSE_KEY), None);
    set(ToggleVectorLook, key(K::F1), None);
    set(ToggleStats, key(K::F3), None);
    table
}

fn default_pad() -> [Option<PadInput>; ACTION_COUNT] {
    use Action::*;
    use PadInput as P;
    let mut table = [None; ACTION_COUNT];
    for (action, input) in [
        (Jump, P::South),
        // Both on B: tap to crouch, hold to go prone.
        (Crouch, P::East),
        (Prone, P::East),
        // The modern shooter layout: aim on the left trigger, fire on the
        // right, grenade on the right bumper, weapon swap on Y.
        (Fire, P::RightTrigger),
        (AimDownSights, P::LeftTrigger),
        // Clicking the left stick, as in most shooters: sprint, and hold
        // breath while scoped (the same button, as in most shooters too).
        (Sprint, P::LeftStick),
        (HoldBreath, P::LeftStick),
        // Call of Duty's layout: R3 strikes, and mounts while aiming at an
        // edge that can take it.
        (Melee, P::RightStick),
        (Mount, P::RightStick),
        (ThrowGrenade, P::RightBumper),
        (Reload, P::West),
        (NextWeapon, P::North),
        (PrevWeapon, P::LeftBumper),
        (QuickChat1, P::DPadUp),
        (QuickChat2, P::DPadRight),
        (QuickChat3, P::DPadDown),
        (QuickChat4, P::DPadLeft),
        (Pause, P::Start),
        (Scoreboard, P::Back),
    ] {
        table[action.index()] = Some(input);
    }
    table
}

/// Escape always opens the menu: it is fixed as the pause key so a player can
/// never rebind themselves out of the menus.
pub const PAUSE_KEY: KeyInput = KeyInput::Key(KeyCode::Escape);

/// Pairs of actions that may share one input instead of conflicting:
/// crouch and prone (tap for crouch, hold for prone), and sprint and hold
/// breath (nobody sprints with a scope up, so the key means the one that
/// makes sense at the time).
fn stance_pair(a: Action, b: Action) -> bool {
    matches!(
        (a, b),
        (Action::Crouch, Action::Prone)
            | (Action::Prone, Action::Crouch)
            | (Action::Sprint, Action::HoldBreath)
            | (Action::HoldBreath, Action::Sprint)
            | (Action::Mount, Action::Melee)
            | (Action::Melee, Action::Mount)
    )
}

impl Bindings {
    pub fn keys(&self, action: Action) -> [Option<KeyInput>; 2] {
        self.keys[action.index()]
    }

    pub fn pad(&self, action: Action) -> Option<PadInput> {
        self.pad[action.index()]
    }

    pub fn get(&self, action: Action, slot: Slot) -> Option<Bound> {
        match slot.key_index() {
            Some(i) => self.keys[action.index()][i].map(Bound::Key),
            None => self.pad[action.index()].map(Bound::Pad),
        }
    }

    /// Cells the player cannot change: the fixed Escape, and the pad cells
    /// of actions a stick drives.
    pub fn editable(action: Action, slot: Slot) -> bool {
        match slot {
            Slot::Primary => action != Action::Pause,
            Slot::Secondary => true,
            Slot::Pad => action.stick().is_none(),
        }
    }

    fn set(&mut self, action: Action, slot: Slot, value: Option<Bound>) {
        match (slot.key_index(), value) {
            (Some(i), Some(Bound::Key(k))) => self.keys[action.index()][i] = Some(k),
            (Some(i), None) => self.keys[action.index()][i] = None,
            (None, Some(Bound::Pad(p))) => self.pad[action.index()] = Some(p),
            (None, None) => self.pad[action.index()] = None,
            // A key in a pad cell or the reverse: `rebind` refuses those.
            _ => {}
        }
    }

    /// Every cell holding `input`, of the same kind (keyboard or pad).
    fn cells_with(&self, input: Bound) -> Vec<(Action, Slot)> {
        let slots: &[Slot] = match input {
            Bound::Key(_) => &[Slot::Primary, Slot::Secondary],
            Bound::Pad(_) => &[Slot::Pad],
        };
        ALL_ACTIONS
            .iter()
            .flat_map(|a| slots.iter().map(move |s| (*a, *s)))
            .filter(|(a, s)| self.get(*a, *s) == Some(input))
            .collect()
    }

    /// Put `input` in a cell (None clears it). If another cell already had
    /// it, that cell takes this cell's old input (a swap), or is cleared when
    /// there was none, so an input never ends up doing two jobs by accident.
    pub fn rebind(&mut self, action: Action, slot: Slot, input: Option<Bound>) -> Vec<Displaced> {
        let kind_fits = match input {
            Some(Bound::Key(_)) => slot != Slot::Pad,
            Some(Bound::Pad(_)) => slot == Slot::Pad,
            None => true,
        };
        if !kind_fits || !Bindings::editable(action, slot) {
            return Vec::new();
        }
        let old = self.get(action, slot);
        if old == input {
            return Vec::new();
        }
        let mut displaced = Vec::new();
        if let Some(new) = input {
            let others: Vec<(Action, Slot)> = self
                .cells_with(new)
                .into_iter()
                .filter(|cell| *cell != (action, slot))
                .collect();
            let mut swap = old;
            for (other, other_slot) in others {
                if stance_pair(action, other) {
                    displaced.push(Displaced::SharedStance);
                    continue;
                }
                match swap.take().filter(|_| Bindings::editable(other, other_slot)) {
                    Some(took) => {
                        self.set(other, other_slot, Some(took));
                        displaced.push(Displaced::Swapped {
                            action: other,
                            slot: other_slot,
                            took,
                        });
                    }
                    None => {
                        self.set(other, other_slot, None);
                        displaced.push(Displaced::Cleared {
                            action: other,
                            slot: other_slot,
                        });
                    }
                }
            }
        }
        self.set(action, slot, input);
        displaced
    }

    pub fn reset_keyboard(&mut self) {
        self.keys = default_keys();
    }

    pub fn reset_pad(&mut self) {
        self.pad = default_pad();
    }

    /// Pairs of cells sharing an input (possible only through a hand-edited
    /// file). The crouch/prone pair is allowed and not listed.
    pub fn conflicts(&self) -> Vec<((Action, Slot), (Action, Slot))> {
        let mut cells: Vec<(Action, Slot, Bound)> = Vec::new();
        for action in ALL_ACTIONS {
            for slot in [Slot::Primary, Slot::Secondary, Slot::Pad] {
                if let Some(b) = self.get(action, slot) {
                    cells.push((action, slot, b));
                }
            }
        }
        let mut out = Vec::new();
        for (i, a) in cells.iter().enumerate() {
            for b in &cells[i + 1..] {
                if a.2 == b.2 && !stance_pair(a.0, b.0) {
                    out.push(((a.0, a.1), (b.0, b.1)));
                }
            }
        }
        out
    }

    /// True when crouch and prone share this device's input, so it works by
    /// tap and hold. Keyboard inputs shared are returned too.
    pub fn shared_stance_keys(&self) -> Vec<KeyInput> {
        let prone = self.keys(Action::Prone);
        self.keys(Action::Crouch)
            .into_iter()
            .flatten()
            .filter(|k| prone.contains(&Some(*k)))
            .collect()
    }

    pub fn shared_stance_pad(&self) -> Option<PadInput> {
        self.pad(Action::Crouch).filter(|p| self.pad(Action::Prone) == Some(*p))
    }

    /// One settings line. Returns false when the key is not a binding.
    /// Invalid parts fall back to that cell's default.
    pub fn parse_line(&mut self, key: &str, value: &str) -> bool {
        if let Some(name) = key.strip_prefix("bind.") {
            let Some(action) = Action::from_key(name) else {
                return true;
            };
            let defaults = default_keys()[action.index()];
            let mut parts = value.split(',').map(str::trim);
            let mut row = [None; 2];
            for (i, cell) in row.iter_mut().enumerate() {
                *cell = match parts.next() {
                    None | Some("") | Some("-") | Some("none") => None,
                    Some(text) => KeyInput::parse(text).or(defaults[i]),
                };
            }
            if action == Action::Pause {
                row[0] = Some(PAUSE_KEY);
            }
            self.keys[action.index()] = row;
            return true;
        }
        if let Some(name) = key.strip_prefix("pad.") {
            let Some(action) = Action::from_key(name) else {
                return true;
            };
            if action.stick().is_some() {
                return true;
            }
            self.pad[action.index()] = match value.trim() {
                "" | "-" | "none" => None,
                text => PadInput::parse(text).or(default_pad()[action.index()]),
            };
            return true;
        }
        false
    }

    /// The binding lines of the settings file, every action spelled out so
    /// the file doubles as a reference.
    pub fn write_text(&self, out: &mut String) {
        let name = |k: Option<KeyInput>| k.map_or("none".to_string(), |k| k.config_name());
        for action in ALL_ACTIONS {
            let [a, b] = self.keys(action);
            out.push_str(&format!("bind.{} = {}, {}\n", action.key(), name(a), name(b)));
        }
        for action in ALL_ACTIONS.iter().filter(|a| a.stick().is_none()) {
            let pad = self.pad(*action).map_or("none", |p| p.config_name());
            out.push_str(&format!("pad.{} = {}\n", action.key(), pad));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Actions a pad does not get by default: slots are reached by cycling
    /// (Y and LB, so "last weapon" has no button of its own), a stick
    /// pushed part way already walks, chat needs a keyboard, and the display
    /// toggles are PC conveniences.
    const KEYBOARD_ONLY: [Action; 10] = [
        Action::LastWeapon,
        Action::Walk,
        Action::Weapon1,
        Action::Weapon2,
        Action::Weapon3,
        Action::Weapon4,
        Action::Weapon5,
        Action::Chat,
        Action::ToggleVectorLook,
        Action::ToggleStats,
    ];

    #[test]
    fn defaults_cover_every_action() {
        let b = Bindings::default();
        for action in ALL_ACTIONS {
            assert!(b.keys(action)[0].is_some(), "{action:?} has no key");
            let pad_covered = b.pad(action).is_some() || action.stick().is_some();
            assert!(pad_covered || KEYBOARD_ONLY.contains(&action), "{action:?} has no pad input");
        }
    }

    #[test]
    fn defaults_have_no_conflicts_and_b_is_tap_crouch_hold_prone() {
        let b = Bindings::default();
        assert_eq!(b.conflicts(), Vec::new());
        assert_eq!(b.shared_stance_pad(), Some(PadInput::East));
        assert!(b.shared_stance_keys().is_empty(), "separate keys on the keyboard");
        assert_eq!(b.keys(Action::Jump)[0], Some(KeyInput::Key(KeyCode::Space)));
        assert_eq!(b.keys(Action::Fire)[0], Some(KeyInput::Mouse(Mouse::Left)));
    }

    #[test]
    fn binding_text_round_trips() {
        let mut b = Bindings::default();
        b.rebind(Action::Jump, Slot::Secondary, Some(Bound::Key(KeyInput::Mouse(Mouse::Right))));
        b.rebind(Action::Reload, Slot::Pad, Some(Bound::Pad(PadInput::RightStick)));
        b.rebind(Action::Prone, Slot::Pad, None);
        b.rebind(Action::StrafeLeft, Slot::Secondary, Some(Bound::Key(KeyInput::Key(KeyCode::Kp4))));
        let mut text = String::new();
        b.write_text(&mut text);
        let mut back = Bindings::default();
        for line in text.lines() {
            let (k, v) = line.split_once('=').unwrap();
            assert!(back.parse_line(k.trim(), v.trim()), "{line}");
        }
        assert_eq!(back, b);
    }

    #[test]
    fn bad_binding_lines_fall_back_per_cell() {
        let mut b = Bindings::default();
        b.parse_line("bind.jump", "Banana, MouseRight");
        assert_eq!(b.keys(Action::Jump), [Some(KeyInput::Key(KeyCode::Space)), Some(KeyInput::Mouse(Mouse::Right))]);
        b.parse_line("pad.fire", "NotAButton");
        assert_eq!(b.pad(Action::Fire), Some(PadInput::RightTrigger));
        b.parse_line("bind.pause", "F10, F11");
        assert_eq!(b.keys(Action::Pause)[0], Some(PAUSE_KEY), "Escape stays");
        b.parse_line("pad.move_forward", "South");
        assert_eq!(b.pad(Action::MoveForward), None, "sticks are not rebound per direction");
        assert!(b.parse_line("bind.no_such_action", "X"), "ours, ignored");
        assert!(!b.parse_line("fov", "90"), "not ours");
        b.parse_line("pad.reload", "none");
        assert_eq!(b.pad(Action::Reload), None);
    }

    #[test]
    fn rebinding_a_used_input_swaps_it_with_the_old_one() {
        let mut b = Bindings::default();
        // Put R (reload) on jump: reload takes Space, jump's old key.
        let moved = b.rebind(Action::Jump, Slot::Primary, Some(Bound::Key(KeyInput::Key(KeyCode::R))));
        assert_eq!(b.keys(Action::Jump)[0], Some(KeyInput::Key(KeyCode::R)));
        assert_eq!(b.keys(Action::Reload)[0], Some(KeyInput::Key(KeyCode::Space)));
        assert_eq!(
            moved,
            vec![Displaced::Swapped {
                action: Action::Reload,
                slot: Slot::Primary,
                took: Bound::Key(KeyInput::Key(KeyCode::Space)),
            }]
        );
        assert!(b.conflicts().is_empty());

        // The same on the pad: A onto reload, reload's X goes to jump.
        b.rebind(Action::Reload, Slot::Pad, Some(Bound::Pad(PadInput::South)));
        assert_eq!(b.pad(Action::Reload), Some(PadInput::South));
        assert_eq!(b.pad(Action::Jump), Some(PadInput::West));
    }

    #[test]
    fn rebinding_into_an_empty_cell_clears_the_other_one() {
        let mut b = Bindings::default();
        let moved = b.rebind(Action::Jump, Slot::Secondary, Some(Bound::Key(KeyInput::Key(KeyCode::G))));
        assert_eq!(b.keys(Action::ThrowGrenade)[0], None);
        assert_eq!(
            moved,
            vec![Displaced::Cleared {
                action: Action::ThrowGrenade,
                slot: Slot::Primary
            }]
        );
        assert!(b.conflicts().is_empty());
        // Moving a key between an action's own two cells swaps them.
        b.rebind(Action::MoveForward, Slot::Primary, Some(Bound::Key(KeyInput::Key(KeyCode::Up))));
        assert_eq!(b.keys(Action::MoveForward), [Some(KeyInput::Key(KeyCode::Up)), Some(KeyInput::Key(KeyCode::W))]);
    }

    #[test]
    fn crouch_and_prone_may_share_without_conflict_and_fixed_cells_stay() {
        let mut b = Bindings::default();
        let moved = b.rebind(Action::Prone, Slot::Primary, Some(Bound::Key(KeyInput::Key(KeyCode::C))));
        assert_eq!(moved, vec![Displaced::SharedStance]);
        assert_eq!(b.keys(Action::Crouch)[0], Some(KeyInput::Key(KeyCode::C)));
        assert_eq!(b.shared_stance_keys(), vec![KeyInput::Key(KeyCode::C)]);
        assert!(b.conflicts().is_empty());

        assert!(b.rebind(Action::Pause, Slot::Primary, None).is_empty());
        assert_eq!(b.keys(Action::Pause)[0], Some(PAUSE_KEY));
        b.rebind(Action::MoveForward, Slot::Pad, Some(Bound::Pad(PadInput::South)));
        assert_eq!(b.pad(Action::MoveForward), None);
        // A key cannot go in a pad cell.
        b.rebind(Action::Fire, Slot::Pad, Some(Bound::Key(KeyInput::Key(KeyCode::F))));
        assert_eq!(b.pad(Action::Fire), Some(PadInput::RightTrigger));
    }

    #[test]
    fn resets_are_per_device() {
        let mut b = Bindings::default();
        b.rebind(Action::Jump, Slot::Primary, Some(Bound::Key(KeyInput::Key(KeyCode::J))));
        b.rebind(Action::Jump, Slot::Pad, Some(Bound::Pad(PadInput::LeftStick)));
        b.reset_keyboard();
        assert_eq!(b.keys(Action::Jump)[0], Some(KeyInput::Key(KeyCode::Space)));
        assert_eq!(b.pad(Action::Jump), Some(PadInput::LeftStick), "pad untouched");
        b.reset_pad();
        assert_eq!(b, Bindings::default());
    }
}
