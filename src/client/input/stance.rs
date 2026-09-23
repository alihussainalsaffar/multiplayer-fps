//! Crouch and prone: hold or toggle, and one button doing both by tap and
//! hold (the console convention: tap B to crouch, hold it to go prone).
//!
//! The output is the stance the player wants this frame; the game decides
//! whether there is room to take it.

use crate::game::Stance;

/// Holding longer than this on a tap-or-hold button means prone.
pub const HOLD_TIME: f32 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CrouchMode {
    /// The stance lasts while the button is held.
    #[default]
    Hold,
    /// A press switches it on, the next press off.
    Toggle,
}

impl CrouchMode {
    pub fn code(self) -> &'static str {
        match self {
            CrouchMode::Hold => "hold",
            CrouchMode::Toggle => "toggle",
        }
    }

    pub fn from_code(code: &str) -> Option<CrouchMode> {
        match code.trim().to_ascii_lowercase().as_str() {
            "hold" => Some(CrouchMode::Hold),
            "toggle" => Some(CrouchMode::Toggle),
            _ => None,
        }
    }
}

/// What the stance buttons of one device are doing this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StanceButtons {
    /// A button bound to crouch only.
    pub crouch: bool,
    /// A button bound to prone only.
    pub prone: bool,
    /// A button bound to both: tap crouches, hold goes prone.
    pub tap_hold: bool,
}

impl StanceButtons {
    pub fn any(self) -> bool {
        self.crouch || self.prone || self.tap_hold
    }
}

/// Turns one device's stance buttons into a wanted stance.
#[derive(Debug, Clone, Default)]
pub struct StanceResolver {
    /// The stance switched on in toggle mode.
    toggled: Stance,
    before: StanceButtons,
    /// Seconds the tap-or-hold button has been down, while it is.
    held_for: Option<f32>,
    /// The hold already fired for this press (so letting go is not a tap).
    hold_fired: bool,
}

impl StanceResolver {
    pub fn update(&mut self, buttons: StanceButtons, mode: CrouchMode, dt: f32) -> Stance {
        let pressed = |now: bool, before: bool| now && !before;
        let before = self.before;
        self.before = buttons;

        // Tap-or-hold timing, shared by both modes.
        let mut tapped = false;
        let mut hold_started = false;
        if buttons.tap_hold {
            let t = self.held_for.map_or(0.0, |t| t + dt);
            self.held_for = Some(t);
            if t >= HOLD_TIME && !self.hold_fired {
                self.hold_fired = true;
                hold_started = true;
            }
        } else {
            if self.held_for.is_some() && !self.hold_fired {
                tapped = true;
            }
            self.held_for = None;
            self.hold_fired = false;
        }

        match mode {
            CrouchMode::Hold => {
                let deep = self.hold_fired;
                if buttons.prone || (buttons.tap_hold && deep) {
                    Stance::Prone
                } else if buttons.crouch || buttons.tap_hold {
                    // In hold mode the shared button crouches at once and
                    // sinks to prone if kept down: no waiting for a release.
                    Stance::Crouch
                } else {
                    Stance::Stand
                }
            }
            CrouchMode::Toggle => {
                if pressed(buttons.crouch, before.crouch) {
                    self.toggled = if self.toggled == Stance::Crouch {
                        Stance::Stand
                    } else {
                        Stance::Crouch
                    };
                }
                if pressed(buttons.prone, before.prone) || hold_started {
                    self.toggled = if self.toggled == Stance::Prone {
                        Stance::Stand
                    } else {
                        Stance::Prone
                    };
                }
                if tapped {
                    // From prone a tap rises to a crouch, as on consoles.
                    self.toggled = match self.toggled {
                        Stance::Stand => Stance::Crouch,
                        Stance::Crouch => Stance::Stand,
                        Stance::Prone => Stance::Crouch,
                    };
                }
                self.toggled
            }
        }
    }

    /// Jumping rises one level out of a toggled stance.
    pub fn jumped(&mut self) {
        self.toggled = match self.toggled {
            Stance::Prone => Stance::Crouch,
            _ => Stance::Stand,
        };
    }

    /// Forget any toggled stance (death, another device took over).
    pub fn reset(&mut self) {
        self.toggled = Stance::Stand;
        self.held_for = None;
        self.hold_fired = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn run(r: &mut StanceResolver, b: StanceButtons, mode: CrouchMode, seconds: f32) -> Stance {
        let mut s = Stance::Stand;
        let frames = (seconds / DT).round().max(1.0) as usize;
        for _ in 0..frames {
            s = r.update(b, mode, DT);
        }
        s
    }

    const NONE: StanceButtons = StanceButtons {
        crouch: false,
        prone: false,
        tap_hold: false,
    };
    const SHARED: StanceButtons = StanceButtons {
        crouch: false,
        prone: false,
        tap_hold: true,
    };
    const CROUCH: StanceButtons = StanceButtons {
        crouch: true,
        prone: false,
        tap_hold: false,
    };

    #[test]
    fn a_tap_crouches_and_a_hold_goes_prone_in_toggle_mode() {
        let mut r = StanceResolver::default();
        // A short tap: nothing while it is down, crouch once it is let go.
        assert_eq!(run(&mut r, SHARED, CrouchMode::Toggle, 0.1), Stance::Stand);
        assert_eq!(run(&mut r, NONE, CrouchMode::Toggle, 0.1), Stance::Crouch);
        // Tap again: stand.
        run(&mut r, SHARED, CrouchMode::Toggle, 0.1);
        assert_eq!(run(&mut r, NONE, CrouchMode::Toggle, 0.1), Stance::Stand);

        // A hold goes prone the moment the hold time passes, before release.
        assert_eq!(run(&mut r, SHARED, CrouchMode::Toggle, HOLD_TIME - 0.05), Stance::Stand);
        assert_eq!(run(&mut r, SHARED, CrouchMode::Toggle, 0.1), Stance::Prone);
        // Letting go after a hold is not also a tap.
        assert_eq!(run(&mut r, NONE, CrouchMode::Toggle, 0.1), Stance::Prone);
        // From prone a tap rises to crouch; a hold from crouch goes prone
        // again, and a hold from prone stands all the way up.
        run(&mut r, SHARED, CrouchMode::Toggle, 0.1);
        assert_eq!(run(&mut r, NONE, CrouchMode::Toggle, 0.1), Stance::Crouch);
        run(&mut r, SHARED, CrouchMode::Toggle, 0.5);
        assert_eq!(run(&mut r, NONE, CrouchMode::Toggle, 0.1), Stance::Prone);
        run(&mut r, SHARED, CrouchMode::Toggle, 0.5);
        assert_eq!(run(&mut r, NONE, CrouchMode::Toggle, 0.1), Stance::Stand);
    }

    #[test]
    fn the_shared_button_in_hold_mode_crouches_at_once_then_sinks_to_prone() {
        let mut r = StanceResolver::default();
        assert_eq!(run(&mut r, SHARED, CrouchMode::Hold, 0.1), Stance::Crouch);
        assert_eq!(run(&mut r, SHARED, CrouchMode::Hold, HOLD_TIME), Stance::Prone);
        assert_eq!(run(&mut r, NONE, CrouchMode::Hold, DT), Stance::Stand);
    }

    #[test]
    fn hold_mode_lasts_while_held_and_toggle_mode_flips_per_press() {
        let mut hold = StanceResolver::default();
        assert_eq!(run(&mut hold, CROUCH, CrouchMode::Hold, 1.0), Stance::Crouch);
        assert_eq!(run(&mut hold, NONE, CrouchMode::Hold, DT), Stance::Stand);

        let mut toggle = StanceResolver::default();
        assert_eq!(run(&mut toggle, CROUCH, CrouchMode::Toggle, 1.0), Stance::Crouch);
        assert_eq!(run(&mut toggle, NONE, CrouchMode::Toggle, 1.0), Stance::Crouch, "stays after release");
        run(&mut toggle, CROUCH, CrouchMode::Toggle, DT);
        assert_eq!(run(&mut toggle, NONE, CrouchMode::Toggle, DT), Stance::Stand);

        // A dedicated prone button toggles prone, and prone wins over crouch.
        let prone = StanceButtons {
            prone: true,
            ..NONE
        };
        run(&mut toggle, CROUCH, CrouchMode::Toggle, DT);
        run(&mut toggle, NONE, CrouchMode::Toggle, DT);
        assert_eq!(run(&mut toggle, prone, CrouchMode::Toggle, DT), Stance::Prone);
        let both = StanceButtons {
            crouch: true,
            prone: true,
            tap_hold: false,
        };
        let mut held = StanceResolver::default();
        assert_eq!(run(&mut held, both, CrouchMode::Hold, DT), Stance::Prone);
    }

    #[test]
    fn jumping_rises_out_of_a_toggled_stance() {
        let mut r = StanceResolver::default();
        run(&mut r, CROUCH, CrouchMode::Toggle, DT);
        r.jumped();
        assert_eq!(run(&mut r, NONE, CrouchMode::Toggle, DT), Stance::Stand);
    }
}
