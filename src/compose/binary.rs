//! Route flag bridges and external carry inputs.
use super::*;

pub(super) fn y_fits(grid: &Grid, y: i32, max_height: Option<i32>, base_y: i32) -> bool {
    let Some(mh) = max_height else {
        return y == base_y;
    };
    let cur_lo = grid.min.1;
    let cur_hi = grid.min.1 + grid.size.1 - 1;
    let new_lo = cur_lo.min(y - 1);
    let new_hi = cur_hi.max(y);
    new_hi - new_lo < mh
}

/// Safe placement check for a bridge `Wire` at `p` (with implicit `Solid` at `p.below()`).
/// When `allow_existing_solid` is true, `p.below()` may already be an unmarked `Solid`
/// block (as long as no diode reads it weakly and no dust below it climbs up).
pub(super) fn wire_safe_3d(
    grid: &Grid,
    p: Pos,
    allow_touch: Option<Pos>,
    allow_above: Option<Pos>,
    allow_existing_solid: bool,
) -> bool {
    if grid.at(p).is_some() || (Some(p.above()) != allow_above && grid.at(p.above()).is_some()) {
        return false;
    }
    let sup = p.below();
    let sup_ok = match grid.at(sup) {
        None => true,
        Some(Solid) if allow_existing_solid => true,
        _ => false,
    };
    if !sup_ok {
        return false;
    }
    let allowed = |q: Pos| Some(q) == allow_touch || Some(q) == allow_above;
    for d in DIRS {
        let q = p.step(d);
        if !allowed(q) && grid.at(q).is_some() {
            return false;
        }
        if !allowed(q.above()) && grid.at(q.above()).is_some_and(Block::dust) {
            return false;
        }
        if !allowed(q.below()) && grid.at(q.below()).is_some_and(Block::dust) {
            return false;
        }
        // Weak power from `sup` must not enter any existing diode's rear port.
        if let Some(Comparator(f, _) | Repeater(f, _)) = grid.at(sup.step(d))
            && f == d.opposite()
        {
            return false;
        }
    }
    // `sup` sitting above existing dust could cut an upward dust step.
    !(grid.at(sup).is_none()
        && grid.at(sup.below()).is_some_and(Block::dust)
        && DIRS
            .iter()
            .any(|&d| grid.at(sup.step(d)).is_some_and(Block::dust)))
}

pub(super) fn repeater_safe_3d(grid: &Grid, rep: Pos, facing: Dir) -> bool {
    if grid.at(rep).is_some() || grid.at(rep.above()).is_some() {
        return false;
    }
    if let Some(s) = grid.at(rep.below())
        && !Repeater(facing, 1).can_rest_on(s)
    {
        return false;
    }
    // Never allow a side driver to lock this repeater.
    for s in facing.sides() {
        if grid.at(rep.step(s)).is_some_and(|b| driver(b, s)) {
            return false;
        }
    }
    true
}

pub(super) fn clamped_xz_bounds(
    board: &Layout,
    flow_x: Option<(i32, i32)>,
    ignore_port: Option<Pos>,
) -> (i32, i32, i32, i32) {
    let (Pos(x0, _, z0), Pos(w, _, h)) = board.bounds();
    if let Some((fx_lo, fx_hi)) = flow_x {
        // Under `--flow`, inputs sit on `fx_lo` and outputs sit on `fx_hi`.
        // Expanding North/South never buries West/East ports, so leave Z open.
        return (fx_lo, fx_hi, z0 - 3, z0 + h + 2);
    }
    let (mut min_x, mut max_x, mut min_z, mut max_z) = (x0 - 3, x0 + w + 2, z0 - 3, z0 + h + 2);
    for &(p, b) in &board.0 {
        if Some(p) == ignore_port || !matches!(b, InputWire(_) | Pad) {
            continue;
        }
        let on_w = p.0 == x0;
        let on_e = p.0 == x0 + w - 1;
        let on_n = p.2 == z0;
        let on_s = p.2 == z0 + h - 1;
        let count = usize::from(on_w) + usize::from(on_e) + usize::from(on_n) + usize::from(on_s);
        if count == 1 {
            if on_w {
                min_x = min_x.max(x0);
            }
            if on_e {
                max_x = max_x.min(x0 + w - 1);
            }
            if on_n {
                min_z = min_z.max(z0);
            }
            if on_s {
                max_z = max_z.min(z0 + h - 1);
            }
        }
    }
    (min_x, max_x, min_z, max_z)
}

/// Turn a BFS wire path (from `start` to `end`) into `Wire` blocks, inserting
/// one flat straight `Repeater` if `path.len() > 14` (binary 0/15 signals only).
pub(super) fn materialize_binary_run(grid: &Grid, path: &[Pos]) -> Option<Vec<(Pos, Block)>> {
    if path.len() <= 14 {
        return Some(path.iter().map(|&p| (p, Wire)).collect());
    }
    if path.len() > 26 {
        return None;
    }
    let lo = path.len().saturating_sub(15).max(1);
    let hi = 14usize.min(path.len() - 2);
    for k in lo..=hi {
        let prev = path[k - 1];
        let mid = path[k];
        let next = path[k + 1];
        if prev.1 != mid.1 || mid.1 != next.1 {
            continue;
        }
        if mid.0 - prev.0 != next.0 - mid.0 || mid.2 - prev.2 != next.2 - mid.2 {
            continue;
        }
        let facing = if prev.0 < mid.0 {
            West
        } else if prev.0 > mid.0 {
            East
        } else if prev.2 < mid.2 {
            North
        } else {
            South
        };
        if repeater_safe_3d(grid, mid, facing) {
            let mut out = Vec::with_capacity(path.len());
            for (idx, &p) in path.iter().enumerate() {
                if idx == k {
                    out.push((p, Repeater(facing, 1)));
                } else {
                    out.push((p, Wire));
                }
            }
            return Some(out);
        }
    }
    None
}

/// Route a binary 0/15 wire + final repeater from `start_o2` (Stage 1 flag pad)
/// to a repeater pointing directly into `end_o2` (Stage 2 flag pad), in 2D or 3D,
/// avoiding all existing blocks, supports, and accidental coupling.
pub(super) fn route_flag_bridge(
    board: &Layout,
    start_o2: Pos,
    end_o2: Pos,
    max_height: Option<i32>,
    flow_x: Option<(i32, i32)>,
) -> Option<Vec<(Pos, Block)>> {
    route_flag_bridge_z(board, start_o2, end_o2, max_height, flow_x, None)
}

pub(super) fn route_flag_bridge_z(
    board: &Layout,
    start_o2: Pos,
    end_o2: Pos,
    max_height: Option<i32>,
    flow_x: Option<(i32, i32)>,
    z_clamp: Option<(i32, i32)>,
) -> Option<Vec<(Pos, Block)>> {
    let grid = Grid::new(board).ok()?;
    let (min_x, max_x, mut min_z, mut max_z) = clamped_xz_bounds(board, flow_x, None);
    if let Some((zlo, zhi)) = z_clamp {
        min_z = zlo;
        max_z = zhi;
    }
    let in_xz = |p: Pos| p.0 >= min_x && p.0 <= max_x && p.2 >= min_z && p.2 <= max_z;

    let mut goals: Vec<(Pos, Pos, Dir)> = Vec::new();
    for d in DIRS {
        let rep = end_o2.step(d);
        if !in_xz(rep) || !y_fits(&grid, rep.1, max_height, start_o2.1) {
            continue;
        }
        if !repeater_safe_3d(&grid, rep, d) {
            continue;
        }
        let rear = rep.step(d);
        if rear == start_o2 {
            return Some(vec![(rep, Repeater(d, 1))]);
        }
        // In 3D, a repeater can also read `start_o2`'s weakly powered support at `rear = start_o2.below()`.
        if max_height.is_some() && rear == start_o2.below() {
            return Some(vec![(rep, Repeater(d, 1))]);
        }
        if in_xz(rear)
            && y_fits(&grid, rear.1, max_height, start_o2.1)
            && wire_safe_3d(&grid, rear, Some(start_o2), None, max_height.is_some())
        {
            goals.push((rear, rep, d));
        }
        // In 3D, dust at `rear.above()` weakly powers its `Solid` support at `rear` to drive `rep`.
        if max_height.is_some()
            && in_xz(rear)
            && y_fits(&grid, rear.1 + 1, max_height, start_o2.1)
            && wire_safe_3d(&grid, rear.above(), Some(start_o2), None, true)
        {
            goals.push((rear.above(), rep, d));
        }
    }
    if goals.is_empty() {
        return None;
    }

    let mut dist: HashMap<Pos, (u8, Option<Pos>)> = HashMap::new();
    let mut queue = VecDeque::new();
    let mut push_start = |p: Pos, allow_touch: Option<Pos>, allow_above: Option<Pos>| {
        if in_xz(p)
            && y_fits(&grid, p.1, max_height, start_o2.1)
            && !dist.contains_key(&p)
            && wire_safe_3d(&grid, p, allow_touch, allow_above, max_height.is_some())
        {
            dist.insert(p, (1, None));
            queue.push_back(p);
        }
    };
    for d in DIRS {
        let q = start_o2.step(d);
        push_start(q, Some(start_o2), None);
        if max_height.is_some() {
            // Step up from `start_o2`: requires air above `start_o2` and empty or plain `Solid` at `q`.
            if grid.at(start_o2.above()).is_none() && matches!(grid.at(q), None | Some(Solid)) {
                push_start(q.above(), Some(start_o2), None);
            }
            // Step down from `start_o2`: requires air at `q`.
            if grid.at(q).is_none() {
                push_start(q.below(), Some(start_o2), None);
            }
        }
    }
    // In 3D, if `start_o2` is driven from a strongly powered `Conductor` directly
    // below (or horizontally adjacent to) it, dust can also tap any free face of
    // that `Conductor` (including `cond.below()`) at zero loss!
    if max_height.is_some() {
        let mut conds = Vec::new();
        if matches!(grid.at(start_o2.below()), Some(Conductor)) {
            conds.push(start_o2.below());
        }
        for d in DIRS {
            let q = start_o2.step(d);
            if matches!(grid.at(q), Some(Conductor)) {
                conds.push(q);
            }
        }
        for cond in conds {
            push_start(cond.below(), None, Some(cond));
            for d in DIRS {
                push_start(cond.step(d), Some(cond), None);
            }
        }
    }

    while let Some(cur) = queue.pop_front() {
        let (len, _) = dist[&cur];
        if let Some(&(_, rep, dir)) = goals.iter().find(|&&(rear, _, _)| rear == cur) {
            let mut path = Vec::new();
            let mut trace = Some(cur);
            while let Some(p) = trace {
                path.push(p);
                trace = dist[&p].1;
            }
            // Reverse so `path[0]` is adjacent to `start_o2` (upstream) and `path.last()` feeds `rep`.
            path.reverse();
            if let Some(wire_blocks) = materialize_binary_run(&grid, &path) {
                let mut added = Vec::with_capacity(wire_blocks.len() + 1);
                added.push((rep, Repeater(dir, 1)));
                added.extend(wire_blocks.into_iter().rev());
                return Some(added);
            }
        }
        if len >= 26 {
            continue;
        }
        for d in DIRS {
            let q = cur.step(d);
            let mut steps = [Some(q), None, None];
            if max_height.is_some() {
                if grid.at(cur.above()).is_none() && matches!(grid.at(q), None | Some(Solid)) {
                    steps[1] = Some(q.above());
                }
                if grid.at(q).is_none() {
                    steps[2] = Some(q.below());
                }
            }
            for nxt in steps.into_iter().flatten() {
                if !in_xz(nxt) || !y_fits(&grid, nxt.1, max_height, start_o2.1) {
                    continue;
                }
                if dist.contains_key(&nxt) || goals.iter().any(|&(_, rep, _)| rep == nxt) {
                    continue;
                }
                if wire_safe_3d(&grid, nxt, None, None, max_height.is_some()) {
                    dist.insert(nxt, (len + 1, Some(cur)));
                    queue.push_back(nxt);
                }
            }
        }
    }
    None
}

/// Route binary input `C` from a new port on the target perimeter to Stage 2's
/// `q2_c` (`Conductor`) via a 1-way `Repeater(d, 1)` + dust path.
/// When `flow_x` is `Some((west_x, east_x))`, the new `C` port must sit on `x == west_x`.
/// Otherwise, any horizontal perimeter edge of `board` is accepted.
pub(super) fn route_c_bus(
    board: &Layout,
    q2_c: Pos,
    inputs: InputMode,
    max_height: Option<i32>,
    flow_x: Option<(i32, i32)>,
) -> Option<Layout> {
    let (Pos(bx, _, bz), Pos(bw, _, bh)) = board.bounds();
    route_c_bus_goal(board, q2_c, inputs, max_height, flow_x, None, |c_pos| {
        if let Some((west_x, _)) = flow_x {
            c_pos.0 == west_x
        } else {
            let nx0 = bx.min(c_pos.0);
            let nx1 = (bx + bw - 1).max(c_pos.0);
            let nz0 = bz.min(c_pos.2);
            let nz1 = (bz + bh - 1).max(c_pos.2);
            c_pos.0 == nx0 || c_pos.0 == nx1 || c_pos.2 == nz0 || c_pos.2 == nz1
        }
    })
}

pub(super) fn route_c_bus_goal(
    board: &Layout,
    q2_c: Pos,
    inputs: InputMode,
    max_height: Option<i32>,
    flow_x: Option<(i32, i32)>,
    z_clamp: Option<(i32, i32)>,
    on_goal: impl Fn(Pos) -> bool,
) -> Option<Layout> {
    let mut base = board.clone();
    // Temporarily replace `q2_c` with `Solid` so `Grid` sees it occupied while routing.
    base.0.iter_mut().find(|(p, _)| *p == q2_c)?.1 = Solid;
    let grid = Grid::new(&base).ok()?;
    let (min_x, max_x, mut min_z, mut max_z) = clamped_xz_bounds(&base, flow_x, Some(q2_c));
    if let Some((zlo, zhi)) = z_clamp {
        min_z = zlo;
        max_z = zhi;
    }
    let in_xz = |p: Pos| p.0 >= min_x && p.0 <= max_x && p.2 >= min_z && p.2 <= max_z;

    let other_input_wires: Vec<Pos> = base
        .0
        .iter()
        .filter_map(|&(p, b)| matches!(b, InputWire(_)).then_some(p))
        .collect();

    // Check whether a fresh perimeter C port + isolating diode can feed `next_wire`
    // (or `q2_c`'s repeater directly when `direct_rep` is true).
    // Note: `physical.rs` forbids any multi-hop dust run from touching `InputWire`,
    // so a multi-hop C bus reads `InputWire(C)` through a `Repeater` first.
    let port_ok = |c_pos: Pos,
                   drv_dir: Dir,
                   next_wire: Pos,
                   single_wire: bool|
     -> Option<Vec<(Pos, Block)>> {
        if !in_xz(c_pos) || !y_fits(&grid, c_pos.1, max_height, q2_c.1) {
            return None;
        }
        if !on_goal(c_pos) {
            return None;
        }
        if grid.at(c_pos).is_some()
            || grid.at(c_pos.below()).is_some()
            || grid.at(c_pos.above()).is_some()
        {
            return None;
        }
        match inputs {
            InputMode::Wire => {
                // Keep Probe's external wire driver clear of adjacent Y layers.
                if other_input_wires
                    .iter()
                    .any(|&o| o.0 == c_pos.0 && o.2 == c_pos.2 && o.1.abs_diff(c_pos.1) <= 1)
                {
                    return None;
                }
                if single_wire {
                    // Direct `InputWire(C)` adjacent to a repeater or isolated 1-cell wire.
                    for d in DIRS {
                        let q = c_pos.step(d);
                        if q != next_wire && grid.at(q).is_some() {
                            return None;
                        }
                    }
                    return Some(vec![(c_pos, InputWire(C))]);
                }
                // `InputWire(C)` at `c_pos` -> `Repeater(drv_dir, 1)` at `drv = c_pos.step(drv_dir.opposite())` -> `next_wire`.
                let drv = c_pos.step(drv_dir.opposite());
                if drv.step(drv_dir.opposite()) != next_wire || !in_xz(drv) {
                    return None;
                }
                if !repeater_safe_3d(&grid, drv, drv_dir) {
                    return None;
                }
                for d in DIRS {
                    let q = c_pos.step(d);
                    if q != drv && grid.at(q).is_some() {
                        return None;
                    }
                }
                Some(vec![(c_pos, InputWire(C)), (drv, Repeater(drv_dir, 1))])
            }
            InputMode::Barrel => {
                let cmp = c_pos.step(drv_dir.opposite());
                if cmp.step(drv_dir.opposite()) != next_wire || !in_xz(cmp) {
                    return None;
                }
                if grid.at(cmp).is_some()
                    || grid.at(cmp.above()).is_some()
                    || grid
                        .at(cmp.below())
                        .is_some_and(|b| !Comparator(drv_dir, Mode::Compare).can_rest_on(b))
                {
                    return None;
                }
                for s in drv_dir.sides() {
                    if grid
                        .at(cmp.step(s))
                        .is_some_and(|b| b.dust() || driver(b, s))
                    {
                        return None;
                    }
                }
                Some(vec![
                    (c_pos, Source(C)),
                    (cmp, Comparator(drv_dir, Mode::Compare)),
                ])
            }
        }
    };

    // BFS backward from candidate `Repeater(d, 1)` rear positions driving `q2_c`.
    let mut dist: HashMap<Pos, (u8, Option<Pos>, Pos, Dir)> = HashMap::new();
    let mut queue = VecDeque::new();
    for d in DIRS {
        let rep = q2_c.step(d);
        if !in_xz(rep) || !y_fits(&grid, rep.1, max_height, q2_c.1) {
            continue;
        }
        if !repeater_safe_3d(&grid, rep, d) {
            continue;
        }
        let rear = rep.step(d);
        if inputs == InputMode::Wire
            && let Some(port_blocks) = port_ok(rear, d, rep, true)
        {
            let mut res = base.clone();
            res.0.iter_mut().find(|(p, _)| *p == q2_c).unwrap().1 = Conductor;
            res.0.push((rep, Repeater(d, 1)));
            res.0.extend(port_blocks);
            return Some(res);
        }
        for start in [Some(rear), max_height.map(|_| rear.above())]
            .into_iter()
            .flatten()
        {
            if in_xz(start)
                && y_fits(&grid, start.1, max_height, q2_c.1)
                && !dist.contains_key(&start)
                && wire_safe_3d(&grid, start, None, None, max_height.is_some())
            {
                dist.insert(start, (1, None, rep, d));
                queue.push_back(start);
            }
        }
    }

    while let Some(cur) = queue.pop_front() {
        let (len, _, rep, dir) = dist[&cur];
        // For length 1 wire (`cur` has no other wire neighbors), `InputWire(C)` can touch `cur` directly!
        if len == 1 && inputs == InputMode::Wire {
            for d in DIRS {
                if let Some(port_blocks) = port_ok(cur.step(d), d, cur, true) {
                    let mut res = base.clone();
                    res.0.iter_mut().find(|(p, _)| *p == q2_c).unwrap().1 = Conductor;
                    res.0.push((rep, Repeater(dir, 1)));
                    res.0.push((cur, Wire));
                    res.0.extend(port_blocks);
                    return Some(res);
                }
            }
        }
        // For any length (1..=26), place `C_port -> Diode -> cur` so no multi-hop wire touches `InputWire(C)`.
        // If the dust segment exceeds 14 blocks, replace one straight horizontal interior wire with a Repeater.
        for drv_dir in DIRS {
            let drv = cur.step(drv_dir);
            let c_pos = drv.step(drv_dir);
            if drv != rep
                && !dist.contains_key(&drv)
                && let Some(port_blocks) = port_ok(c_pos, drv_dir, cur, false)
            {
                let mut path = Vec::new();
                let mut trace = Some(cur);
                while let Some(p) = trace {
                    path.push(p);
                    trace = dist[&p].1;
                }
                let Some(wire_blocks) = materialize_binary_run(&grid, &path) else {
                    continue;
                };
                let mut res = base.clone();
                res.0.iter_mut().find(|(p, _)| *p == q2_c).unwrap().1 = Conductor;
                res.0.push((rep, Repeater(dir, 1)));
                res.0.extend(wire_blocks);
                res.0.extend(port_blocks);
                return Some(res);
            }
        }
        if len >= 26 {
            continue;
        }
        for d in DIRS {
            let q = cur.step(d);
            let mut steps = [Some(q), None, None];
            if max_height.is_some() {
                if grid.at(cur.above()).is_none() && matches!(grid.at(q), None | Some(Solid)) {
                    steps[1] = Some(q.above());
                }
                if grid.at(q).is_none() {
                    steps[2] = Some(q.below());
                }
            }
            for nxt in steps.into_iter().flatten() {
                if !in_xz(nxt) || !y_fits(&grid, nxt.1, max_height, q2_c.1) {
                    continue;
                }
                if dist.contains_key(&nxt) || nxt == rep {
                    continue;
                }
                if wire_safe_3d(&grid, nxt, None, None, max_height.is_some()) {
                    dist.insert(nxt, (len + 1, Some(cur), rep, dir));
                    queue.push_back(nxt);
                }
            }
        }
    }
    None
}
