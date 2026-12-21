use super::*;

// All ports meet the bus at Y=3. Inputs enter from the north at Z=6.
// Outputs turn north and finish on dust at Z=8.
pub(super) fn product(high: bool) -> Layout {
    let targets = [
        table(|a, b| a * b % 16).to_vec(),
        table(|a, b| a * b / 16).to_vec(),
    ];
    let mut board = rom::build(&targets[..1 + usize::from(high)], InputMode::Wire);
    for (p, b) in &mut board.0 {
        *p = p.offset(0, 6, 20);
        *b = match *b {
            InputWire(_) => Solid,
            Pad => Wire,
            _ => *b,
        };
    }
    // Approach B from the north, A under the ROM then back around its south edge.
    for (x, end) in [(-16, 14), (8, 74)] {
        for z in 7..=end {
            board.0.push((
                Pos(x, 3, z),
                if z % 2 == 1 {
                    Comparator(North, Compare)
                } else {
                    Solid
                },
            ));
        }
    }
    for i in 0..3 {
        let y = 3 + i;
        let z = 14 + 2 * i;
        let x = 8 - 2 * i;
        board.0.extend([
            (Pos(-16, y, z + 1), Comparator(North, Compare)),
            (Pos(-16, y, z + 2), Solid),
            (Pos(-16, y + 1, z + 2), Wire),
            (Pos(x - 1, y, 74), Comparator(East, Compare)),
            (Pos(x - 2, y, 74), Solid),
            (Pos(x - 2, y + 1, 74), Wire),
        ]);
    }
    for x in -15..-12 {
        board.0.push((
            Pos(x, 6, 20),
            if x % 2 != 0 {
                Comparator(West, Compare)
            } else {
                Solid
            },
        ));
    }
    for z in 68..74 {
        board.0.push((Pos(2, 6, z), Comparator(South, Compare)));
    }

    // Bring each roof pad to the north edge. A square spiral of four
    // support readers drops four blocks per turn with no dust loss.
    for sign in [-1, 1].into_iter().take(1 + usize::from(high)) {
        let x = 10 * sign;
        let inward = if sign > 0 { East } else { West };
        board.0.extend([
            (Pos(x + sign, 52, 62), Comparator(inward, Compare)),
            (Pos(x, 52, 62), Solid),
            (Pos(x, 53, 62), Wire),
        ]);
        for z in 12..62 {
            board.0.push((
                Pos(x, 53, z),
                if z % 2 != 0 {
                    Comparator(South, Compare)
                } else if z == 12 {
                    Wire
                } else {
                    Solid
                },
            ));
        }
        let mut p = Pos(x, 53, 12);
        for dir in [North, inward, South, inward.opposite()]
            .into_iter()
            .cycle()
            .take(48)
            .chain([North, North])
        {
            p = p.below().step(dir);
            board.0.push((p, Comparator(dir.opposite(), Compare)));
            p = p.step(dir);
            board.0.push((p, Wire));
        }
        debug_assert_eq!(p, Pos(x, 3, 8));
    }
    board
}

// Use the CCA's opposed differences. A positive excess enables the
// wrapped branch (excess - 1) and masks the inverted deficit.
pub(super) fn add(carry: bool) -> Result<Layout, String> {
    let mut board = crate::cca::half_stage()?;
    for (_, b) in &mut board.0 {
        if matches!(b, InputWire(_)) {
            *b = Solid
        }
    }
    let mut put = |x, h, z, b| board.0.push((Pos(x, h, z), b));
    let buf = Comparator(West, Compare);
    for x in -5..0 {
        put(x, 0, 2, buf);
        if x > -4 {
            put(x, 0, -1, buf);
        }
    }
    put(-4, 0, -2, Solid);
    put(-5, 0, -2, buf);
    put(-4, 0, -1, Wire);
    put(5, 0, 0, Wire);
    put(5, 0, 2, Wire);
    put(6, 0, 0, buf);
    put(6, 0, 1, Barrel(15));
    put(6, 0, 2, Repeater(West, 1));
    put(7, 0, 0, Wire);
    put(7, 0, 1, Comparator(West, Sub));
    put(7, 0, 2, Wire);
    put(8, 0, 1, Wire);
    put(9, 0, 1, buf);
    put(10, 0, 1, Wire);
    put(5, 1, 3, Wire);
    put(6, 1, 3, Wire);
    put(7, 1, 3, buf);
    put(8, 1, 3, Solid);
    put(8, 0, 3, Wire);
    put(9, 0, 3, buf);
    put(10, 0, 3, Solid);
    put(10, 0, 2, Comparator(South, Compare));
    for z in -6..=0 {
        put(
            10,
            0,
            z,
            if z == -6 {
                Solid
            } else {
                Comparator(South, Compare)
            },
        );
    }
    if carry {
        // Convert a binary flag to a numeric carry using 1 - (1 - flag).
        put(7, -1, 3, Comparator(North, Compare));
        put(7, -1, 4, Wire);
        put(6, -1, 5, Barrel(1));
        put(7, -1, 5, Comparator(West, Sub));
        put(8, -1, 5, Wire);
        put(7, -1, 6, Barrel(1));
        put(8, -1, 6, Comparator(West, Sub));
        put(9, -1, 6, Solid);
        put(9, 0, 6, Wire);
        put(9, 0, 7, Comparator(North, Compare));
        put(9, 0, 8, Solid);
    }
    for (z, end) in [(-6, 10), (8, 9)] {
        if z > 0 && !carry {
            break;
        }
        for x in -4..end {
            put(
                x,
                0,
                z,
                if x == -4 {
                    Wire
                } else {
                    Comparator(East, Compare)
                },
            );
        }
    }
    board.rotate();
    for (p, _) in &mut board.0 {
        *p = p.offset(0, 3, 12)
    }
    Ok(board)
}
