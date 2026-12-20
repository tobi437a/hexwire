//! Synthesize half stages and carry or borrow adjustments.
use super::*;

fn sub(rear: Id, side: Id) -> Cell {
    Cell::Logic(Gate {
        rear,
        side,
        mode: Mode::Sub,
    })
}

type Stage2Candidate = (Vec<Cell>, [Output; 2]);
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
pub(super) fn synthesize_stage2(dec: &Decomposition, limits: Constraints) -> Vec<Design> {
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
            Cell::Torch(r) => sigs[r].torch(),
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

pub(super) fn synthesize_stage1(dec: &Decomposition, limits: Constraints) -> Vec<(Design, bool)> {
    let mut out: Vec<(Design, bool)> = Vec::new();
    let targets = [dec.s1.clone(), dec.f1.clone()];
    let base = Constraints {
        budget: limits.budget.min(12),
        depth: limits.depth.min(11),
        size: limits.size,
        height: limits.height,
        internal_flag: false,
        torches: limits.torches,
        inputs: limits.inputs,
        flow: false,
        tile: None,
        same_edge_inputs: limits.flow,
        same_edge_outputs: false,
        input_pitch: None,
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
    let planar_add =
        dec.complement_bus && limits.height.is_none() && limits.inputs == InputMode::Barrel;
    if planar_add || (dec.complement_bus && limits.rank == RankMode::GlitchFree) {
        // A separate inverter changes the arrival time at Stage 2.
        // Try both polarities when matching delays.
        let uncomp_s1: Vec<u8> = dec.s1.iter().map(|&v| 15 - v).collect();
        let uncomp_targets = [uncomp_s1, dec.f1.clone()];
        if let Ok(d) = search(&uncomp_targets, base) {
            push_uniq(&mut out, d, true);
        }
    }
    if (!planar_add || limits.rank == RankMode::GlitchFree)
        && let Ok(d) = search(&targets, base)
    {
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
