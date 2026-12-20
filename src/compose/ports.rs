//! Route analog outputs, isolate flags and align perimeter inputs.
use super::*;

type Hop = (Pos, Vec<(Pos, Block)>);

fn can_place(grid: &Grid, p: Pos, block: Block) -> bool {
    grid.at(p).is_none()
        && grid.at(p.above()).is_none()
        && grid
            .at(p.below())
            .is_none_or(|floor| block.can_rest_on(floor))
}

fn clean_dust(grid: &Grid, p: Pos, allow: Option<Pos>) -> bool {
    grid.at(p).is_none()
        && grid.at(p.below()).is_none()
        && grid.at(p.above()).is_none()
        && DIRS.iter().all(|&d| {
            let q = p.step(d);
            (Some(q) == allow || grid.at(q).is_none())
                && !grid.at(q.above()).is_some_and(Block::dust)
                && !grid.at(q.below()).is_some_and(Block::dust)
        })
}

// A buffer reads the wire from behind. An inverter reads it from the side
// and subtracts it from a full barrel. Either can drive dust directly or
// turn through one strongly powered stone, including a vertical step.
fn analog_hops(
    board: &Layout,
    start: Pos,
    max_height: Option<i32>,
    in_bounds: impl Fn(Pos) -> bool,
    invert: bool,
    destination: Block,
) -> Vec<Hop> {
    let Ok(grid) = Grid::new(board) else {
        return vec![];
    };
    let fits = |p: Pos| in_bounds(p) && y_fits(&grid, p.1, max_height, start.1);
    let mut hops = Vec::new();
    let mut outputs = |cmp: Pos, facing: Dir, mode: Mode| {
        let rear = cmp.step(facing);
        let front = cmp.step(facing.opposite());
        if !fits(front) || grid.at(front).is_some() || grid.at(front.above()).is_some() {
            return;
        }
        let mut emit = |end: Pos, through_stone: bool| {
            let mut blocks = vec![(cmp, Comparator(facing, mode))];
            if mode == Mode::Sub {
                blocks.push((rear, FullBarrel));
            }
            if through_stone {
                blocks.push((front, Conductor(facing)));
            }
            blocks.push((end, destination));
            hops.push((end, blocks));
        };
        if clean_dust(&grid, front, Some(cmp)) {
            emit(front, false);
        }
        for d in DIRS {
            let q = front.step(d);
            if q != cmp
                && grid.at(q).is_some_and(|b| {
                    wire(b) || driver(b, d) || matches!(b, Comparator(..) | Repeater(_))
                })
            {
                return;
            }
        }
        let horizontal = DIRS.map(|d| front.step(d));
        let vertical = max_height.map(|_| [front.above(), front.below()]);
        for end in horizontal.into_iter().chain(vertical.into_iter().flatten()) {
            if end != cmp && end != rear && fits(end) && clean_dust(&grid, end, Some(front)) {
                emit(end, true);
            }
        }
    };
    let powered_side = |cmp: Pos, d: Dir| {
        grid.at(cmp.step(d))
            .is_some_and(|b| wire(b) || driver(b, d))
    };
    if invert {
        for side in DIRS {
            let cmp = start.step(side);
            if !fits(cmp)
                || !can_place(&grid, cmp, Comparator(side, Mode::Sub))
                || powered_side(cmp, side)
            {
                continue;
            }
            for facing in side.sides() {
                let rear = cmp.step(facing);
                if !in_bounds(rear) || !can_place(&grid, rear, FullBarrel) {
                    continue;
                }
                // During routing, avoid changing an existing comparator's reading.
                // Terminal placements are checked on the complete board.
                if destination == Wire && DIRS.iter().any(|&d| {
                    matches!(grid.at(rear.step(d)), Some(Comparator(f, _)) if f == d.opposite())
                }) {
                    continue;
                }
                outputs(cmp, facing, Mode::Sub);
            }
        }
    } else {
        for origin in std::iter::once(start).chain(max_height.map(|_| start.below())) {
            for facing in DIRS {
                let cmp = origin.step(facing.opposite());
                if fits(cmp)
                    && can_place(&grid, cmp, Comparator(facing, Mode::Compare))
                    && !facing.sides().into_iter().any(|d| powered_side(cmp, d))
                {
                    outputs(cmp, facing, Mode::Compare);
                }
            }
        }
    }
    hops
}

pub(super) fn attach_output_inverter(
    board: &Layout,
    start: Pos,
    max_height: Option<i32>,
) -> Vec<Hop> {
    analog_hops(board, start, max_height, |_| true, true, Pad)
}

/// Extend an analog `Pad` at `start_o1` (which becomes `Wire`) to a position
/// satisfying `is_goal(pos)` using 1 or 2 comparator hops (with optional
/// `Conductor` turns / vertical fanout), staying strictly inside
/// `(min_x, max_x, min_z, max_z)` and `max_height`.
/// When `invert` is true, exactly one of the hops is `sub(15, wire)` using a
/// `FullBarrel` + `Comparator(Sub)`, combining inversion and routing without
/// spending an extra comparator.
pub(super) fn route_analog_pad(
    board: &Layout,
    start_o1: Pos,
    max_height: Option<i32>,
    flow_x: Option<(i32, i32)>,
    invert: bool,
    is_goal: impl Fn(Pos) -> bool,
) -> Vec<(Pos, Layout)> {
    route_analog_pad_z(board, start_o1, max_height, flow_x, None, invert, is_goal)
}

pub(super) fn route_analog_pad_z(
    board: &Layout,
    start_o1: Pos,
    max_height: Option<i32>,
    flow_x: Option<(i32, i32)>,
    z_clamp: Option<(i32, i32)>,
    invert: bool,
    is_goal: impl Fn(Pos) -> bool,
) -> Vec<(Pos, Layout)> {
    let mut base = board.clone();
    if let Some(slot) = base.0.iter_mut().find(|(p, _)| *p == start_o1) {
        slot.1 = Wire;
    } else {
        return Vec::new();
    }
    let (min_x, max_x, mut min_z, mut max_z) = clamped_xz_bounds(&base, flow_x, Some(start_o1));
    if let Some((zlo, zhi)) = z_clamp {
        min_z = zlo;
        max_z = zhi;
    }
    let in_xz = |p: Pos| p.0 >= min_x && p.0 <= max_x && p.2 >= min_z && p.2 <= max_z;

    let hops =
        |board: &Layout, start, invert| analog_hops(board, start, max_height, in_xz, invert, Wire);
    let mut out: Vec<(Pos, Layout)> = Vec::new();
    let finish = |out: &mut Vec<(Pos, Layout)>, board: &Layout, p: Pos, extra: &[(Pos, Block)]| {
        // Keep at most two alternatives per layer for pad ordering.
        if is_goal(p) && out.iter().filter(|(q, _)| q.1 == p.1).count() < 2 {
            let mut layout = board.clone();
            layout.0.extend_from_slice(extra);
            layout.0.last_mut().unwrap().1 = Pad;
            out.push((p, layout));
        }
    };
    let first = hops(&base, start_o1, invert);
    for (p, blocks) in &first {
        finish(&mut out, &base, *p, blocks);
    }
    // Prefer a single hop, then inversion on the first of two hops.
    let two_hops = |out: &mut Vec<(Pos, Layout)>, starts: Vec<Hop>, invert_last| {
        for (p, blocks) in starts.into_iter().take(48) {
            let mut mid = base.clone();
            mid.0.extend(blocks);
            for (end, extra) in hops(&mid, p, invert_last) {
                finish(out, &mid, end, &extra);
                if out.len() >= 6 {
                    return;
                }
            }
        }
    };
    if out.is_empty() {
        two_hops(&mut out, first, false);
    }
    if invert && out.is_empty() {
        two_hops(&mut out, hops(&base, start_o1, false), true);
    }
    out.sort_by_key(|(p, _)| p.1);
    out
}

/// Place a fresh `final_o2` `Pad` on the East edge (`x == east_x`) and route
/// Stage 2's `q2_o2` into it via a 1-way dust + repeater bridge (used by `--flow`
/// when `q2_o2` is not already on `east_x`).
/// `o1_y` and `flag_first` restrict candidate Y layers so `Pad` scan order `(Y, Z, X)`
/// can always satisfy the requested output order (after optional `flip_z`).
pub(super) fn attach_east_flag_or_pad(
    board: &Layout,
    q2_o2: Pos,
    o1_y: i32,
    flag_first: bool,
    east_x: i32,
    west_x: i32,
    max_height: Option<i32>,
) -> Vec<(Pos, Layout)> {
    let Ok(grid) = Grid::new(board) else {
        return Vec::new();
    };
    let (Pos(_, _, z0), Pos(_, _, h)) = board.bounds();
    let mut base = board.clone();
    if let Some(slot) = base.0.iter_mut().find(|(p, _)| *p == q2_o2) {
        slot.1 = Wire;
    } else {
        return Vec::new();
    }
    let y_order_ok = |y: i32| if flag_first { y <= o1_y } else { y >= o1_y };
    let mut y_opts = Vec::new();
    for y in [o1_y, q2_o2.1, o1_y + 1, o1_y - 1, o1_y + 2, o1_y - 2] {
        if y_order_ok(y) && y_fits(&grid, y, max_height, q2_o2.1) && !y_opts.contains(&y) {
            y_opts.push(y);
        }
    }
    let mut out = Vec::new();
    for y in y_opts {
        for z in (z0 - 2)..=(z0 + h + 1) {
            let pad = Pos(east_x, y, z);
            if !clean_dust(&grid, pad, None) {
                continue;
            }
            let mut with_pad = base.clone();
            with_pad.0.push((pad, Pad));
            if let Some(br2) =
                route_flag_bridge(&with_pad, q2_o2, pad, max_height, Some((west_x, east_x)))
            {
                with_pad.0.extend(br2);
                out.push((pad, with_pad));
                if out.len() >= 4 {
                    return out;
                }
            }
        }
    }
    out
}

/// Isolate `q2_o2` via a 1-way `Repeater` into a fresh `final_o2` `Pad` so `F1`
/// cannot backfeed into internal consumers of Stage 2's `q2_o2`.
pub(super) fn attach_flag_or_pad(
    board: &Layout,
    q2_o2: Pos,
    max_height: Option<i32>,
    allow_below: bool,
) -> Vec<Hop> {
    let Ok(grid) = Grid::new(board) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let origins: Vec<Pos> = if allow_below && max_height.is_some() {
        vec![q2_o2, q2_o2.below()]
    } else {
        vec![q2_o2]
    };
    for orig in origins {
        for d in DIRS {
            // Repeater at `rep = orig.step(d)` facing `d.opposite()` (rear = orig, output = pad).
            let rep = orig.step(d);
            let pad = rep.step(d);
            if !y_fits(&grid, rep.1, max_height, q2_o2.1) {
                continue;
            }
            if !repeater_safe_3d(&grid, rep, d.opposite()) {
                continue;
            }
            if grid.at(pad).is_some()
                || grid.at(pad.below()).is_some()
                || grid.at(pad.above()).is_some()
            {
                continue;
            }
            let pad_clean = DIRS.iter().all(|&dir| {
                let q = pad.step(dir);
                (q == rep
                    || !grid.at(q).is_some_and(|b| {
                        wire(b)
                            || driver(b, dir)
                            || matches!(b, Solid | Conductor(_) | InputWire(_))
                    }))
                    && !grid.at(q.above()).is_some_and(Block::dust)
                    && !grid.at(q.below()).is_some_and(Block::dust)
            });
            if pad_clean {
                out.push((pad, vec![(rep, Repeater(d.opposite())), (pad, Pad)]));
            }
        }
    }
    out
}

/// For `--flow`, if an input (`A` or `B`) sits slightly East of `west_x`, bring
/// it to `west_x` by placing `InputWire(id)` (or `Source(id)`) at `(west_x, y, z)`
/// driving 1 or 2 `Comparator(West, Compare)` hops into `Conductor(West)` at `pos`.
pub(super) fn align_input_to_west(
    board: &Layout,
    inp_pos: Pos,
    inp_block: Block,
    west_x: i32,
    max_height: Option<i32>,
) -> Option<Layout> {
    let dist = inp_pos.0 - west_x;
    if dist == 0 {
        return Some(board.clone());
    }
    if dist != 2 && dist != 4 {
        return None;
    }
    let mut base = board.clone();
    base.0.iter_mut().find(|(p, _)| *p == inp_pos)?.1 = Conductor(West);
    let grid = Grid::new(&base).ok()?;
    let y = inp_pos.1;
    let z = inp_pos.2;
    if !y_fits(&grid, y, max_height, y) {
        return None;
    }
    let port = Pos(west_x, y, z);
    if grid.at(port).is_some() || grid.at(port.below()).is_some() || grid.at(port.above()).is_some()
    {
        return None;
    }
    if matches!(inp_block, InputWire(_)) {
        // Keep Probe's external wire driver clear of adjacent Y layers on the West edge.
        let collide = base.0.iter().any(|&(p, b)| {
            matches!(b, InputWire(_)) && p.0 == port.0 && p.2 == port.2 && p.1.abs_diff(y) <= 1
        });
        if collide {
            return None;
        }
    }
    let mut added = vec![(port, inp_block)];
    let cmp_ok = |p: Pos| {
        grid.at(p).is_none()
            && grid.at(p.above()).is_none()
            && grid
                .at(p.below())
                .is_none_or(|b| Comparator(West, Mode::Compare).can_rest_on(b))
            && West
                .sides()
                .into_iter()
                .all(|s| !grid.at(p.step(s)).is_some_and(|b| wire(b) || driver(b, s)))
    };
    if dist == 2 {
        let cmp = Pos(west_x + 1, y, z);
        if !cmp_ok(cmp) {
            return None;
        }
        added.push((cmp, Comparator(West, Mode::Compare)));
    } else {
        let cmp1 = Pos(west_x + 1, y, z);
        let mid = Pos(west_x + 2, y, z);
        let cmp2 = Pos(west_x + 3, y, z);
        if !cmp_ok(cmp1)
            || !cmp_ok(cmp2)
            || grid.at(mid).is_some()
            || grid.at(mid.above()).is_some()
            || DIRS.iter().any(|&d| {
                let q = mid.step(d);
                q != cmp1
                    && q != cmp2
                    && grid.at(q).is_some_and(|b| {
                        wire(b) || driver(b, d) || matches!(b, Comparator(..) | Repeater(_))
                    })
            })
        {
            return None;
        }
        added.push((cmp1, Comparator(West, Mode::Compare)));
        added.push((mid, Conductor(West)));
        added.push((cmp2, Comparator(West, Mode::Compare)));
    }
    base.0.extend(added);
    Some(base)
}

fn input_positions(layout: &Layout) -> Vec<Pos> {
    layout
        .0
        .iter()
        .filter_map(|&(p, b)| matches!(b, Source(A | B | C) | InputWire(A | B | C)).then_some(p))
        .collect()
}

pub(super) fn ports_valid(layout: &Layout, flow: bool) -> bool {
    let (Pos(fx, _, fz), Pos(fw, _, fh)) = layout.bounds();
    let on_perim = |Pos(x, _, z): Pos| x == fx || x == fx + fw - 1 || z == fz || z == fz + fh - 1;
    let pads = layout.pads();
    if pads.iter().any(|&p| !on_perim(p)) {
        return false;
    }
    let wire_inputs: Vec<Pos> = layout
        .0
        .iter()
        .filter_map(|&(p, b)| matches!(b, InputWire(_)).then_some(p))
        .collect();
    if wire_inputs.iter().any(|&p| !on_perim(p)) {
        return false;
    }
    // Ensure external Probe comparators on stacked wire inputs never collide in Y.
    for i in 0..wire_inputs.len() {
        for j in i + 1..wire_inputs.len() {
            let (a, b) = (wire_inputs[i], wire_inputs[j]);
            if a.0 == b.0 && a.2 == b.2 && a.1.abs_diff(b.1) <= 1 {
                return false;
            }
        }
    }
    if flow {
        if fw < 2 {
            return false;
        }
        let inputs = input_positions(layout);
        if inputs.iter().any(|&p| p.0 != fx) || pads.iter().any(|&p| p.0 != fx + fw - 1) {
            return false;
        }
    }
    true
}
