//! Scalar fixed-point check of the placed blocks, independent of the
//! synthesis graph. Models the restricted routes used by the placer.
//! Timing and update order are checked separately in Minecraft.
use crate::{
    circuit::{A, B, Mode::Sub, ONE},
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Layout,
    },
    search::Spec,
};
use std::collections::HashMap;

pub const DIRS: [Dir; 4] = [North, South, West, East];

pub fn wire(b: Block) -> bool {
    matches!(b, Wire | Pad)
}

pub fn driver(b: Block, d: Dir) -> bool {
    matches!(b, Comparator(f, _) | Repeater(f) if f == d)
}

// Return the device depth of the physical routes. Include every powered
// stone's neighboring wires, even contacts absent from the logical graph.
pub fn check(board: &Layout, targets: &[Spec]) -> Result<usize, String> {
    let pads = board.pads();
    let index: HashMap<_, _> = board
        .0
        .iter()
        .enumerate()
        .map(|(i, &(p, _))| (p, i))
        .collect();
    if pads.len() != targets.len() || index.len() != board.0.len() {
        return Err("overlapping blocks or missing output pad".into());
    }
    let mut values = vec![0u8; index.len()];
    let mut next = values.clone();
    // First propagate path lengths. A device adds one stage, adjacent
    // dust adds none. Any feedback through a device fails to converge.
    let mut depth = 0;
    for input in std::iter::once(None).chain((0..256).map(Some)) {
        let timing = input.is_none();
        let row = input.unwrap_or(0);
        values.fill(0);
        let mut settled = false;
        // A transient can bounce between neighboring wires until it loses
        // all 15 levels. Allow for internal and output dust runs.
        // These are fixed-point iterations, not a game-tick prediction.
        for _ in 0..=index.len() + 15 * pads.len() {
            for (i, &(p, block)) in board.0.iter().enumerate() {
                let read = |d: Dir, rear: bool| {
                    let pos = p.step(d);
                    let Some(&j) = index.get(&pos) else { return 0 };
                    match board.0[j].1 {
                        Solid if rear => index.get(&pos.step(d)).map_or(0, |&k| values[k]),
                        Conductor(_) if wire(block) || rear || matches!(block, Repeater(_)) => {
                            values[j]
                        }
                        Source(_) | FullBarrel if rear => values[j],
                        b if driver(b, d) => values[j],
                        Wire | Pad if wire(block) && !timing => values[j].saturating_sub(1),
                        Wire | Pad => values[j],
                        _ => 0,
                    }
                };
                next[i] = match block {
                    Source(_) | FullBarrel if timing => 0,
                    Repeater(d) if timing => 1 + read(d, false),
                    Comparator(d, _) if timing => {
                        let [x, y] = d.sides().map(|s| read(s, false));
                        1 + read(d, true).max(x).max(y)
                    }
                    Source(A) => (row / 16) as u8,
                    Source(B) => (row % 16) as u8,
                    Source(ONE) => 1,
                    FullBarrel => 15,
                    Solid => 0,
                    Conductor(_) => DIRS
                        .into_iter()
                        .filter_map(|d| {
                            let j = *index.get(&p.step(d))?;
                            driver(board.0[j].1, d).then_some(values[j])
                        })
                        .max()
                        .unwrap_or(0),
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
        if timing {
            if !settled {
                return Err("feedback through a device".into());
            }
            depth = usize::from(*values.iter().max().unwrap_or(&0));
        } else if !settled
            || pads
                .iter()
                .zip(targets)
                .any(|(p, t)| values[index[p]] != t[row])
        {
            return Err(format!(
                "physical layout failed at A={}, B={}",
                row / 16,
                row % 16
            ));
        }
    }
    Ok(depth)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{circuit::Mode::Compare, layout::Pos};

    #[test]
    fn even_a_stable_zero_feedback_loop_is_rejected() {
        let b = Layout(vec![
            (Pos(0, 0), Comparator(West, Compare)),
            (Pos(1, 0), Wire),
            (Pos(1, 1), Wire),
            (Pos(0, 1), Pad),
            (Pos(-1, 1), Wire),
            (Pos(-1, 0), Wire),
        ]);
        assert_eq!(
            check(&b, &[[0; 256]]),
            Err("feedback through a device".into())
        );
    }

    #[test]
    fn conductor_receives_strong_power_from_any_side() {
        let b = Layout(vec![
            (Pos(0, 0), Source(A)),
            (Pos(1, 0), Comparator(West, Compare)),
            (Pos(2, 0), Conductor(West)),
            (Pos(2, -1), Pad),
            (Pos(2, 1), Comparator(South, Compare)),
            (Pos(2, 2), Source(B)),
        ]);
        check(&b, &[crate::search::table(u8::max)]).unwrap();
        assert!(check(&b, &[crate::search::table(|a, _| a)]).is_err());
    }
}
