//! Experimental links. Static checks do not certify pulse timing or recovery.
use crate::{
    Exports, InputMode, cca,
    circuit::{A, B, C, Mode::*},
    grid::Grid,
    layout::{Block::*, Dir::*, Layout, Pos},
    physical::Compiled,
    primitive::{edge, pistons, row},
    settled::{check_and_time, inputs_for},
};

pub const HELP: &str = "hexwire instant NAME [options] [--nbt FILE] [--litematic FILE] [--svg FILE]
  bus        Three binary taps, --span 3..47 (12), --min 1..14 (1)
  carry      Carry-out only, --slices 1..4 (4)
  borrow     Borrow-out only, --slices 1..4 (4)
  prime      Comparator for a one-game-tick advance pulse on A
  observer   Dust edge to pulse
  rail       Powered rail edge to pulse, --span 1..9 (9)
  piston     Sticky piston relay, --stages 1..12 (3)
  hybrid     Clamped A-B, cleared by binary C
  --raw      Skip the final flag repeater, any nonzero strength means true
  --buffered Add an input repeater on bus or control repeater on hybrid
Experimental. See docs/instant.md for timing, pulse limits and the vanilla tests.";

// One dust step after a source still reads 15. Each following hop costs one.
// Place each necessary repeater as late as possible, keeping the fork passive.
// Moving one earlier cannot improve either reach or final strength.
fn bus(span: i32, min: i32, buffered: bool) -> (Layout, u8) {
    let mut board = Layout(vec![(Pos(0, 0, 0), InputWire(A))]);
    let mut last = i32::from(buffered);
    let mut relays = Vec::new();
    if buffered {
        relays.push(1);
    }
    while 16 + last - span < min {
        last = (last + 16).min(span - 2);
        relays.push(last);
    }
    for x in 1..span {
        board.0.push((
            Pos(x, 0, 0),
            if relays.contains(&x) {
                Repeater(West, 1)
            } else {
                Wire
            },
        ));
    }
    for p in [Pos(span - 1, 0, -1), Pos(span, 0, 0), Pos(span - 1, 0, 1)] {
        board.0.push((p, Pad));
    }
    (board, (16 + last - span) as u8)
}

// Ordinary search rejects branching dust directly against an input port.
// Include its external comparator here, driving the same stone as in game.
fn driven_bus(board: &Layout) -> Result<Compiled, String> {
    let mut driven = board.clone();
    let input = driven
        .0
        .iter_mut()
        .find(|(_, b)| *b == InputWire(A))
        .ok_or("bus has no input")?;
    input.1 = Solid;
    driven.0.extend([
        (Pos(-1, 0, 0), Comparator(West, Compare)),
        (Pos(-2, 0, 0), InputWire(A)),
    ]);
    Compiled::from_grid(Grid::schematic(&driven)?, 3)
}

fn hybrid(buffered: bool) -> Layout {
    Layout(vec![
        (Pos(0, 0, 0), InputWire(A)),
        (Pos(1, 0, 0), Comparator(West, Sub)),
        (Pos(1, 0, 1), Wire),
        (Pos(1, 0, 2), InputWire(B)),
        (Pos(2, 0, 0), Comparator(West, Sub)),
        (
            Pos(2, 0, -1),
            if buffered { Repeater(North, 1) } else { Wire },
        ),
        (Pos(2, 0, -2), InputWire(C)),
        (Pos(3, 0, 0), Pad),
    ])
}

fn checked_hybrid(buffered: bool) -> Result<(Layout, usize), String> {
    let board = hybrid(buffered);
    let mut target = crate::search::table(|a, b| a.saturating_sub(b)).to_vec();
    target.resize(512, 0);
    let (depth, _) = check_and_time(&board, &[target])?;
    Ok((board, depth))
}

pub fn run(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let name = args.next().ok_or(HELP)?;
    let mut export = Exports::default();
    let mut buffered = false;
    let mut raw = false;
    let mut length = None;
    let mut minimum = None;
    while let Some(flag) = args.next() {
        let (slot, max, low) = match (name.as_str(), flag.as_str()) {
            (_, "--svg" | "--nbt" | "--litematic") => {
                export.parse(&flag, &mut args)?;
                continue;
            }
            ("bus" | "hybrid", "--buffered") if !buffered => {
                buffered = true;
                continue;
            }
            ("carry" | "borrow", "--raw") if !raw => {
                raw = true;
                continue;
            }
            ("bus", "--span") => (&mut length, 47, 3),
            ("bus", "--min") => (&mut minimum, 14, 1),
            ("rail", "--span") => (&mut length, 9, 1),
            ("piston", "--stages") => (&mut length, 12, 1),
            ("carry" | "borrow", "--slices") => (&mut length, cca::MAX_DIGITS as i32, 1),
            _ => return Err(format!("unexpected {flag} for instant {name}")),
        };
        let n = args
            .next()
            .and_then(|v| v.parse::<i32>().ok())
            .filter(|v| (low..=max).contains(v))
            .ok_or_else(|| format!("expected {flag} {low}..{max}"))?;
        if slot.replace(n).is_some() {
            return Err(format!("repeated {flag}"));
        }
    }
    let (board, depth) = match name.as_str() {
        "bus" => {
            let (board, high) = bus(length.unwrap_or(12), minimum.unwrap_or(1), buffered);
            let c = driven_bus(&board)?;
            let vals = c.settled(&inputs_for::<4>());
            if c.pads
                .iter()
                .any(|&p| (vals[p].at(0), vals[p].at(255)) != (0, high))
            {
                return Err("bus misses a binary endpoint".into());
            }
            let depth = board.devices();
            println!(
                "A = 0/15 fans out to three pads at 0/{high}. {} game ticks of repeater delay.",
                depth * 2
            );
            (board, depth)
        }
        "carry" | "borrow" => {
            let n = length.unwrap_or(cca::MAX_DIGITS as i32) as usize;
            let (board, depth, rows) = cca::flag(n, name == "borrow", raw)?;
            let strength = if raw {
                "0 or any positive strength"
            } else {
                "0/15"
            };
            println!(
                "Verified {rows} digit cases. A and B run low to high from the bottom. C is {name}-in. Gold reads {name}-out at {strength}."
            );
            (board, depth)
        }
        "hybrid" => {
            let (board, depth) = checked_hybrid(buffered)?;
            println!("Verified 512 rows. C = 0 passes clamped A-B, C = 15 clears it.");
            (board, depth)
        }
        "prime" => {
            let board = row([InputWire(A), Comparator(West, Compare), Pad]);
            let (depth, _) = check_and_time(&board, &[crate::search::table(|a, _| a).to_vec()])?;
            println!(
                "Pulse A to the opposite level and back within one game tick, one tick before the real edge. Requires external timing."
            );
            (board, depth)
        }
        "rail" | "observer" => {
            println!("A = 0/15. The observer pulses on both edges. Read the pulse on gold.");
            (
                edge(if name == "rail" {
                    length.unwrap_or(9) as usize
                } else {
                    0
                }),
                0,
            )
        }
        "piston" => {
            println!(
                "A = 0/15. Leave the extension gaps empty. Short pulses can strand redstone blocks."
            );
            (pistons(length.unwrap_or(3)), 0)
        }
        _ => {
            return Err(format!(
                "unknown instant experiment '{name}', see instant --help"
            ));
        }
    };
    let grid = Grid::new(&board)?;
    let Pos(w, h, l) = grid.size;
    println!(
        "Experimental {name}, {w} x {h} x {l} including supports, {}. See verification/run.py --instant for timing tests.",
        crate::plan::device_count(board.devices())
    );
    let names = vec![name; board.pads().len()];
    export.save_plan(&board, depth, &names)?;
    export.save_litematic(&grid)?;
    if let Some(path) = export.nbt {
        crate::save(path, &board, InputMode::Wire)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_and_control() {
        for n in 1..=cca::MAX_DIGITS {
            for (borrow, raw) in [(true, true), (false, true), (true, false), (false, false)] {
                let (_, _, rows) = cca::flag(n, borrow, raw).unwrap();
                assert_eq!(rows, n * 512 * 3usize.pow(n as u32 - 1));
            }
        }
        for buffered in [false, true] {
            checked_hybrid(buffered).unwrap();
        }
    }

    #[test]
    fn minimum_relays_at_all_spans() {
        for span in 3..=47 {
            for min in 1..=14 {
                let (board, high) = bus(span, min, false);
                assert!(i32::from(high) >= min);
                let relays = (span + min - 1) / 16;
                assert_eq!(board.devices(), relays as usize);
                let c = driven_bus(&board).unwrap();
                let vals = c.settled(&inputs_for::<4>());
                for p in c.pads {
                    assert_eq!((vals[p].at(0), vals[p].at(255)), (0, high));
                }
            }
        }
    }

    #[test]
    fn invalid_options_fail_closed() {
        for cmd in [
            "bus --min 15",
            "bus --span 48",
            "rail --span 10",
            "prime --buffered",
            "piston --stages 0",
            "borrow --slices 5",
            "hybrid --buffered --buffered",
            "bus --span 4 --span 5",
        ] {
            assert!(run(cmd.split_whitespace().map(str::to_owned)).is_err());
        }
    }
}
