//! Stack independent cofactors of C/D on shared operand and control buses.
//! Each bank sees the same ports. A mask at the exit removes inactive rows.
use super::rom::rise;
use crate::{
    circuit::{
        A, B, C, D,
        Mode::{Compare, Sub},
    },
    design::{self, Constraints, InputMode},
    layout::{Block::*, Dir::*, Layout, Pos},
};

fn kernel(t: &[u8], pitch: u32) -> Option<Layout> {
    let limits = Constraints {
        inputs: InputMode::Wire,
        flow: true,
        input_pitch: Some(pitch),
        budget: 4,
        ..Default::default()
    };
    let mut l = design::search(&[t.to_vec()], limits).ok()?.layout;
    let port = |id| {
        l.0.iter()
            .find(|(_, b)| *b == InputWire(id))
            .map(|(p, _)| *p)
    };
    let Pos(x, h, z) = port(A)?;
    let flip = port(B)?.2 < z;
    for (p, b) in &mut l.0 {
        *p = p.offset(2 - x, -h, -z);
        if matches!(b, InputWire(_)) {
            *b = Solid;
        }
    }
    if flip {
        l.flip_z();
    }
    Some(l)
}

pub(super) fn build(t: &[u8]) -> Result<Layout, String> {
    for pitch in 2..=4 {
        let mut cache = std::collections::HashMap::new();
        let cores: Option<Vec<_>> = t
            .as_chunks::<256>()
            .0
            .iter()
            .map(|part| {
                cache
                    .entry(part)
                    .or_insert_with(|| kernel(part, pitch))
                    .clone()
            })
            .collect();
        if let Some(cores) = cores {
            return Ok(stack(cores, pitch as i32));
        }
    }
    Err("no common input pitch for the mode branches".into())
}

fn stack(cores: Vec<Layout>, pitch: i32) -> Layout {
    let mut board = Layout::default();
    let count = cores.len();
    let mut ports = vec![(A, 0, North), (B, pitch, South), (C, -8, North)];
    if count == 4 {
        ports.push((D, pitch + 8, South));
    }
    let end = cores
        .iter()
        .map(|l| l.0.iter().map(|(p, _)| p.0).max().unwrap())
        .max()
        .unwrap();
    let gate = end + 4;
    let mid = -4;
    for (i, l) in cores.into_iter().enumerate() {
        let y = i as i32 * 3;
        let last = i + 1 == count;
        for &(id, z, dir) in &ports {
            let p = Pos(0, y, z);
            if i == 0 {
                board.0.extend([
                    (p.offset(-2, 0, 0), InputWire(id)),
                    (p.offset(-1, 0, 0), Comparator(West, Compare)),
                ]);
            }
            board.0.push((p, Wire));
            if !last {
                rise(&mut board, p, dir, West);
            }
            if id == A || id == B {
                board.0.push((p.step(East), Comparator(West, Compare)));
                continue;
            }
            let invert = i & if id == C { 1 } else { 2 } != 0;
            for x in 1..gate {
                board.0.push((
                    Pos(x, y, z),
                    if x == 1 || x == gate - 1 || x % 14 == 0 {
                        Repeater(West, 1)
                    } else {
                        Wire
                    },
                ));
            }
            if invert {
                board.0.push((Pos(gate, y, z).step(dir), Barrel(15)));
            }
            board.0.push((
                Pos(gate, y, z),
                if invert { Comparator(dir, Sub) } else { Wire },
            ));
            for j in 1..z.abs_diff(mid) as i32 {
                let q = Pos(gate, y, z + j * (mid - z).signum());
                board.0.push((
                    q,
                    if j == 1 || q.2.abs_diff(mid) == 1 {
                        Repeater(dir, 1)
                    } else {
                        Wire
                    },
                ));
            }
        }
        let Pos(x, _, z) = l.pads()[0];
        board.0.extend(
            l.0.into_iter()
                .map(|(p, b)| (p.offset(0, y, 0), if b == Pad { Wire } else { b })),
        );
        let bend = gate - 2;
        for k in x + 1..bend {
            board.0.push((Pos(k, y, z), Comparator(West, Compare)));
        }
        board.0.push((Pos(bend, y, z), Solid));
        for r in mid + 1..z {
            board.0.push((Pos(bend, y, r), Comparator(South, Compare)));
        }
        let bus = Pos(gate + 3, y, mid);
        board.0.extend([
            (Pos(bend, y, mid), Solid),
            (Pos(gate - 1, y, mid), Comparator(West, Compare)),
            (Pos(gate, y, mid), Comparator(West, Sub)),
            (Pos(gate + 1, y, mid), Solid),
            (Pos(gate + 2, y, mid), Comparator(West, Compare)),
            (bus, Wire),
        ]);
        if last {
            board.0.extend([
                (bus.step(East), Comparator(West, Compare)),
                (bus.offset(2, 0, 0), Pad),
            ]);
        } else {
            rise(&mut board, bus, East, North);
        }
    }
    board
}

#[test]
fn all_mode_orders() {
    let t = crate::specs::design_builtin("alu-mix").unwrap();
    let parts: Vec<_> = t
        .as_chunks::<256>()
        .0
        .iter()
        .map(|v| kernel(v, 2).unwrap())
        .collect();
    let mut count = 0;
    for a in 0..4 {
        for b in 0..4 {
            for c in 0..4 {
                if a == b || b == c || a == c {
                    continue;
                }
                let order = [a, b, c, 6 - a - b - c];
                let layout = stack(order.map(|i| parts[i].clone()).to_vec(), 2);
                let table = order.map(|i| &t[i * 256..(i + 1) * 256]).concat();
                crate::settled::check_and_time(&layout, &[table]).unwrap();
                count += 1;
            }
        }
    }
    assert_eq!(count, 24);
}
