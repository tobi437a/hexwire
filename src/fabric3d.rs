//! Bounded spatial placement of the same connected graphs as the planar router.
//! All templates run from producer to consumer. Compile them once in the
//! traversal direction, so the hot loop only translates and tests positions.
use super::{DIRS, Edge, Graph, Node, Placer, Port};
use crate::{
    design::{Cell, Design, Output, RankMode, Score},
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Footprint, Layout, Pos,
    },
    physical::Compiled,
    settled::{Timing, driver, plans},
    tile::{TileAxis, check_unchained},
};

const ORIGIN: Pos = Pos(0, 0, 0);

pub(crate) fn score(
    rank: RankMode,
    devices: usize,
    t: Timing,
    area: i32,
    height: i32,
    blocks: usize,
) -> Score {
    let a = area as u32;
    let volume = (area * height) as u32;
    if rank == RankMode::Floor {
        return rank.score(t, devices, [a, volume, blocks as u32]);
    }
    if rank == RankMode::Compact {
        return (
            Default::default(),
            [
                devices as u32,
                a,
                volume,
                t.worst as u32,
                t.total,
                blocks as u32,
            ],
        );
    }
    rank.score(t, devices, [volume, a, blocks as u32])
}

pub(crate) struct Search {
    height: i32,
    best: Score,
    floor: Timing,
    remaining: usize,
    last_devs: usize,
    pub(crate) pass_scale: usize,
    pool: usize,
}

impl Search {
    pub fn new(height: i32, targets: &[Vec<u8>], effort: usize) -> Self {
        // The router forbids external input stone touching an output pad.
        // Every change must pass at least one diode, including on wire builds.
        let batches = plans(targets[0].len());
        let changes: usize = batches
            .iter()
            .map(|p| {
                (0..512)
                    .filter(|&i| targets.iter().any(|t| t[p.prev[i]] != t[p.curr[i]]))
                    .count()
            })
            .sum();
        let floor = Timing {
            worst: if changes > 0 { 2 } else { 0 },
            total: 2 * changes as u32,
            trials: batches.len() as u32 * 512,
            glitches: Default::default(),
        };
        Self {
            height,
            best: crate::design::MAX_SCORE,
            floor,
            remaining: 5_000_000 * effort,
            last_devs: 0,
            pass_scale: 1,
            pool: 5_000_000 * effort,
        }
    }

    pub fn offer(&mut self, placer: &mut Placer, cells: &[Cell], pads: &[Output], depth: usize) {
        let devices = cells.iter().filter(|c| c.is_device()).count();
        if placer.best.is_none() && devices > self.last_devs {
            self.remaining = self.pool * self.pass_scale;
            self.last_devs = devices;
        }
        if self.remaining == 0
            || score(placer.rank, devices, self.floor, 1, 2, devices) >= self.best
        {
            return;
        }
        let walls = placer.walls
            && cells
                .iter()
                .any(|c| matches!(c,Cell::Torch(r) if *r != crate::circuit::ZERO));
        for (forks, wall) in [(false, false), (false, true), (true, false), (true, true)] {
            if wall && !walls {
                continue;
            }
            let Some(mut graph) =
                Graph::build(cells, pads, placer.input_mode, placer.barrel_c, forks)
            else {
                continue;
            };
            graph.wall = wall;
            if forks && !graph.nodes.iter().any(|n| matches!(n, Node::Fork)) {
                continue;
            }
            // An output tail has an exact number of lossy dust steps, just
            // like a buffer. Permit a change of elevation on any of them.
            for (i, pad) in pads.iter().enumerate() {
                for step in 1..=pad.loss {
                    let from = graph.outputs[i];
                    let to = graph.add(if step == pad.loss { Pad } else { Wire });
                    graph.links.push((from, to));
                    graph.join(from, to);
                    graph.outputs[i] = to;
                }
            }
            let root = graph.root;
            let block = graph.oriented(root, West);
            let mut poses = vec![None; graph.nodes.len()];
            poses[root] = Some((ORIGIN, West));
            let steps = compile(&graph);
            let mut board = Board::new(placer.size, self.height);
            board.push(ORIGIN, block);
            let mut router = Router {
                poses,
                board,
                graph,
                steps,
                cells,
                pads,
                devices,
                depth,
                space: self,
                placer,
                fuel: 0,
            };
            // Iterative deepening keeps a failed planar prefix from spending
            // the entire budget on one vertical detour. Count layer changes,
            // not layers: a bridge needs both an ascent and a descent.
            let scale = router.space.pass_scale;
            for (changes, allowance) in [
                (0, 12_000 * scale),
                (1, 24_000 * scale),
                (2, 60_000 * scale),
                (3, 60_000 * scale),
                (4, 60_000 * scale),
            ] {
                if router.space.remaining == 0 || (changes > 0 && router.space.height == 2) {
                    break;
                }
                let budget = router.space.remaining.min(allowance);
                router.fuel = budget;
                router.walk(0, Bounds::root(), changes);
                router.space.remaining -= budget - router.fuel;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Move {
    dest: Pos,
    facing: Dir,
    via: [Option<(Pos, Block)>; 2],
}

struct Step {
    start: usize,
    end: usize,
    moves: [Vec<Move>; 4],
}

fn translate(Pos(x, y, z): Pos, Pos(dx, dy, dz): Pos) -> Pos {
    Pos(x + dx, y + dy, z + dz)
}

fn compile(graph: &Graph) -> Vec<Step> {
    let mut placed = vec![false; graph.nodes.len()];
    placed[graph.root] = true;
    graph
        .edges
        .iter()
        .map(|&e| {
            let forward = placed[e.from];
            let (start, end) = if forward {
                (e.from, e.to)
            } else {
                (e.to, e.from)
            };
            debug_assert!(placed[start]);
            placed[end] = true;
            let mut moves: [Vec<Move>; 4] = std::array::from_fn(|_| vec![]);
            routes(graph, e, |first, last, mut dest, mut via| {
                if !forward {
                    dest = Pos(-dest.0, -dest.1, -dest.2);
                    for (p, _) in via.iter_mut().flatten() {
                        *p = translate(*p, dest);
                    }
                }
                let source = if matches!(graph.nodes[e.from], Node::Device(_))
                    && !matches!(graph.nodes[e.from], Node::Device(Cell::Torch(_)))
                {
                    first.opposite()
                } else {
                    West
                };
                // Standing torches have no horizontal orientation.
                let target_port = if graph.wall_torch(e.to) {
                    Port::Rear
                } else if matches!(graph.nodes[e.to], Node::Device(Cell::Torch(_))) {
                    Port::Any
                } else {
                    e.port
                };
                for target in target_port.options(last.opposite()) {
                    let (start_dir, facing) = if forward {
                        (source, target)
                    } else {
                        (target, source)
                    };
                    // A wall torch emits on every free side. Its input edge
                    // determines the support independently of output direction.
                    if graph.wall_torch(e.from) {
                        for support in DIRS {
                            if forward {
                                moves[support as usize].push(Move { dest, facing, via });
                            } else {
                                moves[start_dir as usize].push(Move {
                                    dest,
                                    facing: support,
                                    via,
                                });
                            }
                        }
                    } else {
                        moves[start_dir as usize].push(Move { dest, facing, via });
                    }
                    if matches!(target_port, Port::Any) {
                        break;
                    }
                }
            });
            // Stable ordering across all directions, even when traversing backwards.
            for list in &mut moves {
                list.sort_by_key(|m| (m.dest.1 != 0, m.via.iter().flatten().count()));
            }
            Step { start, end, moves }
        })
        .collect()
}

// The first and last directions describe horizontal diode ports only.
// Vertical ends and standing torches have no horizontal facing.
fn routes(g: &Graph, e: Edge, mut add: impl FnMut(Dir, Dir, Pos, [Option<(Pos, Block)>; 2])) {
    let (src, dst) = (g.nodes[e.from], g.nodes[e.to]);
    let input = matches!(src, Node::Passive(InputWire(_)) | Node::Fork);
    let device = matches!(src, Node::Device(_));
    let dust = matches!(src, Node::Passive(Wire | Pad));
    let out = matches!(dst, Node::Passive(Wire | Pad));
    let torch = matches!(src, Node::Device(Cell::Torch(_)));
    if g.wall_torch(e.to) {
        for d in DIRS {
            let base = ORIGIN.step(d);
            if input {
                add(d, d, base, [None, None]);
            } else if (device && !torch) || dust {
                for f in [d, d.sides()[0], d.sides()[1]] {
                    add(d, f, base.step(f), [Some((base, Solid)), None]);
                }
            }
        }
        return;
    }
    if matches!(dst, Node::Device(Cell::Torch(_))) {
        // A powered input stone or an insulated constant base is already
        // the support. A diode or dust line must power a separate block.
        if input || matches!(src, Node::Passive(TopSlab)) {
            add(West, West, ORIGIN.above(), [None, None]);
        } else if torch {
            add(
                West,
                West,
                ORIGIN.above().above(),
                [Some((ORIGIN.above(), Solid)), None],
            );
        } else if device || dust {
            for d in DIRS {
                let base = ORIGIN.step(d);
                add(d, d, base.above(), [Some((base, Solid)), None]);
            }
        }
        return;
    }
    if torch {
        let cap = ORIGIN.above();
        let stone = [Some((cap, Solid)), None];
        if matches!(dst, Node::Fork) {
            add(West, West, cap, [None, None]);
            return;
        }
        if out {
            add(West, West, cap.above(), stone);
        }
        for d in DIRS {
            let q = ORIGIN.step(d);
            if out || matches!(e.port, Port::Rear) {
                add(d, d, q, [None, None]);
                add(d, d, cap.step(d), stone);
            }
            // Comparator sides need the dust tap even beside a lit torch.
            if matches!(dst, Node::Device(_)) {
                for f in [d, d.sides()[0], d.sides()[1]] {
                    add(d, f, q.step(f), [Some((q, Wire)), None]);
                }
            }
        }
        return;
    }
    let loss = g.links.contains(&(e.from, e.to));
    for d in DIRS {
        let q = ORIGIN.step(d);
        if !(input && matches!(e.port, Port::Side)) && (!dust || !out || loss) {
            add(d, d, q, [None, None]);
        }
        if loss {
            for r in [q.above(), q.below()] {
                add(d, d, r, [None, None]);
            }
            // A top slab permits a one-way rise, including two-column
            // ladders where the next support sits above the lower dust.
            if matches!(dst, Node::Passive(Wire)) {
                add(d, d, q.above(), [Some((q, TopSlab)), None]);
            }
        }
        if matches!(src, Node::Passive(Source(_) | Barrel(_))) {
            add(d, d, q.step(d), [Some((q, Solid)), None]);
        }
        for f in [d, d.sides()[0], d.sides()[1]] {
            let r = q.step(f);
            if (device || input) && matches!(dst, Node::Device(_)) {
                add(d, f, r, [Some((q, Wire)), None]);
            }
            if device && (out || matches!(e.port, Port::Rear)) {
                add(d, f, r, [Some((q, Conductor)), None]);
            }
            if device && matches!(dst, Node::Device(_)) {
                let stone = Some((q, Conductor));
                for last in [f, f.sides()[0], f.sides()[1]] {
                    add(d, last, r.step(last), [stone, Some((r, Wire))]);
                }
                // A strongly powered stone fans out vertically, retaining
                // the full strength at the first piece of dust.
                for v in [q.above(), q.below()] {
                    add(d, f, v.step(f), [stone, Some((v, Wire))]);
                }
            }
            if (device || input) && matches!(e.port, Port::Rear) {
                // A comparator may read the weakly powered support of dust.
                add(d, f, q.below().step(f), [Some((q, Wire)), None]);
                // Dust pointing into a stone can also feed a rear port.
                for last in [f, f.sides()[0], f.sides()[1]] {
                    add(d, last, r.step(last), [Some((q, Wire)), Some((r, Solid))]);
                }
            }
        }
        if device && out {
            for v in [q.above(), q.below()] {
                add(d, d, v, [Some((q, Conductor)), None]);
            }
        }
        if input && matches!(dst, Node::Device(_)) {
            for v in [ORIGIN.above(), ORIGIN.below()] {
                add(d, d, v.step(d), [Some((v, Wire)), None]);
            }
        }
        if dust && matches!(e.port, Port::Rear) {
            add(d, d, q.below(), [None, None]);
        }
    }
    if input && out {
        for v in [ORIGIN.above(), ORIGIN.below()] {
            add(West, West, v, [None, None]);
        }
    }
}

// Dense, reversible occupancy. Only explicit blocks are installed here.
// Validate implicit supports in either insertion order, before recursing.
struct Board {
    layout: Layout,
    index: Vec<u16>,
    radius: i32,
    up: i32,
}

impl Board {
    fn new(size: Footprint, height: i32) -> Self {
        let radius = size.0.max(size.1) - 1;
        let up = height - 1;
        Self {
            layout: Layout::default(),
            radius,
            up,
            index: vec![0; ((2 * radius + 1).pow(2) * (2 * up + 1)) as usize],
        }
    }

    fn slot(&self, Pos(x, y, z): Pos) -> Option<usize> {
        if x.abs() > self.radius || z.abs() > self.radius || y.abs() > self.up {
            return None;
        }
        let side = 2 * self.radius + 1;
        Some((((y + self.up) * side + z + self.radius) * side + x + self.radius) as usize)
    }

    fn at(&self, p: Pos) -> Option<Block> {
        let id = self.index[self.slot(p)?];
        if id == 0 {
            None
        } else {
            Some(self.layout.0[id as usize - 1].1)
        }
    }

    fn push(&mut self, p: Pos, b: Block) -> bool {
        let Some(slot) = self.slot(p) else {
            return false;
        };
        if self.index[slot] != 0
            || self.at(p.below()).is_some_and(|s| !b.can_rest_on(s))
            || self.at(p.above()).is_some_and(|top| !top.can_rest_on(b))
        {
            return false;
        }
        // External input stones must not be driven internally or shorted
        // directly into output pads, even across a layer boundary.
        if matches!(b, InputWire(_) | Pad) {
            for q in DIRS
                .map(|d| p.step(d))
                .into_iter()
                .chain([p.above(), p.below()])
            {
                if matches!(
                    (b, self.at(q)),
                    (InputWire(_), Some(Pad)) | (Pad, Some(InputWire(_)))
                ) {
                    return false;
                }
            }
        }
        if matches!(b, InputWire(_))
            && DIRS
                .into_iter()
                .any(|d| self.at(p.step(d)).is_some_and(|a| driver(a, d)))
        {
            return false;
        }
        if let Comparator(d, _) | Repeater(d, _) = b
            && matches!(self.at(p.step(d.opposite())), Some(InputWire(_)))
        {
            return false;
        }
        self.layout.0.push((p, b));
        self.index[slot] = self.layout.0.len() as u16;
        true
    }

    fn truncate(&mut self, mark: usize) {
        while self.layout.0.len() > mark {
            let (p, _) = self.layout.0.pop().unwrap();
            let slot = self.slot(p).unwrap();
            self.index[slot] = 0;
        }
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: Pos,
    hi: Pos,
    // Once a block or facing breaks the root axis reflection, its mirror
    // is redundant. Never reflect Y: supports and power are asymmetric.
    handed: bool,
}

impl Bounds {
    fn root() -> Self {
        Self {
            lo: ORIGIN.below(),
            hi: ORIGIN,
            handed: false,
        }
    }
    fn extend(&mut self, p: Pos, b: Block) -> bool {
        if !self.handed {
            if p.2 != 0 {
                if p.2 < 0 {
                    return false;
                }
                self.handed = true;
            } else if let Comparator(d, _) | Repeater(d, _) = b {
                if d == North {
                    return false;
                }
                self.handed = d == South;
            }
        }
        self.lo.0 = self.lo.0.min(p.0);
        self.lo.1 = self.lo.1.min(p.1 - i32::from(b.needs_floor()));
        self.lo.2 = self.lo.2.min(p.2);
        self.hi.0 = self.hi.0.max(p.0);
        self.hi.1 = self.hi.1.max(p.1);
        self.hi.2 = self.hi.2.max(p.2);
        true
    }

    fn size(self) -> Pos {
        Pos(
            self.hi.0 - self.lo.0 + 1,
            self.hi.1 - self.lo.1 + 1,
            self.hi.2 - self.lo.2 + 1,
        )
    }
    fn edge(self, p: Pos) -> bool {
        p.0 == self.lo.0 || p.0 == self.hi.0 || p.2 == self.lo.2 || p.2 == self.hi.2
    }
}

struct Router<'a, 'b> {
    poses: Vec<Option<(Pos, Dir)>>,
    board: Board,
    graph: Graph,
    steps: Vec<Step>,
    cells: &'a [Cell],
    pads: &'a [Output],
    devices: usize,
    depth: usize,
    space: &'a mut Search,
    placer: &'a mut Placer<'b>,
    fuel: usize,
}

impl Router<'_, '_> {
    fn viable(&self, bounds: Bounds) -> bool {
        let Pos(w, h, l) = bounds.size();
        if h > self.space.height || !(self.placer.fits(w, l) || self.placer.fits(l, w)) {
            return false;
        }
        let blocks = self.board.layout.0.len().max(self.graph.nodes.len());
        let area = (w * l).max(blocks.div_ceil(self.space.height as usize) as i32);
        if score(
            self.placer.rank,
            self.devices,
            self.space.floor,
            area,
            h,
            blocks,
        ) >= self.space.best
        {
            return false;
        }
        // Expanding a box cannot expose a port already strictly inside.
        let exposed = |&i: &usize| self.poses[i].is_none_or(|(p, _)| bounds.edge(p));
        if self.placer.perimeter_inputs && !self.graph.input_nodes.iter().all(exposed) {
            return false;
        }
        if self
            .graph
            .outputs
            .iter()
            .enumerate()
            .any(|(i, node)| self.placer.interior != Some(i) && !exposed(node))
        {
            return false;
        }
        let on = |i: usize, edge| {
            self.poses[i].is_none_or(|(p, _)| match edge {
                West => p.0 == bounds.lo.0,
                East => p.0 == bounds.hi.0,
                North => p.2 == bounds.lo.2,
                South => p.2 == bounds.hi.2,
            })
        };
        if self.placer.flow {
            let max_perp = self
                .placer
                .tile
                .and_then(|t| (t.axis == TileAxis::Z).then_some(t.pitch));
            return DIRS.into_iter().any(|d| {
                if let Some(pitch) = max_perp {
                    let perp = if matches!(d, West | East) { l } else { w };
                    if perp > pitch {
                        return false;
                    }
                }
                let inputs_ok = if self.placer.flow_a_only {
                    self.graph.input_nodes.iter().all(|&i| {
                        !matches!(
                            self.graph.nodes[i],
                            Node::Passive(InputWire(crate::circuit::A))
                        ) || on(i, d)
                    })
                } else {
                    self.graph.input_nodes.iter().all(|&i| on(i, d))
                };
                let outputs_ok = if self.placer.flow_a_only {
                    on(self.graph.outputs[0], d.opposite())
                } else {
                    self.graph.outputs.iter().all(|&i| on(i, d.opposite()))
                };
                inputs_ok && outputs_ok
            });
        }
        if self.placer.seam_free_a {
            // Require InputWire(A) on some edge where O1 does not share that edge
            // exclusively, so Stage 1's seam never buries Stage 2's value output.
            let a_pose = self.graph.input_nodes.iter().find_map(|&i| {
                matches!(
                    self.graph.nodes[i],
                    Node::Passive(InputWire(crate::circuit::A))
                )
                .then(|| self.poses[i])
                .flatten()
            });
            if let Some((a, _)) = a_pose {
                let o1 = self.graph.outputs[0];
                let ok = DIRS.into_iter().any(|d| {
                    let a_on = match d {
                        West => a.0 == bounds.lo.0,
                        East => a.0 == bounds.hi.0,
                        North => a.2 == bounds.lo.2,
                        South => a.2 == bounds.hi.2,
                    };
                    a_on && self.poses[o1].is_none_or(|(p, _)| match d {
                        West => p.0 > a.0 || p.2 == bounds.lo.2 || p.2 == bounds.hi.2,
                        East => p.0 < a.0 || p.2 == bounds.lo.2 || p.2 == bounds.hi.2,
                        North => p.2 > a.2 || p.0 == bounds.lo.0 || p.0 == bounds.hi.0,
                        South => p.2 < a.2 || p.0 == bounds.lo.0 || p.0 == bounds.hi.0,
                    })
                });
                if !ok {
                    return false;
                }
            }
        }
        if self.placer.same_edge_inputs
            && !DIRS
                .into_iter()
                .any(|d| self.graph.input_nodes.iter().all(|&i| on(i, d)))
        {
            return false;
        }
        if self.placer.same_edge_outputs
            && !DIRS
                .into_iter()
                .any(|d| self.graph.outputs.iter().all(|&i| on(i, d)))
        {
            return false;
        }
        true
    }

    fn walk(&mut self, index: usize, bounds: Bounds, left: usize) {
        if !self.viable(bounds) {
            return;
        }
        if index == self.steps.len() {
            if left == 0 {
                self.finish(bounds);
            }
            return;
        }
        if left > self.steps.len() - index {
            return;
        }
        let step = &self.steps[index];
        let (p, dir) = self.poses[step.start].unwrap();
        let end = step.end;
        let previous = self.poses[end];
        let mark = self.board.layout.0.len();
        for k in 0..step.moves[dir as usize].len() {
            if self.fuel == 0 {
                return;
            }
            let m = self.steps[index].moves[dir as usize][k];
            let change = usize::from(m.dest.1 != 0);
            if change > left {
                break;
            }
            let dest = translate(p, m.dest);
            if previous.is_some_and(|old| old != (dest, m.facing)) {
                continue;
            }
            self.fuel -= 1;
            let mut next = bounds;
            let via_ok = m.via.into_iter().flatten().all(|(delta, block)| {
                let q = translate(p, delta);
                if matches!(block, Wire | Solid) && self.board.at(q) == Some(block) {
                    return true;
                }
                next.extend(q, block) && self.board.push(q, block)
            });
            let b = self.graph.oriented(end, m.facing);
            if via_ok && (previous.is_some() || (next.extend(dest, b) && self.board.push(dest, b)))
            {
                self.poses[end] = Some((dest, m.facing));
                self.walk(index + 1, next, left - change);
                self.poses[end] = previous;
            }
            self.board.truncate(mark);
        }
    }

    fn finish(&mut self, bounds: Bounds) {
        let Pos(w, _, l) = bounds.size();
        let mut pads: Vec<_> = self
            .graph
            .outputs
            .iter()
            .map(|&i| self.poses[i].unwrap().0)
            .collect();
        let mut inputs: Vec<_> = self
            .graph
            .input_nodes
            .iter()
            .filter(|&&i| {
                !self.placer.flow_a_only
                    || matches!(
                        self.graph.nodes[i],
                        Node::Passive(InputWire(crate::circuit::A))
                    )
            })
            .map(|&i| self.poses[i].unwrap().0)
            .collect();
        let mut a_pos = self.graph.input_nodes.iter().find_map(|&i| {
            matches!(
                self.graph.nodes[i],
                Node::Passive(InputWire(crate::circuit::A))
            )
            .then(|| self.poses[i].unwrap().0)
        });
        // Restore the orientation required by footprint, flow and row-major
        // pad order only at the leaf. The root was fixed facing west.
        let mut lo = bounds.lo;
        let mut hi = bounds.hi;
        let mut turns = 0;
        let flip = loop {
            if self.placer.fits(hi.0 - lo.0 + 1, hi.2 - lo.2 + 1)
                && self
                    .placer
                    .tile
                    .is_none_or(|t| t.axis != TileAxis::Z || hi.2 - lo.2 < t.pitch)
                && (!self.placer.flow
                    || (hi.0 > lo.0
                        && inputs.iter().all(|p| p.0 == lo.0)
                        && if self.placer.flow_a_only {
                            pads[0].0 == hi.0
                        } else {
                            pads.iter().all(|p| p.0 == hi.0)
                        }))
                && (!self.placer.seam_free_a
                    || a_pos.is_some_and(|a| {
                        a.0 == lo.0 && (pads[0].0 > lo.0 || pads[0].2 == lo.2 || pads[0].2 == hi.2)
                    }))
                && (!self.placer.same_edge_inputs || inputs.iter().all(|p| p.0 == lo.0))
                && (!self.placer.same_edge_outputs
                    || self.placer.flow
                    || pads.iter().all(|p| p.0 == hi.0))
            {
                let ordered = |flip: bool| {
                    pads.windows(2).all(|pair| {
                        let key = |p: Pos| {
                            if flip {
                                p.flip_z().scan_order()
                            } else {
                                p.scan_order()
                            }
                        };
                        key(pair[0]) < key(pair[1])
                    })
                };
                if ordered(false) {
                    break false;
                }
                if ordered(true) {
                    break true;
                }
            }
            turns += 1;
            if turns == 4 {
                return;
            }
            (lo, hi) = (Pos(-hi.2, lo.1, lo.0), Pos(-lo.2, hi.1, hi.0));
            for p in inputs.iter_mut().chain(&mut pads) {
                *p = p.rotate();
            }
            if let Some(a) = &mut a_pos {
                *a = a.rotate();
            }
        };
        let mut layout = self.board.layout.clone();
        for _ in 0..turns {
            layout.rotate();
        }
        if flip {
            layout.flip_z();
        }
        if let Some(tile) = self.placer.tile
            && check_unchained(&layout, tile).is_err()
        {
            return;
        }
        let Ok(compiled) = Compiled::build(&layout, self.pads.len()) else {
            return;
        };
        let depth = compiled.levels.len();
        if depth != self.depth {
            return;
        }
        let h = compiled.grid.size.1;
        let blocks = compiled.grid.cells.len();
        let key = |t| score(self.placer.rank, self.devices, t, w * l, h, blocks);
        let Ok(timing) = compiled.ranked(
            self.placer.targets,
            self.placer.rank == RankMode::GlitchFree,
            |t| key(t) < self.space.best,
        ) else {
            return;
        };
        self.space.best = key(timing);
        let design = Design {
            layout,
            depth,
            timing,
            devices: self.devices,
            cells: self.cells.to_vec(),
            pads: self.pads.to_vec(),
        };
        crate::design::report_progress(&design, self.placer.targets);
        self.placer.best = Some(design);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        circuit::{A, B},
        search::table,
    };

    #[test]
    fn move_order_survives_backwards_traversal() {
        for root in [0, 1] {
            let g = Graph {
                root,
                nodes: vec![Node::Device(Cell::Read(A)), Node::Device(Cell::Read(B))],
                edges: vec![Edge {
                    from: 0,
                    to: 1,
                    port: Port::Rear,
                }],
                ..Graph::default()
            };
            let steps = compile(&g);
            assert_eq!(steps[0].start, root);
            for moves in &steps[0].moves {
                let class = |m: &Move| {
                    if m.dest.1 != 0 {
                        2
                    } else if m.via[0].is_some() {
                        1
                    } else {
                        0
                    }
                };
                let classes: Vec<_> = moves.iter().map(class).collect();
                assert!(classes.is_sorted());
                assert!(classes.contains(&0) && classes.contains(&1) && classes.contains(&2));
            }
        }
    }

    #[test]
    fn reflection_is_broken_once_and_never_along_y() {
        for y in [-1, 1] {
            let mut bounds = Bounds::root();
            assert!(bounds.extend(Pos(1, y, 0), Wire));
            assert!(!bounds.extend(Pos(2, y, -1), Wire));
            assert!(bounds.extend(Pos(2, y, 1), Wire));
            assert!(bounds.extend(Pos(2, y, -1), Wire));
        }
        let mut bounds = Bounds::root();
        assert!(!bounds.extend(Pos(1, 0, 0), Repeater(North, 1)));
        assert!(bounds.extend(Pos(1, 0, 0), Repeater(South, 1)));
        assert!(bounds.extend(Pos(2, 0, -1), Wire));
    }

    #[test]
    fn rollback_restores_support_and_driver_constraints() {
        let mut board = Board::new(Footprint(3, 3), 4);
        assert!(board.push(ORIGIN, Wire));
        assert!(!board.push(ORIGIN.above(), Pad));
        board.truncate(0);
        assert!(board.push(ORIGIN.above(), Pad));
        assert!(!board.push(ORIGIN, Wire));
        assert!(board.push(ORIGIN, Solid));
        board.truncate(0);
        assert!(board.push(ORIGIN, InputWire(A)));
        assert!(!board.push(ORIGIN.above(), Pad));
        assert!(!board.push(ORIGIN.step(West), Repeater(West, 1)));
    }

    #[test]
    fn a_timing_tie_can_trade_volume_for_footprint_only_in_compact_mode() {
        let targets = [table(u8::max).to_vec()];
        let t = Search::new(4, &targets, 1).floor;
        assert_eq!((t.worst, t.total), (2, 942));
        for mode in [RankMode::Latency, RankMode::Fast, RankMode::Compact] {
            let flat = score(mode, 2, t, 5, 2, 10);
            let stack = score(mode, 2, t, 3, 4, 11);
            assert_eq!(stack < flat, mode == RankMode::Compact);
            let slower = Timing {
                total: t.total + 2,
                ..t
            };
            assert!(score(mode, 2, slower, 5, 2, 10) > flat);
        }
    }
}
