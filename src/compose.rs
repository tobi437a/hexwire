//! Two-stage 2D and 3D composition for 3-input binary-carry/borrow circuits.
//! When a 512-row `(value, flag)` pair decomposes into a 2-input half stage
//! `(S1(A, B), F1(A, B))` followed by a carry/borrow adjustment on `(S1, C)`
//! whose flag ORs with `F1`, synthesize both stages independently (using 2D or
//! 3D placement and barrel or wire inputs), couple `S1` into Stage 2, route
//! `F1` via a one-way dust+repeater bridge onto Stage 2's flag pad, optionally
//! route `C` to the West edge under `--flow`, and verify all 512 states on the
//! full board.
use crate::{
    circuit::{A, B, C, FULL, Gate, INPUTS, Id, Mode, ONE},
    design::{Cell, Constraints, Design, InputMode, Output, RankMode, search},
    fabric::{Placer, spatial},
    grid::{DIRS, Grid},
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Footprint, Layout, Pos,
    },
    search::{Signal, table3},
    settled::{driver, rank_layout, time_network},
    stages::depth,
    tile::{TileAxis, TileSpec, check_chained},
};
use std::collections::{HashMap, HashSet, VecDeque};

mod alu;
pub(crate) use alu::compose_alu;
mod binary;
mod outputs;
mod ports;
pub(crate) use ports::ports_valid;
mod select;
pub(crate) use select::compose_select;
mod stages;
mod tiled;

use binary::{
    clamped_xz_bounds, materialize_binary_run, repeater_safe_3d, route_c_bus, route_c_bus_goal,
    route_flag_bridge, route_flag_bridge_z, wire_safe_3d, y_fits,
};
use ports::{
    align_input_to_west, attach_east_flag_or_pad, attach_flag_or_pad, attach_output_inverter,
    route_analog_pad, route_analog_pad_z,
};
use stages::{synthesize_stage1, synthesize_stage2};
use tiled::build_tiled_candidates;

struct Decomposition {
    s1: Vec<u8>,
    f1: Vec<u8>,
    adj_val: [u8; 16],
    adj_flag: [u8; 16],
    /// When true, Stage 2 runs on the complemented intermediate bus `X = 15 - S1`
    /// and its output is inverted back via `15 - X'`. Stage 1 can either
    /// synthesize `15 - S1` directly (avoiding the coupler inversion) or, in 2D
    /// barrel mode, synthesize `S1` and invert at the coupler.
    complement_bus: bool,
}

fn decompose(val: &[u8], flag: &[u8]) -> Option<Decomposition> {
    if val.len() != 512 || flag.len() != 512 || !flag.iter().all(|v| matches!(v, 0 | 15)) {
        return None;
    }
    let s1 = val[..256].to_vec();
    let f1 = flag[..256].to_vec();
    let mut adj_val = [None; 16];
    let mut adj_flag = [None; 16];
    for r in 0..256 {
        let x = s1[r] as usize;
        let v = val[256 + r];
        let fl = flag[256 + r];
        if let Some(prev) = adj_val[x] {
            if prev != v {
                return None;
            }
        } else {
            adj_val[x] = Some(v);
        }
        if f1[r] == 15 {
            if fl != 15 {
                return None;
            }
        } else if let Some(prev) = adj_flag[x] {
            if prev != fl {
                return None;
            }
        } else {
            adj_flag[x] = Some(fl);
        }
    }
    let adj_val: [u8; 16] = std::array::from_fn(|i| adj_val[i].unwrap_or(i as u8));
    let adj_flag: [u8; 16] = std::array::from_fn(|i| adj_flag[i].unwrap_or(0));
    // Re-verify all 512 rows against the inferred stage-2 tables.
    for r in 0..256 {
        let x = s1[r] as usize;
        if val[256 + r] != adj_val[x] || flag[256 + r] != f1[r].max(adj_flag[x]) {
            return None;
        }
    }
    // Must actually depend on C.
    if (0..16).all(|x| adj_val[x] == x as u8 && adj_flag[x] == 0) {
        return None;
    }
    // Check whether incrementing-with-carry (`(S1 + cin) mod 16`, `S1 == 15 && cin`)
    // can run directly on a complemented intermediate bus `X = 15 - S1`.
    let is_inc = (0..16)
        .all(|x| adj_val[x] == ((x + 1) % 16) as u8 && adj_flag[x] == if x == 15 { 15 } else { 0 });
    if is_inc {
        let comp_s1 = s1.into_iter().map(|v| 15 - v).collect();
        return Some(Decomposition {
            s1: comp_s1,
            f1,
            adj_val,
            adj_flag,
            complement_bus: true,
        });
    }
    Some(Decomposition {
        s1,
        f1,
        adj_val,
        adj_flag,
        complement_bus: false,
    })
}

type CouplerSpec = (Pos, Dir, Option<Pos>);

// Keep each port attached to its layout through the eight horizontal
// symmetries. Input and output ports travel in the same pass.
fn symmetries<const N: usize>(base: &Layout, mut ports: [Pos; N]) -> Vec<(Layout, [Pos; N])> {
    let mut out = Vec::with_capacity(8);
    let mut cur = base.clone();
    for flip in [false, true] {
        if flip {
            cur.flip_z();
            ports = ports.map(Pos::flip_z);
        }
        for _ in 0..4 {
            out.push((cur.clone(), ports));
            cur.rotate();
            ports = ports.map(Pos::rotate);
        }
    }
    out
}

fn shift3(layout: &Layout, dx: i32, dy: i32, dz: i32) -> Layout {
    Layout(
        layout
            .0
            .iter()
            .map(|&(p, b)| (p.offset(dx, dy, dz), b))
            .collect(),
    )
}

fn couplers(
    l1: &Layout,
    p1_o1: &Pos,
    invert_coupler: bool,
    st2_a_has_dust: bool,
    is_3d: bool,
) -> Vec<(Option<CouplerSpec>, Pos)> {
    let l1_map: HashMap<Pos, Block> = l1.0.iter().copied().collect();
    let mut coupler_opts: Vec<(Option<CouplerSpec>, Pos)> = Vec::new();
    if invert_coupler {
        let (Pos(x1, _, z1), Pos(w1, _, h1)) = l1.bounds();
        if p1_o1.0 == x1 + w1 - 1 {
            let c = p1_o1.step(East);
            if !l1_map.contains_key(&c) {
                for d in [North, South] {
                    coupler_opts.push((Some((c, d, Some(c.step(d)))), c.step(d.opposite())));
                }
            }
        }
        for (edge, d) in [(z1, North), (z1 + h1 - 1, South)] {
            if p1_o1.2 == edge {
                let c = p1_o1.step(d);
                if !l1_map.contains_key(&c) {
                    coupler_opts.push((Some((c, West, Some(c.step(West)))), c.step(East)));
                }
            }
        }
    } else {
        if !st2_a_has_dust {
            coupler_opts.push((None, *p1_o1));
        }
        let c_same = p1_o1.step(East);
        if !l1_map.contains_key(&c_same) {
            coupler_opts.push((Some((c_same, West, None)), c_same.step(East)));
        }
        if is_3d {
            let c_low = p1_o1.below().step(East);
            if !l1_map.contains_key(&c_low) {
                coupler_opts.push((Some((c_low, West, None)), c_low.step(East)));
            }
        }
    }

    coupler_opts
}

/// Join the two oriented stages, either overlapping a dust pad or
/// extending it with a buffer or inverter. Test side power after both
/// stages are in place so either stage can invalidate the coupling.
fn join(
    first: &Layout,
    value: Pos,
    flag: Pos,
    second: &Layout,
    input: Pos,
    coupler: Option<CouplerSpec>,
    height: Option<i32>,
) -> Option<Layout> {
    let mut combined = Layout(Vec::with_capacity(first.0.len() + second.0.len() + 2));
    for &(p, b) in &first.0 {
        combined
            .0
            .push((p, if p == value || p == flag { Wire } else { b }));
    }
    if let Some((pos, dir, full)) = coupler {
        let mode = if full.is_some() {
            Mode::Sub
        } else {
            Mode::Compare
        };
        combined.0.push((pos, Comparator(dir, mode)));
        if let Some(fp) = full {
            combined.0.push((fp, Barrel(15)));
        }
    }
    for &(p, b) in &second.0 {
        let block = if p == input {
            if coupler.is_none() {
                continue;
            }
            Conductor
        } else {
            b
        };
        combined.0.push((p, block));
    }
    // Grid also rejects overlaps with explicit blocks and implicit floors.
    let grid = Grid::new(&combined).ok()?;
    if height.is_some_and(|h| grid.size.1 > h) {
        return None;
    }
    if let Some((pos, dir, _)) = coupler
        && dir.sides().into_iter().any(|side| {
            let p = pos.step(side);
            p != value && grid.at(p).is_some_and(|b| b.dust() || driver(b, side))
        })
    {
        return None;
    }
    Some(combined)
}

struct Ranked<'a> {
    targets: &'a [Vec<u8>],
    flag_index: usize,
    limits: Constraints,
    best: Option<(crate::design::Score, Design)>,
}

impl Ranked<'_> {
    // Carry-in and the two flag paths can arrive at different times.
    // Try minimum-delay diodes without moving wire bus ports.
    // Recheck the whole board, including the handoff for a chained tile.
    fn match_delays(&mut self) {
        let Some((_, best)) = &self.best else { return };
        if best.timing.glitches.trials == 0 {
            return;
        }
        let spare = self.limits.budget.saturating_sub(best.devices).min(4);
        let board = best.layout.clone();
        for (i, &(pos, block)) in board.0.iter().enumerate() {
            if !matches!(block, Wire | Source(C)) {
                continue;
            }
            for d in DIRS {
                let mut candidate = board.clone();
                let mut p = pos;
                for _ in 0..spare {
                    if block == Wire {
                        // Only replace straight dust, preserving its endpoints.
                        let Some((_, b)) = candidate.0.iter_mut().find(|(q, _)| *q == p) else {
                            break;
                        };
                        if *b != Wire
                            || !board
                                .at(p.step(d))
                                .is_some_and(|b| b.dust() || driver(b, d))
                            || !board
                                .at(p.step(d.opposite()))
                                .is_some_and(|b| b.dust() || matches!(b, Repeater(f, _) if f == d))
                        {
                            break;
                        }
                        *b = Repeater(d, 1);
                        p = p.step(d);
                    } else {
                        // A barrel needs an analog reader. Feed its former
                        // location through stone so all consumers still see C.
                        candidate.0[i].1 = Conductor;
                        p = p.step(d);
                        if board.at(p).is_some() {
                            break;
                        }
                        candidate.0.push((p, Comparator(d, Mode::Compare)));
                        if board.at(p.step(d)).is_some() {
                            break;
                        }
                        candidate.0.push((p.step(d), Source(C)));
                    }
                    self.consider(candidate.clone());
                    if block == Source(C) {
                        candidate.0.pop();
                    }
                }
            }
        }
    }

    fn consider(&mut self, final_layout: Layout) {
        let limits = self.limits;
        let targets = self.targets;
        let flag_index = self.flag_index;
        let (_, Pos(fw, _, fh)) = final_layout.bounds();
        if limits
            .size
            .is_some_and(|limit| fw > limit.0 || fh > limit.1)
        {
            return;
        }
        if limits.tile.is_none() && !ports_valid(&final_layout, limits.flow) {
            return;
        }
        let devs = final_layout.devices();
        if devs > limits.budget {
            return;
        }

        if limits.rank.devices_first()
            && self
                .best
                .as_ref()
                .is_some_and(|(_, best)| devs > best.devices)
        {
            return;
        }
        let Ok(grid) = Grid::new(&final_layout) else {
            return;
        };
        if let Some(tile) = limits.tile {
            if tile.axis == TileAxis::Z
                && let Some(mh) = limits.height
                && grid.size.1 > mh
            {
                return;
            }
        } else if let Some(mh) = limits.height
            && grid.size.1 > mh
        {
            return;
        }
        let Ok((d, timing)) =
            rank_layout(&final_layout, targets, limits.rank == RankMode::GlitchFree)
        else {
            return;
        };
        if d > limits.depth {
            return;
        }
        if let Some(tile) = limits.tile
            && check_chained(&final_layout, tile, flag_index, targets).is_err()
        {
            return;
        }

        // Unit height reduces volume to area for the planar ranking.
        let (h, blocks) = if limits.height.is_some() {
            (grid.size.1, grid.cells.len())
        } else {
            (1, final_layout.0.len())
        };
        let score = spatial::score(limits.rank, devs, timing, fw * fh, h, blocks);
        if self.best.as_ref().is_none_or(|(best, _)| score < *best) {
            let design = Design {
                layout: final_layout,
                depth: d,
                timing,
                devices: devs,
                cells: vec![],
                pads: vec![],
            };
            crate::design::report_progress(&design, targets);
            self.best = Some((score, design));
        }
    }
}

pub fn compose_carry_stage(
    targets: &[Vec<u8>],
    flag_index: usize,
    limits: Constraints,
) -> Option<Design> {
    if targets.len() != 2 || targets[0].len() != 512 || targets[1].len() != 512 {
        return None;
    }
    if limits.tile.is_some() && limits.inputs != InputMode::Wire {
        return None;
    }
    let val = &targets[1 - flag_index];
    let flag = &targets[flag_index];
    let dec = decompose(val, flag)?;

    // A noisier half stage can give a cleaner final sum. Keep both sets of
    // placements and rank them after coupling to the same adjustment stage.
    let mut st1_list = synthesize_stage1(&dec, limits);
    let mut adjustment = limits;
    if limits.rank == RankMode::GlitchFree {
        adjustment.rank = RankMode::Latency;
        for (stage, inv) in synthesize_stage1(&dec, adjustment) {
            if !st1_list
                .iter()
                .any(|(s, i)| *i == inv && s.layout.0 == stage.layout.0)
            {
                st1_list.push((stage, inv));
            }
        }
    }
    if st1_list.is_empty() {
        return None;
    }
    // Stage 2 alone assumes simultaneous inputs. Keep its usual templates
    // and measure glitches only after attaching the actual first stage.
    let st2_list = synthesize_stage2(&dec, adjustment);
    if st2_list.is_empty() {
        return None;
    }

    let barrel_c = limits.inputs == InputMode::Barrel;
    let is_3d = limits.height.is_some();

    let mut ranked = Ranked {
        targets,
        limits,
        flag_index,
        best: None,
    };
    for (st1, invert_coupler) in &st1_list {
        let st1_pads = st1.layout.pads();
        let (st1_o1, st1_o2) = (st1_pads[0], st1_pads[1]);
        let st1_syms = symmetries(&st1.layout, [st1_o1, st1_o2]);

        for st2 in &st2_list {
            let st2_pads = st2.layout.pads();
            let (st2_o1, st2_o2) = (st2_pads[0], st2_pads[1]);
            let Some(st2_in_a) = st2
                .layout
                .0
                .iter()
                .find_map(|&(p, b)| (b == InputWire(A)).then_some(p))
            else {
                continue;
            };
            let Some(st2_in_c) = st2.layout.0.iter().find_map(|&(p, b)| {
                (b == if barrel_c { Source(C) } else { InputWire(C) }).then_some(p)
            }) else {
                continue;
            };

            // Direct dust-pad overlap is only valid when `st2_in_a` feeds no adjacent dust.
            let st2_a_has_dust = DIRS
                .into_iter()
                .map(|d| st2_in_a.step(d))
                .chain([st2_in_a.above(), st2_in_a.below()])
                .any(|q| st2.layout.at(q).is_some_and(Block::dust));

            let st2_syms = symmetries(&st2.layout, [st2_o1, st2_o2, st2_in_a, st2_in_c]);

            for (l1, [p1_o1, p1_o2]) in &st1_syms {
                for (coupler, target_a) in
                    couplers(l1, p1_o1, *invert_coupler, st2_a_has_dust, is_3d)
                {
                    for (l2, [p2_o1, p2_o2, p2_a, p2_c]) in &st2_syms {
                        let dx = target_a.0 - p2_a.0;
                        let dy = target_a.1 - p2_a.1;
                        let dz = target_a.2 - p2_a.2;
                        let l2s = shift3(l2, dx, dy, dz);
                        let q2_o1 = Pos(p2_o1.0 + dx, p2_o1.1 + dy, p2_o1.2 + dz);
                        let q2_o2 = Pos(p2_o2.0 + dx, p2_o2.1 + dy, p2_o2.2 + dz);
                        let q2_a = target_a;
                        let q2_c = Pos(p2_c.0 + dx, p2_c.1 + dy, p2_c.2 + dz);

                        let Some(combined) =
                            join(l1, *p1_o1, *p1_o2, &l2s, q2_a, coupler, limits.height)
                        else {
                            continue;
                        };

                        // Check if any device in Stage 2 reads `q2_o2` (horizontally or weakly).
                        let q2_o2_has_reader = l2s.0.iter().any(|&(p, b)| {
                            matches!(b, Comparator(d, _) | Repeater(d, _)
                                    if p.step(d) == q2_o2
                                        || p.step(d) == q2_o2.below()
                                        || (matches!(b, Comparator(..))
                                            && d.sides().into_iter().any(|s| p.step(s) == q2_o2)))
                        });

                        outputs::Joined {
                            board: combined,
                            first_flag: *p1_o2,
                            value: q2_o1,
                            flag: q2_o2,
                            cin: q2_c,
                            has_reader: q2_o2_has_reader,
                        }
                        .finish(
                            dec.complement_bus,
                            limits,
                            flag_index,
                            |layout| ranked.consider(layout),
                        );
                    }
                }
            }
        }
    }

    if is_3d && ranked.best.is_none() && !limits.flow && limits.inputs == InputMode::Wire {
        // Every valid `--flow` design is also a valid non-flow design.
        let mut flow_lim = limits;
        flow_lim.flow = true;
        return compose_carry_stage(targets, flag_index, flow_lim);
    }

    if limits.rank == RankMode::GlitchFree {
        ranked.match_delays();
    }
    ranked.best.map(|(_, design)| design)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::specs::design_builtin;

    #[test]
    fn composes_hex_full_adder_and_full_subtractor() {
        for (a, b) in [("full-sum", "full-carry"), ("full-diff", "full-borrow")] {
            let t0 = design_builtin(a).unwrap();
            let t1 = design_builtin(b).unwrap();
            let res = compose_carry_stage(&[t0.clone(), t1.clone()], 1, Constraints::default())
                .unwrap_or_else(|| panic!("expected 2D composed design for {a} + {b}"));
            assert!(ports_valid(&res.layout, false));
            assert!(crate::settled::check_and_time(&res.layout, &[t0, t1]).is_ok());
        }
    }

    #[test]
    #[ignore]
    fn composes_3d_and_wire_full_adders_and_subtractors() {
        for (a, b) in [("full-sum", "full-carry"), ("full-diff", "full-borrow")] {
            let t0 = design_builtin(a).unwrap();
            let t1 = design_builtin(b).unwrap();
            for (label, limits) in [
                (
                    "3d-barrel",
                    Constraints {
                        height: Some(4),
                        ..Default::default()
                    },
                ),
                (
                    "3d-wire",
                    Constraints {
                        height: Some(4),
                        inputs: InputMode::Wire,
                        ..Default::default()
                    },
                ),
                (
                    "3d-wire-flow",
                    Constraints {
                        height: Some(4),
                        inputs: InputMode::Wire,
                        flow: true,
                        ..Default::default()
                    },
                ),
            ] {
                let d = compose_carry_stage(&[t0.clone(), t1.clone()], 1, limits)
                    .unwrap_or_else(|| panic!("expected {label} composed design for {a} + {b}"));
                let g = Grid::new(&d.layout).unwrap();
                assert!(g.size.1 <= 4);
                assert!(ports_valid(&d.layout, limits.flow));
                assert!(
                    crate::settled::check_and_time(&d.layout, &[t0.clone(), t1.clone()]).is_ok()
                );
                eprintln!(
                    "{a}/{b} [{label}]: devs={} depth={} size={:?} mean={:.3} peak={}",
                    d.devices,
                    d.depth,
                    g.size,
                    d.timing.mean(),
                    d.timing.worst
                );
            }
        }
    }
}
