//! The three levels and the wall checks.
//!
//! Every level is drawn by hand: `#` is a wall and `.` is floor. A higher
//! level is bigger and has more dead ends (floor cells with walls on three
//! sides), so it is harder to find your way and easier to get cornered.

/// Players are small squares; this is half their width.
pub const PLAYER_RADIUS: f32 = 0.2;

const LEVEL_1: &[&str] = &[
    "###########",
    "#.....#...#",
    "#.###.#.#.#",
    "#...#.#...#",
    "#.#.#.###.#",
    "#.#...#...#",
    "#.#####.#.#",
    "#.#.....#.#",
    "#.###.###.#",
    "#.........#",
    "###########",
];

const LEVEL_2: &[&str] = &[
    "###############",
    "#.............#",
    "#.###.#######.#",
    "#...#.......#.#",
    "###.#.#######.#",
    "#...#.#...#...#",
    "#.#.###.#.#.#.#",
    "#.#.....#...#.#",
    "#.###########.#",
    "#...........#.#",
    "#.#########.#.#",
    "#.#...#.....#.#",
    "#.###.#.#####.#",
    "#.....#.......#",
    "###############",
];

const LEVEL_3: &[&str] = &[
    "#####################",
    "#.#.........#.......#",
    "#.###.#####.#.#####.#",
    "#.#...#.....#...#...#",
    "#.#.###.#########.#.#",
    "#.#...#...........#.#",
    "#.###.#############.#",
    "#.....#.#.......#...#",
    "#######.#.#####.#.###",
    "#.....#.#.#.....#.#.#",
    "###.#.#.#.#.#.###.#.#",
    "#...#.#...#.#.#...#.#",
    "#.###.###.#.###.###.#",
    "#.#.#...#.#...#.#...#",
    "#.#.###.#.###.#.#.#.#",
    "#.#.....#...#.#...#.#",
    "#.#.#########.#####.#",
    "#.#...........#.....#",
    "#.#############.#####",
    "#...................#",
    "#####################",
];

pub struct Maze {
    pub width: usize,
    pub height: usize,
    /// One entry per cell, row by row: true means wall.
    walls: Vec<bool>,
}

impl Maze {
    /// Level 1, 2 or 3 (anything above 3 is level 3).
    pub fn level(number: u32) -> Maze {
        let rows = match number {
            0 | 1 => LEVEL_1,
            2 => LEVEL_2,
            _ => LEVEL_3,
        };
        Maze {
            width: rows[0].len(),
            height: rows.len(),
            walls: rows.iter().flat_map(|row| row.chars().map(|c| c == '#')).collect(),
        }
    }

    /// Is this cell a wall? Everything outside the maze counts as wall.
    pub fn is_wall(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return true;
        }
        self.walls[y as usize * self.width + x as usize]
    }

    /// Can a player stand at (x, y)? All four corners of its square must be on floor.
    pub fn is_free(&self, x: f32, y: f32) -> bool {
        let r = PLAYER_RADIUS;
        [(-r, -r), (r, -r), (-r, r), (r, r)]
            .iter()
            .all(|(dx, dy)| !self.is_wall((x + dx).floor() as i32, (y + dy).floor() as i32))
    }

    /// The centre of every floor cell: the places a player can appear.
    pub fn open_cells(&self) -> Vec<(f32, f32)> {
        let mut cells = Vec::new();
        for y in 0..self.height as i32 {
            for x in 0..self.width as i32 {
                if !self.is_wall(x, y) {
                    cells.push((x as f32 + 0.5, y as f32 + 0.5));
                }
            }
        }
        cells
    }

    /// How many floor cells have walls on three sides.
    pub fn dead_ends(&self) -> usize {
        let mut count = 0;
        for y in 0..self.height as i32 {
            for x in 0..self.width as i32 {
                let walls_around = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .iter()
                    .filter(|(dx, dy)| self.is_wall(x + dx, y + dy))
                    .count();
                if !self.is_wall(x, y) && walls_around == 3 {
                    count += 1;
                }
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_level_is_bigger_and_has_more_dead_ends() {
        let (one, two, three) = (Maze::level(1), Maze::level(2), Maze::level(3));
        assert!(one.width < two.width && two.width < three.width);
        assert!(one.dead_ends() < two.dead_ends());
        assert!(two.dead_ends() < three.dead_ends());
    }

    #[test]
    fn every_floor_cell_can_be_reached() {
        for level in 1..=3 {
            let maze = Maze::level(level);
            let cells = maze.open_cells();
            // Walk from the first floor cell to everything next to it.
            let start = (cells[0].0 as i32, cells[0].1 as i32);
            let mut seen = vec![start];
            let mut todo = vec![start];
            while let Some((x, y)) = todo.pop() {
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let next = (x + dx, y + dy);
                    if !maze.is_wall(next.0, next.1) && !seen.contains(&next) {
                        seen.push(next);
                        todo.push(next);
                    }
                }
            }
            assert_eq!(seen.len(), cells.len(), "level {level} has a closed-off area");
        }
    }

    #[test]
    fn a_player_cannot_stand_in_a_wall() {
        let maze = Maze::level(1);
        assert!(maze.is_free(1.5, 1.5));
        assert!(!maze.is_free(0.5, 0.5));
        assert!(!maze.is_free(1.1, 1.5), "too close to the wall on the left");
    }
}
