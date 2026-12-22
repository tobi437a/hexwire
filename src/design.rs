//! Search in units that can actually be placed. A barrel can feed a rear
//! port directly, but a side port or dust pad needs a driven signal.
//! In wire-input mode, perimeter input wires are already driven signals.
use crate::{
    circuit::{A, B, C, D, Gate, INPUTS, Id, Mode, ZERO},
    fabric::Placer,
    layout::{Footprint, Layout, Pos},
    search::{LIMIT, Signal},
    settled::{Timing, inputs_for, time_network},
};

mod delay;
mod select;
const SLOTS: usize = INPUTS + LIMIT;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum InputMode {
    #[default]
    Barrel,
    Wire,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RankMode {
    #[default]
    Latency,
    Compact,
    Floor,
    Fast,
    GlitchFree,
}

pub(crate) type Score = (crate::settled::Glitches, [u32; 6]);
pub(crate) const MAX_SCORE: Score = (
    crate::settled::Glitches {
        trials: u32::MAX,
        extra: u32::MAX,
    },
    [u32::MAX; 6],
);

impl RankMode {
    pub fn devices_first(self) -> bool {
        matches!(self, Self::Latency | Self::Compact)
    }

    pub fn score(self, timing: Timing, devices: usize, space: [u32; 3]) -> Score {
        let [a, b, c] = space;
        let (d, w, t) = (devices as u32, u32::from(timing.worst), timing.total);
        let rest = match self {
            Self::Latency | Self::GlitchFree => [d, w, t, a, b, c],
            Self::Compact => [d, a, w, t, b, c],
            Self::Floor => [a, d, w, t, b, c],
            Self::Fast => [w, t, d, a, b, c],
        };
        let glitches = if self == Self::GlitchFree {
            timing.glitches
        } else {
            Default::default()
        };
        (glitches, rest)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Cell {
    Level(u8),
    Torch(Id),
    Read(Id),
    Logic(Gate),
    Boost(Id),
    // Both side ports of the same comparator are driven.
    Dual(Gate, Id),
    // A comparator isolates the end of a dust run from its consumers.
    Buffer(Id, u8),
    // Unbuffered dust attenuation into a consumer.
    Loss(Id, u8),
    // Passive dust junction combining two driven signals (0 devices, 0 ticks).
    Merge(Id, Id),
}

impl Cell {
    pub fn eval<const W: usize>(
        self,
        vals: &[Signal<W>],
        constants: &[Signal<W>; 16],
    ) -> Signal<W> {
        match self {
            Self::Level(n) => constants[n as usize],
            Self::Read(r) => vals[r],
            Self::Torch(r) => vals[r].torch(),
            Self::Boost(r) => vals[r].boost(),
            Self::Loss(r, loss) | Self::Buffer(r, loss) => {
                vals[r].apply(&constants[loss as usize], Mode::Sub)
            }
            Self::Logic(g) => vals[g.rear].apply(&vals[g.side], g.mode),
            Self::Dual(g, o) => vals[g.rear].apply(&vals[g.side].max(&vals[o]), g.mode),
            Self::Merge(a, b) => vals[a].max(&vals[b]),
        }
    }

    pub fn map_inputs(self, mut map: impl FnMut(Id) -> Id) -> Self {
        match self {
            Self::Level(_) => self,
            Self::Torch(r) => Self::Torch(map(r)),
            Self::Read(r) => Self::Read(map(r)),
            Self::Boost(r) => Self::Boost(map(r)),
            Self::Loss(r, loss) => Self::Loss(map(r), loss),
            Self::Buffer(r, loss) => Self::Buffer(map(r), loss),
            Self::Logic(g) => Self::Logic(Gate {
                rear: map(g.rear),
                side: map(g.side),
                ..g
            }),
            Self::Dual(g, o) => Self::Dual(
                Gate {
                    rear: map(g.rear),
                    side: map(g.side),
                    ..g
                },
                map(o),
            ),
            Self::Merge(a, b) => Self::Merge(map(a), map(b)),
        }
    }

    pub fn is_device(self) -> bool {
        !matches!(self, Self::Merge(..) | Self::Loss(..))
    }

    pub fn inputs(self) -> (Id, Option<Id>, Option<Id>) {
        match self {
            Self::Level(_) => (ZERO, None, None),
            Self::Read(r)
            | Self::Torch(r)
            | Self::Boost(r)
            | Self::Buffer(r, _)
            | Self::Loss(r, _) => (r, None, None),
            Self::Logic(g) => (g.rear, Some(g.side), None),
            Self::Dual(g, other) => (g.rear, Some(g.side), Some(other)),
            Self::Merge(a, b) => (a, Some(b), None),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    pub driver: Id,
    pub merge: Option<Id>,
    pub loss: u8,
}

impl Output {
    fn drivers(self) -> u32 {
        1 << self.driver | self.merge.map_or(0, |id| 1 << id)
    }
}

struct Goal<const W: usize> {
    target: Signal<W>,
    gaps: [Option<[u64; W]>; SLOTS],
    pads: Vec<Output>,
    peak: Option<(usize, u8)>,
}

impl<const W: usize> Goal<W> {
    fn new(spec: &[u8]) -> Self {
        let (row, &level) = spec.iter().enumerate().max_by_key(|(_, v)| *v).unwrap();
        Self {
            target: Signal::pack(spec),
            gaps: [None; SLOTS],
            pads: Vec::new(),
            peak: (1..15).contains(&level).then_some((row, level)),
        }
    }

    fn add(&mut self, id: Id, signal: &Signal<W>, constants: &[Signal<W>; 16]) {
        // A nonzero output row fixes the only possible length of a dust
        // run. Check that length against every other row, including zeros.
        if let Some((row, level)) = self.peak
            && let Some(loss @ 1..) = signal.at(row).checked_sub(level)
            && signal.apply(&constants[loss as usize], Mode::Sub) == self.target
        {
            self.pads.push(Output {
                driver: id,
                merge: None,
                loss,
            });
        }
        self.gaps[id] = signal.gaps(&self.target);
        let Some(missing) = self.gaps[id] else { return };
        if missing == [0; W] {
            self.pads.push(Output {
                driver: id,
                merge: None,
                loss: 0,
            });
            return;
        }
        // Pair complementary masks rather than enumerating every possible
        // dust merge as an extra gate in every prefix.
        for other in INPUTS..id {
            if let Some(m) = self.gaps[other]
                && m != [0; W]
                && (0..W).all(|i| m[i] & missing[i] == 0)
            {
                self.pads.push(Output {
                    driver: id,
                    merge: Some(other),
                    loss: 0,
                });
            }
        }
    }
}

#[derive(Clone)]
pub struct Design {
    pub layout: Layout,
    pub depth: usize,
    pub timing: Timing,
    pub devices: usize,
    pub cells: Vec<Cell>,
    pub pads: Vec<Output>,
}

#[derive(Clone, Copy)]
pub struct Constraints {
    pub budget: usize,
    pub depth: usize,
    pub size: Option<Footprint>,
    pub height: Option<i32>,
    pub internal_flag: bool,
    pub torches: bool,
    pub profile: crate::profile::Profile,
    pub inputs: InputMode,
    pub flow: bool,
    pub tile: Option<crate::tile::TileSpec>,
    pub same_edge_inputs: bool,
    pub same_edge_outputs: bool,
    pub input_pitch: Option<u32>,
    pub rank: RankMode,
    // Multiplies the spatial routing budget.
    pub effort: usize,
}

impl Default for Constraints {
    fn default() -> Self {
        Self {
            budget: crate::stages::MAX_DEVICES,
            depth: crate::stages::MAX_DEVICES,
            size: None,
            height: None,
            internal_flag: false,
            torches: false,
            profile: Default::default(),
            inputs: InputMode::Barrel,
            flow: false,
            tile: None,
            same_edge_inputs: false,
            same_edge_outputs: false,
            input_pitch: None,
            rank: RankMode::Latency,
            effort: 1,
        }
    }
}

struct Search<'a, const W: usize> {
    signals: [Signal<W>; SLOTS],
    constants: [Signal<W>; 16],
    target_sigs: Vec<Signal<W>>,
    cells: [Cell; LIMIT],
    depth: [usize; SLOTS],
    goals: Vec<Goal<W>>,
    placer: Placer<'a>,
    branches: Option<crate::stages::Branches<W>>,
    select: Option<select::Parts<W>>,
    max_depth: usize,
    torches: bool,
    input_mode: InputMode,
}

impl<const W: usize> Search<'_, W> {
    fn match_outputs(&mut self, count: usize, sinks: u32) {
        let cells = &self.cells[..count];
        if let Some(parts) = &mut self.select {
            if sinks.count_ones() == 1 {
                parts.consider(cells, &self.signals[..INPUTS + count]);
            }
            return;
        }
        if let Some(branches) = &mut self.branches {
            if sinks.count_ones() == 1 {
                branches.consider(cells, &self.signals, &self.constants);
            }
            return;
        }
        let depth = *self.depth[INPUTS..INPUTS + count].iter().max().unwrap();
        let spatial = self.placer.spatial.is_some();
        let timing = |pads: &[Output]| {
            if spatial {
                // Placement can change same-tick priority, so no logical latency cutoff.
                Timing::default()
            } else {
                time_network::<W>(cells, pads, &self.target_sigs, depth)
            }
        };
        for &first in &self.goals[0].pads {
            let open = sinks & !first.drivers();
            if self.goals.len() == 1 {
                if open == 0 {
                    self.placer.offer(cells, &[first], depth, timing(&[first]));
                }
            } else {
                for &second in &self.goals[1].pads {
                    if open & !second.drivers() == 0 && first.drivers() & second.drivers() == 0 {
                        let pads = [first, second];
                        self.placer.offer(cells, &pads, depth, timing(&pads));
                    }
                }
            }
        }
    }

    fn try_cell(&mut self, cell: Cell, count: usize, left: usize, sinks: u32) {
        let id = INPUTS + count;
        let (r, s, _) = cell.inputs();
        let depth = 1 + self.depth[r].max(s.map_or(0, |i| self.depth[i]));
        if depth > self.max_depth {
            return;
        }
        let used = 1 << r | s.map_or(0, |i| 1 << i);
        // Keep one ordering of independent adjacent cells.
        if count > 0 && used & (1 << (id - 1)) == 0 && cell < self.cells[count - 1] {
            return;
        }
        let next = (sinks & !used) | (1 << id);
        // A cell can retire at most two sinks and creates one. Each pad
        // can take at most two drivers.
        let terminals = if self.branches.is_some() || self.select.is_some() {
            1
        } else {
            2 * self.goals.len()
        };
        if next.count_ones() as usize > left - 1 + terminals {
            return;
        }
        let signal = match cell {
            Cell::Read(r) => self.signals[r],
            Cell::Logic(g) => self.signals[r].apply(&self.signals[g.side], g.mode),
            Cell::Torch(r) => self.signals[r].torch(),
            Cell::Boost(r) => self.signals[r].boost(),
            Cell::Level(_)
            | Cell::Loss(..)
            | Cell::Dual(..)
            | Cell::Buffer(..)
            | Cell::Merge(..) => {
                unreachable!("only used to join branches")
            }
        };
        if let Cell::Read(_) = cell {
            // In wire mode, inputs are already driven, so one isolating buffer
            // per input suffices in staged branches (up to two in flat search).
            // In barrel mode, at most two readers per input may be needed.
            let max_reads = if self.input_mode == InputMode::Wire && self.branches.is_some() {
                1
            } else {
                2
            };
            let existing = self.cells[..count].iter().filter(|&&c| c == cell).count();
            if existing >= max_reads {
                return;
            }
        } else if signal == Signal::default()
            || self.signals[INPUTS..id].contains(&signal)
            || (self.input_mode == InputMode::Wire
                && (signal == self.signals[A]
                    || signal == self.signals[B]
                    || (W >= 8 && signal == self.signals[C])
                    || (W == 16 && signal == self.signals[D])))
        {
            return;
        }
        self.signals[id] = signal;
        self.depth[id] = depth;
        self.cells[count] = cell;
        let mut lengths = [0; 2];
        for (i, goal) in self.goals.iter_mut().enumerate() {
            lengths[i] = goal.pads.len();
            goal.add(id, &signal, &self.constants);
        }
        if left == 1 {
            self.match_outputs(count + 1, next);
        } else {
            self.visit(count + 1, left - 1, next);
        }
        for (i, goal) in self.goals.iter_mut().enumerate() {
            goal.pads.truncate(lengths[i]);
        }
    }

    fn visit(&mut self, count: usize, left: usize, sinks: u32) {
        // One new driver can terminate only one pad.
        if left == 1 && self.goals.len() == 2 && self.goals.iter().all(|g| g.pads.is_empty()) {
            return;
        }
        let vars: &[Id] = if W == 16 {
            &[A, B, C, D]
        } else if W == 8 {
            &[A, B, C]
        } else {
            &[A, B]
        };
        if self.torches && count == 0 {
            self.try_cell(Cell::Torch(ZERO), count, left, sinks);
        }
        for &input in vars {
            self.try_cell(Cell::Read(input), count, left, sinks);
        }
        let wire_sides: &[Id] = if self.input_mode == InputMode::Wire {
            vars
        } else {
            &[]
        };
        for side in wire_sides.iter().copied().chain(INPUTS..INPUTS + count) {
            if self.torches {
                self.try_cell(Cell::Torch(side), count, left, sinks);
            }
            if !matches!(side, C | D) {
                // Binary inputs are already 0 or 15.
                self.try_cell(Cell::Boost(side), count, left, sinks);
            }
            for rear in 0..INPUTS + count {
                if rear == ZERO || rear == side || (W == 4 && rear == C) || (W < 16 && rear == D) {
                    continue;
                }
                for mode in [Mode::Sub, Mode::Compare] {
                    if rear == crate::circuit::FULL && mode == Mode::Compare {
                        continue;
                    }
                    self.try_cell(Cell::Logic(Gate { rear, side, mode }), count, left, sinks);
                }
            }
        }
    }
}

pub fn search(targets: &[Vec<u8>], constraints: Constraints) -> Result<Design, String> {
    if targets.is_empty() {
        return Err("expected at least one target table".into());
    }
    if targets.iter().any(|t| t.len() == 1024)
        && (targets.len() != 1
            || constraints.inputs != InputMode::Wire
            || constraints.tile.is_some())
    {
        return Err(
            "four-mode design needs one 1024-row target, --inputs wire and no tiling".into(),
        );
    }
    let run = |limits| {
        if targets.iter().all(|t| t.len() == 256) {
            search_width::<4>(targets, limits)
        } else if targets.iter().all(|t| t.len() == 512) {
            search_width::<8>(targets, limits)
        } else if targets[0].len() == 1024 {
            search_width::<16>(targets, limits)
        } else {
            Err("expected matching 256/512-row targets or one 1024-row wire target".into())
        }
    };
    if constraints.rank != RankMode::GlitchFree {
        return run(constraints);
    }
    // Reordering a bounded router can lose a viable placement. Keep its
    // normal winner, and skip the second pass if it is already clean.
    let baseline = run(Constraints {
        rank: RankMode::Latency,
        ..constraints
    })
    .and_then(|mut d| {
        d.timing = crate::settled::rank_layout(&d.layout, targets, true)?.1;
        Ok(d)
    });
    if baseline
        .as_ref()
        .is_ok_and(|d| d.timing.glitches.trials == 0)
    {
        return baseline;
    }
    let alternative = run(constraints);
    let best = match (baseline, alternative) {
        (Ok(b), Ok(a)) if better(&a, &b, constraints.height.is_some(), constraints.rank) => Ok(a),
        (Ok(b), _) => Ok(b),
        (Err(_), other) => other,
    }?;
    Ok(delay::balance(best, targets, constraints))
}

pub const DEFAULT_HEIGHT: i32 = 4;

#[cfg(target_arch = "wasm32")]
type ProgressHook = Box<dyn FnMut(&Design, &[Vec<u8>])>;

#[cfg(target_arch = "wasm32")]
std::thread_local! {
    static PROGRESS: std::cell::RefCell<Option<ProgressHook>> = const { std::cell::RefCell::new(None) };
}

#[cfg(target_arch = "wasm32")]
pub fn with_progress<T>(
    hook: impl FnMut(&Design, &[Vec<u8>]) + 'static,
    f: impl FnOnce() -> T,
) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            PROGRESS.with_borrow_mut(|slot| *slot = None);
        }
    }
    PROGRESS.with_borrow_mut(|slot| *slot = Some(Box::new(hook)));
    let _guard = Reset;
    f()
}

pub(crate) fn report_progress(design: &Design, targets: &[Vec<u8>]) {
    #[cfg(target_arch = "wasm32")]
    PROGRESS.with_borrow_mut(|slot| {
        if let Some(f) = slot.as_mut() {
            f(design, targets);
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (design, targets);
}

impl Design {
    pub fn physical_score(&self, rank: RankMode) -> Score {
        let grid = crate::grid::Grid::new(&self.layout).expect("verified layout");
        let Pos(w, h, l) = grid.size;
        crate::fabric::spatial::score(rank, self.devices, self.timing, w * l, h, grid.cells.len())
    }
}

// Compare complete layouts. A composed stage must stay with its own router
// because the two composers use different wiring and intermediate signals.
pub fn search_auto(targets: &[Vec<u8>], limits: Constraints) -> Result<Design, String> {
    debug_assert!(limits.height.is_none());
    let planar = search(targets, limits);
    let spatial = search(
        targets,
        Constraints {
            height: Some(DEFAULT_HEIGHT),
            ..limits
        },
    );
    match (planar, spatial) {
        (Ok(p), Ok(s)) if s.physical_score(limits.rank) < p.physical_score(limits.rank) => Ok(s),
        (Ok(p), _) => Ok(p),
        (Err(_), result) => result,
    }
}

fn better(a: &Design, b: &Design, spatial: bool, rank: RankMode) -> bool {
    if spatial {
        return a.physical_score(rank) < b.physical_score(rank);
    }
    let key = |d: &Design| {
        let (_, Pos(w, _, h)) = d.layout.bounds();
        rank.score(
            d.timing,
            d.devices,
            [(w * h) as u32, 0, d.layout.0.len() as u32],
        )
    };
    key(a) < key(b)
}

fn search_width<const W: usize>(
    targets: &[Vec<u8>],
    constraints: Constraints,
) -> Result<Design, String> {
    let Constraints {
        budget,
        depth,
        inputs,
        rank,
        ..
    } = constraints;
    if !(1..=2).contains(&targets.len()) {
        return Err("expected 1 or 2 target tables".into());
    }
    if budget > crate::stages::MAX_DEVICES {
        return Err(format!(
            "device budget {budget} exceeds maximum {}",
            crate::stages::MAX_DEVICES
        ));
    }
    let mut signals = [Signal::<W>::default(); SLOTS];
    signals[..INPUTS].copy_from_slice(&inputs_for::<W>());
    let target_sigs: Vec<Signal<W>> = targets.iter().map(|t| Signal::pack(t)).collect();
    let mut search = Search::<W> {
        signals,
        constants: std::array::from_fn(|i| Signal::constant(i as u8)),
        target_sigs,
        cells: [Cell::Read(A); LIMIT],
        depth: [0; SLOTS],
        goals: targets.iter().map(|t| Goal::new(t)).collect(),
        placer: Placer::for_limits(targets, constraints),
        branches: None,
        select: None,
        max_depth: depth,
        torches: constraints.torches && constraints.height.is_some(),
        input_mode: inputs,
    };
    if W == 16 {
        return crate::compose::compose_alu(targets, constraints)
            .or_else(|| search.select_value(targets, constraints))
            .ok_or_else(|| {
                "no four-mode layout found within bounded driver and routing search".into()
            });
    }
    let has_binary = targets
        .iter()
        .any(|t| t.iter().all(|v| matches!(v, 0 | 15)));
    let flat_cap = match (W, inputs, has_binary) {
        (8, InputMode::Wire, _) => 3,
        (8, InputMode::Barrel, true) => 4,
        (8, InputMode::Barrel, false) => 5,
        (4, InputMode::Wire, true) => 3,
        (4, InputMode::Wire, false) => 4,
        _ => LIMIT,
    };
    for count in 1..=budget.min(flat_cap) {
        search.visit(0, count, 0);
        if let Some(found) = &search.placer.best
            && (rank.devices_first()
                || rank == RankMode::GlitchFree && found.timing.glitches.trials == 0)
        {
            return Ok(search.placer.best.take().unwrap());
        }
    }
    let mut best = search.placer.best.take();
    let spatial = constraints.height.is_some();
    let mut accept = |winner: Design| -> Option<Design> {
        // A successful composition already compares entire routed boards.
        // Leave the merged-branch fallback for cases where composition fails.
        let composed = W == 8 && winner.cells.is_empty();
        if best
            .as_ref()
            .is_none_or(|b| better(&winner, b, spatial, rank))
        {
            report_progress(&winner, targets);
            best = Some(winner);
        }
        (rank.devices_first() || composed).then(|| best.take().unwrap())
    };
    search.goals.clear();
    if W == 4
        && has_binary
        && budget >= 5
        && let Some(winner) = crate::cca::place_flags(targets, constraints)
        && let Some(done) = accept(winner)
    {
        return Ok(done);
    }
    if targets.len() == 1
        && W == 8
        && budget >= 4
        && let Some(branches) = crate::stages::Branches::<W>::new_single_flag(&targets[0])
    {
        search.branches = Some(branches);
        let branch_cap = if inputs == InputMode::Wire { 3 } else { 4 };
        for count in 1..=branch_cap {
            search.visit(0, count, 0);
        }
        let branches = search.branches.take().unwrap();
        if let Some(winner) = branches.place_single_flag(targets, constraints)
            && let Some(done) = accept(winner)
        {
            return Ok(done);
        }
    }
    if targets.len() == 2 && budget >= 4 {
        let branch_cap = if inputs == InputMode::Wire { 3 } else { 4 };
        for flag in 0..2 {
            if W == 8
                && let Some(winner) =
                    crate::compose::compose_carry_stage(targets, flag, constraints)
                && let Some(done) = accept(winner)
            {
                return Ok(done);
            }
            if let Some(branches) =
                crate::stages::Branches::<W>::new(&targets[flag], &targets[1 - flag])
            {
                search.branches = Some(branches);
                for count in 1..=branch_cap {
                    search.visit(0, count, 0);
                }
                let branches = search.branches.take().unwrap();
                if let Some(winner) = branches.place(targets, flag, constraints)
                    && let Some(done) = accept(winner)
                {
                    return Ok(done);
                }
            }
        }
    }
    if W == 8
        && targets.len() == 1
        && !has_binary
        && inputs == InputMode::Wire
        && budget >= 4
        && let Some(winner) = search
            .select_value(targets, constraints)
            .or_else(|| crate::compose::compose_select(targets, constraints))
        && let Some(done) = accept(winner)
    {
        return Ok(done);
    }
    best.ok_or_else(|| {
        format!(
            "no routable design found under these constraints (up to {} devices in the flat search, up to {budget} for supported staged designs)",
            budget.min(flat_cap)
        )
    })
}

impl std::fmt::Display for Design {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use crate::circuit::name;
        let (Pos(x0, y0, z0), Pos(w, layers, l)) = self.layout.bounds();
        let grid = if layers > 1 {
            let g = crate::grid::Grid::new(&self.layout).map_err(|_| std::fmt::Error)?;
            writeln!(
                f,
                "3D layout, {w} x {} x {l} including supports, volume {}",
                g.size.1,
                w * g.size.1 * l
            )?;
            Some(g)
        } else {
            None
        };
        writeln!(
            f,
            "{}, depth {}, est. {:.3} mean / {} peak game ticks, {w} x {l} floor",
            crate::plan::device_count(self.devices),
            self.depth,
            self.timing.mean(),
            self.timing.worst,
        )?;
        write!(
            f,
            "  Estimated glitches on {}/{} transitions, {} extra output changes (single slice)",
            self.timing.glitches.trials, self.timing.trials, self.timing.glitches.extra
        )?;
        if !f.alternate() {
            return Ok(());
        }
        writeln!(f)?;
        if self.cells.is_empty() {
            let kind = if grid.is_some() { "3D" } else { "2D" };
            writeln!(f, "  (composed {kind} layout)")?;
        }
        for (i, &cell) in self.cells.iter().enumerate() {
            write!(f, "  {} = ", name(INPUTS + i))?;
            match cell {
                Cell::Level(n) => writeln!(f, "read({n})")?,
                Cell::Read(r) => writeln!(f, "read({})", name(r))?,
                Cell::Torch(r) => writeln!(f, "torch({})", name(r))?,
                Cell::Boost(r) => writeln!(f, "repeat({})", name(r))?,
                Cell::Loss(r, loss) => writeln!(f, "{} - {loss} via dust", name(r))?,
                Cell::Buffer(r, loss) => writeln!(f, "buffer({} - {loss} via dust)", name(r))?,
                Cell::Merge(a, b) => writeln!(f, "max({}, {}) via dust", name(a), name(b))?,
                Cell::Dual(g, other) => {
                    let op = if g.mode == Mode::Sub { "sub" } else { "cmp" };
                    writeln!(
                        f,
                        "{op}({}, max({}, {})) via both sides",
                        name(g.rear),
                        name(g.side),
                        name(other)
                    )?;
                }
                Cell::Logic(g) => {
                    let op = if g.mode == Mode::Sub { "sub" } else { "cmp" };
                    writeln!(f, "{op}({}, {})", name(g.rear), name(g.side))?;
                }
            }
        }
        for (i, pad) in self.pads.iter().enumerate() {
            let input = name(pad.driver);
            write!(f, "  O{} = ", i + 1)?;
            if let Some(other) = pad.merge {
                writeln!(f, "max({input}, {}) via dust", name(other))?;
            } else if pad.loss > 0 {
                writeln!(f, "sub({input}, {}) via dust", pad.loss)?;
            } else {
                writeln!(f, "{input}")?;
            }
        }
        let pads = self.layout.pads();
        let height = grid.as_ref().map_or(1, |g| g.size.1);
        for layer in 0..height {
            if grid.is_some() {
                writeln!(f, "\nY={layer}, north at top, arrows point to outputs")?;
            } else {
                writeln!(f, "\nTop layer, north at top, arrows point to outputs")?;
            }
            for z in z0..z0 + l {
                for x in x0..x0 + w {
                    let p = Pos(x, grid.as_ref().map_or(y0, |g| g.min.1 + layer), z);
                    let block = grid.as_ref().map_or_else(|| self.layout.at(p), |g| g.at(p));
                    let label = match block {
                        None => "--".to_owned(),
                        Some(b) => crate::plan::ascii(b, pads.first() == Some(&p)),
                    };
                    write!(f, " {label:>2}")?;
                }
                writeln!(f)?;
            }
        }
        write!(
            f,
            "C compare, S subtract, R repeater (number in redstone ticks), T standing torch, WT wall torch, TS top slab, ## stone, .. dust, O output\nB/F/K/L + strength = barrel/furnace/cake/lectern"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{layout::Block, search::table, settled::check, specs::builtin};

    fn design(
        targets: &[[u8; 256]],
        budget: usize,
        size: Option<Footprint>,
    ) -> Result<Design, String> {
        let vecs: Vec<Vec<u8>> = targets.iter().map(|t| t.to_vec()).collect();
        search(
            &vecs,
            Constraints {
                budget,
                size,
                ..Default::default()
            },
        )
    }

    #[test]
    fn spatial_torch_distinguishes_zero_from_every_powered_strength() {
        let limits = Constraints {
            height: Some(4),
            inputs: InputMode::Wire,
            budget: 1,
            torches: true,
            ..Default::default()
        };
        let zero = [table(|a, _| if a == 0 { 15 } else { 0 }).to_vec()];
        assert!(
            search(
                &zero,
                Constraints {
                    torches: false,
                    ..limits
                }
            )
            .is_err()
        );
        let d = search(&zero, limits).unwrap();
        assert_eq!(d.cells, [Cell::Torch(A)]);
        assert_eq!((d.layout.devices(), d.depth, d.timing.worst), (1, 1, 2));
        let constant = search(&[vec![15; 256]], limits).unwrap();
        assert_eq!(constant.cells, [Cell::Torch(ZERO)]);
        let p = constant
            .layout
            .0
            .iter()
            .find(|&&(_, b)| b == Block::Torch)
            .unwrap()
            .0;
        assert_eq!(constant.layout.at(p.below()), Some(Block::TopSlab));
        assert_eq!(constant.timing.worst, 0);
    }

    #[test]
    fn dust_can_replace_logic_or_turn_around_a_corner() {
        let target = [builtin("max").unwrap()];
        assert!(design(&target, 1, None).is_err());
        let line = design(&target, 2, None).unwrap();
        assert_eq!(line.depth, 1);
        assert!(line.pads[0].merge.is_some());
        assert_eq!(line.layout.bounds().1, Pos(5, 1, 1));
        let compact = design(&target, 2, Some(Footprint(3, 2))).unwrap();
        assert_eq!(compact.layout.bounds().1, Pos(3, 1, 2));
        assert!(
            compact
                .layout
                .0
                .iter()
                .any(|(_, b)| matches!(b, Block::Conductor))
        );
        check(&compact.layout, &target).unwrap();
    }

    #[test]
    fn shared_barrels_and_pads_survive_rotation_and_reversed_targets() {
        for names in [["sub", "cmp"], ["cmp", "sub"]] {
            let targets = names.map(|s| builtin(s).unwrap());
            let board = design(&targets, 3, Some(Footprint(3, 4))).unwrap().layout;
            assert_eq!(board.bounds().1, Pos(3, 1, 4));
            for id in [A, B] {
                assert_eq!(
                    board
                        .0
                        .iter()
                        .filter(|(_, b)| *b == Block::Source(id))
                        .count(),
                    1
                );
            }
            check(&board, &targets).unwrap();
            assert!(check(&board, &[targets[1], targets[0]]).is_err());
        }
    }

    #[test]
    fn wire_length_comes_from_the_requested_table() {
        for loss in [1, 5, 14] {
            let targets = [table(|_, b| b.saturating_sub(loss))];
            let d = design(&targets, 1, None).unwrap();
            assert_eq!(d.pads[0].loss, loss);
            assert_eq!(
                d.layout.0.iter().filter(|(_, b)| *b == Block::Wire).count(),
                loss as usize
            );
            check(&d.layout, &targets).unwrap();
        }
    }

    #[test]
    fn a_transient_on_the_dust_tail_can_outlast_the_block_count() {
        let targets = [table(|a, b| (a + b).saturating_sub(16))];
        let mut d = design(&targets, 3, Some(Footprint(3, 5))).unwrap();
        assert_eq!(d.pads[0].loss, 1);
        assert_eq!(d.layout.0.len(), 8);
        d.layout.0.retain(|(_, b)| *b != Block::Wire);
        assert!(check(&d.layout, &targets).is_err());
    }
}
