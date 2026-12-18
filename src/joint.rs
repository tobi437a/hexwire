//! Planar two-output addition. Grow two arithmetic branches backwards from
//! the output stage and join only layouts that agree on both input ports.
use crate::{
    circuit::{
        A, B, Id,
        Mode::{Compare, Sub},
    },
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Layout, Pos,
    },
    search::Spec,
};
use std::collections::HashMap;

const DIRS: [Dir; 4] = [North, South, West, East];
const SUM: Pos = Pos(1, 0);
const FORK: Pos = Pos(0, 3);
const HIGH: Pos = Pos(1, 3);

fn wire(b: Block) -> bool {
    matches!(b, Wire | Pad)
}

impl Layout {
    fn at(&self, p: Pos) -> Option<Block> {
        self.0.iter().find(|(q, _)| *q == p).map(|&(_, b)| b)
    }
    fn locate(&self, b: Block) -> Pos {
        self.0.iter().find(|(_, v)| *v == b).unwrap().0
    }

    fn extend_board(&self, p: Pos, b: Block) -> Option<Self> {
        if let Some(other) = self.at(p) {
            // Two readers can look through the same stone at right angles.
            return (other == b && matches!(b, FullBarrel | Source(_) | Solid))
                .then(|| self.clone());
        }
        // Only the two intentionally connected pieces of dust may touch.
        // Through-block barrel reads must also be isolated from dust.
        if (wire(b) || b == Solid)
            && DIRS.iter().any(|&d| {
                self.at(p.step(d))
                    .is_some_and(|v| wire(v) || (wire(b) && v == Solid))
            })
        {
            return None;
        }
        let mut next = self.clone();
        next.0.push((p, b));
        // The previous half adder fits in 36 cells. A partial layout
        // can only grow, so prune larger bounds before pairing branches.
        let (_, Pos(w, l)) = next.bounds();
        (w * l <= 36).then_some(next)
    }
}

// A socket is the next position to fill and the direction toward its source.
#[derive(Clone, Copy)]
struct Socket(Pos, Dir);

impl Socket {
    fn feeds(self, b: &Layout) -> Vec<(Layout, Socket)> {
        let Self(p, d) = self;
        let mut options = vec![(b.clone(), self)];
        if let Some(turn) = b.extend_board(p, Wire) {
            for f in [d, d.sides()[0], d.sides()[1]] {
                let q = p.step(f);
                options.push((turn.clone(), Self(q, f)));
                // A strongly powered block can turn a signal into dust
                // without either a comparator delay or wire attenuation.
                for k in [f, f.sides()[0], f.sides()[1]] {
                    if let Some(t) = turn.extend_board(q, Conductor(k)) {
                        options.push((t, Self(q.step(k), k)));
                    }
                }
            }
        }
        options
    }

    fn read(self, b: &Layout, id: Id, side: bool) -> Vec<Layout> {
        let mut ports = Vec::new();
        let mut sensor = |board: &Layout, p: Pos, d: Dir| {
            if let Some(t) = board.extend_board(p, Source(id)) {
                ports.push(t);
            }
            if let Some(t) = board
                .extend_board(p, Solid)
                .and_then(|t| t.extend_board(p.step(d), Source(id)))
            {
                ports.push(t);
            }
        };
        if !side {
            sensor(b, self.0, self.1);
        }
        for (t, Socket(p, d)) in self.feeds(b) {
            if let Some(t) = t.extend_board(p, Comparator(d, Compare)) {
                sensor(&t, p.step(d), d);
            }
        }
        ports
    }
}

// Deficit = max(15-A-B,0). Excess = max(B-(15-A),0).
// Swapping A and B independently in either half preserves its truth table.
fn branches(base: &Layout, start: Socket, excess: bool) -> Vec<Layout> {
    let mut result = Vec::new();
    for (board, Socket(p, d)) in start.feeds(base) {
        let Some(board) = board.extend_board(p, Comparator(d, Sub)) else {
            continue;
        };
        for s in d.sides() {
            let (inv, other) = if excess { (s, d) } else { (d, s) };
            let rear = p.step(inv);
            let mut inverters = Socket(rear, inv).feeds(&board);
            if !excess && let Some(t) = board.extend_board(rear, Conductor(inv)) {
                inverters.insert(0, (t, Socket(rear.step(inv), inv)));
            }
            for (tmp, Socket(q, f)) in inverters {
                let Some(t) = tmp
                    .extend_board(q, Comparator(f, Sub))
                    .and_then(|u| u.extend_board(q.step(f), FullBarrel))
                else {
                    continue;
                };
                for k in f.sides() {
                    for (a, b) in [(A, B), (B, A)] {
                        for u in Socket(q.step(k), k).read(&t, a, true) {
                            result.extend(Socket(p.step(other), other).read(&u, b, !excess));
                        }
                    }
                }
            }
        }
    }
    result
}

fn ports(b: &Layout) -> (Pos, Pos) {
    (b.locate(Source(A)), b.locate(Source(B)))
}

fn driver(b: Block, d: Dir) -> bool {
    matches!(b, Comparator(f, _) | Repeater(f) if f == d)
}

fn isolated(board: &Layout, mask: bool) -> bool {
    board.0.iter().all(|&(p, b)| {
        let Comparator(d, mode) = b else { return true };
        let taps = d
            .sides()
            .into_iter()
            .filter(|&s| board.at(p.step(s)).is_some_and(|v| wire(v) || driver(v, s)))
            .count();
        taps == if mode == Compare {
            0
        } else if mask && p == Pos(0, 0) {
            2
        } else {
            1
        }
    })
}

#[derive(Default)]
struct Best {
    candidate: Option<((usize, i32, usize), Layout)>,
}

impl Best {
    fn consider(&mut self, board: Layout, targets: &[Spec], mask: bool) {
        let (_, Pos(w, l)) = board.bounds();
        let gates = board
            .0
            .iter()
            .filter(|(_, b)| matches!(b, Comparator(..) | Repeater(_)))
            .count();
        let score = (gates, w * l, board.0.len());
        if self
            .candidate
            .as_ref()
            .is_none_or(|(cost, _)| score < *cost)
            && isolated(&board, mask)
            && check(&board, targets).is_ok()
        {
            self.candidate = Some((score, board));
        }
    }

    fn finish(self) -> Result<Layout, String> {
        self.candidate
            .map(|(_, b)| b)
            .ok_or("no compatible pair of adder branches".into())
    }
}

pub fn place(targets: &[Spec]) -> Result<Layout, String> {
    let mut best = Best::default();
    // Carry dust doubles as the mask on 15-max(deficit,carry).
    // The other fork loses one strength before a comparator isolates it
    // from SUM. Its conductor also touches carry, but excess-1 can only
    // contribute when the repeater already supplies 15 at steady state.
    let base = Layout(vec![
        (Pos(0, 0), Comparator(West, Sub)),
        (Pos(-1, 0), FullBarrel),
        (SUM, Pad),
        (Pos(0, 1), Pad),
        (Pos(0, 2), Repeater(South)),
        (Pos(1, 1), Conductor(South)),
        (Pos(1, 2), Comparator(South, Compare)),
        (FORK, Wire),
        (HIGH, Wire),
    ]);
    let mut index: HashMap<_, Vec<Layout>> = HashMap::new();
    for input in [West, South] {
        for high in branches(&base, Socket(FORK.step(input), input), true) {
            index.entry(ports(&high)).or_default().push(high);
        }
    }
    for low in branches(&base, Socket(Pos(0, -1), North), false) {
        if let Some(matches) = index.get(&ports(&low)) {
            for high in matches {
                if let Some(board) = high.0[base.0.len()..]
                    .iter()
                    .try_fold(low.clone(), |b, &(p, v)| b.extend_board(p, v))
                {
                    best.consider(board, targets, true);
                }
            }
        }
    }
    best.finish()
}

// The two wires in opposite corners carry X=15-A and Y=B.
// The other corners compute X-Y and Y-X, both clamped at zero.
// Invert the former for the capped sum and expose the latter directly.
pub fn split(targets: &[Spec]) -> Result<Layout, String> {
    let mut best = Best::default();
    let x = Pos(0, 2);
    let y = Pos(-1, 1);
    let base = Layout(vec![
        (Pos(0, 0), Comparator(West, Sub)),
        (Pos(-1, 0), FullBarrel),
        (SUM, Pad),
        (Pos(0, 1), Comparator(South, Sub)),
        (x, Wire),
        (y, Wire),
        (Pos(-1, 2), Comparator(North, Sub)),
        (Pos(-1, 3), Pad),
    ]);
    for d in [East, South] {
        let p = x.step(d);
        let Some(t) = base
            .extend_board(p, Comparator(d, Sub))
            .and_then(|b| b.extend_board(p.step(d), FullBarrel))
        else {
            continue;
        };
        for s in d.sides() {
            for a in Socket(p.step(s), s).read(&t, A, true) {
                for f in [West, North] {
                    for board in Socket(y.step(f), f).read(&a, B, true) {
                        best.consider(board, targets, false);
                    }
                }
            }
        }
    }
    best.finish()
}

// Separate settled-state check over block neighbors. Only the fork has
// adjacent dust. All other wires are isolated junctions with direct drivers.
fn check(board: &Layout, targets: &[Spec]) -> Result<(), String> {
    let index: HashMap<_, _> = board
        .0
        .iter()
        .enumerate()
        .map(|(i, &(p, _))| (p, i))
        .collect();
    let second = board
        .0
        .iter()
        .find(|&&(p, b)| b == Pad && p != SUM)
        .unwrap()
        .0;
    let mut values = vec![0u8; index.len()];
    let mut next = values.clone();
    for row in 0..256 {
        values.fill(0);
        let mut settled = false;
        for _ in 0..=index.len() {
            for (i, &(p, block)) in board.0.iter().enumerate() {
                let read = |d: Dir, rear: bool| {
                    let pos = p.step(d);
                    let Some(&j) = index.get(&pos) else { return 0 };
                    match board.0[j].1 {
                        Solid if rear => values[index[&pos.step(d)]],
                        Conductor(_) if wire(block) || rear => values[j],
                        Source(_) | FullBarrel if rear => values[j],
                        b if driver(b, d) => values[j],
                        Wire | Pad if wire(block) => values[j].saturating_sub(1),
                        Wire | Pad => values[j],
                        _ => 0,
                    }
                };
                next[i] = match block {
                    Source(A) => (row / 16) as u8,
                    Source(B) => (row % 16) as u8,
                    FullBarrel => 15,
                    Solid => 0,
                    Conductor(d) => read(d, false),
                    Repeater(d) => 15 * u8::from(read(d, false) > 0),
                    Comparator(d, mode) => {
                        let rear = read(d, true);
                        let [x, y] = d.sides().map(|s| read(s, false));
                        if mode == Sub {
                            rear.saturating_sub(x.max(y))
                        } else if rear >= x.max(y) {
                            rear
                        } else {
                            0
                        }
                    }
                    Wire | Pad => DIRS.into_iter().map(|d| read(d, false)).max().unwrap(),
                    _ => unreachable!(),
                }
            }
            if next == values {
                settled = true;
                break;
            }
            std::mem::swap(&mut next, &mut values);
        }
        if !settled
            || values[index[&SUM]] != targets[0][row]
            || values[index[&second]] != targets[1][row]
        {
            return Err(format!("shared layout failed at {},{}", row / 16, row % 16));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::specs::builtin;

    #[test]
    fn shared_adder_has_two_inputs_and_two_outputs() {
        let goals = [builtin("wrap").unwrap(), builtin("carry").unwrap()];
        let b = place(&goals).unwrap();
        for id in [A, B] {
            assert_eq!(
                b.0.iter().filter(|(_, part)| *part == Source(id)).count(),
                1
            );
        }
        assert_eq!(b.0.iter().filter(|(_, part)| *part == Pad).count(), 2);
        let (_, Pos(w, h)) = b.bounds();
        assert!(w * h <= 35);
        assert_eq!(
            b.0.iter().filter(|(_, v)| matches!(v, Repeater(_))).count(),
            1
        );
        let mut broken = b.clone();
        broken.0.retain(|(pos, _)| *pos != HIGH);
        assert!(check(&broken, &goals).is_err());
    }

    #[test]
    fn split_add_preserves_the_amount_above_fifteen() {
        let targets = [builtin("sat-add").unwrap(), builtin("excess").unwrap()];
        let board = split(&targets).unwrap();
        assert_eq!(
            board
                .0
                .iter()
                .filter(|(_, v)| matches!(v, Comparator(..)))
                .count(),
            6
        );
        assert!(
            check(
                &board,
                &[builtin("wrap").unwrap(), builtin("carry").unwrap()]
            )
            .is_err()
        );
    }

    #[test]
    fn reject_unintended_dust_and_solid_connections() {
        let layout = Layout(vec![(Pos(0, 0), Wire)]);
        for d in DIRS {
            let p = Pos(0, 0).step(d);
            assert!(layout.extend_board(p, Wire).is_none());
            assert!(layout.extend_board(p, Solid).is_none());
        }
    }
}
