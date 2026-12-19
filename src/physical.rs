//! Compile local Java redstone rules into passive paths and timed devices.
//! Geometry is resolved once, outside the bit-parallel simulation loop.
use crate::{
    circuit::{A, B, C, FULL, INPUTS, Mode},
    grid::{Arm, DIRS, Grid},
    layout::{
        Block::{self, *},
        Dir, Layout, Pos,
    },
    search::Signal,
    settled::driver,
};
use std::collections::VecDeque;

struct Dust {
    id: usize,
    // At most one path per driver, with the smallest number of dust hops.
    paths: Vec<(usize, u8)>,
}

impl Dust {
    fn update<const W: usize>(&self, vals: &mut [Signal<W>]) {
        vals[self.id] = self
            .paths
            .iter()
            .map(|&(i, loss)| {
                if loss == 0 {
                    vals[i]
                } else {
                    vals[i].apply(&Signal::constant(loss), Mode::Sub)
                }
            })
            .reduce(|a, b| a.max(&b))
            .unwrap_or_default();
    }
}

struct Device {
    fanout: Vec<usize>,
    id: usize,
    block: Block,
    rear: Vec<usize>,
    through: Option<usize>,
    side: Vec<usize>,
}

impl Device {
    fn inputs(&self) -> impl Iterator<Item = usize> + '_ {
        self.rear
            .iter()
            .chain(&self.side)
            .chain(&self.through)
            .copied()
    }

    pub fn eval<const W: usize>(&self, vals: &[Signal<W>]) -> Signal<W> {
        let read = |ids: &[usize]| {
            ids.iter()
                .map(|&i| vals[i])
                .reduce(|v, x| v.max(&x))
                .unwrap_or_default()
        };
        let mut rear = read(&self.rear);
        let mode = match self.block {
            Torch => return rear.torch(),
            Repeater(_) => return rear.boost(),
            Comparator(_, mode) => mode,
            _ => unreachable!(),
        };
        if let Some(k) = self.through {
            // A container beyond stone overrides rear power below 15 only.
            let below_full = rear.diff_mask(&Signal::constant(15));
            rear = vals[k].select(&rear, &below_full);
        }
        rear.apply(&read(&self.side), mode)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Priority {
    DirectRepeater,
    FallingRepeater,
    High,
    Normal,
}

struct Event {
    device: usize,
    priority: Priority,
    input: usize,
    level: usize,
}

pub(crate) struct Compiled {
    pub grid: Grid,
    pub pads: Vec<usize>,
    dust: Vec<Dust>,
    devices: Vec<Device>,
    events: Vec<Event>,
    pub levels: Vec<Vec<usize>>,
}

#[derive(Default)]
struct Links {
    strong: Vec<usize>,
    weak: Vec<usize>,
    hops: Vec<usize>,
}

fn analog(b: Block) -> bool {
    matches!(b, Source(_) | FullBarrel) && b != Source(FULL)
}

fn connections(grid: &Grid) -> Result<Vec<Links>, String> {
    let mut links: Vec<Links> = grid.cells.iter().map(|_| Links::default()).collect();
    // A diode strongly powers the full block it points into. Weakly powered
    // stone can feed a diode, but must never regenerate a dust run.
    for (i, &(p, b)) in grid.cells.iter().enumerate() {
        if let InputWire(_) = b {
            links[i].strong.push(i);
        }
        // A standing torch strongly powers only the block above it.
        let output = match b {
            Comparator(d, _) | Repeater(d) => Some(p.step(d.opposite())),
            Torch => Some(p.above()),
            _ => None,
        };
        if let Some(j) = output.and_then(|q| grid.id(q)) {
            let target = grid.cells[j].1;
            if matches!(target, InputWire(_)) {
                return Err("input block backfed by internal driver".into());
            }
            if target.conductive() {
                links[j].strong.push(i);
            }
        }
        if !b.dust() {
            continue;
        }
        if let Some(j) = grid.id(p.below())
            && grid.cells[j].1.conductive()
        {
            links[j].weak.push(i);
        }
        for (d, arm) in DIRS.into_iter().zip(grid.arms(p)) {
            let q = p.step(d);
            if arm != Arm::None
                && let Some(j) = grid.id(q)
                && grid.cells[j].1.conductive()
            {
                links[j].weak.push(i);
            }
        }
    }
    for (i, &(p, b)) in grid.cells.iter().enumerate() {
        if !b.dust() {
            continue;
        }
        // Dust checks all six neighbors for block power. Only horizontal
        // neighbors can be diodes, and only dust-to-dust steps lose strength.
        let mut add = |q, direction: Option<Dir>| {
            if let Some(j) = grid.id(q) {
                let other = grid.cells[j].1;
                if matches!(other, Source(FULL) | Torch)
                    || direction.is_some_and(|d| driver(other, d))
                {
                    links[i].strong.push(j);
                } else if other.conductive() {
                    let sources = links[j].strong.clone();
                    links[i].strong.extend(sources);
                }
            }
        };
        add(p.above(), None);
        add(p.below(), None);
        for d in DIRS {
            add(p.step(d), Some(d));
        }
        for d in DIRS {
            let q = p.step(d);
            let diagonal = if !grid.solid(q) {
                Some(q.below())
            } else if !grid.solid(p.above()) {
                Some(q.above())
            } else {
                None
            };
            for r in [Some(q), diagonal].into_iter().flatten() {
                if let Some(j) = grid.id(r)
                    && grid.cells[j].1.dust()
                {
                    links[i].hops.push(j);
                }
            }
        }
        if links[i]
            .strong
            .iter()
            .any(|&j| matches!(grid.cells[j].1, InputWire(_)))
            && (links[i].strong.len() > 1 || !links[i].hops.is_empty())
        {
            return Err("input wire merged with another driver".into());
        }
    }
    Ok(links)
}

fn compile_device(grid: &Grid, links: &[Links], id: usize) -> Result<Device, String> {
    let (p, block) = grid.cells[id];
    let mut device = Device {
        fanout: vec![],
        id,
        block,
        rear: vec![],
        side: vec![],
        through: None,
    };
    let (d, mode) = match block {
        Torch => {
            // Read support power, never its analog container contents.
            let j = grid.id(p.below()).ok_or("missing torch support")?;
            if grid.cells[j].1 == Source(FULL) {
                device.rear.push(j);
            } else {
                device.rear.extend(&links[j].strong);
                device.rear.extend(&links[j].weak);
            }
            return Ok(device);
        }
        Comparator(d, mode) => (d, Some(mode)),
        Repeater(d) => (d, None),
        _ => unreachable!(),
    };
    let q = p.step(d);
    if let Some(j) = grid.id(q) {
        let b = grid.cells[j].1;
        if b.dust()
            || driver(b, d)
            || matches!(b, Source(FULL) | Torch)
            || (mode.is_some() && analog(b))
        {
            device.rear.push(j);
        } else if b.conductive() {
            device.rear.extend(&links[j].strong);
            device.rear.extend(&links[j].weak);
            if mode.is_some() {
                device.through = grid.id(q.step(d)).filter(|&k| analog(grid.cells[k].1));
            }
        }
    }
    for s in d.sides() {
        let Some(j) = grid.id(p.step(s)) else {
            continue;
        };
        let b = grid.cells[j].1;
        if mode.is_none() && driver(b, s) {
            return Err("repeater locking requires a stateful circuit".into());
        }
        if mode.is_some() && (driver(b, s) || b.dust() || b == Source(FULL)) {
            device.side.push(j);
        }
    }
    Ok(device)
}

impl Compiled {
    /// Keep vanilla priority classes and external input order, but let
    /// downstream diodes win remaining ties instead of upstream diodes.
    pub(crate) fn reverse_depth_ties(&mut self) {
        self.events
            .sort_by_key(|e| (e.priority, e.input, std::cmp::Reverse(e.level)));
    }

    pub fn build(board: &Layout, expected_pads: usize) -> Result<Self, String> {
        let grid = Grid::new(board)?;
        let links = connections(&grid)?;
        let mut pads = vec![];
        let mut devices = vec![];
        let mut dust = vec![];
        let mut seen = vec![usize::MAX; grid.cells.len()];
        let mut queue = VecDeque::new();
        for (i, &(_, b)) in grid.cells.iter().enumerate() {
            match b {
                Comparator(..) | Repeater(_) | Torch => {
                    devices.push(compile_device(&grid, &links, i)?)
                }
                Wire | Pad => {
                    if b == Pad {
                        pads.push(i);
                    }
                    // Reverse BFS also handles passive cycles and converging
                    // paths. No stale charge survives on a disconnected loop.
                    let mut paths = Vec::new();
                    queue.push_back((i, 0));
                    seen[i] = i;
                    while let Some((j, loss)) = queue.pop_front() {
                        for &k in &links[j].strong {
                            if seen[k] != i {
                                seen[k] = i;
                                paths.push((k, loss));
                            }
                        }
                        if loss < 14 {
                            for &k in &links[j].hops {
                                if seen[k] != i {
                                    seen[k] = i;
                                    queue.push_back((k, loss + 1));
                                }
                            }
                        }
                    }
                    dust.push(Dust { id: i, paths });
                }
                _ => (),
            }
        }
        pads.sort_by_key(|&i| grid.cells[i].0.scan_order());
        if pads.len() != expected_pads || pads.is_empty() {
            return Err("wrong number of output pads".into());
        }
        // A wire's level is the latest device that can reach it. Each round
        // must resolve at least one device or there is active feedback.
        let mut ready = vec![true; grid.cells.len()];
        let mut device_at = vec![None; grid.cells.len()];
        for (j, d) in devices.iter().enumerate() {
            ready[d.id] = false;
            device_at[d.id] = Some(j);
        }
        // All passive paths are flattened. A firing only needs to refresh
        // dust reachable from this driver, even on a large multilayer board.
        for (w, wire) in dust.iter().enumerate() {
            for &(source, _) in &wire.paths {
                if let Some(j) = device_at[source] {
                    devices[j].fanout.push(w);
                }
            }
        }
        let mut levels = Vec::new();
        let mut remaining = devices.len();
        while remaining != 0 {
            for w in &dust {
                ready[w.id] = w.paths.iter().all(|&(i, _)| ready[i]);
            }
            let level: Vec<_> = devices
                .iter()
                .enumerate()
                .filter_map(|(j, d)| (!ready[d.id] && d.inputs().all(|i| ready[i])).then_some(j))
                .collect();
            if level.is_empty() {
                return Err("feedback through a device".into());
            }
            for &j in &level {
                ready[devices[j].id] = true;
            }
            remaining -= level.len();
            levels.push(level);
        }
        // Comparator ticks feeding another diode get HIGH priority.
        // Ties initially follow the testbench's barrel updates (A, B, C).
        // Use topological order as a deterministic tie break for later cascades.
        // Preserve the external drive order through passive dust paths,
        // including dust that weakly powers the rear through stone.
        let mut input_order: Vec<_> = grid
            .cells
            .iter()
            .map(|&(_, b)| match b {
                Source(k @ (A | B | C)) | InputWire(k) => k,
                _ => INPUTS,
            })
            .collect();
        for w in &dust {
            input_order[w.id] = w
                .paths
                .iter()
                .map(|&(i, _)| input_order[i])
                .min()
                .unwrap_or(INPUTS);
        }
        let mut events = Vec::new();
        for (level, group) in levels.iter().enumerate() {
            for &j in group {
                let dev = &devices[j];
                let (p, b) = grid.cells[dev.id];
                let direct = |d: Dir| {
                    let out = d.opposite();
                    matches!(grid.at(p.step(out)), Some(Comparator(f, _) | Repeater(f)) if f != out)
                };
                let input = dev.inputs().map(|i| input_order[i]).min().unwrap_or(INPUTS);
                let mut push = |priority| {
                    events.push(Event {
                        device: j,
                        priority,
                        input,
                        level,
                    })
                };
                match b {
                    Repeater(d) if direct(d) => push(Priority::DirectRepeater),
                    Repeater(_) => {
                        push(Priority::FallingRepeater);
                        push(Priority::High);
                    }
                    Comparator(d, _) if direct(d) => push(Priority::High),
                    Comparator(..) | Torch => push(Priority::Normal),
                    _ => unreachable!(),
                }
            }
        }
        events.sort_by_key(|e| (e.priority, e.input, e.level));
        Ok(Self {
            events,
            grid,
            pads,
            dust,
            devices,
            levels,
        })
    }

    fn init<const W: usize>(&self, input: impl Fn(Pos, usize) -> Signal<W>) -> Vec<Signal<W>> {
        self.grid
            .cells
            .iter()
            .map(|&(p, b)| match b {
                Source(id) | InputWire(id) => input(p, id),
                FullBarrel => input(p, FULL),
                _ => Signal::default(),
            })
            .collect()
    }

    pub fn settled<const W: usize>(&self, inputs: &[Signal<W>; INPUTS]) -> Vec<Signal<W>> {
        self.settled_by(|_, id| inputs[id])
    }

    pub fn settled_by<const W: usize>(
        &self,
        input: impl Fn(Pos, usize) -> Signal<W>,
    ) -> Vec<Signal<W>> {
        let mut vals = self.init(input);
        for w in &self.dust {
            w.update(&mut vals);
        }
        for level in &self.levels {
            for &j in level {
                let d = &self.devices[j];
                vals[d.id] = d.eval(&vals);
                for &w in &d.fanout {
                    self.dust[w].update(&mut vals);
                }
            }
        }
        vals
    }

    /// Simulate 512 independent transitions from previously settled states.
    /// The callback sees tick zero and each subsequent two-game-tick update.
    /// Return false to abandon a timing run that cannot improve the incumbent.
    pub fn simulate<const W: usize>(
        &self,
        settled: &[Signal<W>],
        prev: &[usize; 512],
        inputs: &[Signal<8>; INPUTS],
        mut sample: impl FnMut(&[Signal<8>]) -> bool,
    ) -> bool {
        let mut vals = self.init(|_, id| inputs[id]);
        for d in &self.devices {
            vals[d.id] = settled[d.id].permute(prev);
        }
        for w in &self.dust {
            w.update(&mut vals);
        }
        if !sample(&vals) {
            return false;
        }
        let mut scheduled = vec![[0u64; 8]; self.devices.len()];
        for _ in 0..self.levels.len() {
            let mut active = false;
            for (d, m) in self.devices.iter().zip(&mut scheduled) {
                *m = d.eval(&vals).diff_mask(&vals[d.id]);
                active |= *m != [0; 8];
            }
            if !active {
                break;
            }
            for event in &self.events {
                let j = event.device;
                let d = &self.devices[j];
                let mut mask = scheduled[j];
                if mask == [0; 8] {
                    continue;
                }
                if event.priority == Priority::FallingRepeater {
                    for (word, powered) in mask.iter_mut().zip(vals[d.id].0[0]) {
                        *word &= powered;
                    }
                    if mask == [0; 8] {
                        continue;
                    }
                    for (pending, fired) in scheduled[j].iter_mut().zip(mask) {
                        *pending &= !fired;
                    }
                }
                // Comparators and torches re-read at firing. A scheduled minimum-delay
                // repeater still emits a pulse if its rear has just fallen.
                let mut new = d.eval(&vals);
                if matches!(d.block, Repeater(_)) {
                    new = new.max(&Signal::constant(15).apply(&vals[d.id], Mode::Sub));
                }
                vals[d.id] = new.select(&vals[d.id], &mask);
                for &w in &d.fanout {
                    self.dust[w].update(&mut vals);
                }
            }
            if !sample(&vals) {
                return false;
            }
        }
        true
    }
}

/// Verify exact per-slice physical isomorphism between a single slice (`single`)
/// and a multi-slice tiled assembly (`tiled`) shifted by `delta` per slice.
/// `owners` maps each index in `tiled.cells` to its slice index (`0..copies`).
/// When `carry_handoff` is `Some((rep_local, cin_local))`, slice `s - 1`'s
/// carry-out repeater at `rep_local + (s - 1) * delta` substitutes for slice `s`'s
/// `InputWire(C)` at `cin_local + s * delta`. Every other link, dust arm, and
/// device input must match `single` identically with zero cross-slice coupling.
pub fn check_slice_isolation(
    single: &Grid,
    tiled: &Grid,
    owners: &[usize],
    delta: Pos,
    carry_handoff: Option<(Pos, Pos)>,
) -> Result<(), String> {
    let s_links = connections(single)?;
    let t_links = connections(tiled)?;
    let shift = |p: Pos, k: usize| {
        Pos(
            p.0 + k as i32 * delta.0,
            p.1 + k as i32 * delta.1,
            p.2 + k as i32 * delta.2,
        )
    };
    let unshift = |p: Pos, k: usize| {
        Pos(
            p.0 - k as i32 * delta.0,
            p.1 - k as i32 * delta.1,
            p.2 - k as i32 * delta.2,
        )
    };
    let map_sources = |ids: &[usize], slice: usize| -> Result<Vec<Pos>, String> {
        let mut out = Vec::with_capacity(ids.len());
        for &j in ids {
            let q = tiled.cells[j].0;
            let q_owner = owners[j];
            if q_owner == slice {
                out.push(unshift(q, slice));
            } else if let Some((rep_local, cin_local)) = carry_handoff
                && slice > 0
                && q_owner == slice - 1
                && q == shift(rep_local, slice - 1)
            {
                out.push(cin_local);
            } else {
                return Err("cross-slice redstone coupling".into());
            }
        }
        out.sort_by_key(|p| (p.0, p.1, p.2));
        Ok(out)
    };
    let single_sources = |ids: &[usize]| -> Vec<Pos> {
        let mut out: Vec<Pos> = ids.iter().map(|&j| single.cells[j].0).collect();
        out.sort_by_key(|p| (p.0, p.1, p.2));
        out
    };
    for (ti, &(p, b)) in tiled.cells.iter().enumerate() {
        let slice = owners[ti];
        let p_local = unshift(p, slice);
        let si = single
            .id(p_local)
            .ok_or_else(|| "tiled cell missing from single slice".to_owned())?;
        if map_sources(&t_links[ti].strong, slice)? != single_sources(&s_links[si].strong)
            || map_sources(&t_links[ti].weak, slice)? != single_sources(&s_links[si].weak)
            || map_sources(&t_links[ti].hops, slice)? != single_sources(&s_links[si].hops)
        {
            return Err("cross-slice redstone coupling".into());
        }
        if b.dust() && tiled.arms(p) != single.arms(p_local) {
            return Err("adjacent slice reshapes dust arms".into());
        }
        if matches!(b, Comparator(..) | Repeater(_) | Torch) {
            let s_dev = compile_device(single, &s_links, si)?;
            let t_dev = compile_device(tiled, &t_links, ti)?;
            if map_sources(&t_dev.rear, slice)? != single_sources(&s_dev.rear)
                || map_sources(&t_dev.side, slice)? != single_sources(&s_dev.side)
                || map_sources(t_dev.through.as_slice(), slice)?
                    != single_sources(s_dev.through.as_slice())
            {
                return Err("cross-slice device input".into());
            }
        }
    }
    Ok(())
}
