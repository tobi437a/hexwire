mod cca;
mod circuit;
mod compose;
mod design;
mod fabric;
mod grid;
mod layout;
mod nbt;
mod physical;
mod plan;
mod probes;
mod search;
mod settled;
mod specs;
mod stages;
mod tile;

use design::{Constraints, InputMode, RankMode};
use search::{LIMIT, synthesize};
use std::{env, fs, process::ExitCode};
use tile::{TileAxis, TileSpec};

const HELP: &str = "Hexwire | Java Edition 1.21.1 analog logic

  hexwire solve <target> [--max N] [--nbt PATH]
  hexwire solve --table <file> [--max N] [--nbt PATH]
  hexwire design <target> [<target>] [--max N] [--depth N] [--size WxL]
                 [--inputs barrel|wire] [--flow] [--tile z:P|y:P] [--slices N]
                 [--fast|--compact|--glitch-free] [--internal-flag]
                 [--2d | --3d | --height H] [--torches] [--svg PATH] [--nbt PATH]
  hexwire cca [--slices 1..4] [--svg PATH] [--nbt PATH]
  hexwire adder [--nbt PATH]
  hexwire split-add [--nbt PATH]
  hexwire probes-3d DIR [--check|--stress]

Targets (2-input A, B): sub, cmp, min, max, abs, sat-add, excess, carry, wrap,
                        complement, wrap-sub, borrow, generate, propagate, cancel
Targets (3-input A, B, binary C): full-sum, full-carry, full-diff, full-borrow
Tables contain 256 (A, B) or 512 (C=0 then C=15) hex digits. Whitespace is ignored.
design compares planar and spatial searches by default (up to 4 blocks including supports).
--2d runs only the planar search. --3d runs only the spatial search, which can return flat layouts.
--height H runs the spatial search with a height limit of 2..48 including supports.
--torches allows standing redstone torches in spatial search. Burnout is not simulated.
Vertical tiling uses spatial search with the pitch as its default height limit.
--inputs wire uses perimeter input stones instead of input barrels.
--flow puts all inputs on the west edge and all outputs on the east edge.
--tile z:P|y:P enforces tileable/stackable pitch P along Z (wide) or Y (tall)
               with aligned West->East bus ports and zero cross-slice coupling
               (plus Cout -> next Cin chaining on 3-input carry/borrow circuits).
cca synthesizes a carry-cancel wire adder (default 4 digits, vertical pitch 4).
For design, --slices N exports N tiled copies (1..16) into the --nbt structure (with --tile).
--fast optimizes simulated game ticks across device counts up to --max.
--glitch-free minimizes simulated glitch trials, then extra pad changes, devices and ticks.
              Best effort over 512 transitions. Check the reported residual glitches.
--compact prioritizes floor area ahead of simulated ticks at minimum devices.
--max limits devices (design: 1..24, default 24; solve: 0..6, default 4). --depth limits device chain (1..24).
--internal-flag allows an interior flag pad in staged designs.";

fn read_table2(args: &mut impl Iterator<Item = String>) -> Result<search::Spec, String> {
    let path = args.next().ok_or("missing table path")?;
    let text = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    specs::parse_table(&text)
}

fn read_design_table(args: &mut impl Iterator<Item = String>) -> Result<Vec<u8>, String> {
    let path = args.next().ok_or("missing table path")?;
    let text = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    specs::parse_design_table(&text)
}

fn parse_size(s: &str) -> Option<layout::Footprint> {
    let (w, l) = s.split_once('x')?;
    let dim = |n: &str| n.parse().ok().filter(|v| (1..=48).contains(v));
    Some(layout::Footprint(dim(w)?, dim(l)?))
}

fn run_design(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut path = None;
    let mut targets = Vec::new();
    let mut names = Vec::new();
    let mut svg = None;
    let mut slices = 1usize;
    let mut explicit_height = None;
    let mut planar_only = false;
    let mut limits = Constraints::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--max" | "--depth" => {
                let n = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| (1..=stages::MAX_DEVICES).contains(n))
                    .ok_or_else(|| format!("expected {arg} 1..{}", stages::MAX_DEVICES))?;
                if arg == "--max" {
                    limits.budget = n;
                } else {
                    limits.depth = n;
                }
            }
            "--torches" => limits.torches = true,
            "--2d" => planar_only = true,
            "--3d" => {
                limits.height.get_or_insert(design::DEFAULT_HEIGHT);
            }
            "--height" => {
                let h = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| (2..=48).contains(n))
                    .ok_or("expected --height 2..48 including supports")?;
                explicit_height = Some(h);
                limits.height = Some(h);
            }
            "--tile" => {
                let spec = args
                    .next()
                    .as_deref()
                    .and_then(TileSpec::parse)
                    .ok_or("expected --tile z:P (1..24) or y:P (2..24)")?;
                limits.tile = Some(spec);
                limits.flow = true;
            }
            "--slices" => {
                slices = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| (1..=16).contains(n))
                    .ok_or("expected --slices 1..16")?;
            }
            "--internal-flag" => limits.internal_flag = true,
            "--flow" => limits.flow = true,
            "--fast" | "--compact" | "--glitch-free" => {
                let rank = match arg.as_str() {
                    "--fast" => RankMode::Fast,
                    "--compact" => RankMode::Compact,
                    _ => RankMode::GlitchFree,
                };
                if limits.rank != RankMode::Latency && limits.rank != rank {
                    return Err("choose only one of --fast, --compact or --glitch-free".into());
                }
                limits.rank = rank;
            }
            "--inputs" => {
                limits.inputs = match args.next().as_deref() {
                    Some("barrel") => InputMode::Barrel,
                    Some("wire") => InputMode::Wire,
                    _ => return Err("expected --inputs barrel|wire".into()),
                }
            }
            "--size" => {
                limits.size = Some(
                    args.next()
                        .as_deref()
                        .and_then(parse_size)
                        .ok_or("expected --size WxL with each side in 1..48")?,
                )
            }
            "--svg" if svg.is_none() => svg = Some(args.next().ok_or("missing SVG path")?),
            "--nbt" if path.is_none() => path = Some(args.next().ok_or("missing NBT path")?),
            "--table" => {
                targets.push(read_design_table(&mut args)?);
                names.push("table".to_owned());
            }
            name => {
                targets.push(specs::design_builtin(name)?);
                names.push(arg);
            }
        }
    }
    if !(1..=2).contains(&targets.len()) {
        return Err("design expects one or two targets".into());
    }
    if path.is_some() && path == svg {
        return Err("use different files for SVG and NBT".into());
    }
    if slices > 1 && limits.tile.is_none() {
        return Err("--slices requires --tile".into());
    }
    if let Some(spec) = limits.tile
        && spec.axis == TileAxis::Y
    {
        if let Some(h) = explicit_height
            && h > spec.pitch
        {
            return Err(format!("--height ({h}) cannot exceed --tile {spec}"));
        }
        limits.height = Some(limits.height.map_or(spec.pitch, |h| h.min(spec.pitch)));
    }
    if planar_only && limits.height.is_some() {
        return Err("cannot combine --2d with --3d, --height or --tile y:P".into());
    }
    if planar_only && limits.torches {
        return Err("--torches requires spatial search, remove --2d".into());
    }
    specs::align_tables(&mut targets);
    let carry_flag = (targets.len() == 2 && targets[0].len() == 512)
        .then(|| {
            targets
                .iter()
                .position(|t| t.iter().all(|v| matches!(v, 0 | 15)))
        })
        .flatten();
    if limits.tile.is_some() && carry_flag.is_some() && limits.inputs != InputMode::Wire {
        return Err(
            "carry-chained --tile requires --inputs wire so Cout can drive the next slice's Cin"
                .into(),
        );
    }
    if limits.internal_flag
        && (targets.len() != 2
            || !targets
                .iter()
                .any(|t| t.iter().all(|v| matches!(v, 0 | 15))))
    {
        return Err("--internal-flag needs two targets including a binary output (0 or 15)".into());
    }
    let d = if planar_only || limits.height.is_some() {
        design::search(&targets, limits)?
    } else {
        design::search_auto(&targets, limits)?
    };
    let rows = targets[0].len();
    println!("{d}\nVerified all {rows} input states on the placed layout.");
    if d.layout.0.iter().any(|&(_, b)| b == layout::Block::Torch) {
        println!(
            "Standing torches output 15 at zero input. Burnout from rapid switching is not simulated."
        );
    }
    if limits.rank == RankMode::GlitchFree {
        println!(
            "Glitch counts use the worse of two simulated update orders. Latency uses the normal order."
        );
        if d.timing.glitches.trials != 0 {
            eprintln!(
                "Warning: simulated glitches remain. Wait for outputs to settle before sampling."
            );
        } else {
            println!(
                "No simulated glitches in this sample. Other transitions and in-game update order can differ."
            );
        }
    }
    let mut carry_port = None;
    if let Some(spec) = limits.tile {
        if let Some(flag_idx) = carry_flag
            && let Ok(cp) = tile::detect_carry_port(&d.layout, spec, flag_idx)
        {
            carry_port = Some(cp);
            println!(
                "Verified tileable at {spec} (A/B on West, value on East, Cout -> next Cin; 2-slice chained simulation passed)."
            );
        } else {
            println!(
                "Verified tileable at {spec} (inputs on West, outputs on East; adjacent slices interference-free)."
            );
        }
    }
    if let Some(file) = svg {
        fs::write(&file, plan::svg(&d.layout, d.devices, d.depth, &names))
            .map_err(|e| format!("{file}: {e}"))?;
        println!("Saved {file}.");
    }
    if let Some(path) = path {
        let export_layout = if slices > 1 {
            let spec = limits.tile.unwrap();
            let (combined, _) = tile::assemble_slices(&d.layout, spec, slices, carry_port)?;
            println!("Assembled {slices} tiled slices at pitch {spec}.");
            combined
        } else {
            d.layout
        };
        save(path, export_layout, limits.inputs)?;
    }
    Ok(())
}

fn save(path: String, layout: layout::Layout, inputs: InputMode) -> Result<(), String> {
    let structure = nbt::structure(&[layout])?;
    let [w, h, l] = structure.size;
    fs::write(&path, structure.data).map_err(|e| format!("{path}: {e}"))?;
    let quantity = |n, singular, plural| {
        let noun = if n == 1 { singular } else { plural };
        format!("{n} {noun}")
    };
    println!(
        "Saved {path} ({w} x {h} x {l}, {}, {}, {}).",
        quantity(structure.comparators, "comparator", "comparators"),
        quantity(structure.repeaters, "repeater", "repeaters"),
        quantity(structure.torches, "torch", "torches")
    );
    match inputs {
        InputMode::Barrel => {
            println!("Set A (blue), B (orange), and optional C (lime, 0 or 15) barrels.");
        }
        InputMode::Wire => {
            println!(
                "Strongly power perimeter input stones on blue (A), orange (B), and lime (C)."
            );
        }
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|s| s == "probes-3d") {
        if !(2..=3).contains(&args.len()) {
            return Err("expected probes-3d DIR [--check|--stress]".into());
        }
        return probes::run(
            std::path::Path::new(&args[1]),
            args.get(2).map(String::as_str),
        );
    }
    if args.first().is_some_and(|s| s == "cca") {
        return cca::run(args.into_iter().skip(1));
    }
    if args.first().is_some_and(|s| s == "design") {
        return run_design(args.into_iter().skip(1));
    }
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
                Some("--table") => read_table2(&mut args)?,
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
        let vecs: Vec<Vec<u8>> = targets.iter().map(|t| t.to_vec()).collect();
        let layout = match command.as_deref() {
            Some("split-add") => {
                design::search_auto(
                    &vecs,
                    Constraints {
                        budget: LIMIT,
                        ..Default::default()
                    },
                )?
                .layout
            }
            Some("adder") => design::search_auto(&vecs, Constraints::default())?.layout,
            _ => {
                let board = layout::Layout::place(&circuit, circuit.outputs[0])?;
                board.check(&targets[0])?;
                board
            }
        };
        if targets.len() == 2 {
            println!("Verified a separate dust-based layout with one barrel per input.");
        }
        save(path, layout, InputMode::Barrel)?;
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
