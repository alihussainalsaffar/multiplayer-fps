//! Every game action a player can bind, and what the menus need to know
//! about each one.
//!
//! The game never asks "is W down?", only "is MoveForward down?", so a
//! rebind is a change to one table and nothing else.

use crate::game::Weapon;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    MoveForward,
    MoveBack,
    StrafeLeft,
    StrafeRight,
    TurnLeft,
    TurnRight,
    Jump,
    Crouch,
    Prone,
    Sprint,
    Walk,
    Fire,
    AimDownSights,
    Mount,
    Melee,
    HoldBreath,
    Reload,
    ThrowGrenade,
    Weapon1,
    Weapon2,
    Weapon3,
    Weapon4,
    Weapon5,
    NextWeapon,
    PrevWeapon,
    LastWeapon,
    Scoreboard,
    Chat,
    QuickChat1,
    QuickChat2,
    QuickChat3,
    QuickChat4,
    Pause,
    ToggleVectorLook,
    ToggleStats,
}

pub const ACTION_COUNT: usize = 35;

/// In menu order. `Action as usize` indexes this table.
pub const ALL_ACTIONS: [Action; ACTION_COUNT] = [
    Action::MoveForward,
    Action::MoveBack,
    Action::StrafeLeft,
    Action::StrafeRight,
    Action::TurnLeft,
    Action::TurnRight,
    Action::Jump,
    Action::Crouch,
    Action::Prone,
    Action::Sprint,
    Action::Walk,
    Action::Fire,
    Action::AimDownSights,
    Action::Mount,
    Action::Melee,
    Action::HoldBreath,
    Action::Reload,
    Action::ThrowGrenade,
    Action::Weapon1,
    Action::Weapon2,
    Action::Weapon3,
    Action::Weapon4,
    Action::Weapon5,
    Action::NextWeapon,
    Action::PrevWeapon,
    Action::LastWeapon,
    Action::Scoreboard,
    Action::Chat,
    Action::QuickChat1,
    Action::QuickChat2,
    Action::QuickChat3,
    Action::QuickChat4,
    Action::Pause,
    Action::ToggleVectorLook,
    Action::ToggleStats,
];

/// Headings the controls table groups actions under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Movement,
    Combat,
    Weapons,
    Communication,
    Interface,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::Movement => "MOVEMENT",
            Group::Combat => "COMBAT",
            Group::Weapons => "WEAPONS",
            Group::Communication => "COMMUNICATION",
            Group::Interface => "INTERFACE",
        }
    }
}

/// Which stick drives an action on a gamepad, for the actions a stick
/// handles instead of a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StickRole {
    Move,
    Look,
}

impl Action {
    pub fn index(self) -> usize {
        self as usize
    }

    /// The name in the settings file: `bind.<key>` and `pad.<key>`.
    pub fn key(self) -> &'static str {
        match self {
            Action::MoveForward => "move_forward",
            Action::MoveBack => "move_back",
            Action::StrafeLeft => "strafe_left",
            Action::StrafeRight => "strafe_right",
            Action::TurnLeft => "turn_left",
            Action::TurnRight => "turn_right",
            Action::Jump => "jump",
            Action::Crouch => "crouch",
            Action::Prone => "prone",
            Action::Sprint => "sprint",
            Action::Walk => "walk",
            Action::Fire => "fire",
            Action::AimDownSights => "aim",
            Action::Mount => "mount",
            Action::Melee => "melee",
            Action::HoldBreath => "hold_breath",
            Action::Reload => "reload",
            Action::ThrowGrenade => "grenade",
            Action::Weapon1 => "weapon_1",
            Action::Weapon2 => "weapon_2",
            Action::Weapon3 => "weapon_3",
            Action::Weapon4 => "weapon_4",
            Action::Weapon5 => "weapon_5",
            Action::NextWeapon => "next_weapon",
            Action::PrevWeapon => "prev_weapon",
            Action::LastWeapon => "last_weapon",
            Action::Scoreboard => "scoreboard",
            Action::Chat => "chat",
            Action::QuickChat1 => "quick_chat_1",
            Action::QuickChat2 => "quick_chat_2",
            Action::QuickChat3 => "quick_chat_3",
            Action::QuickChat4 => "quick_chat_4",
            Action::Pause => "pause",
            Action::ToggleVectorLook => "vector_look",
            Action::ToggleStats => "stats",
        }
    }

    pub fn from_key(key: &str) -> Option<Action> {
        ALL_ACTIONS.iter().copied().find(|a| a.key() == key)
    }

    /// What the controls table calls it.
    pub fn title(self) -> &'static str {
        match self {
            Action::MoveForward => "Move forward",
            Action::MoveBack => "Move back",
            Action::StrafeLeft => "Strafe left",
            Action::StrafeRight => "Strafe right",
            Action::TurnLeft => "Turn left",
            Action::TurnRight => "Turn right",
            Action::Jump => "Jump",
            Action::Crouch => "Crouch",
            Action::Prone => "Go prone",
            Action::Sprint => "Sprint (crouch to slide)",
            Action::Walk => "Walk quietly",
            Action::Fire => "Fire",
            Action::AimDownSights => "Aim down sights",
            Action::Mount => "Mount on a wall edge (aimed)",
            Action::Melee => "Melee",
            Action::HoldBreath => "Hold breath (scoped)",
            Action::Reload => "Reload",
            Action::ThrowGrenade => "Throw grenade",
            Action::Weapon1 => "Pistol",
            Action::Weapon2 => "SMG",
            Action::Weapon3 => "Shotgun",
            Action::Weapon4 => "Railgun",
            Action::Weapon5 => "Rocket launcher",
            Action::NextWeapon => "Next weapon",
            Action::PrevWeapon => "Previous weapon",
            Action::LastWeapon => "Last weapon",
            Action::Scoreboard => "Scoreboard (hold)",
            Action::Chat => "Chat",
            Action::QuickChat1 => "Quick chat 1",
            Action::QuickChat2 => "Quick chat 2",
            Action::QuickChat3 => "Quick chat 3",
            Action::QuickChat4 => "Quick chat 4",
            Action::Pause => "Menu / pause",
            Action::ToggleVectorLook => "1974 vector look",
            Action::ToggleStats => "FPS and ping",
        }
    }

    pub fn group(self) -> Group {
        use Action::*;
        match self {
            MoveForward | MoveBack | StrafeLeft | StrafeRight | TurnLeft | TurnRight | Jump | Crouch | Prone | Sprint
            | Walk => {
                Group::Movement
            }
            Fire | AimDownSights | Mount | Melee | HoldBreath | Reload | ThrowGrenade => Group::Combat,
            Weapon1 | Weapon2 | Weapon3 | Weapon4 | Weapon5 | NextWeapon | PrevWeapon | LastWeapon => Group::Weapons,
            Chat | QuickChat1 | QuickChat2 | QuickChat3 | QuickChat4 => Group::Communication,
            Scoreboard | Pause | ToggleVectorLook | ToggleStats => Group::Interface,
        }
    }

    /// Actions a gamepad does with a stick rather than a button. Their pad
    /// cell is not rebindable: the sticks are configured as a whole (swap).
    pub fn stick(self) -> Option<StickRole> {
        match self {
            Action::MoveForward | Action::MoveBack | Action::StrafeLeft | Action::StrafeRight => Some(StickRole::Move),
            Action::TurnLeft | Action::TurnRight => Some(StickRole::Look),
            _ => None,
        }
    }

    /// The weapon a slot action selects.
    pub fn weapon(self) -> Option<Weapon> {
        match self {
            Action::Weapon1 => Some(Weapon::Pistol),
            Action::Weapon2 => Some(Weapon::Smg),
            Action::Weapon3 => Some(Weapon::Shotgun),
            Action::Weapon4 => Some(Weapon::Railgun),
            Action::Weapon5 => Some(Weapon::Rocket),
            _ => None,
        }
    }

    /// 0..4 for the quick-chat presets.
    pub fn quick_chat(self) -> Option<usize> {
        match self {
            Action::QuickChat1 => Some(0),
            Action::QuickChat2 => Some(1),
            Action::QuickChat3 => Some(2),
            Action::QuickChat4 => Some(3),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_indexed_by_the_enum_and_keys_are_unique() {
        for (i, action) in ALL_ACTIONS.iter().enumerate() {
            assert_eq!(action.index(), i);
            assert_eq!(Action::from_key(action.key()), Some(*action));
        }
        let mut keys: Vec<&str> = ALL_ACTIONS.iter().map(|a| a.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), ACTION_COUNT);
    }
}
