//! Independent verification and discrete-tick timing of placed physical layouts.
//! Evaluates all 256 (or 512 with binary C) input states in bit-parallel and
//! simulates 512 transitions at 2 game ticks per comparator/repeater stage.
use crate::{
    circuit::{FULL, INPUTS, Mode, ONE},
    design::{Cell, Output},
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Layout, Pos,
    },
    search::{Signal, table, table3},
};
use std::sync::OnceLock;

pub const DIRS: [Dir; 4] = [North, South, West, East];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timing {
    pub worst: u16,
    pub total: u32,
    pub trials: u32,
}

impl Timing {
    pub fn mean(self) -> f64 {
        f64::from(self.total) / f64::from(self.trials.max(1))
    }
}

pub fn wire(b: Block) -> bool {
    matches!(b, Wire | Pad)
}

pub fn driver(b: Block, d: Dir) -> bool {
    matches!(b, Comparator(f, _) | Repeater(f) if f == d)
}

fn dir_idx(d: Dir) -> usize {
    match d {
        North => 0,
        South => 1,
        West => 2,
        East => 3,
    }
}

struct JavaRng(u64);

impl JavaRng {
    fn new(seed: u64) -> Self {
        Self((seed ^ 0x5DEECE66D) & ((1 << 48) - 1))
    }

    fn next(&mut self, bits: u32) -> u32 {
        self.0 = (self.0.wrapping_mul(0x5DEECE66D).wrapping_add(0xB)) & ((1 << 48) - 1);
        (self.0 >> (48 - bits)) as u32
    }

    fn next_int(&mut self, bound: usize) -> usize {
        if bound.is_power_of_two() {
            return ((bound as u64 * u64::from(self.next(31))) >> 31) as usize;
        }
        loop {
            let bits = self.next(31) as usize;
            let val = bits % bound;
            if bits as i64 - val as i64 + (bound as i64 - 1) >= 0 {
                return val;
            }
        }
    }

    fn shuffle(&mut self, list: &mut [usize]) {
        for i in (2..=list.len()).rev() {
            let j = self.next_int(i);
            list.swap(i - 1, j);
        }
    }
}

pub(crate) struct TransitionPlan {
    pub prev: [usize; 512],
    pub curr: [usize; 512],
    pub inputs: [Signal<8>; INPUTS],
}

fn build_plan(three_input: bool) -> TransitionPlan {
    let mut curr = [0usize; 512];
    if !three_input {
        let mut first: Vec<usize> = (0..256).collect();
        JavaRng::new(437).shuffle(&mut first);
        let mut second = first.clone();
        JavaRng::new(438).shuffle(&mut second);
        curr[..256].copy_from_slice(&first);
        curr[256..].copy_from_slice(&second);
    } else {
        let mut order: Vec<usize> = (0..512).collect();
        JavaRng::new(437).shuffle(&mut order);
        curr.copy_from_slice(&order);
    }
    let mut prev = [0usize; 512];
    prev[1..].copy_from_slice(&curr[..511]);
    let base = if three_input {
        [
            Signal::<8>::pack(&table3(|a, _, _| a)),
            Signal::<8>::pack(&table3(|_, b, _| b)),
            Signal::<8>::pack(&[15; 512]),
            Signal::<8>::pack(&[1; 512]),
            Signal::<8>::default(),
            Signal::<8>::pack(&table3(|_, _, c| c)),
        ]
    } else {
        let mut a = [0u8; 512];
        let mut b = [0u8; 512];
        for i in 0..512 {
            a[i] = (curr[i] / 16) as u8;
            b[i] = (curr[i] % 16) as u8;
        }
        return TransitionPlan {
            prev,
            curr,
            inputs: [
                Signal::<8>::pack(&a),
                Signal::<8>::pack(&b),
                Signal::<8>::pack(&[15; 512]),
                Signal::<8>::pack(&[1; 512]),
                Signal::<8>::default(),
                Signal::<8>::default(),
            ],
        };
    };
    let inputs = std::array::from_fn(|id| base[id].permute::<8>(&curr));
    TransitionPlan { prev, curr, inputs }
}

pub(crate) fn plan(three_input: bool) -> &'static TransitionPlan {
    static PLAN2: OnceLock<TransitionPlan> = OnceLock::new();
    static PLAN3: OnceLock<TransitionPlan> = OnceLock::new();
    if three_input {
        PLAN3.get_or_init(|| build_plan(true))
    } else {
        PLAN2.get_or_init(|| build_plan(false))
    }
}

pub(crate) fn inputs_for<const W: usize>() -> [Signal<W>; INPUTS] {
    if W == 4 {
        [
            Signal::pack(&table(|a, _| a)),
            Signal::pack(&table(|_, b| b)),
            Signal::pack(&[15; 256]),
            Signal::pack(&[1; 256]),
            Signal::default(),
            Signal::default(),
        ]
    } else {
        [
            Signal::pack(&table3(|a, _, _| a)),
            Signal::pack(&table3(|_, b, _| b)),
            Signal::pack(&[15; 512]),
            Signal::pack(&[1; 512]),
            Signal::default(),
            Signal::pack(&table3(|_, _, c| c)),
        ]
    }
}

fn summarize_wrong(wrong: &[[u64; 8]]) -> Timing {
    let mut assigned = [0u64; 8];
    let mut worst = 0u16;
    let mut total = 0u32;
    for (rtick, mask) in wrong.iter().enumerate().rev() {
        let mut count = 0u32;
        for w in 0..8 {
            let newly = mask[w] & !assigned[w];
            count += newly.count_ones();
            assigned[w] |= newly;
        }
        if count > 0 {
            let delay = (2 * (rtick + 1)) as u16;
            worst = worst.max(delay);
            total += count * u32::from(delay);
        }
    }
    Timing {
        worst,
        total,
        trials: 512,
    }
}

/// Fast exact discrete-tick timing directly on a logical `(cells, pads)` DAG.
/// Used to prune slower networks before running 2D placement.
pub(crate) fn time_network<const W: usize>(
    cells: &[Cell],
    pads: &[Output],
    targets: &[Signal<W>],
    depth: usize,
) -> Timing {
    let base = inputs_for::<W>();
    let constants: [Signal<W>; 16] = std::array::from_fn(|k| Signal::pack(&vec![k as u8; W * 64]));
    let mut settled = vec![Signal::<W>::default(); INPUTS + cells.len()];
    settled[..INPUTS].copy_from_slice(&base);
    for (i, &cell) in cells.iter().enumerate() {
        settled[INPUTS + i] = match cell {
            Cell::Read(r) => settled[r],
            Cell::Boost(r) => settled[r].boost(),
            Cell::Buffer(r, loss) => settled[r].apply(&constants[loss as usize], Mode::Sub),
            Cell::Logic(g) => settled[g.rear].apply(&settled[g.side], g.mode),
            Cell::Dual(g, o) => settled[g.rear].apply(&settled[g.side].max(&settled[o]), g.mode),
            Cell::Merge(a, b) => settled[a].max(&settled[b]),
        };
    }

    let p = plan(W == 8);
    let const8: [Signal<8>; 16] = std::array::from_fn(|k| Signal::pack(&[k as u8; 512]));
    let target8: Vec<Signal<8>> = targets.iter().map(|t| t.permute::<8>(&p.curr)).collect();
    let mut cur = vec![Signal::<8>::default(); INPUTS + cells.len()];
    cur[..INPUTS].copy_from_slice(&p.inputs);
    for (i, &cell) in cells.iter().enumerate() {
        if !matches!(cell, Cell::Merge(..)) {
            cur[INPUTS + i] = settled[INPUTS + i].permute::<8>(&p.prev);
        }
    }
    // Re-evaluate passive merges instantaneously.
    let settle_merges = |vals: &mut [Signal<8>]| {
        for (i, &cell) in cells.iter().enumerate() {
            if let Cell::Merge(a, b) = cell {
                vals[INPUTS + i] = vals[a].max(&vals[b]);
            }
        }
    };
    settle_merges(&mut cur);

    // Compute topological level of each cell for same-tick priority-cascade order.
    let mut cell_lvl = vec![0usize; INPUTS + cells.len()];
    for (i, &cell) in cells.iter().enumerate() {
        let (r, s, t) = cell.inputs();
        let m = cell_lvl[r]
            .max(s.map_or(0, |x| cell_lvl[x]))
            .max(t.map_or(0, |x| cell_lvl[x]));
        cell_lvl[INPUTS + i] = if cell.is_device() { m + 1 } else { m };
    }
    let eval_cell = |cell: Cell, vals: &[Signal<8>]| -> Signal<8> {
        match cell {
            Cell::Read(r) => vals[r],
            Cell::Boost(r) => vals[r].boost(),
            Cell::Buffer(r, loss) => vals[r].apply(&const8[loss as usize], Mode::Sub),
            Cell::Logic(g) => vals[g.rear].apply(&vals[g.side], g.mode),
            Cell::Dual(g, o) => vals[g.rear].apply(&vals[g.side].max(&vals[o]), g.mode),
            Cell::Merge(a, b) => vals[a].max(&vals[b]),
        }
    };

    let mut wrong = Vec::with_capacity(depth + 1);
    let mut sched = vec![[0u64; 8]; cells.len()];
    for rtick in 0..=depth {
        let mut mask = [0u64; 8];
        for (pad, tgt) in pads.iter().zip(&target8) {
            let mut val = cur[pad.driver];
            if let Some(other) = pad.merge {
                val = val.max(&cur[other]);
            }
            if pad.loss > 0 {
                val = val.apply(&const8[pad.loss as usize], Mode::Sub);
            }
            let diff = val.diff_mask(tgt);
            for w in 0..8 {
                mask[w] |= diff[w];
            }
        }
        wrong.push(mask);
        if rtick == depth {
            break;
        }
        // Phase 1: determine which devices are scheduled to fire on this 2-tick step.
        let mut any_sched = false;
        for (i, &cell) in cells.iter().enumerate() {
            if !cell.is_device() {
                sched[i] = [0u64; 8];
                continue;
            }
            let v = eval_cell(cell, &cur);
            let m = v.diff_mask(&cur[INPUTS + i]);
            if m != [0u64; 8] {
                any_sched = true;
            }
            sched[i] = m;
        }
        if !any_sched {
            break;
        }
        // Phase 2: fire scheduled devices in topological level order (Minecraft diode priority cascade).
        for lvl in 1..=depth {
            let mut touched = false;
            for (i, &cell) in cells.iter().enumerate() {
                if cell.is_device() && cell_lvl[INPUTS + i] == lvl && sched[i] != [0u64; 8] {
                    let v = eval_cell(cell, &cur);
                    cur[INPUTS + i] = v.select(&cur[INPUTS + i], &sched[i]);
                    touched = true;
                }
            }
            if touched {
                settle_merges(&mut cur);
            }
        }
    }
    summarize_wrong(&wrong)
}

struct Compiled {
    blocks: Vec<Block>,
    adj: Vec<[Option<usize>; 4]>,
    behind: Vec<[Option<usize>; 4]>,
    pads: Vec<usize>,
    has_wire_adj: bool,
}

impl Compiled {
    fn build(board: &Layout, expected_pads: usize) -> Result<Self, String> {
        if board.0.is_empty() {
            return Err("empty layout".into());
        }
        let (Pos(x0, z0), Pos(w, l)) = board.bounds();
        let mut grid = vec![None; (w * l) as usize];
        for (i, &(Pos(x, z), _)) in board.0.iter().enumerate() {
            let slot = ((z - z0) * w + (x - x0)) as usize;
            if grid[slot].is_some() {
                return Err("overlapping blocks or missing output pad".into());
            }
            grid[slot] = Some(i);
        }
        let lookup = |p: Pos| -> Option<usize> {
            let (dx, dz) = (p.0 - x0, p.1 - z0);
            if dx < 0 || dz < 0 || dx >= w || dz >= l {
                return None;
            }
            grid[(dz * w + dx) as usize]
        };
        let n = board.0.len();
        let blocks: Vec<Block> = board.0.iter().map(|&(_, b)| b).collect();
        let mut adj = vec![[None; 4]; n];
        let mut behind = vec![[None; 4]; n];
        let mut has_wire_adj = false;
        for (i, &(p, block)) in board.0.iter().enumerate() {
            for d in DIRS {
                let di = dir_idx(d);
                let q = p.step(d);
                let j = lookup(q);
                adj[i][di] = j;
                if let Some(j) = j {
                    let b = blocks[j];
                    if b == Solid {
                        behind[i][di] = lookup(q.step(d));
                    }
                    if wire(block) && wire(b) {
                        has_wire_adj = true;
                    }
                    // Guard against backfeeding a strongly powered perimeter input block:
                    // no internal driver may point into it, and any adjacent dust may not
                    // also be driven by another source (which would weakly backfeed the stone).
                    if matches!(block, InputWire(_)) {
                        if driver(b, d) {
                            return Err("input block backfed by internal driver".into());
                        }
                        if wire(b) {
                            for d2 in DIRS {
                                if let Some(k) = lookup(q.step(d2))
                                    && k != i
                                {
                                    let bk = blocks[k];
                                    if driver(bk, d2)
                                        || matches!(bk, Conductor(_) | InputWire(_))
                                        || wire(bk)
                                    {
                                        return Err("input wire merged with another driver".into());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut pad_pos: Vec<(Pos, usize)> = board
            .0
            .iter()
            .enumerate()
            .filter_map(|(i, &(p, b))| (b == Pad).then_some((p, i)))
            .collect();
        pad_pos.sort_by_key(|&(Pos(x, z), _)| (z, x));
        if pad_pos.len() != expected_pads {
            return Err("overlapping blocks or missing output pad".into());
        }
        let pads = pad_pos.into_iter().map(|(_, i)| i).collect();
        Ok(Self {
            blocks,
            adj,
            behind,
            pads,
            has_wire_adj,
        })
    }

    fn depth(&self) -> Result<(usize, Vec<usize>), String> {
        let n = self.blocks.len();
        let mut vals = vec![0usize; n];
        let mut next = vec![0usize; n];
        for _ in 0..=n + 15 * self.pads.len() {
            for (i, &block) in self.blocks.iter().enumerate() {
                let read = |d: Dir, rear: bool| -> usize {
                    let di = dir_idx(d);
                    let Some(j) = self.adj[i][di] else { return 0 };
                    match self.blocks[j] {
                        Solid if rear => self.behind[i][di].map_or(0, |k| vals[k]),
                        Conductor(_) | InputWire(_)
                            if wire(block) || rear || matches!(block, Repeater(_)) =>
                        {
                            vals[j]
                        }
                        Source(_) | FullBarrel if rear => vals[j],
                        b if driver(b, d) => vals[j],
                        Wire | Pad => vals[j],
                        _ => 0,
                    }
                };
                next[i] = match block {
                    Source(_) | FullBarrel | InputWire(_) | Solid => 0,
                    Repeater(d) => 1 + read(d, false),
                    Comparator(d, _) => {
                        let [x, y] = d.sides().map(|s| read(s, false));
                        1 + read(d, true).max(x).max(y)
                    }
                    Conductor(_) => DIRS
                        .into_iter()
                        .filter_map(|d| {
                            let j = self.adj[i][dir_idx(d)]?;
                            driver(self.blocks[j], d).then_some(vals[j])
                        })
                        .max()
                        .unwrap_or(0),
                    Wire | Pad => DIRS.into_iter().map(|d| read(d, false)).max().unwrap(),
                };
            }
            if next == vals {
                let max_d = *vals.iter().max().unwrap_or(&0);
                return Ok((max_d, vals));
            }
            std::mem::swap(&mut next, &mut vals);
        }
        Err("feedback through a device".into())
    }

    #[inline]
    fn read_sig<const W: usize>(
        &self,
        i: usize,
        block: Block,
        d: Dir,
        rear: bool,
        vals: &[Signal<W>],
        one: &Signal<W>,
    ) -> Signal<W> {
        let di = dir_idx(d);
        let Some(j) = self.adj[i][di] else {
            return Signal::default();
        };
        match self.blocks[j] {
            Solid if rear => self.behind[i][di].map_or_else(Signal::default, |k| vals[k]),
            Conductor(_) | InputWire(_) if wire(block) || rear || matches!(block, Repeater(_)) => {
                vals[j]
            }
            Source(_) | FullBarrel if rear => vals[j],
            b if driver(b, d) => vals[j],
            Wire | Pad if wire(block) => vals[j].apply(one, Mode::Sub),
            Wire | Pad => vals[j],
            _ => Signal::default(),
        }
    }

    fn settle_passive<const W: usize>(&self, vals: &mut [Signal<W>], one: &Signal<W>) {
        // Conductors depend only on adjacent drivers (one pass).
        for (i, &block) in self.blocks.iter().enumerate() {
            if matches!(block, Conductor(_)) {
                let mut v = Signal::default();
                for d in DIRS {
                    if let Some(j) = self.adj[i][dir_idx(d)]
                        && driver(self.blocks[j], d)
                    {
                        v = v.max(&vals[j]);
                    }
                }
                vals[i] = v;
            }
        }
        // Wires and pads settle from drivers, conductors, and adjacent wires.
        let mut next = vals.to_vec();
        let rounds = if self.has_wire_adj {
            self.blocks.len() + 15 * self.pads.len()
        } else {
            1
        };
        for _ in 0..rounds {
            let mut changed = false;
            for (i, &block) in self.blocks.iter().enumerate() {
                if wire(block) {
                    let mut v = Signal::default();
                    for d in DIRS {
                        v = v.max(&self.read_sig(i, block, d, false, vals, one));
                    }
                    if v != vals[i] {
                        changed = true;
                    }
                    next[i] = v;
                }
            }
            if !changed {
                break;
            }
            for (i, &block) in self.blocks.iter().enumerate() {
                if wire(block) {
                    vals[i] = next[i];
                }
            }
        }
    }

    fn eval_and_time<const W: usize>(
        &self,
        targets: &[Signal<W>],
        depth: usize,
        levels: &[usize],
        compute_timing: bool,
    ) -> Result<Timing, String> {
        let base = inputs_for::<W>();
        let one = base[ONE];
        let n = self.blocks.len();
        let mut vals = vec![Signal::<W>::default(); n];
        for (i, &block) in self.blocks.iter().enumerate() {
            vals[i] = match block {
                Source(id) | InputWire(id) => base[id],
                FullBarrel => base[FULL],
                _ => Signal::default(),
            };
        }
        let mut next = vals.clone();
        let mut settled = false;
        for _ in 0..=n + 15 * self.pads.len() {
            for (i, &block) in self.blocks.iter().enumerate() {
                next[i] = match block {
                    Source(id) | InputWire(id) => base[id],
                    FullBarrel => base[FULL],
                    Solid => Signal::default(),
                    Conductor(_) => {
                        let mut v = Signal::default();
                        for d in DIRS {
                            if let Some(j) = self.adj[i][dir_idx(d)]
                                && driver(self.blocks[j], d)
                            {
                                v = v.max(&vals[j]);
                            }
                        }
                        v
                    }
                    Repeater(d) => self.read_sig(i, block, d, false, &vals, &one).boost(),
                    Comparator(d, mode) => {
                        let rear = self.read_sig(i, block, d, true, &vals, &one);
                        let [s0, s1] = d
                            .sides()
                            .map(|s| self.read_sig(i, block, s, false, &vals, &one));
                        rear.apply(&s0.max(&s1), mode)
                    }
                    Wire | Pad => {
                        let mut v = Signal::default();
                        for d in DIRS {
                            v = v.max(&self.read_sig(i, block, d, false, &vals, &one));
                        }
                        v
                    }
                };
            }
            if next == vals {
                settled = true;
                break;
            }
            std::mem::swap(&mut next, &mut vals);
        }
        if !settled
            || self
                .pads
                .iter()
                .zip(targets)
                .any(|(&pad, target)| vals[pad] != *target)
        {
            return Err("physical layout does not match target table".into());
        }
        if !compute_timing {
            return Ok(Timing::default());
        }

        // Exact 512-transition discrete-tick simulation on the physical blocks.
        let p = plan(W == 8);
        let one8 = p.inputs[ONE];
        let target8: Vec<Signal<8>> = targets.iter().map(|t| t.permute::<8>(&p.curr)).collect();
        let mut cur = vec![Signal::<8>::default(); n];
        for (i, &block) in self.blocks.iter().enumerate() {
            cur[i] = match block {
                Source(id) | InputWire(id) => p.inputs[id],
                FullBarrel => p.inputs[FULL],
                Comparator(..) | Repeater(_) => vals[i].permute::<8>(&p.prev),
                _ => Signal::default(),
            };
        }
        self.settle_passive(&mut cur, &one8);

        let mut wrong = Vec::with_capacity(depth + 1);
        let mut sched = vec![[0u64; 8]; n];
        for rtick in 0..=depth {
            let mut mask = [0u64; 8];
            for (&pad, tgt) in self.pads.iter().zip(&target8) {
                let diff = cur[pad].diff_mask(tgt);
                for w in 0..8 {
                    mask[w] |= diff[w];
                }
            }
            wrong.push(mask);
            if rtick == depth {
                break;
            }
            let mut any_sched = false;
            for (i, &block) in self.blocks.iter().enumerate() {
                let v = match block {
                    Repeater(d) => self.read_sig(i, block, d, false, &cur, &one8).boost(),
                    Comparator(d, mode) => {
                        let rear = self.read_sig(i, block, d, true, &cur, &one8);
                        let [s0, s1] = d
                            .sides()
                            .map(|s| self.read_sig(i, block, s, false, &cur, &one8));
                        rear.apply(&s0.max(&s1), mode)
                    }
                    _ => {
                        sched[i] = [0u64; 8];
                        continue;
                    }
                };
                let m = v.diff_mask(&cur[i]);
                if m != [0u64; 8] {
                    any_sched = true;
                }
                sched[i] = m;
            }
            if !any_sched {
                break;
            }
            for lvl in 1..=depth {
                let mut touched = false;
                for (i, &block) in self.blocks.iter().enumerate() {
                    if levels[i] != lvl || sched[i] == [0u64; 8] {
                        continue;
                    }
                    let v = match block {
                        Repeater(d) => self.read_sig(i, block, d, false, &cur, &one8).boost(),
                        Comparator(d, mode) => {
                            let rear = self.read_sig(i, block, d, true, &cur, &one8);
                            let [s0, s1] = d
                                .sides()
                                .map(|s| self.read_sig(i, block, s, false, &cur, &one8));
                            rear.apply(&s0.max(&s1), mode)
                        }
                        _ => continue,
                    };
                    cur[i] = v.select(&cur[i], &sched[i]);
                    touched = true;
                }
                if touched {
                    self.settle_passive(&mut cur, &one8);
                }
            }
        }
        Ok(summarize_wrong(&wrong))
    }
}

pub fn check_and_time(board: &Layout, targets: &[Vec<u8>]) -> Result<(usize, Timing), String> {
    let compiled = Compiled::build(board, targets.len())?;
    let (depth, levels) = compiled.depth()?;
    let timing = if targets.iter().all(|t| t.len() == 256) {
        let sigs: Vec<Signal<4>> = targets.iter().map(|t| Signal::pack(t)).collect();
        compiled.eval_and_time(&sigs, depth, &levels, true)?
    } else if targets.iter().all(|t| t.len() == 512) {
        let sigs: Vec<Signal<8>> = targets.iter().map(|t| Signal::pack(t)).collect();
        compiled.eval_and_time(&sigs, depth, &levels, true)?
    } else {
        return Err("mismatched target lengths".into());
    };
    Ok((depth, timing))
}

#[cfg(test)]
pub fn check(board: &Layout, targets: &[[u8; 256]]) -> Result<usize, String> {
    let vecs: Vec<Vec<u8>> = targets.iter().map(|t| t.to_vec()).collect();
    check_and_time(board, &vecs).map(|(d, _)| d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        circuit::{A, B, Mode::Compare},
        layout::Pos,
    };

    #[test]
    fn even_a_stable_zero_feedback_loop_is_rejected() {
        let b = Layout(vec![
            (Pos(0, 0), Comparator(West, Compare)),
            (Pos(1, 0), Wire),
            (Pos(1, 1), Wire),
            (Pos(0, 1), Pad),
            (Pos(-1, 1), Wire),
            (Pos(-1, 0), Wire),
        ]);
        assert_eq!(
            check(&b, &[[0; 256]]),
            Err("feedback through a device".into())
        );
    }

    #[test]
    fn conductor_receives_strong_power_from_any_side() {
        let b = Layout(vec![
            (Pos(0, 0), Source(A)),
            (Pos(1, 0), Comparator(West, Compare)),
            (Pos(2, 0), Conductor(West)),
            (Pos(2, -1), Pad),
            (Pos(2, 1), Comparator(South, Compare)),
            (Pos(2, 2), Source(B)),
        ]);
        let (depth, timing) =
            check_and_time(&b, &[crate::search::table(u8::max).to_vec()]).unwrap();
        assert_eq!(depth, 1);
        assert_eq!(timing.worst, 2);
        assert_eq!(timing.total, 942); // exact match to Probe.java: 942 / 512 = 1.840 ticks!
        assert!(check(&b, &[crate::search::table(|a, _| a)]).is_err());
    }

    #[test]
    fn input_wire_cannot_be_backfed_or_shorted() {
        let bad = Layout(vec![
            (Pos(0, 0), InputWire(A)),
            (Pos(1, 0), Comparator(East, Compare)), // points west into InputWire(A)
            (Pos(2, 0), Pad),
        ]);
        assert!(check(&bad, &[crate::search::table(|a, _| a)]).is_err());
    }
}
