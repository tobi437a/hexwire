//! Decompose one analog output into two drivers of a shared dust pad.
//! A branch may keep doing useful work on both sides of the selector.
use super::*;
use crate::{
    circuit::{FULL, ONE},
    stages::{depth, merge_branches},
};
use std::collections::{BTreeMap, BTreeSet};

struct Branch<const W: usize> {
    cells: Vec<Cell>,
    signals: Vec<Signal<W>>,
}

pub(super) struct Parts<const W: usize> {
    target: Signal<W>,
    groups: BTreeMap<[u64; W], Vec<Branch<W>>>,
}

impl<const W: usize> Parts<W> {
    fn record(&mut self, cells: &[Cell], signals: &[Signal<W>], cell: Cell, value: Signal<W>) {
        if value == Signal::default() {
            return;
        }
        let Some(gaps) = value.gaps(&self.target) else {
            return;
        };
        // A useful driver must supply at least one nonzero row exactly.
        if (0..W).all(|i| value.0.iter().all(|plane| plane[i] & !gaps[i] == 0)) {
            return;
        }
        // Bound the quadratic pairing pass even for nearly constant targets.
        if self.groups.len() >= 512 && !self.groups.contains_key(&gaps) {
            return;
        }
        let group = self.groups.entry(gaps).or_default();
        if group.len() >= 24 {
            return;
        }
        let mut network = cells.to_vec();
        network.push(cell);
        if group.iter().any(|b| b.cells == network) {
            return;
        }
        let mut values = signals[INPUTS..].to_vec();
        values.push(value);
        group.push(Branch {
            cells: network,
            signals: values,
        });
    }

    pub(super) fn consider(&mut self, cells: &[Cell], signals: &[Signal<W>]) {
        let (&cell, prefix) = cells.split_last().unwrap();
        let (&value, base) = signals.split_last().unwrap();
        self.record(prefix, base, cell, value);
        for &control in if W == 16 { &[C, D][..] } else { &[C][..] } {
            let gated = base[control].apply(&value, Mode::Sub);
            self.record(
                cells,
                signals,
                Cell::Logic(Gate {
                    rear: control,
                    side: signals.len() - 1,
                    mode: Mode::Sub,
                }),
                gated,
            );
            if let Cell::Logic(g) = cell
                && g.rear == control
                && g.mode == Mode::Sub
            {
                for id in [A, B] {
                    let loss = base[id].apply(&Signal::constant(1), Mode::Sub);
                    let masked = base[control].apply(&base[g.side].max(&loss), Mode::Sub);
                    if masked != value && masked.gaps(&self.target).is_some() {
                        let mut extended = prefix.to_vec();
                        extended.push(Cell::Buffer(id, 1));
                        let mut values = base.to_vec();
                        values.push(loss);
                        self.record(&extended, &values, Cell::Dual(g, base.len()), masked);
                    }
                }
            }
            // A selector on the spare side input can silence an entire branch.
            if let Cell::Logic(g) = cell
                && g.side != control
                && g.rear != control
            {
                let masked = base[g.rear].apply(&base[g.side].max(&base[control]), g.mode);
                if masked != value {
                    self.record(prefix, base, Cell::Dual(g, control), masked)
                }
                let inv = base[FULL].apply(&base[control], Mode::Sub);
                let masked = base[g.rear].apply(&base[g.side].max(&inv), g.mode);
                if masked != value && !base.contains(&inv) {
                    let mut extended = prefix.to_vec();
                    extended.push(Cell::Logic(Gate {
                        rear: FULL,
                        side: control,
                        mode: Mode::Sub,
                    }));
                    let mut values = base.to_vec();
                    values.push(inv);
                    self.record(&extended, &values, Cell::Dual(g, base.len()), masked);
                }
            }
        }
    }

    fn place(self, targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
        let mut candidates = Candidates::default();
        let groups: Vec<_> = self.groups.into_iter().collect();
        'pairs: for (i, (left, first)) in groups.iter().enumerate() {
            for (right, second) in &groups[i + 1..] {
                // Both drivers are bounded by the target. Where one falls
                // short the other must match exactly, including mode changes.
                if (0..W).any(|w| left[w] & right[w] != 0) {
                    continue;
                }
                for x in first {
                    for y in second {
                        for share in [true, false] {
                            let (cells, _, a, b) =
                                merge_branches(&x.cells, &x.signals, &y.cells, &y.signals, share);
                            candidates.expand(cells, a, b);
                            if candidates.0.len() >= 16_384 {
                                break 'pairs;
                            }
                        }
                    }
                }
            }
        }
        candidates.route(self.target, targets, limits)
    }
}

const MAX_GRAPH: usize = 7;
#[derive(Default)]
struct Candidates(BTreeSet<(Vec<Cell>, Id, Id)>);

impl Candidates {
    // A heavily used input can be easier to place through one shared
    // comparator, or through independent readers on two faces of its stone.
    fn expand(&mut self, cells: Vec<Cell>, a: Id, b: Id) {
        if cells.len() > MAX_GRAPH {
            return;
        }
        if cells.len() <= 5 && !cells.iter().any(|c| matches!(c, Cell::Read(_))) {
            for id in [A, B, C, D] {
                for n in 1..=2 {
                    let mut alt = vec![Cell::Read(id); n];
                    let mut count = 0;
                    for cell in &cells {
                        alt.push(cell.map_inputs(|i| {
                            if i == id {
                                count += 1;
                                INPUTS + usize::from(n == 2 && count > 1)
                            } else {
                                shift(i, n)
                            }
                        }));
                    }
                    if count > 1 {
                        self.add(alt, a + n, b + n)
                    }
                }
            }
        }
        self.add(cells, a, b);
    }

    fn add(&mut self, cells: Vec<Cell>, a: Id, b: Id) {
        // External stones must be isolated from multi-hop dust. Implement
        // x-1 with a reader before the dust or with a level-one side input.
        let Some(&Cell::Buffer(id, _)) = cells.iter().find(|c| matches!(c, Cell::Buffer(A | B, 1)))
        else {
            self.0.insert((cells, a, b));
            return;
        };
        if cells.len() >= MAX_GRAPH {
            return;
        }
        for reader in [id, ONE] {
            let mut alt = vec![Cell::Read(reader)];
            for &cell in &cells {
                alt.push(if cell == Cell::Buffer(id, 1) {
                    if reader == id {
                        Cell::Buffer(INPUTS, 1)
                    } else {
                        Cell::Logic(Gate {
                            rear: id,
                            side: INPUTS,
                            mode: Mode::Sub,
                        })
                    }
                } else {
                    cell.map_inputs(|i| shift(i, 1))
                });
            }
            self.add(alt, a + 1, b + 1);
        }
    }

    fn route<const W: usize>(
        self,
        target: Signal<W>,
        targets: &[Vec<u8>],
        limits: Constraints,
    ) -> Option<Design> {
        let mut placer = Placer::for_limits(targets, limits);
        placer.fuel_per_offer = 36_000;
        if let Some(space) = &mut placer.spatial {
            space.pass_scale = 3;
        }
        let mut shortlist = Vec::new();
        for (cells, a, b) in self.0 {
            let d = depth(&cells);
            if cells.len() > limits.budget || d > limits.depth {
                continue;
            }
            // Limit the expensive timing and placement work per size.
            // Fewer connections to fixed perimeter ports are easier to route.
            let mut fan = [0usize; INPUTS];
            for c in &cells {
                let (r, s, t) = c.inputs();
                for id in Some(r)
                    .into_iter()
                    .chain(s)
                    .chain(t)
                    .filter(|&id| id < INPUTS)
                {
                    fan[id] += 1;
                }
            }
            let key = (
                cells.len(),
                fan[C] + fan[D],
                fan[A] + fan[B],
                fan[A].max(fan[B]),
            );
            shortlist.push((key, cells, a, b, d));
        }
        shortlist.sort_by_key(|v| v.0);
        let mut per_size = [0; MAX_GRAPH + 1];
        let mut queue = Vec::new();
        for (key, cells, a, b, d) in shortlist {
            per_size[cells.len()] += 1;
            if per_size[cells.len()] > 128 {
                continue;
            }
            let pad = Output {
                driver: a,
                merge: Some(b),
                loss: 0,
            };
            let t = time_network(&cells, &[pad], &[target], d);
            queue.push((
                key,
                limits.rank.score(t, cells.len(), [0, d as u32, 0]),
                cells,
                pad,
                d,
                t,
            ));
        }
        queue.sort_by_key(|v| (v.0, v.1));
        per_size.fill(0);
        for (_, _, cells, mut pad, d, t) in queue {
            let n = cells.len();
            if limits.rank.devices_first() && placer.best.as_ref().is_some_and(|b| b.devices < n) {
                break;
            }
            per_size[n] += 1;
            if per_size[n] > 32 {
                continue;
            }
            placer.offer(&cells, &[pad], d, t);
            // The first driver anchors the bounded router.
            if placer.best.is_none() {
                std::mem::swap(&mut pad.driver, pad.merge.as_mut().unwrap());
                placer.offer(&cells, &[pad], d, t);
            }
        }
        placer.best
    }
}

fn shift(id: Id, n: usize) -> Id {
    if id < INPUTS { id } else { id + n }
}

impl<const W: usize> Search<'_, W> {
    pub(super) fn select_value(
        &mut self,
        targets: &[Vec<u8>],
        limits: Constraints,
    ) -> Option<Design> {
        self.select = Some(Parts {
            target: self.target_sigs[0],
            groups: BTreeMap::new(),
        });
        for count in 1..=3 {
            self.visit(0, count, 0);
        }
        self.select.take().unwrap().place(targets, limits)
    }
}
