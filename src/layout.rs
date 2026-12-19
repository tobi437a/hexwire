use crate::circuit::{A, B, Circuit, FULL, INPUTS, Id, Mode, ONE, ZERO};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Footprint(pub i32, pub i32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Pos(pub i32, pub i32, pub i32);

impl Pos {
    pub fn step(self, dir: Dir) -> Pos {
        let Pos(x, y, z) = self;
        match dir {
            Dir::West => Pos(x - 1, y, z),
            Dir::East => Pos(x + 1, y, z),
            Dir::North => Pos(x, y, z - 1),
            Dir::South => Pos(x, y, z + 1),
        }
    }

    pub fn offset(self, dx: i32, dy: i32, dz: i32) -> Self {
        Self(self.0 + dx, self.1 + dy, self.2 + dz)
    }

    pub fn above(self) -> Self {
        Self(self.0, self.1 + 1, self.2)
    }

    pub fn below(self) -> Self {
        Self(self.0, self.1 - 1, self.2)
    }

    pub fn rotate(self) -> Self {
        Self(-self.2, self.1, self.0)
    }

    pub fn flip_z(self) -> Self {
        Self(self.0, self.1, -self.2)
    }

    pub fn scan_order(self) -> (i32, i32, i32) {
        (self.1, self.2, self.0)
    }

    fn adjacent(self, other: Pos) -> bool {
        self.0.abs_diff(other.0) + self.1.abs_diff(other.1) + self.2.abs_diff(other.2) == 1
    }
}

// Java's 'facing' property points back toward the rear input.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    West,
    East,
    North,
    South,
}

impl Dir {
    fn rotate(self) -> Self {
        match self {
            Self::West => Self::North,
            Self::East => Self::South,
            Self::North => Self::East,
            Self::South => Self::West,
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::West => Self::East,
            Self::East => Self::West,
            Self::North => Self::South,
            Self::South => Self::North,
        }
    }

    pub fn flip_z(self) -> Self {
        match self {
            Self::North => Self::South,
            Self::South => Self::North,
            d => d,
        }
    }

    pub fn sides(self) -> [Dir; 2] {
        match self {
            Self::West | Self::East => [Self::North, Self::South],
            Self::North | Self::South => [Self::West, Self::East],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Block {
    Comparator(Dir, Mode),
    Repeater(Dir),
    Torch,
    Source(Id),
    InputWire(Id),
    FullBarrel,
    Solid,
    Glass,
    TopSlab,
    Conductor(Dir),
    Wire,
    Pad,
}

#[derive(Clone, Copy)]
struct Task {
    id: Id,
    pos: Pos,
    facing: Dir,
    side: bool,
}

#[derive(Default, Debug, Clone)]
pub struct Layout(pub Vec<(Pos, Block)>);

impl Layout {
    pub fn rotate(&mut self) {
        for (p, b) in &mut self.0 {
            *p = p.rotate();
            if let Block::Comparator(d, _) | Block::Repeater(d) | Block::Conductor(d) = b {
                *d = d.rotate();
            }
        }
    }

    pub fn flip_z(&mut self) {
        for (p, b) in &mut self.0 {
            *p = p.flip_z();
            if let Block::Comparator(d, _) | Block::Repeater(d) | Block::Conductor(d) = b {
                *d = d.flip_z();
            }
        }
    }

    pub fn devices(&self) -> usize {
        self.0
            .iter()
            .filter(|(_, b)| matches!(b, Block::Comparator(..) | Block::Repeater(_) | Block::Torch))
            .count()
    }

    pub fn pads(&self) -> Vec<Pos> {
        let mut pads: Vec<_> = self
            .0
            .iter()
            .filter_map(|&(p, b)| (b == Block::Pad).then_some(p))
            .collect();
        pads.sort_by_key(|&p| p.scan_order());
        pads
    }

    pub fn at(&self, p: Pos) -> Option<Block> {
        self.0.iter().find(|(q, _)| *q == p).map(|&(_, b)| b)
    }

    pub fn bounds(&self) -> (Pos, Pos) {
        let mut min = self.0.first().map_or(Pos(0, 0, 0), |&(p, _)| p);
        let mut max = min;
        for &(Pos(x, y, z), _) in &self.0 {
            min = Pos(min.0.min(x), min.1.min(y), min.2.min(z));
            max = Pos(max.0.max(x), max.1.max(y), max.2.max(z));
        }
        (
            min,
            Pos(max.0 - min.0 + 1, max.1 - min.1 + 1, max.2 - min.2 + 1),
        )
    }

    fn insert(&mut self, pos: Pos, block: Block) -> bool {
        // Keep the output pad clear. Every redstone block may touch just
        // its intended comparator, since it powers all four directions.
        if (pos != Pos(0, 0, 0) && pos.adjacent(Pos(1, 0, 0)))
            || self.0.iter().any(|&(p, b)| {
                p == pos
                    || (pos.adjacent(p)
                        && matches!((block, b), (Block::Comparator(..), Block::Source(FULL))))
            })
        {
            return false;
        }
        if block == Block::Source(FULL)
            && self
                .0
                .iter()
                .filter(|&&(p, b)| pos.adjacent(p) && matches!(b, Block::Comparator(..)))
                .count()
                > 1
        {
            return false;
        }
        self.0.push((pos, block));
        true
    }

    // Grow backward from the output. Unfold fan-out into separate copies.
    // Backtrack on collisions, trying both side ports and straight buffers.
    fn route(
        &mut self,
        c: &Circuit,
        mut tasks: Vec<Task>,
        buffers: usize,
        fuel: &mut usize,
    ) -> bool {
        let Some(task) = tasks.pop() else {
            return true;
        };
        if *fuel == 0 {
            return false;
        }
        *fuel -= 1;
        let Task {
            id,
            pos,
            facing,
            side,
        } = task;
        let mark = self.0.len();
        let rear = pos.step(facing);
        if id < INPUTS {
            let placed = if !side && id == FULL {
                // Only a rear input can read the contents of a barrel.
                self.insert(pos, Block::FullBarrel)
            } else if side && id != FULL {
                self.insert(pos, Block::Comparator(facing, Mode::Compare))
                    && self.insert(rear, Block::Source(id))
            } else {
                self.insert(pos, Block::Source(id))
            };
            if placed && self.route(c, tasks.clone(), buffers, fuel) {
                return true;
            }
        } else if let Some(source) = c.repeater_input(id) {
            if self.insert(pos, Block::Repeater(facing)) {
                let mut rest = tasks.clone();
                rest.push(Task {
                    id: source,
                    pos: rear,
                    facing,
                    side: false,
                });
                if self.route(c, rest, buffers, fuel) {
                    return true;
                }
            }
        } else {
            let gate = c.gates[id - INPUTS];
            if self.insert(pos, Block::Comparator(facing, gate.mode)) {
                for dir in facing.sides() {
                    let mut rest = tasks.clone();
                    rest.push(Task {
                        id: gate.side,
                        pos: pos.step(dir),
                        facing: dir,
                        side: true,
                    });
                    rest.push(Task {
                        id: gate.rear,
                        pos: rear,
                        facing,
                        side: false,
                    });
                    if self.route(c, rest, buffers, fuel) {
                        return true;
                    }
                }
            }
        }
        self.0.truncate(mark);
        if buffers > 0 && self.insert(pos, Block::Comparator(facing, Mode::Compare)) {
            tasks.push(Task {
                id,
                pos: rear,
                facing,
                side: false,
            });
            if self.route(c, tasks, buffers - 1, fuel) {
                return true;
            }
        }
        self.0.truncate(mark);
        false
    }

    pub fn place(c: &Circuit, output: Id) -> Result<Self, String> {
        if output < INPUTS {
            return Err("export requires a comparator output".into());
        }
        let mut layout = Self(vec![(Pos(1, 0, 0), Block::Pad)]);
        let root = Task {
            id: output,
            pos: Pos(0, 0, 0),
            facing: Dir::West,
            side: false,
        };
        for buffers in 0..=8 {
            if layout.route(c, vec![root], buffers, &mut 500_000) {
                let (_, size) = layout.bounds();
                if size.0 <= 48 && size.2 <= 48 {
                    // Prefer a simple redstone block wherever it cannot
                    // power another comparator. Keep the rest isolated.
                    for i in 0..layout.0.len() {
                        let (pos, block) = layout.0[i];
                        if block == Block::FullBarrel
                            && layout
                                .0
                                .iter()
                                .filter(|&&(p, b)| {
                                    pos.adjacent(p) && matches!(b, Block::Comparator(..))
                                })
                                .count()
                                == 1
                        {
                            layout.0[i].1 = Block::Source(FULL);
                        }
                    }
                    return Ok(layout);
                }
                break;
            }
        }
        Err("no layout found within planar routing budget".into())
    }

    // Read only placed blocks and their directions, independently of gate IDs.
    fn signal(&self, pos: Pos, input: Dir, side: bool, a: u8, b: u8) -> u8 {
        match self
            .0
            .iter()
            .find(|(p, _)| *p == pos)
            .map(|&(_, block)| block)
        {
            Some(Block::Source(FULL)) => 15,
            Some(Block::FullBarrel) if !side => 15,
            Some(Block::Source(id)) if !side => match id {
                A => a,
                B => b,
                ONE => 1,
                ZERO => 0,
                _ => unreachable!(),
            },
            Some(Block::Repeater(facing)) if facing == input => {
                // Every directional component points at its one consumer,
                // so no other diode can point into a repeater's side.
                15 * u8::from(self.signal(pos.step(facing), facing, false, a, b) > 0)
            }
            Some(Block::Comparator(facing, mode)) if facing == input => {
                let rear = self.signal(pos.step(facing), facing, false, a, b);
                let lateral = facing
                    .sides()
                    .map(|d| self.signal(pos.step(d), d, true, a, b));
                let power = lateral[0].max(lateral[1]);
                match mode {
                    Mode::Sub => rear.saturating_sub(power),
                    Mode::Compare if rear >= power => rear,
                    Mode::Compare => 0,
                }
            }
            _ => 0,
        }
    }

    pub fn check(&self, target: &crate::search::Spec) -> Result<(), String> {
        for a in 0..16 {
            for b in 0..16 {
                if self.signal(Pos(0, 0, 0), Dir::West, false, a, b)
                    != target[usize::from(a) * 16 + usize::from(b)]
                {
                    return Err(format!("layout failed at A={a}, B={b}"));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        search::synthesize,
        specs::{adder, builtin},
    };

    #[test]
    fn carry_rewrite_keeps_both_outputs_correct() {
        let circuit = adder();
        for (output, name) in circuit.outputs.iter().zip(["wrap", "carry"]) {
            let layout = Layout::place(&circuit, *output).unwrap();
            layout.check(&builtin(name).unwrap()).unwrap();
            assert!(
                layout
                    .0
                    .iter()
                    .any(|(_, b)| matches!(b, Block::Repeater(_)))
            );
        }
    }

    #[test]
    fn isolated_constant_avoids_capped_adder_buffer() {
        let target = builtin("sat-add").unwrap();
        let circuit = synthesize(&target, 3).0.unwrap();
        let layout = Layout::place(&circuit, circuit.outputs[0]).unwrap();
        layout.check(&target).unwrap();
        assert!(layout.0.iter().any(|(_, b)| matches!(b, Block::FullBarrel)));
        assert_eq!(
            layout
                .0
                .iter()
                .filter(|(_, b)| matches!(b, Block::Comparator(..)))
                .count(),
            5
        );
    }
}
