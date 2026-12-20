//! A target-directed, bounded alternative to exhaustive DAG enumeration.
//! Classes are keyed by exact semantics, so congruent expressions share
//! an ID without needing a separate union/find or a sampled fingerprint.
use super::*;
use std::collections::HashMap;

pub const MAX: usize = 12;
const WIDTH: usize = 96;

struct Classes {
    signals: Vec<Signal>,
    ids: HashMap<Signal, usize>,
    forms: Vec<Vec<Gate>>,
}

impl Classes {
    fn new() -> Self {
        let signals = crate::settled::inputs_for::<4>().to_vec();
        let ids = (0..=ZERO).map(|i| (signals[i], i)).collect();
        Self {
            signals,
            ids,
            forms: vec![vec![]; INPUTS],
        }
    }

    fn eval(&self, g: Gate) -> Signal {
        self.signals[g.rear].apply(&self.signals[g.side], g.mode)
    }

    fn add(&mut self, g: Gate) -> usize {
        let value = self.eval(g);
        let id = *self.ids.entry(value).or_insert_with(|| {
            self.signals.push(value);
            self.forms.push(vec![]);
            self.forms.len() - 1
        });
        if id >= INPUTS && id != g.rear && id != g.side && !self.forms[id].contains(&g) {
            self.forms[id].push(g);
        }
        id
    }

    // Meet in the middle at a subtractor. For a fixed rear, the side is
    // determined exactly on every positive target row. Zero rows constrain
    // it by inequality, checked together after the hash join.
    fn join(&mut self, target: Signal) {
        let mask = target.diff_mask(&Signal::default());
        let key = |v: Signal| v.select(&Signal::default(), &mask);
        let mut sides = HashMap::<_, Vec<_>>::new();
        let end = self.signals.len();
        for (i, &v) in self.signals.iter().enumerate() {
            sides.entry(key(v)).or_default().push(i);
        }
        for rear in 0..end {
            let r = self.signals[rear];
            if target.gaps(&r).is_none() {
                continue;
            }
            let need = key(r.apply(&target, Mode::Sub));
            if let Some(matches) = sides.get(&need) {
                for &side in matches {
                    let g = sub(rear, side);
                    if self.eval(g) == target {
                        self.add(g);
                    }
                }
            }
        }
    }

    // A nonzero test can be much easier to discover than its 0/15
    // encoding. cmp(15-x,15) is 15 exactly at x=0.
    fn predicates(&mut self, target: Signal) {
        for id in (0..self.signals.len()).filter(|&i| !matches!(i, C | D)) {
            let v = self.signals[id];
            if v.boost() != target && v.torch() != target {
                continue;
            }
            let rear = self.add(sub(FULL, id));
            let zero = self.add(Gate {
                rear,
                side: FULL,
                mode: Mode::Compare,
            });
            if v.boost() == target {
                self.add(sub(FULL, zero));
            }
        }
    }

    // Saturate bounded equivalences before extraction. Truncated subtraction
    // permits swapping successive deductions, and x-(x-y) = y-(y-x).
    fn saturate(&mut self) {
        let mut fuel = 4096;
        loop {
            let before = self.forms.iter().map(Vec::len).sum::<usize>();
            for id in (INPUTS..self.forms.len()).rev() {
                for g in self.forms[id].clone() {
                    if g.mode != Mode::Sub {
                        continue;
                    }
                    for h in self.forms[g.rear].clone() {
                        if h.mode == Mode::Sub {
                            let inner = self.add(sub(h.rear, g.side));
                            let v = self.add(sub(inner, h.side));
                            debug_assert_eq!(v, id);
                        }
                    }
                    for h in self.forms[g.side].clone() {
                        if h.mode == Mode::Sub && h.rear == g.rear {
                            let inner = self.add(sub(h.side, g.rear));
                            let v = self.add(sub(h.side, inner));
                            debug_assert_eq!(v, id);
                        }
                    }
                    fuel -= 1;
                    if fuel == 0 {
                        return;
                    }
                }
            }
            if self.forms.iter().map(Vec::len).sum::<usize>() == before {
                return;
            }
        }
    }

    // Positive costs prevent cycles even when an equality mentions its
    // own class. Extract by tree cost and depth, then share DAG nodes.
    fn extract(&self, root: usize) -> Circuit {
        let mut best = vec![(usize::MAX, 0, Gate::default()); self.forms.len()];
        best[..INPUTS].fill((0, 0, Gate::default()));
        loop {
            let mut changed = false;
            for (id, forms) in self.forms.iter().enumerate() {
                for &g in forms {
                    let (a, b) = (best[g.rear], best[g.side]);
                    let cost = a.0.saturating_add(b.0).saturating_add(1);
                    let item = (cost, 1 + a.1.max(b.1), g);
                    if item < best[id] {
                        best[id] = item;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        fn emit(
            i: usize,
            best: &[(usize, usize, Gate)],
            ids: &mut [Option<usize>],
            out: &mut Vec<Gate>,
        ) -> usize {
            if i < INPUTS {
                return i;
            }
            if let Some(id) = ids[i] {
                return id;
            }
            let g = best[i].2;
            let rear = emit(g.rear, best, ids, out);
            let side = emit(g.side, best, ids, out);
            let id = INPUTS + out.len();
            ids[i] = Some(id);
            out.push(Gate { rear, side, ..g });
            id
        }
        let mut gates = vec![];
        let output = emit(root, &best, &mut vec![None; best.len()], &mut gates);
        Circuit {
            gates,
            outputs: vec![output],
        }
    }
}

fn sub(rear: usize, side: usize) -> Gate {
    Gate {
        rear,
        side,
        mode: Mode::Sub,
    }
}

pub fn solve(spec: &Spec, max: usize) -> Option<Circuit> {
    let mut lib = Classes::new();
    let target = Signal::pack(spec);
    let inverse = lib.signals[FULL].apply(&target, Mode::Sub);
    let binary = target == target.boost();
    if let Some(&id) = lib.ids.get(&target) {
        return Some(lib.extract(id));
    }
    let mut frontier = vec![A, B, FULL, ONE];
    for _ in 0..max {
        let start = lib.signals.len();
        let mut next = vec![];
        for &x in &frontier {
            for y in (0..start.min(128))
                .filter(|i| !matches!(*i, C | D | ZERO))
                .chain(frontier.iter().copied().filter(|&i| i >= 128))
            {
                // Both operand orders are generated below. A pair within
                // the same frontier only needs to be visited once.
                if x == y || (x > y && frontier.contains(&y)) {
                    continue;
                }
                for (rear, side) in [(x, y), (y, x)] {
                    for mode in [Mode::Sub, Mode::Compare] {
                        let g = Gate { rear, side, mode };
                        let v = lib.eval(g);
                        if !lib.ids.contains_key(&v) || v == target {
                            let distance = |goal: &Signal| {
                                v.diff_mask(goal)
                                    .iter()
                                    .map(|m| m.count_ones())
                                    .sum::<u32>()
                            };
                            let misses = distance(&target).min(distance(&inverse) + 1);
                            next.push((misses, g));
                        }
                    }
                }
            }
        }
        next.sort_unstable();
        for (_, g) in next {
            lib.add(g);
            if lib.signals.len() >= start + WIDTH {
                break;
            }
        }
        lib.join(target);
        if !lib.ids.contains_key(&target) {
            lib.join(inverse);
            if let Some(&v) = lib.ids.get(&inverse) {
                lib.add(sub(FULL, v));
            }
            if binary {
                lib.predicates(target);
            }
        }
        if let Some(&id) = lib.ids.get(&target) {
            lib.saturate();
            let c = lib.extract(id);
            if c.gates.len() <= max {
                return Some(c);
            }
        }
        frontier = (start..lib.signals.len()).collect();
        if frontier.is_empty() {
            break;
        }
        frontier.truncate(WIDTH);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn joins_halves_and_rejects_bad_zero_rows() {
        let mut lib = Classes::new();
        let inner = lib.add(sub(A, B));
        let target = Signal::pack(&table(u8::min));
        lib.join(target);
        let id = lib.ids[&target];
        assert!(lib.forms[id].contains(&sub(A, inner)));
        lib.saturate();
        let other = lib.ids[&lib.eval(sub(B, A))];
        assert!(lib.forms[id].contains(&sub(B, other)));
        let mut bad = table(u8::min);
        bad[255] = 0;
        let t = Signal::pack(&bad);
        lib.join(t);
        assert!(!lib.ids.contains_key(&t));
    }

    #[test]
    fn bounded_solutions_are_verified() {
        for name in ["min", "max", "sat-add", "excess", "abs", "carry"] {
            let t = crate::specs::builtin(name).unwrap();
            let c = solve(&t, 6).unwrap_or_else(|| panic!("no solution for {name}"));
            crate::specs::verify(&c, &[t]).unwrap();
            assert!(solve(&t, 1).is_none());
        }
        let wrap = crate::specs::builtin("wrap").unwrap();
        let c = solve(&wrap, MAX).expect("wrapping sum");
        assert!(c.gates.len() <= MAX);
        crate::specs::verify(&c, &[wrap]).unwrap();
    }
}
