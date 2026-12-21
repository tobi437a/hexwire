//! Small, fixed and synthesized structures with independently specified pad functions.
//! GameTest records every dust, diode and torch, including internal signals.
use hexwire::{
    circuit::{
        A, B, C,
        Mode::{Compare, Sub},
    },
    design::{self, Constraints, InputMode},
    grid::Arm,
    layout::{Block::*, Dir::*, Footprint, Layout, Pos},
    nbt,
    physical::Compiled,
    search::{Signal, table, table3},
    settled::{check_and_time, inputs_for, plans},
};
use std::{fs, path::Path};

struct Probe {
    name: &'static str,
    board: Layout,
    targets: Vec<Vec<u8>>,
}

fn fixtures() -> Vec<Probe> {
    let step = |name, support, cap| {
        let mut board = Layout(vec![
            (Pos(-2, 0, 0), Source(A)),
            (Pos(-1, 0, 0), Comparator(West, Compare)),
            (Pos(0, 0, 0), Pad),
            (Pos(1, 0, 0), support),
            (Pos(1, 1, 0), Wire),
            (Pos(2, 1, 0), Comparator(East, Compare)),
            (Pos(3, 1, 0), Source(B)),
            (Pos(1, 1, 1), Pad),
        ]);
        if let Some(b) = cap {
            board.0.push((Pos(0, 1, 0), b));
        }
        let open = cap != Some(Solid);
        Probe {
            name,
            board,
            targets: vec![
                table(|a, b| {
                    if open && support == Solid {
                        a.max(b.saturating_sub(1))
                    } else {
                        a
                    }
                })
                .to_vec(),
                table(|a, b| if open { b.max(a.saturating_sub(1)) } else { b }.saturating_sub(1))
                    .to_vec(),
            ],
        }
    };
    vec![
        // A wakes the subtractor, B restores the old difference, then
        // the delayed C side arrives just before the pending tick fires.
        Probe {
            name: "pending_compare",
            board: Layout(vec![
                (Pos(-2, 0, 0), Source(A)),
                (Pos(-1, 0, 0), Comparator(West, Compare)),
                (Pos(0, 0, -2), Source(B)),
                (Pos(0, 0, -1), Comparator(North, Compare)),
                (Pos(0, 0, 3), Source(C)),
                (Pos(0, 0, 2), Comparator(South, Compare)),
                (Pos(0, 0, 1), Comparator(South, Compare)),
                (Pos(0, 0, 0), Comparator(West, Sub)),
                (Pos(1, 0, 0), Solid),
                (Pos(1, 1, 0), Pad),
            ]),
            targets: vec![table3(|a, b, c| a.saturating_sub(b.max(c)))],
        },
        // The subtractor and B's second reader both feed diodes. A's
        // reader schedules the subtractor first despite the longer path.
        Probe {
            name: "queue_order",
            board: Layout(vec![
                (Pos(-2, 0, 0), Source(A)),
                (Pos(-1, 0, 0), Comparator(West, Compare)),
                (Pos(0, 0, -3), Source(B)),
                (Pos(0, 0, -2), Comparator(North, Compare)),
                (Pos(0, 0, -1), Comparator(North, Compare)),
                (Pos(0, 0, 0), Comparator(West, Sub)),
                (Pos(1, 0, 0), Comparator(West, Compare)),
                (Pos(2, 0, 0), Solid),
                (Pos(2, 1, 0), Pad),
            ]),
            targets: vec![table(u8::saturating_sub).to_vec()],
        },
        // The same stone feeds both ports via separate dust. Its west
        // branch can wake the subtractor before the north branch catches up.
        Probe {
            name: "dust_fork",
            board: Layout(vec![
                (Pos(2, 0, 0), Source(A)),
                (Pos(1, 0, 0), Comparator(East, Compare)),
                (Pos(0, 0, 0), Solid),
                (Pos(0, 0, -1), Wire),
                (Pos(-1, 0, 0), Wire),
                (Pos(-1, 0, 3), Source(B)),
                (Pos(-1, 0, 2), Comparator(South, Compare)),
                (Pos(-1, 0, 1), Comparator(South, Compare)),
                (Pos(-1, 0, -1), Comparator(South, Sub)),
                (Pos(-1, 0, -2), Solid),
                (Pos(-1, 1, -2), Pad),
            ]),
            targets: vec![table(|a, b| b.saturating_sub(a)).to_vec()],
        },
        step("stairs", Solid, None),
        step("glass_step", Glass, None),
        step("slab_step", TopSlab, None),
        Probe {
            name: "slab_ladder",
            board: Layout(vec![
                (Pos(-2, 0, 0), Source(A)),
                (Pos(-1, 0, 0), Comparator(West, Compare)),
                (Pos(0, 0, 0), Pad),
                (Pos(1, 0, 0), TopSlab),
                (Pos(1, 1, 0), Wire),
                (Pos(0, 1, 0), TopSlab),
                (Pos(0, 2, 0), Wire),
                (Pos(1, 2, 0), TopSlab),
                (Pos(1, 3, 0), Wire),
                (Pos(2, 3, 0), Comparator(East, Compare)),
                (Pos(3, 3, 0), Source(B)),
                (Pos(1, 3, 1), Pad),
            ]),
            targets: vec![
                table(|a, _| a).to_vec(),
                table(|a, b| b.max(a.saturating_sub(3)).saturating_sub(1)).to_vec(),
            ],
        },
        Probe {
            name: "torch_tower",
            board: Layout(vec![
                (Pos(-2, 0, 0), Source(A)),
                (Pos(-1, 0, 0), Comparator(West, Compare)),
                (Pos(0, 0, 0), Solid),
                (Pos(0, 1, 0), Torch),
                (Pos(0, 1, 1), Pad),
                (Pos(0, 2, 0), Solid),
                (Pos(0, 3, 0), Torch),
                (Pos(0, 4, 0), Solid),
                (Pos(0, 5, 0), Pad),
            ]),
            targets: vec![
                table(|a, _| 15 * u8::from(a == 0)).to_vec(),
                table(|a, _| 15 * u8::from(a != 0)).to_vec(),
            ],
        },
        Probe {
            name: "torch_weak",
            board: Layout(vec![
                (Pos(-2, 0, 0), Source(A)),
                (Pos(-1, 0, 0), Comparator(West, Compare)),
                (Pos(0, 0, 0), Wire),
                (Pos(1, 0, 0), Solid),
                (Pos(1, 1, 0), Torch),
                (Pos(2, 1, 0), Repeater(West, 1)),
                (Pos(3, 1, 0), Pad),
            ]),
            targets: vec![table(|a, _| 15 * u8::from(a == 0)).to_vec()],
        },
        Probe {
            name: "torch_constant",
            board: Layout(vec![
                (Pos(0, 0, 0), TopSlab),
                (Pos(0, 1, 0), Torch),
                (Pos(1, 1, 0), Comparator(West, Sub)),
                (Pos(2, 1, 0), Pad),
                (Pos(1, 1, -1), Comparator(North, Compare)),
                (Pos(1, 1, -2), Source(A)),
                // The torch feeds the east comparator's rear. The west comparator ignores it on the side.
                (Pos(-1, 1, -2), Source(B)),
                (Pos(-1, 1, -1), Comparator(North, Compare)),
                (Pos(-1, 1, 0), Comparator(North, Sub)),
                (Pos(-1, 1, 1), Solid),
                (Pos(-1, 2, 1), Pad),
            ]),
            targets: vec![table(|a, _| 15 - a).to_vec(), table(|_, b| b).to_vec()],
        },
        step("cut_step", Solid, Some(Solid)),
        step("glass_ceiling", Solid, Some(Glass)),
        Probe {
            name: "strong_fork",
            board: Layout(vec![
                (Pos(-2, 0, 0), Source(A)),
                (Pos(-1, 0, 0), Comparator(West, Compare)),
                (Pos(0, 0, 0), Solid),
                (Pos(0, 1, 0), Pad),
                (Pos(0, -1, 0), Wire),
                (Pos(1, -1, 0), Repeater(West, 1)),
                (Pos(2, -1, 0), Pad),
            ]),
            targets: vec![
                table(|a, _| 15 * u8::from(a != 0)).to_vec(),
                table(|a, _| a).to_vec(),
            ],
        },
        Probe {
            name: "weak_tap",
            board: Layout(vec![
                (Pos(-2, 1, 0), Source(A)),
                (Pos(-1, 1, 0), Comparator(West, Compare)),
                (Pos(0, 1, 0), Wire),
                (Pos(0, -1, 0), Pad),
                (Pos(1, 0, 0), Comparator(West, Sub)),
                (Pos(2, 0, 0), Pad),
                (Pos(1, 0, -1), Wire),
                (Pos(1, 0, -2), Comparator(North, Compare)),
                (Pos(1, 0, -3), Source(B)),
            ]),
            targets: vec![vec![0; 256], table(u8::saturating_sub).to_vec()],
        },
        Probe {
            name: "side_turn",
            board: Layout(vec![
                (Pos(0, 1, -2), Source(A)),
                (Pos(0, 1, -1), Comparator(North, Compare)),
                (Pos(0, 1, 0), Wire),
                (Pos(0, 1, 1), Solid),
                (Pos(0, 1, 2), Comparator(North, Compare)),
                (Pos(0, 1, 3), Pad),
                (Pos(1, 1, -1), Source(B)),
                (Pos(1, 1, 0), Comparator(North, Sub)),
                (Pos(1, 1, 1), Solid),
                (Pos(1, 2, 1), Pad),
            ]),
            targets: vec![vec![0; 256], table(|a, b| b.saturating_sub(a)).to_vec()],
        },
        Probe {
            name: "read_through",
            board: Layout(vec![
                (Pos(-1, 0, 0), Source(A)),
                (Pos(0, 0, 0), Solid),
                (Pos(0, 1, -2), Source(B)),
                (Pos(0, 1, -1), Comparator(North, Compare)),
                (Pos(0, 1, 0), Wire),
                (Pos(1, 0, 0), Comparator(West, Compare)),
                (Pos(2, 0, 0), Pad),
            ]),
            targets: vec![table(|a, b| if b == 15 { 15 } else { a }).to_vec()],
        },
        // A routed half subtractor with an internal borrow pad. Both
        // inputs drive dust and weak stone before reaching a comparator.
        Probe {
            name: "wire_subtractor",
            board: Layout(vec![
                (Pos(0, 1, 3), InputWire(A)),
                (Pos(0, 2, 5), InputWire(B)),
                (Pos(1, 1, 3), Wire),
                (Pos(1, 1, 2), Solid),
                (Pos(1, 1, 1), Comparator(South, Sub)),
                (Pos(1, 1, 0), Solid),
                (Pos(0, 2, 4), Wire),
                (Pos(0, 2, 3), Solid),
                (Pos(0, 2, 2), Comparator(South, Compare)),
                (Pos(0, 2, 1), Solid),
                (Pos(0, 1, 1), Wire),
                (Pos(1, 1, 4), Comparator(West, Sub)),
                (Pos(2, 1, 4), Wire),
                (Pos(3, 1, 4), Wire),
                (Pos(3, 1, 3), Comparator(South, Compare)),
                (Pos(3, 1, 2), Solid),
                (Pos(3, 1, 1), Wire),
                (Pos(2, 1, 3), Repeater(South, 1)),
                (Pos(2, 1, 2), Pad),
                (Pos(2, 1, 1), Comparator(South, Sub)),
                (Pos(2, 1, 0), Pad),
            ]),
            targets: vec![
                table(|a, b| a.wrapping_sub(b) & 15).to_vec(),
                table(|a, b| if a < b { 15 } else { 0 }).to_vec(),
            ],
        },
        Probe {
            name: "crossover",
            board: Layout(vec![
                (Pos(-3, 0, 0), Source(A)),
                (Pos(-2, 0, 0), Comparator(West, Compare)),
                (Pos(-1, 0, 0), Wire),
                (Pos(0, 0, 0), Wire),
                (Pos(1, 0, 0), Pad),
                (Pos(-2, 2, -1), Source(C)),
                (Pos(-1, 2, -1), Comparator(West, Compare)),
                (Pos(0, 2, -2), Source(B)),
                (Pos(0, 2, -1), Comparator(North, Sub)),
                (Pos(0, 2, 0), Wire),
                (Pos(0, 2, 1), Pad),
            ]),
            targets: vec![
                table3(|a, _, _| a.saturating_sub(2)),
                table3(|_, b, c| b.saturating_sub(c).saturating_sub(1)),
            ],
        },
    ]
}

// Exercise the actual router as well as the hand-placed mechanics probes.
// Keep the expected functions independent of the exported example tables.
fn routed() -> Result<Vec<Probe>, String> {
    let mut probes = vec![];
    for (name, target, required, limits) in [
        (
            "torch_le",
            table(|a, b| 15 * u8::from(a <= b)),
            Torch,
            Constraints {
                budget: 2,
                inputs: InputMode::Wire,
                flow: true,
                torches: true,
                height: Some(4),
                ..Default::default()
            },
        ),
        (
            "slab_loss4",
            table(|a, _| a.saturating_sub(4)),
            TopSlab,
            Constraints {
                budget: 1,
                size: Some(Footprint(3, 1)),
                height: Some(6),
                ..Default::default()
            },
        ),
    ] {
        let targets = vec![target.to_vec()];
        let board = design::search(&targets, limits)?.layout;
        if !board.0.iter().any(|&(_, b)| b == required) {
            return Err(format!("{name} no longer exercises {required:?}"));
        }
        probes.push(Probe {
            name,
            board,
            targets,
        });
    }
    // Retain original world coordinates for the scheduler regressions.
    probes.push(Probe {
        name: "delay_turn",
        board: Layout(vec![
            (Pos(0, 0, 0), InputWire(A)),
            (Pos(1, 0, 0), Repeater(West, 4)),
            (Pos(2, 0, 0), Wire),
            (Pos(2, 0, 1), Target),
            (Pos(2, 0, 2), Comparator(North, Compare)),
            (Pos(2, 0, 3), Repeater(North, 3)),
            (Pos(2, 0, 4), Pad),
        ]),
        targets: vec![table(|a, _| 15 * u8::from(a > 0)).to_vec()],
    });
    use hexwire::profile::Profile;
    for (name, profile, required) in [
        ("survival_range", Profile::Survival, Cake(8)),
        ("creative_range", Profile::Creative, Lectern(8)),
    ] {
        let limits = Constraints {
            budget: 5,
            inputs: InputMode::Wire,
            torches: true,
            height: Some(4),
            profile,
            ..Default::default()
        };
        let targets = vec![table(|a, _| 15 * u8::from((3..=8).contains(&a))).to_vec()];
        let board = hexwire::synthesis::optimize::Options::default()
            .build(&targets, limits, limits)?
            .layout;
        if !board.0.iter().any(|&(_, b)| b == required)
            || !board.0.iter().any(|&(_, b)| matches!(b, WallTorch(_)))
        {
            return Err(format!("missing profile materials on {name}"));
        }
        probes.push(Probe {
            name,
            board,
            targets,
        });
    }
    Ok(probes)
}

impl Probe {
    fn validate(&self) -> Result<(), String> {
        check_and_time(&self.board, &self.targets).map_err(|e| format!("{}: {e}", self.name))?;
        Ok(())
    }

    fn compare<const W: usize>(&self, text: &str, trials: usize) -> Result<usize, String> {
        let compiled = Compiled::build(&self.board, self.targets.len())?;
        let grid = &compiled.grid;
        let mut probes: Vec<_> = grid
            .cells
            .iter()
            .enumerate()
            .filter_map(|(i, &(p, b))| {
                let kind = match b {
                    Pad => "p",
                    Wire => "w",
                    Comparator(..) => "c",
                    Repeater(..) => "r",
                    Torch | WallTorch(_) => "t",
                    TopSlab => "s",
                    _ => return None,
                };
                Some((p, i, kind))
            })
            .collect();
        probes.sort_by_key(|&(p, _, _)| p.scan_order());
        let header = probes
            .iter()
            .map(|&(p @ Pos(x, y, z), i, kind)| {
                let mut field = format!(
                    "{kind},{},{},{}",
                    x - grid.min.0,
                    y - grid.min.1,
                    z - grid.min.2
                );
                if grid.cells[i].1.dust() {
                    field.extend(grid.arms(p).map(|arm| match arm {
                        Arm::None => 'n',
                        Arm::Side => 's',
                        Arm::Up => 'u',
                    }));
                }
                field
            })
            .collect::<Vec<_>>()
            .join(" ");
        // Slabs are structural header entries, not sampled signals.
        probes.retain(|&(_, _, kind)| kind != "s");
        let mut lines = text.lines();
        let actual = lines.next().unwrap_or_default();
        if actual != header {
            return Err(format!(
                "{}: signal or dust shape mismatch, expected {header}, got {actual}",
                self.name
            ));
        }
        let mut rows = vec![];
        let mut observations = vec![];
        const WINDOW: usize = 36;
        for line in lines {
            let (row, samples) = line.split_once(' ').ok_or("missing samples")?;
            let row = row.parse::<usize>().map_err(|e| e.to_string())?;
            if row >= W * 64 || samples.len() != probes.len() * WINDOW || !samples.is_ascii() {
                return Err(format!("{}: invalid trace row {}", self.name, rows.len()));
            }
            rows.push(row);
            observations.push(samples.as_bytes());
        }
        if rows.len() != trials || rows.get(..512) != Some(&plans(W * 64)[0].curr[..]) {
            return Err(format!("{}: wrong trial count or shuffle", self.name));
        }

        let inputs = inputs_for::<W>();
        let settled = compiled.settled(&inputs);
        // For perimeter input stones, GameTest inserts an external
        // barrel reader. The first two game ticks still show the old row.
        let wire_driven = grid.cells.iter().any(|&(_, b)| matches!(b, InputWire(_)));
        let mut errors = 0;
        for (batch, chunk) in rows.chunks(512).enumerate() {
            let start = batch * 512;
            let mut curr = [0; 512];
            curr[..chunk.len()].copy_from_slice(chunk);
            let mut prev = [0; 512];
            if start > 0 {
                prev[0] = rows[start - 1];
            }
            prev[1..].copy_from_slice(&curr[..511]);
            let current = inputs.map(|v| v.permute(&curr));
            let mut frames: Vec<Vec<Signal<8>>> = vec![];
            compiled.simulate(&settled, &prev, &current, |values| {
                frames.push(probes.iter().map(|&(_, i, _)| values[i]).collect());
                true
            });
            for (lane, &row) in chunk.iter().enumerate() {
                let trial = start + lane;
                for (j, &(p, i, _)) in probes.iter().enumerate() {
                    if frames.last().unwrap()[j].at(lane) != settled[i].at(row) {
                        return Err(format!("{}: simulator did not settle at {p:?}", self.name));
                    }
                    for tick in 0..WINDOW {
                        let expected = if wire_driven && tick < 2 {
                            settled[i].at(prev[lane])
                        } else {
                            let frame = tick / 2 - usize::from(wire_driven);
                            frames[frame.min(frames.len() - 1)][j].at(lane)
                        };
                        let actual = observations[trial][tick * probes.len() + j] as char;
                        if actual.to_digit(16) != Some(u32::from(expected)) {
                            if errors < 4 {
                                eprintln!(
                                    "{} trial {trial}, row {} -> {row}, tick {tick}, {p:?}: sim {expected:x}, game {actual}",
                                    self.name, prev[lane]
                                );
                            }
                            errors += 1;
                        }
                    }
                }
            }
        }
        let checks = trials * WINDOW * probes.len();
        println!(
            "{}: {errors} discrepancies in {checks} signal samples",
            self.name
        );
        if errors != 0 {
            return Err(format!("{}: trace mismatch", self.name));
        }
        Ok(checks)
    }
}

pub fn run(dir: &Path, check: Option<&str>) -> Result<(), String> {
    let trials = match check {
        None => None,
        Some("--check") => Some(512),
        Some("--stress") => Some(2016),
        _ => return Err("expected probes DIR [--check|--stress]".into()),
    };
    let mut total = 0;
    let mut manifest = String::new();
    if trials.is_none() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    for probe in fixtures().into_iter().chain(routed()?) {
        probe.validate()?;
        let name = probe.name;
        if let Some(count) = trials {
            let text = fs::read_to_string(dir.join(format!("{name}.trace")))
                .map_err(|e| format!("{name}: {e}"))?;
            total += if probe.targets[0].len() == 512 {
                probe.compare::<8>(&text, count)?
            } else {
                probe.compare::<4>(&text, count)?
            };
        } else {
            let structure = nbt::structure(&probe.board)?;
            fs::write(dir.join(format!("{name}.nbt")), structure.data)
                .map_err(|e| e.to_string())?;
            manifest.push_str(&format!("{name} {}\n", probe.targets.len()));
            println!("Saved {name}.nbt {:?}", structure.size);
        }
    }
    if trials.is_some() {
        println!("Verified {total} 3D signal samples with 0 discrepancies.");
    } else {
        fs::write(dir.join("probes.txt"), manifest).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(dir) = args.next() else {
        eprintln!("probes DIR [--check|--stress]");
        return std::process::ExitCode::FAILURE;
    };
    let mode = args.next();
    if args.next().is_some() {
        eprintln!("probes DIR [--check|--stress]");
        return std::process::ExitCode::FAILURE;
    }
    match run(Path::new(&dir), mode.as_deref()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("{msg}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_stacks_in_all_horizontal_orientations() {
        for mut probe in fixtures().into_iter().chain(routed().unwrap()) {
            let original = probe.board.0.clone();
            let [w, h, l] = nbt::structure(&probe.board).unwrap().size;
            if matches!(
                probe.name,
                "delay_turn" | "survival_range" | "creative_range"
            ) {
                assert_eq!(h, 2);
            } else {
                assert!(h >= 3);
            }
            // The wire subtractor has two pads on the same layer. Track
            // their identities when a transform reverses row-major order.
            let mut first = probe.board.pads()[0];
            for _ in 0..2 {
                for turn in 0..4 {
                    let swapped = probe.board.pads()[0] != first;
                    if swapped {
                        probe.targets.swap(0, 1);
                    }
                    probe.validate().unwrap();
                    if swapped {
                        probe.targets.swap(0, 1);
                    }
                    let nbt = nbt::structure(&probe.board).unwrap();
                    assert_eq!(nbt.size, if turn % 2 == 0 { [w, h, l] } else { [l, h, w] });
                    probe.board.rotate();
                    first = first.rotate();
                }
                probe.board.flip_z();
                first = first.flip_z();
            }
            assert_eq!(probe.board.0, original);
        }
    }

    #[test]
    fn wire_priority_through_weak_power_matches_vanilla() {
        let p = fixtures()
            .into_iter()
            .find(|f| f.name == "wire_subtractor")
            .unwrap();
        let (_, t) = check_and_time(&p.board, &p.targets).unwrap();
        assert_eq!((t.trials, t.total, t.worst), (512, 2710, 6));
    }

    #[test]
    fn vanilla_tick_four_depends_on_who_scheduled_the_comparator() {
        fn check<const W: usize>(name: &str, pos: Pos, from: usize, to: usize, expected: u8) {
            let probe = fixtures().into_iter().find(|f| f.name == name).unwrap();
            let c = Compiled::build(&probe.board, 1).unwrap();
            let id = c.grid.id(pos).unwrap();
            let inputs = inputs_for::<W>();
            let settled = c.settled(&inputs);
            // Mix the transition with unchanged lanes in every bit plane.
            let rows: [usize; 512] = std::array::from_fn(|i| if i % 2 == 0 { to } else { from });
            let current = inputs.map(|v| v.permute(&rows));
            let mut frames = vec![];
            c.simulate(&settled, &[from; 512], &current, |vals| {
                frames.push(vals[id]);
                true
            });
            for (lane, row) in rows.into_iter().enumerate() {
                let tick4 = if row == to {
                    expected
                } else {
                    settled[id].at(from)
                };
                assert_eq!(frames[2].at(lane), tick4, "{name} lane {lane}");
                assert_eq!(frames.last().unwrap().at(lane), settled[id].at(row));
            }
        }
        // Standard trials 2 and 286. The first subtractor still sees
        // the old side. The second sees C even though A-B stayed at 3.
        check::<4>("queue_order", Pos(0, 0, 0), 88, 196, 4);
        check::<8>("pending_compare", Pos(0, 0, 0), 65, 338, 0);
        check::<4>("dust_fork", Pos(-1, 0, -1), 0, 0x27, 5);
    }

    #[test]
    fn equal_priority_barrel_read_precedes_the_change_above_the_stone() {
        let probe = fixtures()
            .into_iter()
            .find(|f| f.name == "read_through")
            .unwrap();
        let c = Compiled::build(&probe.board, 1).unwrap();
        let inputs = inputs_for::<4>();
        let settled = c.settled(&inputs);
        // Vanilla trial 5. A=1,B=10 -> A=3,B=15. The strong override
        // reaches the output at game tick 4, with strength 3 at ticks 2 and 3.
        let current = inputs.map(|v| v.permute(&[63; 512]));
        let mut frames = vec![];
        c.simulate(&settled, &[26; 512], &current, |vals| {
            frames.push(vals[c.pads[0]].at(0));
            true
        });
        assert_eq!(frames, [1, 3, 15]);
    }

    #[test]
    fn a_single_wrong_odd_tick_fails_even_if_every_trial_settles() {
        let probe = Probe {
            name: "zero",
            board: Layout(vec![(Pos(0, 0, 0), Pad)]),
            targets: vec![vec![0; 256]],
        };
        let mut trace = String::from("p,0,1,0ssss\n");
        for row in plans(256)[0].curr {
            trace.push_str(&format!("{row} {}\n", "0".repeat(36)));
        }
        assert_eq!(probe.compare::<4>(&trace, 512).unwrap(), 512 * 36);
        let i = trace.find(' ').unwrap() + 2;
        trace.replace_range(i..=i, "f");
        assert!(
            probe
                .compare::<4>(&trace, 512)
                .unwrap_err()
                .contains("trace mismatch")
        );
        assert!(probe.compare::<4>(&trace, 2016).is_err());
    }
}
