mod cca;
mod circuit;
mod compiler;
mod compose;
mod design;
mod fabric;
mod grid;
mod help;
mod layout;
mod nbt;
mod physical;
mod plan;
mod primitive;
mod probes;
mod profile;
mod route;
mod search;
mod settled;
mod specs;
mod stages;
mod synthesis;
mod tile;

use design::{Constraints, InputMode, RankMode};
use search::{LIMIT, synthesize};
use specs::Targets;
use std::{env, fs, process::ExitCode};
use tile::{TileAxis, TileSpec};

use help::{CCA_HELP, DESIGN_HELP, HELP, PROBE_HELP, SOLVE_HELP};

fn read_table(args: &mut impl Iterator<Item = String>) -> Result<Vec<u8>, String> {
    let path = args.next().ok_or("missing table path")?;
    specs::load_target(std::path::Path::new(&path))
}

#[derive(Default)]
struct Exports {
    svg: Option<String>,
    nbt: Option<String>,
    litematic: Option<String>,
}

impl Exports {
    fn parse(&mut self, flag: &str, args: &mut impl Iterator<Item = String>) -> Result<(), String> {
        let path = args
            .next()
            .filter(|s| !s.starts_with("--"))
            .ok_or_else(|| format!("missing path for {flag}"))?;
        if [&self.nbt, &self.svg, &self.litematic]
            .into_iter()
            .flatten()
            .any(|other| other == &path)
        {
            return Err("use different files for each export".into());
        }
        let slot = match flag {
            "--litematic" => &mut self.litematic,
            "--svg" => &mut self.svg,
            "--nbt" => &mut self.nbt,
            _ => unreachable!(),
        };
        if slot.is_some() {
            return Err(format!("repeated {flag}"));
        }
        *slot = Some(path);
        Ok(())
    }

    fn save_litematic(&self, grid: &grid::Grid) -> Result<(), String> {
        if let Some(file) = &self.litematic {
            fs::write(file, nbt::litematic(grid)?).map_err(|e| format!("{file}: {e}"))?;
            println!("Saved {file}.");
        }
        Ok(())
    }

    fn save_plan(
        &self,
        board: &layout::Layout,
        depth: usize,
        names: &[String],
    ) -> Result<(), String> {
        if let Some(file) = &self.svg {
            fs::write(file, plan::svg(board, board.devices(), depth, names))
                .map_err(|e| format!("{file}: {e}"))?;
            println!("Saved {file}.");
        }
        Ok(())
    }
}

fn parse_size(s: &str) -> Option<layout::Footprint> {
    let (w, l) = s.split_once('x')?;
    let dim = |n: &str| n.parse().ok().filter(|v| (1..=48).contains(v));
    Some(layout::Footprint(dim(w)?, dim(l)?))
}

fn run_design(
    mut args: impl Iterator<Item = String>,
    mut program: Targets,
    wire: bool,
) -> Result<(), String> {
    let mut export = Exports::default();
    let compiled = !program.tables.is_empty();
    let mut emit = None;
    let mut verbose = false;
    let mut slices = 1usize;
    let mut explicit_height = None;
    let mut options = synthesis::optimize::Options::default();
    let mut max = None;
    let mut depth = None;
    let mut limits = Constraints::default();
    if wire {
        limits.inputs = InputMode::Wire;
    }
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--max" | "--depth" => {
                let n = args
                    .next()
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|&n| n > 0)
                    .ok_or_else(|| format!("expected a positive integer for {arg}"))?;
                if arg == "--max" {
                    max = Some(n);
                    limits.budget = n.min(stages::MAX_DEVICES);
                } else {
                    depth = Some(n);
                    limits.depth = n.min(stages::MAX_DEVICES);
                }
            }
            "--rom" => options.rom = true,
            "--optimize" => options.optimize = true,
            "--pareto" => options.pareto = true,
            "--pick" => {
                options.pick = Some(
                    args.next()
                        .and_then(|n| n.parse().ok())
                        .filter(|&n| n > 0)
                        .ok_or("expected a positive --pick row")?,
                )
            }
            "--profile" => limits.profile.parse(&mut args)?,
            "--torches" => limits.torches = true,
            "--2d" => options.planar = true,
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
            "--verbose" => verbose = true,
            "--svg" | "--nbt" | "--litematic" => export.parse(&arg, &mut args)?,
            "--emit-tables" if compiled && emit.is_none() => {
                emit = Some(
                    args.next()
                        .filter(|s| !s.starts_with('-'))
                        .ok_or("expected an output directory")?,
                );
            }
            "--table" if !compiled => program.push("table".into(), read_table(&mut args)?),
            name if !compiled && !name.starts_with('-') => {
                program.push(arg.clone(), specs::design_builtin(name)?);
            }
            _ => return Err(format!("unknown design option '{arg}', see design --help")),
        }
    }
    if limits.profile == profile::Profile::Torchless && limits.torches {
        return Err("--profile torchless conflicts with --torches".into());
    }
    program.align()?;
    let Targets {
        names,
        tables: targets,
    } = program;
    if let Some(dir) = emit {
        fs::create_dir_all(&dir).map_err(|e| format!("{dir}: {e}"))?;
        for (i, (name, table)) in names.iter().zip(&targets).enumerate() {
            let path = std::path::Path::new(&dir).join(format!("O{}_{name}.hex", i + 1));
            let mut text = String::new();
            for row in table.as_chunks::<16>().0 {
                for &v in row {
                    text.push(char::from_digit(v.into(), 16).unwrap());
                }
                text.push('\n');
            }
            fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            println!("Saved {}.", path.display());
        }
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
    if options.planar && limits.height.is_some() {
        return Err("cannot combine --2d with --3d, --height or --tile y:P".into());
    }
    if options.planar && limits.torches {
        return Err("--torches requires spatial search, remove --2d".into());
    }
    if !options.planar
        && matches!(
            limits.profile,
            profile::Profile::Survival | profile::Profile::Creative
        )
    {
        limits.torches = true;
    }
    let flag = targets
        .iter()
        .position(|t| t.iter().all(|v| matches!(v, 0 | 15)));
    let carry_flag = flag.filter(|_| targets.len() == 2 && targets[0].len() == 512);
    if limits.tile.is_some() && carry_flag.is_some() && limits.inputs != InputMode::Wire {
        return Err(
            "carry-chained --tile requires --inputs wire so Cout can drive the next slice's Cin"
                .into(),
        );
    }
    if limits.internal_flag && (targets.len() != 2 || flag.is_none()) {
        return Err("--internal-flag needs two targets including a binary output (0 or 15)".into());
    }
    let expanded = Constraints {
        budget: max.unwrap_or(usize::MAX),
        depth: depth.unwrap_or(usize::MAX),
        height: (!options.planar).then_some(explicit_height.unwrap_or(48)),
        ..limits
    };
    let d = options.build(&targets, limits, expanded)?;
    limits.profile.check(&d.layout)?;
    let rows = targets[0].len();
    if rows == 1024 {
        println!("Select mode 0, 1, 2 or 3 with C (low bit) and D (high bit), each 0 or 15.");
        if !compiled && names[0] == "alu4" {
            println!("Modes in order: clamped A-B, zero, capped A+B, B.");
        } else if !compiled && names[0] == "alu-mix" {
            println!("Modes in order: capped A+B, clamped A-B, minimum, maximum.");
        }
    }
    if verbose
        || (d.devices <= stages::MAX_DEVICES
            && export.svg.is_none()
            && export.nbt.is_none()
            && export.litematic.is_none())
    {
        println!("{d:#}");
    } else {
        println!("{d}");
    }
    let pads = names
        .iter()
        .enumerate()
        .map(|(i, name)| format!("O{} = {name}", i + 1))
        .collect::<Vec<_>>();
    println!(
        "Read {} on gold, bottom to top, north to south, west to east.",
        pads.join(", ")
    );
    println!("Verified all {rows} input states on the placed layout.");
    if d.layout.0.iter().any(|&(_, b)| b.torch()) {
        println!(
            "Redstone torches output 15 at zero input. Burnout from rapid switching is not simulated."
        );
    }
    if limits.rank == RankMode::GlitchFree || options.optimize || options.pareto {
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
    let assembled = if let Some(spec) = limits.tile
        && slices > 1
    {
        let (combined, _) = tile::assemble_slices(&d.layout, spec, slices, carry_port)?;
        println!(
            "Assembled {slices} tiled slices at pitch {spec}. Timing and plan cover one slice."
        );
        Some(combined)
    } else {
        None
    };
    export.save_plan(&d.layout, d.depth, &names)?;
    let board = assembled.as_ref().unwrap_or(&d.layout);
    if export.litematic.is_some() {
        export.save_litematic(&grid::Grid::new(board)?)?;
    }
    if let Some(path) = export.nbt {
        save(path, board, limits.inputs)?;
    }
    Ok(())
}

fn save(path: String, layout: &layout::Layout, inputs: InputMode) -> Result<(), String> {
    let structure = nbt::structure(layout)?;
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
    use circuit::{A, B, C, D};
    use layout::Block::{InputWire, Source};
    let ports = [
        (A, "A (blue)"),
        (B, "B (orange)"),
        (C, "C (lime, 0 or 15)"),
        (D, "D (magenta, 0 or 15)"),
    ];
    let labels: Vec<_> = ports
        .into_iter()
        .filter_map(|(id, label)| {
            layout
                .0
                .iter()
                .any(|&(_, b)| b == Source(id) || b == InputWire(id))
                .then_some(label)
        })
        .collect();
    if !labels.is_empty() {
        let action = match inputs {
            InputMode::Barrel => "Set the input barrels",
            InputMode::Wire => "Strongly power the input stones",
        };
        println!("{action} for {}.", labels.join(", "));
    }
    Ok(())
}

fn run_solve(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let target = match args.next().as_deref() {
        Some("--table") => read_table(&mut args)?
            .try_into()
            .map_err(|_| "solve expects 256 hex digits")?,
        Some(name) => specs::builtin(name)?,
        None => return Err(SOLVE_HELP.into()),
    };
    let mut max = 4;
    let mut sat = false;
    let mut beam = false;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--max" => {
                max = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("expected a nonnegative --max")?
            }
            "--sat" => sat = true,
            "--beam" => beam = true,
            _ => return Err(format!("unknown solve option {flag}")),
        }
    }
    if sat && beam {
        return Err("choose --sat or --beam".into());
    }
    let limit = if beam { search::beam::MAX } else { LIMIT };
    if max > limit {
        return Err(format!("expected --max 0..{limit}"));
    }
    let solution = if beam {
        search::beam::solve(&target, max)
    } else if sat {
        let found = search::sat::solve(&target, max)?;
        let bound = found.as_ref().map_or(max + 1, |c| c.gates.len());
        println!("SAT lower bound: {bound} logical comparators (lossless edges, free fan-out).");
        found
    } else {
        let (solution, stats) = synthesize(&target, max);
        println!(
            "{} gate trials, {} duplicate signals pruned",
            stats.candidates, stats.duplicates
        );
        solution
    };
    let circuit = solution.ok_or_else(|| {
        if beam {
            format!("beam search found no circuit within --max {max}, no lower bound established")
        } else {
            format!("no solution with at most {max} comparators")
        }
    })?;
    specs::verify(&circuit, &target)?;
    println!("{circuit}\nVerified all 256 input pairs.");
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1).peekable();
    let command = args.next().unwrap_or_default();
    let help = matches!(args.peek().map(String::as_str), Some("--help" | "-h"));
    let usage = match command.as_str() {
        "" | "help" | "-h" | "--help" => HELP,
        "primitive" if !help => return primitive::run(args),
        "primitive" => primitive::HELP,
        "route" if !help => return route::run(args),
        "route" => help::ROUTE_HELP,
        "compile" if !help => {
            let path = args.next().ok_or(help::COMPILE_HELP)?;
            let source = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
            return compiler::parse(&source)
                .map_err(|e| format!("{path}:{e}"))?
                .compile(args);
        }
        "compile" => help::COMPILE_HELP,
        "design" if !help => return run_design(args, Targets::default(), false),
        "design" => DESIGN_HELP,
        "cca" if !help => return cca::run(args),
        "cca" => CCA_HELP,
        "solve" if !help => return run_solve(args),
        "solve" => SOLVE_HELP,
        "adder" | "split-add" => {
            let names = if command == "adder" {
                ["wrap", "carry"]
            } else {
                ["sat-add", "excess"]
            };
            if !help {
                return run_design(
                    names.map(String::from).into_iter().chain(args),
                    Targets::default(),
                    false,
                );
            }
            println!("hexwire {command} runs design {}.", names.join(" "));
            DESIGN_HELP
        }
        "probes-3d" if !help => {
            let dir = args.next().ok_or(PROBE_HELP)?;
            let mode = args.next();
            if args.next().is_some() {
                return Err(PROBE_HELP.into());
            }
            return probes::run(std::path::Path::new(&dir), mode.as_deref());
        }
        "probes-3d" => PROBE_HELP,
        _ => return Err(format!("unknown command '{command}', see hexwire --help")),
    };
    println!("{usage}");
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
