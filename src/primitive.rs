//! Small exportable circuits. Feedback and state changes are verified by
//! sequence in PrimitiveProbe, never passed off as truth-table functions.
use crate::{
    Exports, InputMode,
    circuit::{A, B, FULL, Mode::Compare},
    grid::Grid,
    layout::{
        Block::{self, *},
        Dir::*,
        Layout, Pos,
    },
    profile::Profile,
    settled::check_and_time,
};

pub const HELP: &str =
    "hexwire primitive NAME [--profile NAME] [--nbt FILE] [--litematic FILE] [--svg FILE]
  repeater --delay 1..4     Redstone ticks (two game ticks each)
  furnace --level 0..15     Fixed inventory
  lectern --level 1..15     Page in a 15-page book
  cake --level 2..14        Even strengths only
  wall-torch, target        Inversion and dust redirection
  locked, feedback          Binary register and analog peak memory
  observer, bulb            Edge pulse and toggle
  piston, rail              Mechanical switch and nine-rail edge line
See docs/primitives.md for controls and test sequences.";

pub(crate) fn row(blocks: impl IntoIterator<Item = Block>) -> Layout {
    Layout(
        blocks
            .into_iter()
            .enumerate()
            .map(|(i, b)| (Pos(i as i32, 0, 0), b))
            .collect(),
    )
}

pub(crate) fn edge(rails: usize) -> Layout {
    let line = if rails == 0 {
        vec![Wire]
    } else {
        vec![PoweredRail(West); rails]
    };
    row([InputWire(A)]
        .into_iter()
        .chain(line)
        .chain([Observer(West), Pad]))
}

pub(crate) fn pistons(stages: i32) -> Layout {
    let mut board = Layout(vec![(Pos(0, 0, 0), InputWire(A))]);
    for i in 0..stages {
        board.0.extend([
            (Pos(3 * i + 1, 0, 0), StickyPiston(West)),
            (Pos(3 * i + 2, 0, 0), Source(FULL)),
        ]);
    }
    board.0.push((Pos(3 * stages + 1, 0, 0), Pad));
    board
}

struct Part {
    layout: Layout,
    truth: Option<Vec<u8>>,
    usage: &'static str,
}

fn part(name: &str, delay: Option<u8>, level: Option<u8>) -> Result<Part, String> {
    if delay.is_some() && name != "repeater"
        || level.is_some() && !matches!(name, "furnace" | "lectern" | "cake")
    {
        return Err(format!("unexpected setting for {name}"));
    }
    let input = InputWire(A);
    let read = Comparator(West, Compare);
    let boost = |a| if a == 0 { 0 } else { 15 };
    let mut truth = None;
    let (layout, usage) = match name {
        "repeater" => {
            truth = Some(crate::search::table(|a, _| boost(a)).to_vec());
            (
                row([
                    input,
                    Repeater(West, delay.ok_or("expected --delay 1..4")?),
                    Pad,
                ]),
                "A drives the delayed binary output.",
            )
        }
        "wall-torch" => {
            truth = Some(crate::search::table(|a, _| 15 - boost(a)).to_vec());
            (
                row([input, WallTorch(West), Pad]),
                "Output is 15 when A is off. Avoid rapid switching.",
            )
        }
        "target" => {
            truth = Some(crate::search::table(|a, _| boost(a)).to_vec());
            (
                Layout(vec![
                    (Pos(0, 0, 0), input),
                    (Pos(0, 0, 1), Repeater(North, 1)),
                    (Pos(0, 0, 2), Wire),
                    (Pos(1, 0, 2), Target),
                    (Pos(2, 0, 2), read),
                    (Pos(3, 0, 2), Pad),
                ]),
                "A drives a corner through a target. Keep projectiles away.",
            )
        }
        "furnace" | "lectern" | "cake" => {
            let n = level.ok_or("expected --level, see primitive --help")?;
            let src = match name {
                "furnace" => Furnace(n),
                "lectern" => Lectern(n),
                _ => Cake(n),
            };
            truth = Some(vec![n; 256]);
            (row([src, read, Pad]), "Read the set strength on gold.")
        }
        "locked" => {
            let mut board = row([input, Repeater(West, 1), Pad]);
            board.0.extend([
                (Pos(1, 0, 1), Repeater(South, 1)),
                (Pos(1, 0, 2), InputWire(B)),
            ]);
            (
                board,
                "A is data. Raise B to hold the current bit. Let the lock settle before changing A.",
            )
        }
        "feedback" => (
            Layout(vec![
                (Pos(0, 0, 0), input),
                (Pos(1, 0, 0), Wire),
                (Pos(2, 0, 0), read),
                (Pos(3, 0, 0), Solid),
                (Pos(1, 0, 1), Solid),
                (Pos(2, 0, 1), Comparator(East, crate::circuit::Mode::Sub)),
                (Pos(3, 0, 1), Pad),
                (Pos(2, 0, 2), Repeater(South, 1)),
                (Pos(2, 0, 3), InputWire(B)),
            ]),
            "Holds the highest A. Clear with A off and B on, then release B before writing.",
        ),
        "observer" => (edge(0), "Pulses on changes in A's dust strength."),
        "bulb" => (
            row([input, Bulb, read, Pad]),
            "Each rising edge of A toggles the stored bit.",
        ),
        "piston" => (
            pistons(1),
            "A moves the redstone block. Leave the gap before the output empty.",
        ),
        "rail" => (edge(9), "Pulses at the far end on both edges of A."),
        _ => return Err(format!("unknown primitive '{name}', see primitive --help")),
    };
    Ok(Part {
        layout,
        truth,
        usage,
    })
}

pub fn run(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let name = args.next().ok_or(HELP)?;
    let mut export = Exports::default();
    let mut profile = Profile::default();
    let mut delay = None;
    let mut level = None;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--profile" => profile.parse(&mut args)?,
            "--delay" | "--level" => {
                let slot = if flag == "--delay" {
                    &mut delay
                } else {
                    &mut level
                };
                let n = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| format!("expected number for {flag}"))?;
                if slot.replace(n).is_some() {
                    return Err(format!("repeated {flag}"));
                }
            }
            "--nbt" | "--litematic" | "--svg" => export.parse(&flag, &mut args)?,
            _ => return Err(format!("unknown primitive option '{flag}'")),
        }
    }
    let Part {
        layout,
        truth,
        usage,
    } = part(&name, delay, level)?;
    profile.check(&layout)?;
    let grid = Grid::new(&layout)?;
    let Pos(w, h, l) = grid.size;
    println!("{name}, {w} x {h} x {l} including supports. {usage}");
    let depth = if let Some(table) = truth {
        let (depth, t) = check_and_time(&layout, &[table])?;
        println!(
            "Verified all 256 states. Estimated peak {} game ticks.",
            t.worst
        );
        depth
    } else {
        println!("Sequence circuit. Use verification/run.py --primitives for in-game testing.");
        0
    };
    export.save_plan(&layout, depth, &[name])?;
    export.save_litematic(&grid)?;
    if let Some(path) = export.nbt {
        crate::save(path, &layout, InputMode::Wire)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{nbt, physical::Compiled};

    #[test]
    fn memory_and_edges_cannot_enter_settled_search() {
        for name in ["locked", "feedback", "observer", "bulb", "piston", "rail"] {
            let Part {
                mut layout, truth, ..
            } = part(name, None, None).unwrap();
            assert!(truth.is_none());
            let original = layout.0.clone();
            for _ in 0..4 {
                layout.rotate();
                assert!(Compiled::build(&layout, 1).is_err(), "{name}");
                nbt::structure(&layout).unwrap();
                nbt::litematic(&Grid::new(&layout).unwrap()).unwrap();
            }
            assert_eq!(layout.0, original);
        }
    }

    #[test]
    fn wall_torch_requires_its_side_support() {
        let mut board = part("wall-torch", None, None).unwrap().layout;
        for _ in 0..4 {
            board.rotate();
            board.flip_z();
            assert_eq!(
                check_and_time(
                    &board,
                    &[crate::search::table(|a, _| 15 * u8::from(a == 0)).to_vec()]
                )
                .unwrap()
                .1
                .worst,
                2
            );
            board.flip_z();
        }
        board.0.remove(0);
        assert!(Grid::new(&board).is_err());
    }

    #[test]
    fn both_edges_respect_each_delay_setting() {
        use crate::settled::inputs_for;
        for n in 1..=4 {
            let board = part("repeater", Some(n), None).unwrap().layout;
            let c = Compiled::build(&board, 1).unwrap();
            let inputs = inputs_for::<4>();
            let stable = c.settled(&inputs);
            let mut frames = vec![];
            let rows: [usize; 512] = std::array::from_fn(|i| if i % 2 == 0 { 16 } else { 0 });
            let next = inputs.map(|v| v.permute(&rows));
            c.simulate(
                &stable,
                &std::array::from_fn(|i| if i % 2 == 0 { 0 } else { 16 }),
                &next,
                |values| {
                    frames.push([values[c.pads[0]].at(0), values[c.pads[0]].at(1)]);
                    true
                },
            );
            assert_eq!(frames.pop(), Some([15, 0]));
            assert_eq!(frames, vec![[0, 15]; n as usize]);
        }
    }
}
