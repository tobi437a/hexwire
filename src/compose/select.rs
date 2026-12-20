//! Compose a selector from smaller tables when direct driver pairing fails.
use super::*;

// Factor f(A,B,C) into g(A,h(B,C)) by matching whole columns.
fn factor(target: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let outer = &target[..256];
    // Require dependence on A. The recursive search for h has identical
    // rows, so this bounds the number of column factorizations to one.
    let rows = outer.as_chunks::<16>().0;
    if rows.iter().all(|row| row == &rows[0]) {
        return None;
    }
    let mut map = [0; 16];
    for (b, slot) in map.iter_mut().enumerate() {
        *slot = (0..16).find(|&k| (0..16).all(|a| outer[16 * a + k] == target[256 + 16 * a + b]))?
            as u8;
    }
    Some((
        outer.to_vec(),
        table3(|_, b, c| if c == 0 { b } else { map[b as usize] }),
    ))
}

// Expose the other operand on the same west edge as the first stage.
fn extend(board: &mut Layout, p: Pos, west: i32, bend: i32) {
    board.0.iter_mut().find(|(q, _)| *q == p).unwrap().1 = Conductor(West);
    let p = if bend == 0 {
        p
    } else {
        let facing = if bend < 0 { North } else { South };
        board
            .0
            .push((p.step(West), Comparator(West, Mode::Compare)));
        let turn = p.offset(-2, 0, 0);
        board.0.push((turn, Conductor(facing)));
        board
            .0
            .push((turn.step(facing), Comparator(facing, Mode::Compare)));
        let start = turn.step(facing).step(facing);
        board.0.push((start, Conductor(West)));
        start
    };
    board.0.push((Pos(west, p.1, p.2), InputWire(A)));
    for x in west + 1..p.0 {
        let block = if (p.0 - x) % 2 == 1 || x == west + 1 {
            Comparator(West, Mode::Compare)
        } else {
            Conductor(West)
        };
        board.0.push((Pos(x, p.1, p.2), block));
    }
}

pub(crate) fn compose_select(targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
    if limits.height.is_none() || limits.tile.is_some() {
        return None;
    }
    let (low, high) = targets[0].split_at(256);
    if low == high {
        return None;
    }
    if low.iter().zip(high).all(|(l, h)| l >= h) {
        // Strict in at least one row. Reversing the halves can only take
        // this path once and makes an ordered split available.
        let reversed = [high, low].concat();
        if let Ok(d) = search(
            &[reversed],
            Constraints {
                flow: true,
                ..limits
            },
        ) && let Some(result) = invert_selector(d.layout, targets, limits)
        {
            return Some(result);
        }
    }
    columns(targets, limits).or_else(|| stacked(targets, limits))
}

fn invert_selector(layout: Layout, targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
    let mut ranked = Ranked {
        targets,
        limits,
        flag_index: 0,
        best: None,
    };
    for side in [North, South] {
        let mut board = Layout::default();
        for &(p, b) in &layout.0 {
            if let InputWire(id) = b {
                board.0.push((p, Conductor(West)));
                let reader = p.step(West);
                let rear = reader.step(West);
                if id == C {
                    board.0.extend([
                        (reader, Comparator(West, Mode::Sub)),
                        (rear, FullBarrel),
                        (reader.step(side), Wire),
                        (rear.step(side), b),
                    ]);
                } else {
                    board
                        .0
                        .extend([(reader, Comparator(West, Mode::Compare)), (rear, b)]);
                }
            } else {
                board.0.push((p, b));
            }
        }
        ranked.consider(board);
    }
    ranked.best.map(|(_, d)| d)
}

fn columns(targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
    let (outer, inner) = factor(&targets[0])?;
    // A downward jump along a column provides a possible hidden split
    // for the existing two-output stage solver.
    let mut flag = vec![0; 256];
    for i in 16..256 {
        flag[i] = if outer[i] < outer[i - 16] {
            15
        } else {
            flag[i - 16]
        };
    }
    let stage = Constraints {
        flow: true,
        rank: RankMode::Latency,
        ..limits
    };
    let first = search(&[inner], stage).ok()?.layout;
    if first.0.iter().any(|&(_, b)| b == InputWire(A)) {
        return None;
    }
    let mut second = search(
        &[outer.clone(), flag],
        Constraints {
            budget: stage.budget.min(9),
            ..stage
        },
    )
    .ok()?
    .layout;
    // The inferred flag has no external consumer. Drop its pad and any
    // redundant drivers only if the remaining value passes all 256 rows.
    let flag = second.pads()[1];
    second.0.iter_mut().find(|(p, _)| *p == flag)?.1 = Wire;
    for i in (0..second.0.len()).rev() {
        if !matches!(
            second.0[i].1,
            Repeater(_) | Comparator(..) | Wire | Conductor(_)
        ) {
            continue;
        }
        let removed = second.0.remove(i);
        if crate::settled::check_and_time(&second, std::slice::from_ref(&outer)).is_err() {
            second.0.insert(i, removed);
        }
    }
    let mut ranked = Ranked {
        targets,
        limits,
        flag_index: 0,
        best: None,
    };
    let (Pos(west, _, _), _) = first.bounds();
    let value = first.pads()[0];
    for flip in [false, true] {
        let mut right = second.clone();
        if flip {
            right.flip_z()
        }
        let find = |block| right.0.iter().find(|(_, b)| *b == block).map(|p| p.0);
        let b = find(InputWire(B))?;
        let a = find(InputWire(A))?;
        for start in [value, value.below()] {
            let input = start.offset(2, 0, 0);
            let delta = |p: Pos| p.offset(input.0 - b.0, input.1 - b.1, input.2 - b.2);
            let Pos(x, y, z) = delta(Pos(0, 0, 0));
            let rhs = shift3(&right, x, y, z);
            let Some(board) = join(
                &first,
                value,
                value,
                &rhs,
                input,
                Some((start.step(East), West, None)),
                limits.height,
            ) else {
                continue;
            };
            for bend in [0, -1, 1] {
                let mut board = board.clone();
                extend(&mut board, delta(a), west, bend);
                ranked.consider(board);
            }
        }
    }
    ranked.best.map(|(_, d)| d)
}

// For pointwise ordered halves L <= H, max(L, C - (15-H)) selects
// the requested value. Route two planar functions at the same input pitch.
fn stacked(targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
    let (low, high) = targets[0].split_at(256);
    if low == high || low.iter().zip(high).any(|(l, h)| l > h) || limits.height? < 4 {
        return None;
    }
    let mut ranked = Ranked {
        targets,
        limits,
        flag_index: 0,
        best: None,
    };
    for pitch in 2..=4 {
        let stage = Constraints {
            input_pitch: Some(pitch),
            height: None,
            flow: true,
            rank: RankMode::Latency,
            ..limits
        };
        let layer = |vals: Vec<u8>, y| {
            let mut l = search(&[vals], stage).ok()?.layout;
            let input = |id| l.0.iter().find(|(_, b)| *b == InputWire(id)).map(|p| p.0);
            let Pos(x, h, z) = input(A)?;
            let flip = z > input(B)?.2;
            l = shift3(&l, 4 - x, y - h, -z);
            if flip {
                l.flip_z()
            }
            Some(l)
        };
        let Some(mut lower) = layer(low.to_vec(), 1) else {
            continue;
        };
        let Some(mut upper) = layer(high.iter().map(|v| 15 - v).collect(), 3) else {
            continue;
        };
        let Pos(l, _, z) = lower.pads()[0];
        let Pos(h, _, q) = upper.pads()[0];
        if z != q || l > h + 2 {
            continue;
        }
        let cmp = Comparator(West, Mode::Compare);
        let stone = Conductor(West);
        let mut layout = Layout::default();
        for (id, row) in [(A, 0), (B, pitch as i32)] {
            layout.0.extend([
                (Pos(0, 2, row), InputWire(id)),
                (Pos(1, 2, row), cmp),
                (Pos(2, 2, row), stone),
            ]);
            for y in [1, 3] {
                layout
                    .0
                    .extend([(Pos(2, y, row), Wire), (Pos(3, y, row), cmp)]);
            }
        }
        for layer in [&mut lower, &mut upper] {
            for (p, b) in layer.0.drain(..) {
                layout.0.push((
                    p,
                    match b {
                        InputWire(_) => stone,
                        Pad => Wire,
                        _ => b,
                    },
                ));
            }
        }
        // Bring C to the rear of a subtractor beside the upper output.
        // Return to the output row after one isolating comparator.
        let end = h + 4;
        for x in l + 1..end {
            layout.0.push((Pos(x, 1, z), cmp))
        }
        layout.0.extend([
            (Pos(end, 1, z), stone),
            (Pos(end, 2, z), Pad),
            (Pos(end, 3, z), stone),
            (Pos(h + 2, 3, z), Wire),
            (Pos(h + 3, 3, z), cmp),
        ]);
        for row in [z + 1, z - 1] {
            let mut board = layout.clone();
            board.0.push((Pos(0, 3, row), InputWire(C)));
            for x in 1..h {
                board.0.push((
                    Pos(x, 3, row),
                    if x == 1 || x == h - 1 {
                        Repeater(West)
                    } else {
                        Wire
                    },
                ));
            }
            board.0.extend([
                (Pos(h, 3, row), Comparator(West, Mode::Sub)),
                (Pos(h + 1, 3, row), cmp),
                (Pos(h + 2, 3, row), stone),
            ]);
            ranked.consider(board);
        }
    }
    ranked.best.map(|(_, d)| d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_matching_requires_the_entire_column() {
        let mut table = table3(|a, b, c| {
            let column = if c == 0 { b } else { (b * 3 + 1) % 16 };
            a ^ column
        });
        let (outer, inner) = factor(&table).unwrap();
        for (i, &expected) in table.iter().enumerate() {
            assert_eq!(outer[(i % 256) / 16 * 16 + inner[i] as usize], expected);
        }
        assert!(factor(&inner).is_none());
        table[511] ^= 1;
        assert!(factor(&table).is_none());
    }

    #[test]
    fn mode_tables_match_independent_arithmetic() {
        let tables = [
            (
                include_str!("../../examples/tables/select_mux.hex"),
                table3(|a, b, c| if c == 0 { a } else { b }),
            ),
            (
                include_str!("../../examples/tables/select_abs.hex"),
                table3(|a, b, c| {
                    if c == 0 {
                        a.saturating_sub(b)
                    } else {
                        a.abs_diff(b)
                    }
                }),
            ),
            (
                include_str!("../../examples/tables/select_sat.hex"),
                table3(|a, b, c| {
                    if c == 0 {
                        a.saturating_sub(b)
                    } else {
                        (a + b).min(15)
                    }
                }),
            ),
            (
                include_str!("../../examples/tables/select_wrap.hex"),
                table3(|a, b, c| {
                    if c == 0 {
                        (a + b) % 16
                    } else {
                        (16 + a - b) % 16
                    }
                }),
            ),
            (
                include_str!("../../examples/tables/select_min.hex"),
                table3(|a, b, c| if c == 0 { a.min(b) } else { a.max(b) }),
            ),
        ];
        for (text, expected) in tables {
            assert_eq!(crate::specs::parse_design_table(text).unwrap(), expected);
        }
    }
}
