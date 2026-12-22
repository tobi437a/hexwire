//! A library indexed by function, independent of source names and placement.
//! Intern by the complete truth vector. A cheaper equivalent definition
//! replaces a node for every consumer. Only reachable nodes get routed.
use crate::{
    circuit::{A, B, C, D, FULL, Gate, INPUTS, Id, Mode, ONE, ZERO},
    design::{Cell, Constraints, Design, InputMode, Output},
    fabric::Placer,
    search::Signal,
    settled::{Timing, inputs_for},
    stages::{MAX_DEVICES, depth},
};
use std::collections::HashMap;

#[derive(Clone)]
struct Library<const W: usize> {
    values: Vec<Signal<W>>,
    cells: Vec<Cell>,
    cost: Vec<usize>,
    cache: HashMap<Signal<W>, Id>,
    constants: [Signal<W>; 16],
    torches: bool,
    dust: bool,
}

fn sub(rear: Id, side: Id) -> Cell {
    Cell::Logic(Gate {
        rear,
        side,
        mode: Mode::Sub,
    })
}

impl<const W: usize> Library<W> {
    fn new(torches: bool, dust: bool) -> Self {
        let values = inputs_for::<W>().to_vec();
        let mut lib = Self {
            cache: HashMap::new(),
            values,
            cells: vec![],
            cost: vec![0; INPUTS],
            constants: std::array::from_fn(|i| Signal::constant(i as u8)),
            torches,
            dust,
        };
        for id in 0..INPUTS {
            lib.cache.entry(lib.values[id]).or_insert(id);
        }
        // Enumerate small arithmetic kernels, including complemented operands.
        let mut operands = vec![A, B, FULL, ONE];
        for r in [A, B] {
            operands.push(lib.add(sub(FULL, r)));
        }
        let mut seeds = operands.clone();
        for &r in &operands {
            for &s in &operands {
                if r == s {
                    continue;
                }
                for mode in [Mode::Sub, Mode::Compare] {
                    seeds.push(lib.add(Cell::Logic(Gate {
                        rear: r,
                        side: s,
                        mode,
                    })));
                }
            }
        }
        for x in seeds {
            for y in [A, B, FULL] {
                lib.add(sub(y, x));
            }
            if x >= INPUTS {
                lib.add(Cell::Boost(x));
            }
        }
        // Merge both input orders. This discovers distance on raw and
        // transformed operands without looking for a specific target.
        for (i, &x) in operands.iter().enumerate() {
            for &y in &operands[i + 1..] {
                let left = lib.add(sub(x, y));
                let right = lib.add(sub(y, x));
                lib.add(Cell::Merge(left, right));
                lib.add(Cell::Merge(x, y));
            }
        }
        lib
    }

    fn add(&mut self, c: Cell) -> Id {
        let v = c.eval(&self.values, &self.constants);
        let (r, s, t) = c.inputs();
        let cost = 1 + self.cost[r] + s.map_or(0, |x| self.cost[x]) + t.map_or(0, |x| self.cost[x]);
        if let Some(&id) = self.cache.get(&v) {
            if cost < self.cost[id] {
                self.cost[id] = cost;
                self.cells[id - INPUTS] = c;
            }
            return id;
        }
        let id = self.values.len();
        self.values.push(v);
        self.cost.push(cost);
        self.cells.push(c);
        self.cache.insert(v, id);
        id
    }

    fn invert(&mut self, x: Id) -> Id {
        if self.torches {
            self.add(Cell::Torch(x))
        } else {
            let on = self.add(Cell::Boost(x));
            self.add(sub(FULL, on))
        }
    }

    // Return a signal which is zero exactly inside the requested interval.
    fn outside(&mut self, x: Id, lo: u8, hi: u8) -> Id {
        let below = if lo == 0 {
            ZERO
        } else {
            let k = self.add(Cell::Level(lo));
            self.add(sub(k, x))
        };
        let above = match hi {
            15 => ZERO,
            0 => x,
            n if self.dust => self.add(Cell::Loss(x, n)),
            n => {
                let k = self.add(Cell::Level(n));
                self.add(sub(x, k))
            }
        };
        if below == ZERO {
            above
        } else if above == ZERO {
            below
        } else {
            self.add(Cell::Merge(below, above))
        }
    }

    // Find a projection f = interval(g). Unreachable strengths are don't-cares.
    fn range(&mut self, t: Signal<W>) -> Option<Id> {
        if t != t.boost() {
            return None;
        }
        let mut ids: Vec<_> = (0..self.values.len()).collect();
        ids.sort_by_key(|&id| self.cost[id]);
        for id in ids {
            if matches!(id, FULL | ONE | ZERO) {
                continue;
            }
            let v = self.values[id];
            let mut sets = [0u16; 2];
            for i in 0..W * 64 {
                sets[usize::from(t.at(i) != 0)] |= 1 << v.at(i);
                if sets[0] & sets[1] != 0 {
                    break;
                }
            }
            if sets[0] & sets[1] != 0 {
                continue;
            }
            for inside in if sets[0] & 1 != 0 { [0, 1] } else { [1, 0] } {
                let mask = sets[inside];
                if mask == 0 {
                    continue;
                }
                let lo = mask.trailing_zeros() as u8;
                let hi = 15 - mask.leading_zeros() as u8;
                if (u16::MAX << lo) & (u16::MAX >> (15 - hi)) & sets[1 - inside] != 0 {
                    continue;
                }
                let bad = self.outside(id, lo, hi);
                return Some(if inside == 1 {
                    self.invert(bad)
                } else {
                    self.add(Cell::Boost(bad))
                });
            }
        }
        None
    }

    fn mux(&mut self, flag: Id, off: Id, on: Id) -> Id {
        if off == on {
            return off;
        }
        let low = self.add(sub(off, flag));
        let inv = self.add(sub(FULL, flag));
        let high = self.add(sub(on, inv));
        self.add(Cell::Merge(low, high))
    }

    fn solve(&mut self, table: &[u8]) -> Option<Id> {
        let t = Signal::pack(&table.repeat(W * 64 / table.len()));
        if let Some(&x) = self.cache.get(&t) {
            return Some(x);
        }
        if table.len() > 256 {
            let (l, h) = table.split_at(table.len() / 2);
            let off = self.solve(l)?;
            let on = self.solve(h)?;
            return Some(self.mux(if table.len() == 512 { C } else { D }, off, on));
        }
        if let Some(x) = self.range(t) {
            return Some(x);
        }
        // An internal predicate can select any two library expressions.
        // Only the active rows of each branch need to agree.
        let misses: Vec<_> = self.values.iter().map(|s| s.diff_mask(&t)).collect();
        for flag in INPUTS..self.values.len() {
            let v = self.values[flag];
            if v != v.boost() {
                continue;
            }
            let branch = |on: bool| {
                (0..misses.len())
                    .filter(|&x| {
                        (0..W).all(|i| {
                            let active = if on { v.0[0][i] } else { !v.0[0][i] };
                            misses[x][i] & active == 0
                        })
                    })
                    .min_by_key(|&x| self.cost[x])
            };
            if let (Some(off), Some(on)) = (branch(false), branch(true)) {
                return Some(self.mux(flag, off, on));
            }
        }
        None
    }
}

// A physical input may need an isolating reader to drive side ports or
// a passive join. Try both ways without duplicating an input block.
struct Net<'a> {
    lib: &'a [Cell],
    map: HashMap<Id, Id>,
    cells: Vec<Cell>,
    readers: usize,
}

impl Net<'_> {
    fn emit(&mut self, x: Id) -> Id {
        if let Some(&id) = self.map.get(&x) {
            return id;
        }
        let c = if x >= INPUTS {
            self.lib[x - INPUTS].map_inputs(|r| self.emit(r))
        } else if matches!(x, FULL | ONE) {
            Cell::Level(if x == FULL { 15 } else { 1 })
        } else if matches!(x, A | B) && self.readers & (1 << x) != 0 {
            Cell::Read(x)
        } else {
            return x;
        };
        let id = INPUTS + self.cells.len();
        self.cells.push(c);
        if !matches!(x, A | B) || self.readers & (4 << x) == 0 {
            self.map.insert(x, id);
        }
        id
    }
}

pub(super) fn route<const W: usize>(targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
    place(networks::<W>(targets, limits), targets, limits)
}

/// Large networks can exceed the exact router. Place them approximately.
pub(super) fn weave<const W: usize>(
    targets: &[Vec<u8>],
    circuit: Option<&crate::circuit::Circuit>,
    limits: Constraints,
) -> Option<Design> {
    let mut options = networks::<W>(targets, limits);
    if let Some(c) = circuit {
        let cells: Vec<_> = c.gates.iter().copied().map(Cell::Logic).collect();
        variants(&cells, &[c.output], limits, &mut options);
    }
    let nets: Vec<_> = options.into_iter().map(|(_, c, p)| (c, p)).collect();
    crate::weave::weave::<W>(
        &nets,
        targets,
        Constraints {
            height: Some(crate::weave::HEIGHT),
            budget: 200,
            depth: 100,
            ..limits
        },
        60_000,
    )
}

fn networks<const W: usize>(targets: &[Vec<u8>], limits: Constraints) -> Vec<OptionNet> {
    let mut options = vec![];
    let library = Library::<W>::new(limits.torches, false);
    for dust in [false, true] {
        let mut lib = library.clone();
        lib.dust = dust;
        let Some(roots) = targets
            .iter()
            .map(|t| lib.solve(t))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        variants(&lib.cells, &roots, limits, &mut options);
    }
    options
}

pub(super) fn route_circuit(
    c: &crate::circuit::Circuit,
    targets: &[Vec<u8>],
    limits: Constraints,
) -> Option<Design> {
    let cells: Vec<_> = c.gates.iter().copied().map(Cell::Logic).collect();
    let mut options = vec![];
    variants(&cells, &[c.output], limits, &mut options);
    place(options, targets, limits)
}

type OptionNet = (usize, Vec<Cell>, Vec<Output>);

fn variants(cells: &[Cell], roots: &[Id], limits: Constraints, options: &mut Vec<OptionNet>) {
    // Low bits request readers for A and B. The next two bits
    // allow a separate reader on each branch of the same input.
    for readers in [0, 1, 2, 3, 5, 10, 7, 11, 15] {
        if limits.inputs == InputMode::Barrel && readers & 3 != 3 {
            continue;
        }
        let mut net = Net {
            lib: cells,
            cells: vec![],
            map: HashMap::new(),
            readers,
        };
        let mut pads = vec![];
        for &root in roots {
            let mut driver = net.emit(root);
            if driver < INPUTS {
                let c = match driver {
                    ZERO => Cell::Level(0),
                    x => Cell::Read(x),
                };
                driver = INPUTS + net.cells.len();
                net.cells.push(c);
            }
            pads.push(Output {
                driver,
                merge: None,
                loss: 0,
            });
        }
        let cells = net.cells;
        let n = cells.iter().filter(|c| c.is_device()).count();
        if cells.len() > MAX_DEVICES || n > limits.budget || depth(&cells) > limits.depth {
            continue;
        }
        if cells.iter().any(|c| matches!(c, Cell::Loss(..))) && n < limits.budget {
            let buffered: Vec<_> = cells
                .iter()
                .map(|&c| {
                    if let Cell::Loss(r, n) = c {
                        Cell::Buffer(r, n)
                    } else {
                        c
                    }
                })
                .collect();
            let count = buffered.iter().filter(|c| c.is_device()).count();
            if count <= limits.budget && depth(&buffered) <= limits.depth {
                options.push((count, buffered, pads.clone()));
            }
        }
        let item = (n, cells, pads);
        if !options.contains(&item) {
            options.push(item);
        }
    }
}

fn place(mut options: Vec<OptionNet>, targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
    options.sort_by_key(|v| v.0);
    let mut placer = Placer::for_limits(targets, limits);
    placer.fuel_per_offer = 120_000;
    for (n, cells, pads) in options {
        if limits.rank.devices_first() && placer.best.as_ref().is_some_and(|d| d.devices < n) {
            break;
        }
        placer.offer(&cells, &pads, depth(&cells), Timing::default());
    }
    placer.best
}

// Test whole equivalence classes of (A,B), not just a sample of each.
pub(super) fn projections(targets: &[Vec<u8>]) -> Vec<(Vec<u8>, Vec<[u8; 16]>)> {
    let lib = Library::<4>::new(false, false);
    let mut ids: Vec<_> = (0..lib.values.len()).collect();
    ids.sort_by_key(|&i| lib.cost[i]);
    let mut matches = vec![];
    for id in ids {
        if matches!(id, FULL | ONE | ZERO | C | D) {
            continue;
        }
        let v = lib.values[id];
        let mut maps = vec![[0; 16]; targets.len()];
        let mut seen = 0u16;
        if (0..256).all(|i| {
            let k = v.at(i) as usize;
            let fresh = seen & (1 << k) == 0;
            seen |= 1 << k;
            maps.iter_mut().zip(targets).all(|(m, t)| {
                if fresh {
                    m[k] = t[i];
                }
                m[k] == t[i]
            })
        }) {
            matches.push(((0..256).map(|i| v.at(i)).collect(), maps));
            if matches.len() == 4 {
                break;
            }
        }
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        search::table,
        specs::{builtin, design_builtin},
    };

    #[test]
    fn every_closed_interval_and_distance() {
        for dust in [false, true] {
            let base = Library::<4>::new(true, dust);
            let check = |t: [u8; 256]| {
                let mut lib = base.clone();
                let x = lib.solve(&t).unwrap();
                assert_eq!(lib.values[x], Signal::pack(&t));
            };
            for lo in 0..16 {
                check(builtin(&format!("within:{lo}")).unwrap());
                for hi in lo..16 {
                    check(builtin(&format!("range:{lo}:{hi}")).unwrap());
                }
            }
        }
    }

    #[test]
    fn recursive_cofactors_and_internal_guards() {
        let mut lib = Library::<16>::new(true, true);
        let t = design_builtin("alu-mix").unwrap();
        let x = lib.solve(&t).unwrap();
        assert_eq!(lib.values[x], Signal::pack(&t));
        let mut lib = Library::<4>::new(false, false);
        let t = table(|a, b| if a > b { 15 - b } else { a });
        let x = lib.solve(&t).unwrap();
        assert_eq!(lib.values[x], Signal::pack(&t));
    }

    #[test]
    fn cheaper_equivalent_replaces_the_shared_driver() {
        let mut lib = Library::<4>::new(false, false);
        let expensive = lib.add(Cell::Level(9));
        let x = lib.add(sub(A, expensive));
        let y = lib.add(Cell::Boost(x));
        assert_eq!(x, lib.add(Cell::Loss(A, 9)));
        assert_eq!(lib.cells[x - INPUTS], Cell::Loss(A, 9));
        assert_eq!(lib.cells[y - INPUTS], Cell::Boost(x));
    }
}
