//! Place larger circuits by simulated annealing. The exact routers enumerate
//! every layout of a small graph. Beyond roughly eight devices, move whole
//! gates instead and reroute all nets each time. Missing connections only
//! cost points, so a crowded board can untangle itself.
use crate::{
    circuit::{D, FULL, INPUTS, Id, Mode, ONE, PORTS, ZERO},
    design::{Cell, Constraints, Design, InputMode, Output, RankMode, Score},
    grid::{DIRS, Grid},
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Footprint, Layout, Pos,
    },
    physical::Compiled,
    search::Signal,
    settled::{driver, inputs_for, rank_layout},
};
use std::{cmp::Reverse, collections::BinaryHeap};

mod path;
use path::{Goal, Path, Tap, Wave};

const LENGTH: i32 = 30;
pub const HEIGHT: i32 = 7;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Compare(Mode),
    Repeat,
    Invert,
    // Dust joining several isolated drivers, optionally exposed as a pad.
    Join(Option<usize>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Source {
    Net(usize),
    Level(u8),
}

#[derive(Clone, Copy, Debug)]
struct Pin {
    source: Source,
    // Bit n accepts n steps of dust attenuation without changing the gate.
    losses: u16,
    // Repeaters can restore this net after a long run.
    binary: bool,
}

struct Gate {
    kind: Kind,
    pins: Vec<Pin>,
    net: usize,
    // Longest chain of devices from this gate to a pad.
    tail: u32,
}

struct Net<const W: usize> {
    value: Signal<W>,
    binary: bool,
}

/// Physical gates in topological order. Readers, buffers and dust losses
/// disappear here because the router adds only the ones it needs.
struct Netlist<const W: usize> {
    nets: Vec<Net<W>>,
    gates: Vec<Gate>,
    inputs: Vec<(Id, usize)>,
}

fn evaluate<const W: usize>(kind: Kind, pins: &[Signal<W>]) -> Signal<W> {
    let max = |v: &[Signal<W>]| v.iter().fold(Signal::default(), |a: Signal<W>, b| a.max(b));
    match kind {
        Kind::Compare(mode) => pins[0].apply(&max(&pins[1..]), mode),
        Kind::Repeat => pins[0].boost(),
        Kind::Invert => pins[0].torch(),
        Kind::Join(_) => max(pins),
    }
}

impl<const W: usize> Netlist<W> {
    fn new(cells: &[Cell], pads: &[Output]) -> Option<Self> {
        let base = inputs_for::<W>();
        let constants: [Signal<W>; 16] = std::array::from_fn(|n| Signal::constant(n as u8));
        let mut values = base.to_vec();
        for c in cells {
            values.push(c.eval(&values, &constants));
        }
        // Each logical id is a net or constant after dropping passive cells.
        let mut list = Self {
            nets: vec![],
            gates: vec![],
            inputs: vec![],
        };
        let mut place = vec![Source::Level(0); values.len()];
        place[FULL] = Source::Level(15);
        place[ONE] = Source::Level(1);
        place[ZERO] = Source::Level(0);
        let used = |id: Id| {
            cells
                .iter()
                .filter(|c| !matches!(c, Cell::Level(_)))
                .any(|c| {
                    let (r, s, t) = c.inputs();
                    r == id || s == Some(id) || t == Some(id)
                })
                || pads.iter().any(|p| p.driver == id || p.merge == Some(id))
        };
        for id in PORTS {
            if used(id) {
                place[id] = Source::Net(list.net(base[id]));
                list.inputs.push((id, list.nets.len() - 1));
            }
        }
        for (i, &c) in cells.iter().enumerate() {
            let id = INPUTS + i;
            let (r, s, t) = c.inputs();
            let (kind, ids) = match c {
                Cell::Level(n) => {
                    place[id] = Source::Level(n);
                    continue;
                }
                Cell::Read(r) | Cell::Buffer(r, _) | Cell::Loss(r, _) => {
                    place[id] = place[r];
                    continue;
                }
                Cell::Torch(ZERO) => {
                    place[id] = Source::Level(15);
                    continue;
                }
                Cell::Torch(_) => (Kind::Invert, vec![r]),
                Cell::Boost(_) => (Kind::Repeat, vec![r]),
                Cell::Merge(..) => (Kind::Join(None), vec![r, s?]),
                Cell::Logic(g) => (Kind::Compare(g.mode), vec![r, s?]),
                Cell::Dual(g, _) => (Kind::Compare(g.mode), vec![r, s?, t?]),
            };
            let net = list.gate(kind, &ids, &values, &place, values[id])?;
            place[id] = Source::Net(net);
        }
        for (i, pad) in pads.iter().enumerate() {
            let ids: Vec<_> = Some(pad.driver).into_iter().chain(pad.merge).collect();
            let mut value = ids
                .iter()
                .fold(Signal::default(), |v: Signal<W>, &id| v.max(&values[id]));
            value = value.apply(&constants[pad.loss as usize], Mode::Sub);
            list.gate(Kind::Join(Some(i)), &ids, &values, &place, value)?;
        }
        list.expose();
        list.prune();
        Some(list)
    }

    fn net(&mut self, value: Signal<W>) -> usize {
        self.nets.push(Net {
            value,
            binary: value == value.boost(),
        });
        self.nets.len() - 1
    }

    fn gate(
        &mut self,
        kind: Kind,
        ids: &[Id],
        values: &[Signal<W>],
        place: &[Source],
        target: Signal<W>,
    ) -> Option<usize> {
        let nominal: Vec<_> = ids.iter().map(|&id| values[id]).collect();
        let mut pins = vec![];
        for (k, &id) in ids.iter().enumerate() {
            let raw = match place[id] {
                Source::Net(n) => self.nets[n].value,
                Source::Level(v) => Signal::constant(v),
            };
            let mut losses = 0;
            for loss in 0..15u8 {
                let mut trial = nominal.clone();
                trial[k] = raw.apply(&Signal::constant(loss), Mode::Sub);
                if evaluate(kind, &trial) == target {
                    losses |= 1 << loss;
                }
            }
            // Pads carry their own attenuation on top of a shared driver.
            if losses == 0 {
                return None;
            }
            // A port tied to zero can stay empty, except behind a comparator.
            if place[id] == Source::Level(0) && k > 0 {
                continue;
            }
            let binary = matches!(place[id], Source::Net(n) if self.nets[n].binary);
            pins.push(Pin {
                source: place[id],
                losses,
                binary,
            });
        }
        let net = self.net(target);
        self.gates.push(Gate {
            kind,
            pins,
            net,
            tail: 0,
        });
        Some(net)
    }

    // An output that only repeats a dust junction can be read there.
    fn expose(&mut self) {
        for i in 0..self.gates.len() {
            if let (Kind::Join(Some(pad)), [pin]) = (self.gates[i].kind, &self.gates[i].pins[..])
                && let Source::Net(n) = pin.source
                && pin.losses & 1 != 0
                && let Some(g) = self
                    .gates
                    .iter_mut()
                    .find(|g| g.net == n && g.kind == Kind::Join(None))
            {
                g.kind = Kind::Join(Some(pad));
                self.gates[i].pins.clear();
            }
        }
        self.gates.retain(|g| !g.pins.is_empty());
    }

    fn prune(&mut self) {
        let mut live = vec![false; self.nets.len()];
        let mut tail = vec![0; self.nets.len()];
        for g in self.gates.iter_mut().rev() {
            if matches!(g.kind, Kind::Join(Some(_))) {
                live[g.net] = true;
            }
            if !live[g.net] {
                continue;
            }
            g.tail = tail[g.net];
            let next = g.tail + u32::from(!matches!(g.kind, Kind::Join(_)));
            for pin in &g.pins {
                if let Source::Net(n) = pin.source {
                    live[n] = true;
                    tail[n] = tail[n].max(next);
                }
            }
        }
        self.gates.retain(|g| live[g.net]);
        self.inputs.retain(|&(_, n)| live[n]);
    }

    fn devices(&self) -> usize {
        self.gates
            .iter()
            .filter(|g| !matches!(g.kind, Kind::Join(_)))
            .count()
    }
}

/// Dense occupancy. Floors are explicit blocks, so the
/// router sees every stone that could carry or cut power.
#[derive(Clone)]
struct Board {
    cells: Vec<(Pos, Block)>,
    index: Vec<u16>,
    size: Pos,
}

impl Board {
    fn new(size: Pos) -> Self {
        Self {
            cells: vec![],
            index: vec![0; (size.0 * size.1 * size.2) as usize],
            size,
        }
    }

    fn slot(&self, p: Pos) -> Option<usize> {
        p.inside(self.size)
            .then(|| ((p.1 * self.size.2 + p.2) * self.size.0 + p.0) as usize)
    }

    fn at(&self, p: Pos) -> Option<Block> {
        match self.index[self.slot(p)?] {
            0 => None,
            i => Some(self.cells[i as usize - 1].1),
        }
    }

    fn free(&self, p: Pos) -> bool {
        self.slot(p).is_some_and(|s| self.index[s] == 0)
    }

    fn put(&mut self, p: Pos, b: Block) -> bool {
        let Some(slot) = self.slot(p) else {
            return false;
        };
        if self.index[slot] != 0 {
            return false;
        }
        self.cells.push((p, b));
        self.index[slot] = self.cells.len() as u16;
        true
    }

    // Place a component together with a stone floor if it needs one.
    fn install(&mut self, p: Pos, b: Block) -> bool {
        if !self.put(p, b) {
            return false;
        }
        if !b.needs_floor() {
            return true;
        }
        match self.at(p.below()) {
            None => self.put(p.below(), Solid),
            Some(floor) => b.can_rest_on(floor),
        }
    }

    fn bounds(&self) -> (Pos, Pos) {
        let mut lo = self.cells[0].0;
        let mut hi = lo;
        for &(Pos(x, y, z), _) in &self.cells {
            lo = Pos(lo.0.min(x), lo.1.min(y), lo.2.min(z));
            hi = Pos(hi.0.max(x), hi.1.max(y), hi.2.max(z));
        }
        (lo, hi)
    }

    fn solid(&self, p: Pos) -> bool {
        self.at(p).is_some_and(Block::conductive)
    }

    // Is this full block strongly powered by anything?
    fn powered(&self, p: Pos) -> bool {
        matches!(self.at(p), Some(InputWire(_)))
            || DIRS
                .into_iter()
                .any(|d| self.at(p.step(d)).is_some_and(|b| driver(b, d)))
            || self.at(p.below()).is_some_and(Block::torch)
    }

    // Does a diode or torch take its input from this block?
    fn read(&self, p: Pos) -> bool {
        DIRS.into_iter().any(|d| match self.at(p.step(d)) {
            Some(Comparator(f, _) | Repeater(f, _) | WallTorch(f)) => f == d.opposite(),
            _ => false,
        }) || self.at(p.above()) == Some(Torch)
    }
}

// Which way a gate faces, and which of its two sides takes the second pin.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Site {
    p: Pos,
    face: Dir,
    swap: bool,
    // Torches only: attached to a wall instead of standing.
    wall: bool,
}

#[derive(Clone)]
struct Link {
    gate: usize,
    pin: usize,
    // The last working wire, reused until something gets in its way.
    path: Option<Path>,
}

#[derive(Clone)]
struct Plan {
    inputs: Vec<Pos>,
    sites: Vec<Site>,
    order: Vec<Link>,
}

struct Routed {
    board: Board,
    // Zero once every net is connected and carries its expected values.
    faults: i64,
    cost: i64,
    // The same board scored for compactness or for ease of routing.
    tight: i64,
    loose: i64,
    // Positions in the routing order.
    missing: Vec<usize>,
}

struct Rng(u64);

impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n.max(1)
    }

    fn step(&mut self, n: i32) -> i32 {
        self.next(2 * n as usize + 1) as i32 - n
    }

    fn unit(&mut self) -> f64 {
        self.next(1 << 30) as f64 / f64::from(1 << 30)
    }
}

#[derive(Clone, Copy)]
struct Weights {
    device: i64,
    tick: i64,
    space: i64,
}

impl Weights {
    fn new(rank: RankMode) -> Self {
        let (device, tick, space) = match rank {
            RankMode::Fast | RankMode::GlitchFree => (12, 24, 1),
            RankMode::Compact | RankMode::Floor => (20, 4, 2),
            RankMode::Latency => (30, 8, 1),
        };
        Self {
            device,
            tick,
            space,
        }
    }
}

struct Loom<'a, const W: usize> {
    list: &'a Netlist<W>,
    weights: Weights,
    limits: Constraints,
    size: Pos,
    rng: Rng,
    wave: Wave,
    fuel: usize,
    loose: bool,
    // Weight of size and speed while wires are missing, in sixteenths.
    ease: i64,
    // A working board only accepts moves that keep it working.
    strict: bool,
}

const FAULT: i64 = 400;

// Input stones stay in the first column.
fn moves(axis: usize, at: Pos, p: Pos) -> bool {
    match axis {
        0 | 1 => p.0 >= at.0 && p.0 > 0,
        2 | 3 => p.2 >= at.2,
        _ => p.1 >= at.1,
    }
}

fn slide(axis: usize, p: Pos, by: i32) -> Pos {
    match axis {
        0 | 1 => p.offset(by, 0, 0),
        2 | 3 => p.offset(0, 0, by),
        _ => p.offset(0, by, 0),
    }
}

impl<const W: usize> Loom<'_, W> {
    fn block(&self, gate: &Gate, site: Site) -> Block {
        match gate.kind {
            Kind::Compare(mode) => Comparator(site.face, mode),
            Kind::Repeat => Repeater(site.face, 1),
            Kind::Invert if site.wall => WallTorch(site.face),
            Kind::Invert => Torch,
            Kind::Join(Some(_)) => Pad,
            Kind::Join(None) => Wire,
        }
    }

    fn goal(
        &self,
        gate: &Gate,
        Site {
            p,
            face,
            swap,
            wall,
        }: Site,
        pin: usize,
    ) -> Goal {
        match gate.kind {
            Kind::Join(_) => Goal::Dust(p, gate.pins.len() > 1),
            Kind::Invert if wall => Goal::Support(p.step(face), p),
            Kind::Invert => Goal::Support(p.below(), p),
            _ if pin == 0 => Goal::Rear(p, face),
            _ => Goal::Side(p, face.sides()[usize::from(swap) ^ (pin - 1)]),
        }
    }

    // Start with one column per logic level and room for wires in between.
    fn start(&mut self) -> Plan {
        let Pos(_, h, l) = self.size;
        let count = self.list.inputs.len() as i32;
        let floor = 1.min(h - 1);
        let inputs = (0..count)
            .map(|i| Pos(0, floor, l / 2 + 4 * i - 2 * (count - 1)))
            .collect::<Vec<_>>();
        let mut at = vec![Pos(0, floor, l / 2); self.list.nets.len()];
        for (&(_, net), &p) in self.list.inputs.iter().zip(&inputs) {
            at[net] = p;
        }
        let mut sites: Vec<Site> = vec![];
        for g in &self.list.gates {
            let from: Vec<Pos> = g
                .pins
                .iter()
                .filter_map(|pin| match pin.source {
                    Source::Net(n) => Some(at[n]),
                    _ => None,
                })
                .collect();
            let n = from.len().max(1) as i32;
            let x = from.iter().map(|p| p.0).max().unwrap_or(0) + 3;
            let z = from.iter().map(|p| p.2).sum::<i32>() / n;
            let mut p = Pos(x.min(self.size.0 - 2), floor, z);
            for _ in 0..60 {
                let near = sites
                    .iter()
                    .any(|s| s.p.1 == p.1 && (s.p.0 - p.0).abs() + (s.p.2 - p.2).abs() < 3);
                if !near {
                    break;
                }
                let reach = 3;
                p = Pos(
                    p.0,
                    (floor + 2 * self.rng.next(2) as i32).min(h - 1),
                    (z + self.rng.step(reach + 2)).clamp(1, l - 2),
                );
            }
            at[g.net] = p;
            sites.push(Site {
                p,
                face: West,
                swap: self.rng.next(2) == 0,
                wall: true,
            });
        }
        let mut order = vec![];
        for (gate, g) in self.list.gates.iter().enumerate() {
            for (pin, p) in g.pins.iter().enumerate() {
                if matches!(p.source, Source::Net(_)) {
                    order.push(Link {
                        gate,
                        pin,
                        path: None,
                    });
                }
            }
        }
        Plan {
            inputs,
            sites,
            order,
        }
    }

    // Put down all gates before the first wire, then route in plan order.
    fn route(&mut self, plan: &mut Plan) -> Option<Routed> {
        let list = self.list;
        let mut board = Board::new(self.size);
        let mut taps: Vec<Vec<Tap>> = vec![vec![]; list.nets.len()];
        let mut faults = 0;
        let mut devices = 0;
        for (&(id, net), &p) in list.inputs.iter().zip(&plan.inputs) {
            let barrel = self.limits.inputs == InputMode::Barrel && id != D;
            let b = if barrel {
                Block::Source(id)
            } else {
                InputWire(id)
            };
            // Reject overlaps before spending time on wires.
            if !board.install(p, b) {
                return None;
            }
            taps[net].push(Tap::input(p, barrel));
        }
        for (g, &site) in list.gates.iter().zip(&plan.sites) {
            let block = self.block(g, site);
            if !board.install(site.p, block) {
                return None;
            }
            devices += usize::from(!matches!(g.kind, Kind::Join(_)));
            taps[g.net].push(Tap::gate(site.p, block));
        }
        for (g, &site) in list.gates.iter().zip(&plan.sites) {
            if let Goal::Support(q, _) = self.goal(g, site, 0)
                && !matches!(board.at(q), Some(Solid | InputWire(_)))
                && !board.put(q, Solid)
            {
                return None;
            }
            for (k, pin) in g.pins.iter().enumerate() {
                if let Source::Level(level) = pin.source {
                    let level = level.saturating_sub(pin.losses.trailing_zeros() as u8);
                    devices += self.goal(g, site, k).constant(&mut board, level)?;
                }
            }
        }
        // Diodes between each reader and the gate that drives it.
        let mut delays: Vec<[u32; 3]> = vec![[0; 3]; list.gates.len()];
        let mut missing = vec![];
        for (i, link) in plan.order.iter_mut().enumerate() {
            let g = &list.gates[link.gate];
            let pin = g.pins[link.pin];
            let Source::Net(n) = pin.source else {
                continue;
            };
            let goal = self.goal(g, plan.sites[link.gate], link.pin);
            let path = self.wave.connect(
                &mut board,
                &mut taps[n],
                goal,
                pin,
                self.weights,
                link.path.as_ref(),
            );
            if let Some(path) = &path {
                delays[link.gate][link.pin] = path.last().unwrap().delay;
                devices += path.iter().filter(|n| n.added()).count();
            } else if self.strict {
                return None;
            } else {
                missing.push(i);
                let gap = taps[n].iter().map(|t| goal.distance(t.p)).min().unwrap();
                faults += FAULT + 4 * i64::from(gap);
            }
            link.path = path;
        }
        if faults == 0 && missing.is_empty() {
            faults += FAULT * self.wrong(&board, &taps);
        }
        let mut time = vec![0; list.nets.len()];
        let (lo, hi) = board.bounds();
        let mut last = 0;
        let mut total = 0;
        for (i, g) in list.gates.iter().enumerate() {
            for (pin, delay) in g.pins.iter().zip(delays[i]) {
                if let Source::Net(n) = pin.source {
                    time[g.net] = time[g.net].max(time[n] + delay);
                }
            }
            if !matches!(g.kind, Kind::Join(_)) {
                time[g.net] += 1;
            }
            if matches!(g.kind, Kind::Join(Some(_))) {
                last = last.max(time[g.net]);
                total += time[g.net];
                let Pos(x, _, z) = plan.sites[i].p;
                let mut edge = hi.0 - x;
                if !self.limits.flow {
                    edge = edge.min(z - lo.2).min(hi.2 - z);
                }
                if edge > 0 {
                    faults += FAULT / 4 + 60 * i64::from(edge);
                }
            }
        }
        if faults == 0 && missing.is_empty() && self.orient(plan, &board).is_none() {
            faults += FAULT / 2;
        }
        let Pos(x, y, z) = Pos(hi.0 - lo.0 + 1, hi.1 - lo.1 + 1, hi.2 - lo.2 + 1);
        let space = if self.limits.rank == RankMode::Floor {
            4 * x * z
        } else {
            x * y * z
        };
        let w = self.weights;
        let base = w.device * devices as i64 + w.tick * i64::from(4 * last + total);
        let tight = base + w.space * i64::from(space) + board.cells.len() as i64 + faults;
        let loose = (tight - faults) * self.ease / 16 + faults;
        Some(Routed {
            board,
            faults,
            cost: if self.loose { loose } else { tight },
            tight,
            loose,
            missing,
        })
    }

    // Count nets whose taps do not carry the driver's value minus dust loss.
    fn wrong(&self, board: &Board, taps: &[Vec<Tap>]) -> i64 {
        let Ok(grid) = Grid::new(&Layout(board.cells.clone())) else {
            return 3;
        };
        let Ok(net) = Compiled::partial(grid) else {
            return 3;
        };
        let vals = net.settled(&inputs_for::<W>());
        let mut wrong = 0;
        for (taps, net_value) in taps.iter().zip(&self.list.nets) {
            wrong += i64::from(taps.iter().filter(|t| t.measured()).any(|t| {
                let want = net_value.value.apply(&Signal::constant(t.loss), Mode::Sub);
                net.grid.id(t.p).is_none_or(|i| vals[i] != want)
            }));
        }
        wrong
    }

    // Output numbers follow the pads' scan order, so turn or mirror the
    // finished board until that agrees with the requested outputs.
    fn orient(&self, plan: &Plan, board: &Board) -> Option<Layout> {
        let mut pads = vec![Pos(0, 0, 0); 2];
        let mut count = 0;
        for (g, site) in self.list.gates.iter().zip(&plan.sites) {
            if let Kind::Join(Some(i)) = g.kind {
                pads[i] = site.p;
                count += 1;
            }
        }
        pads.truncate(count);
        let mut layout = Layout(board.cells.clone());
        for turn in 0..if self.limits.flow { 1 } else { 4 } {
            if turn > 0 {
                layout.rotate();
                pads.iter_mut().for_each(|p| *p = p.rotate());
            }
            for _ in 0..2 {
                if pads.is_sorted_by_key(|p| p.scan_order()) {
                    return Some(layout);
                }
                layout.flip_z();
                pads.iter_mut().for_each(|p| *p = p.flip_z());
            }
        }
        None
    }

    fn change(&mut self, plan: &mut Plan, missing: &[usize]) {
        let gates = plan.sites.len();
        let mut i = self.rng.next(gates);
        // Work on the broken part of the board most of the time.
        if !missing.is_empty() && self.rng.next(3) > 0 {
            let k = missing[self.rng.next(missing.len())];
            let link = &plan.order[k.min(plan.order.len() - 1)];
            i = link.gate;
            if self.rng.next(3) == 0
                && let Source::Net(n) = self.list.gates[i].pins[link.pin].source
                && let Some(j) = self.list.gates.iter().position(|g| g.net == n)
            {
                i = j;
            }
            if self.rng.next(5) == 0 {
                let link = plan.order.remove(k);
                let to = self.rng.next(k + 1);
                plan.order.insert(to, link);
                return;
            }
        }
        match self.rng.next(20) {
            0..8 => {
                let Pos(x, y, z) = plan.sites[i].p;
                plan.sites[i].p = match self.rng.next(6) {
                    0 => Pos(x, y + self.rng.step(1), z),
                    1 => Pos(
                        x + self.rng.step(2),
                        y + self.rng.step(1),
                        z + self.rng.step(2),
                    ),
                    _ if self.rng.next(2) == 0 => Pos(x + self.rng.step(2), y, z),
                    _ => Pos(x, y, z + self.rng.step(2)),
                };
            }
            8..11 => {
                let s = &mut plan.sites[i];
                s.face = DIRS[self.rng.next(4)];
                s.wall = self.rng.next(3) > 0;
                if self.rng.next(2) == 0 {
                    s.p = Pos(s.p.0 + self.rng.step(1), s.p.1, s.p.2 + self.rng.step(1));
                }
            }
            11 => plan.sites[i].swap ^= true,
            12..14 => {
                // Jump next to a gate that shares a net.
                let g = &self.list.gates[i];
                let j = self.rng.next(gates);
                let h = &self.list.gates[j];
                let tied =
                    |a: &Gate, b: &Gate| a.pins.iter().any(|p| p.source == Source::Net(b.net));
                if tied(g, h) || tied(h, g) {
                    let Pos(x, y, z) = plan.sites[j].p;
                    plan.sites[i].p = Pos(
                        x + self.rng.step(3),
                        y + self.rng.step(1),
                        z + self.rng.step(3),
                    );
                    plan.sites[i].face = DIRS[self.rng.next(4)];
                }
            }
            14..16 => {
                let k = self.rng.next(plan.inputs.len());
                let Pos(x, y, z) = plan.inputs[k];
                plan.inputs[k] = if self.rng.next(3) == 0 {
                    Pos(x, y + self.rng.step(1), z)
                } else {
                    Pos(x, y, z + self.rng.step(2))
                };
            }
            16 => {
                let n = plan.order.len();
                let (a, b) = (self.rng.next(n), self.rng.next(n));
                plan.order.swap(a, b);
            }
            17 => {
                let j = self.rng.next(gates);
                let p = plan.sites[i].p;
                plan.sites[i].p = plan.sites[j].p;
                plan.sites[j].p = p;
            }
            _ => {
                // Open or close a whole slice of the board.
                let by = if self.rng.next(3) == 0 { 1 } else { -1 };
                let at = plan.sites[i].p;
                let axis = self.rng.next(5);
                for p in plan
                    .sites
                    .iter_mut()
                    .map(|s| &mut s.p)
                    .chain(&mut plan.inputs)
                {
                    if moves(axis, at, *p) {
                        *p = slide(axis, *p, by);
                    }
                }
                // Wires on one side of the cut move along or stay.
                for link in &mut plan.order {
                    let Some(path) = &link.path else { continue };
                    let count = path.iter().filter(|n| moves(axis, at, n.p)).count();
                    link.path = if count == 0 {
                        continue;
                    } else if count == path.len() {
                        Some(path.iter().map(|n| n.at(slide(axis, n.p, by))).collect())
                    } else {
                        None
                    };
                }
            }
        }
    }

    // Wire length and overlap estimates, without touching a board.
    fn estimate(&self, plan: &Plan) -> i64 {
        let list = self.list;
        let w = self.weights;
        let step = w.device + w.tick;
        let mut out = vec![(Pos(0, 0, 0), Pos(0, 0, 0)); list.nets.len()];
        for (&(_, net), &p) in list.inputs.iter().zip(&plan.inputs) {
            out[net] = (p, p);
        }
        let mut lo = Pos(i32::MAX, i32::MAX, i32::MAX);
        let mut hi = Pos(0, 0, 0);
        let mut cost = 0;
        // Each cell belongs to a net, and to the gate that needs it.
        let mut used: Vec<(Pos, usize, usize)> = vec![];
        for (&(_, net), &p) in list.inputs.iter().zip(&plan.inputs) {
            used.push((p, net, usize::MAX));
        }
        for (i, (g, &site)) in list.gates.iter().zip(&plan.sites).enumerate() {
            let p = site.p;
            let exit = match g.kind {
                Kind::Compare(_) | Kind::Repeat => p.step(site.face.opposite()),
                Kind::Invert => p.above(),
                Kind::Join(_) => p,
            };
            out[g.net] = (p, exit);
            used.push((p, g.net, i));
            if exit != p {
                used.push((exit, g.net, i));
            }
            if matches!(g.kind, Kind::Join(_)) {
                continue;
            }
            for (k, pin) in g.pins.iter().enumerate() {
                let net = match pin.source {
                    Source::Net(n) => n,
                    Source::Level(_) => usize::MAX - i,
                };
                used.push((self.goal(g, site, k).cell(), net, i));
            }
        }
        for &(p, ..) in &used {
            if !p.inside(self.size) || p.1 == 0 {
                return i64::MAX / 4;
            }
            lo = Pos(lo.0.min(p.0), lo.1.min(p.1), lo.2.min(p.2));
            hi = Pos(hi.0.max(p.0), hi.1.max(p.1), hi.2.max(p.2));
        }
        for (i, &(a, n, g)) in used.iter().enumerate() {
            for &(b, m, h) in &used[i + 1..] {
                if n == m && a != b || g == h {
                    continue;
                }
                let flat = (a.0 - b.0).abs() + (a.2 - b.2).abs();
                cost += match (flat, (a.1 - b.1).abs()) {
                    (0, 0) if n == m => 0,
                    (0, 0) => 300,
                    (0, 1) => 200,
                    (1, 0) => 50,
                    (1, 1) => 15,
                    _ => 0,
                };
            }
        }
        let mut time = vec![0; list.nets.len()];
        for (g, &site) in list.gates.iter().zip(&plan.sites) {
            for (k, pin) in g.pins.iter().enumerate() {
                let Source::Net(n) = pin.source else { continue };
                let goal = self.goal(g, site, k);
                let (p, exit) = out[n];
                let owner = goal.distance(p) == 0;
                // A driver next to its reader has to point into it, and
                // an input stone cannot feed the side of a comparator.
                if owner
                    && (exit == p && matches!(goal, Goal::Side(..)) || exit != p && exit != site.p)
                {
                    cost += 300;
                }
                let gap = i64::from(goal.distance(exit));
                let reach = if list.nets[n].binary {
                    12
                } else {
                    i64::from(15 - pin.losses.leading_zeros())
                };
                let diodes = if owner {
                    0
                } else {
                    ((gap - reach).max(0) + 1) / 2
                };
                cost += 3 * gap + step * diodes;
                time[g.net] = time[g.net].max(time[n] + diodes);
            }
            time[g.net] += i64::from(!matches!(g.kind, Kind::Join(_)));
            if matches!(g.kind, Kind::Join(Some(_))) {
                let Pos(x, _, z) = site.p;
                let mut edge = hi.0 - x;
                if !self.limits.flow {
                    edge = edge.min(z - lo.2).min(hi.2 - z);
                }
                cost += 40 * i64::from(edge) + 4 * w.tick * time[g.net];
            }
        }
        let volume = (hi.0 - lo.0 + 2) * (hi.1 - lo.1 + 2) * (hi.2 - lo.2 + 1);
        cost + w.space * i64::from(volume)
    }

    fn sketch(&mut self, plan: &mut Plan, rounds: usize) {
        let mut cost = self.estimate(plan);
        for i in 0..rounds {
            let heat = 3.0 * 60.0f64.powf(1.0 - i as f64 / rounds as f64);
            let mut next = plan.clone();
            self.change(&mut next, &[]);
            let new = self.estimate(&next);
            let worse = (new - cost) as f64;
            if worse <= 0.0 || self.rng.unit() < (-worse / heat).exp() {
                *plan = next;
                cost = new;
            }
        }
    }

    fn anneal(&mut self, targets: &[Vec<u8>], best: &mut Option<(Score, Design)>) {
        let Some((mut plan, mut now)) = (0..40)
            .filter_map(|_| {
                let mut plan = self.start();
                self.sketch(&mut plan, 20_000);
                let routed = self.route(&mut plan)?;
                Some((plan, routed))
            })
            .take(6)
            .min_by_key(|(_, r)| r.cost)
        else {
            return;
        };
        // First untangle at a constant temperature with little pressure on
        // size. Once every net works, cool down and compact the board.
        let fuel = self.fuel;
        let mut done = false;
        let mut rest = 0;
        let mut tried = i64::MAX / 2;
        let mut skipped = 0;
        self.loose = true;
        now.cost = now.loose;
        while self.fuel > 0 {
            if !done && now.faults == 0 {
                done = true;
                self.strict = true;
                rest = self.fuel;
                self.loose = false;
                now.cost = now.tight;
            }
            if !done && self.fuel < fuel / 3 {
                break;
            }
            if !done {
                // Give a jam more room as time runs out.
                let used = (fuel - self.fuel) * 3 / (2 * fuel / 12).max(1);
                self.ease = 16 - (used as i64).min(12);
            }
            let heat = if done {
                4.0 * 20.0f64.powf(self.fuel as f64 / rest as f64)
            } else {
                30.0
            };
            let mut next = plan.clone();
            self.change(&mut next, &now.missing);
            if self.rng.next(3) == 0 {
                self.change(&mut next, &now.missing);
            }
            if self.rng.next(12) == 0 {
                next.order.iter_mut().for_each(|l| l.path = None);
            }
            self.wave.cap = match (done, now.missing.len()) {
                (true, _) => 250,
                (_, 0..3) => 2500,
                _ => 500,
            };
            let Some(trial) = self.route(&mut next) else {
                // Cheap to reject, but must not spin forever.
                skipped += 1;
                if skipped % 8 == 0 {
                    self.fuel -= 1;
                }
                continue;
            };
            self.fuel -= 1;
            let worse = (trial.cost - now.cost) as f64;
            if worse > 0.0 && self.rng.unit() >= (-worse / heat).exp() {
                continue;
            }
            plan = next;
            now = trial;
            // Estimates and simulated delays differ slightly, so also
            // measure boards close to the cheapest one.
            if done && now.faults == 0 && now.cost < tried + 10 {
                tried = tried.min(now.cost);
                if let Some(layout) = self.orient(&plan, &now.board) {
                    accept(layout, targets, self.limits, best);
                }
            }
        }
    }
}

fn accept(
    layout: Layout,
    targets: &[Vec<u8>],
    limits: Constraints,
    best: &mut Option<(Score, Design)>,
) {
    let (Pos(..), Pos(w, _, l)) = layout.bounds();
    let fits = limits
        .size
        .is_none_or(|Footprint(a, b)| (w <= a && l <= b) || (!limits.flow && w <= b && l <= a));
    if !fits || !crate::compose::ports_valid(&layout, limits.flow) {
        return;
    }
    let Ok((depth, timing)) = rank_layout(&layout, targets, true) else {
        return;
    };
    let design = Design {
        devices: layout.devices(),
        layout,
        depth,
        timing,
        cells: vec![],
        pads: vec![],
    };
    let score = design.physical_score(limits.rank);
    if best.as_ref().is_none_or(|(old, _)| score < *old) {
        crate::design::report_progress(&design, targets);
        *best = Some((score, design));
    }
}

/// Try logical alternatives in turn within one deterministic budget.
pub(crate) fn weave<const W: usize>(
    options: &[(Vec<Cell>, Vec<Output>)],
    targets: &[Vec<u8>],
    limits: Constraints,
    fuel: usize,
) -> Option<Design> {
    let height = limits.height?.min(HEIGHT);
    if height < 2 || limits.tile.is_some() {
        return None;
    }
    let mut lists: Vec<_> = options
        .iter()
        .filter_map(|(cells, pads)| Netlist::<W>::new(cells, pads))
        .filter(|l| l.devices() <= limits.budget && !l.inputs.is_empty())
        .collect();
    lists.sort_by_key(|l| l.devices());
    lists.truncate(4);
    const ROUNDS: usize = 4;
    let run = |round: usize, list: &Netlist<W>, index: usize| {
        let mut best = None;
        let seed = (round * lists.len() + index + 1) as u64;
        let mut loom = Loom {
            list,
            weights: Weights::new(limits.rank),
            limits,
            size: Pos(LENGTH, height, LENGTH),
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
            wave: Wave::new(),
            fuel: fuel / (ROUNDS * lists.len()),
            loose: false,
            ease: 16,
            strict: false,
        };
        loom.anneal(targets, &mut best);
        // Exact local rewrites remove relays the annealer could not.
        let (_, mut design) = best?;
        let polish = |d: &mut Design| {
            crate::physical::rewrite::shrink(d, targets, limits, |_, _| true, |_, _| Ok(()))
        };
        polish(&mut design).ok()?;
        (design.devices <= limits.budget && design.depth <= limits.depth)
            .then(|| (design.physical_score(limits.rank), design))
    };
    let jobs: Vec<_> = (0..ROUNDS)
        .flat_map(|r| (0..lists.len()).map(move |i| (r, i)))
        .collect();
    let work = |jobs: &[(usize, usize)]| {
        jobs.iter()
            .filter_map(|&(r, i)| run(r, &lists[i], i))
            .min_by_key(|(score, _)| *score)
    };
    #[cfg(target_arch = "wasm32")]
    let best = work(&jobs);
    // Two halves with fixed seeds, so results do not depend on timing.
    #[cfg(not(target_arch = "wasm32"))]
    let best = std::thread::scope(|s| {
        let (l, r) = jobs.split_at(jobs.len() / 2);
        let other = s.spawn(|| work(l));
        let mine = work(r);
        other
            .join()
            .unwrap()
            .into_iter()
            .chain(mine)
            .min_by_key(|(score, _)| *score)
    });
    best.map(|(_, d)| d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        circuit::{A, B, Gate, Mode::Sub},
        search::table,
    };

    #[test]
    fn a_five_gate_network_survives_placement_with_both_input_types() {
        let sub = |rear, side| {
            Cell::Logic(Gate {
                rear,
                side,
                mode: Sub,
            })
        };
        let n = INPUTS;
        // A+B-15 and its counterpart, joined on the pad.
        let cells = vec![sub(FULL, A), sub(B, n), sub(n, B), Cell::Boost(n + 1)];
        let pads = vec![
            Output {
                driver: n + 1,
                merge: Some(n + 2),
                loss: 0,
            },
            Output {
                driver: n + 3,
                merge: None,
                loss: 0,
            },
        ];
        let targets = [
            table(|a, b| (15 - a).abs_diff(b)).to_vec(),
            table(|a, b| 15 * u8::from(a + b > 15)).to_vec(),
        ];
        for inputs in [InputMode::Barrel, InputMode::Wire] {
            let limits = Constraints {
                inputs,
                height: Some(HEIGHT),
                ..Default::default()
            };
            let d = weave::<4>(&[(cells.clone(), pads.clone())], &targets, limits, 12_000).unwrap();
            let checked = rank_layout(&d.layout, &targets, true).unwrap();
            assert_eq!(checked, (d.depth, d.timing));
            assert!(d.devices < 40);
        }
    }
}
