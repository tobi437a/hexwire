//! Functions that treat each binary bit of A and B separately, such as AND,
//! OR and XOR. Each four-block stage peels one bit off both inputs, combines
//! the pair and subtracts that bit's weight from a running total.
use crate::{
    circuit::{
        A, B, FULL, Id,
        Mode::{self, Compare, Sub},
    },
    design::InputMode,
    layout::{Block::*, Dir::*, Layout, Pos},
};

// How a stage combines "bit of A is clear" (left) and "bit of B is clear"
// (right). The bit's weight is lost when the gate stays off.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Gate {
    Always,
    Left,
    Right,
    Either,
    Differ,
    OnlyLeft,
    OnlyRight,
}
use Gate::*;

impl Gate {
    fn on(self, a: bool, b: bool) -> bool {
        match self {
            Always => true,
            Left => a,
            Right => b,
            Either => a || b,
            Differ => a != b,
            OnlyLeft => a && !b,
            OnlyRight => b && !a,
        }
    }
    fn reads(self, id: Id) -> bool {
        match self {
            Always => false,
            Left => id == A,
            Right => id == B,
            _ => true,
        }
    }
}

#[derive(Debug)]
struct Plan {
    // Complement A, B and the result.
    flip: [bool; 3],
    start: u8,
    // Highest bit first, with the weight each contributes.
    bits: [(Gate, u8); 4],
}

impl Plan {
    fn west(&self, inputs: InputMode) -> i32 {
        // A barrel feeding a complement needs room for its reader.
        let barrel = i32::from(inputs == InputMode::Barrel);
        let lane = |id: Id| {
            let reads = self.bits.iter().any(|(g, _)| g.reads(id));
            let depth = if self.flip[id] { 2 } else { 0 };
            if reads {
                i32::from(id == B) - depth - barrel
            } else {
                0
            }
        };
        lane(A).min(lane(B)).min(0)
    }
}

fn plans(t: &[u8]) -> Vec<Plan> {
    let mut found = vec![];
    for code in 0..8 {
        let flip = [code & 1 > 0, code & 2 > 0, code & 4 > 0];
        let at = |a: usize, b: usize| {
            let a = if flip[0] { 15 - a } else { a };
            let b = if flip[1] { 15 - b } else { b };
            let v = i32::from(t[16 * a + b]);
            if flip[2] { 15 - v } else { v }
        };
        let base = at(0, 0);
        let mut start = base;
        let part = |k: usize, i: usize| at(k * (i / 2), k * (i % 2)) - base;
        let bits = [8, 4, 2, 1].map(|k| {
            let v = [0, 1, 2, 3].map(|i| part(k, i));
            let (lo, hi) = (*v.iter().min().unwrap(), *v.iter().max().unwrap());
            start += hi;
            [Always, Left, Right, Either, Differ, OnlyLeft, OnlyRight]
                .into_iter()
                .find(|g| (0..4).all(|i| v[i] == if g.on(i < 2, i % 2 == 0) { hi } else { lo }))
                .map(|g| (g, (hi - lo) as u8))
        });
        let [Some(a), Some(b), Some(c), Some(d)] = bits else {
            continue;
        };
        let additive = (0..256).all(|i| {
            let (a, b) = (i / 16, i % 16);
            let sum: i32 = [8, 4, 2, 1]
                .into_iter()
                .map(|k| part(k, 2 * usize::from(a & k > 0) + usize::from(b & k > 0)))
                .sum();
            at(a, b) == base + sum
        });
        if additive && (0..=15).contains(&start) {
            found.push(Plan {
                flip,
                start: start as u8,
                bits: [a, b, c, d],
            });
        }
    }
    found
}

struct Board(Layout);

impl Board {
    fn put(&mut self, x: i32, y: i32, z: i32, b: crate::layout::Block) {
        self.0.0.push((Pos(x, y, z), b));
    }

    // One input's remainder travels east. A target passes it into the next
    // comparator without losing strength while dust taps read it.
    fn lane(&mut self, id: Id, plan: &Plan, inputs: InputMode) {
        let Some(last) = plan.bits.iter().rposition(|(g, _)| g.reads(id)) else {
            return;
        };
        let turn = |x, z| if id == A { (x, z) } else { (x + 1, 7 - z) };
        // Rear side of a part that points at the middle.
        let inward = if id == A { North } else { South };
        let mut put = |x, z, b| {
            let (x, z) = turn(x, z);
            self.put(x, 0, z, b);
        };
        let read = |mode: Mode| Comparator(West, mode);
        let flip = plan.flip[id];
        // Both inputs open on the west face, however far this lane sits from
        // it. Dust, one stone and a comparator cross the gap losslessly.
        let west = plan.west(inputs) - i32::from(id == B);
        let source = if inputs == InputMode::Wire {
            InputWire(id)
        } else {
            Source(id)
        };
        if flip {
            // A redstone block here would also reach the reader beside it.
            put(-2, 0, Barrel(15));
            put(-1, 0, read(Sub));
            put(0, 0, Solid);
            put(west, -1, source);
            for x in west + 1..-1 {
                put(x, -1, read(Compare));
            }
            put(-1, -1, Wire);
        } else {
            put(west, 0, source);
            match (inputs, -west) {
                (InputMode::Wire, 0) => {}
                (InputMode::Wire, _) => {
                    for (x, b) in (west + 1..0).zip([Wire, Solid]) {
                        put(x, 0, b);
                    }
                    put(0, 0, read(Compare));
                }
                (InputMode::Barrel, 1) => put(0, 0, read(Compare)),
                (InputMode::Barrel, gap) => {
                    put(west + 1, 0, read(Compare));
                    for (x, b) in (west + 2..0).zip([Wire, Solid]) {
                        put(x, 0, b);
                    }
                    put(0, 0, if gap == 2 { Solid } else { read(Compare) });
                }
            }
        }
        for (i, &(gate, _)) in plan.bits.iter().enumerate().take(last + 1) {
            let x = 4 * i as i32;
            let k = 8 >> i;
            put(x + 1, 0, Wire);
            if gate.reads(id) {
                // The last remainder is 0 or 1, so subtract it instead.
                let (level, mode) = if k == 1 { (1, Sub) } else { (k - 1, Compare) };
                put(x, 1, Barrel(level));
                put(x + 1, 1, read(mode));
                put(x + 2, 1, Solid);
                put(x + 2, 2, Repeater(inward, 1));
                put(x + 2, 3, Wire);
            }
            if i == last {
                break;
            }
            put(x, -1, Barrel(k - 1));
            put(x + 1, -1, read(Compare));
            put(x + 2, -1, Repeater(West, 1));
            put(x + 2, 0, Target);
            put(x + 3, -2, Barrel(k));
            put(x + 3, -1, Comparator(inward, Compare));
            put(x + 3, 0, read(Sub));
            put(x + 4, 0, Solid);
        }
    }

    fn total(&mut self, plan: &Plan) {
        let used = |i: &usize| plan.bits[*i].1 > 0;
        let Some(first) = (0..4).find(used) else {
            return;
        };
        let last = (0..4).rfind(used).unwrap();
        for i in first..=last {
            let (gate, weight) = plan.bits[i];
            let x = 4 * i as i32 + 2;
            let left = match gate {
                Left | Either => Some(Repeater(North, 1)),
                Differ | OnlyLeft => Some(Comparator(North, Sub)),
                _ => None,
            };
            let right = match gate {
                Right | Either => Some(Repeater(South, 1)),
                Differ | OnlyRight => Some(Comparator(South, Sub)),
                _ => None,
            };
            if let Some(b) = left {
                self.put(x, 0, 4, b);
                self.put(x, 0, 5, Solid);
                self.put(x, 1, 5, Wire);
                self.put(x, 2, 4, Wire);
            }
            if let Some(b) = right {
                self.put(x + 1, 0, 3, b);
                self.put(x + 1, 0, 2, Solid);
                self.put(x + 1, 1, 2, Wire);
                self.put(x + 1, 2, 3, Wire);
            }
            if weight > 0 {
                self.put(x + 1, 2, 4, Wire);
                self.put(x + 2, 2, 3, Barrel(weight));
                self.put(x + 2, 2, 4, Comparator(North, Compare));
                self.put(x + 2, 2, 5, Solid);
                self.put(x + 2, 2, 6, Wire);
            }
            if i == first {
                let start = if plan.start == 15 {
                    Source(FULL)
                } else {
                    Barrel(plan.start)
                };
                self.put(x + 1, 2, 7, start);
            }
            self.put(x + 2, 2, 7, Comparator(West, Sub));
            if i < last || plan.flip[2] {
                self.put(x + 3, 2, 7, Solid);
                self.put(x + 4, 2, 7, Wire);
            }
            if i < last {
                self.put(x + 5, 2, 7, Solid);
            } else if plan.flip[2] {
                self.put(x + 3, 2, 8, Source(FULL));
                self.put(x + 4, 2, 8, Comparator(West, Sub));
                self.put(x + 5, 2, 8, Pad);
            } else {
                self.put(x + 3, 2, 7, Pad);
            }
        }
    }
}

/// Layouts for a 256-row table, smallest first. Empty unless every bit of
/// the inputs acts alone.
pub fn build(table: &[u8], inputs: InputMode) -> Vec<Layout> {
    if table.len() != 256 {
        return vec![];
    }
    let mut found: Vec<_> = plans(table)
        .iter()
        .filter(|p| p.bits.iter().any(|(_, w)| *w > 0))
        .map(|plan| {
            let mut board = Board(Layout::default());
            board.lane(A, plan, inputs);
            board.lane(B, plan, inputs);
            board.total(plan);
            board.0
        })
        .collect();
    found.sort_by_key(Layout::devices);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{search::table, settled::rank_layout};

    #[test]
    fn each_plan_matches_every_input_pair() {
        let bits = |v: u8| (0..4).map(move |i| v >> i & 1);
        for (name, t) in [
            ("and", table(|a, b| a & b)),
            ("or", table(|a, b| a | b)),
            ("xor", table(|a, b| a ^ b)),
            ("nand", table(|a, b| 15 - (a & b))),
            ("nor", table(|a, b| 15 - (a | b))),
            ("xnor", table(|a, b| 15 - (a ^ b))),
            ("clear", table(|a, b| a & !b)),
            ("ones", table(move |a, _| bits(a).sum())),
            (
                "reverse",
                table(move |_, b| bits(b).fold(0, |n, v| 2 * n + v)),
            ),
        ] {
            for inputs in [InputMode::Barrel, InputMode::Wire] {
                let found = build(&t, inputs);
                assert!(!found.is_empty(), "{name}");
                for layout in found {
                    let (depth, timing) = rank_layout(&layout, &[t.to_vec()], true)
                        .unwrap_or_else(|e| panic!("{name} {inputs:?}: {e}"));
                    assert!(crate::compose::ports_valid(&layout, true), "{name}");
                    assert!(layout.devices() <= 63 && depth <= 21 && timing.worst <= 42);
                }
            }
        }
        for t in [table(|a, b| (a + b) / 2), table(|a, b| a.min(b))] {
            assert!(build(&t, InputMode::Wire).is_empty());
        }
    }
}
