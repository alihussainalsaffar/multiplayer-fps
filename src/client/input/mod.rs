//! Keyboard, mouse and gamepad, turned into one `Intent` per frame.
//!
//! Everything downstream works on the intent rather than on raw keys, so the
//! bindings live in one place and chat typing can swallow the keyboard
//! without every other system having to know.
//!
//! * `actions`   - the bindable actions
//! * `bindings`  - the binding table, defaults, rebinding, settings lines
//! * `keyboard`  - keyboard and mouse inputs
//! * `gamepad`   - pads: state, hot-plug, vibration (gilrs or a stub)
//! * `stick`     - deadzone, response curve, turn boost
//! * `stance`    - crouch/prone hold, toggle, tap-or-hold
//! * `assist`    - aim assist for pads
//! * `config`    - gamepad preferences

pub mod actions;
pub mod assist;
pub mod bindings;
pub mod config;
pub mod gamepad;
pub mod side_buttons;
pub mod keyboard;
pub mod stance;
pub mod stick;

use macroquad::math::{vec2, Vec2};
use macroquad::prelude::*;

pub use actions::{Action, ALL_ACTIONS};
pub use assist::{aim_assist, Aim, Assist};
pub use bindings::{Bindings, Bound, Slot};
pub use config::{AimAssist, ButtonStyle, GamepadSettings};
pub use gamepad::{PadInput, PadStyle};
pub use keyboard::KeyInput;
pub use stance::CrouchMode;

use super::settings::Settings;
use super::state::{ClientState, FxEvent};
use crate::game::{Stance, Weapon};
use gamepad::{PadEdges, PadFrame, PadState};
use stance::{StanceButtons, StanceResolver};
use stick::{radial_deadzone, response_curve, TurnBoost, LOOK_PITCH_SPEED, LOOK_YAW_SPEED};

/// Turn speed for the arrow keys, radians per second.
const KEY_TURN_SPEED: f32 = 2.6;
/// Radians per unit of normalised mouse movement at sensitivity 1.
const MOUSE_SCALE: f32 = 2.6;
/// Grabbing the cursor warps it back to the centre, and each warp reports as
/// one huge delta. Real movement between two frames is tiny next to it, so
/// anything this large is the warp, not the player's hand.
const MOUSE_WARP_JUMP: f32 = 0.12;
/// Mouse movement below this is sensor noise, not a player switching device.
const MOUSE_WAKE: f32 = 0.004;
const MAX_CHAT: usize = 120;
/// Seconds between quick-chat messages, so a held D-pad cannot spam.
const QUICK_CHAT_COOLDOWN: f32 = 1.5;

#[derive(Debug, Clone, Default)]
pub struct Intent {
    /// -1..1 each; analog from a stick.
    pub forward: f32,
    pub strafe: f32,
    /// Radians to turn and to look up this frame.
    pub turn: f32,
    pub look_up: f32,
    /// This frame's trigger press (semi-automatic weapons fire on this).
    pub fire_pressed: bool,
    /// The trigger is held (automatic weapons keep firing on this).
    pub fire_held: bool,
    pub reload: bool,
    pub select: Option<Weapon>,
    /// +1 next weapon, -1 previous.
    pub cycle: i32,
    pub last_weapon: bool,
    pub show_scores: bool,
    /// A chat line the player just sent.
    pub chat: Option<String>,
    pub toggle_classic: bool,
    pub toggle_fps: bool,
    /// The pause input: the main loop decides what it means (release the
    /// mouse, open the menu).
    pub escape: bool,
    /// Jump pressed this frame.
    pub jump: bool,
    /// The stance wanted this frame, hold/toggle already resolved. Never both.
    pub crouch: bool,
    pub prone: bool,
    /// Throw pressed this frame.
    pub throw_grenade: bool,
    /// Aim down the sights this frame, hold or toggle already resolved.
    pub aim: bool,
    /// Hold breath to steady a scope (held).
    pub hold_breath: bool,
    /// Sprint held (crouching mid-sprint slides), and walk held (quiet).
    pub sprint: bool,
    pub walk: bool,
    /// Mount and melee pressed this frame. One button may do both (R3):
    /// then aiming at a mountable edge mounts, anything else strikes.
    pub mount: bool,
    pub melee: bool,
    /// A quick-chat preset chosen this frame (send it like `chat`).
    pub quick_chat: Option<String>,
    /// The look this frame came from a stick: aim assist and button prompts
    /// key off this.
    pub using_gamepad: bool,
}

/// Which kind of device the player used last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Device {
    #[default]
    KeyboardMouse,
    Gamepad,
}

/// The sticks this frame, raw and processed, for the tuning visualiser.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StickReadout {
    pub move_raw: Vec2,
    pub move_out: Vec2,
    pub look_raw: Vec2,
    pub look_out: Vec2,
    /// The turn-boost multiplier in effect.
    pub boost: f32,
}

/// Process a pad's sticks with the player's settings: which stick moves
/// (southpaw), the radial deadzone, and the curve on the look stick.
pub fn process_sticks(pad: &PadState, settings: &GamepadSettings) -> StickReadout {
    let (move_raw, look_raw) = if settings.southpaw {
        (pad.right, pad.left)
    } else {
        (pad.left, pad.right)
    };
    let move_out = radial_deadzone(move_raw, settings.deadzone_inner, settings.deadzone_outer);
    let look_out = response_curve(
        radial_deadzone(look_raw, settings.deadzone_inner, settings.deadzone_outer),
        settings.curve,
    );
    StickReadout {
        move_raw,
        move_out,
        look_raw,
        look_out,
        boost: 1.0,
    }
}

pub struct Input {
    mouse_grabbed: bool,
    device: Device,
    /// Copies of the settings this input was last read with, for `label`,
    /// `on_fx` and the aim assist, which are called without them.
    bindings: Bindings,
    pad_settings: GamepadSettings,
    pad_edges: PadEdges,
    key_stance: StanceResolver,
    pad_stance: StanceResolver,
    /// With toggle aiming: are the sights up?
    aim_toggled: bool,
    turn_boost: TurnBoost,
    quick_chat_wait: f32,
    sticks: StickReadout,
    /// The stick's share of this frame's turn and look-up, so the aim assist
    /// can scale it without touching mouse or key turning.
    pad_turn: f32,
    pad_look_up: f32,
    dt: f32,
}

impl Default for Input {
    fn default() -> Self {
        Input::new()
    }
}

impl Input {
    pub fn new() -> Input {
        Input {
            mouse_grabbed: false,
            device: Device::KeyboardMouse,
            bindings: Bindings::default(),
            pad_settings: GamepadSettings::default(),
            pad_edges: PadEdges::new(),
            key_stance: StanceResolver::default(),
            pad_stance: StanceResolver::default(),
            aim_toggled: false,
            turn_boost: TurnBoost::default(),
            quick_chat_wait: 0.0,
            sticks: StickReadout::default(),
            pad_turn: 0.0,
            pad_look_up: 0.0,
            dt: 0.0,
        }
    }

    pub fn grab_mouse(&mut self, grab: bool) {
        self.mouse_grabbed = grab;
        set_cursor_grab(grab);
        show_mouse(!grab);
    }

    pub fn mouse_grabbed(&self) -> bool {
        self.mouse_grabbed
    }

    /// The device the player touched last: prompts should name its buttons.
    pub fn last_device(&self) -> Device {
        self.device
    }

    /// The display name of what `action` is bound to on the device in use:
    /// "Space", "LMB", "A", "RT". "unbound" when nothing is.
    pub fn label(&self, action: Action) -> String {
        self.label_for(action, self.device)
    }

    pub fn label_for(&self, action: Action, device: Device) -> String {
        binding_label(&self.bindings, &self.pad_settings, action, device)
    }

    /// The sticks as last read, for a tuning display.
    pub fn sticks(&self) -> StickReadout {
        self.sticks
    }

    /// Drop any toggled crouch or prone (on death or respawn).
    /// A new life: no toggled crouch, prone or aim carried over.
    pub fn reset_stance(&mut self) {
        self.key_stance.reset();
        self.pad_stance.reset();
        self.aim_toggled = false;
    }

    /// Read this frame. `chat_input` is the open chat line, edited in place.
    pub fn read(&mut self, settings: &Settings, chat_input: &mut Option<String>, dt: f32) -> Intent {
        side_buttons::poll();
        if self.bindings != settings.bindings {
            self.bindings.clone_from(&settings.bindings);
        }
        if self.pad_settings != settings.gamepad {
            self.pad_settings.clone_from(&settings.gamepad);
        }
        self.dt = dt;
        self.pad_turn = 0.0;
        self.pad_look_up = 0.0;
        self.quick_chat_wait = (self.quick_chat_wait - dt).max(0.0);

        let (pad, _) = self.pad_edges.update(gamepad::poll(), gamepad::now());
        let wheel = mouse_wheel().1;
        let mouse_delta = if self.mouse_grabbed {
            mouse_delta_position()
        } else {
            Vec2::ZERO
        };
        // The warp filter: a jump this big is the cursor being re-centred.
        let mouse_delta = if mouse_delta.length() < MOUSE_WARP_JUMP {
            mouse_delta
        } else {
            Vec2::ZERO
        };
        let sticks = if pad.connected {
            process_sticks(&pad.now, &settings.gamepad)
        } else {
            StickReadout::default()
        };
        self.track_device(&pad, &sticks, mouse_delta, wheel);

        let ctx = Frame {
            bindings: &settings.bindings,
            pad,
            wheel,
            grabbed: self.mouse_grabbed,
        };
        let mut intent = Intent {
            show_scores: ctx.down(Action::Scoreboard),
            ..Default::default()
        };

        // While typing, the keyboard belongs to the chat line and nothing else.
        if let Some(line) = chat_input.as_mut() {
            while let Some(c) = get_char_pressed() {
                if !c.is_control() && line.chars().count() < MAX_CHAT {
                    line.push(c);
                }
            }
            if is_key_pressed(KeyCode::Backspace) {
                line.pop();
            }
            if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
                let text = line.trim().to_string();
                *chat_input = None;
                if !text.is_empty() {
                    intent.chat = Some(text);
                }
            } else if is_key_pressed(KeyCode::Escape) {
                *chat_input = None;
            }
            self.sticks = sticks;
            return intent;
        }

        if ctx.pressed(Action::Chat) {
            // Drain the key that opened the chat so it is not typed into it.
            while get_char_pressed().is_some() {}
            *chat_input = Some(String::new());
            return intent;
        }

        intent.escape = ctx.pressed(Action::Pause);
        if !self.mouse_grabbed && is_mouse_button_pressed(MouseButton::Left) && !intent.escape {
            // The click that recaptures the mouse is not also a shot.
            self.grab_mouse(true);
            return intent;
        }

        // Movement: keys and the move stick add up, each axis capped.
        let axis = |plus: Action, minus: Action| ctx.down(plus) as i32 as f32 - ctx.down(minus) as i32 as f32;
        intent.forward = (axis(Action::MoveForward, Action::MoveBack) + sticks.move_out.y).clamp(-1.0, 1.0);
        intent.strafe = (axis(Action::StrafeRight, Action::StrafeLeft) + sticks.move_out.x).clamp(-1.0, 1.0);
        intent.turn += axis(Action::TurnRight, Action::TurnLeft) * KEY_TURN_SPEED * dt;

        // Mouse look, as it always was.
        let scale = MOUSE_SCALE * settings.sensitivity;
        // mouse_delta_position is last minus current: moving right is
        // negative x, and that should turn right (increase yaw).
        intent.turn -= mouse_delta.x * scale;
        let up = mouse_delta.y * scale;
        intent.look_up += if settings.invert_y { -up } else { up };

        // Stick look: radians per second times dt, so it feels the same at
        // any frame rate.
        let pads = &settings.gamepad;
        let boost = self.turn_boost.update(sticks.look_out, dt, pads.turn_boost);
        let invert = if pads.invert_y { -1.0 } else { 1.0 };
        self.pad_turn = sticks.look_out.x * LOOK_YAW_SPEED * pads.look_x * boost * dt;
        self.pad_look_up = sticks.look_out.y * LOOK_PITCH_SPEED * pads.look_y * invert * dt;
        intent.turn += self.pad_turn;
        intent.look_up += self.pad_look_up;
        self.sticks = StickReadout { boost, ..sticks };
        intent.using_gamepad =
            sticks.look_out != Vec2::ZERO || (self.device == Device::Gamepad && mouse_delta == Vec2::ZERO);

        intent.fire_pressed = ctx.pressed(Action::Fire);
        intent.fire_held = ctx.down(Action::Fire);
        intent.reload = ctx.pressed(Action::Reload);
        intent.jump = ctx.pressed(Action::Jump);
        intent.throw_grenade = ctx.pressed(Action::ThrowGrenade);
        intent.hold_breath = ctx.down(Action::HoldBreath);
        intent.sprint = ctx.down(Action::Sprint);
        intent.mount = ctx.pressed(Action::Mount);
        intent.melee = ctx.pressed(Action::Melee);
        intent.walk = ctx.down(Action::Walk);
        intent.aim = if settings.aim_toggle {
            if ctx.pressed(Action::AimDownSights) {
                self.aim_toggled = !self.aim_toggled;
            }
            self.aim_toggled
        } else {
            ctx.down(Action::AimDownSights)
        };
        intent.last_weapon = ctx.pressed(Action::LastWeapon);
        for action in [Action::Weapon1, Action::Weapon2, Action::Weapon3, Action::Weapon4, Action::Weapon5] {
            if ctx.pressed(action) {
                intent.select = action.weapon();
            }
        }
        if ctx.pressed(Action::NextWeapon) {
            intent.cycle = 1;
        } else if ctx.pressed(Action::PrevWeapon) {
            intent.cycle = -1;
        }
        intent.toggle_classic = ctx.pressed(Action::ToggleVectorLook);
        intent.toggle_fps = ctx.pressed(Action::ToggleStats);

        for action in [Action::QuickChat1, Action::QuickChat2, Action::QuickChat3, Action::QuickChat4] {
            let Some(i) = action.quick_chat() else { continue };
            let text = settings.quick_chat[i].trim();
            if ctx.pressed(action) && self.quick_chat_wait <= 0.0 && !text.is_empty() {
                intent.quick_chat = Some(text.to_string());
                self.quick_chat_wait = QUICK_CHAT_COOLDOWN;
            }
        }

        let stance = self.stance(&ctx, settings, intent.jump, dt);
        intent.crouch = stance == Stance::Crouch;
        intent.prone = stance == Stance::Prone;
        intent
    }

    fn stance(&mut self, ctx: &Frame, settings: &Settings, jumped: bool, dt: f32) -> Stance {
        let b = ctx.bindings;
        let shared_keys = b.shared_stance_keys();
        let key_down = |a: Action| {
            b.keys(a)
                .into_iter()
                .flatten()
                .any(|k| !shared_keys.contains(&k) && k.down(ctx.wheel))
        };
        let keys = StanceButtons {
            crouch: key_down(Action::Crouch),
            prone: key_down(Action::Prone),
            tap_hold: shared_keys.iter().any(|k| k.down(ctx.wheel)),
        };
        let shared_pad = b.shared_stance_pad();
        let pad_down = |a: Action| b.pad(a).is_some_and(|p| Some(p) != shared_pad && ctx.pad.held(p));
        let pads = StanceButtons {
            crouch: pad_down(Action::Crouch),
            prone: pad_down(Action::Prone),
            tap_hold: shared_pad.is_some_and(|p| ctx.pad.held(p)),
        };
        // One device taking over drops the other's toggled stance, so a pad
        // toggle cannot be stuck on while playing with the keyboard.
        if keys.any() {
            self.pad_stance.reset();
        }
        if pads.any() {
            self.key_stance.reset();
        }
        if jumped {
            self.key_stance.jumped();
            self.pad_stance.jumped();
        }
        let k = self.key_stance.update(keys, settings.crouch_mode, dt);
        let p = self.pad_stance.update(pads, settings.gamepad.crouch_mode, dt);
        let rank = |s: Stance| s.code();
        if rank(p) > rank(k) {
            p
        } else {
            k
        }
    }

    fn track_device(&mut self, pad: &PadFrame, sticks: &StickReadout, mouse_delta: Vec2, wheel: f32) {
        let keyboard = !get_keys_pressed().is_empty()
            || [MouseButton::Left, MouseButton::Right, MouseButton::Middle]
                .into_iter()
                .any(is_mouse_button_pressed)
            || wheel != 0.0
            || mouse_delta.length() > MOUSE_WAKE;
        let gamepad = pad.any_pressed() || sticks.move_out != Vec2::ZERO || sticks.look_out != Vec2::ZERO;
        if gamepad && !keyboard {
            self.device = Device::Gamepad;
        } else if keyboard && !gamepad {
            self.device = Device::KeyboardMouse;
        }
    }

    /// Scale this frame's stick look by the aim assist and add its pull.
    /// Does nothing for mouse aim or with the assist off. Call right after
    /// `read`, before the intent is applied.
    pub fn apply_aim_assist(&self, intent: &mut Intent, state: &ClientState) {
        if !intent.using_gamepad || self.pad_settings.aim_assist == AimAssist::Off {
            return;
        }
        let invert = if self.pad_settings.invert_y { -1.0 } else { 1.0 };
        let aim = Aim {
            yaw: state.me.yaw,
            pitch: state.me.pitch,
            // In look terms: up is toward positive pitch whatever the invert.
            look: vec2(self.sticks.look_out.x, self.sticks.look_out.y * invert),
            moving: self.sticks.move_out.length(),
            gamepad: true,
            dt: self.dt,
        };
        let assist = aim_assist(state, &aim, self.pad_settings.aim_assist);
        intent.turn += self.pad_turn * (assist.turn_scale - 1.0) + assist.extra_turn;
        intent.look_up += self.pad_look_up * (assist.turn_scale - 1.0) + assist.extra_pitch;
    }

    /// Rumble for what just happened: a light kick on our own shots (by
    /// weapon), more for being hurt, a hard short thump for a blast nearby.
    /// Only while the pad is the device in use, and only if enabled.
    pub fn on_fx(&mut self, event: &FxEvent, state: &ClientState) {
        let settings = &self.pad_settings;
        if !settings.vibration || settings.vibration_strength <= 0.0 || self.device != Device::Gamepad {
            return;
        }
        if let Some((strong, weak, ms)) = rumble_for(event, state) {
            let k = settings.vibration_strength;
            gamepad::rumble(strong * k, weak * k, ms);
        }
    }
}

/// (strong motor, weak motor, milliseconds) for an event, before strength.
pub fn rumble_for(event: &FxEvent, state: &ClientState) -> Option<(f32, f32, u32)> {
    match event {
        FxEvent::Shot { shot, mine: true } => Some(match shot.weapon {
            Weapon::Pistol => (0.10, 0.35, 60),
            Weapon::Smg => (0.05, 0.28, 45),
            Weapon::Shotgun => (0.55, 0.60, 120),
            Weapon::Railgun => (0.45, 0.80, 160),
            Weapon::Rocket => (0.70, 0.40, 180),
        }),
        FxEvent::Hurt { damage, .. } => {
            let k = (*damage as f32 / 60.0).clamp(0.25, 1.0);
            Some((0.35 + 0.5 * k, 0.4 * k, 120 + (120.0 * k) as u32))
        }
        FxEvent::Explosion { pos } => {
            let distance = vec2(pos.x - state.me.x, pos.z - state.me.y).length();
            const FELT_WITHIN: f32 = 6.0;
            (distance < FELT_WITHIN).then(|| {
                let k = 1.0 - distance / FELT_WITHIN;
                (0.4 + 0.6 * k, 0.3 * k, 160 + (90.0 * k) as u32)
            })
        }
        FxEvent::Kill { victim, .. } if *victim == state.my_id => Some((1.0, 0.5, 300)),
        _ => None,
    }
}

/// What `action` is bound to on `device`, for prompts.
pub fn binding_label(bindings: &Bindings, pad: &GamepadSettings, action: Action, device: Device) -> String {
    match device {
        Device::KeyboardMouse => bindings
            .keys(action)
            .into_iter()
            .flatten()
            .next()
            .map_or_else(|| "unbound".to_string(), KeyInput::label),
        Device::Gamepad => {
            let style = pad.button_style.resolve(gamepad::active_name().as_deref());
            if let Some(role) = action.stick() {
                let left = (role == actions::StickRole::Move) != pad.southpaw;
                return if left { "Left stick" } else { "Right stick" }.to_string();
            }
            bindings
                .pad(action)
                .map_or_else(|| "unbound".to_string(), |p| p.label(style).to_string())
        }
    }
}

/// Binding queries for one frame.
struct Frame<'a> {
    bindings: &'a Bindings,
    pad: PadFrame,
    wheel: f32,
    grabbed: bool,
}

impl Frame<'_> {
    /// Mouse and keyboard fire only count with the mouse captured: the click
    /// that recaptures it is not a shot.
    fn keys_live(&self, action: Action) -> bool {
        action != Action::Fire || self.grabbed
    }

    fn down(&self, action: Action) -> bool {
        (self.keys_live(action) && self.bindings.keys(action).into_iter().flatten().any(|k| k.down(self.wheel)))
            || self.bindings.pad(action).is_some_and(|p| self.pad.held(p))
    }

    fn pressed(&self, action: Action) -> bool {
        (self.keys_live(action) && self.bindings.keys(action).into_iter().flatten().any(|k| k.pressed(self.wheel)))
            || self.bindings.pad(action).is_some_and(|p| self.pad.pressed(p))
    }
}

/// The next owned weapon after `current` in `direction` (+1 or -1), wrapping.
pub fn cycle_weapon(current: Weapon, owned: u8, direction: i32) -> Option<Weapon> {
    let start = current.index() as i32;
    (1..=5)
        .map(|step| (start + step * direction.signum()).rem_euclid(5) as u8)
        .filter_map(Weapon::from_index)
        .find(|w| owned & w.bit() != 0 && *w != current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{GameMode, Map};
    use crate::protocol::Shot;
    use macroquad::math::vec3;

    #[test]
    fn cycling_skips_weapons_we_do_not_have_and_wraps() {
        let owned = Weapon::Pistol.bit() | Weapon::Shotgun.bit() | Weapon::Rocket.bit();
        assert_eq!(cycle_weapon(Weapon::Pistol, owned, 1), Some(Weapon::Shotgun));
        assert_eq!(cycle_weapon(Weapon::Shotgun, owned, 1), Some(Weapon::Rocket));
        assert_eq!(cycle_weapon(Weapon::Rocket, owned, 1), Some(Weapon::Pistol));
        assert_eq!(cycle_weapon(Weapon::Pistol, owned, -1), Some(Weapon::Rocket));
    }

    #[test]
    fn cycling_with_one_weapon_goes_nowhere() {
        assert_eq!(cycle_weapon(Weapon::Pistol, Weapon::Pistol.bit(), 1), None);
    }

    #[test]
    fn southpaw_swaps_the_sticks_and_both_get_the_deadzone() {
        // A resting left stick that drifts a little, a right stick pushed right.
        let pad = PadState {
            left: vec2(0.05, 0.03),
            right: vec2(0.9, 0.0),
            ..Default::default()
        };
        let normal = process_sticks(&pad, &GamepadSettings::default());
        assert_eq!(normal.move_out, Vec2::ZERO, "drift inside the deadzone is gone");
        assert!(normal.look_out.x > 0.0 && normal.look_out.x < 0.95, "curved: {:?}", normal.look_out);
        assert_eq!(normal.look_out.y, 0.0);
        let southpaw = process_sticks(
            &pad,
            &GamepadSettings {
                southpaw: true,
                ..Default::default()
            },
        );
        assert_eq!(southpaw.move_raw, pad.right);
        assert_eq!(southpaw.look_raw, pad.left);
        assert!(southpaw.move_out.x > 0.9, "moving is linear: {:?}", southpaw.move_out);
        assert_eq!(southpaw.look_out, Vec2::ZERO);
    }

    #[test]
    fn labels_name_the_binding_for_the_device() {
        let b = Bindings::default();
        let g = GamepadSettings {
            button_style: ButtonStyle::Xbox,
            ..Default::default()
        };
        assert_eq!(binding_label(&b, &g, Action::Reload, Device::KeyboardMouse), "R");
        assert_eq!(binding_label(&b, &g, Action::Reload, Device::Gamepad), "X");
        assert_eq!(binding_label(&b, &g, Action::Fire, Device::KeyboardMouse), "LMB");
        assert_eq!(binding_label(&b, &g, Action::Fire, Device::Gamepad), "RT");
        assert_eq!(binding_label(&b, &g, Action::Jump, Device::KeyboardMouse), "Space");
        assert_eq!(binding_label(&b, &g, Action::MoveForward, Device::Gamepad), "Left stick");
        let ps = GamepadSettings {
            button_style: ButtonStyle::PlayStation,
            southpaw: true,
            ..Default::default()
        };
        assert_eq!(binding_label(&b, &ps, Action::Jump, Device::Gamepad), "Cross");
        assert_eq!(binding_label(&b, &ps, Action::TurnLeft, Device::Gamepad), "Left stick");
        assert_eq!(binding_label(&b, &ps, Action::Weapon1, Device::Gamepad), "unbound");
    }

    #[test]
    fn rumble_scales_with_the_event() {
        let state = ClientState::new(1, GameMode::Deathmatch, Map::generated(1));
        let shot = |weapon| FxEvent::Shot {
            shot: Shot {
                shooter: 1,
                weapon,
                seed: 0,
                origin: (0.0, 0.0, 0.0),
                yaw: 0.0,
                pitch: 0.0,
                aimed: false,
                mounted: false,
            },
            mine: true,
        };
        let smg = rumble_for(&shot(Weapon::Smg), &state).unwrap();
        let rail = rumble_for(&shot(Weapon::Railgun), &state).unwrap();
        assert!(rail.0 + rail.1 > smg.0 + smg.1);
        let mut theirs = shot(Weapon::Rocket);
        if let FxEvent::Shot { mine, .. } = &mut theirs {
            *mine = false;
        }
        assert_eq!(rumble_for(&theirs, &state), None, "others' shots do not shake our pad");
        let small = rumble_for(&FxEvent::Hurt { from: None, damage: 10 }, &state).unwrap();
        let big = rumble_for(&FxEvent::Hurt { from: None, damage: 80 }, &state).unwrap();
        assert!(big.0 > small.0 && big.2 > small.2);
        let me = vec3(state.me.x, 0.5, state.me.y);
        let near = rumble_for(&FxEvent::Explosion { pos: me }, &state).unwrap();
        assert!(near.0 >= 0.9);
        let far = FxEvent::Explosion {
            pos: me + vec3(30.0, 0.0, 0.0),
        };
        assert_eq!(rumble_for(&far, &state), None);
    }
}
