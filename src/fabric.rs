//! Place a connected device graph by walking its edges in either direction.
//! A branch shares one junction. A repeated input shares one physical barrel
//! or perimeter input wire.
use crate::{
    circuit::{A, B, C, D, FULL, INPUTS, Mode},
    design::{Cell, Constraints, Design, InputMode, Output, RankMode, Score},
    layout::{Block, Dir, Footprint, Layout, Pos},
    settled::{Timing, driver, rank_layout},
    tile::{TileAxis, TileSpec, check_unchained},
};
use Block::*;
use Dir::*;

#[path = "fabric3d.rs"]
pub(crate) mod spatial;

const DIRS: [Dir; 4] = [West, East, North, South];
const AREA_2D: i32 = 36;
const AREA_3IN: i32 = 64;

#[derive(Clone, Copy)]
enum Node {
    Device(Cell),
    Passive(Block),
    Fork(usize),
}

impl Node {
    fn block(self, d: Dir) -> Block {
        match self {
            Self::Passive(b) => b,
            Self::Fork(_) => Conductor(d),
            Self::Device(Cell::Level(_) | Cell::Read(_) | Cell::Buffer(..)) => {
                Comparator(d, Mode::Compare)
            }
            Self::Device(Cell::Torch(_)) => Torch,
            Self::Device(Cell::Boost(_)) => Repeater(d),
            Self::Device(Cell::Logic(g) | Cell::Dual(g, _)) => Comparator(d, g.mode),
            Self::Device(Cell::Merge(..) | Cell::Loss(..)) => {
                unreachable!("merges become passive wire/pad nodes")
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Port {
    Output,
    Rear,
    Side,
    Any,
}

impl Port {
    // The relation between facing and direction to the neighboring cell
    // is symmetric. Use it both to find a socket and to orient a device.
    fn options(self, d: Dir) -> impl Iterator<Item = Dir> {
        DIRS.into_iter().filter(move |&f| match self {
            Self::Output => f == d.opposite(),
            Self::Rear => f == d,
            Self::Side => d.sides().contains(&f),
            Self::Any => true,
        })
    }
}

#[derive(Clone, Copy)]
struct Edge {
    from: usize,
    to: usize,
    port: Port,
}

#[derive(Default)]
struct Graph {
    root: usize,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    outputs: Vec<usize>,
    input_nodes: Vec<usize>,
    links: Vec<(usize, usize)>,
}

impl Graph {
    fn add(&mut self, b: Block) -> usize {
        self.nodes.push(Node::Passive(b));
        self.nodes.len() - 1
    }

    fn source(&mut self, id: usize, mode: InputMode, barrel_c: bool) -> usize {
        if matches!(id, A | B | C | D) {
            let target = match mode {
                InputMode::Barrel => Source(id),
                InputMode::Wire => {
                    if id == C && barrel_c {
                        Source(C)
                    } else {
                        InputWire(id)
                    }
                }
            };
            if let Some(n) = self
                .nodes
                .iter()
                .position(|v| matches!(v, Node::Passive(b) if *b == target))
            {
                return n;
            }
            let n = self.add(target);
            if !(id == C && barrel_c) {
                self.input_nodes.push(n);
            }
            return n;
        }
        self.add(if id == FULL { Barrel(15) } else { Source(id) })
    }

    fn join(&mut self, from: usize, to: usize) {
        self.edges.push(Edge {
            from,
            to,
            port: Port::Any,
        });
    }

    fn build(
        cells: &[Cell],
        pads: &[Output],
        mode: InputMode,
        barrel_c: bool,
        fork_fanout: bool,
    ) -> Option<Self> {
        let mut graph = Self::default();
        let mut uses = vec![0usize; cells.len()];
        for &c in cells {
            let (r, s, t) = c.inputs();
            for id in Some(r)
                .into_iter()
                .chain(s)
                .chain(t)
                .filter(|&id| id >= INPUTS)
            {
                uses[id - INPUTS] += 1;
            }
        }
        // Identify merges that double directly as zero-loss output pads.
        let mut pad_for_cell = vec![None; cells.len()];
        for (pi, &pad) in pads.iter().enumerate() {
            if pad.merge.is_none() && pad.loss == 0 && pad.driver >= INPUTS {
                let ci = pad.driver - INPUTS;
                if matches!(cells[ci], Cell::Merge(..)) {
                    pad_for_cell[ci] = Some(pi);
                }
            }
        }
        for (i, &c) in cells.iter().enumerate() {
            let node = match c {
                Cell::Loss(..) => Node::Passive(Wire),
                Cell::Merge(..) => {
                    if pad_for_cell[i].is_some() {
                        Node::Passive(Pad)
                    } else {
                        Node::Passive(Wire)
                    }
                }
                _ => Node::Device(c),
            };
            graph.nodes.push(node);
        }

        let mut taps: Vec<_> = (0..cells.len()).collect();
        let mut root = cells
            .iter()
            .position(|c| c.is_device())
            .unwrap_or(pads[0].driver - INPUTS);
        if pads[0].driver >= INPUTS
            && cells[pads[0].driver - INPUTS].is_device()
            && !(matches!(cells[pads[0].driver - INPUTS], Cell::Torch(_))
                && cells.iter().any(|c| matches!(c, Cell::Merge(..))))
        {
            root = pads[0].driver - INPUTS;
        }

        // Helper: connect a cell driver `i` into a merged dust target `dst`.
        // If `i` also feeds another consumer, isolate with a strongly powered stone fork.
        let mut fork_for = vec![None; cells.len()];
        // First wire up internal Cell::Merge nodes.
        for (i, &c) in cells.iter().enumerate() {
            if let Cell::Merge(a, b) = c {
                for drv in [a, b] {
                    if drv < INPUTS {
                        return None;
                    }
                    let di = drv - INPUTS;
                    // If `di` has any consumer outside this single merge, fork it.
                    let other_uses = uses[di].saturating_sub(1);
                    let pad_uses = pads
                        .iter()
                        .filter(|p| p.driver == drv || p.merge == Some(drv))
                        .count();
                    if other_uses + pad_uses > 0 {
                        let fork = *fork_for[di].get_or_insert_with(|| {
                            let f = graph.nodes.len();
                            graph.nodes.push(Node::Fork(di));
                            graph.join(di, f);
                            f
                        });
                        graph.join(fork, i);
                        if other_uses > 0 && taps[di] == di {
                            taps[di] = graph.add(Wire);
                            graph.join(fork, taps[di]);
                        }
                    } else {
                        graph.join(di, i);
                    }
                }
            }
        }

        for (pi, &pad) in pads.iter().enumerate() {
            if let Some(ci) = pad_for_cell.iter().position(|&x| x == Some(pi)) {
                graph.outputs.push(ci);
                continue;
            }
            let out = graph.add(if pad.loss == 0 { Pad } else { Wire });
            graph.outputs.push(out);
            for driver_id in Some(pad.driver).into_iter().chain(pad.merge) {
                if driver_id < INPUTS {
                    return None;
                }
                let i = driver_id - INPUTS;
                let other_pad = pads.iter().enumerate().any(|(pj, p)| {
                    pj != pi && (p.driver == driver_id || p.merge == Some(driver_id))
                });
                if let Some(fork) = fork_for[i] {
                    graph.join(fork, out);
                    continue;
                }
                if pad.merge.is_some() && (uses[i] > 0 || other_pad) && taps[i] == i {
                    // Power two independent dust cells from one strong
                    // block. Only one of them receives the other driver.
                    let fork = graph.nodes.len();
                    graph.nodes.push(Node::Fork(i));
                    graph.join(i, fork);
                    graph.join(fork, out);
                    fork_for[i] = Some(fork);
                    if uses[i] > 0 {
                        taps[i] = graph.add(Wire);
                        graph.join(fork, taps[i]);
                    }
                    continue;
                }
                graph.join(i, out);
                if taps[i] == i {
                    taps[i] = out;
                }
            }
        }
        let mut has_buffer = vec![false; cells.len()];
        for &c in cells {
            if let Cell::Buffer(r, _) | Cell::Loss(r, _) = c
                && r >= INPUTS
            {
                has_buffer[r - INPUTS] = true;
            }
        }
        for (i, &count) in uses.iter().enumerate() {
            if count > 1 && taps[i] == i && cells[i].is_device() {
                if fork_fanout && !has_buffer[i] {
                    let fork = graph.nodes.len();
                    graph.nodes.push(Node::Fork(i));
                    graph.join(i, fork);
                    taps[i] = fork;
                } else {
                    taps[i] = graph.add(Wire);
                    graph.join(i, taps[i]);
                }
            }
        }
        for (to, &c) in cells.iter().enumerate() {
            if matches!(c, Cell::Merge(..)) {
                continue;
            }
            let (r, s, t) = c.inputs();
            for (id, port) in [(Some(r), Port::Rear), (s, Port::Side), (t, Port::Side)] {
                let Some(id) = id else { continue };
                let mut from = if let Cell::Level(n) = c {
                    graph.add(Barrel(n))
                } else if c == Cell::Torch(crate::circuit::ZERO) {
                    // An insulated floor keeps this source lit.
                    graph.add(TopSlab)
                } else if id < INPUTS {
                    graph.source(id, mode, barrel_c)
                } else {
                    taps[id - INPUTS]
                };
                if let Cell::Buffer(_, loss) | Cell::Loss(_, loss) = c {
                    // Inside the fork, only consecutive pieces of dust
                    // may touch. Anchor the search in this short loop.
                    if !matches!(graph.nodes[from], Node::Passive(Wire | Pad)) {
                        let w = graph.add(Wire);
                        graph.join(from, w);
                        from = w;
                    }
                    let passive = matches!(c, Cell::Loss(..));
                    if !passive {
                        root = to;
                    }
                    for _ in u8::from(passive)..loss {
                        let next = graph.add(Wire);
                        graph.links.push((from, next));
                        graph.join(from, next);
                        from = next;
                    }
                    if passive {
                        graph.links.push((from, to));
                        graph.join(from, to);
                        continue;
                    }
                }
                graph.edges.push(Edge { from, to, port });
            }
        }
        // Close cycles first, then prefer shared nodes and short, rigid
        // connections. Delay leaves that can be placed many different ways.
        let mut degree = vec![0; graph.nodes.len()];
        for e in &graph.edges {
            degree[e.from] += 1;
            degree[e.to] += 1;
        }
        let mut known = vec![false; graph.nodes.len()];
        known[root] = true;
        for i in 0..graph.edges.len() {
            let (j, e) = graph.edges[i..].iter().enumerate().max_by_key(|(_, e)| {
                let new = if known[e.from] { e.to } else { e.from };
                let both = usize::from(known[e.from]) + usize::from(known[e.to]);
                let is_leaf = both == 1 && degree[new] == 1;
                let rigidity = match (graph.nodes[e.from], graph.nodes[e.to]) {
                    (Node::Passive(b), Node::Device(_)) if !matches!(b, Source(_)) => 3u8,
                    (Node::Passive(_), _) | (Node::Fork(_), _) => 2u8,
                    (Node::Device(_), Node::Passive(_) | Node::Fork(_)) => 1u8,
                    _ => 0u8,
                };
                let local = !graph.links.is_empty()
                    && matches!(
                        graph.nodes[new],
                        Node::Passive(Pad | Wire) | Node::Device(Cell::Boost(_) | Cell::Dual(..))
                    );
                (both, !is_leaf, local, degree[new], rigidity)
            })?;
            if !known[e.from] && !known[e.to] {
                return None;
            }
            known[e.from] = true;
            known[e.to] = true;
            graph.edges.swap(i, i + j);
        }
        graph.root = root;
        Some(graph)
    }
}

fn score_of(
    rank: RankMode,
    devices: usize,
    timing: Timing,
    area: i32,
    non_direct: u32,
    blocks: usize,
) -> Score {
    rank.score(timing, devices, [area as u32, non_direct, blocks as u32])
}

fn non_direct_diodes(layout: &Layout) -> u32 {
    layout
        .0
        .iter()
        .filter(|&&(p, b)| {
            let dir = match b {
                Comparator(d, _) | Repeater(d) => d,
                _ => return false,
            };
            !matches!(
                layout.at(p.step(dir.opposite())),
                Some(Comparator(..) | Repeater(_))
            )
        })
        .count() as u32
}

pub struct Placer<'a> {
    targets: &'a [Vec<u8>],
    size: Footprint,
    max_area: i32,
    pub best: Option<Design>,
    pub interior: Option<usize>,
    pub input_mode: InputMode,
    pub flow: bool,
    pub tile: Option<TileSpec>,
    pub flow_a_only: bool,
    pub seam_free_a: bool,
    pub same_edge_inputs: bool,
    pub same_edge_outputs: bool,
    pub input_pitch: Option<u32>,
    pub perimeter_inputs: bool,
    pub barrel_c: bool,
    pub rank: RankMode,
    pub fuel_per_offer: usize,
    remaining: usize,
    best_score: Score,
    pub spatial: Option<spatial::Search>,
}

impl<'a> Placer<'a> {
    pub fn for_limits(targets: &'a [Vec<u8>], limits: Constraints) -> Self {
        let mut placer = Self::new(
            targets,
            limits.size,
            limits.inputs,
            limits.flow,
            limits.rank,
        );
        placer.tile = limits.tile;
        placer.same_edge_inputs = limits.same_edge_inputs;
        placer.same_edge_outputs = limits.same_edge_outputs;
        placer.input_pitch = limits.input_pitch;
        if let Some(height) = limits.height {
            placer.spatial = Some(spatial::Search::new(height, targets));
            placer.size = limits.size.unwrap_or(Footprint(48, 48));
        }
        placer
    }

    fn new(
        targets: &'a [Vec<u8>],
        size: Option<Footprint>,
        input_mode: InputMode,
        flow: bool,
        rank: RankMode,
    ) -> Self {
        let three_in = targets.iter().any(|t| t.len() >= 512);
        let default_area = if three_in { AREA_3IN } else { AREA_2D };
        let max_area = size.map_or(default_area, |Footprint(w, h)| w * h);
        Self {
            targets,
            size: size.unwrap_or(Footprint(max_area, max_area)),
            max_area,
            best: None,
            interior: None,
            input_mode,
            flow,
            tile: None,
            flow_a_only: false,
            seam_free_a: false,
            same_edge_inputs: false,
            same_edge_outputs: false,
            input_pitch: None,
            perimeter_inputs: input_mode == InputMode::Wire,
            barrel_c: false,
            rank,
            fuel_per_offer: if three_in { 600_000 } else { usize::MAX },
            spatial: None,
            // Without logical timing cutoffs, bound the planar pass just
            // like the spatial router and spread it over multiple graphs.
            remaining: if rank == RankMode::GlitchFree {
                5_000_000
            } else {
                usize::MAX
            },
            best_score: crate::design::MAX_SCORE,
        }
    }

    fn fits(&self, w: i32, h: i32) -> bool {
        w <= self.size.0 && h <= self.size.1
    }

    fn can_improve(
        &self,
        devices: usize,
        timing: Timing,
        min_area: i32,
        min_blocks: usize,
    ) -> bool {
        min_area <= self.max_area
            && score_of(self.rank, devices, timing, min_area, 0, min_blocks) < self.best_score
    }

    pub fn offer(&mut self, cells: &[Cell], pads: &[Output], depth: usize, timing: Timing) {
        if let Some(mut space) = self.spatial.take() {
            space.offer(self, cells, pads, depth);
            self.spatial = Some(space);
            return;
        }
        // Logical schedules can overestimate glitches when diode priorities
        // change. Use an optimistic bound until the placed board is compiled.
        let timing = if self.rank == RankMode::GlitchFree {
            Timing::default()
        } else {
            timing
        };
        if self.remaining == 0 {
            return;
        }
        let three_in = self.targets.iter().any(|t| t.len() >= 512);
        let total_fuel = if self.rank == RankMode::GlitchFree {
            self.fuel_per_offer.min(120_000)
        } else {
            self.fuel_per_offer
        };
        if three_in || total_fuel != usize::MAX {
            let per_pass = (total_fuel / 6).max(6_000);
            for long_turns in [0u8, 1, 2] {
                for fork_fanout in [false, true] {
                    let mut sub_fuel = per_pass;
                    self.offer_mode(
                        cells,
                        pads,
                        depth,
                        timing,
                        fork_fanout,
                        long_turns,
                        &mut sub_fuel,
                    );
                    if self.best.is_some() {
                        return;
                    }
                }
            }
        } else {
            let mut sub_fuel = total_fuel;
            self.offer_mode(cells, pads, depth, timing, false, u8::MAX, &mut sub_fuel);
            if self.best.is_none() && sub_fuel > 0 {
                self.offer_mode(cells, pads, depth, timing, true, 2, &mut sub_fuel);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn offer_mode(
        &mut self,
        cells: &[Cell],
        pads: &[Output],
        depth: usize,
        timing: Timing,
        fork_fanout: bool,
        long_turns: u8,
        fuel: &mut usize,
    ) {
        let devices = cells.iter().filter(|c| c.is_device()).count();
        let Some(graph) = Graph::build(cells, pads, self.input_mode, self.barrel_c, fork_fanout)
        else {
            return;
        };
        let min_area = graph.nodes.len() as i32;
        if min_area > self.size.0 * self.size.1
            || !self.can_improve(devices, timing, min_area, graph.nodes.len())
        {
            return;
        }
        let root = graph.root;
        let mut poses = vec![None; graph.nodes.len()];
        // The entire design may be rotated without changing its cost.
        poses[root] = Some((Pos(0, 0, 0), West));
        let root_block = graph.nodes[root].block(West);
        let board = Layout(vec![(Pos(0, 0, 0), root_block)]);
        let mut grid = [None; GRID * GRID];
        grid[grid_idx(Pos(0, 0, 0)).unwrap()] = Some(root_block);
        Routing {
            graph,
            poses,
            board,
            grid,
            cells,
            pads,
            depth,
            devices,
            timing,
            fuel,
        }
        .walk(0, [0, 0, 0, 0], long_turns, self);
    }
}

const GRID: usize = 32;
const GRID_OFF: i32 = 16;

#[inline]
fn grid_idx(Pos(x, y, z): Pos) -> Option<usize> {
    if y != 0 {
        return None;
    }
    let gx = x + GRID_OFF;
    let gz = z + GRID_OFF;
    if (0..GRID as i32).contains(&gx) && (0..GRID as i32).contains(&gz) {
        Some((gz as usize) * GRID + (gx as usize))
    } else {
        None
    }
}

struct Routing<'a> {
    graph: Graph,
    poses: Vec<Option<(Pos, Dir)>>,
    board: Layout,
    grid: [Option<Block>; GRID * GRID],
    cells: &'a [Cell],
    pads: &'a [Output],
    depth: usize,
    devices: usize,
    timing: Timing,
    fuel: &'a mut usize,
}

impl Routing<'_> {
    #[inline]
    fn at(&self, p: Pos) -> Option<Block> {
        if let Some(idx) = grid_idx(p) {
            self.grid[idx]
        } else {
            self.board.at(p)
        }
    }

    #[inline]
    fn push_block(&mut self, p: Pos, b: Block) {
        self.board.0.push((p, b));
        if let Some(idx) = grid_idx(p) {
            self.grid[idx] = Some(b);
        }
    }

    #[inline]
    fn truncate(&mut self, mark: usize) {
        while self.board.0.len() > mark {
            let (p, _) = self.board.0.pop().unwrap();
            if let Some(idx) = grid_idx(p) {
                self.grid[idx] = None;
            }
        }
    }

    fn put(&mut self, p: Pos, b: Block, node: Option<usize>, shared_owner: Option<Pos>) -> bool {
        if let Some(old) = self.at(p) {
            if b == Solid && old == Solid {
                return true;
            }
            if shared_owner.is_some() && b == Wire && old == Wire {
                // Only share a wire driven solely by `shared_owner` (if known), with no other drivers.
                return DIRS.iter().all(|&d| {
                    let r = p.step(d);
                    Some(r) == shared_owner
                        || !self.at(r).is_some_and(|u| {
                            driver(u, d)
                                || u.dust()
                                || matches!(u, Solid | Conductor(_) | InputWire(_))
                        })
                });
            }
            return false;
        }
        // Never allow a device to output into a strongly powered perimeter input block
        // or into a dedicated Wire driven by one.
        if let Comparator(d, _) | Repeater(d) = b {
            let out = p.step(d.opposite());
            if matches!(self.at(out), Some(InputWire(_)))
                || (self.at(out).is_some_and(Block::dust)
                    && DIRS
                        .iter()
                        .any(|&d2| matches!(self.at(out.step(d2)), Some(InputWire(_)))))
            {
                return false;
            }
        }
        if matches!(b, Conductor(_))
            && DIRS.iter().any(|&d| {
                let q = p.step(d);
                self.at(q).is_some_and(Block::dust)
                    && DIRS
                        .iter()
                        .any(|&d2| matches!(self.at(q.step(d2)), Some(InputWire(_))))
            })
        {
            return false;
        }
        if matches!(b, InputWire(_))
            && DIRS.iter().any(|&d| {
                let q = p.step(d);
                self.at(q).is_some_and(|v| {
                    driver(v, d)
                        || v == Pad
                        || (v.dust()
                            && DIRS.iter().any(|&d2| {
                                let r = q.step(d2);
                                r != p
                                    && self.at(r).is_some_and(|u| {
                                        driver(u, d2)
                                            || u.dust()
                                            || matches!(u, Conductor(_) | InputWire(_))
                                    })
                            }))
                })
            })
        {
            return false;
        }
        if (b.dust() || b == Solid)
            && DIRS.iter().any(|&d| {
                let q = p.step(d);
                let Some(v) = self.at(q) else {
                    return false;
                };
                if matches!(v, InputWire(_)) {
                    if b == Solid || b == Pad {
                        return true;
                    }
                    // A Wire adjacent to InputWire may not also be driven by anything else.
                    return DIRS.iter().any(|&d2| {
                        let r = p.step(d2);
                        r != q
                            && self.at(r).is_some_and(|u| {
                                driver(u, d2)
                                    || u.dust()
                                    || matches!(u, Solid | Conductor(_) | InputWire(_))
                            })
                    });
                }
                if v.dust() && b.dust() {
                    return !self.graph.links.iter().any(|&(a, c)| {
                        (node == Some(a) && self.poses[c].is_some_and(|(x, _)| x == q))
                            || (node == Some(c) && self.poses[a].is_some_and(|(x, _)| x == q))
                    });
                }
                v.dust() || (b.dust() && v == Solid)
            })
        {
            return false;
        }
        self.push_block(p, b);
        true
    }

    fn flow_dir(
        &self,
        pads: Option<&[Pos]>,
        x: i32,
        z: i32,
        w: i32,
        h: i32,
        max_perp: Option<i32>,
    ) -> Option<Dir> {
        // Return a flow direction `d` (inputs on upstream edge, outputs on downstream edge).
        let check_dir = |d: Dir| -> bool {
            if let Some(pitch) = max_perp {
                let perp = if matches!(d, East | West) { h } else { w };
                if perp > pitch {
                    return false;
                }
            }
            let on_edge = |p: Pos, is_in: bool| match (d, is_in) {
                (East, true) | (West, false) => p.0 == x,
                (East, false) | (West, true) => p.0 == x + w - 1,
                (South, true) | (North, false) => p.2 == z,
                (South, false) | (North, true) => p.2 == z + h - 1,
            };
            if pads.is_some()
                && ((matches!(d, East | West) && w < 2) || (matches!(d, North | South) && h < 2))
            {
                return false;
            }
            if !self
                .graph
                .input_nodes
                .iter()
                .all(|&n| self.poses[n].is_none_or(|(p, _)| on_edge(p, true)))
            {
                return false;
            }
            if let Some(final_pads) = pads {
                final_pads.iter().all(|&p| on_edge(p, false))
            } else {
                self.graph.outputs.iter().enumerate().all(|(idx, &out)| {
                    self.pads[idx].loss > 0
                        || self.poses[out].is_none_or(|(p, _)| on_edge(p, false))
                })
            }
        };
        DIRS.into_iter().find(|&d| check_dir(d))
    }

    fn same_edge_ok(
        &self,
        check_inputs: bool,
        check_outputs: bool,
        pads: Option<&[Pos]>,
        bounds: [i32; 4],
    ) -> bool {
        let [x, x1, z, z1] = bounds;
        let on_edge = |p: Pos, edge: Dir| match edge {
            West => p.0 == x,
            East => p.0 == x1,
            North => p.2 == z,
            South => p.2 == z1,
        };
        if check_inputs
            && !DIRS.into_iter().any(|edge| {
                self.graph
                    .input_nodes
                    .iter()
                    .all(|&n| self.poses[n].is_none_or(|(p, _)| on_edge(p, edge)))
            })
        {
            return false;
        }
        if check_outputs
            && !DIRS.into_iter().any(|edge| {
                if let Some(final_pads) = pads {
                    final_pads.iter().all(|&p| on_edge(p, edge))
                } else {
                    self.graph.outputs.iter().enumerate().all(|(idx, &out)| {
                        self.pads[idx].loss > 0
                            || self.poses[out].is_none_or(|(p, _)| on_edge(p, edge))
                    })
                }
            })
        {
            return false;
        }
        true
    }

    fn walk(&mut self, i: usize, bounds: [i32; 4], long_turns: u8, best: &mut Placer) {
        if *self.fuel == 0 || best.remaining == 0 {
            return;
        }
        best.remaining -= 1;
        *self.fuel -= 1;
        let [x, x1, z, z1] = bounds;
        let (w, h) = (x1 - x + 1, z1 - z + 1);
        if !best.can_improve(self.devices, self.timing, w * h, self.board.0.len())
            || !(best.fits(w, h) || best.fits(h, w))
        {
            return;
        }
        // A pad or perimeter input wire already strictly inside the partial
        // rectangle can never become exposed as new blocks are added.
        for (index, &out) in self.graph.outputs.iter().enumerate() {
            if best.interior != Some(index)
                && self.pads[index].loss == 0
                && let Some((Pos(a, _, b), _)) = self.poses[out]
                && a != x
                && a != x1
                && b != z
                && b != z1
            {
                return;
            }
        }
        if best.perimeter_inputs {
            for &inp in &self.graph.input_nodes {
                if let Some((Pos(a, _, b), _)) = self.poses[inp]
                    && a != x
                    && a != x1
                    && b != z
                    && b != z1
                {
                    return;
                }
            }
        }
        let max_perp = best
            .tile
            .and_then(|t| (t.axis == TileAxis::Z).then_some(t.pitch));
        if best.flow && self.flow_dir(None, x, z, w, h, max_perp).is_none() {
            return;
        }
        if !best.flow
            && (best.same_edge_inputs || best.same_edge_outputs)
            && !self.same_edge_ok(best.same_edge_inputs, best.same_edge_outputs, None, bounds)
        {
            return;
        }
        let Some(&e) = self.graph.edges.get(i) else {
            let mut pads: Vec<_> = self
                .graph
                .outputs
                .iter()
                .map(|&i| self.poses[i].unwrap().0)
                .collect();
            self.route_outputs(0, &mut pads, best);
            return;
        };
        let head = match self.graph.nodes[e.from] {
            Node::Passive(_) | Node::Fork(_) => Port::Any,
            Node::Device(_) => Port::Output,
        };
        let forward = self.poses[e.from].is_some();
        let (start, end, src, dst) = if forward {
            (e.from, e.to, head, e.port)
        } else {
            (e.to, e.from, e.port, head)
        };
        let (p, facing) = self.poses[start].unwrap();
        let ext =
            |b: [i32; 4], q: Pos| [b[0].min(q.0), b[1].max(q.0), b[2].min(q.2), b[3].max(q.2)];
        let need_wire_for_side = matches!(
            self.graph.nodes[e.from],
            Node::Passive(InputWire(_)) | Node::Fork(_)
        ) && matches!(e.port, Port::Side);
        for d in src.options(facing) {
            let q = p.step(d);
            if !need_wire_for_side {
                self.connect(i, end, q, d.opposite(), dst, bounds, long_turns, best);
            }
            // Optional routing block. Solid is a straight through-block
            // read. A wire or strongly powered stone also allows a turn.
            let via = match (self.graph.nodes[e.from], self.graph.nodes[e.to]) {
                (Node::Passive(Source(_)), _) => Solid,
                (Node::Passive(InputWire(_)) | Node::Fork(_), Node::Device(_)) => Wire,
                (Node::Device(_), Node::Device(_)) => Wire,
                (Node::Device(_), Node::Passive(_)) => Conductor(d.opposite()),
                _ => continue,
            };
            let is_stone_via = matches!(
                self.graph.nodes[e.from],
                Node::Passive(InputWire(_)) | Node::Fork(_)
            );
            let bq = ext(bounds, q);
            for f in [d, d.sides()[0], d.sides()[1]] {
                if via == Solid && f != d {
                    continue;
                }
                let block = if !forward && matches!(via, Conductor(_)) {
                    Conductor(f)
                } else {
                    via
                };
                let mark = self.board.0.len();
                let shared_owner = if is_stone_via && block == Wire {
                    self.poses[e.from].map(|(pos, _)| pos).or(Some(q.step(f)))
                } else {
                    None
                };
                if self.put(q, block, None, shared_owner) {
                    self.connect(i, end, q.step(f), f.opposite(), dst, bq, long_turns, best);
                    self.truncate(mark);
                }
                if !is_stone_via && via == Wire && matches!(e.port, Port::Rear) {
                    let c = if !forward {
                        Conductor(f)
                    } else {
                        Conductor(d.opposite())
                    };
                    if self.put(q, c, None, None) {
                        self.connect(i, end, q.step(f), f.opposite(), dst, bq, long_turns, best);
                        self.truncate(mark);
                    }
                }
                if !is_stone_via && via == Wire && long_turns > 0 {
                    let qf = q.step(f);
                    let bqf = ext(bq, qf);
                    for g in [f, f.sides()[0], f.sides()[1]] {
                        let (a, b) = if forward {
                            (Conductor(d.opposite()), Wire)
                        } else {
                            (Wire, Conductor(g))
                        };
                        if self.put(q, a, None, None) && self.put(qf, b, None, None) {
                            self.connect(
                                i,
                                end,
                                qf.step(g),
                                g.opposite(),
                                dst,
                                bqf,
                                long_turns - 1,
                                best,
                            );
                        }
                        self.truncate(mark);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn connect(
        &mut self,
        i: usize,
        end: usize,
        p: Pos,
        dir: Dir,
        port: Port,
        bounds: [i32; 4],
        long_turns: u8,
        best: &mut Placer,
    ) {
        if let Some((q, facing)) = self.poses[end] {
            if p == q && port.options(facing).any(|d| d == dir) {
                self.walk(i + 1, bounds, long_turns, best);
            }
            return;
        }
        let next_bounds = [
            bounds[0].min(p.0),
            bounds[1].max(p.0),
            bounds[2].min(p.2),
            bounds[3].max(p.2),
        ];
        let node = self.graph.nodes[end];
        for f in port.options(dir) {
            let mark = self.board.0.len();
            if self.put(p, node.block(f), Some(end), None) {
                self.poses[end] = Some((p, f));
                // Keep attenuation runs straight. Otherwise every extra
                // unit of requested loss could triple the route count.
                if self.graph.links.windows(2).all(|pair| {
                    let (a, b) = pair[0];
                    let (_, c) = pair[1];
                    let [Some((u, _)), Some((v, _)), Some((w, _))] =
                        [a, b, c].map(|n| self.poses[n])
                    else {
                        return true;
                    };
                    u.0 + w.0 == 2 * v.0 && u.2 + w.2 == 2 * v.2
                }) {
                    self.walk(i + 1, next_bounds, long_turns, best);
                }
                self.poses[end] = None;
                self.truncate(mark);
            }
            if !matches!(node, Node::Device(_)) {
                break;
            }
        }
    }

    fn isolated(&self) -> bool {
        for (i, cell) in self.cells.iter().enumerate() {
            if !cell.is_device() {
                continue;
            }
            let (p, dir) = self.poses[i].unwrap();
            let taps = dir
                .sides()
                .into_iter()
                .filter(|&d| self.at(p.step(d)).is_some_and(|b| b.dust() || driver(b, d)))
                .count();
            let expected = match cell {
                Cell::Dual(..) => 2,
                Cell::Logic(_) => 1,
                _ => 0,
            };
            if taps != expected {
                return false;
            }
        }
        self.board.0.iter().all(|&(p, b)| {
            if b == Solid {
                return DIRS
                    .into_iter()
                    .all(|d| !self.at(p.step(d)).is_some_and(|b| driver(b, d)));
            }
            if !matches!(b, Conductor(_)) {
                return true;
            }
            // A powered stone can fan out to dust and rear ports simultaneously,
            // as long as no container sits behind it and no dust touching it is
            // externally driven (checked by settled.rs).
            DIRS.into_iter().all(|d| {
                let rear = d.opposite();
                !self.at(p.step(d)).is_some_and(|b| driver(b, rear))
                    || !matches!(self.at(p.step(rear)), Some(Source(_) | Barrel(_)))
            })
        })
    }

    // The first wire of an output run is at full power and can still
    // supply internal consumers.
    fn route_outputs(&mut self, index: usize, pads: &mut [Pos], best: &mut Placer) {
        let Some(output) = self.pads.get(index) else {
            self.finish(pads, best);
            return;
        };
        if output.loss == 0 {
            self.route_outputs(index + 1, pads, best);
            return;
        }
        let start = pads[index];
        let mark = self.board.0.len();
        for d in DIRS {
            let mut p = start;
            for n in 1..=output.loss {
                let q = p.step(d);
                if self.at(q).is_some()
                    || DIRS.iter().any(|&f| {
                        let r = q.step(f);
                        r != p
                            && self.at(r).is_some_and(|b| {
                                b.dust() || matches!(b, Solid | Conductor(_) | InputWire(_))
                            })
                    })
                {
                    break;
                }
                p = q;
                if n == output.loss {
                    self.push_block(p, Pad);
                    pads[index] = p;
                    self.route_outputs(index + 1, pads, best);
                    pads[index] = start;
                } else {
                    self.push_block(p, Wire);
                }
            }
            self.truncate(mark);
        }
    }

    fn finish(&self, pads: &[Pos], best: &mut Placer) {
        let (Pos(x, _, z), Pos(w, _, h)) = self.board.bounds();
        let sc = score_of(
            best.rank,
            self.devices,
            self.timing,
            w * h,
            0,
            self.board.0.len(),
        );
        if sc >= best.best_score
            || !(best.fits(w, h) || best.fits(h, w))
            || pads.iter().enumerate().any(|(i, &Pos(a, _, b))| {
                best.interior != Some(i) && a != x && a != x + w - 1 && b != z && b != z + h - 1
            })
            || (best.perimeter_inputs
                && self.graph.input_nodes.iter().any(|&inp| {
                    let Pos(a, _, b) = self.poses[inp].unwrap().0;
                    a != x && a != x + w - 1 && b != z && b != z + h - 1
                }))
            || !self.isolated()
        {
            return;
        }
        if !best.flow
            && (best.same_edge_inputs || best.same_edge_outputs)
            && !self.same_edge_ok(
                best.same_edge_inputs,
                best.same_edge_outputs,
                Some(pads),
                [x, x + w - 1, z, z + h - 1],
            )
        {
            return;
        }
        let max_perp = best
            .tile
            .and_then(|t| (t.axis == TileAxis::Z).then_some(t.pitch));
        let flow_dir = if best.flow {
            let Some(d) = self.flow_dir(Some(pads), x, z, w, h, max_perp) else {
                return;
            };
            Some(d)
        } else {
            None
        };
        let mut layout = self.board.clone();
        for node in &self.graph.nodes {
            if let Node::Fork(source) = *node {
                let (p, d) = self.poses[source].unwrap();
                let q = p.step(d.opposite());
                layout.0.iter_mut().find(|(pos, _)| *pos == q).unwrap().1 = Conductor(d);
            }
        }
        let mut first = pads[0];
        if let Some(d) = flow_dir {
            // Rotate so inputs sit on the West edge and outputs sit on the East edge.
            let turns = match d {
                East => 0,
                South => 3,
                West => 2,
                North => 1,
            };
            for _ in 0..turns {
                layout.rotate();
                first = first.rotate();
            }
            let (_, Pos(fw, _, fh)) = layout.bounds();
            if let Some(pitch) = best.input_pitch {
                let mut z = layout
                    .0
                    .iter()
                    .filter_map(|(p, b)| matches!(b, InputWire(_)).then_some(p.2));
                if z.next()
                    .zip(z.next())
                    .is_none_or(|(a, b)| a.abs_diff(b) != pitch)
                {
                    return;
                }
            }
            if !best.fits(fw, fh) {
                return;
            }
            if layout.pads()[0] != first {
                layout.flip_z();
            }
        } else {
            if !best.fits(w, h) {
                layout.rotate();
                first = first.rotate();
            }
            // A half turn reverses pad order in the structure's row-major scan.
            if layout.pads()[0] != first {
                layout.rotate();
                layout.rotate();
            }
        }
        if let Some(tile) = best.tile
            && check_unchained(&layout, tile).is_err()
        {
            return;
        }
        let Ok((depth, phys_timing)) =
            rank_layout(&layout, best.targets, best.rank == RankMode::GlitchFree)
        else {
            return;
        };
        if depth != self.depth {
            return;
        }
        let real_score = score_of(
            best.rank,
            self.devices,
            phys_timing,
            w * h,
            non_direct_diodes(&layout),
            layout.0.len(),
        );
        if real_score >= best.best_score {
            return;
        }
        best.best_score = real_score;
        best.best = Some(Design {
            layout,
            depth: self.depth,
            timing: phys_timing,
            devices: self.devices,
            cells: self.cells.to_vec(),
            pads: self.pads.to_vec(),
        });
    }
}
