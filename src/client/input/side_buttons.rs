//! Mouse 4 and Mouse 5, the side buttons.
//!
//! macroquad reports left, right and middle only. On Windows the side buttons
//! are read straight from the system (`GetAsyncKeyState`, the XBUTTON1 and
//! XBUTTON2 virtual keys), once per frame, which is all a game needs. On
//! other systems they never read as pressed, and whatever is bound beside
//! them (every default has a key too) still works.

use std::cell::Cell;

/// Mouse 4 (usually "back") and Mouse 5 ("forward").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Back,
    Forward,
}

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn GetAsyncKeyState(key: i32) -> i16;
}

/// Is the button held at this instant?
fn raw(side: Side) -> bool {
    #[cfg(windows)]
    {
        let key = match side {
            Side::Back => 0x05,    // VK_XBUTTON1
            Side::Forward => 0x06, // VK_XBUTTON2
        };
        // SAFETY: a plain query of the keyboard state with a valid virtual
        // key code; it has no preconditions and touches no memory of ours.
        unsafe { GetAsyncKeyState(key) as u16 & 0x8000 != 0 }
    }
    #[cfg(not(windows))]
    {
        let _ = side;
        false
    }
}

thread_local! {
    // Already `const`; clippy 1.94 flags it from inside the macro anyway.
    #[allow(clippy::missing_const_for_thread_local)]
    /// (held now, held last poll) for Back and Forward.
    static STATE: Cell<[(bool, bool); 2]> = const { Cell::new([(false, false); 2]) };
}

fn index(side: Side) -> usize {
    match side {
        Side::Back => 0,
        Side::Forward => 1,
    }
}

/// Read the buttons for this frame. Call once per frame, before asking.
pub fn poll() {
    STATE.with(|s| {
        let mut state = s.get();
        for side in [Side::Back, Side::Forward] {
            let (now, _) = state[index(side)];
            state[index(side)] = (raw(side), now);
        }
        s.set(state);
    });
}

pub fn down(side: Side) -> bool {
    STATE.with(|s| s.get()[index(side)].0)
}

/// Went down since the last poll.
pub fn pressed(side: Side) -> bool {
    STATE.with(|s| {
        let (now, before) = s.get()[index(side)];
        now && !before
    })
}

/// Can this system read side buttons at all?
pub fn supported() -> bool {
    cfg!(windows)
}
