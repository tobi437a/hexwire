//! Split a value table on a binary output. Each branch must produce the
//! requested value on its own rows and zero everywhere else, so one dust
//! junction can combine them. Supports both single-repeater flags (with
//! cross-branch common subexpression sharing) and merged flags (e.g.
//! carry-generate | carry-propagate for 3-input full adders/subtractors).
use crate::{
    circuit::{A, B, C, FULL, Gate, INPUTS, Id, Mode, ONE, ZERO},
    design::{Cell, Constraints, Design, InputMode, Output, RankMode},
    fabric::Placer,
    search::Signal,
    settled::{Timing, inputs_for, time_network},
};

pub const MAX_DEVICES: usize = 24;

type Candidate<const N: usize> = (Vec<Cell>, [Output; N], usize, usize, Timing);

#[derive(Clone, Copy)]
enum Mask {
    None,
    Side,
    RearFlag, // sub(flag, x)
    Both(Id, Mode),
}

#[derive(Clone)]
struct Low<const W: usize> {
    cells: Vec<Cell>,
    signals: Vec<Signal<W>>,
    mask: Mask,
}

#[derive(Clone)]
struct High<const W: usize> {
    cells: Vec<Cell>,
    signals: Vec<Signal<W>>,
    loss: u8,
    invert: bool,
}

#[derive(Clone)]
struct FlagPart<const W: usize> {
    cells: Vec<Cell>,
    signals: Vec<Signal<W>>,
    mask: [u64; W],
}

#[derive(Clone)]
struct ExtBranch<const W: usize> {
    cells: Vec<Cell>,
    signals: Vec<Signal<W>>,
    mask: Mask,
    loss: u8,
}

pub struct Branches<const W: usize> {
    flag: Signal<W>,
    low: Signal<W>,
    high: Signal<W>,
    off: Vec<Low<W>>,
    on: Vec<High<W>>,
    flag_parts: Vec<FlagPart<W>>,
}

impl<const W: usize> Branches<W> {
    pub fn new(flag: &[u8], value: &[u8]) -> Option<Self> {
        if !flag.iter().all(|v| matches!(v, 0 | 15)) {
            return None;
        }
        let split = |level: u8| -> Signal<W> {
            let rows: Vec<u8> = flag
                .iter()
                .zip(value)
                .map(|(&f, &v)| if f == level { v } else { 0 })
                .collect();
            Signal::pack(&rows)
        };
        let low = split(0);
        let high = split(15);
        if low == Signal::default() || high == Signal::default() {
            return None;
        }
        Some(Self {
            flag: Signal::pack(flag),
            low,
            high,
            off: Vec::new(),
            on: Vec::new(),
            flag_parts: Vec::new(),
        })
    }

    pub fn new_single_flag(flag: &[u8]) -> Option<Self> {
        if !flag.iter().all(|v| matches!(v, 0 | 15)) {
            return None;
        }
        Some(Self {
            flag: Signal::pack(flag),
            low: Signal::default(),
            high: Signal::default(),
            off: Vec::new(),
            on: Vec::new(),
            flag_parts: Vec::new(),
        })
    }

    pub fn place_single_flag(self, targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
        let mut placer = Placer::new(
            targets,
            limits.size,
            limits.inputs,
            limits.flow,
            limits.rank,
        );
        let target_sigs = [Signal::<W>::pack(&targets[0])];
        let mut cands: Vec<Candidate<1>> = Vec::new();
        let parts = &self.flag_parts;
        for i in 0..parts.len() {
            for j in i + 1..parts.len() {
                if (0..W).all(|w| parts[i].mask[w] & parts[j].mask[w] == 0) {
                    for share in [true, false] {
                        let (cells, _, d1, d2) = merge_branches(
                            &parts[i].cells,
                            &parts[i].signals,
                            &parts[j].cells,
                            &parts[j].signals,
                            share,
                        );
                        let devs = cells.iter().filter(|c| c.is_device()).count();
                        if devs > limits.budget || cells.len() > MAX_DEVICES {
                            continue;
                        }
                        let d = depth(&cells);
                        if d > limits.depth {
                            continue;
                        }
                        let pads = [Output {
                            driver: d1,
                            merge: Some(d2),
                            loss: 0,
                        }];
                        let timing = time_network::<W>(&cells, &pads, &target_sigs, d);
                        cands.push((cells, pads, d, devs, timing));
                    }
                }
            }
        }
        cands.sort_by_key(|(_, _, d, devs, t)| match limits.rank {
            RankMode::Latency | RankMode::Compact => {
                (*devs as u32, u32::from(t.worst), t.total, *d as u32)
            }
            RankMode::Fast => (u32::from(t.worst), t.total, *devs as u32, *d as u32),
        });
        cands.dedup_by(|a, b| {
            a.0 == b.0 && a.1[0].driver == b.1[0].driver && a.1[0].merge == b.1[0].merge
        });
        placer.fuel_per_offer = 240_000;
        for (cells, pads, d, devs, timing) in &cands {
            if placer.best.is_some() {
                let best = placer.best_score();
                let can_beat = match limits.rank {
                    RankMode::Latency => {
                        (*devs as u32, u32::from(timing.worst), timing.total)
                            <= (best.0, best.1, best.2)
                    }
                    RankMode::Compact => (*devs as u32) <= best.0,
                    RankMode::Fast => {
                        (u32::from(timing.worst), timing.total, *devs as u32)
                            <= (best.0, best.1, best.2)
                    }
                };
                if !can_beat {
                    break;
                }
            }
            placer.offer(cells, pads, *d, *timing);
        }
        placer.best
    }

    fn record_part(&mut self, cells: Vec<Cell>, signals: Vec<Signal<W>>, mask: [u64; W]) {
        let out = *signals.last().unwrap();
        if out == Signal::default() {
            return;
        }
        // Must cover at least one row where flag == 15 (otherwise useless in a merge).
        let flag_ones = self.flag.0[0];
        if (0..W).all(|w| (flag_ones[w] & !mask[w]) == 0) {
            return;
        }
        // Keep up to 2 shortest/distinct implementations per coverage mask.
        let same_mask: Vec<usize> = self
            .flag_parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.mask == mask)
            .map(|(i, _)| i)
            .collect();
        if let Some(&idx) = same_mask
            .iter()
            .find(|&&i| self.flag_parts[i].cells == cells)
        {
            let _ = idx;
            return;
        }
        if same_mask.len() >= 12 {
            let new_key = (cells.len(), depth(&cells));
            if let Some(&worst) = same_mask.iter().max_by_key(|&&i| {
                (
                    self.flag_parts[i].cells.len(),
                    depth(&self.flag_parts[i].cells),
                )
            }) && new_key
                < (
                    self.flag_parts[worst].cells.len(),
                    depth(&self.flag_parts[worst].cells),
                )
            {
                self.flag_parts[worst] = FlagPart {
                    cells,
                    signals,
                    mask,
                };
            }
            return;
        }
        self.flag_parts.push(FlagPart {
            cells,
            signals,
            mask,
        });
    }

    pub fn consider(&mut self, cells: &[Cell], signals: &[Signal<W>], levels: &[Signal<W>; 16]) {
        let n = cells.len();
        let x = &signals[INPUTS + n - 1];
        let sigs = signals[INPUTS..INPUTS + n].to_vec();

        let mut accept = |mask| {
            self.off.push(Low {
                cells: cells.to_vec(),
                signals: sigs.clone(),
                mask,
            })
        };
        if *x == self.low {
            accept(Mask::None);
        } else if x.apply(&self.flag, Mode::Sub) == self.low {
            accept(Mask::Side);
        }
        let sides = x.max(&self.flag);
        let rears: &[Id] = if W == 8 {
            &[A, B, C, FULL, ONE]
        } else {
            &[A, B, FULL, ONE]
        };
        for &r in rears {
            for mode in [Mode::Sub, Mode::Compare] {
                let plain = signals[r].apply(x, mode);
                let masked = signals[r].apply(&sides, mode);
                if masked == self.low && plain != masked {
                    accept(Mask::Both(r, mode));
                }
            }
        }
        // Single-repeater flag: one wire fork supplies both the flag repeater
        // and the attenuated (or direct) high branch.
        if x.boost() == self.flag {
            for loss in 0..15u8 {
                let tail = if loss == 0 {
                    *x
                } else {
                    x.apply(&levels[loss as usize], Mode::Sub)
                };
                for (invert, result) in [(false, tail), (true, self.flag.apply(&tail, Mode::Sub))] {
                    if result == self.high {
                        self.on.push(High {
                            cells: cells.to_vec(),
                            signals: sigs.clone(),
                            loss,
                            invert,
                        });
                    }
                }
            }
        }
        // Merged-flag parts (needed when flag is a dust merge such as G | (P & Cin)).
        if W == 8 {
            if let Some(mask) = x.gaps(&self.flag) {
                self.record_part(cells.to_vec(), sigs.clone(), mask);
            }
            let boosted = x.boost();
            if boosted != *x
                && let Some(mask) = boosted.gaps(&self.flag)
            {
                let mut c2 = cells.to_vec();
                let mut s2 = sigs.clone();
                c2.push(Cell::Boost(INPUTS + n - 1));
                s2.push(boosted);
                self.record_part(c2, s2, mask);
            }
            // Carry/borrow-propagate pattern: sub(C, repeat(x)) uses C at the rear
            // so even barrel-input circuits need no reader for C here.
            let prop = signals[C].apply(&boosted, Mode::Sub);
            if prop != Signal::default()
                && let Some(mask) = prop.gaps(&self.flag)
            {
                let mut c2 = cells.to_vec();
                let mut s2 = sigs;
                let b_id = INPUTS + c2.len();
                c2.push(Cell::Boost(INPUTS + n - 1));
                s2.push(boosted);
                c2.push(sub(C, b_id));
                s2.push(prop);
                self.record_part(c2, s2, mask);
            }
        }
    }

    pub fn place(
        self,
        targets: &[Vec<u8>],
        flag_index: usize,
        limits: Constraints,
    ) -> Option<Design> {
        let mut placer = Placer::new(
            targets,
            limits.size,
            limits.inputs,
            limits.flow,
            limits.rank,
        );
        placer.interior = limits.internal_flag.then_some(flag_index);
        let target_sigs: Vec<Signal<W>> = targets.iter().map(|t| Signal::pack(t)).collect();

        // Collect all valid single-flag candidates, score exact ticks, sort best-first.
        let mut candidates: Vec<Candidate<2>> = Vec::new();
        for on in &self.on {
            for off in &self.off {
                let shared_flag = on.invert || !matches!(off.mask, Mask::None);
                for share_cse in [true, false] {
                    for duplicate in [false, true] {
                        if duplicate && !shared_flag {
                            continue;
                        }
                        let (cells, mut pads) = combine_single(on, off, duplicate, share_cse);
                        let devs = cells.iter().filter(|c| c.is_device()).count();
                        if devs > limits.budget || cells.len() > MAX_DEVICES + 2 {
                            continue;
                        }
                        if flag_index == 0 {
                            pads.swap(0, 1);
                        }
                        let d = depth(&cells);
                        if d > limits.depth {
                            continue;
                        }
                        let timing = time_network::<W>(&cells, &pads, &target_sigs, d);
                        candidates.push((cells, pads, d, devs, timing));
                    }
                }
            }
        }

        // If single-flag candidates exist, try them first in best-score order.
        if !candidates.is_empty() {
            let cap = if limits.inputs == InputMode::Wire || W == 8 {
                25_000
            } else {
                usize::MAX
            };
            placer.fuel_per_offer = cap;
            offer_sorted(&mut placer, candidates.clone(), limits.rank);
            if placer.best.is_none() && cap != usize::MAX {
                placer.fuel_per_offer = 150_000;
                offer_sorted(&mut placer, candidates, limits.rank);
            }
            if placer.best.is_some() && limits.rank != RankMode::Fast {
                return placer.best;
            }
        }

        // Merged-flag path (e.g. full adder / full subtractor with carry/borrow-in).
        if W == 8 && !self.flag_parts.is_empty() {
            let merged = self.build_merged_candidates(flag_index, &target_sigs, limits);
            placer.fuel_per_offer = 25_000;
            offer_sorted(&mut placer, merged.clone(), limits.rank);
            if placer.best.is_none() {
                placer.fuel_per_offer = 150_000;
                offer_sorted(&mut placer, merged, limits.rank);
            }
        }

        placer.best
    }

    fn build_merged_candidates(
        &self,
        flag_index: usize,
        target_sigs: &[Signal<W>],
        limits: Constraints,
    ) -> Vec<Candidate<2>> {
        let base_inputs = inputs_for::<W>();
        // Pair complementary flag parts to build minimal merged-flag base networks.
        struct FlagNet<const W: usize> {
            cells: Vec<Cell>,
            signals: Vec<Signal<W>>,
            flag_id: Id,
            devices: usize,
        }
        let mut nets: Vec<FlagNet<W>> = Vec::new();
        let parts = &self.flag_parts;
        for i in 0..parts.len() {
            for j in i + 1..parts.len() {
                if (0..W).all(|w| parts[i].mask[w] & parts[j].mask[w] == 0) {
                    for share in [true, false] {
                        let (mut cells, mut signals, d1, d2) = merge_branches(
                            &parts[i].cells,
                            &parts[i].signals,
                            &parts[j].cells,
                            &parts[j].signals,
                            share,
                        );
                        let flag_id = INPUTS + cells.len();
                        cells.push(Cell::Merge(d1, d2));
                        signals.push(self.flag);
                        let devices = cells.iter().filter(|c| c.is_device()).count();
                        if devices + 2 <= limits.budget {
                            nets.push(FlagNet {
                                cells,
                                signals,
                                flag_id,
                                devices,
                            });
                        }
                    }
                }
            }
        }
        nets.sort_by_key(|n| (n.devices, depth(&n.cells)));
        let mut unique: Vec<FlagNet<W>> = Vec::new();
        for net in nets {
            if unique.len() >= 16 {
                break;
            }
            if unique
                .iter()
                .any(|u| u.devices == net.devices && u.cells == net.cells)
            {
                continue;
            }
            unique.push(net);
        }

        let mut out = Vec::new();
        let ext_max = if limits.inputs == InputMode::Wire {
            3
        } else {
            4
        };
        for net in &unique {
            let mut full_sigs = Vec::with_capacity(INPUTS + net.signals.len());
            full_sigs.extend_from_slice(&base_inputs);
            full_sigs.extend_from_slice(&net.signals);
            let (highs, lows) = search_extensions(
                &full_sigs,
                net.flag_id,
                self.flag,
                self.high,
                self.low,
                ext_max,
                limits.inputs,
            );
            for hi in &highs {
                for lo in &lows {
                    for share_cse in [true, false] {
                        for dup_flag in [false, true] {
                            let Some((cells, mut pads)) = combine_merged(
                                &net.cells,
                                &net.signals,
                                net.flag_id,
                                hi,
                                lo,
                                share_cse,
                                dup_flag,
                            ) else {
                                continue;
                            };
                            let devs = cells.iter().filter(|c| c.is_device()).count();
                            if devs > limits.budget || cells.len() > MAX_DEVICES + 3 {
                                continue;
                            }
                            if flag_index == 0 {
                                pads.swap(0, 1);
                            }
                            let d = depth(&cells);
                            if d > limits.depth {
                                continue;
                            }
                            let timing = time_network::<W>(&cells, &pads, target_sigs, d);
                            out.push((cells, pads, d, devs, timing));
                        }
                    }
                }
            }
        }
        out
    }
}

fn offer_sorted(placer: &mut Placer, mut candidates: Vec<Candidate<2>>, rank: RankMode) {
    candidates.sort_by_key(|(_, _, d, devs, t)| match rank {
        RankMode::Latency => (*devs as u32, u32::from(t.worst), t.total, *d as u32),
        RankMode::Compact => (*devs as u32, u32::from(t.worst), t.total, *d as u32),
        RankMode::Fast => (u32::from(t.worst), t.total, *devs as u32, *d as u32),
    });
    candidates.dedup_by(|a, b| {
        a.0 == b.0
            && a.1[0].driver == b.1[0].driver
            && a.1[0].merge == b.1[0].merge
            && a.1[1].driver == b.1[1].driver
    });
    for (cells, pads, d, devs, timing) in candidates {
        // Early stop once no remaining candidate can beat the best found score.
        if placer.best.is_some() {
            let best = placer.best_score();
            let can_beat = match rank {
                RankMode::Latency => {
                    (devs as u32, u32::from(timing.worst), timing.total) <= (best.0, best.1, best.2)
                }
                RankMode::Compact => (devs as u32) <= best.0,
                RankMode::Fast => {
                    (u32::from(timing.worst), timing.total, devs as u32) <= (best.0, best.1, best.2)
                }
            };
            if !can_beat {
                break;
            }
        }
        placer.offer(&cells, &pads, d, timing);
    }
}

fn search_extensions<const W: usize>(
    base_sigs: &[Signal<W>],
    flag_id: Id,
    flag: Signal<W>,
    high: Signal<W>,
    low: Signal<W>,
    max_ext: usize,
    input_mode: InputMode,
) -> (Vec<ExtBranch<W>>, Vec<ExtBranch<W>>) {
    let base_len = base_sigs.len();
    let sigs = base_sigs.to_vec();
    let cells = Vec::with_capacity(max_ext);
    let mut highs = Vec::new();
    let lows = Vec::new();
    let rears: &[Id] = if W == 8 {
        &[A, B, C, FULL, ONE]
    } else {
        &[A, B, FULL, ONE]
    };

    // Check if an existing signal in `base_sigs` already matches high or low.
    for &x in &sigs[INPUTS..base_len] {
        if x == high {
            highs.push(ExtBranch {
                cells: Vec::new(),
                signals: Vec::new(),
                mask: Mask::None,
                loss: 0,
            });
        }
    }
    struct ExtCtx<'a, const W: usize> {
        base_len: usize,
        flag_id: Id,
        flag: Signal<W>,
        high: Signal<W>,
        low: Signal<W>,
        rears: &'a [Id],
        input_mode: InputMode,
        cells: Vec<Cell>,
        sigs: Vec<Signal<W>>,
        highs: Vec<ExtBranch<W>>,
        lows: Vec<ExtBranch<W>>,
    }

    impl<const W: usize> ExtCtx<'_, W> {
        fn check_match(&mut self) {
            let x = *self.sigs.last().unwrap();
            let ext_sigs = self.sigs[self.base_len..].to_vec();
            if x == self.high {
                self.highs.push(ExtBranch {
                    cells: self.cells.clone(),
                    signals: ext_sigs.clone(),
                    mask: Mask::None,
                    loss: 0,
                });
            } else if self.flag.apply(&x, Mode::Sub) == self.high {
                self.highs.push(ExtBranch {
                    cells: self.cells.clone(),
                    signals: ext_sigs.clone(),
                    mask: Mask::RearFlag,
                    loss: 0,
                });
            }
            if x == self.low {
                self.lows.push(ExtBranch {
                    cells: self.cells.clone(),
                    signals: ext_sigs.clone(),
                    mask: Mask::None,
                    loss: 0,
                });
            } else if x.apply(&self.flag, Mode::Sub) == self.low {
                self.lows.push(ExtBranch {
                    cells: self.cells.clone(),
                    signals: ext_sigs.clone(),
                    mask: Mask::Side,
                    loss: 0,
                });
            }
            let sides = x.max(&self.flag);
            for &r in self.rears {
                for mode in [Mode::Sub, Mode::Compare] {
                    let plain = self.sigs[r].apply(&x, mode);
                    let masked = self.sigs[r].apply(&sides, mode);
                    if masked == self.low && plain != masked {
                        self.lows.push(ExtBranch {
                            cells: self.cells.clone(),
                            signals: ext_sigs.clone(),
                            mask: Mask::Both(r, mode),
                            loss: 0,
                        });
                    }
                }
            }
        }

        fn try_c(&mut self, cell: Cell, val: Signal<W>, depth_left: usize, sinks: u32) {
            if val == Signal::default() {
                return;
            }
            if !matches!(cell, Cell::Read(_)) && self.sigs.contains(&val) {
                return;
            }
            let ext_n = self.cells.len();
            let (r, s, _) = cell.inputs();
            let used_ext = (if r >= self.base_len {
                1u32 << (r - self.base_len)
            } else {
                0
            }) | s.map_or(0, |id| {
                if id >= self.base_len {
                    1u32 << (id - self.base_len)
                } else {
                    0
                }
            });
            if ext_n > 0 && used_ext & (1 << (ext_n - 1)) == 0 && cell < self.cells[ext_n - 1] {
                return;
            }
            let next_sinks = (sinks & !used_ext) | (1 << ext_n);
            if next_sinks.count_ones() as usize > depth_left {
                return;
            }
            self.cells.push(cell);
            self.sigs.push(val);
            if depth_left == 1 {
                if next_sinks.count_ones() == 1 {
                    self.check_match();
                }
            } else {
                self.dfs(depth_left - 1, next_sinks);
            }
            self.cells.pop();
            self.sigs.pop();
        }

        fn dfs(&mut self, depth_left: usize, sinks: u32) {
            let next_id = self.sigs.len();
            if self.input_mode == InputMode::Barrel {
                for inp in [A, B, C] {
                    let val = self.sigs[inp];
                    if !self.sigs[INPUTS..].contains(&val) {
                        self.try_c(Cell::Read(inp), val, depth_left, sinks);
                    }
                }
            }
            let mut sides: Vec<Id> = (INPUTS..next_id).filter(|&id| id != self.flag_id).collect();
            if self.input_mode == InputMode::Wire {
                sides.extend([A, B, C]);
            }
            for side in sides {
                let side_sig = self.sigs[side];
                for rear in 0..next_id {
                    if rear == ZERO || rear == side || rear == self.flag_id {
                        continue;
                    }
                    for mode in [Mode::Sub, Mode::Compare] {
                        let val = self.sigs[rear].apply(&side_sig, mode);
                        self.try_c(
                            Cell::Logic(Gate { rear, side, mode }),
                            val,
                            depth_left,
                            sinks,
                        );
                    }
                }
            }
        }
    }

    let mut ctx = ExtCtx {
        base_len,
        flag_id,
        flag,
        high,
        low,
        rears,
        input_mode,
        cells,
        sigs,
        highs,
        lows,
    };
    for count in 1..=max_ext {
        if !ctx.highs.is_empty() && !ctx.lows.is_empty() && count > 3 {
            break;
        }
        ctx.dfs(count, 0);
    }
    ctx.highs.sort_by_key(|b| b.cells.len());
    ctx.lows.sort_by_key(|b| b.cells.len());
    ctx.highs.truncate(6);
    ctx.lows.truncate(6);
    (ctx.highs, ctx.lows)
}

fn append_with_cse<const W: usize>(
    cells: &mut Vec<Cell>,
    signals: &mut Vec<Signal<W>>,
    src_cells: &[Cell],
    src_signals: &[Signal<W>],
    base_len: usize,
    share_cse: bool,
) -> Option<Id> {
    if src_cells.is_empty() {
        return None;
    }
    let mut map = vec![0usize; base_len + src_cells.len()];
    for (i, slot) in map.iter_mut().enumerate().take(base_len) {
        *slot = i;
    }
    for (k, (&c, &sig)) in src_cells.iter().zip(src_signals).enumerate() {
        let remap = |id: Id| map[id];
        let remapped = match c {
            Cell::Read(r) => Cell::Read(r),
            Cell::Boost(r) => Cell::Boost(remap(r)),
            Cell::Buffer(r, loss) => Cell::Buffer(remap(r), loss),
            Cell::Logic(g) => Cell::Logic(Gate {
                rear: remap(g.rear),
                side: remap(g.side),
                ..g
            }),
            Cell::Dual(g, o) => Cell::Dual(
                Gate {
                    rear: remap(g.rear),
                    side: remap(g.side),
                    ..g
                },
                remap(o),
            ),
            Cell::Merge(a, b) => Cell::Merge(remap(a), remap(b)),
        };
        if share_cse
            && let Some(pos) = signals.iter().position(|&existing| existing == sig)
            && !matches!(cells[pos], Cell::Merge(..))
        {
            map[base_len + k] = INPUTS + pos;
            continue;
        }
        let id = INPUTS + cells.len();
        cells.push(remapped);
        signals.push(sig);
        map[base_len + k] = id;
    }
    Some(map[base_len + src_cells.len() - 1])
}

fn merge_branches<const W: usize>(
    c1: &[Cell],
    s1: &[Signal<W>],
    c2: &[Cell],
    s2: &[Signal<W>],
    share: bool,
) -> (Vec<Cell>, Vec<Signal<W>>, Id, Id) {
    let mut cells = c1.to_vec();
    let mut signals = s1.to_vec();
    let d1 = INPUTS + cells.len() - 1;
    let d2 = append_with_cse(&mut cells, &mut signals, c2, s2, INPUTS, share).unwrap();
    (cells, signals, d1, d2)
}

fn combine_merged<const W: usize>(
    net_cells: &[Cell],
    net_signals: &[Signal<W>],
    flag_id: Id,
    hi: &ExtBranch<W>,
    lo: &ExtBranch<W>,
    share_cse: bool,
    dup_flag: bool,
) -> Option<(Vec<Cell>, [Output; 2])> {
    let base_len = INPUTS + net_cells.len();
    let mut cells = net_cells.to_vec();
    let mut signals = net_signals.to_vec();

    let hx = append_with_cse(
        &mut cells,
        &mut signals,
        &hi.cells,
        &hi.signals,
        base_len,
        share_cse,
    )?;
    let high_id = match hi.mask {
        Mask::None => {
            if hi.loss > 0 {
                push(&mut cells, Cell::Buffer(hx, hi.loss))
            } else {
                hx
            }
        }
        Mask::RearFlag => {
            signals.push(Signal::default());
            push(&mut cells, sub(flag_id, hx))
        }
        _ => return None,
    };

    let lx = append_with_cse(
        &mut cells,
        &mut signals,
        &lo.cells,
        &lo.signals,
        base_len,
        share_cse,
    )?;
    let low_id = match lo.mask {
        Mask::None => lx,
        Mask::Side => push(&mut cells, sub(lx, flag_id)),
        Mask::Both(rear, mode) => push(
            &mut cells,
            Cell::Dual(
                Gate {
                    rear,
                    side: lx,
                    mode,
                },
                flag_id,
            ),
        ),
        Mask::RearFlag => return None,
    };

    let flag_out = if dup_flag {
        push(&mut cells, Cell::Boost(flag_id))
    } else {
        flag_id
    };
    let pads = [
        Output {
            driver: low_id,
            merge: Some(high_id),
            loss: 0,
        },
        Output {
            driver: flag_out,
            merge: None,
            loss: 0,
        },
    ];
    Some((cells, pads))
}

pub fn depth(cells: &[Cell]) -> usize {
    let mut d = [0usize; INPUTS + MAX_DEVICES + 4];
    for (i, c) in cells.iter().enumerate() {
        let (r, s, t) = c.inputs();
        let max_in = Some(r)
            .into_iter()
            .chain(s)
            .chain(t)
            .map(|id| d[id])
            .max()
            .unwrap();
        d[INPUTS + i] = if c.is_device() { 1 + max_in } else { max_in };
    }
    *d.iter().max().unwrap()
}

// The two searches number their devices independently. Share identical signals
// across branches when `share_cse` is enabled to eliminate redundant gates.
fn combine_single<const W: usize>(
    on: &High<W>,
    off: &Low<W>,
    duplicate: bool,
    share_cse: bool,
) -> (Vec<Cell>, [Output; 2]) {
    let mut cells = on.cells.clone();
    let mut signals = on.signals.clone();
    let source = INPUTS + cells.len() - 1;
    let control = push(&mut cells, Cell::Boost(source));
    signals.push(on.signals.last().unwrap().boost());
    let tail = if on.loss == 0 {
        source
    } else {
        signals.push(Signal::default());
        push(&mut cells, Cell::Buffer(source, on.loss))
    };
    let high = if on.invert {
        signals.push(Signal::default());
        push(&mut cells, sub(control, tail))
    } else {
        tail
    };
    let x = append_with_cse(
        &mut cells,
        &mut signals,
        &off.cells,
        &off.signals,
        INPUTS,
        share_cse,
    )
    .unwrap();
    let low = match off.mask {
        Mask::None => x,
        Mask::Side => push(&mut cells, sub(x, control)),
        Mask::Both(rear, mode) => push(
            &mut cells,
            Cell::Dual(
                Gate {
                    rear,
                    side: x,
                    mode,
                },
                control,
            ),
        ),
        Mask::RearFlag => unreachable!(),
    };
    let flag_driver = if duplicate {
        push(&mut cells, Cell::Boost(source))
    } else {
        control
    };
    let pads = [
        Output {
            driver: low,
            merge: Some(high),
            loss: 0,
        },
        Output {
            driver: flag_driver,
            merge: None,
            loss: 0,
        },
    ];

    (cells, pads)
}

fn sub(rear: Id, side: Id) -> Cell {
    Cell::Logic(Gate {
        rear,
        side,
        mode: Mode::Sub,
    })
}

fn push(cells: &mut Vec<Cell>, c: Cell) -> Id {
    cells.push(c);
    INPUTS + cells.len() - 1
}
