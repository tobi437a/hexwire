//! Physical occupancy shared by the verifier and the structure writer.
use crate::{
    circuit::{A, B, C, D, FULL, ONE},
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Layout, Pos,
    },
};

pub const DIRS: [Dir; 4] = [North, South, West, East];

impl Block {
    pub fn conductive(self) -> bool {
        matches!(
            self,
            Solid | Conductor | Target | Furnace(_) | InputWire(_) | Source(A | B | C) | Barrel(_)
        )
    }

    fn supports(self) -> bool {
        self.conductive() || matches!(self, Glass | TopSlab | Source(FULL))
    }

    pub fn needs_floor(self) -> bool {
        !matches!(
            self,
            Solid | Conductor | Glass | TopSlab | Source(FULL) | WallTorch(_)
        )
    }

    pub fn can_rest_on(self, floor: Block) -> bool {
        !self.needs_floor()
            || matches!(floor, Solid | Conductor)
            || (floor.supports() && !self.marked())
    }

    pub fn dust(self) -> bool {
        matches!(self, Wire | Pad)
    }

    fn marked(self) -> bool {
        matches!(self, Pad | InputWire(_) | Source(A | B | C))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arm {
    None,
    Side,
    Up,
}

pub struct Grid {
    pub cells: Vec<(Pos, Block)>,
    pub min: Pos,
    pub size: Pos,
    index: Vec<Option<usize>>,
}

impl Grid {
    pub fn new(board: &Layout) -> Result<Self, String> {
        Self::materialize(board, true)
    }

    // Litematica can span multiple structure blocks. Keep the 48-block
    // check on all ordinary designs and bound the dense occupancy index.
    pub fn schematic(board: &Layout) -> Result<Self, String> {
        Self::materialize(board, false)
    }

    fn materialize(board: &Layout, structure: bool) -> Result<Self, String> {
        if board.0.is_empty() {
            return Err("empty layout".into());
        }
        let (mut min, mut size) = board.bounds();
        let planar = size.1 == 1;
        // Flat designs keep their original, complete footprint of floor tiles.
        // In a stack, stone, glass and top slabs can be suspended over air.
        let needs_floor = |b: Block| planar || b.needs_floor();
        if board.0.iter().any(|&(p, b)| p.1 == min.1 && needs_floor(b)) {
            min = min.below();
            size.1 += 1;
        }
        if structure
            && [size.0, size.1, size.2]
                .iter()
                .any(|&v| !(1..=48).contains(&v))
        {
            return Err("layout exceeds structure block limits".into());
        }
        if !structure
            && (size.1 > 384
                || i64::from(size.0) * i64::from(size.1) * i64::from(size.2) > 8_000_000)
        {
            return Err("schematic exceeds the simulation grid budget".into());
        }
        let mut grid = Self {
            cells: Vec::with_capacity(board.0.len() * 2),
            min,
            size,
            index: vec![None; (size.0 * size.1 * size.2) as usize],
        };
        // Claim explicit blocks first so placement order cannot hide a collision.
        for &(p, b) in &board.0 {
            if matches!(
                b,
                Barrel(16..) | Furnace(16..) | Lectern(0 | 16..) | Repeater(_, 0 | 5..)
            ) || matches!(b, Cake(n) if !(2..=14).contains(&n) || n % 2 != 0)
                || matches!(b, Source(id) if !matches!(id, A | B | C | FULL | ONE))
                || matches!(b, InputWire(id) if !matches!(id, A | B | C | D))
            {
                return Err(format!("invalid source or setting {b:?}"));
            }
            grid.insert(p, b)?;
        }
        for &(p, b) in &board.0 {
            if !needs_floor(b) {
                continue;
            }
            match grid.at(p.below()) {
                None => grid.insert(p.below(), Solid)?,
                Some(s) if b.can_rest_on(s) => (),
                // Fixed containers can hang above a dust line without a floor.
                Some(Wire) if matches!(b, Source(ONE) | Barrel(_) | Furnace(_)) => (),
                Some(_) => return Err(format!("invalid support or marker below {p:?}")),
            }
        }
        for &(p, b) in &board.0 {
            if let WallTorch(d) = b
                && !matches!(
                    grid.at(p.step(d)),
                    Some(Solid | Conductor | Target | InputWire(_))
                )
            {
                return Err(format!("invalid wall torch support at {p:?}"));
            }
        }
        Ok(grid)
    }

    fn slot(&self, p: Pos) -> Option<usize> {
        let Pos(w, h, l) = self.size;
        let (x, y, z) = (p.0 - self.min.0, p.1 - self.min.1, p.2 - self.min.2);
        if x < 0 || y < 0 || z < 0 || x >= w || y >= h || z >= l {
            return None;
        }
        Some(((y * l + z) * w + x) as usize)
    }

    fn insert(&mut self, p: Pos, b: Block) -> Result<(), String> {
        let slot = self.slot(p).ok_or("block outside grid")?;
        if self.index[slot].replace(self.cells.len()).is_some() {
            return Err(format!("overlapping blocks at {p:?}"));
        }
        self.cells.push((p, b));
        Ok(())
    }

    pub fn id(&self, p: Pos) -> Option<usize> {
        self.index[self.slot(p)?]
    }

    pub fn at(&self, p: Pos) -> Option<Block> {
        Some(self.cells[self.id(p)?].1)
    }

    pub fn solid(&self, p: Pos) -> bool {
        self.at(p).is_some_and(Block::conductive)
    }

    // Shape affects weak power into stone. It is distinct from the directed
    // strength edges, e.g. dust can climb glass but cannot descend it.
    pub fn arms(&self, p: Pos) -> [Arm; 4] {
        let mut arms = DIRS.map(|d| {
            let q = p.step(d);
            let b = self.at(q);
            if !self.solid(p.above())
                && b.is_some_and(Block::supports)
                && self.at(q.above()).is_some_and(Block::dust)
            {
                // A top slab supports dust but has no full vertical face.
                if b == Some(TopSlab) {
                    Arm::Side
                } else {
                    Arm::Up
                }
            } else if matches!(b, Some(Wire | Pad | Torch | WallTorch(_) | Target | Source(FULL) | Comparator(..)))
                // Repeaters only connect along their axis. Comparator sides
                // also turn dust, which can remove weak power straight ahead.
                || matches!(b, Some(Repeater(f, _)) if f == d || f == d.opposite())
                || (!self.solid(q) && self.at(q.below()).is_some_and(Block::dust))
            {
                Arm::Side
            } else {
                Arm::None
            }
        });
        // A single arm extends into a line. Isolated dust defaults to a cross.
        let [n, s, w, e] = arms;
        if n == Arm::None && s == Arm::None {
            arms[2] = if w == Arm::None { Arm::Side } else { w };
            arms[3] = if e == Arm::None { Arm::Side } else { e };
        }
        if w == Arm::None && e == Arm::None {
            arms[0] = if n == Arm::None { Arm::Side } else { n };
            arms[1] = if s == Arm::None { Arm::Side } else { s };
        }
        arms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{circuit::Mode::Compare, nbt, search::table, settled::check};

    #[test]
    fn stacked_supports_are_shared_and_count_towards_structure_limits() {
        let p = Pos(-4, -2, 7);
        let mut board = Layout(vec![(p, Pad), (p.below(), Solid), (Pos(-4, 44, 7), Wire)]);
        let grid = Grid::new(&board).unwrap();
        assert_eq!(grid.cells.len(), 4);
        assert_eq!(grid.min, p.below());
        assert_eq!(grid.size, Pos(1, 48, 1));
        assert_eq!(grid.at(p), Some(Pad));
        assert_eq!(grid.at(p.above()), None);
        assert_eq!(nbt::structure(&board).unwrap().size, [1, 48, 1]);
        board.0[2].0 = Pos(-4, 45, 7);
        assert!(nbt::structure(&board).is_err());
    }

    #[test]
    fn never_overwrite_a_diode_a_marker_or_a_second_block() {
        let p = Pos(0, 1, 0);
        for b in [
            Wire,
            Comparator(East, Compare),
            Torch,
            Glass,
            TopSlab,
            Source(A),
        ] {
            let board = Layout(vec![(p, Pad), (p.below(), b)]);
            assert!(check(&board, &[[0; 256]]).is_err());
            assert!(nbt::structure(&board).is_err());
        }
        assert!(Grid::new(&Layout(vec![(p, Pad), (p, Wire)])).is_err());
    }

    #[test]
    fn a_corner_stops_dust_weakly_powering_the_stone_straight_ahead() {
        let mut board = Layout(vec![
            (Pos(-2, 0, 0), Source(A)),
            (Pos(-1, 0, 0), Comparator(West, Compare)),
            (Pos(0, 0, 0), Wire),
            (Pos(1, 0, 0), Solid),
            (Pos(2, 0, 0), Comparator(West, Compare)),
            (Pos(3, 0, 0), Pad),
        ]);
        assert_eq!(check(&board, &[table(|a, _| a)]), Ok(2));
        board.0.push((Pos(0, 1, -1), Wire));
        assert_eq!(check(&board, &[[0; 256]]), Ok(1));
    }

    #[test]
    fn reject_feedback_and_input_shorts_across_layers() {
        let board = Layout(vec![
            (Pos(0, 0, 0), Comparator(West, Compare)),
            (Pos(1, 0, 0), Solid),
            (Pos(1, 1, 0), Wire),
            (Pos(1, 1, 1), Wire),
            (Pos(0, 1, 1), Wire),
            (Pos(-1, 1, 1), Wire),
            (Pos(-1, 1, 0), Pad),
        ]);
        assert_eq!(
            check(&board, &[[0; 256]]),
            Err("feedback through a device".into())
        );
        let short = Layout(vec![
            (Pos(0, 0, 0), InputWire(A)),
            (Pos(0, 1, 0), Wire),
            (Pos(1, 1, 0), Comparator(East, Compare)),
            (Pos(2, 1, 0), Source(B)),
            (Pos(1, 0, 1), Pad),
        ]);
        assert!(check(&short, &[[0; 256]]).unwrap_err().contains("merged"));
    }
}
