//! Place a connected device graph by walking its edges in either direction.
//! A branch shares one junction. A repeated input shares one physical barrel.
use crate::{
    circuit::{A, B, FULL, INPUTS, Mode},
    design::{Cell, Design, Output},
    layout::{Block, Dir, Layout, Pos},
    search::Spec,
    settled::{check, driver, wire},
};
use Block::*;
use Dir::*;

const DIRS: [Dir; 4] = [West, East, North, South];
const AREA: i32 = 36;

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
            Self::Device(Cell::Read(_) | Cell::Buffer(..)) => Comparator(d, Mode::Compare),
            Self::Device(Cell::Boost(_)) => Repeater(d),
            Self::Device(Cell::Logic(g) | Cell::Dual(g, _)) => Comparator(d, g.mode),
        }
    }
}

#[derive(Clone, Copy)]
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
    links: Vec<(usize, usize)>,
}

impl Graph {
    fn add(&mut self, b: Block) -> usize {
        self.nodes.push(Node::Passive(b));
        self.nodes.len() - 1
    }

    fn source(&mut self, id: usize) -> usize {
        if matches!(id, A | B)
            && let Some(n) = self
                .nodes
                .iter()
                .position(|v| matches!(v, Node::Passive(Source(i)) if *i == id))
        {
            return n;
        }
        self.add(if id == FULL { FullBarrel } else { Source(id) })
    }

    fn join(&mut self, from: usize, to: usize) {
        self.edges.push(Edge {
            from,
            to,
            port: Port::Any,
        });
    }

    fn build(cells: &[Cell], pads: &[Output]) -> Option<Self> {
        let mut graph = Self::default();
        graph.nodes.extend(cells.iter().copied().map(Node::Device));
        let mut uses = vec![0; cells.len()];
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
        let mut taps: Vec<_> = (0..cells.len()).collect();
        let mut root = pads[0].driver - INPUTS;
        for &pad in pads {
            let out = graph.add(if pad.loss == 0 { Pad } else { Wire });
            graph.outputs.push(out);
            for driver in Some(pad.driver).into_iter().chain(pad.merge) {
                let i = driver - INPUTS;
                if pad.merge.is_some() && uses[i] > 0 {
                    // Power two independent dust cells from one strong
                    // block. Only one of them receives the other driver.
                    let fork = graph.nodes.len();
                    graph.nodes.push(Node::Fork(i));
                    graph.join(i, fork);
                    graph.join(fork, out);
                    taps[i] = graph.add(Wire);
                    graph.join(fork, taps[i]);
                    continue;
                }
                graph.join(i, out);
                taps[i] = out;
            }
        }
        for (i, &count) in uses.iter().enumerate() {
            if count > 1 && taps[i] == i {
                taps[i] = graph.add(Wire);
                graph.join(i, taps[i]);
            }
        }
        for (to, &c) in cells.iter().enumerate() {
            let (r, s, t) = c.inputs();
            for (id, port) in [(Some(r), Port::Rear), (s, Port::Side), (t, Port::Side)] {
                let Some(id) = id else { continue };
                let mut from = if id < INPUTS {
                    graph.source(id)
                } else {
                    taps[id - INPUTS]
                };
                if let Cell::Buffer(_, loss) = c {
                    // Inside the fork, only consecutive pieces of dust
                    // may touch. Anchor the search in this short loop.
                    debug_assert!(matches!(graph.nodes[from], Node::Passive(Wire)));
                    root = to;
                    for _ in 0..loss {
                        let next = graph.add(Wire);
                        graph.links.push((from, next));
                        graph.join(from, next);
                        from = next;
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
                let rigid = matches!(graph.nodes[e.from], Node::Passive(_));
                let local = !graph.links.is_empty()
                    && matches!(
                        graph.nodes[new],
                        Node::Passive(Pad | Wire) | Node::Device(Cell::Boost(_) | Cell::Dual(..))
                    );
                (
                    usize::from(known[e.from]) + usize::from(known[e.to]),
                    local,
                    degree[new],
                    rigid,
                )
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

pub struct Placer<'a> {
    targets: &'a [Spec],
    size: Pos,
    pub best: Option<Design>,
    pub interior: Option<usize>,
    cost: (i32, usize, usize),
}

impl<'a> Placer<'a> {
    pub fn new(targets: &'a [Spec], size: Option<Pos>) -> Self {
        Self {
            targets,
            size: size.unwrap_or(Pos(AREA, AREA)),
            best: None,
            interior: None,
            cost: (AREA, usize::MAX, usize::MAX),
        }
    }

    fn fits(&self, w: i32, h: i32) -> bool {
        w <= self.size.0 && h <= self.size.1
    }

    pub fn offer(&mut self, cells: &[Cell], pads: &[Output], depth: usize) {
        let Some(graph) = Graph::build(cells, pads) else {
            return;
        };
        if graph.nodes.len() as i32 > self.cost.0.min(self.size.0 * self.size.1) {
            return;
        }
        let root = graph.root;
        let mut poses = vec![None; graph.nodes.len()];
        // The entire design may be rotated without changing its cost.
        poses[root] = Some((Pos(0, 0), West));
        let board = Layout(vec![(Pos(0, 0), graph.nodes[root].block(West))]);
        Routing {
            graph,
            poses,
            board,
            cells,
            pads,
            depth,
        }
        .walk(0, self);
    }
}

struct Routing<'a> {
    graph: Graph,
    poses: Vec<Option<(Pos, Dir)>>,
    board: Layout,
    cells: &'a [Cell],
    pads: &'a [Output],
    depth: usize,
}

impl Routing<'_> {
    fn put(&mut self, p: Pos, b: Block, node: Option<usize>) -> bool {
        if let Some(old) = self.board.at(p) {
            return b == Solid && old == Solid;
        }
        if (wire(b) || b == Solid)
            && DIRS.iter().any(|&d| {
                let q = p.step(d);
                let Some(v) = self.board.at(q) else {
                    return false;
                };
                if wire(v) && wire(b) {
                    return !self.graph.links.iter().any(|&(a, c)| {
                        (node == Some(a) && self.poses[c].is_some_and(|(x, _)| x == q))
                            || (node == Some(c) && self.poses[a].is_some_and(|(x, _)| x == q))
                    });
                }
                wire(v) || (wire(b) && v == Solid)
            })
        {
            return false;
        }
        self.board.0.push((p, b));
        true
    }

    fn walk(&mut self, i: usize, best: &mut Placer) {
        let (Pos(x, z), Pos(w, h)) = self.board.bounds();
        let cost = (w * h, self.depth, self.board.0.len());
        if cost >= best.cost || !(best.fits(w, h) || best.fits(h, w)) {
            return;
        }
        // A pad already inside the partial rectangle can never become
        // exposed as new blocks are added.
        for (index, &out) in self.graph.outputs.iter().enumerate() {
            if best.interior != Some(index)
                && self.pads[index].loss == 0
                && let Some((Pos(a, b), _)) = self.poses[out]
                && a != x
                && a != x + w - 1
                && b != z
                && b != z + h - 1
            {
                return;
            }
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
        for d in src.options(facing) {
            let q = p.step(d);
            self.connect(i, end, q, d.opposite(), dst, best);
            // Optional routing block. Solid is a straight through-block
            // read. A wire or strongly powered stone also allows a turn.
            let via = match (self.graph.nodes[e.from], self.graph.nodes[e.to]) {
                (Node::Passive(Source(_)), _) => Solid,
                (Node::Device(_), Node::Device(_)) => Wire,
                (Node::Device(_), Node::Passive(_)) => Conductor(d.opposite()),
                _ => continue,
            };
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
                if self.put(q, block, None) {
                    self.connect(i, end, q.step(f), f.opposite(), dst, best);
                    self.board.0.truncate(mark);
                }
                if via == Wire && matches!(e.port, Port::Rear) {
                    let c = if !forward {
                        Conductor(f)
                    } else {
                        Conductor(d.opposite())
                    };
                    if self.put(q, c, None) {
                        self.connect(i, end, q.step(f), f.opposite(), dst, best);
                        self.board.0.truncate(mark);
                    }
                }
                if via == Wire {
                    for g in [f, f.sides()[0], f.sides()[1]] {
                        let (a, b) = if forward {
                            (Conductor(d.opposite()), Wire)
                        } else {
                            (Wire, Conductor(g))
                        };
                        if self.put(q, a, None) && self.put(q.step(f), b, None) {
                            self.connect(i, end, q.step(f).step(g), g.opposite(), dst, best);
                        }
                        self.board.0.truncate(mark);
                    }
                }
            }
        }
    }

    fn connect(&mut self, i: usize, end: usize, p: Pos, dir: Dir, port: Port, best: &mut Placer) {
        if let Some((q, facing)) = self.poses[end] {
            if p == q && port.options(facing).any(|d| d == dir) {
                self.walk(i + 1, best);
            }
            return;
        }
        let node = self.graph.nodes[end];
        for f in port.options(dir) {
            let mark = self.board.0.len();
            if self.put(p, node.block(f), Some(end)) {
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
                    u.0 + w.0 == 2 * v.0 && u.1 + w.1 == 2 * v.1
                }) {
                    self.walk(i + 1, best);
                }
                self.poses[end] = None;
                self.board.0.truncate(mark);
            }
            if !matches!(node, Node::Device(_)) {
                break;
            }
        }
    }

    fn isolated(&self) -> bool {
        for (i, cell) in self.cells.iter().enumerate() {
            let (p, dir) = self.poses[i].unwrap();
            let taps = dir
                .sides()
                .into_iter()
                .filter(|&d| {
                    self.board
                        .at(p.step(d))
                        .is_some_and(|b| wire(b) || driver(b, d))
                })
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
                    .all(|d| !self.board.at(p.step(d)).is_some_and(|b| driver(b, d)));
            }
            if !matches!(b, Conductor(_)) {
                return true;
            }
            // A powered stone can fan out to dust. The independent
            // settled check must still agree after all such connections.
            // For a direct rear turn, exclude dust power and accidental
            // reads of containers through the same stone.
            let dust = DIRS
                .iter()
                .any(|&d| self.board.at(p.step(d)).is_some_and(wire));
            DIRS.into_iter().all(|d| {
                let rear = d.opposite();
                !self.board.at(p.step(d)).is_some_and(|b| driver(b, rear))
                    || (!dust
                        && !matches!(self.board.at(p.step(rear)), Some(Source(_) | FullBarrel)))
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
                if self.board.at(q).is_some()
                    || DIRS.iter().any(|&f| {
                        let r = q.step(f);
                        r != p
                            && self
                                .board
                                .at(r)
                                .is_some_and(|b| wire(b) || matches!(b, Solid | Conductor(_)))
                    })
                {
                    break;
                }
                p = q;
                if n == output.loss {
                    self.board.0.push((p, Pad));
                    pads[index] = p;
                    self.route_outputs(index + 1, pads, best);
                    pads[index] = start;
                } else {
                    self.board.0.push((p, Wire));
                }
            }
            self.board.0.truncate(mark);
        }
    }

    fn finish(&self, pads: &[Pos], best: &mut Placer) {
        let (Pos(x, z), Pos(w, h)) = self.board.bounds();
        let cost = (w * h, self.depth, self.board.0.len());
        if cost >= best.cost
            || !(best.fits(w, h) || best.fits(h, w))
            || pads.iter().enumerate().any(|(i, &Pos(a, b))| {
                best.interior != Some(i) && a != x && a != x + w - 1 && b != z && b != z + h - 1
            })
            || !self.isolated()
        {
            return;
        }
        let mut layout = self.board.clone();
        for node in &self.graph.nodes {
            if let Node::Fork(source) = *node {
                let (p, d) = self.poses[source].unwrap();
                let q = p.step(d.opposite());
                layout.0.iter_mut().find(|(pos, _)| *pos == q).unwrap().1 = Conductor(d);
            }
        }
        let mut first = pads[0];
        if !best.fits(w, h) {
            layout.rotate();
            first = Pos(-first.1, first.0);
        }
        // A half turn reverses pad order in the structure's row-major scan.
        if layout.pads()[0] != first {
            layout.rotate();
            layout.rotate();
        }
        if check(&layout, best.targets) != Ok(self.depth) {
            return;
        }
        best.cost = cost;
        best.best = Some(Design {
            layout,
            depth: self.depth,
            cells: self.cells.to_vec(),
            pads: self.pads.to_vec(),
        });
    }
}
