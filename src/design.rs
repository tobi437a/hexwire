//! Search in units that can actually be placed. A barrel can feed a rear
//! port directly, but a side port or dust pad needs a driven signal.
use crate::{
    circuit::{A, B, FULL, Gate, INPUTS, Id, Mode, ONE},
    fabric::Placer,
    layout::{Layout, Pos},
    search::{LIMIT, Signal, Spec, table},
};

const SLOTS: usize = INPUTS + LIMIT;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Cell {
    Read(Id),
    Logic(Gate),
    Boost(Id),
    // Both side ports of the same comparator are driven.
    Dual(Gate, Id),
    // A comparator isolates the end of a dust run from its consumers.
    Buffer(Id, u8),
}

impl Cell {
    pub fn inputs(self) -> (Id, Option<Id>, Option<Id>) {
        match self {
            Self::Read(r) | Self::Boost(r) | Self::Buffer(r, _) => (r, None, None),
            Self::Logic(g) => (g.rear, Some(g.side), None),
            Self::Dual(g, other) => (g.rear, Some(g.side), Some(other)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Output {
    pub driver: Id,
    pub merge: Option<Id>,
    pub loss: u8,
}

impl Output {
    fn drivers(self) -> u32 {
        1 << self.driver | self.merge.map_or(0, |id| 1 << id)
    }
}

struct Goal {
    target: Signal,
    gaps: [Option<[u64; 4]>; SLOTS],
    pads: Vec<Output>,
    peak: Option<(usize, u8)>,
}

impl Goal {
    fn new(spec: &Spec) -> Self {
        let (row, &level) = spec.iter().enumerate().max_by_key(|(_, v)| *v).unwrap();
        Self {
            target: Signal::pack(spec),
            gaps: [None; SLOTS],
            pads: Vec::new(),
            peak: (1..15).contains(&level).then_some((row, level)),
        }
    }

    fn add(&mut self, id: Id, signal: &Signal, constants: &[Signal; 16]) {
        // A nonzero output row fixes the only possible length of a dust
        // run. Check that length against every other row, including zeros.
        if let Some((row, level)) = self.peak
            && let Some(loss @ 1..) = signal.at(row).checked_sub(level)
            && signal.apply(&constants[loss as usize], Mode::Sub) == self.target
        {
            self.pads.push(Output {
                driver: id,
                merge: None,
                loss,
            });
        }
        self.gaps[id] = signal.gaps(&self.target);
        let Some(missing) = self.gaps[id] else { return };
        if missing == [0; 4] {
            self.pads.push(Output {
                driver: id,
                merge: None,
                loss: 0,
            });
            return;
        }
        // Pair complementary masks rather than enumerating every possible
        // dust merge as an extra gate in every prefix.
        for other in INPUTS..id {
            if let Some(m) = self.gaps[other]
                && m != [0; 4]
                && (0..4).all(|i| m[i] & missing[i] == 0)
            {
                self.pads.push(Output {
                    driver: id,
                    merge: Some(other),
                    loss: 0,
                });
            }
        }
    }
}

pub struct Design {
    pub layout: Layout,
    pub depth: usize,
    pub cells: Vec<Cell>,
    pub pads: Vec<Output>,
}

#[derive(Clone, Copy)]
pub struct Constraints {
    pub budget: usize,
    pub depth: usize,
    pub size: Option<Pos>,
    pub internal_flag: bool,
}

impl Default for Constraints {
    fn default() -> Self {
        Self {
            budget: crate::stages::MAX_DEVICES,
            depth: crate::stages::MAX_DEVICES,
            size: None,
            internal_flag: false,
        }
    }
}

struct Search<'a> {
    signals: [Signal; SLOTS],
    constants: [Signal; 16],
    cells: [Cell; LIMIT],
    depth: [usize; SLOTS],
    goals: Vec<Goal>,
    placer: Placer<'a>,
    branches: Option<crate::stages::Branches>,
    max_depth: usize,
}

impl Search<'_> {
    fn match_outputs(&mut self, count: usize, sinks: u32) {
        let cells = &self.cells[..count];
        if let Some(branches) = &mut self.branches {
            if sinks.count_ones() == 1 {
                branches.consider(cells, &self.signals, &self.constants);
            }
            return;
        }
        let depth = *self.depth[INPUTS..INPUTS + count].iter().max().unwrap();
        for &first in &self.goals[0].pads {
            let open = sinks & !first.drivers();
            if self.goals.len() == 1 {
                if open == 0 {
                    self.placer.offer(cells, &[first], depth);
                }
            } else {
                for &second in &self.goals[1].pads {
                    if open & !second.drivers() == 0 && first.drivers() & second.drivers() == 0 {
                        self.placer.offer(cells, &[first, second], depth);
                    }
                }
            }
        }
    }

    fn try_cell(&mut self, cell: Cell, count: usize, left: usize, sinks: u32) {
        let id = INPUTS + count;
        let (r, s, _) = cell.inputs();
        let depth = 1 + self.depth[r].max(s.map_or(0, |i| self.depth[i]));
        if depth > self.max_depth {
            return;
        }
        let used = 1 << r | s.map_or(0, |i| 1 << i);
        // Keep one ordering of independent adjacent cells.
        if count > 0 && used & (1 << (id - 1)) == 0 && cell < self.cells[count - 1] {
            return;
        }
        let next = (sinks & !used) | (1 << id);
        // A cell can retire at most two sinks and creates one. Each pad
        // can take at most two drivers.
        let terminals = if self.branches.is_some() {
            1
        } else {
            2 * self.goals.len()
        };
        if next.count_ones() as usize > left - 1 + terminals {
            return;
        }
        let signal = match cell {
            Cell::Read(r) => self.signals[r],
            Cell::Logic(g) => self.signals[r].apply(&self.signals[g.side], g.mode),
            Cell::Boost(r) => self.signals[r].boost(),
            Cell::Dual(..) | Cell::Buffer(..) => unreachable!("only used to join branches"),
        };
        // Two separate readers can be needed to keep a merged pad from
        // backfeeding a branch. Both must still read the same barrel.
        if let Cell::Read(_) = cell {
            if count >= 2 && self.cells[count - 2] == cell {
                return;
            }
        } else if signal == Signal::default() || self.signals[INPUTS..id].contains(&signal) {
            return;
        }
        self.signals[id] = signal;
        self.depth[id] = depth;
        self.cells[count] = cell;
        let mut lengths = [0; 2];
        for (i, goal) in self.goals.iter_mut().enumerate() {
            lengths[i] = goal.pads.len();
            goal.add(id, &signal, &self.constants);
        }
        if left == 1 {
            self.match_outputs(count + 1, next);
        } else {
            self.visit(count + 1, left - 1, next);
        }
        for (i, goal) in self.goals.iter_mut().enumerate() {
            goal.pads.truncate(lengths[i]);
        }
    }

    fn visit(&mut self, count: usize, left: usize, sinks: u32) {
        // One new driver can terminate only one pad.
        if left == 1 && self.goals.len() == 2 && self.goals.iter().all(|g| g.pads.is_empty()) {
            return;
        }
        for input in [A, B] {
            self.try_cell(Cell::Read(input), count, left, sinks);
        }
        for side in INPUTS..INPUTS + count {
            self.try_cell(Cell::Boost(side), count, left, sinks);
            for rear in 0..INPUTS + count {
                if rear == crate::circuit::ZERO || rear == side {
                    continue;
                }
                for mode in [Mode::Sub, Mode::Compare] {
                    self.try_cell(Cell::Logic(Gate { rear, side, mode }), count, left, sinks);
                }
            }
        }
    }
}

pub fn design(targets: &[Spec], budget: usize, size: Option<Pos>) -> Result<Design, String> {
    search(
        targets,
        Constraints {
            budget,
            size,
            ..Default::default()
        },
    )
}

pub fn search(targets: &[Spec], constraints: Constraints) -> Result<Design, String> {
    let Constraints {
        budget,
        size,
        depth,
        ..
    } = constraints;
    assert!((1..=2).contains(&targets.len()) && budget <= crate::stages::MAX_DEVICES);
    let mut signals = [Signal::default(); SLOTS];
    signals[A] = Signal::pack(&table(|a, _| a));
    signals[B] = Signal::pack(&table(|_, b| b));
    signals[FULL] = Signal::pack(&[15; 256]);
    signals[ONE] = Signal::pack(&[1; 256]);
    let mut search = Search {
        signals,
        constants: std::array::from_fn(|i| Signal::pack(&[i as u8; 256])),
        cells: [Cell::Read(A); LIMIT],
        depth: [0; SLOTS],
        goals: targets.iter().map(Goal::new).collect(),
        placer: Placer::new(targets, size),
        branches: None,
        max_depth: depth,
    };
    for count in 1..=budget.min(LIMIT) {
        search.visit(0, count, 0);
        if let Some(winner) = search.placer.best {
            return Ok(winner);
        }
    }
    search.goals.clear();
    if targets.len() == 2 && budget >= 4 {
        for flag in 0..2 {
            if let Some(branches) = crate::stages::Branches::new(&targets[flag], &targets[1 - flag])
            {
                search.branches = Some(branches);
                for count in 1..=4 {
                    search.visit(0, count, 0);
                }
                let branches = search.branches.take().unwrap();
                if let Some(winner) = branches.place(targets, flag, constraints) {
                    return Ok(winner);
                }
            }
        }
    }
    Err(format!(
        "no routable design found under these constraints (up to {} devices in the flat search, up to {budget} for staged designs with a binary output)",
        budget.min(LIMIT)
    ))
}

impl std::fmt::Display for Design {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use crate::circuit::name;
        let (Pos(x0, z0), Pos(w, l)) = self.layout.bounds();
        writeln!(
            f,
            "{} devices, depth {}, {w} x {l} floor, {} occupied",
            self.cells.len(),
            self.depth,
            self.layout.0.len()
        )?;
        for (i, &cell) in self.cells.iter().enumerate() {
            write!(f, "  {} = ", name(INPUTS + i))?;
            match cell {
                Cell::Read(r) => writeln!(f, "read({})", name(r))?,
                Cell::Boost(r) => writeln!(f, "repeat({})", name(r))?,
                Cell::Buffer(r, loss) => writeln!(f, "buffer({} - {loss} via dust)", name(r))?,
                Cell::Dual(g, other) => {
                    let op = if g.mode == Mode::Sub { "sub" } else { "cmp" };
                    writeln!(
                        f,
                        "{op}({}, max({}, {})) via both sides",
                        name(g.rear),
                        name(g.side),
                        name(other)
                    )?;
                }
                Cell::Logic(g) => {
                    let op = if g.mode == Mode::Sub { "sub" } else { "cmp" };
                    writeln!(f, "{op}({}, {})", name(g.rear), name(g.side))?;
                }
            }
        }
        for (i, pad) in self.pads.iter().enumerate() {
            let input = name(pad.driver);
            write!(f, "  O{} = ", i + 1)?;
            if let Some(other) = pad.merge {
                writeln!(f, "max({input}, {}) via dust", name(other))?;
            } else if pad.loss > 0 {
                writeln!(f, "sub({input}, {}) via dust", pad.loss)?;
            } else {
                writeln!(f, "{input}")?;
            }
        }
        let pads = self.layout.pads();
        writeln!(f, "\nTop layer, north at top, arrows point to outputs")?;
        for z in z0..z0 + l {
            for x in x0..x0 + w {
                let p = Pos(x, z);
                let label = match self.layout.at(p) {
                    None => "--".to_owned(),
                    Some(b) => crate::plan::ascii(b, p == pads[0]),
                };
                write!(f, " {label:>2}")?;
            }
            writeln!(f)?;
        }
        write!(
            f,
            "C compare, S subtract, R repeater, ## stone, .. dust, O output"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{layout::Block, settled::check, specs::builtin};

    #[test]
    fn dust_can_replace_logic_or_turn_around_a_corner() {
        let target = [builtin("max").unwrap()];
        assert!(design(&target, 1, None).is_err());
        let line = design(&target, 2, None).unwrap();
        assert_eq!(line.depth, 1);
        assert!(line.pads[0].merge.is_some());
        assert_eq!(line.layout.bounds().1, Pos(5, 1));
        let compact = design(&target, 2, Some(Pos(3, 2))).unwrap();
        assert_eq!(compact.layout.bounds().1, Pos(3, 2));
        assert!(
            compact
                .layout
                .0
                .iter()
                .any(|(_, b)| matches!(b, Block::Conductor(_)))
        );
        check(&compact.layout, &target).unwrap();
    }

    #[test]
    fn shared_barrels_and_pads_survive_rotation_and_reversed_targets() {
        for names in [["sub", "cmp"], ["cmp", "sub"]] {
            let targets = names.map(|s| builtin(s).unwrap());
            let board = design(&targets, 3, Some(Pos(3, 4))).unwrap().layout;
            assert_eq!(board.bounds().1, Pos(3, 4));
            for id in [A, B] {
                assert_eq!(
                    board
                        .0
                        .iter()
                        .filter(|(_, b)| *b == Block::Source(id))
                        .count(),
                    1
                );
            }
            check(&board, &targets).unwrap();
            assert!(check(&board, &[targets[1], targets[0]]).is_err());
        }
    }

    #[test]
    fn wire_length_comes_from_the_requested_table() {
        for loss in [1, 5, 14] {
            let targets = [table(|_, b| b.saturating_sub(loss))];
            let d = design(&targets, 1, None).unwrap();
            assert_eq!(d.pads[0].loss, loss);
            assert_eq!(
                d.layout.0.iter().filter(|(_, b)| *b == Block::Wire).count(),
                loss as usize
            );
            check(&d.layout, &targets).unwrap();
        }
    }

    #[test]
    fn a_transient_on_the_dust_tail_can_outlast_the_block_count() {
        let targets = [table(|a, b| (a + b).saturating_sub(16))];
        let mut d = design(&targets, 3, Some(Pos(3, 5))).unwrap();
        assert_eq!(d.pads[0].loss, 1);
        assert_eq!(d.layout.0.len(), 8);
        d.layout.0.retain(|(_, b)| *b != Block::Wire);
        assert!(check(&d.layout, &targets).is_err());
    }
}
