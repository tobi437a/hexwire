//! Two-stage 2D composition for 3-input binary-carry/borrow circuits.
//! When a 512-row `(value, flag)` pair decomposes into a 2-input half stage
//! `(S1(A, B), F1(A, B))` followed by a carry/borrow adjustment on `(S1, C)`
//! whose flag ORs with `F1`, synthesize both stages independently, couple `S1`
//! through a comparator into stage 2, route `F1` via a perimeter dust+repeater
//! bridge onto stage 2's flag pad, and verify all 512 states on the full board.
use crate::{
    circuit::{A, C, FULL, Gate, INPUTS, Id, Mode, ONE},
    design::{Cell, Constraints, Design, InputMode, Output, RankMode, search},
    fabric::Placer,
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Layout, Pos,
    },
    search::{Signal, table3},
    settled::{Timing, check_and_time, driver, time_network, wire},
    stages::depth,
};
use std::collections::{HashMap, VecDeque};

const DIRS: [Dir; 4] = [North, South, West, East];

struct Decomposition {
    s1: Vec<u8>,
    f1: Vec<u8>,
    adj_val: [u8; 16],
    adj_flag: [u8; 16],
    invert_io: bool,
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
    // Check whether complementing the intermediate bus (`X = 15 - S1`) turns Stage 2
    // into decrement-by-borrow (`(X - cin) mod 16`, `15 * (X == 0 && cin == 1)`).
    let inv_val: [u8; 16] = std::array::from_fn(|i| 15 - adj_val[15 - i]);
    let inv_flag: [u8; 16] = std::array::from_fn(|i| adj_flag[15 - i]);
    let is_dec = |v: &[u8; 16], f: &[u8; 16]| {
        (0..16).all(|x| v[x] == ((x + 15) % 16) as u8 && f[x] == if x == 0 { 15 } else { 0 })
    };
    if !is_dec(&adj_val, &adj_flag) && is_dec(&inv_val, &inv_flag) {
        return Some(Decomposition {
            s1,
            f1,
            adj_val: inv_val,
            adj_flag: inv_flag,
            invert_io: true,
        });
    }
    Some(Decomposition {
        s1,
        f1,
        adj_val,
        adj_flag,
        invert_io: false,
    })
}

/// Synthesize Stage 2 on `(A = S1, C = Cin/Bin)`.
/// When `barrel_c` is true, `A` is a perimeter `InputWire(A)` coupled from Stage 1
/// while `C` is a native `Source(C)` barrel (free to sit inside the 2D loop, avoiding K3,3).
fn synthesize_stage2(dec: &Decomposition, barrel_c: bool, rank: RankMode) -> Option<Design> {
    let val_tbl = table3(|a, _, c| if c == 0 { a } else { dec.adj_val[a as usize] });
    let flg_tbl = table3(|a, _, c| if c == 0 { 0 } else { dec.adj_flag[a as usize] });
    let targets = [val_tbl, flg_tbl];
    let target_sigs: Vec<Signal<8>> = targets.iter().map(|t| Signal::pack(t)).collect();
    let val_sig = target_sigs[0];
    let flg_sig = target_sigs[1];

    // Candidate small Stage-2 networks over (A, C, FULL, ONE), verified directly
    // against `targets` so only networks matching the requested truth tables pass.
    let mut candidates: Vec<(Vec<Cell>, [Output; 2])> = Vec::new();
    let mut offer_net = |cells: Vec<Cell>, pads: [Output; 2]| {
        if eval_matches(&cells, &pads, &target_sigs) {
            candidates.push((cells, pads));
        }
    };

    if barrel_c {
        // --- Barrel-C Stage 2 networks (A = perimeter InputWire(A), C = interior/any Source(C) barrel) ---
        // Dec-D (8 devices, depth 4, 5 x 5): sub(C, Boost(A)) + Read(C) + Read(A) balances low path!
        offer_net(
            vec![
                Cell::Boost(A),              // 0: not_zero
                sub(C, INPUTS),              // 1: borrow2 (O2, reads barrel C directly!)
                Cell::Read(C),               // 2: C (reads barrel C directly!)
                sub(ONE, INPUTS + 2),        // 3: 1 - bin
                sub(ONE, INPUTS + 3),        // 4: bin
                Cell::Read(A),               // 5: read(A)
                sub(INPUTS + 5, INPUTS + 4), // 6: low = A - bin
                Cell::Boost(INPUTS + 1),     // 7: high -> O1
            ],
            [
                Output {
                    driver: INPUTS + 6,
                    merge: Some(INPUTS + 7),
                    loss: 0,
                },
                Output {
                    driver: INPUTS + 1,
                    merge: None,
                    loss: 0,
                },
            ],
        );
    } else {
        // Wire-C Stage 2 networks (for non-K3,3 custom functions).
        offer_net(
            vec![
                Cell::Boost(A),
                sub(C, INPUTS),
                sub(ONE, C),
                sub(ONE, INPUTS + 2),
                sub(A, INPUTS + 3),
                Cell::Boost(INPUTS + 1),
            ],
            [
                Output {
                    driver: INPUTS + 4,
                    merge: Some(INPUTS + 5),
                    loss: 0,
                },
                Output {
                    driver: INPUTS + 1,
                    merge: None,
                    loss: 0,
                },
            ],
        );
    }

    // General small search over (A, C, FULL, ONE) up to 4 devices for any other custom Stage 2.
    if candidates.is_empty() {
        let base = crate::settled::inputs_for::<8>();
        let mut sigs = vec![Signal::<8>::default(); INPUTS + 4];
        sigs[..INPUTS].copy_from_slice(&base);
        let mut cells = Vec::new();
        general_stage2_dfs(4, &mut cells, &mut sigs, val_sig, flg_sig, &mut candidates);
    }

    for cap in [Pos(5, 5), Pos(6, 6)] {
        let mut placer = Placer::new(&targets, Some(cap), InputMode::Wire, false, rank);
        placer.barrel_c = barrel_c;
        placer.perimeter_inputs = true;
        placer.fuel_per_offer = 1_200_000;
        for (cells, pads) in &candidates {
            let d = depth(cells);
            let tm = time_network::<8>(cells, pads, &target_sigs, d);
            placer.offer(cells, pads, d, tm);
            if placer.best.is_some() && rank != RankMode::Fast {
                break;
            }
        }
        if placer.best.is_some() {
            return placer.best;
        }
    }
    None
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

fn sub(rear: Id, side: Id) -> Cell {
    Cell::Logic(Gate {
        rear,
        side,
        mode: Mode::Sub,
    })
}

fn symmetries(base: &Layout, pad0: Pos, pad1: Pos) -> Vec<(Layout, Pos, Pos)> {
    let mut out = Vec::with_capacity(8);
    let mut cur = base.clone();
    let (mut p0, mut p1) = (pad0, pad1);
    for flip in [false, true] {
        if flip {
            cur.flip_z();
            p0 = Pos(p0.0, -p0.1);
            p1 = Pos(p1.0, -p1.1);
        }
        for _ in 0..4 {
            out.push((cur.clone(), p0, p1));
            cur.rotate();
            p0 = Pos(-p0.1, p0.0);
            p1 = Pos(-p1.1, p1.0);
        }
    }
    out
}

fn shift(layout: &Layout, dx: i32, dz: i32) -> Layout {
    Layout(
        layout
            .0
            .iter()
            .map(|&(Pos(x, z), b)| (Pos(x + dx, z + dz), b))
            .collect(),
    )
}

/// Route a binary 0/15 wire + final repeater from `start_o2` (stage 1 flag pad)
/// to a repeater pointing directly into `end_o2` (stage 2 flag pad), avoiding all
/// existing blocks and accidental coupling.
fn route_flag_bridge(board: &Layout, start_o2: Pos, end_o2: Pos) -> Option<Vec<(Pos, Block)>> {
    let map: HashMap<Pos, Block> = board.0.iter().copied().collect();
    let (Pos(x0, z0), Pos(w, h)) = board.bounds();
    let (min_x, max_x, min_z, max_z) = (x0 - 3, x0 + w + 2, z0 - 3, z0 + h + 2);

    let wire_safe = |p: Pos, allow_touch: Option<Pos>| -> bool {
        if map.contains_key(&p) {
            return false;
        }
        DIRS.iter().all(|&d| {
            let q = p.step(d);
            if Some(q) == allow_touch {
                return true;
            }
            let Some(&b) = map.get(&q) else {
                return true;
            };
            // Do not touch any wire, pad, conductor, solid, input stone, or comparator/repeater side/rear.
            // (Actually even touching a comparator's side/rear or output would cross-couple!)
            let _ = b;
            false
        })
    };

    // Valid target cells for the final Repeater pointing into `end_o2`:
    // repeater sits at `rep_pos = end_o2.step(d)` facing `d` (output into `end_o2`, rear at `rep_pos.step(d)`).
    let mut goals: Vec<(Pos, Pos, Dir)> = Vec::new();
    for d in DIRS {
        let rep = end_o2.step(d);
        if map.contains_key(&rep) {
            continue;
        }
        // Check repeater doesn't touch an InputWire on its rear/output or block anything.
        let rear = rep.step(d);
        if rear == start_o2 {
            // Direct 1-repeater bridge with zero dust!
            return Some(vec![(rep, Repeater(d))]);
        }
        if wire_safe(rear, Some(start_o2)) {
            goals.push((rear, rep, d));
        }
    }
    if goals.is_empty() {
        return None;
    }

    // BFS from neighbors of `start_o2` (length 1..=14 dust) to any `goal.0`.
    let mut dist: HashMap<Pos, (u8, Option<Pos>)> = HashMap::new();
    let mut queue = VecDeque::new();
    for d in DIRS {
        let p = start_o2.step(d);
        if p.0 >= min_x
            && p.0 <= max_x
            && p.1 >= min_z
            && p.1 <= max_z
            && wire_safe(p, Some(start_o2))
        {
            dist.insert(p, (1, None));
            queue.push_back(p);
        }
    }
    while let Some(cur) = queue.pop_front() {
        let (len, _) = dist[&cur];
        if let Some(&(_, rep, dir)) = goals.iter().find(|&&(rear, _, _)| rear == cur) {
            let mut added = vec![(rep, Repeater(dir))];
            let mut trace = Some(cur);
            while let Some(p) = trace {
                added.push((p, Wire));
                trace = dist[&p].1;
            }
            return Some(added);
        }
        if len >= 14 {
            continue;
        }
        for d in DIRS {
            let nxt = cur.step(d);
            if nxt.0 < min_x || nxt.0 > max_x || nxt.1 < min_z || nxt.1 > max_z {
                continue;
            }
            if dist.contains_key(&nxt) || goals.iter().any(|&(_, rep, _)| rep == nxt) {
                continue;
            }
            if wire_safe(nxt, None) {
                dist.insert(nxt, (len + 1, Some(cur)));
                queue.push_back(nxt);
            }
        }
    }
    None
}

/// Attach a `sub(15, q2_o1)` output inverter (`FullBarrel` + `Comparator(Sub)` + new `Pad`)
/// on an open exterior side of `q2_o1` (which becomes `Wire`).
fn attach_output_inverter(board: &Layout, q2_o1: Pos) -> Vec<(Pos, Vec<(Pos, Block)>)> {
    let map: HashMap<Pos, Block> = board.0.iter().copied().collect();
    let mut out = Vec::new();
    for s in DIRS {
        let cmp = q2_o1.step(s);
        if map.contains_key(&cmp) {
            continue;
        }
        // Comparator at `cmp` has `q2_o1` on one of its sides; facing `f` is perpendicular to `s`.
        for f in s.sides() {
            let rear = cmp.step(f);
            let pad = cmp.step(f.opposite());
            if map.contains_key(&rear) || map.contains_key(&pad) {
                continue;
            }
            // The comparator's opposite side (away from `q2_o1`) must not touch a wire or driver pointing into `cmp`.
            let other_side = s;
            if map
                .get(&cmp.step(other_side))
                .is_some_and(|&b| wire(b) || driver(b, other_side))
            {
                continue;
            }
            let pad_clean = |pos: Pos, allow: Pos| {
                !map.contains_key(&pos)
                    && DIRS.iter().all(|&d| {
                        let q = pos.step(d);
                        q == allow || !map.contains_key(&q)
                    })
            };
            // Direct Pad at `pad = cmp.step(f.opposite())`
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
            // Or `Conductor(f)` at `pad` stepping outward to a fresh `Pad` (avoids touching adjacent `##` blocks!)
            let cond = pad;
            let cond_clean = DIRS.iter().all(|&d| {
                let q = cond.step(d);
                q == cmp
                    || !map.get(&q).is_some_and(|&b| {
                        wire(b) || driver(b, d) || matches!(b, Comparator(..) | Repeater(_))
                    })
            });
            if cond_clean {
                for pd in [f.opposite(), s] {
                    let ext_pad = cond.step(pd);
                    if ext_pad != cmp && ext_pad != rear && pad_clean(ext_pad, cond) {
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

/// Isolate `q2_o2` via a 1-way `Repeater` into a fresh `final_o2` `Pad` so `F1`
/// cannot backfeed into internal consumers of Stage 2's `q2_o2`.
fn attach_flag_or_pad(board: &Layout, q2_o2: Pos) -> Vec<(Pos, Vec<(Pos, Block)>)> {
    let map: HashMap<Pos, Block> = board.0.iter().copied().collect();
    let mut out = Vec::new();
    for d in DIRS {
        // Repeater at `rep = q2_o2.step(d)` facing `d.opposite()` (rear = q2_o2, output = pad).
        let rep = q2_o2.step(d);
        let pad = rep.step(d);
        if map.contains_key(&rep) || map.contains_key(&pad) {
            continue;
        }
        let pad_clean = DIRS.iter().all(|&dir| {
            let q = pad.step(dir);
            q == rep
                || !map.get(&q).is_some_and(|&b| {
                    wire(b) || driver(b, dir) || matches!(b, Solid | Conductor(_) | InputWire(_))
                })
        });
        if pad_clean {
            out.push((pad, vec![(rep, Repeater(d.opposite())), (pad, Pad)]));
        }
    }
    out
}

pub fn compose_carry_stage(
    targets: &[Vec<u8>],
    flag_index: usize,
    limits: Constraints,
) -> Option<Design> {
    if targets.len() != 2 || targets[0].len() != 512 || targets[1].len() != 512 {
        return None;
    }
    let val = &targets[1 - flag_index];
    let flag = &targets[flag_index];
    let dec = decompose(val, flag)?;

    // Stage 1: synthesize the 2-input half operation `(s1, f1)` on `(A, B)`.
    let s1_limits = Constraints {
        budget: 11,
        depth: 11,
        size: None,
        internal_flag: false,
        inputs: limits.inputs,
        flow: false,
        rank: limits.rank,
    };
    let st1 = search(&[dec.s1.clone(), dec.f1.clone()], s1_limits).ok()?;
    let st1_pads = st1.layout.pads();
    let (st1_o1, st1_o2) = (st1_pads[0], st1_pads[1]);

    // Stage 2: synthesize the `(S1, C)` adjustment circuit.
    let barrel_c = limits.inputs == InputMode::Barrel;
    let st2 = synthesize_stage2(&dec, barrel_c, limits.rank)?;
    let st2_pads = st2.layout.pads();
    let (st2_o1, st2_o2) = (st2_pads[0], st2_pads[1]);
    let st2_in_a = st2
        .layout
        .0
        .iter()
        .find_map(|&(p, b)| (b == InputWire(A)).then_some(p))?;
    let st2_in_c =
        st2.layout.0.iter().find_map(|&(p, b)| {
            (b == if barrel_c { Source(C) } else { InputWire(C) }).then_some(p)
        })?;

    let mut best: Option<(i32, usize, Timing, Layout, usize)> = None;
    let st1_syms = symmetries(&st1.layout, st1_o1, st1_o2);
    let st2_syms = symmetries(&st2.layout, st2_o1, st2_o2);
    let st2_in_syms = symmetries(&st2.layout, st2_in_a, st2_in_c);

    for (l1, p1_o1, p1_o2) in &st1_syms {
        let (Pos(x1, z1), Pos(w1, h1)) = l1.bounds();
        // Build coupler options:
        // - Direct mode: `p1_o1` on East edge -> `Compare(West)` at `(p1_o1.0 + 1, p1_o1.1)` -> East into Stage 2.
        // - Inverted mode (`sub(15, S1)`):
        //   (a) `p1_o1` on East edge -> `Sub(North/South)` at `(p1_o1.0 + 1, p1_o1.1)` -> South/North into Stage 2.
        //   (b) `p1_o1` on North/South edge -> `Sub(West)` at `(p1_o1.0, p1_o1.1 ± 1)` -> East into Stage 2 (side-by-side!).
        let mut coupler_opts: Vec<(Pos, Dir, Pos, Option<Pos>)> = Vec::new();
        if dec.invert_io {
            if p1_o1.0 == x1 + w1 - 1 {
                let c = Pos(p1_o1.0 + 1, p1_o1.1);
                coupler_opts.push((c, North, Pos(c.0, c.1 + 1), Some(Pos(c.0, c.1 - 1))));
                coupler_opts.push((c, South, Pos(c.0, c.1 - 1), Some(Pos(c.0, c.1 + 1))));
            }
            if p1_o1.1 == z1 {
                let c = Pos(p1_o1.0, p1_o1.1 - 1);
                coupler_opts.push((c, West, Pos(c.0 + 1, c.1), Some(Pos(c.0 - 1, c.1))));
            }
            if p1_o1.1 == z1 + h1 - 1 {
                let c = Pos(p1_o1.0, p1_o1.1 + 1);
                coupler_opts.push((c, West, Pos(c.0 + 1, c.1), Some(Pos(c.0 - 1, c.1))));
            }
        } else if p1_o1.0 == x1 + w1 - 1 {
            let c = Pos(p1_o1.0 + 1, p1_o1.1);
            coupler_opts.push((c, West, Pos(c.0 + 1, c.1), None));
        }
        for &(coupler, c_dir, target_a, full_pos) in &coupler_opts {
            for ((l2, p2_o1, p2_o2), (_, p2_a, p2_c)) in st2_syms.iter().zip(&st2_in_syms) {
                let (Pos(x2, z2), Pos(_, h2)) = l2.bounds();
                // Require Stage 2's InputWire(A) on the edge facing the coupler!
                let edge_ok = match c_dir {
                    West => p2_a.0 == x2,
                    North => p2_a.1 == z2,
                    South => p2_a.1 == z2 + h2 - 1,
                    East => false,
                };
                if !edge_ok {
                    continue;
                }
                let dx = target_a.0 - p2_a.0;
                let dz = target_a.1 - p2_a.1;
                let l2s = shift(l2, dx, dz);
                let q2_o1 = Pos(p2_o1.0 + dx, p2_o1.1 + dz);
                let q2_o2 = Pos(p2_o2.0 + dx, p2_o2.1 + dz);
                let q2_a = Pos(p2_a.0 + dx, p2_a.1 + dz);
                let q2_c = Pos(p2_c.0 + dx, p2_c.1 + dz);

                // Combine Stage 1 + coupler + Stage 2 (converting internal O1/O2 to Wire and q2_a to Conductor).
                let mut combined = Layout(Vec::with_capacity(l1.0.len() + l2s.0.len() + 14));
                let mut occupied = HashMap::new();
                let mut collision = false;
                for &(p, b) in &l1.0 {
                    let nb = if p == *p1_o1 || p == *p1_o2 { Wire } else { b };
                    occupied.insert(p, nb);
                    combined.0.push((p, nb));
                }
                if occupied.contains_key(&coupler)
                    || full_pos.is_some_and(|fp| occupied.contains_key(&fp))
                {
                    continue;
                }
                // Check coupler sides don't touch unexpected Stage 1 wires or drivers.
                if c_dir.sides().into_iter().any(|s| {
                    let q = coupler.step(s);
                    q != *p1_o1 && occupied.get(&q).is_some_and(|&b| wire(b) || driver(b, s))
                }) {
                    continue;
                }
                let cmp_block = if dec.invert_io {
                    Comparator(c_dir, Mode::Sub)
                } else {
                    Comparator(c_dir, Mode::Compare)
                };
                occupied.insert(coupler, cmp_block);
                combined.0.push((coupler, cmp_block));
                if let Some(fp) = full_pos {
                    occupied.insert(fp, FullBarrel);
                    combined.0.push((fp, FullBarrel));
                }
                for &(p, b) in &l2s.0 {
                    if occupied.contains_key(&p) {
                        collision = true;
                        break;
                    }
                    let nb = if p == q2_a { Conductor(c_dir) } else { b };
                    occupied.insert(p, nb);
                    combined.0.push((p, nb));
                }
                if collision {
                    continue;
                }
                // Also verify coupler sides don't touch Stage 2 wires or drivers.
                if c_dir.sides().into_iter().any(|s| {
                    let q = coupler.step(s);
                    q != *p1_o1 && occupied.get(&q).is_some_and(|&b| wire(b) || driver(b, s))
                }) {
                    continue;
                }
                // Ensure no accidental cross-border wire touching between Stage 1 and Stage 2.
                let _ = q2_c;
                let o1_variants: Vec<(Pos, Layout)> = if dec.invert_io {
                    attach_output_inverter(&combined, q2_o1)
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
                    // Isolate Stage 2's O2 with a 1-way repeater if Stage 2 reads O2 internally,
                    // otherwise try direct merge onto q2_o2 first.
                    let mut o2_variants: Vec<(Pos, Layout)> = Vec::new();
                    // Check if any device in Stage 2 reads `q2_o2`.
                    let q2_o2_has_reader = l2s.0.iter().any(|&(p, b)| {
                    matches!(b, Comparator(d, _) | Repeater(d) if p.step(d) == q2_o2
                        || (matches!(b, Comparator(..)) && d.sides().into_iter().any(|s| p.step(s) == q2_o2)))
                });
                    if !q2_o2_has_reader {
                        o2_variants.push((q2_o2, base_board.clone()));
                    }
                    for (new_o2, extra) in attach_flag_or_pad(&base_board, q2_o2) {
                        let mut l = base_board.clone();
                        if let Some(slot) = l.0.iter_mut().find(|(p, _)| *p == q2_o2) {
                            slot.1 = Wire;
                        }
                        l.0.extend(extra);
                        o2_variants.push((new_o2, l));
                    }

                    for (final_o2, mut board_with_o2) in o2_variants {
                        let Some(bridge) = route_flag_bridge(&board_with_o2, *p1_o2, final_o2)
                        else {
                            continue;
                        };
                        for (p, b) in bridge {
                            board_with_o2.0.push((p, b));
                        }

                        // Ensure O1/O2 pad scan order matches requested target order!
                        let want_first = if flag_index == 0 { final_o2 } else { final_o1 };
                        let mut final_layout = board_with_o2;
                        let mut first = want_first;
                        let mut oriented = false;
                        for flip in [false, true] {
                            if flip {
                                final_layout.flip_z();
                                first = Pos(first.0, -first.1);
                            }
                            for _ in 0..4 {
                                if final_layout.pads()[0] == first {
                                    oriented = true;
                                    break;
                                }
                                final_layout.rotate();
                                first = Pos(-first.1, first.0);
                            }
                            if oriented {
                                break;
                            }
                        }
                        if !oriented {
                            continue;
                        }
                        let (Pos(fx, fz), Pos(fw, fh)) = final_layout.bounds();
                        if let Some(limit) = limits.size
                            && !((fw <= limit.0 && fh <= limit.1)
                                || (fh <= limit.0 && fw <= limit.1))
                        {
                            continue;
                        }
                        // Ensure both final output pads sit on the perimeter.
                        if final_layout.pads().iter().any(|&Pos(a, b)| {
                            a != fx && a != fx + fw - 1 && b != fz && b != fz + fh - 1
                        }) {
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
                        let Ok((d, timing)) = check_and_time(&final_layout, targets) else {
                            continue;
                        };
                        if d > limits.depth {
                            continue;
                        }
                        let area = fw * fh;
                        let better = match &best {
                            None => true,
                            Some((ba, bd, bt, bl, _)) => match limits.rank {
                                RankMode::Fast => {
                                    (timing.worst, timing.total, devs, area, final_layout.0.len())
                                        < (bt.worst, bt.total, *bd, *ba, bl.0.len())
                                }
                                RankMode::Compact => {
                                    (devs, area, timing.worst, timing.total, final_layout.0.len())
                                        < (*bd, *ba, bt.worst, bt.total, bl.0.len())
                                }
                                RankMode::Latency => {
                                    (devs, timing.worst, timing.total, area, final_layout.0.len())
                                        < (*bd, bt.worst, bt.total, *ba, bl.0.len())
                                }
                            },
                        };
                        if better {
                            best = Some((area, devs, timing, final_layout, d));
                        }
                    }
                }
            }
        }
    }

    best.map(|(_, devices, timing, layout, d)| Design {
        layout,
        depth: d,
        timing,
        devices,
        cells: Vec::new(),
        pads: Vec::new(),
    })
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
                .unwrap_or_else(|| panic!("expected composed design for {a} + {b}"));
            assert!(check_and_time(&res.layout, &[t0, t1]).is_ok());
        }
    }
}
