//! Gamepads: what can be bound, the state of the pad in use, hot-plugging
//! and vibration.
//!
//! One hub per thread (macroquad runs everything on the main thread) owns the
//! gilrs context, so the game, the menus and the preview all see the same
//! pads without opening the OS device twice. Every reader keeps its own
//! `PadEdges` to turn that shared state into "pressed this frame".
//!
//! gilrs exists on Windows (XInput), macOS, and on Linux only with the
//! `gamepad-linux` feature; everywhere else a stub reports no pads, so a
//! plain build always compiles and runs.

use std::cell::RefCell;

use macroquad::math::Vec2;

/// One gamepad input, named after the Xbox layout's positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PadInput {
    South,
    East,
    West,
    North,
    LeftBumper,
    RightBumper,
    LeftTrigger,
    RightTrigger,
    Start,
    Back,
    LeftStick,
    RightStick,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
    LeftStickUp,
    LeftStickDown,
    LeftStickLeft,
    LeftStickRight,
    RightStickUp,
    RightStickDown,
    RightStickLeft,
    RightStickRight,
}

/// The digital-or-trigger inputs, stored as values in `PadState::buttons`.
pub const BUTTON_COUNT: usize = 16;

pub const ALL_PAD_INPUTS: [PadInput; 24] = {
    use PadInput::*;
    [
        South, East, West, North, LeftBumper, RightBumper, LeftTrigger, RightTrigger, Start, Back, LeftStick,
        RightStick, DPadUp, DPadDown, DPadLeft, DPadRight, LeftStickUp, LeftStickDown, LeftStickLeft,
        LeftStickRight, RightStickUp, RightStickDown, RightStickLeft, RightStickRight,
    ]
};

/// Which face-button names to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadStyle {
    Xbox,
    PlayStation,
}

/// A button counts as held past this. Triggers are analog; half-way is the
/// natural "pulled" point and matches what players expect from RT-to-fire.
pub const PRESS_THRESHOLD: f32 = 0.5;
/// A stick direction bound as a button needs a firm push, so resting drift
/// or a diagonal never triggers it.
pub const STICK_PRESS_THRESHOLD: f32 = 0.75;

impl PadInput {
    pub fn config_name(self) -> &'static str {
        use PadInput::*;
        match self {
            South => "South",
            East => "East",
            West => "West",
            North => "North",
            LeftBumper => "LB",
            RightBumper => "RB",
            LeftTrigger => "LT",
            RightTrigger => "RT",
            Start => "Start",
            Back => "Back",
            LeftStick => "LS",
            RightStick => "RS",
            DPadUp => "DPadUp",
            DPadDown => "DPadDown",
            DPadLeft => "DPadLeft",
            DPadRight => "DPadRight",
            LeftStickUp => "LeftStickUp",
            LeftStickDown => "LeftStickDown",
            LeftStickLeft => "LeftStickLeft",
            LeftStickRight => "LeftStickRight",
            RightStickUp => "RightStickUp",
            RightStickDown => "RightStickDown",
            RightStickLeft => "RightStickLeft",
            RightStickRight => "RightStickRight",
        }
    }

    /// Reads a settings-file name; the Xbox and PlayStation names work too.
    pub fn parse(text: &str) -> Option<PadInput> {
        use PadInput::*;
        let lower = text.trim().to_ascii_lowercase().replace([' ', '_', '-'], "");
        let alias = match lower.as_str() {
            "a" | "cross" => Some(South),
            "b" | "circle" => Some(East),
            "x" | "square" => Some(West),
            "y" | "triangle" => Some(North),
            "l1" | "leftbumper" => Some(LeftBumper),
            "r1" | "rightbumper" => Some(RightBumper),
            "l2" | "lefttrigger" => Some(LeftTrigger),
            "r2" | "righttrigger" => Some(RightTrigger),
            "menu" | "options" => Some(Start),
            "view" | "select" | "share" | "create" => Some(Back),
            "l3" | "leftthumb" => Some(LeftStick),
            "r3" | "rightthumb" => Some(RightStick),
            _ => None,
        };
        alias.or_else(|| {
            ALL_PAD_INPUTS
                .iter()
                .copied()
                .find(|p| p.config_name().to_ascii_lowercase() == lower)
        })
    }

    /// Name on screen in the given style: "A", "RT", "Cross", "R2".
    pub fn label(self, style: PadStyle) -> &'static str {
        use PadInput::*;
        let ps = style == PadStyle::PlayStation;
        match self {
            South => pick(ps, "A", "Cross"),
            East => pick(ps, "B", "Circle"),
            West => pick(ps, "X", "Square"),
            North => pick(ps, "Y", "Triangle"),
            LeftBumper => pick(ps, "LB", "L1"),
            RightBumper => pick(ps, "RB", "R1"),
            LeftTrigger => pick(ps, "LT", "L2"),
            RightTrigger => pick(ps, "RT", "R2"),
            Start => pick(ps, "Menu", "Options"),
            Back => pick(ps, "View", "Create"),
            LeftStick => pick(ps, "LS", "L3"),
            RightStick => pick(ps, "RS", "R3"),
            DPadUp => "D-pad Up",
            DPadDown => "D-pad Down",
            DPadLeft => "D-pad Left",
            DPadRight => "D-pad Right",
            LeftStickUp => "L-stick Up",
            LeftStickDown => "L-stick Down",
            LeftStickLeft => "L-stick Left",
            LeftStickRight => "L-stick Right",
            RightStickUp => "R-stick Up",
            RightStickDown => "R-stick Down",
            RightStickLeft => "R-stick Left",
            RightStickRight => "R-stick Right",
        }
    }

    fn button_index(self) -> Option<usize> {
        let i = ALL_PAD_INPUTS.iter().position(|p| *p == self)?;
        (i < BUTTON_COUNT).then_some(i)
    }

    pub fn is_stick_direction(self) -> bool {
        self.button_index().is_none()
    }
}

fn pick(playstation: bool, xbox: &'static str, ps: &'static str) -> &'static str {
    if playstation {
        ps
    } else {
        xbox
    }
}

/// Everything a pad reports, raw: no deadzone applied. Sticks are -1..1
/// with up positive; buttons and triggers 0..1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PadState {
    pub buttons: [f32; BUTTON_COUNT],
    pub left: Vec2,
    pub right: Vec2,
}

impl PadState {
    /// 0..1 for any input, a stick direction being how far it leans that way.
    pub fn value(&self, input: PadInput) -> f32 {
        use PadInput::*;
        if let Some(i) = input.button_index() {
            return self.buttons[i];
        }
        let v = match input {
            LeftStickUp => self.left.y,
            LeftStickDown => -self.left.y,
            LeftStickLeft => -self.left.x,
            LeftStickRight => self.left.x,
            RightStickUp => self.right.y,
            RightStickDown => -self.right.y,
            RightStickLeft => -self.right.x,
            _ => self.right.x,
        };
        v.max(0.0)
    }

    pub fn held(&self, input: PadInput) -> bool {
        let threshold = if input.is_stick_direction() {
            STICK_PRESS_THRESHOLD
        } else {
            PRESS_THRESHOLD
        };
        self.value(input) > threshold
    }

    pub fn set(&mut self, input: PadInput, value: f32) {
        if let Some(i) = input.button_index() {
            self.buttons[i] = value.clamp(0.0, 1.0);
        }
    }

    /// Any button, trigger or stick in use (sticks past a small drift margin).
    pub fn any_activity(&self) -> bool {
        self.buttons.iter().any(|v| *v > PRESS_THRESHOLD) || self.left.length() > 0.3 || self.right.length() > 0.3
    }
}

/// This frame's pad state next to the previous one, for press edges.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PadFrame {
    pub now: PadState,
    pub before: PadState,
    pub connected: bool,
}

impl PadFrame {
    pub fn held(&self, input: PadInput) -> bool {
        self.now.held(input)
    }

    pub fn pressed(&self, input: PadInput) -> bool {
        self.now.held(input) && !self.before.held(input)
    }

    pub fn released(&self, input: PadInput) -> bool {
        !self.now.held(input) && self.before.held(input)
    }

    /// The first input that went down this frame, for the rebinding screen.
    pub fn captured(&self) -> Option<PadInput> {
        ALL_PAD_INPUTS.iter().copied().find(|p| self.pressed(*p))
    }

    pub fn any_pressed(&self) -> bool {
        ALL_PAD_INPUTS.iter().any(|p| self.pressed(*p))
    }
}

/// Turns the shared pad state into per-reader press edges.
///
/// A reader that was not read for a while (the game while a menu was open,
/// a menu while the game ran) resynchronises instead of reporting edges:
/// otherwise the button that closed the menu would still be down when the
/// game looks again and would count as a fresh press.
#[derive(Debug, Clone, Default)]
pub struct PadEdges {
    before: PadState,
    last_read: Option<f64>,
}

/// Longer than any real frame, shorter than a human's press-and-release.
const RESYNC_GAP: f64 = 0.2;

impl PadEdges {
    pub fn new() -> PadEdges {
        PadEdges::default()
    }

    /// `now` is seconds on any monotonic clock. Returns the frame and
    /// whether this read resynchronised (edges suppressed).
    pub fn update(&mut self, state: Option<PadState>, now: f64) -> (PadFrame, bool) {
        let current = state.unwrap_or_default();
        let stale = self.last_read.is_none_or(|t| now - t > RESYNC_GAP);
        let before = if stale { current } else { self.before };
        self.before = current;
        self.last_read = Some(now);
        (
            PadFrame {
                now: current,
                before,
                connected: state.is_some(),
            },
            stale,
        )
    }
}

/// A connected pad as the menus list it.
#[derive(Debug, Clone, PartialEq)]
pub struct PadInfo {
    pub name: String,
    /// The one input is read from: the last pad touched.
    pub active: bool,
    pub vibration: bool,
}

/// Guess the face-button style from a pad's name.
pub fn style_for_name(name: &str) -> PadStyle {
    let lower = name.trim().to_ascii_lowercase();
    if lower.contains("xbox") || lower.contains("xinput") {
        return PadStyle::Xbox;
    }
    let sony = ["dualshock", "dualsense", "playstation", "ps3", "ps4", "ps5", "sony"];
    // A DualShock 4 on its own calls itself just "Wireless Controller".
    if sony.iter().any(|s| lower.contains(s)) || lower == "wireless controller" {
        PadStyle::PlayStation
    } else {
        PadStyle::Xbox
    }
}

// ----------------------------------------------------------------- the hub

struct Hub {
    backend: backend::Backend,
    /// Connect / disconnect messages with the time they happened.
    notices: Vec<(String, f64)>,
    /// A stand-in pad for previews and screenshots.
    simulated: Option<(String, PadState)>,
}

thread_local! {
    // Already const: clippy 1.94 misreads the `const {}` form as missing.
    #[allow(clippy::missing_const_for_thread_local)]
    static HUB: RefCell<Option<Hub>> = const { RefCell::new(None) };
}

fn with_hub<R>(f: impl FnOnce(&mut Hub) -> R) -> R {
    HUB.with(|cell| {
        let mut slot = cell.borrow_mut();
        let hub = slot.get_or_insert_with(|| Hub {
            backend: backend::Backend::new(),
            notices: Vec::new(),
            simulated: None,
        });
        f(hub)
    })
}

fn clock() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

/// Seconds on the clock the edges and notices use.
pub fn now() -> f64 {
    clock()
}

/// Take in pending pad events and return the pad in use, raw. Cheap and
/// safe to call several times a frame.
pub fn poll() -> Option<PadState> {
    with_hub(|hub| {
        let t = clock();
        let mut fresh = Vec::new();
        let state = hub.backend.poll(&mut fresh);
        for line in fresh {
            // A pad coming and going is worth a line on the console, and the
            // menus show it for a moment too.
            println!("{line}");
            hub.notices.push((line, t));
        }
        hub.notices.retain(|(_, at)| t - at < 30.0);
        match &hub.simulated {
            Some((_, pad)) => Some(*pad),
            None => state,
        }
    })
}

/// Connected pads, the active one flagged.
pub fn connected() -> Vec<PadInfo> {
    with_hub(|hub| match &hub.simulated {
        Some((name, _)) => vec![PadInfo {
            name: name.clone(),
            active: true,
            vibration: false,
        }],
        None => hub.backend.pads(),
    })
}

/// The name of the pad in use, if any.
pub fn active_name() -> Option<String> {
    connected().into_iter().find(|p| p.active).map(|p| p.name)
}

/// The newest connect/disconnect message younger than `max_age` seconds.
pub fn recent_notice(max_age: f64) -> Option<String> {
    with_hub(|hub| {
        let t = clock();
        hub.notices
            .iter()
            .rev()
            .find(|(_, at)| t - at < max_age)
            .map(|(text, _)| text.clone())
    })
}

/// False when there is no gamepad support in this build, or the OS refused.
pub fn available() -> bool {
    with_hub(|hub| hub.simulated.is_some() || hub.backend.available())
}

/// Rumble the active pad: `strong` is the low-frequency motor, `weak` the
/// high one, both 0..1. Silently does nothing where vibration is missing.
pub fn rumble(strong: f32, weak: f32, ms: u32) {
    with_hub(|hub| hub.backend.rumble(strong.clamp(0.0, 1.0), weak.clamp(0.0, 1.0), ms.clamp(10, 2000)));
}

/// Stand a fake pad in for the real ones (previews, screenshots). `None`
/// hands control back to the real pads.
pub fn simulate(pad: Option<(&str, PadState)>) {
    with_hub(|hub| hub.simulated = pad.map(|(name, state)| (name.to_string(), state)));
}

#[cfg(any(windows, target_os = "macos", feature = "gamepad-linux"))]
mod backend {
    use std::time::{Duration, Instant};

    use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Replay, Ticks};
    use gilrs::{Axis, Button, EventType, GamepadId, Gilrs, GilrsBuilder};
    use macroquad::math::vec2;

    use super::{PadInfo, PadInput, PadState};

    pub struct Backend {
        gilrs: Option<Gilrs>,
        active: Option<GamepadId>,
        /// Effects stop when their handle drops, so each is kept until it ends.
        rumbles: Vec<(Effect, Instant)>,
    }

    impl Backend {
        pub fn new() -> Backend {
            // The default filters include a per-axis deadzone, which squares
            // off the stick; the radial deadzone is applied later instead.
            let gilrs = match GilrsBuilder::new().with_default_filters(false).build() {
                Ok(gilrs) => Some(gilrs),
                Err(gilrs::Error::NotImplemented(_)) => {
                    println!("gamepads: not supported on this platform");
                    None
                }
                Err(error) => {
                    println!("gamepads unavailable: {error}");
                    None
                }
            };
            let mut backend = Backend {
                gilrs,
                active: None,
                rumbles: Vec::new(),
            };
            if let Some(gilrs) = &backend.gilrs {
                for (id, pad) in gilrs.gamepads() {
                    println!("gamepad connected: {}", pad.name());
                    backend.active.get_or_insert(id);
                }
            }
            backend
        }

        pub fn available(&self) -> bool {
            self.gilrs.is_some()
        }

        pub fn poll(&mut self, notices: &mut Vec<String>) -> Option<PadState> {
            let gilrs = self.gilrs.as_mut()?;
            while let Some(event) = gilrs.next_event() {
                match event.event {
                    EventType::Connected => {
                        let name = gilrs.gamepad(event.id).name().to_string();
                        notices.push(format!("gamepad connected: {name}"));
                        self.active.get_or_insert(event.id);
                    }
                    EventType::Disconnected => {
                        let name = gilrs.gamepad(event.id).name().to_string();
                        notices.push(format!("gamepad disconnected: {name}"));
                        if self.active == Some(event.id) {
                            self.active = gilrs.gamepads().map(|(id, _)| id).find(|id| *id != event.id);
                        }
                    }
                    // The pad a player touches becomes the one that is read.
                    EventType::ButtonPressed(..) => self.active = Some(event.id),
                    EventType::AxisChanged(_, value, _) if value.abs() > 0.5 => self.active = Some(event.id),
                    _ => {}
                }
            }
            let now = Instant::now();
            self.rumbles.retain(|(_, until)| *until > now);

            let pad = gilrs.connected_gamepad(self.active?)?;
            let button = |b: Button| pad.button_data(b).map_or(0.0, |d| d.value());
            // Some backends report triggers as axes (-1..1 or 0..1) instead.
            let trigger = |b: Button, a: Axis| {
                let axis = pad.axis_data(a).map_or(0.0, |d| d.value());
                button(b).max(if axis < 0.0 { (axis + 1.0) * 0.5 } else { axis })
            };
            let dpad_x = pad.value(Axis::DPadX);
            let dpad_y = pad.value(Axis::DPadY);
            let mut state = PadState {
                left: vec2(pad.value(Axis::LeftStickX), pad.value(Axis::LeftStickY)),
                right: vec2(pad.value(Axis::RightStickX), pad.value(Axis::RightStickY)),
                ..Default::default()
            };
            for (input, value) in [
                (PadInput::South, button(Button::South)),
                (PadInput::East, button(Button::East)),
                (PadInput::West, button(Button::West)),
                (PadInput::North, button(Button::North)),
                (PadInput::LeftBumper, button(Button::LeftTrigger)),
                (PadInput::RightBumper, button(Button::RightTrigger)),
                (PadInput::LeftTrigger, trigger(Button::LeftTrigger2, Axis::LeftZ)),
                (PadInput::RightTrigger, trigger(Button::RightTrigger2, Axis::RightZ)),
                (PadInput::Start, button(Button::Start)),
                (PadInput::Back, button(Button::Select)),
                (PadInput::LeftStick, button(Button::LeftThumb)),
                (PadInput::RightStick, button(Button::RightThumb)),
                (PadInput::DPadUp, button(Button::DPadUp).max(dpad_y.max(0.0))),
                (PadInput::DPadDown, button(Button::DPadDown).max((-dpad_y).max(0.0))),
                (PadInput::DPadLeft, button(Button::DPadLeft).max((-dpad_x).max(0.0))),
                (PadInput::DPadRight, button(Button::DPadRight).max(dpad_x.max(0.0))),
            ] {
                state.set(input, value);
            }
            Some(state)
        }

        pub fn pads(&self) -> Vec<PadInfo> {
            let Some(gilrs) = &self.gilrs else {
                return Vec::new();
            };
            gilrs
                .gamepads()
                .map(|(id, pad)| PadInfo {
                    name: pad.name().to_string(),
                    active: Some(id) == self.active,
                    vibration: pad.is_ff_supported(),
                })
                .collect()
        }

        pub fn rumble(&mut self, strong: f32, weak: f32, ms: u32) {
            let (Some(gilrs), Some(id)) = (self.gilrs.as_mut(), self.active) else {
                return;
            };
            if !gilrs.connected_gamepad(id).is_some_and(|p| p.is_ff_supported()) {
                return;
            }
            // Many overlapping effects add nothing a player can feel.
            if self.rumbles.len() >= 6 {
                self.rumbles.remove(0);
            }
            let length = Ticks::from_ms(ms);
            let effect = |kind| BaseEffect {
                kind,
                scheduling: Replay {
                    play_for: length,
                    ..Default::default()
                },
                envelope: Default::default(),
            };
            let magnitude = |v: f32| (v * u16::MAX as f32) as u16;
            let built = EffectBuilder::new()
                .add_effect(effect(BaseEffectType::Strong {
                    magnitude: magnitude(strong),
                }))
                .add_effect(effect(BaseEffectType::Weak { magnitude: magnitude(weak) }))
                .gamepads(&[id])
                .repeat(gilrs::ff::Repeat::For(length))
                .finish(gilrs);
            // Backends without vibration refuse here; that is fine.
            if let Ok(effect) = built {
                if effect.play().is_ok() {
                    let until = Instant::now() + Duration::from_millis(ms as u64 + 50);
                    self.rumbles.push((effect, until));
                }
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos", feature = "gamepad-linux")))]
mod backend {
    use super::{PadInfo, PadState};

    /// No gamepad library in this build: no pads, ever.
    pub struct Backend;

    impl Backend {
        pub fn new() -> Backend {
            Backend
        }

        pub fn available(&self) -> bool {
            false
        }

        pub fn poll(&mut self, _notices: &mut Vec<String>) -> Option<PadState> {
            None
        }

        pub fn pads(&self) -> Vec<PadInfo> {
            Vec::new()
        }

        pub fn rumble(&mut self, _strong: f32, _weak: f32, _ms: u32) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macroquad::math::vec2;

    #[test]
    fn pad_names_round_trip_and_accept_both_layouts() {
        for input in ALL_PAD_INPUTS {
            assert_eq!(PadInput::parse(input.config_name()), Some(input));
        }
        assert_eq!(PadInput::parse("A"), Some(PadInput::South));
        assert_eq!(PadInput::parse("circle"), Some(PadInput::East));
        assert_eq!(PadInput::parse("R2"), Some(PadInput::RightTrigger));
        assert_eq!(PadInput::parse("banana"), None);
        assert_eq!(PadInput::South.label(PadStyle::Xbox), "A");
        assert_eq!(PadInput::South.label(PadStyle::PlayStation), "Cross");
    }

    #[test]
    fn edges_fire_once_and_a_stale_reader_resyncs_instead_of_reporting_a_press() {
        let mut down = PadState::default();
        down.set(PadInput::South, 1.0);
        let mut edges = PadEdges::new();
        let (first, resynced) = edges.update(Some(down), 0.0);
        assert!(resynced && !first.pressed(PadInput::South), "first read never presses");

        let (up, _) = edges.update(Some(PadState::default()), 0.016);
        assert!(up.released(PadInput::South));
        let (press, _) = edges.update(Some(down), 0.032);
        assert!(press.pressed(PadInput::South));
        let (hold, _) = edges.update(Some(down), 0.048);
        assert!(!hold.pressed(PadInput::South) && hold.held(PadInput::South));

        // Not read for a second (a menu was open) while the button was let go
        // and pressed again: no press is reported for the old hold.
        let (later, resynced) = edges.update(Some(down), 1.2);
        assert!(resynced && !later.pressed(PadInput::South));
    }

    #[test]
    fn stick_directions_need_a_firm_push_and_triggers_half_way() {
        let mut s = PadState {
            left: vec2(0.6, 0.0),
            ..Default::default()
        };
        assert!(!s.held(PadInput::LeftStickRight));
        s.left = vec2(0.9, 0.1);
        assert!(s.held(PadInput::LeftStickRight) && !s.held(PadInput::LeftStickLeft));
        s.set(PadInput::RightTrigger, 0.4);
        assert!(!s.held(PadInput::RightTrigger));
        s.set(PadInput::RightTrigger, 0.6);
        assert!(s.held(PadInput::RightTrigger));
    }

    #[test]
    fn sony_pads_get_playstation_names() {
        assert_eq!(style_for_name("Sony DualSense Wireless Controller"), PadStyle::PlayStation);
        assert_eq!(style_for_name("Xbox Series X Controller"), PadStyle::Xbox);
        assert_eq!(style_for_name("Xbox Wireless Controller"), PadStyle::Xbox);
        assert_eq!(style_for_name("Wireless Controller"), PadStyle::PlayStation);
        assert_eq!(style_for_name("XInput Controller 1"), PadStyle::Xbox);
    }
}
