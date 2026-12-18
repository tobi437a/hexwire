//! Planar half-adder search. Grow two arithmetic branches backwards from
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
const FORK: Pos = Pos(0, 2);
const HIGH: Pos = Pos(1, 2);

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
            return (other == b && matches!(b, FullBarrel | Source(_))).then(|| self.clone());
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
        Some(next)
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
                options.push((turn.clone(), Self(p.step(f), f)));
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
fn branches(base: &Layout, start: Socket, excess: bool, buffer: bool) -> Vec<Layout> {
    let mut result = Vec::new();
    for (board, Socket(p, d)) in start.feeds(base) {
        if buffer && let Some(t) = board.extend_board(p, Comparator(d, Compare)) {
            result.extend(branches(&t, Socket(p.step(d), d), excess, false));
        }
        let Some(board) = board.extend_board(p, Comparator(d, Sub)) else {
            continue;
        };
        for s in d.sides() {
            let (inv, other) = if excess { (s, d) } else { (d, s) };
            for (tmp, Socket(q, f)) in Socket(p.step(inv), inv).feeds(&board) {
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

fn isolated(board: &Layout) -> bool {
    board.0.iter().all(|&(p, b)| {
        let Comparator(d, mode) = b else { return true };
        let taps = d
            .sides()
            .into_iter()
            .filter(|&s| board.at(p.step(s)).is_some_and(|v| wire(v) || driver(v, s)))
            .count();
        taps == if mode == Compare {
            0
        } else if p == Pos(0, 0) {
            2
        } else {
            1
        }
    })
}

// A comparator aimed into an opaque block can power dust on its other
// side without an extra tick. Reserve the sides to prevent cross-talk.
fn bypass_buffers(board: &mut Layout) {
    for i in 0..board.0.len() {
        let (p, Comparator(d, Compare)) = board.0[i] else {
            continue;
        };
        let front = match d {
            North => South,
            South => North,
            East => West,
            West => East,
        };
        if board.at(p.step(front)) == Some(Wire)
            && board.at(p.step(d)).is_some_and(|b| driver(b, d))
            && d.sides()
                .iter()
                .all(|&s| matches!(board.at(p.step(s)), None | Some(FullBarrel)))
        {
            board.0[i].1 = Conductor(d);
        }
    }
}

pub fn place(targets: &[Spec]) -> Result<Layout, String> {
    let mut best = None;
    // The inverter emits 15-max(deficit,carry). The second path contributes
    // excess-1 through a dust edge and a reader that prevents backfeeding.
    // The repeater driving the carry pad is independent of the masking one.
    for (input, carry, back) in [(South, West, East), (West, South, North)] {
        let base = Layout(vec![
            (Pos(0, 0), Comparator(West, Sub)),
            (Pos(-1, 0), FullBarrel),
            (SUM, Pad),
            (Pos(0, 1), Repeater(South)),
            (Pos(1, 1), Comparator(South, Compare)),
            (FORK, Wire),
            (HIGH, Wire),
            (FORK.step(carry), Repeater(back)),
            (FORK.step(carry).step(carry), Pad),
        ]);
        let mut index: HashMap<_, Vec<Layout>> = HashMap::new();
        for high in branches(&base, Socket(FORK.step(input), input), true, false) {
            index.entry(ports(&high)).or_default().push(high);
        }
        for low in branches(&base, Socket(Pos(0, -1), North), false, true) {
            let Some(matches) = index.get(&ports(&low)) else {
                continue;
            };
            for high in matches {
                let Some(mut board) = high.0[base.0.len()..]
                    .iter()
                    .try_fold(low.clone(), |b, &(p, v)| b.extend_board(p, v))
                else {
                    continue;
                };
                if !isolated(&board) {
                    continue;
                }
                bypass_buffers(&mut board);
                let (_, Pos(w, l)) = board.bounds();
                let gates = board
                    .0
                    .iter()
                    .filter(|(_, b)| matches!(b, Comparator(..) | Repeater(_)))
                    .count();
                let score = (gates, w * l, board.0.len());
                if best.as_ref().is_none_or(|(cost, _)| score < *cost)
                    && check(&board, targets).is_ok()
                {
                    best = Some((score, board));
                }
            }
        }
    }
    best.map(|(_, b)| b)
        .ok_or("no compatible pair of adder branches".into())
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
    let carry = board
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
                        Conductor(f) if f == d && wire(block) => values[j],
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
            || values[index[&carry]] != targets[1][row]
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
        assert!(w * h <= 36);
        let mut broken = b.clone();
        broken.0.retain(|(pos, _)| *pos != HIGH);
        assert!(check(&broken, &goals).is_err());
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
