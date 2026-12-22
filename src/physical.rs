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

mod analyze;
pub(crate) mod rewrite;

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
    priority: Priority,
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
            Torch | WallTorch(_) => return rear.torch(),
            Repeater(..) => return rear.boost(),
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

type Mask = [u64; 8];

#[derive(Clone, Copy)]
enum Update {
    Dust(usize),
    Check(usize),
}

fn neighbor_order(origin: Pos, Pos(x, y, z): Pos) -> (u32, u8, i32, i32, i32) {
    // At distance one: west, east, down, up, north, south.
    let distance = x.abs_diff(origin.0) + y.abs_diff(origin.1) + z.abs_diff(origin.2);
    let axis = if x != origin.0 {
        0
    } else if y != origin.1 {
        1
    } else {
        2
    };
    (distance, axis, x, y, z)
}

#[derive(Default)]
struct Queue {
    // FIFO within each priority. A device can have different queue
    // positions across the 512 lanes, even in a single two-tick step.
    groups: [Vec<(usize, Mask)>; 4],
}

impl Queue {
    fn push(&mut self, priority: Priority, device: usize, mask: Mask) {
        if mask != [0; 8] {
            self.groups[priority as usize].push((device, mask));
        }
    }
}

pub struct Compiled {
    pub grid: Grid,
    pub pads: Vec<usize>,
    dust: Vec<Dust>,
    devices: Vec<Device>,
    fanout: Vec<Vec<Update>>,
    sources: Vec<(usize, usize)>,
    pub levels: Vec<Vec<usize>>,
}

#[derive(Default)]
struct Links {
    strong: Vec<usize>,
    weak: Vec<usize>,
    hops: Vec<usize>,
}

fn analog(b: Block) -> bool {
    matches!(b, Source(_) | Barrel(_) | Furnace(_) | Lectern(_) | Cake(_)) && b != Source(FULL)
}

fn connections(grid: &Grid) -> Result<Vec<Links>, String> {
    let mut links: Vec<Links> = grid.cells.iter().map(|_| Links::default()).collect();
    // A diode strongly powers the full block it points into. Weakly powered
    // stone can feed a diode, but must never regenerate a dust run.
    for (i, &(p, b)) in grid.cells.iter().enumerate() {
        if let InputWire(_) = b {
            links[i].strong.push(i);
        }
        // A torch strongly powers only the block above it.
        let output = match b {
            Comparator(d, _) | Repeater(d, _) => Some(p.step(d.opposite())),
            Torch | WallTorch(_) => Some(p.above()),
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
                if matches!(other, Source(FULL) | Torch | WallTorch(_))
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
        priority: match block {
            Comparator(d, _) | Repeater(d, _) => {
                let out = d.opposite();
                let direct = matches!(grid.at(p.step(out)), Some(Comparator(f, _) | Repeater(f, _)) if f != out);
                match (block, direct) {
                    (Repeater(..), true) => Priority::DirectRepeater,
                    (Repeater(..), false) | (_, true) => Priority::High,
                    _ => Priority::Normal,
                }
            }
            _ => Priority::Normal,
        },
        id,
        block,
        rear: vec![],
        side: vec![],
        through: None,
    };
    let (d, mode) = match block {
        Torch | WallTorch(_) => {
            // Read support power, never its analog container contents.
            let j = grid
                .id(if let WallTorch(dir) = block {
                    p.step(dir)
                } else {
                    p.below()
                })
                .ok_or("missing torch support")?;
            if grid.cells[j].1 == Source(FULL) {
                device.rear.push(j);
            } else {
                device.rear.extend(&links[j].strong);
                device.rear.extend(&links[j].weak);
            }
            return Ok(device);
        }
        Comparator(d, mode) => (d, Some(mode)),
        Repeater(d, _) => (d, None),
        _ => unreachable!(),
    };
    let q = p.step(d);
    if let Some(j) = grid.id(q) {
        let b = grid.cells[j].1;
        if b.dust()
            || driver(b, d)
            || matches!(b, Source(FULL) | Torch | WallTorch(_))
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

fn compile_fanout(
    grid: &Grid,
    dust: &[Dust],
    devices: &[Device],
    levels: &[Vec<usize>],
) -> Vec<Vec<Update>> {
    // A notification follows passive paths, including weak power
    // through stone. Deduplicate consumers reached by multiple paths.
    let mut fanout = vec![vec![]; grid.cells.len()];
    for (w, wire) in dust.iter().enumerate() {
        for &(source, _) in &wire.paths {
            fanout[source].push(Update::Dust(w));
        }
    }
    for &j in levels.iter().flatten() {
        for i in devices[j].inputs() {
            if !matches!(fanout[i].last(), Some(Update::Check(k)) if *k == j) {
                fanout[i].push(Update::Check(j));
            }
        }
    }
    for (i, &(p, block)) in grid.cells.iter().enumerate() {
        if fanout[i].is_empty() || block.dust() {
            continue;
        }
        let origin = match block {
            Comparator(d, _) | Repeater(d, _) => p.step(d.opposite()),
            Torch | WallTorch(_) => p.above(),
            _ => p,
        };
        let mut updates = std::mem::take(&mut fanout[i]);
        updates.sort_by_key(|&u| {
            let id = match u {
                Update::Dust(w) => dust[w].id,
                Update::Check(j) => devices[j].id,
            };
            neighbor_order(origin, grid.cells[id].0)
        });
        // A wire notifies around itself and its six neighbors in
        // Java HashSet order. A return visit to the powered block
        // can refresh its other branches before the wire's readers.
        // Approximate the usual bucket order without world coordinates
        // (BlockPos hash increments by 1, -1, 1 modulo 16 along X,Y,Z).
        let mut deferred = vec![];
        let mut ordered = Vec::with_capacity(updates.len());
        for update in updates {
            ordered.push(update);
            if let Update::Dust(w) = update {
                let id = dust[w].id;
                let Pos(x, y, z) = grid.cells[id].0;
                let delta = x - origin.0 - (y - origin.1) + z - origin.2;
                if delta > 0 && neighbor_order(origin, grid.cells[id].0).0 == 1 {
                    deferred.extend_from_slice(&fanout[id]);
                } else {
                    ordered.extend_from_slice(&fanout[id]);
                }
            }
        }
        ordered.extend(deferred);
        fanout[i] = ordered;
    }
    fanout
}

impl Compiled {
    /// Try the opposite tie break when one change wakes several devices.
    pub fn reverse_ties(&mut self) {
        for out in &mut self.fanout {
            // Keep each dust refresh ahead of its consumers.
            for checks in out.split_mut(|u| matches!(u, Update::Dust(_))) {
                checks.reverse();
            }
        }
    }

    pub fn build(board: &Layout, expected_pads: usize) -> Result<Self, String> {
        Self::from_grid(Grid::new(board)?, expected_pads)
    }

    pub fn from_grid(grid: Grid, expected_pads: usize) -> Result<Self, String> {
        Self::compile(grid, Some(expected_pads))
    }

    /// Compile an unfinished board that has no pads yet.
    pub(crate) fn partial(grid: Grid) -> Result<Self, String> {
        Self::compile(grid, None)
    }

    fn compile(grid: Grid, expected_pads: Option<usize>) -> Result<Self, String> {
        if grid.cells.iter().any(|&(_, b)| b.sequential()) {
            return Err("temporal primitive requires a sequence test".into());
        }
        let links = connections(&grid)?;
        let mut pads = vec![];
        let mut devices = vec![];
        let mut dust = vec![];
        let mut seen = vec![usize::MAX; grid.cells.len()];
        let mut queue = VecDeque::new();
        for (i, &(_, b)) in grid.cells.iter().enumerate() {
            match b {
                Comparator(..) | Repeater(..) | Torch | WallTorch(_) => {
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
        if expected_pads.is_some_and(|n| pads.len() != n || pads.is_empty()) {
            return Err("wrong number of output pads".into());
        }
        // A wire's level is the latest device that can reach it. Each round
        // must resolve at least one device or there is active feedback.
        let mut ready = vec![true; grid.cells.len()];
        for d in &devices {
            ready[d.id] = false;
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
        let fanout = compile_fanout(&grid, &dust, &devices, &levels);
        let mut sources: Vec<_> = grid
            .cells
            .iter()
            .enumerate()
            .filter_map(|(i, &(_, b))| match b {
                Source(k @ (A | B | C)) | InputWire(k) => Some((k, i)),
                _ => None,
            })
            .collect();
        sources.sort_by_key(|&(k, _)| k);
        Ok(Self {
            sources,
            fanout,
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
                Barrel(level) | Furnace(level) | Lectern(level) | Cake(level) => {
                    Signal::constant(level)
                }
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
                for &u in &self.fanout[d.id] {
                    if let Update::Dust(w) = u {
                        self.dust[w].update(&mut vals);
                    }
                }
            }
        }
        vals
    }

    fn notify(
        &self,
        source: usize,
        vals: &mut [Signal<8>],
        pending: &mut [Mask],
        wheel: &mut [Queue; 4],
    ) {
        for &u in &self.fanout[source] {
            let j = match u {
                Update::Dust(w) => {
                    self.dust[w].update(vals);
                    continue;
                }
                Update::Check(j) => j,
            };
            let d = &self.devices[j];
            let next = &mut wheel[d.block.delay() - 1];
            let mut mask = d.eval(vals).diff_mask(&vals[d.id]);
            // Vanilla ignores another request while this diode is due
            // this tick or already scheduled for a later step.
            for (bits, busy) in mask.iter_mut().zip(&mut pending[j]) {
                *bits &= !*busy;
                *busy |= *bits;
            }
            if matches!(d.block, Repeater(..)) && d.priority == Priority::High {
                let fall = std::array::from_fn(|w| mask[w] & vals[d.id].0[0][w]);
                next.push(Priority::FallingRepeater, j, fall);
                for (bits, falling) in mask.iter_mut().zip(fall) {
                    *bits &= !falling;
                }
            }
            next.push(d.priority, j, mask);
        }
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
        for &(_, i) in &self.sources {
            vals[i] = settled[i].permute(prev);
        }
        for d in &self.devices {
            vals[d.id] = settled[d.id].permute(prev);
        }
        for w in &self.dust {
            w.update(&mut vals);
        }
        let mut pending = vec![[0; 8]; self.devices.len()];
        let mut now = Queue::default();
        let mut wheel: [Queue; 4] = Default::default();
        for &(k, i) in &self.sources {
            vals[i] = inputs[k];
            self.notify(i, &mut vals, &mut pending, &mut wheel);
        }
        if !sample(&vals) {
            return false;
        }
        // A redstone tick is two game ticks. Preserve empty frames while
        // a delayed repeater is pending, including stretched pulses.
        while wheel
            .iter()
            .any(|slot| slot.groups.iter().any(|g| !g.is_empty()))
        {
            std::mem::swap(&mut now, &mut wheel[0]);
            wheel.rotate_left(1);
            for (j, mask) in now.groups.iter_mut().flat_map(|group| group.drain(..)) {
                let d = &self.devices[j];
                for (busy, fired) in pending[j].iter_mut().zip(mask) {
                    *busy &= !fired;
                }
                // Re-read at firing, even if a later change cancelled the
                // original mismatch. Repeaters stretch short rising pulses.
                let mut new = d.eval(&vals);
                if matches!(d.block, Repeater(..)) {
                    let pulse =
                        std::array::from_fn(|w| mask[w] & !vals[d.id].0[0][w] & !new.0[0][w]);
                    wheel[d.block.delay() - 1].push(Priority::FallingRepeater, j, pulse);
                    for (busy, bits) in pending[j].iter_mut().zip(pulse) {
                        *busy |= bits;
                    }
                    new = new.max(&vals[d.id].torch());
                }
                let value = new.select(&vals[d.id], &mask);
                if value != vals[d.id] {
                    vals[d.id] = value;
                    self.notify(d.id, &mut vals, &mut pending, &mut wheel);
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
        if matches!(b, Comparator(..) | Repeater(..) | Torch | WallTorch(_)) {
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
