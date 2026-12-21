//! Best-first search through lossless transmission steps. Powered stone
//! can feed dust or a reader, weak power can only feed a reader.
use super::*;
use crate::{circuit::Mode::Compare, grid::DIRS, settled::driver};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum State {
    Strong,
    Dust,
    Weak,
    Turn,
    Diode(Dir),
}

impl State {
    fn block(self) -> Block {
        match self {
            Self::Strong | Self::Weak => Conductor,
            Self::Dust => Wire,
            Self::Turn => Target,
            Self::Diode(d) => Comparator(d, Compare),
        }
    }
}

#[derive(Clone, Copy)]
struct Step {
    p: Pos,
    state: State,
    cost: i32,
    parent: Option<usize>,
}

pub fn distance(a: Pos, b: Pos) -> i32 {
    (a.0 - b.0).abs() + 2 * (a.1 - b.1).abs() + (a.2 - b.2).abs()
}

fn clear(board: &Board, p: Pos, state: State) -> bool {
    match state {
        State::Diode(f) => f.sides().into_iter().all(|d| {
            board
                .get(&p.step(d))
                .is_none_or(|&b| !b.dust() && !driver(b, d) && b != Source(crate::circuit::FULL))
        }),
        State::Dust => DIRS.into_iter().all(|d| {
            let q = p.step(d);
            ![q, q.above(), q.below()]
                .into_iter()
                .any(|r| board.get(&r).is_some_and(|b| b.dust()))
                && !matches!(board.get(&q),Some(Comparator(f,_)) if f.sides().contains(&d))
        }),
        _ => true,
    }
}

// One search per sink. Taps from earlier paths allow a trunk to split
// without asking for another physical machine input.
pub fn connect(
    site: &Site,
    board: &mut Board,
    taps: &mut Vec<Pos>,
    goal: Pos,
    variant: usize,
) -> bool {
    if taps.contains(&goal) {
        return true;
    }
    let mut queue = BinaryHeap::new();
    let mut steps = Vec::new();
    let mut best = HashMap::new();
    let priority = |p| distance(p, goal) * if variant.is_multiple_of(2) { 4 } else { 3 };
    for &p in taps.iter() {
        let state = if board[&p].dust() {
            State::Dust
        } else {
            State::Strong
        };
        steps.push(Step {
            p,
            state,
            cost: 0,
            parent: None,
        });
        queue.push(Reverse((priority(p), steps.len() - 1)));
        best.insert((p, state), 0);
    }
    let mut dirs = DIRS;
    dirs.rotate_left(variant % 4);
    while let Some(Reverse((_, id))) = queue.pop() {
        let Step { p, state, cost, .. } = steps[id];
        if p == goal {
            let mut cursor = steps[id].parent;
            while let Some(i) = cursor {
                let s = steps[i];
                if s.parent.is_none() {
                    break;
                }
                board.insert(s.p, s.state.block());
                if matches!(s.state, State::Strong | State::Dust) {
                    taps.push(s.p)
                }
                cursor = s.parent;
            }
            return true;
        }
        if best[&(p, state)] < cost {
            continue;
        }
        if steps.len() > 12000 {
            break;
        }
        let cross = variant >= 2
            && steps[id]
                .parent
                .is_none_or(|i| steps[i].state == State::Strong);
        let straight = steps[id]
            .parent
            .and_then(|i| matches!(steps[i].state, State::Diode(_)).then_some(steps[i].p));
        let mut offer = |q: Pos, next: State| {
            if !site::inside(site.size, q) || site.blocked.contains(&q) {
                return;
            }
            let b = next.block();
            if q == goal {
                let rear_only = next == State::Weak
                    && board[&goal] == Conductor
                    && DIRS
                        .into_iter()
                        .all(|d| !board.get(&q.step(d)).is_some_and(|b| b.dust()));
                if !rear_only
                    && !matches!(
                        (board[&goal], next),
                        (Pad, State::Dust) | (Conductor, State::Strong)
                    )
                {
                    return;
                }
            } else if board.contains_key(&q) || !clear(board, q, next) {
                return;
            }
            let price = if matches!(next, State::Diode(_)) {
                9
            } else {
                1
            };
            let new = cost + price;
            if best.get(&(q, next)).is_some_and(|&old| old <= new) {
                return;
            }
            if b.needs_floor()
                && (q.1 == 0
                    || site.blocked.contains(&q.below())
                    || board
                        .get(&q.below())
                        .is_some_and(|&floor| !b.can_rest_on(floor)))
            {
                return;
            }
            if board
                .get(&q.above())
                .is_some_and(|upper| !upper.can_rest_on(b))
            {
                return;
            }
            let mut cursor = Some(id);
            while let Some(i) = cursor {
                let s = steps[i];
                if s.p == q
                    || (s.p == q.below() && !b.can_rest_on(s.state.block()))
                    || (s.p == q.above() && !s.state.block().can_rest_on(b))
                {
                    return;
                }
                cursor = s.parent;
            }
            best.insert((q, next), new);
            queue.push(Reverse((new + priority(q), steps.len())));
            steps.push(Step {
                p: q,
                state: next,
                cost: new,
                parent: Some(id),
            });
        };
        for d in dirs {
            let q = p.step(d);
            if let State::Diode(f) = state {
                if f != d.opposite() {
                    continue;
                }
                offer(q, State::Strong);
                offer(q, State::Dust);
            }
            if state == State::Strong {
                offer(q, State::Dust)
            }
            offer(q, State::Diode(d.opposite()));
            // A target forces a side arm at an otherwise straight junction.
            // Like weak stone, it can only feed a reader.
            if state == State::Dust
                && site.profile != crate::profile::Profile::Default
                && site.limits.get("targets") != Some(&0)
                && !cross
                && straight != Some(p.step(d.opposite()))
            {
                offer(q, State::Turn);
            }
            if state == State::Dust && (cross || straight == Some(p.step(d.opposite()))) {
                // Isolated dust forms a cross. One arm extends into a line.
                offer(q, State::Weak);
            }
        }
        if state == State::Strong {
            offer(p.above(), State::Dust);
            offer(p.below(), State::Dust);
        }
        if state == State::Dust {
            offer(p.below(), State::Weak)
        }
    }
    false
}
