//! A 16 x 16 analog ROM. One B decoder per A row, with the second
//! output mirrored about the same input spine. Y pitch includes floors.
use crate::{
    circuit::{
        A, B,
        Mode::{Compare, Sub},
    },
    design::InputMode,
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Layout, Pos,
    },
};

// Ascend three levels in a square. Stone to dust is lossless, so each
// turn also gives us a full-strength tap or an isolated max junction.
pub(super) fn rise(board: &mut Layout, mut p: Pos, first: Dir, second: Dir) {
    for (step, dir) in [first, second, first.opposite(), second.opposite()]
        .into_iter()
        .enumerate()
    {
        p = p.step(dir);
        board.0.push((p, Comparator(dir.opposite(), Compare)));
        p = p.step(dir);
        if step == 2 {
            board.0.push((p, Wire));
        } else {
            board.0.push((p, Solid));
            p = p.above();
            if step != 3 {
                board.0.push((p, Wire));
            }
        }
    }
}

fn decode(board: &mut Layout, side: i32, y: i32, data: &[u8]) {
    let out = if side > 0 { West } else { East };
    let mut put = |x, z, b| board.0.push((Pos(x * side, y, z), b));
    for i in 0..15 {
        let z = 2 + i * 3;
        // Threshold B > 14-i. The previous threshold suppresses this
        // branch at every higher value, leaving exactly one enabled cell.
        put(1, z, Comparator(out, Sub));
        if i < 14 {
            put(1, z + 1, Comparator(South, Compare));
            put(1, z + 2, Barrel((14 - i) as u8));
        }
        put(2, z, Repeater(out, 1));
        put(3, z, Solid);
        put(3, z + 1, Repeater(North, 1));
        put(3, z + 2, Solid);
        // The right-hand A tap at (4,47) would energize the last
        // dust tap when B=0. Use a directional reader there instead.
        put(
            4,
            z + 2,
            if i == 14 && side > 0 {
                Repeater(out, 1)
            } else {
                Wire
            },
        );
        put(4, z, Comparator(out, Sub));
        put(5, z - 1, Barrel(15));
        put(5, z, Comparator(North, Sub));
        put(4, z + 1, Barrel(data[15 - i as usize]));
        put(5, z + 1, Comparator(out, Sub));
        put(6, z + 1, Wire);
        if i > 0 {
            put(6, z - 1, Comparator(North, Compare));
            put(6, z, Comparator(North, Compare));
        }
    }
    // The last threshold is already the inhibit signal for B = 0.
    put(5, 46, Repeater(out, 1));
    put(6, 46, Comparator(South, Sub));
    put(6, 47, Barrel(data[0]));
}
fn bank(board: &mut Layout, side: i32, row: u8, data: &[u8]) {
    let y = i32::from(row) * 3;
    let out = if side > 0 { West } else { East };
    decode(board, side, y, data);
    let mut put = |x, z, b| board.0.push((Pos(x * side, y, z), b));
    for x in 7..14 {
        put(x, 45, Comparator(out, Compare));
    }
    put(14, 45, Solid);

    // The upper lane carries A. Either positive difference disables
    // the entire row before it can join the output column.
    let mut top = |x, z, b| board.0.push((Pos(x * side, y + 1, z), b));
    let start = if side > 0 { 4 } else { 0 };
    if start == 4 {
        top(4, 47, Wire);
        top(4, 46, Solid);
    }
    // Structures place barrel entities last. Bridge over the data
    // barrel with stone so its absence during loading cannot pop a diode.
    for x in start + 1..19 {
        top(
            x,
            47,
            if x % 2 == 0 {
                Solid
            } else {
                Comparator(out, Compare)
            },
        );
    }
    top(19, 47, Wire);
    top(19, 46, Comparator(South, Compare));
    top(19, 45, Wire);
    top(19, 44, Comparator(South, Sub));
    top(20, 44, Comparator(out.opposite(), Compare));
    top(21, 44, Barrel(row));
    top(18, 45, Comparator(out.opposite(), Compare));
    top(17, 45, Wire);
    top(16, 46, Barrel(row));
    top(16, 45, Comparator(South, Sub));
    top(16, 44, Repeater(South, 1));
    top(19, 43, Repeater(South, 1));
    for x in 16..=19 {
        top(x, 42, Wire);
    }
    top(16, 43, Wire);
    top(15, 43, Repeater(out.opposite(), 1));
    top(14, 45, Wire);
    top(14, 44, Comparator(South, Compare));
    top(14, 43, Comparator(South, Sub));
    top(14, 42, Wire);
    top(13, 42, Comparator(out.opposite(), Compare));
    top(12, 42, if row == 15 { Pad } else { Wire });
    if row != 15 {
        rise(board, Pos(side * 12, y + 1, 42), out, North);
    }
}

fn spine(board: &mut Layout, y: i32, start: Block) {
    board.0.push((Pos(0, y, 0), start));
    for z in 1..=44 {
        board.0.push((
            Pos(0, y, z),
            if z % 3 == 2 {
                Wire
            } else {
                Comparator(North, Compare)
            },
        ));
    }
}

// One row suffices if all outputs factor through the same nibble.
pub(super) fn remap(mut board: Layout, address: Block, maps: &[[u8; 16]]) -> Layout {
    spine(&mut board, 0, address);
    for (i, map) in maps.iter().enumerate() {
        let side = if i == 0 { -1 } else { 1 };
        decode(&mut board, side, 0, map);
        let p = Pos(8 * side, 0, 45);
        board.0.extend([
            (
                Pos(7 * side, 0, 45),
                Comparator(if i == 0 { East } else { West }, Compare),
            ),
            (p, Solid),
            (p.offset(0, 0, 1), Comparator(North, Compare)),
            (p.offset(0, 0, 2), Pad),
        ]);
    }
    board
}

pub(crate) fn build(targets: &[Vec<u8>], inputs: InputMode) -> Layout {
    let mut board = Layout::default();
    let input = match inputs {
        InputMode::Wire => InputWire,
        InputMode::Barrel => Source,
    };
    board.0.extend([
        (Pos(-12, 0, 0), input(B)),
        (Pos(-11, 0, 0), Comparator(West, Compare)),
        (Pos(2, 0, 47), input(A)),
        (Pos(1, 0, 47), Comparator(East, Compare)),
        (Pos(0, 0, 47), Solid),
    ]);
    for a in 0..16 {
        let y = 3 * a;
        let b = Pos(-10, y, 0);
        let addr = Pos(0, y + 1, 47);
        board.0.extend([(b, Wire), (addr, Wire)]);
        board.0.push((Pos(0, y, 45), Solid));
        if a != 15 {
            rise(&mut board, b, South, West);
            rise(&mut board, addr, North, East);
        }
        for x in -9..0 {
            board.0.push((Pos(x, y, 0), Comparator(West, Compare)));
        }
        spine(&mut board, y, Wire);
        for (index, t) in targets.iter().enumerate() {
            if index == 1 {
                board.0.extend([
                    (Pos(3, y, 47), Comparator(West, Compare)),
                    (Pos(4, y, 47), Solid),
                ]);
            }
            bank(
                &mut board,
                if index == 0 { -1 } else { 1 },
                a as u8,
                &t[a as usize * 16..],
            );
        }
    }
    board
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{design::Constraints, search::table, settled::check_and_time};

    #[test]
    fn arbitrary_dual_tables_share_both_ports() {
        let mut seed = 173u32;
        let targets: Vec<Vec<u8>> = (0..2)
            .map(|_| {
                (0..256)
                    .map(|_| {
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        (seed >> 28) as u8
                    })
                    .collect()
            })
            .collect();
        for inputs in [InputMode::Wire, InputMode::Barrel] {
            let board = build(&targets, inputs);
            assert_eq!(
                board
                    .0
                    .iter()
                    .filter(|(_, b)| matches!(b, InputWire(_) | Source(_)))
                    .count(),
                2
            );
            let (depth, t) = check_and_time(&board, &targets).unwrap();
            assert_eq!(depth, 115);
            assert_eq!(t.trials, 512);
        }
    }

    #[test]
    fn nonlinear_remap_can_share_a_computed_address() {
        let targets = vec![
            table(|a, b| (a.saturating_sub(b) * 7) % 16).to_vec(),
            table(u8::saturating_sub).to_vec(),
        ];
        let d = super::super::lookup(
            &targets,
            Constraints {
                inputs: InputMode::Wire,
                budget: 400,
                depth: 100,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(d.layout.bounds().1.1, 1);
    }
}
