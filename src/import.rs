//! Reverse a placed, feed-forward circuit into truth tables. Never move a port.
mod blocks;
mod file;
#[cfg(test)]
mod tests;

use crate::{
    circuit::{A, B, C, D, FULL, Mode, ONE},
    design::{Constraints, Design, RankMode},
    grid::Grid,
    layout::{
        Block::{self, *},
        Dir, Layout, Pos,
    },
    nbt,
    physical::{Compiled, rewrite},
    settled::{Timing, rank_layout},
    specs::Targets,
};
use std::collections::{BTreeMap, HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

#[cfg(not(target_arch = "wasm32"))]
pub const HELP: &str = "hexwire analyze FILE [options]
hexwire optimize FILE --preserve-ports [--fast | --glitch-free] --output NEW_FILE

Read one feed-forward .litematic region, Sponge .schem or Java .nbt structure
up to 48 per axis.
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

/// Input blocks by signal and output dust, from the minimum corner.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Ports {
    pub inputs: BTreeMap<usize, Pos>,
    pub outputs: HashSet<Pos>,
}

impl Ports {
    pub fn add(&mut self, k: usize, p: Pos) -> Result<(), String> {
        if self.inputs.values().any(|&q| q == p) {
            return Err(format!(
                "duplicate input name or position, {p:?} is already an input"
            ));
        }
        if let Some(&q) = self.inputs.get(&k) {
            return Err(format!(
                "duplicate input name or position, {} is at both {q:?} and {p:?}. \
                 Import one digit of a multi-digit build at a time",
                crate::circuit::name(k)
            ));
        }
        self.inputs.insert(k, p);
        Ok(())
    }
    pub fn rows(&self) -> usize {
        if self.inputs.contains_key(&D) {
            1024
        } else if self.inputs.contains_key(&C) {
            512
        } else {
            256
        }
    }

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

/// One block as stored in the file.
pub struct Raw {
    pub pos: Pos,
    pub name: String,
    pub props: BTreeMap<String, String>,
}

/// What a file holds before its ports are settled.
pub struct Preview {
    pub size: Pos,
    pub format: &'static str,
    pub blocks: Vec<Raw>,
    pub ports: Ports,
    pub notes: Vec<String>,
    pub problem: Option<String>,
    /// Choosing ports cannot fix the problem, the blocks have to change.
    pub blocked: bool,
}

pub fn preview(bytes: &[u8], manual: &Ports) -> Result<Preview, String> {
    let file = file::File::parse(bytes)?;
    let blocks = file.raw()?;
    let scan = blocks::Scan::new(&file, manual);
    let blocked = scan.is_err();
    let (ports, notes, mut problem) = match scan {
        Ok(s) => (s.ports, s.notes, s.problem),
        Err(why) => (manual.clone(), vec![], Some(why)),
    };
    if ports.inputs.is_empty() {
        problem.get_or_insert(NO_INPUTS.into());
    }
    Ok(Preview {
        size: file.size,
        format: file.extension(),
        blocks,
        ports,
        notes,
        problem,
        blocked,
    })
}

const NO_INPUTS: &str = "no inputs found, specify --input A=X,Y,Z";

pub fn library_layout(bytes: &[u8]) -> Result<Layout, String> {
    Ok(blocks::Board::read(&file::File::parse(bytes)?, &Ports::default())?.layout)
}

/// An existing build with settled ports, ready to analyze or improve.
pub struct Import {
    file: file::File,
    bytes: Vec<u8>,
    manual: Ports,
    pub ports: Ports,
    pub layout: Layout,
    pub materials: BTreeMap<String, usize>,
    pub notes: Vec<String>,
}

pub struct Improved {
    pub design: Design,
    /// Local rewrites, not counting delay tuning.
    pub rewrites: usize,
    /// Every ordered mode change at fixed A and B, before and after.
    pub modes: Option<(Timing, Timing)>,
}

impl Import {
    pub fn open(bytes: Vec<u8>, manual: Ports) -> Result<Self, String> {
        let file = file::File::parse(&bytes)?;
        let board = blocks::Board::read(&file, &manual)?;
        Ok(Self {
            file,
            bytes,
            manual,
            ports: board.ports,
            layout: board.layout,
            materials: board.materials,
            notes: board.notes,
        })
    }

    pub fn size(&self) -> Pos {
        self.file.size
    }

    pub fn format(&self) -> &'static str {
        self.file.extension()
    }

    /// Original block names, to show and keep the builder's own materials.
    pub fn names(&self) -> Result<HashMap<Pos, String>, String> {
        let raw = self.file.raw()?;
        Ok(raw.into_iter().map(|b| (b.pos, b.name)).collect())
    }

    /// Recover the function and measure the build as it stands.
    pub fn analyze(&self, verbose: bool) -> Result<(Design, Targets), String> {
        if self.ports.inputs.is_empty() {
            return Err(NO_INPUTS.into());
        }
        let net = Compiled::build(&self.layout, self.ports.outputs.len())?;
        let targets = net.analyze(self.ports.rows(), verbose);
        let depth = net.levels.len();
        let timing = net.ranked(&targets.tables, true, |_| true)?;
        let seed = Design {
            devices: self.layout.devices(),
            layout: self.layout.clone(),
            depth,
            timing,
            cells: vec![],
            pads: vec![],
        };
        Ok((seed, targets))
    }

    /// Search for local rewrites that keep every port where it is. `report`
    /// sees each design that beats the previous best.
    pub fn improve(
        &self,
        seed: Design,
        tables: &[Vec<u8>],
        rank: RankMode,
        mut report: impl FnMut(&Design),
    ) -> Result<Improved, String> {
        let rows = self.ports.rows();
        let score = |d: &Design| rank.score(d.timing, d.devices, [0; 3]);
        let mut best = (seed.clone(), 0);
        let modes = |l: &Layout| {
            if rows == 256 {
                Ok(Timing::default())
            } else {
                Compiled::build(l, tables.len())?.mode_changes(rows)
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
                |a, b| self.ports.preserved(a, b),
                |candidate, n| {
                    if score(candidate) < score(&best.0)
                        && (!guard || modes(&candidate.layout)?.glitches <= original.glitches)
                    {
                        best = (candidate.clone(), n);
                        report(candidate);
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
        let modes = if original.trials > 0 {
            Some((original, modes(&best.0.layout)?))
        } else {
            None
        };
        let (design, rewrites) = best;
        Ok(Improved {
            design,
            rewrites,
            modes,
        })
    }

    /// The build in its original format, with only changed blocks replaced.
    pub fn draft(&self, layout: &Layout) -> Result<Vec<u8>, String> {
        if self.layout.0 == layout.0 {
            return Ok(self.bytes.clone());
        }
        self.file
            .export(&Grid::new(&self.layout)?, &Grid::new(layout)?)
    }

    /// `draft`, read back to check the ports, blocks, function and timing.
    pub fn export(&self, d: &Design, tables: &[Vec<u8>]) -> Result<Vec<u8>, String> {
        let data = self.draft(&d.layout)?;
        let saved = file::File::parse(&data)?;
        let check = blocks::Board::read(&saved, &self.manual)?;
        if saved.size != self.file.size
            || check.ports != self.ports
            || !self
                .ports
                .preserved(&Grid::new(&self.layout)?, &Grid::new(&check.layout)?)
            || check.layout.0 != d.layout.0
            || rank_layout(&check.layout, tables, true)? != (d.depth, d.timing)
        {
            return Err("export failed port, layout or equivalence check".into());
        }
        Ok(data)
    }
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
                    crate::circuit::input(name).ok_or("expected A, B, C or D")?,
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
    let source = Import::open(bytes, manual)?;
    if let Some(out) = &output {
        if Path::new(out).extension().and_then(|s| s.to_str()) != Some(source.format()) {
            return Err(format!("expected .{} output", source.format()));
        }
        if Path::new(out).exists() {
            return Err("choose a new output file, existing files are never replaced".into());
        }
    }
    let Pos(x, y, z) = source.size();
    println!(
        "Dimensions: {x} x {y} x {z} (X Y Z), {} blocks. Coordinates from the minimum corner.",
        source.layout.0.len()
    );
    println!("Materials:");
    for (name, count) in &source.materials {
        println!("  {count} {name}");
    }
    for note in &source.notes {
        println!("{note}");
    }
    let ports = &source.ports;
    for (&k, &p) in &ports.inputs {
        let kind = if matches!(source.layout.at(p), Some(InputWire(_))) {
            "strong wire"
        } else {
            "barrel"
        };
        println!(
            "Input {} at {p:?}, {kind}, strength {}.",
            crate::circuit::name(k),
            if k == C || k == D { "0 or 15" } else { "0..15" }
        );
    }
    let (seed, targets) = source.analyze(verbose)?;
    let tables = &targets.tables;
    println!("Simulated timing uses normal update order and the worse glitch count of two orders.");
    timing("Original", seed.devices, seed.timing);
    let devices = seed.devices;
    let Improved {
        design,
        rewrites,
        modes,
    } = source.improve(seed, tables, rank, |_| {})?;
    if let Some((before, after)) = modes {
        println!(
            "Fixed-operand mode changes with glitches: {} -> {} of {}.",
            before.glitches.trials, after.glitches.trials, before.trials
        );
    }
    if source.layout.0 != design.layout.0 {
        println!("Optimization opportunity ({rewrites} local rewrites plus delay tuning):");
        timing("Candidate", design.devices, design.timing);
        for (&(p, b), &(_, next)) in source.layout.0.iter().zip(&design.layout.0) {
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
        let data = source.export(&design, tables)?;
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
