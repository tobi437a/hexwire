//! Route synthesized modules inside a fixed, origin-preserving site.
mod path;
mod place;
mod site;
#[cfg(test)]
mod tests;

use crate::{
    export::Exports,
    grid::Grid,
    layout::{
        Block::{self, *},
        Dir, Layout, Pos,
    },
    nbt,
    physical::{Compiled, check_slice_isolation},
    plan,
    search::Signal,
    settled::inputs_for,
};
use site::Site;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

type Board = HashMap<Pos, Block>;
type Signals = HashMap<String, Vec<u8>>;
const MATERIALS: [&str; 17] = [
    "blocks",
    "devices",
    "comparators",
    "repeaters",
    "torches",
    "dust",
    "stone",
    "glass",
    "slabs",
    "barrels",
    "composters",
    "redstone-blocks",
    "markers",
    "targets",
    "cakes",
    "furnaces",
    "lecterns",
];

impl site::Port {
    fn loss(&self, signals: &Signals) -> u8 {
        let peak = *signals[&self.net].iter().max().unwrap();
        peak - self.strength.unwrap_or(peak)
    }

    fn target(&self, signals: &Signals) -> Vec<u8> {
        let loss = self.loss(signals);
        signals[&self.net]
            .iter()
            .map(|n| n.saturating_sub(loss))
            .collect()
    }
}

impl Site {
    fn signals(&self) -> Result<Signals, String> {
        let rows = if self.inputs.iter().any(|p| p.net == "D") {
            1024
        } else if self.inputs.iter().any(|p| p.net == "C") {
            512
        } else {
            256
        };
        let mut nets = Signals::new();
        let base = inputs_for::<16>();
        for port in &self.inputs {
            let input = base[crate::circuit::input(&port.net).unwrap()];
            nets.insert(port.net.clone(), (0..rows).map(|i| input.at(i)).collect());
        }
        for m in &self.modules {
            let mut indices = vec![0; rows];
            for (i, key) in m.args.iter().enumerate() {
                for (index, &value) in indices.iter_mut().zip(&nets[key]) {
                    let v = value as usize;
                    *index += match i {
                        0 => 16 * v,
                        1 => v,
                        _ if v == 0 || v == 15 => (v / 15) * (256 << (i - 2)),
                        _ => return Err(format!("{} needs a binary control on {key}", m.name)),
                    };
                }
            }
            nets.insert(
                m.name.clone(),
                indices.into_iter().map(|idx| m.table[idx]).collect(),
            );
        }
        for port in &self.outputs {
            let values = &nets[&port.net];
            let peak = *values.iter().max().unwrap();
            if let Some(n) = port.strength
                && n != peak
                && !(n > 0 && peak == 15 && values.iter().all(|v| matches!(v, 0 | 15)))
            {
                return Err(format!(
                    "{} requires peak strength {n} but its table peaks at {peak}",
                    port.net
                ));
            }
        }
        Ok(nets)
    }

    fn assemble(&self, layout: &Layout) -> Result<(Layout, HashSet<Pos>), String> {
        let mut all = Layout::default();
        let mut keep = HashSet::new();
        let mut owners = Vec::new();
        let mut sockets = HashSet::new();
        for k in 0..self.copies {
            for &(p, b) in &layout.0 {
                all.0.push((self.shift(p, k), b));
                owners.push(k as usize);
            }
            keep.extend(self.keep.0.iter().map(|&(p, _)| self.shift(p, k)));
            for port in self.inputs.iter().chain(&self.outputs) {
                let q = self.shift(port.pos, k).step(port.face);
                if !sockets.insert(q) || !sockets.insert(q.below()) {
                    return Err("stacked external ports overlap".into());
                }
            }
        }
        if self.copies > 1 {
            let combined = Grid::new(&all)?;
            if owners.len() != combined.cells.len()
                || sockets.iter().any(|&p| combined.at(p).is_some())
            {
                return Err("stack obstructs external ports or supports".into());
            }
            check_slice_isolation(&Grid::new(layout)?, &combined, &owners, self.delta, None)?;
        }
        Ok((all, keep))
    }
}

struct Build {
    layout: Layout,
    keep: HashSet<Pos>,
    depth: usize,
    peaks: Vec<u32>,
    counts: [usize; MATERIALS.len()],
}

impl Build {
    fn score(&self) -> (usize, u32, usize) {
        (
            self.layout.devices(),
            *self.peaks.iter().max().unwrap(),
            self.counts[0],
        )
    }

    fn check(
        site: &Site,
        layout: Layout,
        signals: &Signals,
        nets: &HashMap<String, Pos>,
    ) -> Result<Self, String> {
        let (assembled, keep) = site.assemble(&layout)?;
        let mut counts = [0; MATERIALS.len()];
        for &(p, b) in &assembled.0 {
            if keep.contains(&p) {
                continue;
            }
            counts[0] += 1;
            counts[match b {
                Comparator(..) => 2,
                Repeater(..) => 3,
                Torch | WallTorch(_) => 4,
                Target => 13,
                Cake(_) => 14,
                Furnace(_) => 15,
                Lectern(_) => 16,
                Observer(_) | Bulb | StickyPiston(_) | PoweredRail(_) => {
                    return Err("temporal module".into());
                }
                Wire | Pad => 5,
                Solid | Conductor | InputWire(_) => 6,
                Glass => 7,
                TopSlab => 8,
                Barrel(_) => 9,
                Source(crate::circuit::ONE) => 10,
                Source(crate::circuit::FULL) => 11,
                Source(_) => return Err("module must use wire inputs".into()),
            }] += 1;
        }
        counts[1] = counts[2..=4].iter().sum();
        counts[12] = (site.inputs.len() + site.outputs.len()) * site.copies as usize;
        counts[6] -= counts[12];
        for (key, n) in MATERIALS.iter().zip(counts) {
            if let Some(&cap) = site.limits.get(*key)
                && n > cap
            {
                return Err(format!("limit {key} {cap} exceeded, candidate needs {n}"));
            }
        }
        let mut circuit = Compiled::build(&layout, site.outputs.len())?;
        let peaks = match signals[&site.outputs[0].net].len() {
            256 => verify::<4>(&mut circuit, site, signals, nets)?,
            512 => verify::<8>(&mut circuit, site, signals, nets)?,
            _ => verify::<16>(&mut circuit, site, signals, nets)?,
        };
        Ok(Self {
            layout: assembled,
            keep,
            depth: circuit.levels.len(),
            peaks,
            counts,
        })
    }
}

// Exhaust every ordered pair of settled states, including unchanged
// inputs. Compare the last wrong frame independently for each sink.
fn verify<const W: usize>(
    c: &mut Compiled,
    site: &Site,
    expected: &Signals,
    nets: &HashMap<String, Pos>,
) -> Result<Vec<u32>, String> {
    let inputs = inputs_for::<W>();
    let stable = c.settled(&inputs);
    for m in &site.modules {
        let id = c.grid.id(nets[&m.name]).ok_or("missing module output")?;
        if stable[id] != Signal::pack(&expected[&m.name]) {
            return Err(format!("routed module {} does not match its table", m.name));
        }
    }
    for (port, &id) in site.outputs.iter().zip(&c.pads) {
        if c.grid.cells[id].0 != port.pos || stable[id] != Signal::pack(&port.target(expected)) {
            return Err(format!("incorrect output {} at {:?}", port.net, port.pos));
        }
    }
    let mut peaks = vec![0; site.outputs.len()];
    let rows = 64 * W;
    for order in 0..2 {
        if order == 1 {
            c.reverse_ties()
        }
        for start in (0..rows * rows).step_by(512) {
            let prev = std::array::from_fn(|i| (start + i) / rows);
            let curr: [usize; 512] = std::array::from_fn(|i| (start + i) % rows);
            let next = inputs.map(|s| s.permute(&curr));
            let goals: Vec<Signal<8>> =
                c.pads.iter().map(|&id| stable[id].permute(&curr)).collect();
            let mut tick = 0;
            let mut settled = false;
            let mut missed = None;
            c.simulate(&stable, &prev, &next, |values| {
                settled = true;
                for (i, &id) in c.pads.iter().enumerate() {
                    if values[id] != goals[i] {
                        settled = false;
                        peaks[i] = peaks[i].max(tick + 2);
                        if let Some(limit) = site.outputs[i].ticks
                            && peaks[i] > u32::from(limit)
                        {
                            missed = Some(format!(
                                "deadline for {} at {:?} exceeds {limit} game ticks",
                                site.outputs[i].net, site.outputs[i].pos
                            ));
                            return false;
                        }
                    }
                }
                tick += 2;
                true
            });
            if let Some(err) = missed {
                return Err(err);
            }
            if !settled {
                return Err("outputs did not settle".into());
            }
        }
    }
    Ok(peaks)
}

pub fn run(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let file = args.next().ok_or(crate::help::ROUTE_HELP)?;
    let mut export = Exports::default();
    let mut profile = crate::profile::Profile::default();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--profile" => profile.parse(&mut args)?,
            flag if Exports::accepts(flag) => export.parse(flag, &mut args)?,
            _ => return Err(format!("unknown route option '{flag}'")),
        }
    }
    let text = fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
    let mut site = Site::parse(&text, Path::new(&file).parent().unwrap_or(Path::new(".")))?;
    site.profile = profile;
    let signals = site.signals()?;
    let build = place::search(&site, &signals)?;
    let size @ Pos(x, y, z) = site.shift(site.size, site.copies - 1);
    profile.check(&build.layout)?;
    let grid = Grid::new(&build.layout)?;
    println!(
        "{x} x {y} x {z}, {} slice(s), depth {}.",
        site.copies, build.depth
    );
    for (key, n) in MATERIALS.iter().zip(build.counts) {
        if n > 0 {
            println!("  {key} {n}")
        }
    }
    for p in &site.inputs {
        println!("Power {} at {:?} from {:?}.", p.net, p.pos, p.face)
    }
    for (i, (o, peak)) in site.outputs.iter().zip(build.peaks).enumerate() {
        println!(
            "O{} = {} at {:?} facing {:?}, strength {} peak, {peak} peak game ticks (simulated).",
            i + 1,
            o.net,
            o.pos,
            o.face,
            o.target(&signals).iter().max().unwrap()
        )
    }
    let rows = signals[&site.outputs[0].net].len();
    println!(
        "Verified {rows} states and {} ordered transitions in each of two simulated update orders per slice.",
        rows * rows
    );
    if site.copies > 1 {
        println!(
            "Verified slice isolation at offset {:?}. Port coordinates refer to the first slice.",
            site.delta
        )
    }
    if let Some(file) = export.svg {
        let names = build
            .layout
            .pads()
            .iter()
            .map(|&p| {
                site.outputs
                    .iter()
                    .find(|o| (0..site.copies).any(|k| site.shift(o.pos, k) == p))
                    .unwrap()
                    .net
                    .clone()
            })
            .collect::<Vec<_>>();
        let svg = plan::site_svg(&build.layout, build.depth, &names, size, &build.keep);
        fs::write(&file, svg).map_err(|e| format!("{file}: {e}"))?;
        println!("Saved {file}.");
    }
    if let Some(file) = export.nbt {
        let nbt = nbt::encode(&grid, Pos(0, 0, 0), size, |p| !build.keep.contains(&p))?;
        fs::write(&file, nbt.data).map_err(|e| format!("{file}: {e}"))?;
        println!("Saved {file}.");
    }
    if let Some(file) = export.litematic {
        let data = nbt::litematic_box(&grid, Pos(0, 0, 0), size, |p| !build.keep.contains(&p))?;
        fs::write(&file, data).map_err(|e| format!("{file}: {e}"))?;
        println!("Saved {file}.");
    }
    if let Some(file) = export.schem {
        let data = nbt::schem_box(&grid, Pos(0, 0, 0), size, |p| !build.keep.contains(&p))?;
        fs::write(&file, data).map_err(|e| format!("{file}: {e}"))?;
        println!("Saved {file}.");
    }
    Ok(())
}
