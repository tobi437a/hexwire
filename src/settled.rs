//! Scalar fixed-point check of the placed blocks, independent of the
//! synthesis graph. Models the restricted routing rules used by the two
//! placers. Timing and update order are checked separately in Minecraft.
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

pub fn check(board: &Layout, targets: &[Spec]) -> Result<(), String> {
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
    for row in 0..256 {
        values.fill(0);
        let mut settled = false;
        // A transient can bounce between neighboring wires until it loses
        // all 15 levels. Both placers use at most one dust run per output.
        // These are fixed-point iterations, not a game-tick prediction.
        for _ in 0..=index.len() + 15 * pads.len() {
            for (i, &(p, block)) in board.0.iter().enumerate() {
                let read = |d: Dir, rear: bool| {
                    let pos = p.step(d);
                    let Some(&j) = index.get(&pos) else { return 0 };
                    match board.0[j].1 {
                        Solid if rear => index.get(&pos.step(d)).map_or(0, |&k| values[k]),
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
                    Source(ONE) => 1,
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
    Ok(())
}
