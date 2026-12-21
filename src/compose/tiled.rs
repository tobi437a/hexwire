//! Connect the carry to the next copy without coupling other nets.
use super::{
    binary::{for_dust_steps, seed_wire_starts, trace_path},
    *,
};

struct TiledCtx {
    delta: Pos,
    cin_pos: Pos,
    west_x: i32,
    east_x: i32,
    tile: TileSpec,
    max_height: Option<i32>,
    z_band: Option<(i32, i32)>,
}

impl TiledCtx {
    fn target_cout(&self) -> Pos {
        Pos(
            self.cin_pos.0 + self.delta.0,
            self.cin_pos.1 + self.delta.1,
            self.cin_pos.2 + self.delta.2,
        )
    }

    fn rep_dirs(&self) -> &'static [Dir] {
        match self.tile.axis {
            TileAxis::Z => &[North],
            TileAxis::Y => &DIRS,
        }
    }

    fn cell_free(&self, grid: &Grid, p: Pos) -> bool {
        let d = self.delta;
        grid.at(p).is_none()
            && grid.at(p.offset(d.0, d.1, d.2)).is_none()
            && grid.at(p.offset(-d.0, -d.1, -d.2)).is_none()
    }

    fn preserves_cin(&self, p: Pos, bz: i32, south_z: i32) -> bool {
        if p.0 < self.west_x || p.0 > self.east_x {
            return false;
        }
        if let Some((zlo, zhi)) = self.z_band
            && (p.2 < zlo || p.2 > zhi)
        {
            return false;
        }
        if self.tile.axis == TileAxis::Y && self.cin_pos.0 != self.west_x {
            if self.cin_pos.2 == bz && p.2 < bz {
                return false;
            }
            if self.cin_pos.2 == south_z && p.2 > south_z {
                return false;
            }
        }
        true
    }

    fn target_cout_clear(&self, grid: &Grid, target_cout: Pos) -> bool {
        if grid.at(target_cout).is_some()
            || grid.at(target_cout.below()).is_some()
            || grid.at(target_cout.above()).is_some()
        {
            return false;
        }
        !DIRS.iter().any(|&d| {
            let q = target_cout.step(d);
            grid.at(q).is_some_and(|b| {
                b.dust() || matches!(b, Comparator(..) | Repeater(..) | Source(_) | InputWire(_))
            }) || grid.at(q.above()).is_some_and(Block::dust)
                || grid.at(q.below()).is_some_and(Block::dust)
        })
    }

    fn wire_clean_tiled(&self, grid: &Grid, p: Pos) -> bool {
        let delta = self.delta;
        [-1, 1].into_iter().all(|s| {
            let ps = p.offset(s * delta.0, s * delta.1, s * delta.2);
            // Dust at `p` must not receive strong power or dust/arm coupling from adjacent slices.
            if grid
                .at(ps.above())
                .is_some_and(|b| matches!(b, Source(FULL) | Conductor | InputWire(_)))
            {
                return false;
            }
            !DIRS.iter().any(|&d| {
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
            })
        })
    }

    fn rep_clean_tiled(&self, grid: &Grid, rep: Pos, rep_dir: Dir) -> bool {
        let delta = self.delta;
        [-1, 1].into_iter().all(|s| {
            let rs = rep.offset(s * delta.0, s * delta.1, s * delta.2);
            !rep_dir
                .sides()
                .into_iter()
                .any(|side| grid.at(rs.step(side)).is_some_and(|b| driver(b, side)))
                && !DIRS
                    .iter()
                    .any(|&d| grid.at(rs.step(d)).is_some_and(Block::dust))
        })
    }

    /// Route a binary 0/15 signal from `start_f` (already `Wire` on `base`) to a
    /// final `Repeater(rep_dir, 1)` at `rep` pointing into `target_pos` (`Pad` or `Wire`),
    /// ensuring zero modulo-pitch overlap and zero cross-slice interference.
    fn route_leg(
        &self,
        base: &Layout,
        start_f: Pos,
        target_pos: Pos,
        rep: Pos,
        rep_dir: Dir,
    ) -> Option<Vec<(Pos, Block)>> {
        let delta = self.delta;
        let grid = Grid::new(base).ok()?;
        let (Pos(_, _, bz), Pos(_, _, bl)) = base.bounds();
        let south_z = bz + bl - 1;
        let is_3d = self.tile.axis == TileAxis::Y || self.max_height.is_some();
        let top_y = (self.cin_pos.1 + delta.1).max(target_pos.1);

        let y_ok = |y: i32| -> bool {
            match self.tile.axis {
                TileAxis::Y => y > grid.min.1 && y <= top_y,
                TileAxis::Z => y_fits(&grid, y, self.max_height, self.cin_pos.1),
            }
        };
        if !self.preserves_cin(rep, bz, south_z)
            || !y_ok(rep.1)
            || !self.cell_free(&grid, rep)
            || !self.cell_free(&grid, rep.below())
            || !repeater_safe_3d(&grid, rep, rep_dir)
            || !self.rep_clean_tiled(&grid, rep, rep_dir)
        {
            return None;
        }

        let rear = rep.step(rep_dir);
        if rear == start_f || (is_3d && rear == start_f.below()) {
            return Some(vec![(rep, Repeater(rep_dir, 1))]);
        }

        let (z_lo, z_hi) = self.z_band.unwrap_or((bz - 4, south_z + 4));
        let wire_ok = |p: Pos, allow_touch: Option<Pos>, allow_above: Option<Pos>| -> bool {
            if p == target_pos
                || p == target_pos.below()
                || p == rep
                || p == rep.below()
                || !self.preserves_cin(p, bz, south_z)
                || !y_ok(p.1)
                || p.2 < z_lo
                || p.2 > z_hi
                || !self.cell_free(&grid, p)
                || !self.cell_free(&grid, p.below())
                || !wire_safe_3d(&grid, p, allow_touch, allow_above, false)
            {
                return false;
            }
            if DIRS.iter().any(|&d| {
                let q = p.step(d);
                q == target_pos || q.above() == target_pos || q.below() == target_pos
            }) {
                return false;
            }
            self.wire_clean_tiled(&grid, p)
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
        seed_wire_starts(&grid, start_f, is_3d, |p, touch, above| {
            if !dist.contains_key(&p) && wire_ok(p, touch, above) {
                dist.insert(p, (1, None));
                queue.push_back(p);
            }
        });

        while let Some(cur) = queue.pop_front() {
            let (len, _) = dist[&cur];
            if goals.contains(&cur) {
                let mut path = trace_path(Some(cur), |p| dist[&p].1);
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
            for_dust_steps(&grid, cur, is_3d, |nxt| {
                if !dist.contains_key(&nxt) && wire_ok(nxt, None, None) {
                    dist.insert(nxt, (len + 1, Some(cur)));
                    queue.push_back(nxt);
                }
            });
        }
        None
    }

    /// Route the already-ORed carry/borrow signal from `start_f` (converted to `Wire`)
    /// directly into `target_cout = cin_pos + tile.delta()` via a final `Repeater`
    /// pointing into `target_cout`.
    fn route_carry_climb(&self, board_or: &Layout, start_f: Pos) -> Vec<Layout> {
        let target_cout = self.target_cout();
        let mut base = board_or.clone();
        if let Some(slot) = base.0.iter_mut().find(|(p, _)| *p == start_f) {
            slot.1 = Wire;
        } else {
            return Vec::new();
        }
        let Ok(grid) = Grid::new(&base) else {
            return Vec::new();
        };
        if !self.target_cout_clear(&grid, target_cout) {
            return Vec::new();
        }
        let mut results = Vec::new();
        for &rep_dir in self.rep_dirs() {
            let rep = target_cout.step(rep_dir);
            if let Some(leg) = self.route_leg(&base, start_f, target_cout, rep, rep_dir) {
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

    /// Route `f1_pos` and `f2_pos` independently up/across to an OR junction `merge`
    /// feeding the final carry-out `Repeater(rep_dir, 1)` into `target_cout = cin_pos + delta`.
    /// Useful when the slice body is too tight for an internal `F1 -> F2` bridge.
    fn route_carry_dual(&self, board: &Layout, f1_pos: Pos, f2_pos: Pos) -> Vec<Layout> {
        let target_cout = self.target_cout();
        let mut base = board.clone();
        if let Some(slot) = base.0.iter_mut().find(|(p, _)| *p == f2_pos) {
            slot.1 = Wire;
        } else {
            return Vec::new();
        }
        let Ok(grid) = Grid::new(&base) else {
            return Vec::new();
        };
        if !self.target_cout_clear(&grid, target_cout) {
            return Vec::new();
        }
        let (Pos(_, _, bz), Pos(_, _, bl)) = base.bounds();
        let south_z = bz + bl - 1;
        let mut results = Vec::new();
        for &rep_dir in self.rep_dirs() {
            let rep = target_cout.step(rep_dir);
            let merge = rep.step(rep_dir);
            if !self.preserves_cin(rep, bz, south_z)
                || !self.preserves_cin(merge, bz, south_z)
                || !self.cell_free(&grid, rep)
                || !self.cell_free(&grid, rep.below())
                || !self.cell_free(&grid, merge)
                || !self.cell_free(&grid, merge.below())
                || !repeater_safe_3d(&grid, rep, rep_dir)
                || !wire_safe_3d(&grid, merge, None, None, false)
                || !self.wire_clean_tiled(&grid, merge)
                || !self.rep_clean_tiled(&grid, rep, rep_dir)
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
                    let Some(leg1) = self.route_leg(&with_head, first_f, merge, merge.step(d1), d1)
                    else {
                        continue;
                    };
                    let mut with_first = with_head.clone();
                    with_first.0.extend(leg1);
                    for &d2 in &entry_dirs {
                        if d2 == d1 {
                            continue;
                        }
                        if let Some(leg2) =
                            self.route_leg(&with_first, second_f, merge, merge.step(d2), d2)
                        {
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
                        let ctx = TiledCtx {
                            delta: tile.delta(),
                            cin_pos,
                            west_x: bx3,
                            east_x: east3,
                            tile,
                            max_height,
                            z_band: zb2,
                        };
                        let cout_pos = ctx.target_cout();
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
                            for done in ctx.route_carry_climb(&with_or, c_o2) {
                                let pads = done.pads();
                                if pads.len() == 2 && pads[0] == want_first {
                                    built.push(done);
                                }
                            }
                        }
                        // Path B: Route F1 and F2 independently to an OR junction feeding
                        // the carry-out repeater (works even when the body is tight or
                        // `q2_o2` has an internal reader).
                        for done in ctx.route_carry_dual(&cur1, c_p1_o2, c_o2) {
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
