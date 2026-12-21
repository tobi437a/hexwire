use super::*;
use crate::{
    design::{self, Constraints, InputMode},
    synthesis,
};
use path::distance;
use site::Module;

// Preserve each synthesized module's internal offsets and supports through
// all eight orientations. Port names survive rotation, unlike pad scan order.
struct Shape {
    cells: Layout,
    size: Pos,
    out: Pos,
    inputs: Vec<(usize, Pos)>,
    face: Dir,
}

impl Shape {
    fn new(layout: &Layout, face: Dir) -> Result<Self, String> {
        let grid = Grid::new(layout)?;
        let Pos(x, y, z) = grid.min;
        let mut cells = Layout(grid.cells);
        let mut inputs = vec![];
        let mut out = None;
        for (p, b) in &mut cells.0 {
            *p = p.offset(-x, -y, -z);
            match *b {
                InputWire(id) => inputs.push((
                    crate::circuit::PORTS.iter().position(|&i| i == id).unwrap(),
                    *p,
                )),
                Pad => out = Some(*p),
                _ => (),
            }
        }
        Ok(Self {
            cells,
            size: grid.size,
            out: out.ok_or("missing module output")?,
            inputs,
            face,
        })
    }
}

fn shapes(module: &Module, profile: crate::profile::Profile) -> Result<Vec<Shape>, String> {
    let targets = std::slice::from_ref(&module.table);
    let compact = Constraints {
        profile,
        inputs: InputMode::Wire,
        flow: true,
        ..Default::default()
    };
    let expanded = Constraints {
        height: Some(48),
        budget: usize::MAX,
        depth: usize::MAX,
        ..compact
    };
    let mut layout = design::search(targets, compact)
        .or_else(|_| {
            design::search(
                targets,
                Constraints {
                    height: Some(design::DEFAULT_HEIGHT),
                    torches: profile != crate::profile::Profile::Torchless,
                    ..compact
                },
            )
        })
        .or_else(|_| synthesis::fallback(targets, compact, expanded))
        .map_err(|why| {
            format!(
                "module {} needs a routable wire circuit. {why}",
                module.name
            )
        })?
        .layout;
    profile.materialize(&mut layout)?;
    let mut shapes = vec![];
    for _ in 0..2 {
        let mut face = Dir::East;
        for _ in 0..4 {
            shapes.push(Shape::new(&layout, face)?);
            layout.rotate();
            face = face.rotate();
        }
        if module.fixed.is_some() {
            break;
        }
        layout.flip_z();
    }
    Ok(shapes)
}

#[derive(Clone, Default)]
struct Placement {
    board: Board,
    nets: HashMap<String, Pos>,
    sinks: Vec<(String, Pos)>,
    outputs: Vec<(String, Pos)>,
    score: i32,
}

fn add(a: Pos, Pos(x, y, z): Pos) -> Pos {
    a.offset(x, y, z)
}

// A module can abut an external port directly. Otherwise replace the
// input marker with plain stone and feed it through a comparator.
impl Placement {
    fn put(&self, site: &Site, m: &Module, shape: &Shape, origin: Pos) -> Option<Self> {
        let mut next = self.clone();
        let out = add(origin, shape.out);
        for &(local, block) in &shape.cells.0 {
            let p = add(origin, local);
            if site.blocked.contains(&p) {
                return None;
            }
            let b = match block {
                InputWire(id) => {
                    let operand = crate::circuit::PORTS.iter().position(|&j| j == id)?;
                    let name = &m.args[operand];
                    if self.nets[name] == p && self.board[&p] == block_for(name)? {
                        continue;
                    }
                    next.sinks.push((name.clone(), p));
                    Conductor
                }
                Pad => {
                    if self
                        .outputs
                        .iter()
                        .any(|(name, q)| *q == p && *name == m.name)
                        && self.board.get(&p) == Some(&Pad)
                    {
                        continue;
                    }
                    Wire
                }
                _ => block,
            };
            if let Some(old) = next.board.insert(p, b)
                && !(old == Solid
                    && b == Solid
                    && matches!(next.board.get(&p.above()), Some(InputWire(_) | Pad)))
            {
                return None;
            }
        }
        next.nets.insert(m.name.clone(), out);
        Some(next)
    }

    fn wire(&self, site: &Site, variant: usize) -> Option<Layout> {
        let mut board = self.board.clone();
        let mut taps: HashMap<_, _> = self
            .nets
            .iter()
            .map(|(n, &p)| (n.clone(), vec![p]))
            .collect();
        let mut sinks = self.sinks.clone();
        sinks.extend_from_slice(&self.outputs);
        match variant % 4 {
            1 => sinks.reverse(),
            2 => sinks.sort_by_key(|(name, p)| distance(self.nets[name], *p)),
            3 => sinks.sort_by_key(|(name, p)| -distance(self.nets[name], *p)),
            _ => (),
        }
        for (name, p) in sinks {
            if !path::connect(site, &mut board, taps.get_mut(&name)?, p, variant) {
                return None;
            }
        }
        let mut layout = Layout(board.into_iter().collect());
        layout.0.sort_by_key(|(p, _)| p.scan_order());
        let mut grid = Grid::new(&layout).ok()?;
        if grid
            .cells
            .iter()
            .any(|&(p, _)| !p.inside(site.size) || site.blocked.contains(&p))
        {
            return None;
        }
        grid.cells.extend_from_slice(&site.keep.0);
        Some(Layout(grid.cells))
    }
}

fn block_for(net: &str) -> Option<Block> {
    crate::circuit::input(net).map(InputWire)
}

fn choices(site: &Site, base: &Placement, m: &Module, shapes: &[Shape]) -> Vec<(i32, usize, Pos)> {
    let mut positions = vec![];
    let Pos(w, h, l) = site.size;
    for (i, s) in shapes.iter().enumerate() {
        if m.fixed.is_some_and(|(_, d)| d != s.face) {
            continue;
        }
        let Pos(a, b, c) = s.size;
        for y in 0..=h - b {
            for z in 0..=l - c {
                for x in 0..=w - a {
                    let p = Pos(x, y, z);
                    if m.fixed.is_some_and(|(q, _)| p != q) {
                        continue;
                    }
                    let mut cost = base.score;
                    let mut longest = 0;
                    for &(idx, port) in &s.inputs {
                        let d = distance(base.nets[&m.args[idx]], add(p, port));
                        // Distinct ports need a reader between them.
                        cost += d + if d == 1 {
                            12
                        } else if d == 0 {
                            -3
                        } else {
                            0
                        };
                        longest = longest.max(d);
                    }
                    let out = add(p, s.out);
                    let mut downstream = 0;
                    for (name, q) in &base.outputs {
                        let d = distance(out, *q);
                        if *name == m.name {
                            cost += 2 * d + if d == 1 { 12 } else { 0 };
                            downstream = downstream.max(d);
                        } else {
                            cost += d / (site.outputs.len() as i32)
                        }
                    }
                    if s.inputs.len() > 1 {
                        cost += longest + downstream
                    }
                    positions.push((cost, i, p));
                }
            }
        }
    }
    positions.sort_by_key(|v| v.0);
    positions
}

pub fn search(site: &Site, expected: &Signals) -> Result<Build, String> {
    let mut start = Placement::default();
    for port in &site.inputs {
        start.board.insert(port.pos, block_for(&port.net).unwrap());
        start.board.insert(port.pos.below(), Solid);
        start.nets.insert(port.net.clone(), port.pos);
    }
    for o in &site.outputs {
        let mut p = o.pos;
        let loss = o.loss(expected);
        let mut reserve = |p: Pos, b| {
            for (q, block) in [(p, b), (p.below(), Solid)] {
                if !q.inside(site.size)
                    || site.blocked.contains(&q)
                    || start.board.insert(q, block).is_some()
                {
                    return Err(format!(
                        "no room for {} output or strength adjustment at {q:?}",
                        o.net
                    ));
                }
            }
            Ok(())
        };
        reserve(p, Pad)?;
        if loss > 0 {
            // A repeater sets the high level to 15. Use a straight,
            // isolated run so each additional dust piece loses one.
            let rear = o.face.opposite();
            for _ in 0..loss {
                p = p.step(rear);
                reserve(p, Wire)?;
            }
            p = p.step(rear);
            reserve(p, Repeater(rear, 1))?;
            p = p.step(rear);
            if start.nets.get(&o.net) != Some(&p) {
                reserve(p, Conductor)?
            }
        }
        start.outputs.push((o.net.clone(), p));
    }
    let mut placements = vec![start];
    for (index, m) in site.modules.iter().enumerate() {
        let forms = shapes(m, site.profile)?;
        let mut next = vec![];
        let last = index + 1 == site.modules.len();
        let width = if last { 256 } else { 12 };
        for base in &placements {
            let mut accepted = 0;
            for (score, i, p) in choices(site, base, m, &forms) {
                if let Some(mut item) = base.put(site, m, &forms[i], p) {
                    item.score = score;
                    next.push(item);
                    accepted += 1;
                    if accepted >= width.min(1 + width * 2 / placements.len()) {
                        break;
                    }
                }
            }
        }
        if next.is_empty() {
            return Err(format!("no legal placement found for module {}", m.name));
        }
        next.sort_by_key(|p| p.score);
        next.truncate(width);
        placements = next;
    }
    let mut why = "no connected layout found".to_string();
    let mut winner: Option<Build> = None;
    let mut successes = 0;
    for placement in placements {
        for variant in 0..4 {
            let Some(layout) = placement.wire(site, variant) else {
                continue;
            };
            match Build::check(site, layout, expected, &placement.nets) {
                Ok(build) => {
                    if winner
                        .as_ref()
                        .is_none_or(|old| build.score() < old.score())
                    {
                        winner = Some(build)
                    }
                    successes += 1;
                    break;
                }
                Err(reason) => {
                    if reason.starts_with("limit")
                        || reason.starts_with("deadline")
                        || why == "no connected layout found"
                    {
                        why = reason
                    }
                }
            }
        }
        if successes >= 6 {
            break;
        }
    }
    winner.ok_or_else(|| format!("bounded routing search failed. {why}"))
}
