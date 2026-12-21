//! Reverse a placed, feed-forward circuit into truth tables. Never move a port.
mod blocks;
mod file;
#[cfg(test)]
mod tests;

#[cfg(not(target_arch = "wasm32"))]
use crate::{
    circuit,
    design::{Constraints, Design, RankMode},
    physical::{Compiled, rewrite},
    settled::{Timing, rank_layout},
};
use crate::{
    circuit::{A, B, C, D, FULL, Mode, ONE},
    grid::Grid,
    layout::{
        Block::{self, *},
        Dir, Layout, Pos,
    },
    nbt,
};
use std::collections::{BTreeMap, HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

#[cfg(target_arch = "wasm32")]
pub fn library_layout(bytes: &[u8]) -> Result<Layout, String> {
    Ok(blocks::Board::read(&file::File::parse(bytes)?, &Ports::default())?.layout)
}

#[cfg(not(target_arch = "wasm32"))]
pub const HELP: &str = "hexwire analyze FILE [options]
hexwire optimize FILE --preserve-ports [--fast | --glitch-free] --output NEW_FILE

Read one feed-forward .litematic region or Java .nbt structure up to 48 per axis.
  --input A=X,Y,Z   Specify a barrel or strong input stone. Repeat for B, C, D.
                    A and B take 0..15. C and D are binary (0 or 15).
  --pad X,Y,Z       Specify output dust. Repeat for a second pad in scan order.
  --verbose         List device strengths, dust losses and proposed edits.
  --emit-tables DIR Save the original output tables (analyze only).
  --preserve-ports  Keep port positions and output arms (always enabled).
  --fast            Rank by peak and mean game ticks before device count.
  --glitch-free     Rank by sampled glitches first. Zero is not guaranteed.
  --output FILE     New file of the same format as the input (optimize only).

Coordinates start at the minimum corner. Hexwire color markers are automatic.
See docs/import.md for supported blocks, inference and timing limits.";

#[derive(Clone, Default, PartialEq, Eq)]
struct Ports {
    inputs: BTreeMap<usize, Pos>,
    outputs: HashSet<Pos>,
}

impl Ports {
    fn add(&mut self, k: usize, p: Pos) -> Result<(), String> {
        if self.inputs.values().any(|&q| q == p) || self.inputs.insert(k, p).is_some() {
            return Err("duplicate input name or position, specify each port once".into());
        }
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn rows(&self) -> usize {
        if self.inputs.contains_key(&D) {
            1024
        } else if self.inputs.contains_key(&C) {
            512
        } else {
            256
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn preserved(&self, before: &Grid, after: &Grid) -> bool {
        before.cells.len() == after.cells.len()
            && self
                .outputs
                .iter()
                .all(|&p| after.at(p) == Some(Pad) && before.arms(p) == after.arms(p))
            && self.inputs.values().all(|&p| before.at(p) == after.at(p))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn pos(text: &str) -> Result<Pos, String> {
    let v = text
        .split(',')
        .map(str::parse::<i32>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "expected X,Y,Z")?;
    let [x, y, z] = v[..] else {
        return Err("expected X,Y,Z".into());
    };
    Ok(Pos(x, y, z))
}

#[cfg(not(target_arch = "wasm32"))]
fn timing(label: &str, count: usize, t: Timing) {
    println!(
        "{label}: {count} devices, {:.3} mean / {} peak game ticks, glitches on {}/{} transitions ({} extra changes).",
        t.mean(),
        t.worst,
        t.glitches.trials,
        t.trials,
        t.glitches.extra
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn search(
    seed: Design,
    tables: &[Vec<u8>],
    ports: &Ports,
    rank: RankMode,
) -> Result<(Design, usize), String> {
    let score = |d: &Design| rank.score(d.timing, d.devices, [0; 3]);
    let mut best = (seed.clone(), 0);
    let modes = |l: &Layout| {
        if ports.rows() == 256 {
            Ok(Timing::default())
        } else {
            Compiled::build(l, tables.len())?.mode_changes(ports.rows())
        }
    };
    let original = modes(&seed.layout)?;
    let guard = rank == RankMode::GlitchFree && original.trials > 0;
    // An initially slower splice can enable a shorter downstream chain.
    // Keep the best intermediate as well as trying the greedy speed pass.
    let passes: &[RankMode] = if rank == RankMode::Fast {
        &[RankMode::Latency, RankMode::Fast]
    } else {
        std::slice::from_ref(&rank)
    };
    for &pass in passes {
        let mut d = seed.clone();
        let limits = Constraints {
            rank: pass,
            depth: usize::MAX,
            ..Constraints::default()
        };
        rewrite::shrink(
            &mut d,
            tables,
            limits,
            |a, b| ports.preserved(a, b),
            |candidate, n| {
                if score(candidate) < score(&best.0)
                    && (!guard || modes(&candidate.layout)?.glitches <= original.glitches)
                {
                    best = (candidate.clone(), n);
                }
                Ok(())
            },
        )?;
    }
    let mut bound = modes(&best.0.layout)?.glitches;
    rewrite::tune(&mut best.0, tables, rank, |layout| {
        if !guard {
            return Ok(true);
        }
        let next = modes(layout)?.glitches;
        if next > bound {
            return Ok(false);
        }
        bound = next;
        Ok(true)
    })?;
    if original.trials > 0 {
        let candidate = modes(&best.0.layout)?;
        println!(
            "Fixed-operand mode changes with glitches: {} -> {} of {}.",
            original.glitches.trials, candidate.glitches.trials, original.trials
        );
    }
    Ok(best)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn run(mut args: impl Iterator<Item = String>, optimize: bool) -> Result<(), String> {
    let path = args.next().ok_or(HELP)?;
    let mut manual = Ports::default();
    let mut rank = RankMode::Latency;
    let mut output = None;
    let mut emit = None;
    let mut verbose = false;
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .filter(|s| !s.starts_with("--"))
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match flag.as_str() {
            "--input" => {
                let spec = value()?;
                let (name, coords) = spec.split_once('=').ok_or("expected --input A=X,Y,Z")?;
                manual.add(
                    circuit::input(name).ok_or("expected A, B, C or D")?,
                    pos(coords)?,
                )?;
            }
            "--pad" => {
                if !manual.outputs.insert(pos(&value()?)?) {
                    return Err("duplicate --pad".into());
                }
            }
            "--verbose" => verbose = true,
            "--emit-tables" if !optimize && emit.is_none() => emit = Some(value()?),
            "--output" if optimize && output.is_none() => output = Some(value()?),
            "--preserve-ports" if optimize => {}
            "--fast" | "--glitch-free" if rank == RankMode::Latency => {
                rank = if flag == "--fast" {
                    RankMode::Fast
                } else {
                    RankMode::GlitchFree
                }
            }
            _ => return Err(format!("unknown, repeated or conflicting option {flag}")),
        }
    }
    if optimize && output.is_none() {
        return Err("optimize requires --output NEW_FILE".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(&path)
        .and_then(|f| f.take(16_777_217).read_to_end(&mut bytes))
        .map_err(|e| format!("{path}: {e}"))?;
    if bytes.len() > 16_777_216 {
        return Err("compressed input exceeds 16 MiB".into());
    }
    let file = file::File::parse(&bytes)?;
    if let Some(out) = &output {
        if Path::new(out).extension().and_then(|s| s.to_str()) != Some(file.extension()) {
            return Err(format!("expected .{} output", file.extension()));
        }
        if Path::new(out).exists() {
            return Err("choose a new output file, existing files are never replaced".into());
        }
    }
    let blocks::Board {
        layout,
        ports,
        materials,
    } = blocks::Board::read(&file, &manual)?;
    let Pos(x, y, z) = file.size;
    println!(
        "Dimensions: {x} x {y} x {z} (X Y Z), {} blocks. Coordinates from the minimum corner.",
        layout.0.len()
    );
    println!("Materials:");
    for (name, count) in materials {
        println!("  {count} {name}");
    }
    if ports.inputs.is_empty() {
        return Err("no inputs found, specify --input A=X,Y,Z".into());
    }
    for (&k, &p) in &ports.inputs {
        let kind = if matches!(layout.at(p), Some(InputWire(_))) {
            "strong wire"
        } else {
            "barrel"
        };
        println!(
            "Input {} at {p:?}, {kind}, strength {}.",
            circuit::name(k),
            if k == C || k == D { "0 or 15" } else { "0..15" }
        );
    }
    let net = Compiled::build(&layout, ports.outputs.len())?;
    let targets = net.analyze(ports.rows(), verbose);
    let tables = &targets.tables;
    let depth = net.levels.len();
    let original = net.ranked(tables, true, |_| true)?;
    println!("Simulated timing uses normal update order and the worse glitch count of two orders.");
    timing("Original", layout.devices(), original);
    let seed = Design {
        devices: layout.devices(),
        layout: layout.clone(),
        depth,
        timing: original,
        cells: vec![],
        pads: vec![],
    };
    let (d, changes) = search(seed, tables, &ports, rank)?;
    let modified = layout.0 != d.layout.0;
    if modified {
        let devices = layout.devices();
        println!("Optimization opportunity ({changes} local rewrites plus delay tuning):");
        timing("Candidate", d.devices, d.timing);
        for (&(p, b), &(_, next)) in layout.0.iter().zip(&d.layout.0) {
            if b != next && (verbose || devices <= 24) {
                println!("  {p:?} {b:?} -> {next:?}");
            }
        }
    } else {
        println!("No improving rewrite found with these ports and ranking.");
    }
    if let Some(dir) = emit {
        targets.emit(&dir)?;
    }
    if let Some(out) = output {
        let before = Grid::new(&layout)?;
        let after = Grid::new(&d.layout)?;
        let data = if modified {
            file.export(&before, &after)?
        } else {
            bytes
        };
        let saved = file::File::parse(&data)?;
        let check = blocks::Board::read(&saved, &manual)?;
        if saved.size != Pos(x, y, z)
            || check.ports != ports
            || !ports.preserved(&before, &Grid::new(&check.layout)?)
            || check.layout.0 != d.layout.0
            || rank_layout(&check.layout, tables, true)? != (d.depth, d.timing)
        {
            return Err("export failed port, layout or equivalence check".into());
        }
        fs::File::create_new(&out)
            .and_then(|mut f| f.write_all(&data))
            .map_err(|e| format!("{out}: {e}"))?;
        println!(
            "Saved {out}. Re-import verified all {} settled truth-table rows and preserved ports.",
            ports.rows()
        );
    }
    Ok(())
}
