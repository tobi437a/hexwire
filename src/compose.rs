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
    grid::Grid,
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Footprint, Layout, Pos,
    },
    search::{Signal, table3},
    settled::{Timing, check_and_time, driver, time_network, wire},
    stages::depth,
    tile::{TileAxis, TileSpec, check_chained},
};
use std::collections::{HashMap, HashSet, VecDeque};

const DIRS: [Dir; 4] = [North, South, West, East];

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

fn sub(rear: Id, side: Id) -> Cell {
    Cell::Logic(Gate {
        rear,
        side,
        mode: Mode::Sub,
    })
}

type Stage2Candidate = (Vec<Cell>, [Output; 2]);
type CouplerSpec = (Pos, Dir, Option<Pos>);

#[derive(Clone, Copy)]
struct Stage2Opts {
    barrel_c: bool,
    flow: bool,
    seam_free: bool,
    same_outputs: bool,
}

fn stage2_candidates(
    barrel_c: bool,
    is_3d: bool,
    targets: &[Signal<8>],
) -> (Vec<Stage2Candidate>, Vec<Stage2Candidate>) {
    // Partition candidates into:
    // - `planar`: C has degree 1 (`Boost(sub(bin, A))`), planar in 2D and compact in 3D.
    // - `fast_c`: C feeds `sub(C, Boost(A))` directly (depth-1 flag on C, `A` rear-only).
    let mut planar = Vec::new();
    let mut fast_c = Vec::new();
    let offer = |dst: &mut Vec<(Vec<Cell>, [Output; 2])>, cells: Vec<Cell>, pads: [Output; 2]| {
        if eval_matches(&cells, &pads, targets) {
            dst.push((cells, pads));
        }
    };
    let out1 = |driver, merge| Output {
        driver,
        merge,
        loss: 0,
    };

    if barrel_c {
        // --- Barrel-C decrement (`full_subtractor`) ---
        // BDec-6 (6 dev, planar, forked Boost):
        offer(
            &mut planar,
            vec![
                Cell::Read(C),           // 0
                sub(ONE, INPUTS),        // 1: 1 - bin
                sub(ONE, INPUTS + 1),    // 2: bin
                sub(A, INPUTS + 2),      // 3: A - bin
                sub(INPUTS + 2, A),      // 4: bin - A
                Cell::Boost(INPUTS + 4), // 5: borrow2
            ],
            [out1(INPUTS + 3, Some(INPUTS + 5)), out1(INPUTS + 5, None)],
        );
        // BDec-7 (7 dev, planar, isolated O2):
        offer(
            &mut planar,
            vec![
                Cell::Read(C),
                sub(ONE, INPUTS),
                sub(ONE, INPUTS + 1),
                sub(A, INPUTS + 2),
                sub(INPUTS + 2, A),
                Cell::Boost(INPUTS + 4),
                Cell::Boost(INPUTS + 4),
            ],
            [out1(INPUTS + 3, Some(INPUTS + 5)), out1(INPUTS + 6, None)],
        );
        // BDec-7c (7 dev, planar, Read(A) breaks abs cross-coupling):
        offer(
            &mut planar,
            vec![
                Cell::Read(C),               // 0
                sub(ONE, INPUTS),            // 1
                sub(ONE, INPUTS + 1),        // 2: bin
                Cell::Read(A),               // 3: read(A)
                sub(INPUTS + 3, INPUTS + 2), // 4: A - bin
                sub(INPUTS + 2, A),          // 5: bin - A
                Cell::Boost(INPUTS + 5),     // 6: borrow2
            ],
            [out1(INPUTS + 4, Some(INPUTS + 6)), out1(INPUTS + 6, None)],
        );
        // BDec-8c (8 dev, planar, Read(A) + isolated O2):
        offer(
            &mut planar,
            vec![
                Cell::Read(C),
                sub(ONE, INPUTS),
                sub(ONE, INPUTS + 1),
                Cell::Read(A),
                sub(INPUTS + 3, INPUTS + 2),
                sub(INPUTS + 2, A),
                Cell::Boost(INPUTS + 5),
                Cell::Boost(INPUTS + 5),
            ],
            [out1(INPUTS + 4, Some(INPUTS + 6)), out1(INPUTS + 7, None)],
        );
        if is_3d {
            // BDec-7b (7 dev, fast-C, A rear-only, 3D-routable):
            offer(
                &mut fast_c,
                vec![
                    Cell::Boost(A),
                    sub(C, INPUTS),
                    Cell::Read(C),
                    sub(ONE, INPUTS + 2),
                    sub(ONE, INPUTS + 3),
                    sub(A, INPUTS + 4),
                    Cell::Boost(INPUTS + 1),
                ],
                [out1(INPUTS + 5, Some(INPUTS + 6)), out1(INPUTS + 1, None)],
            );
            // BDec-8f (8 dev, fast-C, isolated O2 via Boost(1) for flow/direct OR):
            offer(
                &mut fast_c,
                vec![
                    Cell::Boost(A),
                    sub(C, INPUTS),
                    Cell::Read(C),
                    sub(ONE, INPUTS + 2),
                    sub(ONE, INPUTS + 3),
                    sub(A, INPUTS + 4),
                    Cell::Boost(INPUTS + 1),
                    Cell::Boost(INPUTS + 1),
                ],
                [out1(INPUTS + 5, Some(INPUTS + 6)), out1(INPUTS + 7, None)],
            );
        }
        // BDec-8 (8 dev, fast-C, balanced Read(A), original Dec-D):
        offer(
            &mut fast_c,
            vec![
                Cell::Boost(A),
                sub(C, INPUTS),
                Cell::Read(C),
                sub(ONE, INPUTS + 2),
                sub(ONE, INPUTS + 3),
                Cell::Read(A),
                sub(INPUTS + 5, INPUTS + 4),
                Cell::Boost(INPUTS + 1),
            ],
            [out1(INPUTS + 6, Some(INPUTS + 7)), out1(INPUTS + 1, None)],
        );
    } else {
        // --- Wire-C decrement (`full_subtractor`) ---
        // WDec-5 (5 dev, planar, forked Boost):
        offer(
            &mut planar,
            vec![
                sub(ONE, C),             // 0: 1 - bin
                sub(ONE, INPUTS),        // 1: bin
                sub(A, INPUTS + 1),      // 2: A - bin
                sub(INPUTS + 1, A),      // 3: bin - A
                Cell::Boost(INPUTS + 3), // 4: borrow2
            ],
            [out1(INPUTS + 2, Some(INPUTS + 4)), out1(INPUTS + 4, None)],
        );
        // WDec-6b (6 dev, planar, duplicated Boost for isolated O2):
        offer(
            &mut planar,
            vec![
                sub(ONE, C),
                sub(ONE, INPUTS),
                sub(A, INPUTS + 1),
                sub(INPUTS + 1, A),
                Cell::Boost(INPUTS + 3),
                Cell::Boost(INPUTS + 3),
            ],
            [out1(INPUTS + 2, Some(INPUTS + 4)), out1(INPUTS + 5, None)],
        );
        // WDec-6c (6 dev, planar, Read(A) breaks abs cross-coupling):
        offer(
            &mut planar,
            vec![
                sub(ONE, C),                 // 0
                sub(ONE, INPUTS),            // 1: bin
                Cell::Read(A),               // 2: read(A)
                sub(INPUTS + 2, INPUTS + 1), // 3: A - bin
                sub(INPUTS + 1, A),          // 4: bin - A
                Cell::Boost(INPUTS + 4),     // 5: borrow2
            ],
            [out1(INPUTS + 3, Some(INPUTS + 5)), out1(INPUTS + 5, None)],
        );
        // WDec-7c (7 dev, planar, Read(A) + isolated O2):
        offer(
            &mut planar,
            vec![
                sub(ONE, C),
                sub(ONE, INPUTS),
                Cell::Read(A),
                sub(INPUTS + 2, INPUTS + 1),
                sub(INPUTS + 1, A),
                Cell::Boost(INPUTS + 4),
                Cell::Boost(INPUTS + 4),
            ],
            [out1(INPUTS + 3, Some(INPUTS + 5)), out1(INPUTS + 6, None)],
        );
        // WDec-7 (7 dev, fast-C, 3D-routable with Read(C), A rear-only):
        offer(
            &mut fast_c,
            vec![
                Cell::Boost(A),
                sub(C, INPUTS),
                Cell::Read(C),
                sub(ONE, INPUTS + 2),
                sub(ONE, INPUTS + 3),
                sub(A, INPUTS + 4),
                Cell::Boost(INPUTS + 1),
            ],
            [out1(INPUTS + 5, Some(INPUTS + 6)), out1(INPUTS + 1, None)],
        );
        // WDec-8f (8 dev, fast-C, isolated O2 via Boost(1) for flow/direct OR):
        offer(
            &mut fast_c,
            vec![
                Cell::Boost(A),
                sub(C, INPUTS),
                Cell::Read(C),
                sub(ONE, INPUTS + 2),
                sub(ONE, INPUTS + 3),
                sub(A, INPUTS + 4),
                Cell::Boost(INPUTS + 1),
                Cell::Boost(INPUTS + 1),
            ],
            [out1(INPUTS + 5, Some(INPUTS + 6)), out1(INPUTS + 7, None)],
        );
        // WDec-8 (8 dev, fast-C, 3D-routable with Read(C) + Read(A), A rear-only):
        offer(
            &mut fast_c,
            vec![
                Cell::Boost(A),
                sub(C, INPUTS),
                Cell::Read(C),
                sub(ONE, INPUTS + 2),
                sub(ONE, INPUTS + 3),
                Cell::Read(A),
                sub(INPUTS + 5, INPUTS + 4),
                Cell::Boost(INPUTS + 1),
            ],
            [out1(INPUTS + 6, Some(INPUTS + 7)), out1(INPUTS + 1, None)],
        );
        // WDec-9f (9 dev, fast-C, Read(A) + Read(C) + isolated O2 for wide --flow spans):
        offer(
            &mut fast_c,
            vec![
                Cell::Boost(A),
                sub(C, INPUTS),
                Cell::Read(C),
                sub(ONE, INPUTS + 2),
                sub(ONE, INPUTS + 3),
                Cell::Read(A),
                sub(INPUTS + 5, INPUTS + 4),
                Cell::Boost(INPUTS + 1),
                Cell::Boost(INPUTS + 1),
            ],
            [out1(INPUTS + 6, Some(INPUTS + 7)), out1(INPUTS + 8, None)],
        );
    }

    (planar, fast_c)
}

fn place_stage2_group(
    group: &[Stage2Candidate],
    targets: &[Vec<u8>],
    target_sigs: &[Signal<8>],
    limits: Constraints,
    opts: Stage2Opts,
) -> Option<Design> {
    if group.is_empty() {
        return None;
    }
    let caps: &[Footprint] = if limits.height.is_some() {
        &[Footprint(6, 6), Footprint(7, 7)]
    } else {
        &[Footprint(5, 5), Footprint(6, 6)]
    };
    for &cap in caps {
        let s2_limits = Constraints {
            size: Some(cap),
            height: limits.height,
            inputs: InputMode::Wire,
            flow: opts.flow,
            same_edge_inputs: false,
            same_edge_outputs: opts.same_outputs,
            rank: limits.rank,
            ..Default::default()
        };
        let mut best: Option<Design> = None;
        for (cells, pads) in group {
            let mut placer = Placer::for_limits(targets, s2_limits);
            placer.barrel_c = opts.barrel_c;
            placer.perimeter_inputs = true;
            placer.flow_a_only = opts.flow;
            placer.seam_free_a = opts.seam_free && !opts.flow;
            placer.fuel_per_offer = 1_200_000;
            if let Some(sp) = &mut placer.spatial {
                sp.pass_scale = 8;
            }
            let d = depth(cells);
            let tm = time_network::<8>(cells, pads, target_sigs, d);
            placer.offer(cells, pads, d, tm);
            if let Some(cand) = placer.best {
                let take = match &best {
                    None => true,
                    Some(prev) => {
                        cand.devices < prev.devices
                            || (cand.devices == prev.devices
                                && cand.timing.total < prev.timing.total)
                    }
                };
                if take {
                    best = Some(cand);
                }
                if limits.rank != RankMode::Fast {
                    break;
                }
            }
        }
        if best.is_some() {
            return best;
        }
    }
    None
}

/// Synthesize Stage 2 designs on `(A = S1 or 15 - S1, C = Cin/Bin)`.
/// For `complement_bus`, Stage 2 decrements `X = 15 - S1` so only one trailing
/// `sub(15, O1)` inverter is needed (no intermediate inversion).
fn synthesize_stage2(dec: &Decomposition, limits: Constraints) -> Vec<Design> {
    let val_tbl = if dec.complement_bus {
        table3(|a, _, c| if c == 0 { a } else { (a + 15) % 16 })
    } else {
        table3(|a, _, c| if c == 0 { a } else { dec.adj_val[a as usize] })
    };
    let flg_tbl = if dec.complement_bus {
        table3(|a, _, c| if c != 0 && a == 0 { 15 } else { 0 })
    } else {
        table3(|a, _, c| if c == 0 { 0 } else { dec.adj_flag[a as usize] })
    };
    let targets = [val_tbl, flg_tbl];
    let target_sigs: Vec<Signal<8>> = targets.iter().map(|t| Signal::pack(t)).collect();
    let barrel_c = limits.inputs == InputMode::Barrel;

    let (mut planar, fast_c) = stage2_candidates(barrel_c, limits.height.is_some(), &target_sigs);
    if planar.is_empty() && fast_c.is_empty() {
        let base = crate::settled::inputs_for::<8>();
        let mut sigs = vec![Signal::<8>::default(); INPUTS + 4];
        sigs[..INPUTS].copy_from_slice(&base);
        let mut cells = Vec::new();
        general_stage2_dfs(
            4,
            &mut cells,
            &mut sigs,
            target_sigs[0],
            target_sigs[1],
            &mut planar,
        );
    }

    let mut out: Vec<Design> = Vec::new();
    let push_unique = |out: &mut Vec<Design>, cand: Option<Design>| {
        if let Some(d) = cand
            && !out.iter().any(|e| e.layout.0 == d.layout.0)
        {
            out.push(d);
        }
    };
    // Flow-oriented Stage 2 puts A on the West edge and O1/O2 on the East edge,
    // so Stage 1's seam never buries Stage 2's outputs.
    let make_opts = |flow, seam_free, same_outputs| Stage2Opts {
        barrel_c,
        flow,
        seam_free,
        same_outputs,
    };
    push_unique(
        &mut out,
        place_stage2_group(
            &fast_c,
            &targets,
            &target_sigs,
            limits,
            make_opts(true, false, false),
        ),
    );
    // Seam-free Stage 2 puts A on West and O1/O2 on any non-West edge (easier in 3D!).
    if limits.height.is_some() {
        push_unique(
            &mut out,
            place_stage2_group(
                &fast_c,
                &targets,
                &target_sigs,
                limits,
                make_opts(false, true, false),
            ),
        );
    }
    if limits.flow {
        push_unique(
            &mut out,
            place_stage2_group(
                &fast_c,
                &targets,
                &target_sigs,
                limits,
                make_opts(false, false, true),
            ),
        );
    }
    if out.is_empty() || limits.height.is_some() {
        push_unique(
            &mut out,
            place_stage2_group(
                &fast_c,
                &targets,
                &target_sigs,
                limits,
                make_opts(false, false, false),
            ),
        );
    }
    if out.is_empty() {
        push_unique(
            &mut out,
            place_stage2_group(
                &planar,
                &targets,
                &target_sigs,
                limits,
                make_opts(true, false, false),
            ),
        );
        push_unique(
            &mut out,
            place_stage2_group(
                &planar,
                &targets,
                &target_sigs,
                limits,
                make_opts(false, false, false),
            ),
        );
    }
    out
}

fn general_stage2_dfs(
    left: usize,
    cells: &mut Vec<Cell>,
    sigs: &mut [Signal<8>],
    val_sig: Signal<8>,
    flg_sig: Signal<8>,
    out: &mut Vec<(Vec<Cell>, [Output; 2])>,
) {
    if !out.is_empty() {
        return;
    }
    let next_id = INPUTS + cells.len();
    let mut sides: Vec<Id> = vec![A, C];
    sides.extend(INPUTS..next_id);
    for side in sides {
        let rears: Vec<Id> = [A, C, FULL, ONE]
            .into_iter()
            .chain(INPUTS..next_id)
            .filter(|&r| r != side)
            .collect();
        for rear in rears {
            for mode in [Mode::Sub, Mode::Compare] {
                if rear == FULL && mode == Mode::Compare {
                    continue;
                }
                let v = sigs[rear].apply(&sigs[side], mode);
                if v == Signal::default() || sigs[..next_id].contains(&v) {
                    continue;
                }
                cells.push(Cell::Logic(Gate { rear, side, mode }));
                sigs[next_id] = v;
                let has_val = (INPUTS..=next_id).position(|i| sigs[i] == val_sig);
                let has_flg = (INPUTS..=next_id).position(|i| sigs[i] == flg_sig);
                if let (Some(vi), Some(fi)) = (has_val, has_flg)
                    && vi != fi
                {
                    out.push((
                        cells.clone(),
                        [
                            Output {
                                driver: INPUTS + vi,
                                merge: None,
                                loss: 0,
                            },
                            Output {
                                driver: INPUTS + fi,
                                merge: None,
                                loss: 0,
                            },
                        ],
                    ));
                    cells.pop();
                    return;
                }
                if left > 1 {
                    general_stage2_dfs(left - 1, cells, sigs, val_sig, flg_sig, out);
                }
                cells.pop();
            }
        }
    }
}

fn eval_matches(cells: &[Cell], pads: &[Output; 2], targets: &[Signal<8>]) -> bool {
    let base = crate::settled::inputs_for::<8>();
    let constants: [Signal<8>; 16] = std::array::from_fn(|k| Signal::pack(&[k as u8; 512]));
    let mut sigs = vec![Signal::<8>::default(); INPUTS + cells.len()];
    sigs[..INPUTS].copy_from_slice(&base);
    for (i, &c) in cells.iter().enumerate() {
        sigs[INPUTS + i] = match c {
            Cell::Read(r) => sigs[r],
            Cell::Boost(r) => sigs[r].boost(),
            Cell::Buffer(r, loss) => sigs[r].apply(&constants[loss as usize], Mode::Sub),
            Cell::Logic(g) => sigs[g.rear].apply(&sigs[g.side], g.mode),
            Cell::Dual(g, o) => sigs[g.rear].apply(&sigs[g.side].max(&sigs[o]), g.mode),
            Cell::Merge(a, b) => sigs[a].max(&sigs[b]),
        };
    }
    pads.iter().zip(targets).all(|(pad, tgt)| {
        let mut v = sigs[pad.driver];
        if let Some(m) = pad.merge {
            v = v.max(&sigs[m]);
        }
        if pad.loss > 0 {
            v = v.apply(&constants[pad.loss as usize], Mode::Sub);
        }
        v == *tgt
    })
}

fn symmetries(base: &Layout, pad0: Pos, pad1: Pos) -> Vec<(Layout, Pos, Pos)> {
    let mut out = Vec::with_capacity(8);
    let mut cur = base.clone();
    let (mut p0, mut p1) = (pad0, pad1);
    for flip in [false, true] {
        if flip {
            cur.flip_z();
            p0 = p0.flip_z();
            p1 = p1.flip_z();
        }
        for _ in 0..4 {
            out.push((cur.clone(), p0, p1));
            cur.rotate();
            p0 = p0.rotate();
            p1 = p1.rotate();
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

fn y_fits(grid: &Grid, y: i32, max_height: Option<i32>, base_y: i32) -> bool {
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
fn wire_safe_3d(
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
        if let Some(Comparator(f, _) | Repeater(f)) = grid.at(sup.step(d))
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

fn repeater_safe_3d(grid: &Grid, rep: Pos, facing: Dir) -> bool {
    if grid.at(rep).is_some() || grid.at(rep.above()).is_some() {
        return false;
    }
    if let Some(s) = grid.at(rep.below())
        && !Repeater(facing).can_rest_on(s)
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

fn clamped_xz_bounds(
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
fn materialize_binary_run(grid: &Grid, path: &[Pos]) -> Option<Vec<(Pos, Block)>> {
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
                    out.push((p, Repeater(facing)));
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
fn route_flag_bridge(
    board: &Layout,
    start_o2: Pos,
    end_o2: Pos,
    max_height: Option<i32>,
    flow_x: Option<(i32, i32)>,
) -> Option<Vec<(Pos, Block)>> {
    route_flag_bridge_z(board, start_o2, end_o2, max_height, flow_x, None)
}

fn route_flag_bridge_z(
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
            return Some(vec![(rep, Repeater(d))]);
        }
        // In 3D, a repeater can also read `start_o2`'s weakly powered support at `rear = start_o2.below()`.
        if max_height.is_some() && rear == start_o2.below() {
            return Some(vec![(rep, Repeater(d))]);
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
        if matches!(grid.at(start_o2.below()), Some(Conductor(_))) {
            conds.push(start_o2.below());
        }
        for d in DIRS {
            let q = start_o2.step(d);
            if matches!(grid.at(q), Some(Conductor(_))) {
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
                added.push((rep, Repeater(dir)));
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
/// `q2_c` (`Conductor(d)`) via a 1-way `Repeater(d)` + dust path.
/// When `flow_x` is `Some((west_x, east_x))`, the new `C` port must sit on `x == west_x`.
/// Otherwise, any horizontal perimeter edge of `board` is accepted.
fn route_c_bus(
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

fn route_c_bus_goal(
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
                // `InputWire(C)` at `c_pos` -> `Repeater(drv_dir)` at `drv = c_pos.step(drv_dir.opposite())` -> `next_wire`.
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
                Some(vec![(c_pos, InputWire(C)), (drv, Repeater(drv_dir))])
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
                        .is_some_and(|b| wire(b) || driver(b, s))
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

    // BFS backward from candidate `Repeater(d)` rear positions driving `q2_c`.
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
            res.0.iter_mut().find(|(p, _)| *p == q2_c).unwrap().1 = Conductor(d);
            res.0.push((rep, Repeater(d)));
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
                    res.0.iter_mut().find(|(p, _)| *p == q2_c).unwrap().1 = Conductor(dir);
                    res.0.push((rep, Repeater(dir)));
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
                res.0.iter_mut().find(|(p, _)| *p == q2_c).unwrap().1 = Conductor(dir);
                res.0.push((rep, Repeater(dir)));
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

/// Attach a `sub(15, q2_o1)` output inverter (`FullBarrel` + `Comparator(Sub)` + new `Pad`)
/// on an open side of `q2_o1` (which becomes `Wire`), in 2D or 3D.
fn attach_output_inverter(
    board: &Layout,
    q2_o1: Pos,
    max_height: Option<i32>,
) -> Vec<(Pos, Vec<(Pos, Block)>)> {
    let Ok(grid) = Grid::new(board) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for s in DIRS {
        let cmp = q2_o1.step(s);
        if !y_fits(&grid, cmp.1, max_height, q2_o1.1) {
            continue;
        }
        if grid.at(cmp).is_some()
            || grid.at(cmp.above()).is_some()
            || grid
                .at(cmp.below())
                .is_some_and(|b| !Comparator(s, Mode::Sub).can_rest_on(b))
        {
            continue;
        }
        // Comparator at `cmp` has `q2_o1` on one of its sides; facing `f` is perpendicular to `s`.
        for f in s.sides() {
            let rear = cmp.step(f);
            let pad = cmp.step(f.opposite());
            if grid.at(rear).is_some()
                || grid.at(rear.above()).is_some()
                || grid
                    .at(rear.below())
                    .is_some_and(|b| !FullBarrel.can_rest_on(b))
            {
                continue;
            }
            if grid.at(pad).is_some() {
                continue;
            }
            // The comparator's opposite side (away from `q2_o1`) must not touch a wire or driver.
            let other_side = s;
            if grid
                .at(cmp.step(other_side))
                .is_some_and(|b| wire(b) || driver(b, other_side))
            {
                continue;
            }
            let pad_clean = |pos: Pos, allow: Pos| {
                grid.at(pos).is_none()
                    && grid.at(pos.below()).is_none()
                    && grid.at(pos.above()).is_none()
                    && DIRS.iter().all(|&d| {
                        let q = pos.step(d);
                        (q == allow || grid.at(q).is_none())
                            && !grid.at(q.above()).is_some_and(Block::dust)
                            && !grid.at(q.below()).is_some_and(Block::dust)
                    })
            };
            if pad_clean(pad, cmp) {
                out.push((
                    pad,
                    vec![
                        (cmp, Comparator(f, Mode::Sub)),
                        (rear, FullBarrel),
                        (pad, Pad),
                    ],
                ));
            }
            // Or `Conductor(f)` at `pad` stepping outward to a fresh `Pad`.
            let cond = pad;
            let cond_clean = grid.at(cond).is_none()
                && grid.at(cond.above()).is_none()
                && DIRS.iter().all(|&d| {
                    let q = cond.step(d);
                    q == cmp
                        || !grid.at(q).is_some_and(|b| {
                            wire(b) || driver(b, d) || matches!(b, Comparator(..) | Repeater(_))
                        })
                });
            if cond_clean {
                let mut targets: Vec<Pos> = DIRS.into_iter().map(|pd| cond.step(pd)).collect();
                if max_height.is_some() {
                    targets.push(cond.above());
                    targets.push(cond.below());
                }
                for ext_pad in targets {
                    if ext_pad != cmp
                        && ext_pad != rear
                        && y_fits(&grid, ext_pad.1, max_height, q2_o1.1)
                        && pad_clean(ext_pad, cond)
                    {
                        out.push((
                            ext_pad,
                            vec![
                                (cmp, Comparator(f, Mode::Sub)),
                                (rear, FullBarrel),
                                (cond, Conductor(f)),
                                (ext_pad, Pad),
                            ],
                        ));
                    }
                }
            }
        }
    }
    out
}

fn clean_dust_3d(grid: &Grid, p: Pos, allow: Pos) -> bool {
    grid.at(p).is_none()
        && grid.at(p.below()).is_none()
        && grid.at(p.above()).is_none()
        && DIRS.iter().all(|&d| {
            let q = p.step(d);
            (q == allow || grid.at(q).is_none())
                && (q.above() == allow || !grid.at(q.above()).is_some_and(Block::dust))
                && (q.below() == allow || !grid.at(q.below()).is_some_and(Block::dust))
        })
}

/// Extend an analog `Pad` at `start_o1` (which becomes `Wire`) to a position
/// satisfying `is_goal(pos)` using 1 or 2 comparator hops (with optional
/// `Conductor` turns / vertical fanout), staying strictly inside
/// `(min_x, max_x, min_z, max_z)` and `max_height`.
/// When `invert` is true, exactly one of the hops is `sub(15, wire)` using a
/// `FullBarrel` + `Comparator(Sub)`, combining inversion and routing without
/// spending an extra comparator.
fn route_analog_pad(
    board: &Layout,
    start_o1: Pos,
    max_height: Option<i32>,
    flow_x: Option<(i32, i32)>,
    invert: bool,
    is_goal: impl Fn(Pos) -> bool,
) -> Vec<(Pos, Layout)> {
    route_analog_pad_z(board, start_o1, max_height, flow_x, None, invert, is_goal)
}

fn route_analog_pad_z(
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

    let one_hop = |cur_board: &Layout, from_wire: Pos| -> Vec<(Pos, Vec<(Pos, Block)>)> {
        let Ok(grid) = Grid::new(cur_board) else {
            return Vec::new();
        };
        let mut hops = Vec::new();
        let origins: Vec<Pos> = if max_height.is_some() {
            vec![from_wire, from_wire.below()]
        } else {
            vec![from_wire]
        };
        for orig in origins {
            for d in DIRS {
                // Comparator at `cmp = orig.step(d.opposite())` facing `d` (rear = `orig`).
                let cmp = orig.step(d.opposite());
                if !in_xz(cmp) || !y_fits(&grid, cmp.1, max_height, start_o1.1) {
                    continue;
                }
                if grid.at(cmp).is_some()
                    || grid.at(cmp.above()).is_some()
                    || grid
                        .at(cmp.below())
                        .is_some_and(|b| !Comparator(d, Mode::Compare).can_rest_on(b))
                {
                    continue;
                }
                if d.sides().into_iter().any(|s| {
                    let q = cmp.step(s);
                    q != from_wire && grid.at(q).is_some_and(|b| wire(b) || driver(b, s))
                }) {
                    continue;
                }
                let out = cmp.step(d.opposite());
                if in_xz(out)
                    && y_fits(&grid, out.1, max_height, start_o1.1)
                    && clean_dust_3d(&grid, out, cmp)
                {
                    hops.push((out, vec![(cmp, Comparator(d, Mode::Compare)), (out, Wire)]));
                }
                // Or `Conductor(d)` at `out` stepping to any clean adjacent dust cell.
                let cond = out;
                if in_xz(cond)
                    && y_fits(&grid, cond.1, max_height, start_o1.1)
                    && grid.at(cond).is_none()
                    && grid.at(cond.above()).is_none()
                    && DIRS.iter().all(|&dir| {
                        let q = cond.step(dir);
                        q == cmp
                            || !grid.at(q).is_some_and(|b| {
                                wire(b)
                                    || driver(b, dir)
                                    || matches!(b, Comparator(..) | Repeater(_))
                            })
                    })
                {
                    let mut targets: Vec<Pos> = DIRS.into_iter().map(|pd| cond.step(pd)).collect();
                    if max_height.is_some() {
                        targets.push(cond.above());
                        targets.push(cond.below());
                    }
                    for ext in targets {
                        if ext == cmp
                            || !in_xz(ext)
                            || !y_fits(&grid, ext.1, max_height, start_o1.1)
                        {
                            continue;
                        }
                        if clean_dust_3d(&grid, ext, cond) {
                            hops.push((
                                ext,
                                vec![
                                    (cmp, Comparator(d, Mode::Compare)),
                                    (cond, Conductor(d)),
                                    (ext, Wire),
                                ],
                            ));
                        }
                    }
                }
            }
        }
        hops
    };

    let one_invert_hop = |cur_board: &Layout, from_wire: Pos| -> Vec<(Pos, Vec<(Pos, Block)>)> {
        let Ok(grid) = Grid::new(cur_board) else {
            return Vec::new();
        };
        let mut hops = Vec::new();
        for s in DIRS {
            let cmp = from_wire.step(s);
            if !in_xz(cmp) || !y_fits(&grid, cmp.1, max_height, start_o1.1) {
                continue;
            }
            if grid.at(cmp).is_some()
                || grid.at(cmp.above()).is_some()
                || grid
                    .at(cmp.below())
                    .is_some_and(|b| !Comparator(s, Mode::Sub).can_rest_on(b))
            {
                continue;
            }
            if grid
                .at(cmp.step(s))
                .is_some_and(|b| wire(b) || driver(b, s))
            {
                continue;
            }
            for f in s.sides() {
                let rear = cmp.step(f);
                let out = cmp.step(f.opposite());
                if !in_xz(rear)
                    || grid.at(rear).is_some()
                    || grid.at(rear.above()).is_some()
                    || grid
                        .at(rear.below())
                        .is_some_and(|b| !FullBarrel.can_rest_on(b))
                    || DIRS.iter().any(|&dir| {
                        matches!(
                            grid.at(rear.step(dir)),
                            Some(Comparator(cd, _)) if cd == dir.opposite()
                        )
                    })
                {
                    continue;
                }
                if in_xz(out)
                    && y_fits(&grid, out.1, max_height, start_o1.1)
                    && clean_dust_3d(&grid, out, cmp)
                {
                    hops.push((
                        out,
                        vec![
                            (cmp, Comparator(f, Mode::Sub)),
                            (rear, FullBarrel),
                            (out, Wire),
                        ],
                    ));
                }
                let cond = out;
                if in_xz(cond)
                    && y_fits(&grid, cond.1, max_height, start_o1.1)
                    && grid.at(cond).is_none()
                    && grid.at(cond.above()).is_none()
                    && DIRS.iter().all(|&dir| {
                        let q = cond.step(dir);
                        q == cmp
                            || !grid.at(q).is_some_and(|b| {
                                wire(b)
                                    || driver(b, dir)
                                    || matches!(b, Comparator(..) | Repeater(_))
                            })
                    })
                {
                    let mut targets: Vec<Pos> = DIRS.into_iter().map(|pd| cond.step(pd)).collect();
                    if max_height.is_some() {
                        targets.push(cond.above());
                        targets.push(cond.below());
                    }
                    for ext in targets {
                        if ext == cmp
                            || ext == rear
                            || !in_xz(ext)
                            || !y_fits(&grid, ext.1, max_height, start_o1.1)
                        {
                            continue;
                        }
                        if clean_dust_3d(&grid, ext, cond) {
                            hops.push((
                                ext,
                                vec![
                                    (cmp, Comparator(f, Mode::Sub)),
                                    (rear, FullBarrel),
                                    (cond, Conductor(f)),
                                    (ext, Wire),
                                ],
                            ));
                        }
                    }
                }
            }
        }
        hops
    };

    let mut out: Vec<(Pos, Layout)> = Vec::new();
    let push_o1 = |out: &mut Vec<(Pos, Layout)>, p: Pos, l: Layout| {
        // Keep up to 2 placements per Y layer (preferring lower Y so O1 <= O2 in scan order).
        if out.iter().filter(|(q, _)| q.1 == p.1).count() < 2 {
            out.push((p, l));
        }
    };
    let first_hops = if invert {
        one_invert_hop(&base, start_o1)
    } else {
        one_hop(&base, start_o1)
    };
    for (p1, extra1) in &first_hops {
        if is_goal(*p1) {
            let mut l = base.clone();
            l.0.extend(extra1.iter().copied());
            l.0.last_mut().unwrap().1 = Pad;
            push_o1(&mut out, *p1, l);
        }
    }
    if !out.is_empty() {
        out.sort_by_key(|(p, _)| p.1);
        return out;
    }
    // Try 2-comparator hops if 1 hop couldn't reach the target edge (e.g. wide `--flow`).
    for (p1, extra1) in first_hops.into_iter().take(48) {
        let mut mid = base.clone();
        mid.0.extend(extra1);
        for (p2, extra2) in one_hop(&mid, p1) {
            if is_goal(p2) {
                let mut l = mid.clone();
                l.0.extend(extra2);
                l.0.last_mut().unwrap().1 = Pad;
                push_o1(&mut out, p2, l);
                if out.len() >= 6 {
                    out.sort_by_key(|(p, _)| p.1);
                    return out;
                }
            }
        }
    }
    if invert && out.is_empty() {
        for (p1, extra1) in one_hop(&base, start_o1).into_iter().take(48) {
            let mut mid = base.clone();
            mid.0.extend(extra1);
            for (p2, extra2) in one_invert_hop(&mid, p1) {
                if is_goal(p2) {
                    let mut l = mid.clone();
                    l.0.extend(extra2);
                    l.0.last_mut().unwrap().1 = Pad;
                    push_o1(&mut out, p2, l);
                    if out.len() >= 6 {
                        out.sort_by_key(|(p, _)| p.1);
                        return out;
                    }
                }
            }
        }
    }
    out.sort_by_key(|(p, _)| p.1);
    out
}

/// Place a fresh `final_o2` `Pad` on the East edge (`x == east_x`) and route
/// Stage 2's `q2_o2` into it via a 1-way dust + repeater bridge (used by `--flow`
/// when `q2_o2` is not already on `east_x`).
/// `o1_y` and `flag_first` restrict candidate Y layers so `Pad` scan order `(Y, Z, X)`
/// can always satisfy the requested output order (after optional `flip_z`).
fn attach_east_flag_or_pad(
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
            if grid.at(pad).is_some()
                || grid.at(pad.below()).is_some()
                || grid.at(pad.above()).is_some()
            {
                continue;
            }
            let pad_clean = DIRS.iter().all(|&dir| {
                let q = pad.step(dir);
                grid.at(q).is_none()
                    && !grid.at(q.above()).is_some_and(Block::dust)
                    && !grid.at(q.below()).is_some_and(Block::dust)
            });
            if !pad_clean {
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
fn attach_flag_or_pad(
    board: &Layout,
    q2_o2: Pos,
    max_height: Option<i32>,
    allow_below: bool,
) -> Vec<(Pos, Vec<(Pos, Block)>)> {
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
fn align_input_to_west(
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

fn synthesize_stage1(dec: &Decomposition, limits: Constraints) -> Vec<(Design, bool)> {
    let mut out: Vec<(Design, bool)> = Vec::new();
    let targets = [dec.s1.clone(), dec.f1.clone()];
    let base = Constraints {
        budget: limits.budget.min(12),
        depth: limits.depth.min(11),
        size: limits.size,
        height: limits.height,
        internal_flag: false,
        inputs: limits.inputs,
        flow: false,
        tile: None,
        same_edge_inputs: limits.flow,
        same_edge_outputs: false,
        rank: limits.rank,
    };
    let push_uniq = |out: &mut Vec<(Design, bool)>, d: Design, inv: bool| {
        if !out
            .iter()
            .any(|(e, ei)| *ei == inv && e.layout.0 == d.layout.0)
        {
            out.push((d, inv));
        }
    };
    if dec.complement_bus && limits.height.is_none() && limits.inputs == InputMode::Barrel {
        // In 2D barrel mode, synthesizing uncomplemented `S1` and inverting at the
        // coupler matches the optimal device count and is faster than complementing
        // `S1` inside Stage 1.
        let uncomp_s1: Vec<u8> = dec.s1.iter().map(|&v| 15 - v).collect();
        let uncomp_targets = [uncomp_s1, dec.f1.clone()];
        if let Ok(d) = search(&uncomp_targets, base) {
            push_uniq(&mut out, d, true);
        }
    } else if let Ok(d) = search(&targets, base) {
        push_uniq(&mut out, d, false);
    }
    if limits.flow {
        // Also try an unconstrained perimeter-flag Stage 1: if one of A/B sits
        // 2 blocks East of the West edge, `align_input_to_west` snaps it onto West.
        let mut free = base;
        free.same_edge_inputs = false;
        if let Ok(d) = search(&targets, free) {
            push_uniq(&mut out, d, false);
        }
    }
    // In 3D (or if perimeter-flag Stage 1 failed), also try an interior flag pad:
    // the 3D flag bridge can climb out vertically or tap a Conductor below it.
    if limits.height.is_some() || out.is_empty() {
        let mut alt = base;
        alt.internal_flag = true;
        if let Ok(d) = search(&targets, alt) {
            push_uniq(&mut out, d, false);
        }
    }
    // For 3D wire non-flow, also include a same-edge-inputs Stage 1 so North/South
    // edges remain open for routing Stage 2's outputs cleanly.
    if !limits.flow && limits.inputs == InputMode::Wire && limits.height.is_some() {
        let mut aligned = base;
        aligned.same_edge_inputs = true;
        aligned.internal_flag = true;
        if let Ok(d) = search(&targets, aligned) {
            push_uniq(&mut out, d, false);
        }
    }
    out
}

fn input_positions(layout: &Layout) -> Vec<Pos> {
    layout
        .0
        .iter()
        .filter_map(|&(p, b)| matches!(b, Source(A | B | C) | InputWire(A | B | C)).then_some(p))
        .collect()
}

fn ports_valid(layout: &Layout, flow: bool) -> bool {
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

/// Route a binary 0/15 signal from `start_f` (already `Wire` on `base`) to a
/// final `Repeater(rep_dir)` at `rep` pointing into `target_pos` (`Pad` or `Wire`),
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
        return Some(vec![(rep, Repeater(rep_dir))]);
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
                .is_some_and(|b| matches!(b, Source(FULL) | Conductor(_) | InputWire(_)))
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
                                | Conductor(_)
                                | InputWire(_)
                                | Comparator(..)
                                | Repeater(_)
                        )
                }) || grid.at(q.above()).is_some_and(Block::dust)
                    || grid.at(q.below()).is_some_and(Block::dust)
                    || matches!(grid.at(sup_q), Some(Comparator(f, _) | Repeater(f)) if f == d.opposite())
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
        if matches!(grid.at(start_f.below()), Some(Conductor(_))) {
            conds.push(start_f.below());
        }
        for d in DIRS {
            let q = start_f.step(d);
            if matches!(grid.at(q), Some(Conductor(_))) {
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
                added.push((rep, Repeater(rep_dir)));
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
            b.dust() || matches!(b, Comparator(..) | Repeater(_) | Source(_) | InputWire(_))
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
/// feeding the final carry-out `Repeater(rep_dir)` into `target_cout = cin_pos + delta`.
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
            b.dust() || matches!(b, Comparator(..) | Repeater(_) | Source(_) | InputWire(_))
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
                .is_some_and(|b| matches!(b, Source(FULL) | Conductor(_) | InputWire(_)));
            let no_merge_adj = DIRS.iter().all(|&d| {
                let q = ms.step(d);
                let sup_q = ms.below().step(d);
                !grid.at(q).is_some_and(|b| {
                    b.dust()
                        || matches!(
                            b,
                            Source(FULL)
                                | Conductor(_)
                                | InputWire(_)
                                | Comparator(..)
                                | Repeater(_)
                        )
                }) && !grid.at(q.above()).is_some_and(Block::dust)
                    && !grid.at(q.below()).is_some_and(Block::dust)
                    && !matches!(grid.at(sup_q), Some(Comparator(f, _) | Repeater(f)) if f == d.opposite())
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
        with_head.0.push((rep, Repeater(rep_dir)));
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

#[allow(clippy::too_many_arguments)]
fn build_tiled_candidates(
    board_with_o2: Layout,
    p1_o2: Pos,
    final_o1: Pos,
    final_o2: Pos,
    q2_c: Pos,
    q2_o2_has_reader: bool,
    o2_isolated: bool,
    defer_o1_invert: bool,
    flag_index: usize,
    tile: TileSpec,
    max_height: Option<i32>,
) -> Vec<(Layout, Pos)> {
    let mut built = Vec::new();
    let mut cur = board_with_o2;
    let mut c_p1_o2 = p1_o2;
    let mut c_o1 = final_o1;
    let mut c_o2 = final_o2;
    let mut c_q2_c = q2_c;
    for flip in [false, true] {
        if flip {
            cur.flip_z();
            c_p1_o2 = c_p1_o2.flip_z();
            c_o1 = c_o1.flip_z();
            c_o2 = c_o2.flip_z();
            c_q2_c = c_q2_c.flip_z();
        }
        for _ in 0..4 {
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
                        aligned_cur = aligned_cur
                            .and_then(|l| align_input_to_west(&l, ip, ib, bx, max_height));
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
                                        && let Some(nc) = l
                                            .0
                                            .iter()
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
                        let o1_opts: Vec<(Pos, Layout)> = if !defer_o1_invert && c_o1.0 == east2 {
                            vec![(c_o1, cur_abc.clone())]
                        } else {
                            let mut opts = route_analog_pad_z(
                                &cur_abc,
                                c_o1,
                                max_height,
                                Some((bx2, east2)),
                                zb2,
                                defer_o1_invert,
                                |p| p.0 == east2,
                            );
                            if opts.is_empty() {
                                opts = route_analog_pad_z(
                                    &cur_abc,
                                    c_o1,
                                    max_height,
                                    Some((bx2, east2 + 2)),
                                    zb2,
                                    defer_o1_invert,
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
                            if (!q2_o2_has_reader || o2_isolated)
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
                                        built.push((done, want_first));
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
                                    built.push((done, want_first));
                                }
                            }
                        }
                    }
                }
            }
            cur.rotate();
            c_p1_o2 = c_p1_o2.rotate();
            c_o1 = c_o1.rotate();
            c_o2 = c_o2.rotate();
            c_q2_c = c_q2_c.rotate();
        }
    }
    built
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

    let st1_list = synthesize_stage1(&dec, limits);
    if st1_list.is_empty() {
        return None;
    }
    let st2_list = synthesize_stage2(&dec, limits);
    if st2_list.is_empty() {
        return None;
    }

    let barrel_c = limits.inputs == InputMode::Barrel;
    let is_3d = limits.height.is_some();

    type Best2D = (i32, usize, Timing, Layout, usize);
    type Best3D = ([u32; 6], usize, Timing, Layout, usize);
    let mut best_2d: Option<Best2D> = None;
    let mut best_3d: Option<Best3D> = None;

    for (st1, invert_coupler) in &st1_list {
        let st1_pads = st1.layout.pads();
        let (st1_o1, st1_o2) = (st1_pads[0], st1_pads[1]);
        let st1_syms = symmetries(&st1.layout, st1_o1, st1_o2);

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

            let st2_syms = symmetries(&st2.layout, st2_o1, st2_o2);
            let st2_in_syms = symmetries(&st2.layout, st2_in_a, st2_in_c);

            for (l1, p1_o1, p1_o2) in &st1_syms {
                let l1_map: HashMap<Pos, Block> = l1.0.iter().copied().collect();
                let mut coupler_opts: Vec<(Option<CouplerSpec>, Pos)> = Vec::new();
                if *invert_coupler {
                    let (Pos(x1, _, z1), Pos(w1, _, h1)) = l1.bounds();
                    if p1_o1.0 == x1 + w1 - 1 {
                        let c = p1_o1.step(East);
                        if !l1_map.contains_key(&c) {
                            for d in [North, South] {
                                coupler_opts
                                    .push((Some((c, d, Some(c.step(d)))), c.step(d.opposite())));
                            }
                        }
                    }
                    for (edge, d) in [(z1, North), (z1 + h1 - 1, South)] {
                        if p1_o1.2 == edge {
                            let c = p1_o1.step(d);
                            if !l1_map.contains_key(&c) {
                                coupler_opts
                                    .push((Some((c, West, Some(c.step(West)))), c.step(East)));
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

                for &(coupler, target_a) in &coupler_opts {
                    for ((l2, p2_o1, p2_o2), (_, p2_a, p2_c)) in st2_syms.iter().zip(&st2_in_syms) {
                        let dx = target_a.0 - p2_a.0;
                        let dy = target_a.1 - p2_a.1;
                        let dz = target_a.2 - p2_a.2;
                        let l2s = shift3(l2, dx, dy, dz);
                        let q2_o1 = Pos(p2_o1.0 + dx, p2_o1.1 + dy, p2_o1.2 + dz);
                        let q2_o2 = Pos(p2_o2.0 + dx, p2_o2.1 + dy, p2_o2.2 + dz);
                        let q2_a = target_a;
                        let q2_c = Pos(p2_c.0 + dx, p2_c.1 + dy, p2_c.2 + dz);

                        let mut combined =
                            Layout(Vec::with_capacity(l1.0.len() + l2s.0.len() + 14));
                        let mut occupied = HashMap::with_capacity(l1.0.len() + l2s.0.len() + 4);
                        for &(p, b) in &l1.0 {
                            let nb = if p == *p1_o1 || p == *p1_o2 { Wire } else { b };
                            occupied.insert(p, nb);
                            combined.0.push((p, nb));
                        }
                        if let Some((cp, c_dir, full_pos)) = coupler {
                            if occupied.contains_key(&cp) {
                                continue;
                            }
                            if let Some(fp) = full_pos
                                && occupied.contains_key(&fp)
                            {
                                continue;
                            }
                            if c_dir.sides().into_iter().any(|s| {
                                let q = cp.step(s);
                                q != *p1_o1
                                    && occupied.get(&q).is_some_and(|&b| wire(b) || driver(b, s))
                            }) {
                                continue;
                            }
                            let cmp_block = if full_pos.is_some() {
                                Comparator(c_dir, Mode::Sub)
                            } else {
                                Comparator(c_dir, Mode::Compare)
                            };
                            occupied.insert(cp, cmp_block);
                            combined.0.push((cp, cmp_block));
                            if let Some(fp) = full_pos {
                                occupied.insert(fp, FullBarrel);
                                combined.0.push((fp, FullBarrel));
                            }
                        }
                        let mut collision = false;
                        for &(p, b) in &l2s.0 {
                            if p == q2_a && coupler.is_none() {
                                // Direct dust-pad overlap: `p1_o1` is already `Wire` here.
                                continue;
                            }
                            if occupied.contains_key(&p) {
                                collision = true;
                                break;
                            }
                            let nb = if p == q2_a {
                                Conductor(coupler.unwrap().1)
                            } else {
                                b
                            };
                            occupied.insert(p, nb);
                            combined.0.push((p, nb));
                        }
                        if collision {
                            continue;
                        }
                        if let Some((cp, c_dir, _)) = coupler
                            && c_dir.sides().into_iter().any(|s| {
                                let q = cp.step(s);
                                q != *p1_o1
                                    && occupied.get(&q).is_some_and(|&b| wire(b) || driver(b, s))
                            })
                        {
                            continue;
                        }
                        let Ok(pre_grid) = Grid::new(&combined) else {
                            continue;
                        };
                        if let Some(mh) = limits.height
                            && pre_grid.size.1 > mh
                        {
                            continue;
                        }

                        // Under `--flow`, defer output inversion into `route_analog_pad` so
                        // inversion and routing to the East edge share the same comparator(s).
                        let defer_o1_invert = limits.flow && dec.complement_bus;
                        let o1_variants: Vec<(Pos, Layout)> = if dec.complement_bus
                            && !defer_o1_invert
                        {
                            attach_output_inverter(&combined, q2_o1, limits.height)
                                .into_iter()
                                .map(|(new_o1, extra)| {
                                    let mut l = combined.clone();
                                    if let Some(slot) = l.0.iter_mut().find(|(p, _)| *p == q2_o1) {
                                        slot.1 = Wire;
                                    }
                                    l.0.extend(extra);
                                    (new_o1, l)
                                })
                                .collect()
                        } else {
                            vec![(q2_o1, combined)]
                        };

                        for (final_o1, base_board) in o1_variants {
                            // Check if any device in Stage 2 reads `q2_o2` (horizontally or weakly).
                            let q2_o2_has_reader = l2s.0.iter().any(|&(p, b)| {
                                matches!(b, Comparator(d, _) | Repeater(d)
                                    if p.step(d) == q2_o2
                                        || p.step(d) == q2_o2.below()
                                        || (matches!(b, Comparator(..))
                                            && d.sides().into_iter().any(|s| p.step(s) == q2_o2)))
                            });
                            let mut o2_variants: Vec<(Pos, Layout, bool)> = Vec::new();
                            if !q2_o2_has_reader || limits.flow {
                                o2_variants.push((q2_o2, base_board.clone(), false));
                            }
                            if !limits.flow || q2_o2_has_reader || limits.tile.is_some() {
                                for (new_o2, extra) in attach_flag_or_pad(
                                    &base_board,
                                    q2_o2,
                                    limits.height,
                                    limits.tile.is_some(),
                                ) {
                                    let mut l = base_board.clone();
                                    if let Some(slot) = l.0.iter_mut().find(|(p, _)| *p == q2_o2) {
                                        slot.1 = Wire;
                                    }
                                    l.0.extend(extra);
                                    o2_variants.push((new_o2, l, true));
                                }
                            }

                            for (final_o2, board_with_o2, o2_isolated) in o2_variants {
                                // Orientations to consider:
                                // - Without `--flow`: route bridge once, then rotate to match pad order.
                                // - With `--flow`: pre-orient so A, B are on West and O1, O2 on East,
                                //   clamp bridges to `[west_x, east_x]`, and route `C` to West if needed.
                                let candidates: Vec<(Layout, Pos)> = if let Some(tile) = limits.tile
                                {
                                    build_tiled_candidates(
                                        board_with_o2,
                                        *p1_o2,
                                        final_o1,
                                        final_o2,
                                        q2_c,
                                        q2_o2_has_reader,
                                        o2_isolated,
                                        defer_o1_invert,
                                        flag_index,
                                        tile,
                                        limits.height,
                                    )
                                } else if limits.flow {
                                    let mut built = Vec::new();
                                    let mut cur = board_with_o2;
                                    let mut c_p1_o2 = *p1_o2;
                                    let mut c_o1 = final_o1;
                                    let mut c_o2 = final_o2;
                                    let mut c_q2_c = q2_c;
                                    for flip in [false, true] {
                                        if flip {
                                            cur.flip_z();
                                            c_p1_o2 = c_p1_o2.flip_z();
                                            c_o1 = c_o1.flip_z();
                                            c_o2 = c_o2.flip_z();
                                            c_q2_c = c_q2_c.flip_z();
                                        }
                                        for _ in 0..4 {
                                            let (Pos(bx, _, _), Pos(bw, _, _)) = cur.bounds();
                                            let east_x = bx + bw - 1;
                                            // Align A and B onto `bx` (either already there, or via 1-2 comparators).
                                            let ab_list: Vec<(Pos, Block)> = cur
                                                .0
                                                .iter()
                                                .copied()
                                                .filter(|&(_, b)| {
                                                    matches!(b, Source(A | B) | InputWire(A | B))
                                                })
                                                .collect();
                                            let mut aligned_cur = Some(cur.clone());
                                            for (ip, ib) in ab_list {
                                                if ip.0 != bx {
                                                    aligned_cur = aligned_cur.and_then(|l| {
                                                        align_input_to_west(
                                                            &l,
                                                            ip,
                                                            ib,
                                                            bx,
                                                            limits.height,
                                                        )
                                                    });
                                                }
                                            }
                                            if bw >= 2
                                                && let Some(cur_ab) = aligned_cur
                                            {
                                                // Route `C` to `bx` FIRST (allowing `C`'s repeater to step
                                                // East of `q2_c` if needed, before locking `east_x` for O1/O2).
                                                let with_c = if c_q2_c.0 == bx {
                                                    Some(cur_ab)
                                                } else {
                                                    route_c_bus(
                                                        &cur_ab,
                                                        c_q2_c,
                                                        limits.inputs,
                                                        limits.height,
                                                        Some((bx, east_x + 2)),
                                                    )
                                                };
                                                let Some(cur_abc) = with_c else {
                                                    cur.rotate();
                                                    c_p1_o2 = c_p1_o2.rotate();
                                                    c_o1 = c_o1.rotate();
                                                    c_o2 = c_o2.rotate();
                                                    c_q2_c = c_q2_c.rotate();
                                                    continue;
                                                };
                                                let (Pos(bx2, _, _), Pos(bw2, _, _)) =
                                                    cur_abc.bounds();
                                                let east2 = bx2 + bw2 - 1;
                                                if bx2 != bx {
                                                    cur.rotate();
                                                    c_p1_o2 = c_p1_o2.rotate();
                                                    c_o1 = c_o1.rotate();
                                                    c_o2 = c_o2.rotate();
                                                    c_q2_c = c_q2_c.rotate();
                                                    continue;
                                                }
                                                let flow_o1_opts: Vec<(Pos, Layout)> =
                                                    if !defer_o1_invert && c_o1.0 == east2 {
                                                        vec![(c_o1, cur_abc.clone())]
                                                    } else {
                                                        route_analog_pad(
                                                            &cur_abc,
                                                            c_o1,
                                                            limits.height,
                                                            Some((bx, east2)),
                                                            defer_o1_invert,
                                                            |p| p.0 == east2,
                                                        )
                                                    };
                                                for (fo1, cur1) in flow_o1_opts {
                                                    let mut flow_o2_opts: Vec<(Pos, Layout)> =
                                                        Vec::new();
                                                    if c_o2.0 == east2
                                                        && (!q2_o2_has_reader || o2_isolated)
                                                        && if flag_index == 0 {
                                                            c_o2.1 <= fo1.1
                                                        } else {
                                                            c_o2.1 >= fo1.1
                                                        }
                                                    {
                                                        flow_o2_opts.push((c_o2, cur1.clone()));
                                                    } else if !o2_isolated {
                                                        flow_o2_opts.extend(
                                                            attach_east_flag_or_pad(
                                                                &cur1,
                                                                c_o2,
                                                                fo1.1,
                                                                flag_index == 0,
                                                                east2,
                                                                bx,
                                                                limits.height,
                                                            ),
                                                        );
                                                    }
                                                    for (fo2, fcur) in flow_o2_opts {
                                                        let want_first =
                                                            if flag_index == 0 { fo2 } else { fo1 };
                                                        if let Some(bridge) = route_flag_bridge(
                                                            &fcur,
                                                            c_p1_o2,
                                                            fo2,
                                                            limits.height,
                                                            Some((bx, east2)),
                                                        ) {
                                                            let mut done = fcur;
                                                            done.0.extend(bridge);
                                                            let mut wf = want_first;
                                                            if done.pads()[0] != wf {
                                                                done.flip_z();
                                                                wf = wf.flip_z();
                                                            }
                                                            if done.pads()[0] == wf {
                                                                built.push((done, wf));
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            cur.rotate();
                                            c_p1_o2 = c_p1_o2.rotate();
                                            c_o1 = c_o1.rotate();
                                            c_o2 = c_o2.rotate();
                                            c_q2_c = c_q2_c.rotate();
                                        }
                                    }
                                    built
                                } else {
                                    let Some(bridge) = route_flag_bridge(
                                        &board_with_o2,
                                        *p1_o2,
                                        final_o2,
                                        limits.height,
                                        None,
                                    ) else {
                                        continue;
                                    };
                                    let mut with_br = board_with_o2;
                                    with_br.0.extend(bridge);
                                    // If Wire-mode C ended up strictly interior, route it to the perimeter.
                                    let (Pos(wx, _, wz), Pos(ww, _, wh)) = with_br.bounds();
                                    let c_interior = limits.inputs == InputMode::Wire
                                        && q2_c.0 != wx
                                        && q2_c.0 != wx + ww - 1
                                        && q2_c.2 != wz
                                        && q2_c.2 != wz + wh - 1;
                                    let Some(with_c) = (if c_interior {
                                        route_c_bus(
                                            &with_br,
                                            q2_c,
                                            limits.inputs,
                                            limits.height,
                                            None,
                                        )
                                    } else {
                                        Some(with_br)
                                    }) else {
                                        continue;
                                    };
                                    // If O1 ended up strictly interior, extend it to the existing perimeter.
                                    let (Pos(cx, _, cz), Pos(cw, _, ch)) = with_c.bounds();
                                    let o1_interior = final_o1.0 != cx
                                        && final_o1.0 != cx + cw - 1
                                        && final_o1.2 != cz
                                        && final_o1.2 != cz + ch - 1;
                                    let o1_done: Vec<(Pos, Layout)> = if o1_interior {
                                        route_analog_pad(
                                            &with_c,
                                            final_o1,
                                            limits.height,
                                            None,
                                            false,
                                            |p| {
                                                p.0 == cx
                                                    || p.0 == cx + cw - 1
                                                    || p.2 == cz
                                                    || p.2 == cz + ch - 1
                                            },
                                        )
                                    } else {
                                        vec![(final_o1, with_c)]
                                    };
                                    let mut out_cands = Vec::new();
                                    for (fo1, mut final_layout) in o1_done {
                                        let want_first =
                                            if flag_index == 0 { final_o2 } else { fo1 };
                                        let mut first = want_first;
                                        let mut oriented = false;
                                        for flip in [false, true] {
                                            if flip {
                                                final_layout.flip_z();
                                                first = first.flip_z();
                                            }
                                            for _ in 0..4 {
                                                let (_, Pos(w, _, l)) = final_layout.bounds();
                                                if final_layout.pads()[0] == first
                                                    && limits.size.is_none_or(|limit| {
                                                        w <= limit.0 && l <= limit.1
                                                    })
                                                {
                                                    oriented = true;
                                                    break;
                                                }
                                                final_layout.rotate();
                                                first = first.rotate();
                                            }
                                            if oriented {
                                                break;
                                            }
                                        }
                                        if oriented {
                                            out_cands.push((final_layout, first));
                                        }
                                    }
                                    out_cands
                                };

                                for (final_layout, _) in candidates {
                                    let (_, Pos(fw, _, fh)) = final_layout.bounds();
                                    if limits
                                        .size
                                        .is_some_and(|limit| fw > limit.0 || fh > limit.1)
                                    {
                                        continue;
                                    }
                                    if limits.tile.is_none()
                                        && !ports_valid(&final_layout, limits.flow)
                                    {
                                        continue;
                                    }
                                    let devs = final_layout
                                        .0
                                        .iter()
                                        .filter(|(_, b)| matches!(b, Comparator(..) | Repeater(_)))
                                        .count();
                                    if devs > limits.budget {
                                        continue;
                                    }
                                    if limits.rank != RankMode::Fast {
                                        let best_devs = if is_3d {
                                            best_3d.as_ref().map(|b| b.1)
                                        } else {
                                            best_2d.as_ref().map(|b| b.1)
                                        };
                                        if best_devs.is_some_and(|bd| devs > bd) {
                                            continue;
                                        }
                                    }
                                    let Ok(grid) = Grid::new(&final_layout) else {
                                        continue;
                                    };
                                    if let Some(tile) = limits.tile {
                                        if tile.axis == TileAxis::Z
                                            && let Some(mh) = limits.height
                                            && grid.size.1 > mh
                                        {
                                            continue;
                                        }
                                    } else if let Some(mh) = limits.height
                                        && grid.size.1 > mh
                                    {
                                        continue;
                                    }
                                    let Ok((d, timing)) = check_and_time(&final_layout, targets)
                                    else {
                                        continue;
                                    };
                                    if d > limits.depth {
                                        continue;
                                    }
                                    if let Some(tile) = limits.tile
                                        && check_chained(&final_layout, tile, flag_index, targets)
                                            .is_err()
                                    {
                                        continue;
                                    }
                                    if is_3d {
                                        let sc = spatial::score(
                                            limits.rank,
                                            devs,
                                            timing,
                                            fw * fh,
                                            grid.size.1,
                                            grid.cells.len(),
                                        );
                                        if best_3d.as_ref().is_none_or(|b| sc < b.0) {
                                            best_3d = Some((sc, devs, timing, final_layout, d));
                                        }
                                    } else {
                                        let area = fw * fh;
                                        let better = match &best_2d {
                                            None => true,
                                            Some((ba, bd, bt, bl, _)) => match limits.rank {
                                                RankMode::Fast => {
                                                    (
                                                        timing.worst,
                                                        timing.total,
                                                        devs,
                                                        area,
                                                        final_layout.0.len(),
                                                    ) < (bt.worst, bt.total, *bd, *ba, bl.0.len())
                                                }
                                                RankMode::Compact => {
                                                    (
                                                        devs,
                                                        area,
                                                        timing.worst,
                                                        timing.total,
                                                        final_layout.0.len(),
                                                    ) < (*bd, *ba, bt.worst, bt.total, bl.0.len())
                                                }
                                                RankMode::Latency => {
                                                    (
                                                        devs,
                                                        timing.worst,
                                                        timing.total,
                                                        area,
                                                        final_layout.0.len(),
                                                    ) < (*bd, bt.worst, bt.total, *ba, bl.0.len())
                                                }
                                            },
                                        };
                                        if better {
                                            best_2d = Some((area, devs, timing, final_layout, d));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if is_3d {
        if best_3d.is_none() && !limits.flow && limits.inputs == InputMode::Wire {
            // Every valid `--flow` design is also a valid non-flow design.
            let mut flow_lim = limits;
            flow_lim.flow = true;
            return compose_carry_stage(targets, flag_index, flow_lim);
        }
        best_3d.map(|(_, devices, timing, layout, d)| Design {
            layout,
            depth: d,
            timing,
            devices,
            cells: Vec::new(),
            pads: Vec::new(),
        })
    } else {
        best_2d.map(|(_, devices, timing, layout, d)| Design {
            layout,
            depth: d,
            timing,
            devices,
            cells: Vec::new(),
            pads: Vec::new(),
        })
    }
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
            assert!(check_and_time(&res.layout, &[t0, t1]).is_ok());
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
                assert!(check_and_time(&d.layout, &[t0.clone(), t1.clone()]).is_ok());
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
