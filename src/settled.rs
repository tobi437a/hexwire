//! Independent verification and discrete-tick timing of placed physical layouts.
//! Evaluates all 256, 512 or 1024 input states in bit-parallel and
//! simulates batches of 512 transitions at 2 game ticks per timed device.
use crate::{
    circuit::{INPUTS, Mode},
    design::{Cell, Output},
    layout::{
        Block::{self, *},
        Dir, Layout,
    },
    physical::Compiled,
    search::{Signal, table, table3},
};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timing {
    pub worst: u16,
    pub total: u32,
    pub trials: u32,
    pub glitches: Glitches,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Glitches {
    pub trials: u32,
    pub extra: u32,
}

// Each pad has one free change in lanes where its endpoints differ. Charging
// subsequent changes immediately keeps the partial score a lower bound.
struct PadTrace {
    previous: Signal<8>,
    free: [u64; 8],
}

impl PadTrace {
    fn new(previous: Signal<8>, target: &Signal<8>) -> Self {
        Self {
            previous,
            free: previous.diff_mask(target),
        }
    }

    fn sample(&mut self, value: Signal<8>, glitches: &mut Glitches, seen: &mut [u64; 8]) {
        for (i, changed) in self.previous.diff_mask(&value).into_iter().enumerate() {
            let extra = changed & !self.free[i];
            self.free[i] &= !changed;
            glitches.extra += extra.count_ones();
            glitches.trials += (extra & !seen[i]).count_ones();
            seen[i] |= extra;
        }
        self.previous = value;
    }
}

impl Timing {
    fn combine(self, batch: Self) -> Self {
        Self {
            worst: self.worst.max(batch.worst),
            total: self.total + batch.total,
            trials: self.trials + batch.trials,
            glitches: Glitches {
                trials: self.glitches.trials + batch.glitches.trials,
                extra: self.glitches.extra + batch.glitches.extra,
            },
        }
    }

    pub fn mean(self) -> f64 {
        f64::from(self.total) / f64::from(self.trials.max(1))
    }
}

pub fn wire(b: Block) -> bool {
    b.dust()
}

pub fn driver(b: Block, d: Dir) -> bool {
    matches!(b, Comparator(f, _) | Repeater(f) if f == d)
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
        JavaRng::new(439).shuffle(&mut order);
        curr.copy_from_slice(&order);
    }
    let mut prev = [0usize; 512];
    prev[1..].copy_from_slice(&curr[..511]);
    let inputs = if three_input {
        inputs_for::<8>().map(|v| v.permute(&curr))
    } else {
        inputs_for::<4>().map(|v| v.permute(&curr))
    };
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
    if W == 16 {
        let signal = |f: fn(usize) -> u8| Signal::pack(&(0..1024).map(f).collect::<Vec<_>>());
        [
            signal(|i| (i / 16 % 16) as u8),
            signal(|i| (i % 16) as u8),
            Signal::constant(15),
            Signal::constant(1),
            Signal::default(),
            signal(|i| (i / 256 % 2 * 15) as u8),
            signal(|i| (i / 512 * 15) as u8),
        ]
    } else if W == 4 {
        [
            Signal::pack(&table(|a, _| a)),
            Signal::pack(&table(|_, b| b)),
            Signal::constant(15),
            Signal::constant(1),
            Signal::default(),
            Signal::default(),
            Signal::default(),
        ]
    } else {
        [
            Signal::pack(&table3(|a, _, _| a)),
            Signal::pack(&table3(|_, b, _| b)),
            Signal::constant(15),
            Signal::constant(1),
            Signal::default(),
            Signal::pack(&table3(|_, _, c| c)),
            Signal::default(),
        ]
    }
}

pub(crate) fn plans(rows: usize) -> &'static [TransitionPlan] {
    static FOUR: OnceLock<[TransitionPlan; 2]> = OnceLock::new();
    if rows != 1024 {
        return std::slice::from_ref(plan(rows == 512));
    }
    FOUR.get_or_init(|| {
        let mut order: Vec<_> = (0..1024).collect();
        JavaRng::new(443).shuffle(&mut order);
        let inputs = inputs_for::<16>();
        std::array::from_fn(|batch| {
            let start = 512 * batch;
            let curr = std::array::from_fn(|i| order[start + i]);
            let prev = std::array::from_fn(|i| (start + i).checked_sub(1).map_or(0, |j| order[j]));
            TransitionPlan {
                prev,
                curr,
                inputs: inputs.map(|s| s.permute(&curr)),
            }
        })
    })
}

fn summarize_wrong(wrong: &[[u64; 8]], glitches: Glitches) -> Timing {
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
        glitches,
    }
}

/// Pre-placement timing estimate. The logical DAG lacks physical diode
/// priorities and neighbor order, so this assumes level order.
/// Used to prune slower networks before running 2D placement.
pub(crate) fn time_network<const W: usize>(
    cells: &[Cell],
    pads: &[Output],
    targets: &[Signal<W>],
    depth: usize,
) -> Timing {
    let base = inputs_for::<W>();
    let constants: [Signal<W>; 16] = std::array::from_fn(|k| Signal::constant(k as u8));
    let mut settled = vec![Signal::<W>::default(); INPUTS + cells.len()];
    settled[..INPUTS].copy_from_slice(&base);
    for (i, &cell) in cells.iter().enumerate() {
        settled[INPUTS + i] = match cell {
            Cell::Read(r) => settled[r],
            Cell::Torch(r) => settled[r].torch(),
            Cell::Boost(r) => settled[r].boost(),
            Cell::Buffer(r, loss) => settled[r].apply(&constants[loss as usize], Mode::Sub),
            Cell::Logic(g) => settled[g.rear].apply(&settled[g.side], g.mode),
            Cell::Dual(g, o) => settled[g.rear].apply(&settled[g.side].max(&settled[o]), g.mode),
            Cell::Merge(a, b) => settled[a].max(&settled[b]),
        };
    }

    plans(W * 64).iter().fold(Timing::default(), |total, p| {
        total.combine(time_network_batch(cells, pads, targets, depth, &settled, p))
    })
}

fn time_network_batch<const W: usize>(
    cells: &[Cell],
    pads: &[Output],
    targets: &[Signal<W>],
    depth: usize,
    settled: &[Signal<W>],
    p: &TransitionPlan,
) -> Timing {
    let const8: [Signal<8>; 16] = std::array::from_fn(|k| Signal::constant(k as u8));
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
            Cell::Torch(r) => vals[r].torch(),
            Cell::Boost(r) => vals[r].boost(),
            Cell::Buffer(r, loss) => vals[r].apply(&const8[loss as usize], Mode::Sub),
            Cell::Logic(g) => vals[g.rear].apply(&vals[g.side], g.mode),
            Cell::Dual(g, o) => vals[g.rear].apply(&vals[g.side].max(&vals[o]), g.mode),
            Cell::Merge(a, b) => vals[a].max(&vals[b]),
        }
    };

    let mut wrong = Vec::with_capacity(depth + 1);
    let mut traces: Vec<_> = targets
        .iter()
        .zip(&target8)
        .map(|(t, goal)| PadTrace::new(t.permute(&p.prev), goal))
        .collect();
    let mut glitches = Glitches::default();
    let mut seen = [0; 8];
    let mut sched = vec![[0u64; 8]; cells.len()];
    for rtick in 0..=depth {
        let mut mask = [0u64; 8];
        for ((pad, tgt), trace) in pads.iter().zip(&target8).zip(&mut traces) {
            let mut val = cur[pad.driver];
            if let Some(other) = pad.merge {
                val = val.max(&cur[other]);
            }
            if pad.loss > 0 {
                val = val.apply(&const8[pad.loss as usize], Mode::Sub);
            }
            trace.sample(val, &mut glitches, &mut seen);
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
    summarize_wrong(&wrong, glitches)
}

impl Compiled {
    fn eval_and_time<const W: usize>(
        &self,
        targets: &[Signal<W>],
        competitive: impl Fn(Timing) -> bool,
    ) -> Result<Timing, String> {
        let settled = self.settled(&inputs_for::<W>());
        if self
            .pads
            .iter()
            .zip(targets)
            .any(|(&i, t)| settled[i] != *t)
        {
            return Err("physical layout does not match target table".into());
        }
        let mut total = Timing::default();
        for p in plans(W * 64) {
            let batch = self.time_batch(&settled, targets, p, |t| competitive(total.combine(t)))?;
            total = total.combine(batch);
        }
        Ok(total)
    }

    fn time_batch<const W: usize>(
        &self,
        settled: &[Signal<W>],
        targets: &[Signal<W>],
        p: &TransitionPlan,
        competitive: impl Fn(Timing) -> bool,
    ) -> Result<Timing, String> {
        let target8: Vec<Signal<8>> = targets.iter().map(|t| t.permute(&p.curr)).collect();
        let mut wrong = Vec::with_capacity(self.levels.len() + 1);
        let mut traces: Vec<_> = targets
            .iter()
            .zip(&target8)
            .map(|(t, goal)| PadTrace::new(t.permute(&p.prev), goal))
            .collect();
        let mut glitches = Glitches::default();
        let mut seen = [0; 8];
        let complete = self.simulate(settled, &p.prev, &p.inputs, |vals| {
            let mut mask = [0; 8];
            for ((&pad, tgt), trace) in self.pads.iter().zip(&target8).zip(&mut traces) {
                trace.sample(vals[pad], &mut glitches, &mut seen);
                for (m, diff) in mask.iter_mut().zip(vals[pad].diff_mask(tgt)) {
                    *m |= diff;
                }
            }
            wrong.push(mask);
            // Each lane's last incorrect tick can only move later. This
            // bounds both peak and total even when outputs glitch.
            competitive(summarize_wrong(&wrong, glitches))
        });
        if !complete {
            return Err("timing bound exceeded".into());
        }
        if wrong.last() != Some(&[0; 8]) {
            return Err("physical layout did not settle within the depth bound".into());
        }
        Ok(summarize_wrong(&wrong, glitches))
    }

    pub fn check_bounded(
        &self,
        targets: &[Vec<u8>],
        competitive: impl Fn(Timing) -> bool,
    ) -> Result<Timing, String> {
        if targets.is_empty() {
            return Err("expected at least one target table".into());
        }
        if targets.iter().all(|t| t.len() == 256) {
            let sigs: Vec<Signal<4>> = targets.iter().map(|t| Signal::pack(t)).collect();
            self.eval_and_time(&sigs, competitive)
        } else if targets.iter().all(|t| t.len() == 512) {
            let sigs: Vec<Signal<8>> = targets.iter().map(|t| Signal::pack(t)).collect();
            self.eval_and_time(&sigs, competitive)
        } else if targets.iter().all(|t| t.len() == 1024) {
            let sigs: Vec<Signal<16>> = targets.iter().map(|t| Signal::pack(t)).collect();
            self.eval_and_time(&sigs, competitive)
        } else {
            Err("mismatched target lengths".into())
        }
    }

    pub fn ranked(
        mut self,
        targets: &[Vec<u8>],
        robust: bool,
        competitive: impl Fn(Timing) -> bool,
    ) -> Result<Timing, String> {
        let mut timing = self.check_bounded(targets, &competitive)?;
        if robust {
            self.reverse_ties();
            let other = self.check_bounded(targets, |alt| {
                competitive(Timing {
                    glitches: timing.glitches.max(alt.glitches),
                    ..timing
                })
            })?;
            // Compare whole runs. Latency always refers to the normal order.
            timing.glitches = timing.glitches.max(other.glitches);
        }
        Ok(timing)
    }
}

pub fn check_and_time(board: &Layout, targets: &[Vec<u8>]) -> Result<(usize, Timing), String> {
    rank_layout(board, targets, false)
}

pub fn rank_layout(
    board: &Layout,
    targets: &[Vec<u8>],
    robust: bool,
) -> Result<(usize, Timing), String> {
    let compiled = Compiled::build(board, targets.len())?;
    Ok((
        compiled.levels.len(),
        compiled.ranked(targets, robust, |_| true)?,
    ))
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
        layout::{Dir::*, Pos},
    };

    #[test]
    fn four_mode_schedule_is_one_continuous_permutation() {
        let mut previous = 0;
        let mut seen = [false; 1024];
        for p in plans(1024) {
            for (lane, &row) in p.curr.iter().enumerate() {
                assert_eq!(p.prev[lane], previous);
                assert!(!seen[row]);
                seen[row] = true;
                let [a, b, _, _, _, c, d] = p.inputs.map(|s| usize::from(s.at(lane)));
                assert_eq!(row, 512 * (d / 15) + 256 * (c / 15) + 16 * a + b);
                previous = row;
            }
        }
        assert!(seen.into_iter().all(|v| v));
    }

    #[test]
    fn charge_each_extra_pad_change_but_each_affected_trial_only_once() {
        let value = |a, b| {
            let mut rows = [0; 512];
            rows[0] = a;
            rows[511] = b;
            Signal::<8>::pack(&rows)
        };
        let mut a = PadTrace::new(value(0, 0), &value(7, 0));
        let mut b = PadTrace::new(value(0, 0), &value(15, 15));
        let mut seen = [0; 8];
        let mut glitches = Glitches::default();
        a.sample(value(3, 0), &mut glitches, &mut seen);
        b.sample(value(15, 0), &mut glitches, &mut seen);
        b.sample(value(15, 15), &mut glitches, &mut seen);
        assert_eq!(glitches, Glitches::default()); // Independent arrival times.
        a.sample(value(7, 2), &mut glitches, &mut seen);
        assert_eq!(
            glitches,
            Glitches {
                trials: 2,
                extra: 2
            }
        );
        a.sample(value(7, 0), &mut glitches, &mut seen);
        b.sample(value(0, 15), &mut glitches, &mut seen);
        b.sample(value(15, 15), &mut glitches, &mut seen);
        assert_eq!(
            glitches,
            Glitches {
                trials: 2,
                extra: 5
            }
        );
    }

    #[test]
    fn even_a_stable_zero_feedback_loop_is_rejected() {
        let b = Layout(vec![
            (Pos(0, 0, 0), Comparator(West, Compare)),
            (Pos(1, 0, 0), Wire),
            (Pos(1, 0, 1), Wire),
            (Pos(0, 0, 1), Pad),
            (Pos(-1, 0, 1), Wire),
            (Pos(-1, 0, 0), Wire),
        ]);
        assert_eq!(
            check(&b, &[[0; 256]]),
            Err("feedback through a device".into())
        );
    }

    #[test]
    fn torch_feedback_is_cut_by_an_insulating_support() {
        let mut board = Layout(vec![
            (Pos(0, 0, 0), Solid),
            (Pos(0, 1, 0), Torch),
            (Pos(1, 1, 0), Pad),
            (Pos(1, 0, 1), Wire),
            (Pos(1, 0, 2), Wire),
            (Pos(0, 0, 2), Wire),
            (Pos(0, 0, 1), Repeater(South)),
        ]);
        assert_eq!(
            check(&board, &[[15; 256]]),
            Err("feedback through a device".into())
        );
        board.0[0].1 = TopSlab;
        assert_eq!(check(&board, &[[15; 256]]), Ok(2));
    }

    #[test]
    fn conductor_receives_strong_power_from_any_side() {
        let b = Layout(vec![
            (Pos(0, 0, 0), Source(A)),
            (Pos(1, 0, 0), Comparator(West, Compare)),
            (Pos(2, 0, 0), Conductor(West)),
            (Pos(2, 0, -1), Pad),
            (Pos(2, 0, 1), Comparator(South, Compare)),
            (Pos(2, 0, 2), Source(B)),
        ]);
        let (depth, timing) =
            check_and_time(&b, &[crate::search::table(u8::max).to_vec()]).unwrap();
        assert_eq!(depth, 1);
        assert_eq!(timing.worst, 2);
        assert_eq!(timing.glitches, Glitches::default());
        assert_eq!(timing.total, 942); // exact match to Probe.java: 942 / 512 = 1.840 ticks!
        assert!(check(&b, &[crate::search::table(|a, _| a)]).is_err());
    }

    #[test]
    fn physical_timing_bound_stops_on_first_uncompetitive_frame() {
        let layout = Layout(vec![
            (Pos(0, 0, 0), Source(A)),
            (Pos(1, 0, 0), Comparator(West, Compare)),
            (Pos(2, 0, 0), Wire),
            (Pos(3, 0, 0), Comparator(West, Compare)),
            (Pos(4, 0, 0), Pad),
        ]);
        let targets = [table(|a, _| a).to_vec()];
        let c = Compiled::build(&layout, 1).unwrap();
        let samples = std::cell::RefCell::new(Vec::new());
        let result = c.check_bounded(&targets, |t| {
            samples.borrow_mut().push(t.worst);
            t.worst < 4
        });
        assert_eq!(result, Err("timing bound exceeded".into()));
        assert_eq!(samples.into_inner(), [2, 4]);
        assert_eq!(c.check_bounded(&targets, |_| true).unwrap().worst, 4);
    }

    #[test]
    fn input_wire_cannot_be_backfed_or_shorted() {
        let bad = Layout(vec![
            (Pos(0, 0, 0), InputWire(A)),
            (Pos(1, 0, 0), Comparator(East, Compare)), // points west into InputWire(A)
            (Pos(2, 0, 0), Pad),
        ]);
        assert!(check(&bad, &[crate::search::table(|a, _| a)]).is_err());
    }
}
