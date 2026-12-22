//! Best-first wiring for one net. Diodes keep a signal's strength, dust
//! loses one per step. Repeaters restore binary nets after a dust run.
use super::*;
use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Medium {
    // Input stone, whose first dust may not continue as a run.
    Input,
    Container,
    Stone,
    Dust,
    // Dust fed by an input stone.
    Stub,
    // Floor stone below powered dust. It can only feed a diode.
    Weak,
    Diode(Dir),
    Flame,
}
use Medium::*;

#[derive(Clone, Copy, Debug)]
pub struct Tap {
    pub p: Pos,
    pub medium: Medium,
    pub loss: u8,
    pub delay: u32,
}

impl Tap {
    pub fn input(p: Pos, barrel: bool) -> Self {
        Self {
            p,
            medium: if barrel { Container } else { Input },
            loss: 0,
            delay: 0,
        }
    }

    pub fn gate(p: Pos, b: Block) -> Self {
        let medium = match b {
            Comparator(f, _) | Repeater(f, _) => Diode(f.opposite()),
            Block::Torch | WallTorch(_) => Flame,
            _ => Dust,
        };
        Self {
            p,
            medium,
            loss: 0,
            delay: 0,
        }
    }

    // Stones have no strength of their own in the compiled grid.
    pub fn measured(&self) -> bool {
        matches!(self.medium, Diode(_) | Dust | Stub | Flame)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Goal {
    // Gate position and the direction toward the port cell.
    Rear(Pos, Dir),
    Side(Pos, Dir),
    // Joint position, and whether only isolated drivers may arrive.
    Dust(Pos, bool),
    // Torch support and torch position.
    Support(Pos, Pos),
}

impl Goal {
    pub fn cell(self) -> Pos {
        match self {
            Self::Rear(p, d) | Self::Side(p, d) => p.step(d),
            Self::Dust(p, _) | Self::Support(p, _) => p,
        }
    }

    fn owner(self) -> Pos {
        match self {
            Self::Rear(p, _) | Self::Side(p, _) | Self::Dust(p, _) | Self::Support(_, p) => p,
        }
    }

    pub fn distance(self, q: Pos) -> i32 {
        let p = self.cell();
        (p.0 - q.0).abs() + (p.1 - q.1).abs() + (p.2 - q.2).abs()
    }

    // Fixed strengths come straight from a container.
    pub fn constant(self, board: &mut Board, level: u8) -> Option<usize> {
        let source = if level == 1 {
            Source(ONE)
        } else {
            Barrel(level)
        };
        let q = self.cell();
        match self {
            Self::Rear(..) => (board.free(q) && board.install(q, source)).then_some(0),
            Self::Side(..) if level == 15 => {
                (board.free(q) && board.install(q, Source(FULL))).then_some(0)
            }
            Self::Side(_, d) => {
                let r = q.step(d);
                (board.free(q)
                    && board.free(r)
                    && board.install(q, Comparator(d, Mode::Compare))
                    && board.install(r, source))
                .then_some(1)
            }
            _ => None,
        }
    }

    // The final loss if a node completes this connection.
    fn reached(self, n: &Node) -> Option<u8> {
        let ok = match self {
            Self::Rear(p, _) => {
                n.p == self.cell()
                    && match n.medium {
                        Diode(o) => n.p.step(o) == p,
                        _ => true,
                    }
            }
            Self::Side(p, _) => {
                n.p == self.cell()
                    && match n.medium {
                        Diode(o) => n.p.step(o) == p,
                        Dust | Stub => true,
                        _ => false,
                    }
            }
            Self::Dust(p, strict) => {
                let d = (n.p.0 - p.0).abs() + (n.p.1 - p.1).abs() + (n.p.2 - p.2).abs();
                match n.medium {
                    Diode(o) => n.p.step(o) == p,
                    Stone | Flame => d == 1,
                    Input => d == 1 && !strict,
                    Dust if !strict => {
                        // A pad continues a run on the same level.
                        if d == 1 && n.p.1 == p.1 {
                            return Some(n.loss + 1);
                        }
                        false
                    }
                    _ => false,
                }
            }
            Self::Support(b, t) => match n.medium {
                Diode(o) => n.p.step(o) == b,
                Stone | Input => n.p == b,
                Dust => n.p == b.above() && n.p != t,
                _ => false,
            },
        };
        ok.then_some(n.loss)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Node {
    pub p: Pos,
    medium: Medium,
    loss: u8,
    pub delay: u32,
    cost: i64,
    parent: Option<usize>,
    repeat: bool,
}

impl Node {
    pub fn at(self, p: Pos) -> Self {
        Self { p, ..self }
    }

    pub fn added(&self) -> bool {
        self.parent.is_some() && matches!(self.medium, Diode(_))
    }
}

#[derive(Default)]
pub struct Wave {
    nodes: Vec<Node>,
    queue: BinaryHeap<Reverse<(i64, usize)>>,
    best: HashMap<u64, i64, BuildHasherDefault<Fold>>,
    step: i64,
    reach: u8,
    pub cap: usize,
}

// Keys are already dense integers. One multiplication spreads them.
#[derive(Default)]
struct Fold(u64);

impl Hasher for Fold {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!()
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 ^= self.0 >> 32;
    }
}

fn key(board: &Board, n: &Node) -> u64 {
    let slot = board.slot(n.p).unwrap_or(0) as u64;
    slot << 8 | u64::from(code(n.medium)) << 4 | u64::from(n.loss)
}

fn code(m: Medium) -> u8 {
    match m {
        Input | Container | Stone => 0,
        Dust | Stub => 1,
        Weak => 2,
        Flame => 3,
        Diode(d) => 4 + d as u8,
    }
}

fn adjacent(a: Pos, b: Pos) -> bool {
    (a.0 - b.0).abs() + (a.1 - b.1).abs() + (a.2 - b.2).abs() == 1
}

fn linked(a: Pos, b: Pos) -> bool {
    (a.0 - b.0).abs() + (a.2 - b.2).abs() == 1 && (a.1 - b.1).abs() <= 1
}

struct Context<'a> {
    board: &'a Board,
    goal: Goal,
}

impl Context<'_> {
    fn exempt(&self, q: Pos, parent: Pos) -> bool {
        q == parent || q == self.goal.owner() || q == self.goal.cell()
    }

    fn legal(&self, q: Pos, medium: Medium, repeat: bool, parent: Pos) -> bool {
        match medium {
            Stone => self.stone(q, parent),
            Dust | Stub => self.dust(q, parent),
            Diode(o) => self.diode(q, o.opposite(), repeat, parent),
            Weak => self.board.at(q).is_none_or(Block::conductive),
            _ => true,
        }
    }

    fn floor(&self, q: Pos, b: Block, parent: Pos) -> bool {
        let f = q.below();
        match self.board.at(f) {
            None => {
                self.board.free(f)
                    && !self.board.powered(f)
                    && !self.board.at(f.below()).is_some_and(Block::dust)
            }
            Some(s) => {
                b.can_rest_on(s)
                    && (!b.dust()
                        || f == parent
                        || (!self.board.powered(f)
                            && (!self.board.read(f) || f == self.goal.cell())))
            }
        }
    }

    fn dust(&self, q: Pos, parent: Pos) -> bool {
        let board = self.board;
        if !board.free(q) || !self.floor(q, Wire, parent) {
            return false;
        }
        for d in DIRS {
            let n = q.step(d);
            for r in [n.above(), n.below()] {
                if board.at(r).is_some_and(Block::dust) && r != parent {
                    return false;
                }
            }
            let Some(b) = board.at(n) else { continue };
            if self.exempt(n, parent) {
                continue;
            }
            let bad = match b {
                Wire | Pad | Torch | WallTorch(_) | Source(FULL) => true,
                Comparator(f, _) => f == d || f == d.opposite() || f.sides().contains(&d),
                Repeater(f, _) => f == d || f == d.opposite(),
                _ => b.conductive() && (board.powered(n) || board.read(n)),
            };
            if bad {
                return false;
            }
        }
        let above = q.above();
        above == parent || !board.at(above).is_some_and(Block::conductive) || !board.powered(above)
    }

    fn stone(&self, q: Pos, parent: Pos) -> bool {
        let board = self.board;
        if !board.free(q) || (q != self.goal.cell() && board.read(q)) {
            return false;
        }
        if board
            .at(q.below())
            .is_some_and(|b| b.torch() || (b.dust() && !self.exempt(q.below(), parent)))
        {
            return false;
        }
        for n in DIRS.map(|d| q.step(d)).into_iter().chain([q.above()]) {
            if board.at(n).is_some_and(Block::dust) && !self.exempt(n, parent) {
                return false;
            }
        }
        DIRS.into_iter().all(|d| {
            let n = q.step(d);
            n == parent || !board.at(n).is_some_and(|b| driver(b, d))
        })
    }

    fn diode(&self, q: Pos, f: Dir, repeat: bool, parent: Pos) -> bool {
        let board = self.board;
        let block = if repeat {
            Repeater(f, 1)
        } else {
            Comparator(f, Mode::Compare)
        };
        if !board.free(q) || !self.floor(q, block, parent) {
            return false;
        }
        for d in f.sides() {
            if let Some(b) = board.at(q.step(d))
                && (driver(b, d) || (!repeat && (b.dust() || b == Source(FULL))))
            {
                return false;
            }
        }
        let o = q.step(f.opposite());
        o == self.goal.owner() || o == self.goal.cell() || board.free(o)
    }
}

// Add a checked path to the board. Its cells become taps for later links.
fn lay(board: &mut Board, taps: &mut Vec<Tap>, path: &[Node]) -> Option<()> {
    for n in &path[1..] {
        let block = match n.medium {
            Stone => Solid,
            Dust | Stub => Wire,
            Weak => continue,
            Diode(o) if n.repeat => Repeater(o.opposite(), 1),
            Diode(o) => Comparator(o.opposite(), Mode::Compare),
            _ => unreachable!(),
        };
        if !board.install(n.p, block) {
            return None;
        }
        taps.push(Tap {
            p: n.p,
            medium: n.medium,
            loss: n.loss,
            delay: n.delay,
        });
    }
    Some(())
}

pub type Path = std::rc::Rc<[Node]>;

impl Wave {
    pub fn new() -> Self {
        Self {
            cap: 500,
            ..Self::default()
        }
    }

    // Reject paths that touch themselves. Subtler coupling fails the
    // truth-table check after the path is placed.
    fn clash(&self, id: usize, q: Pos, medium: Medium) -> bool {
        let floor = !matches!(medium, Stone | Weak);
        let mut cursor = Some(id);
        let mut first = true;
        while let Some(i) = cursor {
            let n = &self.nodes[i];
            if n.parent.is_none() {
                // Existing taps are already on the board.
                break;
            }
            if n.medium != Weak {
                let based = !matches!(n.medium, Stone);
                if n.p == q || (floor && n.p == q.below() && n.medium != Stone) {
                    return true;
                }
                if based && n.p.below() == q {
                    return true;
                }
                if !first {
                    match (n.medium, medium) {
                        (Dust | Stub, Dust | Stub) if linked(n.p, q) => return true,
                        (Stone, Dust | Stub) | (Dust | Stub, Stone) if adjacent(n.p, q) => {
                            return true;
                        }
                        (Diode(_), Dust) | (Dust, Diode(_)) if adjacent(n.p, q) => return true,
                        _ => (),
                    }
                }
            }
            first = false;
            cursor = n.parent;
        }
        false
    }

    /// Reuse an earlier path if it still fits, or search for a new one.
    pub fn connect(
        &mut self,
        board: &mut Board,
        taps: &mut Vec<Tap>,
        goal: Goal,
        pin: Pin,
        weights: Weights,
        old: Option<&Path>,
    ) -> Option<Path> {
        let ctx = Context { board, goal };
        if let Some(path) = old
            && self.fits(&ctx, taps, path, pin.losses)
        {
            lay(board, taps, path)?;
            return Some(path.clone());
        }
        let path = self.search(&ctx, taps, pin, weights)?;
        lay(board, taps, &path)?;
        Some(path)
    }

    fn fits(&mut self, ctx: &Context, taps: &[Tap], path: &Path, losses: u16) -> bool {
        let root = &path[0];
        if !taps.iter().any(|t| {
            t.p == root.p && t.medium == root.medium && t.loss == root.loss && t.delay == root.delay
        }) {
            return false;
        }
        let end = ctx.goal.reached(path.last().unwrap());
        end.is_some_and(|loss| loss < 15 && losses & (1 << loss) != 0)
            && path
                .windows(2)
                .all(|w| ctx.legal(w[1].p, w[1].medium, w[1].repeat, w[0].p))
    }

    fn search(&mut self, ctx: &Context, taps: &[Tap], pin: Pin, weights: Weights) -> Option<Path> {
        let Pin { losses, binary, .. } = pin;
        self.nodes.clear();
        self.queue.clear();
        self.best.clear();
        let step = weights.device + weights.tick;
        let most = 15 - losses.leading_zeros() as u8;
        self.step = step;
        self.reach = if binary { 14 } else { most };
        for t in taps {
            let node = Node {
                p: t.p,
                medium: t.medium,
                loss: t.loss,
                delay: t.delay,
                cost: i64::from(t.delay) * weights.tick,
                parent: None,
                repeat: false,
            };
            self.push(ctx, node);
        }
        let bound = self.queue.peek()?.0.0 + 4 * step;
        let mut end = None;
        while let Some(Reverse((cost, id))) = self.queue.pop() {
            let n = self.nodes[id];
            if cost > bound || self.nodes.len() > self.cap {
                break;
            }
            if let Some(loss) = ctx.goal.reached(&n)
                && loss < 15
                && losses & (1 << loss) != 0
            {
                end = Some(id);
                break;
            }
            if self.best[&key(ctx.board, &n)] < n.cost {
                continue;
            }
            self.expand(ctx, id, n, binary, most, step);
        }
        let mut path = vec![self.nodes[end?]];
        while let Some(i) = path.last().unwrap().parent {
            path.push(self.nodes[i]);
        }
        path.reverse();
        Some(path.into())
    }

    // Beyond the reach of dust, every other block has to be a diode.
    fn push(&mut self, ctx: &Context, node: Node) {
        let key = key(ctx.board, &node);
        if self.best.get(&key).is_some_and(|&old| old <= node.cost) {
            return;
        }
        self.best.insert(key, node.cost);
        let gap = i64::from(ctx.goal.distance(node.p));
        let far = gap - i64::from(self.reach.saturating_sub(node.loss));
        let ahead = 5 * gap + self.step * (far.max(0) / 2);
        self.queue
            .push(Reverse((node.cost + ahead, self.nodes.len())));
        self.nodes.push(node);
    }

    fn expand(&mut self, ctx: &Context, id: usize, n: Node, binary: bool, most: u8, step: i64) {
        let p = n.p;
        let offer = |wave: &mut Self, q: Pos, medium: Medium, loss: u8, repeat: bool| {
            if !ctx.legal(q, medium, repeat, p) || wave.clash(id, q, medium) {
                return;
            }
            let diode = matches!(medium, Diode(_));
            wave.push(
                ctx,
                Node {
                    p: q,
                    medium,
                    loss,
                    delay: n.delay + u32::from(diode),
                    cost: n.cost + if diode { step } else { 3 },
                    parent: Some(id),
                    repeat,
                },
            );
        };
        // A binary net can always be restored, so it may fade further.
        let limit = if binary { 13 } else { most };
        let read = |wave: &mut Self, base: Pos| {
            for d in DIRS {
                if matches!(n.medium, Container) {
                    offer(wave, base.step(d), Diode(d), n.loss, false);
                } else if binary {
                    offer(wave, base.step(d), Diode(d), 0, true);
                    if n.loss <= most {
                        offer(wave, base.step(d), Diode(d), n.loss, false);
                    }
                } else {
                    offer(wave, base.step(d), Diode(d), n.loss, false);
                }
            }
        };
        match n.medium {
            Container => read(self, p),
            Weak => read(self, p),
            Stub => read(self, p),
            Input => {
                read(self, p);
                for q in DIRS
                    .map(|d| p.step(d))
                    .into_iter()
                    .chain([p.above(), p.below()])
                {
                    offer(self, q, Stub, n.loss, false);
                }
            }
            Stone => {
                read(self, p);
                for q in DIRS
                    .map(|d| p.step(d))
                    .into_iter()
                    .chain([p.above(), p.below()])
                {
                    offer(self, q, Dust, n.loss, false);
                }
            }
            Dust => {
                read(self, p);
                if n.loss < limit {
                    for d in DIRS {
                        let q = p.step(d);
                        offer(self, q, Dust, n.loss + 1, false);
                        // Climbing needs an open cell over the lower dust.
                        if !ctx.board.solid(p.above()) {
                            offer(self, q.above(), Dust, n.loss + 1, false);
                        }
                        if !ctx.board.solid(q) {
                            offer(self, q.below(), Dust, n.loss + 1, false);
                        }
                    }
                }
                let floor = p.below();
                if ctx.board.at(floor).is_none_or(Block::conductive) {
                    offer(self, floor, Weak, n.loss, false);
                }
            }
            Diode(o) => {
                let q = p.step(o);
                offer(self, q, Stone, n.loss, false);
                offer(self, q, Dust, n.loss, false);
                offer(self, q, Diode(o), n.loss, false);
                if binary {
                    offer(self, q, Diode(o), 0, true);
                }
            }
            Flame => {
                read(self, p);
                offer(self, p.above(), Stone, n.loss, false);
                for d in DIRS {
                    offer(self, p.step(d), Dust, n.loss, false);
                }
            }
        }
    }
}
