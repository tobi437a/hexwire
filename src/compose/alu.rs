//! Factor one selector out of a four-operation table before routing.
use super::*;
use crate::circuit::{D, Id};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transform {
    Clear,
    Complement,
}

// The same operand transformation must work for both settings of the
// other control. Compare every row before spending time on the core.
fn factor(table: &[u8], control: Id, operand: Id) -> Option<(Transform, Vec<u8>)> {
    let bit = if control == C { 256 } else { 512 };
    let digit = if operand == A { 0xf0 } else { 0x0f };
    let low = (0..1024).filter(|i| i & bit == 0);
    if low.clone().all(|i| table[i | bit] == table[i]) {
        return None;
    }
    let transform = if low.clone().all(|i| table[i | bit] == table[i & !digit]) {
        Transform::Clear
    } else if low.clone().all(|i| table[i | bit] == table[i ^ digit]) {
        Transform::Complement
    } else {
        return None;
    };
    Some((transform, low.map(|i| table[i]).collect()))
}

// A new stage can bury another input or leave it arriving too early.
// Try pushing it out through readers, either replacing the old input
// stone or keeping it to fan out to adjacent dust and devices.
fn delays(board: &Layout, port: Pos, flow: bool, spare: usize) -> Vec<Layout> {
    let mut choices = vec![board.clone()];
    for dir in DIRS {
        if flow && dir != West {
            continue;
        }
        for keep in [false, true] {
            let mut l = board.clone();
            let index = l.0.iter().position(|(q, _)| *q == port).unwrap();
            let (_, input) = l.0.remove(index);
            let mut end = port;
            if keep {
                l.0.push((port, Conductor(dir)));
                end = end.step(dir);
            }
            for _ in 0..spare {
                if l.at(end).is_some() {
                    break;
                }
                l.0.push((end, Comparator(dir, Mode::Compare)));
                end = end.step(dir);
                if l.at(end).is_some() {
                    break;
                }
                l.0.push((end, input));
                choices.push(l.clone());
                l.0.pop();
            }
        }
    }
    choices
}

fn attach(ranked: &mut Ranked, core: &Layout, operand: Id, control: Id, front: Option<&Layout>) {
    let port = |id| {
        core.0
            .iter()
            .find_map(|&(p, b)| (b == InputWire(id)).then_some(p))
    };
    let (Some(p), Some(other), Some(mode)) = (
        port(operand),
        port(if operand == A { B } else { A }),
        port(if control == C { D } else { C }),
    ) else {
        return;
    };
    let flow = ranked.limits.flow;
    let mut offer = |board: Layout| {
        if Grid::new(&board).is_err() {
            return;
        }
        let spare = ranked.limits.budget.saturating_sub(board.devices()).min(3);
        for delayed in delays(&board, other, flow, spare) {
            for candidate in delays(&delayed, mode, flow, spare) {
                ranked.consider(candidate);
            }
        }
    };
    for dir in DIRS {
        if flow && dir != West {
            continue;
        }
        let gate = p.step(dir);
        let rear = gate.step(dir);
        if let Some(front) = front {
            // With a binary control |X-control| is X or 15-X.
            for (l, [pad]) in symmetries(front, [front.pads()[0]]) {
                for dest in [rear, rear.above()] {
                    let mut b = shift3(&l, dest.0 - pad.0, dest.1 - pad.1, dest.2 - pad.2);
                    for (_, block) in &mut b.0 {
                        *block = match *block {
                            InputWire(A) => InputWire(operand),
                            InputWire(B) => InputWire(control),
                            _ => continue,
                        };
                    }
                    if let Some(board) =
                        join(&b, dest, dest, core, p, Some((gate, dir, None)), None)
                    {
                        offer(board);
                    }
                }
            }
        } else {
            for side in dir.sides() {
                let mut board = core.clone();
                board.0.iter_mut().find(|(q, _)| *q == p).unwrap().1 = Conductor(dir);
                board.0.extend([
                    (gate, Comparator(dir, Mode::Sub)),
                    (rear, InputWire(operand)),
                    (gate.step(side), Wire),
                    (rear.step(side), InputWire(control)),
                ]);
                offer(board);
            }
        }
    }
}

pub(crate) fn compose_alu(targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
    let mut ranked = Ranked {
        targets,
        limits,
        flag_index: 0,
        best: None,
    };
    for control in [C, D] {
        for operand in [A, B] {
            let Some((transform, core)) = factor(&targets[0], control, operand) else {
                continue;
            };
            let stage = Constraints {
                rank: RankMode::Latency,
                ..limits
            };
            let front = if transform == Transform::Complement {
                if limits.budget < 6 || limits.height.is_none() {
                    continue;
                }
                let Ok(diff) = search(
                    &[crate::search::table(u8::abs_diff).to_vec()],
                    Constraints {
                        flow: false,
                        budget: 4,
                        ..stage
                    },
                ) else {
                    continue;
                };
                Some(diff.layout)
            } else {
                None
            };
            let budget = limits
                .budget
                .saturating_sub(1 + front.as_ref().map_or(0, Layout::devices));
            if budget == 0 {
                continue;
            }
            let mut caps = vec![budget.min(4), budget];
            caps.dedup();
            for cap in caps {
                let Ok(mut base) = search(
                    std::slice::from_ref(&core),
                    Constraints {
                        budget: cap,
                        ..stage
                    },
                ) else {
                    continue;
                };
                for (_, b) in &mut base.layout.0 {
                    if *b == InputWire(C) && control == C {
                        *b = InputWire(D)
                    }
                }
                attach(&mut ranked, &base.layout, operand, control, front.as_ref());
                break;
            }
        }
    }
    ranked.best.map(|(_, d)| d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::specs::{design_builtin, parse_design_table};

    #[test]
    fn infer_only_exact_shared_operand_transforms() {
        let core =
            parse_design_table(include_str!("../../examples/tables/select_sat.hex")).unwrap();
        let mut small = design_builtin("alu4").unwrap();
        assert_eq!(factor(&small, C, A), Some((Transform::Clear, core.clone())));
        let arith =
            parse_design_table(include_str!("../../examples/tables/alu_arith.hex")).unwrap();
        assert_eq!(factor(&arith, D, A), Some((Transform::Complement, core)));
        small[1023] ^= 1;
        assert!(factor(&small, C, A).is_none());
        let bus = parse_design_table(include_str!("../../examples/tables/alu_bus.hex")).unwrap();
        assert!(factor(&bus, C, B).is_none());
        assert_eq!(factor(&bus, D, B).unwrap().0, Transform::Clear);
    }

    #[test]
    fn reject_unsupported_ports_and_table_shapes() {
        let target = design_builtin("alu4").unwrap();
        assert!(search(std::slice::from_ref(&target), Constraints::default()).is_err());
        let wire = Constraints {
            inputs: InputMode::Wire,
            ..Default::default()
        };
        assert!(search(&[target.clone(), target.clone()], wire).is_err());
        assert!(
            search(
                &[target],
                Constraints {
                    tile: TileSpec::parse("z:4"),
                    ..wire
                }
            )
            .is_err()
        );
        for len in [1023, 1025] {
            assert!(parse_design_table(&"0".repeat(len)).is_err())
        }
    }
}
