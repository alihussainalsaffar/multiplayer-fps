//! Maze generation (bonus: levels are created by an algorithm).
//!
//! A perfect maze is carved with a recursive backtracker on an odd-sized
//! grid. Difficulty is controlled by the maze size and by "braiding":
//! removing walls at dead ends creates loops and makes a level *easier*,
//! so higher levels braid less and keep more dead ends.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Maze {
    pub width: usize,
    pub height: usize,
    /// true = wall
    cells: Vec<bool>,
}

impl Maze {
    pub fn is_wall(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return true;
        }
        self.cells[y as usize * self.width + x as usize]
    }

    /// All open cells, useful for spawn points.
    pub fn open_cells(&self) -> Vec<(usize, usize)> {
        let mut cells = Vec::new();
        for y in 0..self.height {
            for x in 0..self.width {
                if !self.cells[y * self.width + x] {
                    cells.push((x, y));
                }
            }
        }
        cells
    }

    pub fn dead_ends(&self) -> usize {
        self.open_cells()
            .iter()
            .filter(|&&(x, y)| {
                let (x, y) = (x as i32, y as i32);
                let walls = [
                    self.is_wall(x - 1, y),
                    self.is_wall(x + 1, y),
                    self.is_wall(x, y - 1),
                    self.is_wall(x, y + 1),
                ];
                walls.iter().filter(|&&w| w).count() == 3
            })
            .count()
    }


    /// Blank grid (all walls) for the editor.
    pub fn solid(width: usize, height: usize) -> Maze {
        Maze { width, height, cells: vec![true; width * height] }
    }

    pub fn set_wall(&mut self, x: i32, y: i32, wall: bool) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        self.cells[y as usize * self.width + x as usize] = wall;
    }

    /// Seal the outer ring so players can never leave the maze.
    pub fn seal_borders(&mut self) {
        for x in 0..self.width as i32 {
            self.set_wall(x, 0, true);
            self.set_wall(x, self.height as i32 - 1, true);
        }
        for y in 0..self.height as i32 {
            self.set_wall(0, y, true);
            self.set_wall(self.width as i32 - 1, y, true);
        }
    }

    /// Every open cell reachable from the first one? A playable maze needs this.
    pub fn is_connected(&self) -> bool {
        let open = self.open_cells();
        let Some(&start) = open.first() else {
            return false;
        };
        let mut seen = vec![false; self.width * self.height];
        seen[start.1 * self.width + start.0] = true;
        let mut stack = vec![start];
        let mut count = 1;
        while let Some((x, y)) = stack.pop() {
            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if !self.is_wall(nx, ny) && !seen[ny as usize * self.width + nx as usize] {
                    seen[ny as usize * self.width + nx as usize] = true;
                    count += 1;
                    stack.push((nx as usize, ny as usize));
                }
            }
        }
        count == open.len()
    }

    /// Save as one text line per row, the format the editor and server share.
    pub fn save_to_file(&self, path: &str) -> Result<(), String> {
        let body = self.encode().replace('|', "
");
        std::fs::write(path, body + "
").map_err(|e| format!("{path}: {e}"))
    }

    pub fn load_from_file(path: &str) -> Result<Maze, String> {
        let body = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let rows: Vec<&str> = body.lines().map(|l| l.trim_end()).filter(|l| !l.is_empty()).collect();
        if rows.is_empty() {
            return Err(format!("{path}: the file is empty"));
        }
        let maze = Maze::decode(&rows.join("|"))
            .ok_or_else(|| format!("{path}: rows must all have the same length"))?;
        if maze.open_cells().is_empty() {
            return Err(format!("{path}: the maze has no open cell"));
        }
        if !maze.is_connected() {
            return Err(format!("{path}: some open areas cannot be reached"));
        }
        Ok(maze)
    }

    /// Serialize as rows of `#` and `.` joined with `|`.
    pub fn encode(&self) -> String {
        let mut rows = Vec::with_capacity(self.height);
        for y in 0..self.height {
            let row: String = (0..self.width)
                .map(|x| if self.cells[y * self.width + x] { '#' } else { '.' })
                .collect();
            rows.push(row);
        }
        rows.join("|")
    }

    pub fn decode(data: &str) -> Option<Maze> {
        let rows: Vec<&str> = data.split('|').collect();
        let height = rows.len();
        let width = rows.first()?.len();
        if height == 0 || width == 0 {
            return None;
        }
        let mut cells = Vec::with_capacity(width * height);
        for row in &rows {
            if row.len() != width {
                return None;
            }
            for c in row.chars() {
                cells.push(c == '#');
            }
        }
        Some(Maze {
            width,
            height,
            cells,
        })
    }
}

/// Deterministic xorshift so a given level always yields the same maze.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Generate the maze for a level (1..=3), bigger and twistier every level.
pub fn generate(level: u32) -> Maze {
    // (size, braid percentage): braiding removes dead ends -> easier.
    let (size, braid) = match level {
        1 => (13, 60),
        2 => (17, 25),
        _ => (23, 0),
    };
    carve(size, braid, 0x5EED_0000 + level as u64)
}

fn carve(size: usize, braid_percent: usize, seed: u64) -> Maze {
    let mut maze = Maze {
        width: size,
        height: size,
        cells: vec![true; size * size],
    };
    let mut rng = Rng(seed);

    // Recursive backtracker over the odd lattice.
    let mut stack = vec![(1usize, 1usize)];
    maze.cells[size + 1] = false; // (1, 1)

    while let Some(&(x, y)) = stack.last() {
        let mut candidates = Vec::new();
        for (dx, dy) in [(2i32, 0i32), (-2, 0), (0, 2), (0, -2)] {
            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
            if nx > 0
                && ny > 0
                && (nx as usize) < size - 1
                && (ny as usize) < size - 1
                && maze.cells[ny as usize * size + nx as usize]
            {
                candidates.push((nx as usize, ny as usize));
            }
        }
        if candidates.is_empty() {
            stack.pop();
            continue;
        }
        let (nx, ny) = candidates[rng.below(candidates.len())];
        // Open the wall between and the target cell.
        let (wx, wy) = ((x + nx) / 2, (y + ny) / 2);
        maze.cells[wy * size + wx] = false;
        maze.cells[ny * size + nx] = false;
        stack.push((nx, ny));
    }

    // Braiding: open one extra wall at some dead ends to create loops.
    if braid_percent > 0 {
        let dead_ends: Vec<(usize, usize)> = maze
            .open_cells()
            .into_iter()
            .filter(|&(x, y)| {
                let (x, y) = (x as i32, y as i32);
                [(-1, 0), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .filter(|(dx, dy)| maze.is_wall(x + dx, y + dy))
                    .count()
                    == 3
            })
            .collect();
        for (x, y) in dead_ends {
            if rng.below(100) >= braid_percent {
                continue;
            }
            // Knock down a wall that leads to another open area.
            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let (wx, wy) = (x as i32 + dx, y as i32 + dy);
                let (ox, oy) = (x as i32 + dx * 2, y as i32 + dy * 2);
                if maze.is_wall(wx, wy) && !maze.is_wall(ox, oy) {
                    maze.cells[wy as usize * maze.width + wx as usize] = false;
                    break;
                }
            }
        }
    }
    maze
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn reachable_cells(maze: &Maze) -> usize {
        let open = maze.open_cells();
        let start = open[0];
        let mut seen = vec![false; maze.width * maze.height];
        seen[start.1 * maze.width + start.0] = true;
        let mut queue = VecDeque::from([start]);
        let mut count = 1;
        while let Some((x, y)) = queue.pop_front() {
            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if !maze.is_wall(nx, ny) && !seen[ny as usize * maze.width + nx as usize] {
                    seen[ny as usize * maze.width + nx as usize] = true;
                    count += 1;
                    queue.push_back((nx as usize, ny as usize));
                }
            }
        }
        count
    }

    #[test]
    fn every_level_is_fully_connected() {
        for level in 1..=3 {
            let maze = generate(level);
            assert_eq!(
                reachable_cells(&maze),
                maze.open_cells().len(),
                "level {level} has unreachable areas"
            );
        }
    }

    #[test]
    fn levels_get_bigger_and_have_more_dead_ends() {
        let (a, b, c) = (generate(1), generate(2), generate(3));
        assert!(a.width < b.width && b.width < c.width);
        assert!(
            a.dead_ends() < b.dead_ends() && b.dead_ends() < c.dead_ends(),
            "difficulty must increase: {} vs {} vs {}",
            a.dead_ends(),
            b.dead_ends(),
            c.dead_ends()
        );
    }

    #[test]
    fn borders_are_always_walls() {
        let maze = generate(2);
        for x in 0..maze.width as i32 {
            assert!(maze.is_wall(x, 0));
            assert!(maze.is_wall(x, maze.height as i32 - 1));
        }
        for y in 0..maze.height as i32 {
            assert!(maze.is_wall(0, y));
            assert!(maze.is_wall(maze.width as i32 - 1, y));
        }
    }

    #[test]
    fn encode_decode_roundtrip() {
        let maze = generate(1);
        let decoded = Maze::decode(&maze.encode()).unwrap();
        assert_eq!(decoded.width, maze.width);
        assert_eq!(decoded.height, maze.height);
        assert_eq!(decoded.cells, maze.cells);
    }

    #[test]
    fn same_level_generates_the_same_maze() {
        assert_eq!(generate(3).encode(), generate(3).encode());
    }
}
