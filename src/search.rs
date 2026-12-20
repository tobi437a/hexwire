use crate::circuit::{A, B, C, Circuit, D, FULL, Gate, INPUTS, Mode, ONE, ZERO};

pub const LIMIT: usize = 6;
const SLOTS: usize = INPUTS + 2 * LIMIT;
pub type Spec = [u8; 256];

pub fn table(f: impl Fn(u8, u8) -> u8) -> Spec {
    std::array::from_fn(|i| f((i / 16) as u8, (i % 16) as u8))
}

pub fn table3(f: impl Fn(u8, u8, u8) -> u8) -> Vec<u8> {
    (0..512)
        .map(|i| f(((i / 16) % 16) as u8, (i % 16) as u8, 15 * (i >= 256) as u8))
        .collect()
}

// Four bit planes, each carrying W * 64 input combinations (256 for A/B, doubled per control).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Signal<const W: usize = 4>(pub [[u64; W]; 4]);

impl<const W: usize> Default for Signal<W> {
    fn default() -> Self {
        Self([[0; W]; 4])
    }
}

impl<const W: usize> Signal<W> {
    pub(crate) fn constant(value: u8) -> Self {
        Self(std::array::from_fn(|bit| {
            [0u64.wrapping_sub(u64::from((value >> bit) & 1)); W]
        }))
    }

    pub(crate) fn at(&self, row: usize) -> u8 {
        self.0.iter().rev().fold(0, |n, plane| {
            2 * n + ((plane[row / 64] >> (row % 64)) & 1) as u8
        })
    }

    pub(crate) fn pack(spec: &[u8]) -> Self {
        assert_eq!(spec.len(), W * 64);
        let mut s = Self::default();
        for (i, &v) in spec.iter().enumerate() {
            assert!(v < 16);
            for (bit, plane) in s.0.iter_mut().enumerate() {
                plane[i / 64] |= u64::from((v >> bit) & 1) << (i % 64);
            }
        }
        s
    }

    #[inline]
    pub(crate) fn apply(&self, side: &Self, mode: Mode) -> Self {
        let mut out = Self::default();
        for word in 0..W {
            let mut borrow = 0;
            for bit in 0..4 {
                let a = self.0[bit][word];
                let b = side.0[bit][word];
                out.0[bit][word] = match mode {
                    Mode::Sub => a ^ b ^ borrow,
                    Mode::Compare => a,
                };
                borrow = (!a & b) | (!(a ^ b) & borrow);
            }
            // Underflow means rear < side. Both modes return zero there.
            for plane in &mut out.0 {
                plane[word] &= !borrow;
            }
        }
        out
    }

    // Both side inputs on a comparator participate in the same maximum.
    #[inline]
    pub(crate) fn max(&self, other: &Self) -> Self {
        let mut result = Self::default();
        for word in 0..W {
            let mut select = 0;
            for bit in 0..4 {
                let a = self.0[bit][word];
                let b = other.0[bit][word];
                select = (a & !b) | (!(a ^ b) & select);
            }
            for bit in 0..4 {
                result.0[bit][word] = (self.0[bit][word] & select) | (other.0[bit][word] & !select);
            }
        }
        result
    }

    // A dust junction takes the stronger signal independently in each row.
    // If neither driver exceeds the target, at least one must equal it.
    pub(crate) fn gaps(&self, target: &Self) -> Option<[u64; W]> {
        let mut gaps = [0; W];
        for (word, gap) in gaps.iter_mut().enumerate() {
            let mut greater = 0;
            for bit in (0..4).rev() {
                let a = self.0[bit][word];
                let b = target.0[bit][word];
                greater |= a & !b & !*gap;
                *gap |= a ^ b;
            }
            if greater != 0 {
                return None;
            }
        }
        Some(gaps)
    }

    #[inline]
    pub(crate) fn boost(&self) -> Self {
        let powered = std::array::from_fn(|i| self.0.iter().fold(0, |v, plane| v | plane[i]));
        Self([powered; 4])
    }

    #[inline]
    pub(crate) fn torch(&self) -> Self {
        Self([self.boost().0[0].map(|word| !word); 4])
    }

    #[inline]
    pub(crate) fn diff_mask(&self, other: &Self) -> [u64; W] {
        std::array::from_fn(|w| {
            (0..4).fold(0u64, |acc, bit| acc | (self.0[bit][w] ^ other.0[bit][w]))
        })
    }

    /// Lane-wise blend: take `self` where `mask` bit is 1, `other` where 0.
    #[inline]
    pub(crate) fn select(&self, other: &Self, mask: &[u64; W]) -> Self {
        let mut out = [[0u64; W]; 4];
        for b in 0..4 {
            for w in 0..W {
                let m = mask[w];
                out[b][w] = (self.0[b][w] & m) | (other.0[b][w] & !m);
            }
        }
        Self(out)
    }

    pub(crate) fn permute<const N: usize>(&self, order: &[usize]) -> Signal<N> {
        assert_eq!(order.len(), N * 64);
        let mut out = Signal::<N>::default();
        for (t, &row) in order.iter().enumerate() {
            let src_w = row / 64;
            let src_b = row % 64;
            let dst_w = t / 64;
            let dst_b = t % 64;
            for bit in 0..4 {
                out.0[bit][dst_w] |= ((self.0[bit][src_w] >> src_b) & 1) << dst_b;
            }
        }
        out
    }
}

#[derive(Default, Debug)]
pub struct Stats {
    pub candidates: u64,
    pub duplicates: u64,
}

struct Search {
    base: usize,
    target: Signal,
    signals: [Signal; SLOTS],
    gates: [Gate; LIMIT],
    depth: [usize; SLOTS],
    best: [Gate; LIMIT],
    best_depth: usize,
    stats: Stats,
}

impl Search {
    // 'sinks' tracks gates not yet used by another gate. In a minimum DAG
    // every one of them must eventually feed the single output.
    fn visit(&mut self, n: usize, left: usize, sinks: u32) {
        let next = self.base + n;
        for rear in 0..next {
            if rear == ZERO || matches!(rear, C | D) {
                continue;
            }
            for side in 0..next {
                if side == rear || side == ZERO || matches!(side, C | D) {
                    continue;
                }
                let pending = sinks & !(1 << rear | 1 << side);
                // Each additional gate can reduce the sink count by at most one.
                if pending.count_ones() as usize >= left {
                    continue;
                }
                let depth = 1 + self.depth[rear].max(self.depth[side]);
                if depth >= self.best_depth {
                    continue;
                }
                for mode in [Mode::Sub, Mode::Compare] {
                    let gate = Gate { rear, side, mode };
                    // The lexicographically first topological order has no
                    // adjacent independent gates that could be swapped into order.
                    if n > 0 && rear != next - 1 && side != next - 1 && gate < self.gates[n - 1] {
                        continue;
                    }
                    self.stats.candidates += 1;
                    let result = self.signals[rear].apply(&self.signals[side], mode);
                    self.gates[n] = gate;
                    if left == 1 {
                        if result == self.target && depth < self.best_depth {
                            self.best_depth = depth;
                            self.best = self.gates;
                        }
                    } else if self.signals[..next].contains(&result) {
                        self.stats.duplicates += 1;
                    } else {
                        self.signals[next] = result;
                        self.depth[next] = depth;
                        self.visit(n + 1, left - 1, pending | 1 << next);
                    }
                }
            }
        }
    }
}

pub fn synthesize(spec: &Spec, max_gates: usize) -> (Option<Circuit>, Stats) {
    extend(&Circuit::default(), spec, max_gates)
}

// Keep previously synthesized gates available as free taps for the next goal.
pub fn extend(prefix: &Circuit, spec: &Spec, max_gates: usize) -> (Option<Circuit>, Stats) {
    let base = INPUTS + prefix.gates.len();
    assert!(max_gates <= LIMIT && base + max_gates <= SLOTS);
    let mut s = Search {
        base,
        target: Signal::pack(spec),
        signals: [Signal::default(); SLOTS],
        gates: [Gate::default(); LIMIT],
        depth: [0; SLOTS],
        best: [Gate::default(); LIMIT],
        best_depth: usize::MAX,
        stats: Stats::default(),
    };
    s.signals[A] = Signal::pack(&table(|a, _| a));
    s.signals[B] = Signal::pack(&table(|_, b| b));
    s.signals[FULL] = Signal::constant(15);
    s.signals[ONE] = Signal::constant(1);
    for (i, g) in prefix.gates.iter().enumerate() {
        s.signals[INPUTS + i] = s.signals[g.rear].apply(&s.signals[g.side], g.mode);
        s.depth[INPUTS + i] = 1 + s.depth[g.rear].max(s.depth[g.side]);
    }
    if let Some(id) = s.signals[..base].iter().position(|x| *x == s.target) {
        return (
            Some(Circuit {
                gates: prefix.gates.clone(),
                outputs: vec![id],
            }),
            s.stats,
        );
    }
    for count in 1..=max_gates {
        s.visit(0, count, 0);
        if s.best_depth != usize::MAX {
            return (
                Some(Circuit {
                    gates: [prefix.gates.as_slice(), &s.best[..count]].concat(),
                    outputs: vec![base + count - 1],
                }),
                s.stats,
            );
        }
    }
    (None, s.stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn agrees_with_unpruned_two_gate_enumeration() {
        use std::collections::HashMap;
        let mut wires = vec![
            table(|a, _| a),
            table(|_, b| b),
            [15; 256],
            [1; 256],
            [0; 256],
            [0; 256],
            [0; 256],
        ];
        let mut costs = HashMap::new();
        fn enumerate(wires: &mut Vec<Spec>, costs: &mut HashMap<Spec, usize>) {
            let count = wires.len() - INPUTS;
            for &w in wires.iter() {
                let best = costs.entry(w).or_insert(count);
                *best = (*best).min(count);
            }
            if count == 2 {
                return;
            }
            for r in 0..wires.len() {
                for s in 0..wires.len() {
                    for sub in [true, false] {
                        let t = std::array::from_fn(|i| {
                            let (x, y) = (wires[r][i], wires[s][i]);
                            if sub {
                                x.saturating_sub(y)
                            } else if x >= y {
                                x
                            } else {
                                0
                            }
                        });
                        wires.push(t);
                        enumerate(wires, costs);
                        wires.pop();
                    }
                }
            }
        }
        enumerate(&mut wires, &mut costs);
        for (spec, cost) in costs {
            let solution = synthesize(&spec, 2).0.unwrap();
            assert_eq!(solution.gates.len(), cost);
            crate::specs::verify(&solution, &[spec]).unwrap();
        }
    }
    #[test]
    fn bit_planes_match_all_nibble_pairs() {
        let a = Signal::<4>::pack(&table(|x, _| x));
        let b = Signal::<4>::pack(&table(|_, y| y));
        assert_eq!(
            a.apply(&b, Mode::Sub),
            Signal::<4>::pack(&table(u8::saturating_sub))
        );
        assert_eq!(
            a.apply(&b, Mode::Compare),
            Signal::<4>::pack(&table(|x, y| if x >= y { x } else { 0 }))
        );
        assert_eq!(
            b.boost(),
            Signal::<4>::pack(&table(|_, y| if y > 0 { 15 } else { 0 }))
        );
        let maximum = Signal::<4>::pack(&table(u8::max));
        assert_eq!(a.max(&b), maximum);
        assert!(maximum.gaps(&a).is_none());
        let missing = a.gaps(&maximum).unwrap();
        for i in 0..256 {
            assert_eq!(a.at(i), (i / 16) as u8);
            assert_eq!(
                (missing[i / 64] >> (i % 64)) & 1,
                u64::from(i / 16 < i % 16)
            );
        }
    }
}
