mod circuit;
mod joint;
mod layout;
mod nbt;
mod search;
mod specs;

use search::{LIMIT, synthesize};
use std::{env, fs, process::ExitCode};

const HELP: &str = "Hexwire | Java Edition 1.21.1 analog logic

  hexwire solve <target> [--max N] [--nbt PATH]
  hexwire solve --table <file> [--max N] [--nbt PATH]
  hexwire adder [--nbt PATH]
  hexwire split-add [--nbt PATH]

adder returns the low hex digit and a carry of 0 or 15.
split-add returns the sum capped at 15 and the remaining amount.

Targets: sub, cmp, min, max, abs, sat-add, excess, carry, wrap, complement
Tables contain 256 hex digits, row A, column B. Whitespace is ignored.
The comparator budget defaults to 4, range 0..6. Try small budgets first.";

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    let path = if args.len() >= 2 && args[args.len() - 2] == "--nbt" {
        let file = args.pop().unwrap();
        args.pop();
        Some(file)
    } else {
        None
    };
    let mut args = args.into_iter();
    let command = args.next();
    let (circuit, targets) = match command.as_deref() {
        None | Some("-h" | "--help" | "help") => {
            println!("{HELP}");
            return Ok(());
        }
        Some("split-add") => {
            if args.next().is_some() {
                return Err(HELP.into());
            }
            println!("Comparator-only split sum (capped sum, excess over 15)");
            (
                specs::split_add(),
                vec![specs::builtin("sat-add")?, specs::builtin("excess")?],
            )
        }
        Some("adder") => {
            if args.next().is_some() {
                return Err(HELP.into());
            }
            println!("Comparator-only adder model (sum, carry at strength 15)");
            (
                specs::adder(),
                vec![specs::builtin("wrap")?, specs::builtin("carry")?],
            )
        }
        Some("solve") => {
            let target = match args.next().as_deref() {
                Some("--table") => {
                    let path = args.next().ok_or("missing table path")?;
                    let text = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
                    specs::parse_table(&text)?
                }
                Some(name) => specs::builtin(name)?,
                None => return Err(HELP.into()),
            };
            let mut max = 4;
            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "--max" => {
                        max = args
                            .next()
                            .and_then(|s| s.parse::<usize>().ok())
                            .filter(|&n| n <= LIMIT)
                            .ok_or("expected --max 0..6")?
                    }
                    _ => return Err(format!("unknown option {flag}")),
                }
            }
            let (solution, stats) = synthesize(&target, max);
            println!(
                "{} gate trials, {} duplicate signals pruned",
                stats.candidates, stats.duplicates
            );
            (
                solution.ok_or_else(|| format!("no solution with at most {max} comparators"))?,
                vec![target],
            )
        }
        _ => return Err(HELP.into()),
    };
    specs::verify(&circuit, &targets)?;
    println!("{circuit}\nVerified all 256 input pairs.");
    if let Some(path) = path {
        let mut layouts = Vec::new();
        if circuit.outputs.len() == 2 {
            let layout = if command.as_deref() == Some("split-add") {
                joint::split(&targets)?
            } else {
                joint::place(&targets)?
            };
            layouts.push(layout);
            println!("Verified a separate dust-based layout with one barrel per input.");
        } else {
            for (&output, target) in circuit.outputs.iter().zip(&targets) {
                let layout = layout::Layout::place(&circuit, output)?;
                layout.check(target)?;
                layouts.push(layout);
            }
        }
        let structure = nbt::structure(&layouts)?;
        let [w, h, l] = structure.size;
        fs::write(&path, structure.data).map_err(|e| format!("{path}: {e}"))?;
        println!(
            "Saved {path} ({w} x {h} x {l}, {} comparators, {} repeaters).",
            structure.comparators, structure.repeaters
        );
        println!("Set all A barrels (blue) alike and all B barrels (orange) alike.");
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("{msg}");
            ExitCode::FAILURE
        }
    }
}
