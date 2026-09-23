//! Where focus goes when the player presses a direction.
//!
//! Every focusable widget registers a slot with a row and a column. Up and
//! down go to the nearest enabled row (wrapping), keeping the column as well
//! as the new row allows; left and right move within the row, and when there
//! is nothing that way a slider or cycler adjusts instead. Pure logic, so it
//! is tested without a window.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub row: i32,
    pub col: i32,
    pub enabled: bool,
    /// Left and right change its value (sliders, toggles, cyclers).
    pub adjustable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Focus(usize),
    /// -1 or +1 for the focused widget's value.
    Adjust(i32),
    Stay,
}

/// The first enabled slot, for when focus has nowhere valid to be.
pub fn first_enabled(slots: &[Slot]) -> Option<usize> {
    slots.iter().position(|s| s.enabled)
}

/// Focus `focus` if it is enabled, else the next enabled slot after it.
pub fn settle(slots: &[Slot], focus: usize) -> usize {
    if slots.get(focus).is_some_and(|s| s.enabled) {
        return focus;
    }
    let n = slots.len();
    (1..=n)
        .map(|i| (focus + i) % n.max(1))
        .find(|&i| slots.get(i).is_some_and(|s| s.enabled))
        .unwrap_or(0)
}

/// Where `dir` takes focus from `focus`. `want_col` is the column the player
/// was last in before an up/down move landed somewhere narrower, so passing
/// a row without that column does not lose it.
pub fn navigate(slots: &[Slot], focus: usize, dir: Dir, want_col: Option<i32>) -> Move {
    let Some(current) = slots.get(focus).filter(|s| s.enabled) else {
        return first_enabled(slots).map_or(Move::Stay, Move::Focus);
    };
    match dir {
        Dir::Up | Dir::Down => {
            let mut rows: Vec<i32> = slots.iter().filter(|s| s.enabled).map(|s| s.row).collect();
            rows.sort_unstable();
            rows.dedup();
            let Some(here) = rows.iter().position(|r| *r == current.row) else {
                return Move::Stay;
            };
            if rows.len() < 2 {
                return Move::Stay;
            }
            let step = if dir == Dir::Down { 1 } else { rows.len() - 1 };
            let target_row = rows[(here + step) % rows.len()];
            // In the new row, the slot whose column is nearest ours; ties
            // go left, so a narrow row under a wide one lands predictably.
            let col = want_col.unwrap_or(current.col);
            slots
                .iter()
                .enumerate()
                .filter(|(_, s)| s.enabled && s.row == target_row)
                .min_by_key(|(_, s)| ((s.col - col).abs(), s.col))
                .map_or(Move::Stay, |(i, _)| Move::Focus(i))
        }
        Dir::Left | Dir::Right => {
            let sign = if dir == Dir::Right { 1 } else { -1 };
            let neighbour = slots
                .iter()
                .enumerate()
                .filter(|(_, s)| s.enabled && s.row == current.row && (s.col - current.col) * sign > 0)
                .min_by_key(|(_, s)| (s.col - current.col).abs());
            match neighbour {
                Some((i, _)) => Move::Focus(i),
                None if current.adjustable => Move::Adjust(sign),
                None => Move::Stay,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(row: i32) -> Slot {
        Slot {
            row,
            col: 0,
            enabled: true,
            adjustable: false,
        }
    }

    #[test]
    fn up_and_down_wrap_around() {
        let slots = [row(0), row(1), row(2)];
        assert_eq!(navigate(&slots, 2, Dir::Down, None), Move::Focus(0));
        assert_eq!(navigate(&slots, 0, Dir::Up, None), Move::Focus(2));
        assert_eq!(navigate(&slots, 0, Dir::Down, None), Move::Focus(1));
    }

    #[test]
    fn disabled_slots_are_skipped() {
        let mut slots = [row(0), row(1), row(2), row(3)];
        slots[1].enabled = false;
        slots[2].enabled = false;
        assert_eq!(navigate(&slots, 0, Dir::Down, None), Move::Focus(3));
        assert_eq!(navigate(&slots, 3, Dir::Up, None), Move::Focus(0));
        assert_eq!(settle(&slots, 1), 3, "focus on a disabled slot moves on");
        // Focus lost entirely comes back to the first enabled slot.
        assert_eq!(navigate(&slots, 99, Dir::Down, None), Move::Focus(0));
        // Nothing enabled: nowhere to go.
        let none = [Slot { enabled: false, ..row(0) }];
        assert_eq!(navigate(&none, 0, Dir::Down, None), Move::Stay);
    }

    #[test]
    fn left_and_right_adjust_values_or_move_along_a_row() {
        let slider = Slot {
            adjustable: true,
            ..row(0)
        };
        assert_eq!(navigate(&[slider], 0, Dir::Right, None), Move::Adjust(1));
        assert_eq!(navigate(&[slider], 0, Dir::Left, None), Move::Adjust(-1));
        assert_eq!(navigate(&[row(0)], 0, Dir::Right, None), Move::Stay, "a plain button does nothing");

        // A grid row: action | primary | secondary | pad.
        let cell = |row, col| Slot {
            row,
            col,
            enabled: true,
            adjustable: false,
        };
        let grid = [cell(0, 1), cell(0, 2), cell(0, 3), cell(1, 1), cell(1, 2), cell(1, 3)];
        assert_eq!(navigate(&grid, 0, Dir::Right, None), Move::Focus(1));
        assert_eq!(navigate(&grid, 1, Dir::Right, None), Move::Focus(2));
        assert_eq!(navigate(&grid, 2, Dir::Right, None), Move::Stay, "no wrap sideways");
        assert_eq!(navigate(&grid, 1, Dir::Left, None), Move::Focus(0));
        // Down keeps the column.
        assert_eq!(navigate(&grid, 2, Dir::Down, None), Move::Focus(5));
    }

    #[test]
    fn a_disabled_cell_in_a_column_is_skipped_to_the_nearest_enabled_one() {
        let cell = |row, col, enabled| Slot {
            row,
            col,
            enabled,
            adjustable: false,
        };
        // The pad cell of a stick-driven action is disabled.
        let grid = [
            cell(0, 1, true),
            cell(0, 3, true),
            cell(1, 1, true),
            cell(1, 3, false),
            cell(2, 1, true),
            cell(2, 3, true),
        ];
        // Down from the pad column lands on row 1's nearest enabled cell.
        assert_eq!(navigate(&grid, 1, Dir::Down, None), Move::Focus(2));
        assert_eq!(navigate(&grid, 2, Dir::Right, None), Move::Stay);
        // Remembering the column, the next row down is back in it.
        assert_eq!(navigate(&grid, 2, Dir::Down, Some(3)), Move::Focus(5));
    }
}
