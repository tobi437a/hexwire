//! Connect the carry to the next copy without coupling other nets.
use super::*;

/// Route a binary 0/15 signal from `start_f` (already `Wire` on `base`) to a
/// final `Repeater(rep_dir, 1)` at `rep` pointing into `target_pos` (`Pad` or `Wire`),
/// ensuring zero modulo-pitch overlap and zero cross-slice interference.
#[allow(clippy::too_many_arguments)]
fn route_tiled_leg(
    base: &Layout,
    start_f: Pos,
    target_pos: Pos,
    rep: Pos,
    rep_dir: Dir,
    cin_pos: Pos,
    west_x: i32,
    east_x: i32,
    tile: TileSpec,
    max_height: Option<i32>,
    z_band: Option<(i32, i32)>,
) -> Option<Vec<(Pos, Block)>> {
    let delta = tile.delta();
    let grid = Grid::new(base).ok()?;
    let (Pos(_, _, bz), Pos(_, _, bl)) = base.bounds();
    let south_z = bz + bl - 1;
    let is_3d = tile.axis == TileAxis::Y || max_height.is_some();
    let top_y = (cin_pos.1 + delta.1).max(target_pos.1);

    let cell_free = |p: Pos| -> bool {
        grid.at(p).is_none()
            && grid.at(p.offset(delta.0, delta.1, delta.2)).is_none()
            && grid.at(p.offset(-delta.0, -delta.1, -delta.2)).is_none()
    };
    let preserves_cin = |p: Pos| -> bool {
        if p.0 < west_x || p.0 > east_x {
            return false;
        }
        if let Some((zlo, zhi)) = z_band
            && (p.2 < zlo || p.2 > zhi)
        {
            return false;
        }
        if tile.axis == TileAxis::Y && cin_pos.0 != west_x {
            if cin_pos.2 == bz && p.2 < bz {
                return false;
            }
            if cin_pos.2 == south_z && p.2 > south_z {
                return false;
            }
        }
        true
    };
    let y_ok = |y: i32| -> bool {
        match tile.axis {
            TileAxis::Y => y > grid.min.1 && y <= top_y,
            TileAxis::Z => y_fits(&grid, y, max_height, cin_pos.1),
        }
    };
    if !preserves_cin(rep) || !y_ok(rep.1) {
        return None;
    }
    if !cell_free(rep) || !cell_free(rep.below()) || !repeater_safe_3d(&grid, rep, rep_dir) {
        return None;
    }
    if rep_dir.sides().into_iter().any(|s| {
        let q = rep.step(s);
        grid.at(q.offset(delta.0, delta.1, delta.2))
            .is_some_and(|b| driver(b, s))
            || grid
                .at(q.offset(-delta.0, -delta.1, -delta.2))
                .is_some_and(|b| driver(b, s))
    }) || [-1, 1].into_iter().any(|s| {
        let rs = rep.offset(s * delta.0, s * delta.1, s * delta.2);
        DIRS.iter()
            .any(|&d| grid.at(rs.step(d)).is_some_and(Block::dust))
    }) {
        return None;
    }

    let rear = rep.step(rep_dir);
    if rear == start_f || (is_3d && rear == start_f.below()) {
        return Some(vec![(rep, Repeater(rep_dir, 1))]);
    }

    let (z_lo, z_hi) = z_band.unwrap_or((bz - 4, south_z + 4));
    let wire_ok = |p: Pos, allow_touch: Option<Pos>, allow_above: Option<Pos>| -> bool {
        if p == target_pos
            || p == target_pos.below()
            || p == rep
            || p == rep.below()
            || !preserves_cin(p)
            || !y_ok(p.1)
            || p.2 < z_lo
            || p.2 > z_hi
        {
            return false;
        }
        if !cell_free(p) || !cell_free(p.below()) {
            return false;
        }
        if !wire_safe_3d(&grid, p, allow_touch, allow_above, false) {
            return false;
        }
        if DIRS.iter().any(|&d| {
            let q = p.step(d);
            q == target_pos || q.above() == target_pos || q.below() == target_pos
        }) {
            return false;
        }
        for s in [-1, 1] {
            let ps = p.offset(s * delta.0, s * delta.1, s * delta.2);
            // Dust at `p` must not receive strong power or dust/arm coupling from adjacent slices.
            if grid
                .at(ps.above())
                .is_some_and(|b| matches!(b, Source(FULL) | Conductor | InputWire(_)))
            {
                return false;
            }
            if DIRS.iter().any(|&d| {
                let q = ps.step(d);
                let sup_q = ps.below().step(d);
                grid.at(q).is_some_and(|b| {
                    b.dust()
                        || matches!(
                            b,
                            Source(FULL)
                                | Conductor
                                | InputWire(_)
                                | Comparator(..)
                                | Repeater(..)
                        )
                }) || grid.at(q.above()).is_some_and(Block::dust)
                    || grid.at(q.below()).is_some_and(Block::dust)
                    || matches!(grid.at(sup_q), Some(Comparator(f, _) | Repeater(f, _)) if f == d.opposite())
            }) {
                return false;
            }
        }
        true
    };

    let mut goals = Vec::new();
    if wire_ok(rear, Some(start_f), None) {
        goals.push(rear);
    }
    if is_3d && wire_ok(rear.above(), Some(start_f), None) {
        goals.push(rear.above());
    }
    if goals.is_empty() {
        return None;
    }

    let mut dist: HashMap<Pos, (u8, Option<Pos>)> = HashMap::new();
    let mut queue = VecDeque::new();
    let mut push_start = |p: Pos, allow_touch: Option<Pos>, allow_above: Option<Pos>| {
        if !dist.contains_key(&p) && wire_ok(p, allow_touch, allow_above) {
            dist.insert(p, (1, None));
            queue.push_back(p);
        }
    };
    for d in DIRS {
        let q = start_f.step(d);
        push_start(q, Some(start_f), None);
        if is_3d {
            if grid.at(start_f.above()).is_none() && matches!(grid.at(q), None | Some(Solid)) {
                push_start(q.above(), Some(start_f), None);
            }
            if grid.at(q).is_none() {
                push_start(q.below(), Some(start_f), None);
            }
        }
    }
    if is_3d {
        let mut conds = Vec::new();
        if matches!(grid.at(start_f.below()), Some(Conductor)) {
            conds.push(start_f.below());
        }
        for d in DIRS {
            let q = start_f.step(d);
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
        if goals.contains(&cur) {
            let mut path = Vec::new();
            let mut trace = Some(cur);
            while let Some(p) = trace {
                path.push(p);
                trace = dist[&p].1;
            }
            path.reverse();
            let mut placed: HashSet<Pos> = HashSet::with_capacity(path.len() * 2 + 2);
            let mut self_ok = true;
            for &p in path.iter().chain(&[rep]) {
                for cell in [p, p.below()] {
                    if placed.contains(&cell.offset(delta.0, delta.1, delta.2))
                        || placed.contains(&cell.offset(-delta.0, -delta.1, -delta.2))
                    {
                        self_ok = false;
                        break;
                    }
                    placed.insert(cell);
                }
                if !self_ok {
                    break;
                }
            }
            if self_ok && let Some(wire_blocks) = materialize_binary_run(&grid, &path) {
                let mut added = wire_blocks;
                added.push((rep, Repeater(rep_dir, 1)));
                return Some(added);
            }
        }
        if len >= 26 {
            continue;
        }
        for d in DIRS {
            let q = cur.step(d);
            let mut steps = [Some(q), None, None];
            if is_3d {
                if grid.at(cur.above()).is_none() && matches!(grid.at(q), None | Some(Solid)) {
                    steps[1] = Some(q.above());
                }
                if grid.at(q).is_none() {
                    steps[2] = Some(q.below());
                }
            }
            for nxt in steps.into_iter().flatten() {
                if dist.contains_key(&nxt) {
                    continue;
                }
                if wire_ok(nxt, None, None) {
                    dist.insert(nxt, (len + 1, Some(cur)));
                    queue.push_back(nxt);
                }
            }
        }
    }
    None
}

/// Route the already-ORed carry/borrow signal from `start_f` (converted to `Wire`)
/// directly into `target_cout = cin_pos + tile.delta()` via a final `Repeater`
/// pointing into `target_cout`.
#[allow(clippy::too_many_arguments)]
fn route_carry_climb(
    board_or: &Layout,
    start_f: Pos,
    cin_pos: Pos,
    west_x: i32,
    east_x: i32,
    tile: TileSpec,
    max_height: Option<i32>,
    z_band: Option<(i32, i32)>,
) -> Vec<Layout> {
    let delta = tile.delta();
    let target_cout = Pos(
        cin_pos.0 + delta.0,
        cin_pos.1 + delta.1,
        cin_pos.2 + delta.2,
    );
    let mut base = board_or.clone();
    if let Some(slot) = base.0.iter_mut().find(|(p, _)| *p == start_f) {
        slot.1 = Wire;
    } else {
        return Vec::new();
    }
    let Ok(grid) = Grid::new(&base) else {
        return Vec::new();
    };
    if grid.at(target_cout).is_some()
        || grid.at(target_cout.below()).is_some()
        || grid.at(target_cout.above()).is_some()
    {
        return Vec::new();
    }
    if DIRS.iter().any(|&d| {
        let q = target_cout.step(d);
        grid.at(q).is_some_and(|b| {
            b.dust() || matches!(b, Comparator(..) | Repeater(..) | Source(_) | InputWire(_))
        }) || grid.at(q.above()).is_some_and(Block::dust)
            || grid.at(q.below()).is_some_and(Block::dust)
    }) {
        return Vec::new();
    }

    let rep_dirs: &[Dir] = match tile.axis {
        TileAxis::Z => &[North],
        TileAxis::Y => &DIRS,
    };
    let mut results = Vec::new();
    for &rep_dir in rep_dirs {
        let rep = target_cout.step(rep_dir);
        if let Some(leg) = route_tiled_leg(
            &base,
            start_f,
            target_cout,
            rep,
            rep_dir,
            cin_pos,
            west_x,
            east_x,
            tile,
            max_height,
            z_band,
        ) {
            let mut l = base.clone();
            l.0.extend(leg);
            l.0.push((target_cout, Pad));
            results.push(l);
            if results.len() >= 4 {
                break;
            }
        }
    }
    results
}

/// Route `f1_pos` and `f2_pos` independently up/across to an OR junction `merge_pos`
/// feeding the final carry-out `Repeater(rep_dir, 1)` into `target_cout = cin_pos + delta`.
/// Useful when the slice body is too tight for an internal `F1 -> F2` bridge.
#[allow(clippy::too_many_arguments)]
fn route_carry_dual(
    board: &Layout,
    f1_pos: Pos,
    f2_pos: Pos,
    cin_pos: Pos,
    west_x: i32,
    east_x: i32,
    tile: TileSpec,
    max_height: Option<i32>,
    z_band: Option<(i32, i32)>,
) -> Vec<Layout> {
    let delta = tile.delta();
    let target_cout = Pos(
        cin_pos.0 + delta.0,
        cin_pos.1 + delta.1,
        cin_pos.2 + delta.2,
    );
    let mut base = board.clone();
    if let Some(slot) = base.0.iter_mut().find(|(p, _)| *p == f2_pos) {
        slot.1 = Wire;
    } else {
        return Vec::new();
    }
    let Ok(grid) = Grid::new(&base) else {
        return Vec::new();
    };
    if grid.at(target_cout).is_some()
        || grid.at(target_cout.below()).is_some()
        || grid.at(target_cout.above()).is_some()
    {
        return Vec::new();
    }
    if DIRS.iter().any(|&d| {
        let q = target_cout.step(d);
        grid.at(q).is_some_and(|b| {
            b.dust() || matches!(b, Comparator(..) | Repeater(..) | Source(_) | InputWire(_))
        }) || grid.at(q.above()).is_some_and(Block::dust)
            || grid.at(q.below()).is_some_and(Block::dust)
    }) {
        return Vec::new();
    }
    let cell_free = |p: Pos| -> bool {
        grid.at(p).is_none()
            && grid.at(p.offset(delta.0, delta.1, delta.2)).is_none()
            && grid.at(p.offset(-delta.0, -delta.1, -delta.2)).is_none()
    };
    let (Pos(_, _, bz), Pos(_, _, bl)) = base.bounds();
    let south_z = bz + bl - 1;
    let preserves_cin = |p: Pos| -> bool {
        if p.0 < west_x || p.0 > east_x {
            return false;
        }
        if let Some((zlo, zhi)) = z_band
            && (p.2 < zlo || p.2 > zhi)
        {
            return false;
        }
        if tile.axis == TileAxis::Y && cin_pos.0 != west_x {
            if cin_pos.2 == bz && p.2 < bz {
                return false;
            }
            if cin_pos.2 == south_z && p.2 > south_z {
                return false;
            }
        }
        true
    };
    let rep_dirs: &[Dir] = match tile.axis {
        TileAxis::Z => &[North],
        TileAxis::Y => &DIRS,
    };
    let mut results = Vec::new();
    for &rep_dir in rep_dirs {
        let rep = target_cout.step(rep_dir);
        let merge = rep.step(rep_dir);
        let merge_clean_tiled = [-1, 1].into_iter().all(|s| {
            let ms = merge.offset(s * delta.0, s * delta.1, s * delta.2);
            let rs = rep.offset(s * delta.0, s * delta.1, s * delta.2);
            let no_merge_above = !grid
                .at(ms.above())
                .is_some_and(|b| matches!(b, Source(FULL) | Conductor | InputWire(_)));
            let no_merge_adj = DIRS.iter().all(|&d| {
                let q = ms.step(d);
                let sup_q = ms.below().step(d);
                !grid.at(q).is_some_and(|b| {
                    b.dust()
                        || matches!(
                            b,
                            Source(FULL)
                                | Conductor
                                | InputWire(_)
                                | Comparator(..)
                                | Repeater(..)
                        )
                }) && !grid.at(q.above()).is_some_and(Block::dust)
                    && !grid.at(q.below()).is_some_and(Block::dust)
                    && !matches!(grid.at(sup_q), Some(Comparator(f, _) | Repeater(f, _)) if f == d.opposite())
            });
            let no_rep_lock = rep_dir
                .sides()
                .into_iter()
                .all(|side| !grid.at(rs.step(side)).is_some_and(|b| driver(b, side)));
            let no_rep_reshape = DIRS.iter().all(|&d| !grid.at(rs.step(d)).is_some_and(Block::dust));
            no_merge_above && no_merge_adj && no_rep_lock && no_rep_reshape
        });
        if !preserves_cin(rep)
            || !preserves_cin(merge)
            || !cell_free(rep)
            || !cell_free(rep.below())
            || !cell_free(merge)
            || !cell_free(merge.below())
            || !repeater_safe_3d(&grid, rep, rep_dir)
            || !wire_safe_3d(&grid, merge, None, None, false)
            || !merge_clean_tiled
        {
            continue;
        }
        let mut with_head = base.clone();
        with_head.0.push((target_cout, Pad));
        with_head.0.push((rep, Repeater(rep_dir, 1)));
        with_head.0.push((merge, Wire));
        // Try pairs of distinct entry directions into `merge` (one for F2, one for F1),
        // in both routing orders so the first leg doesn't starve the second.
        let entry_dirs: Vec<Dir> = DIRS
            .into_iter()
            .filter(|&d| d != rep_dir.opposite())
            .collect();
        for (first_f, second_f) in [(f2_pos, f1_pos), (f1_pos, f2_pos)] {
            for &d1 in &entry_dirs {
                let Some(leg1) = route_tiled_leg(
                    &with_head,
                    first_f,
                    merge,
                    merge.step(d1),
                    d1,
                    cin_pos,
                    west_x,
                    east_x,
                    tile,
                    max_height,
                    z_band,
                ) else {
                    continue;
                };
                let mut with_first = with_head.clone();
                with_first.0.extend(leg1);
                for &d2 in &entry_dirs {
                    if d2 == d1 {
                        continue;
                    }
                    if let Some(leg2) = route_tiled_leg(
                        &with_first,
                        second_f,
                        merge,
                        merge.step(d2),
                        d2,
                        cin_pos,
                        west_x,
                        east_x,
                        tile,
                        max_height,
                        z_band,
                    ) {
                        let mut done = with_first.clone();
                        done.0.extend(leg2);
                        results.push(done);
                        break;
                    }
                }
            }
            if results.len() >= 4 {
                break;
            }
        }
    }
    results
}

pub(super) fn build_tiled_candidates(
    board: Layout,
    ports: &outputs::Ports,
    flag_index: usize,
    tile: TileSpec,
    max_height: Option<i32>,
) -> Vec<Layout> {
    let mut built = Vec::new();
    for (cur, [c_p1_o2, c_o1, c_o2, c_q2_c]) in ports.orientations(&board) {
        let (Pos(bx, _, _), Pos(bw, _, bl)) = cur.bounds();
        let z_ok = tile.axis != TileAxis::Z || bl <= tile.pitch;
        if bw >= 2 && z_ok {
            // Align A and B onto the West face `bx`.
            let ab_list: Vec<(Pos, Block)> = cur
                .0
                .iter()
                .copied()
                .filter(|&(_, b)| matches!(b, InputWire(A | B)))
                .collect();
            let mut aligned_cur = Some(cur.clone());
            for (ip, ib) in ab_list {
                if ip.0 != bx {
                    aligned_cur =
                        aligned_cur.and_then(|l| align_input_to_west(&l, ip, ib, bx, max_height));
                }
            }
            if let Some(cur_ab) = aligned_cur {
                let (Pos(bx1, _, bz1), Pos(bw1, _, bl1)) = cur_ab.bounds();
                let east1 = bx1 + bw1 - 1;
                let south1 = bz1 + bl1 - 1;
                // Prepare C port options:
                // - Y-tiling: Cin on West, North, or South perimeter (keep East for O1).
                // - Z-tiling: Cin on North edge `z == bz1` so Cout lands on `bz1 + pitch`.
                let mut c_opts: Vec<(Pos, Layout)> = Vec::new();
                match tile.axis {
                    TileAxis::Y => {
                        if c_q2_c.0 == bx1
                            || ((c_q2_c.2 == bz1 || c_q2_c.2 == south1) && c_q2_c.0 < east1)
                        {
                            c_opts.push((c_q2_c, cur_ab.clone()));
                        }
                        if c_q2_c.0 != bx1
                            && let Some(l) = route_c_bus_goal(
                                &cur_ab,
                                c_q2_c,
                                InputMode::Wire,
                                max_height,
                                Some((bx1, east1 + 2)),
                                None,
                                |p| p.0 == bx1,
                            )
                            && l.bounds().0.0 == bx1
                            && let Some(nc) =
                                l.0.iter()
                                    .find_map(|&(p, b)| (b == InputWire(C)).then_some(p))
                        {
                            c_opts.push((nc, l));
                        }
                        if c_opts.is_empty()
                            && let Some(l) = route_c_bus_goal(
                                &cur_ab,
                                c_q2_c,
                                InputMode::Wire,
                                max_height,
                                Some((bx1, east1)),
                                None,
                                |p| {
                                    let (Pos(_, _, z0), Pos(_, _, l0)) = cur_ab.bounds();
                                    p.0 == bx1 || p.2 <= z0 || p.2 >= z0 + l0 - 1
                                },
                            )
                            && l.bounds().0.0 == bx1
                            && let Some(nc) =
                                l.0.iter()
                                    .find_map(|&(p, b)| (b == InputWire(C)).then_some(p))
                        {
                            c_opts.push((nc, l));
                        }
                    }
                    TileAxis::Z => {
                        if bl1 <= tile.pitch {
                            if c_q2_c.2 == bz1 && c_q2_c.0 < east1 {
                                c_opts.push((c_q2_c, cur_ab.clone()));
                            }
                            let z_targets: Vec<i32> = if bl1 < tile.pitch {
                                vec![bz1, bz1 - 1]
                            } else {
                                vec![bz1]
                            };
                            for z_north in z_targets {
                                let zb = Some((z_north, z_north + tile.pitch - 1));
                                if let Some(l) = route_c_bus_goal(
                                    &cur_ab,
                                    c_q2_c,
                                    InputMode::Wire,
                                    max_height,
                                    Some((bx1, east1)),
                                    zb,
                                    |p| p.2 == z_north && p.0 < east1,
                                ) && l.bounds().0.0 == bx1
                                    && l.bounds().1.2 <= tile.pitch
                                    && let Some(nc) =
                                        l.0.iter()
                                            .find_map(|&(p, b)| (b == InputWire(C)).then_some(p))
                                    && !c_opts.iter().any(|(p, _)| *p == nc)
                                {
                                    c_opts.push((nc, l));
                                }
                            }
                        }
                    }
                }

                for (cin_pos, cur_abc) in c_opts {
                    let (Pos(bx2, _, bz2), Pos(bw2, _, bl2)) = cur_abc.bounds();
                    let east2 = bx2 + bw2 - 1;
                    if bx2 != bx1 || (tile.axis == TileAxis::Z && bl2 > tile.pitch) {
                        continue;
                    }
                    let zb2 = match tile.axis {
                        TileAxis::Z => Some((bz2, bz2 + tile.pitch - 1)),
                        TileAxis::Y if cin_pos.0 != bx2 => {
                            let south2 = bz2 + bl2 - 1;
                            if cin_pos.2 == bz2 {
                                Some((bz2, south2 + 4))
                            } else if cin_pos.2 == south2 {
                                Some((bz2 - 4, south2))
                            } else {
                                None
                            }
                        }
                        TileAxis::Y => None,
                    };
                    let o1_opts: Vec<(Pos, Layout)> = if !ports.invert() && c_o1.0 == east2 {
                        vec![(c_o1, cur_abc)]
                    } else {
                        let mut opts = route_analog_pad_z(
                            &cur_abc,
                            c_o1,
                            max_height,
                            Some((bx2, east2)),
                            zb2,
                            ports.invert(),
                            |p| p.0 == east2,
                        );
                        if opts.is_empty() {
                            opts = route_analog_pad_z(
                                &cur_abc,
                                c_o1,
                                max_height,
                                Some((bx2, east2 + 2)),
                                zb2,
                                ports.invert(),
                                |p| p.0 >= east2,
                            );
                        }
                        opts
                    };
                    for (fo1, cur1) in o1_opts {
                        let (Pos(bx3, _, _), Pos(bw3, _, _)) = cur1.bounds();
                        let east3 = bx3 + bw3 - 1;
                        if bx3 != bx2 || fo1.0 != east3 {
                            continue;
                        }
                        let delta = tile.delta();
                        let cout_pos = Pos(
                            cin_pos.0 + delta.0,
                            cin_pos.1 + delta.1,
                            cin_pos.2 + delta.2,
                        );
                        let want_first = if flag_index == 0 { cout_pos } else { fo1 };
                        // Path A: Merge F1 into Stage 2's flag pad `c_o2` inside the slice body,
                        // then climb/route the merged signal to `target_cout`.
                        if ports.can_merge()
                            && let Some(bridge) = route_flag_bridge_z(
                                &cur1,
                                c_p1_o2,
                                c_o2,
                                max_height,
                                Some((bx3, east3)),
                                zb2,
                            )
                        {
                            let mut with_or = cur1.clone();
                            with_or.0.extend(bridge);
                            for done in route_carry_climb(
                                &with_or, c_o2, cin_pos, bx3, east3, tile, max_height, zb2,
                            ) {
                                let pads = done.pads();
                                if pads.len() == 2 && pads[0] == want_first {
                                    built.push(done);
                                }
                            }
                        }
                        // Path B: Route F1 and F2 independently to an OR junction feeding
                        // the carry-out repeater (works even when the body is tight or
                        // `q2_o2` has an internal reader).
                        for done in route_carry_dual(
                            &cur1, c_p1_o2, c_o2, cin_pos, bx3, east3, tile, max_height, zb2,
                        ) {
                            let pads = done.pads();
                            if pads.len() == 2 && pads[0] == want_first {
                                built.push(done);
                            }
                        }
                    }
                }
            }
        }
    }
    built
}
