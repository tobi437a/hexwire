//! Finish the value and carry outputs and preserve the requested pad order.
use super::*;

pub(super) struct Ports {
    first_flag: Pos,
    value: Pos,
    flag: Pos,
    cin: Pos,
    has_reader: bool,
    isolated: bool,
    invert: bool,
}

impl Ports {
    pub(super) fn orientations(&self, board: &Layout) -> Vec<(Layout, [Pos; 4])> {
        symmetries(board, [self.first_flag, self.value, self.flag, self.cin])
    }

    pub(super) fn invert(&self) -> bool {
        self.invert
    }
    pub(super) fn can_merge(&self) -> bool {
        !self.has_reader || self.isolated
    }
}

fn flow_candidates(
    board_with_o2: Layout,
    ports: &Ports,
    limits: Constraints,
    flag_index: usize,
) -> Vec<Layout> {
    let mut built = Vec::new();
    for (cur, [c_p1_o2, c_o1, c_o2, c_q2_c]) in ports.orientations(&board_with_o2) {
        let result = route_west(&cur, c_q2_c, limits);
        if let Some((cur_abc, bx, east2)) = result {
            let flow_o1_opts: Vec<(Pos, Layout)> = if !ports.invert && c_o1.0 == east2 {
                vec![(c_o1, cur_abc)]
            } else {
                route_analog_pad(
                    &cur_abc,
                    c_o1,
                    limits.height,
                    Some((bx, east2)),
                    ports.invert,
                    |p| p.0 == east2,
                )
            };
            for (fo1, cur1) in flow_o1_opts {
                let mut flow_o2_opts: Vec<(Pos, Layout)> = Vec::new();
                if c_o2.0 == east2
                    && ports.can_merge()
                    && if flag_index == 0 {
                        c_o2.1 <= fo1.1
                    } else {
                        c_o2.1 >= fo1.1
                    }
                {
                    flow_o2_opts.push((c_o2, cur1));
                } else if !ports.isolated {
                    flow_o2_opts.extend(attach_east_flag_or_pad(
                        &cur1,
                        c_o2,
                        fo1.1,
                        flag_index == 0,
                        east2,
                        bx,
                        limits.height,
                    ));
                }
                for (fo2, fcur) in flow_o2_opts {
                    let want_first = if flag_index == 0 { fo2 } else { fo1 };
                    if let Some(bridge) =
                        route_flag_bridge(&fcur, c_p1_o2, fo2, limits.height, Some((bx, east2)))
                    {
                        let mut done = fcur;
                        done.0.extend(bridge);
                        let mut wf = want_first;
                        if done.pads()[0] != wf {
                            done.flip_z();
                            wf = wf.flip_z();
                        }
                        if done.pads()[0] == wf {
                            built.push(done);
                        }
                    }
                }
            }
        }
    }
    built
}

fn route_west(cur: &Layout, c_q2_c: Pos, limits: Constraints) -> Option<(Layout, i32, i32)> {
    let (Pos(bx, _, _), Pos(bw, _, _)) = cur.bounds();
    let east_x = bx + bw - 1;
    // Align A and B onto `bx` (either already there, or via 1-2 comparators).
    let ab_list: Vec<(Pos, Block)> = cur
        .0
        .iter()
        .copied()
        .filter(|&(_, b)| matches!(b, Source(A | B) | InputWire(A | B)))
        .collect();
    let mut aligned_cur = Some(cur.clone());
    for (ip, ib) in ab_list {
        if ip.0 != bx {
            aligned_cur =
                aligned_cur.and_then(|l| align_input_to_west(&l, ip, ib, bx, limits.height));
        }
    }
    if bw < 2 {
        return None;
    }
    let cur_ab = aligned_cur?;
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
    let cur_abc = with_c?;
    let (Pos(bx2, _, _), Pos(bw2, _, _)) = cur_abc.bounds();
    let east2 = bx2 + bw2 - 1;
    (bx2 == bx).then_some((cur_abc, bx, east2))
}

fn perimeter_candidates(
    board_with_o2: Layout,
    ports: &Ports,
    limits: Constraints,
    flag_index: usize,
) -> Vec<Layout> {
    let Ports {
        first_flag,
        value: final_o1,
        flag: final_o2,
        cin: q2_c,
        ..
    } = *ports;
    let Some(bridge) = route_flag_bridge(&board_with_o2, first_flag, final_o2, limits.height, None)
    else {
        return Vec::new();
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
        route_c_bus(&with_br, q2_c, limits.inputs, limits.height, None)
    } else {
        Some(with_br)
    }) else {
        return Vec::new();
    };
    // If O1 ended up strictly interior, extend it to the existing perimeter.
    let (Pos(cx, _, cz), Pos(cw, _, ch)) = with_c.bounds();
    let o1_interior = final_o1.0 != cx
        && final_o1.0 != cx + cw - 1
        && final_o1.2 != cz
        && final_o1.2 != cz + ch - 1;
    let o1_done: Vec<(Pos, Layout)> = if o1_interior {
        route_analog_pad(&with_c, final_o1, limits.height, None, false, |p| {
            p.0 == cx || p.0 == cx + cw - 1 || p.2 == cz || p.2 == cz + ch - 1
        })
    } else {
        vec![(final_o1, with_c)]
    };
    let mut out_cands = Vec::new();
    for (fo1, mut final_layout) in o1_done {
        let want_first = if flag_index == 0 { final_o2 } else { fo1 };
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
                    && limits.size.is_none_or(|limit| w <= limit.0 && l <= limit.1)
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
            out_cands.push(final_layout);
        }
    }
    out_cands
}

pub(super) struct Joined {
    pub board: Layout,
    pub first_flag: Pos,
    pub value: Pos,
    pub flag: Pos,
    pub cin: Pos,
    pub has_reader: bool,
}

impl Joined {
    pub(super) fn finish(
        self,
        complement_bus: bool,
        limits: Constraints,
        flag_index: usize,
        mut visit: impl FnMut(Layout),
    ) {
        let Self {
            board: combined,
            first_flag,
            value: q2_o1,
            flag: q2_o2,
            cin: q2_c,
            has_reader: q2_o2_has_reader,
        } = self;
        // Under `--flow`, defer output inversion into `route_analog_pad` so
        // inversion and routing to the East edge share the same comparator(s).
        let defer_o1_invert = limits.flow && complement_bus;
        let o1_variants: Vec<(Pos, Layout)> = if complement_bus && !defer_o1_invert {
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
            let mut o2_variants: Vec<(Pos, Layout, bool)> = Vec::new();
            if !q2_o2_has_reader || limits.flow {
                o2_variants.push((q2_o2, base_board.clone(), false));
            }
            if !limits.flow || q2_o2_has_reader || limits.tile.is_some() {
                for (new_o2, extra) in
                    attach_flag_or_pad(&base_board, q2_o2, limits.height, limits.tile.is_some())
                {
                    let mut l = base_board.clone();
                    if let Some(slot) = l.0.iter_mut().find(|(p, _)| *p == q2_o2) {
                        slot.1 = Wire;
                    }
                    l.0.extend(extra);
                    o2_variants.push((new_o2, l, true));
                }
            }

            for (final_o2, board_with_o2, o2_isolated) in o2_variants {
                let ports = Ports {
                    first_flag,
                    value: final_o1,
                    flag: final_o2,
                    cin: q2_c,
                    has_reader: q2_o2_has_reader,
                    isolated: o2_isolated,
                    invert: defer_o1_invert,
                };
                // Orientations to consider:
                // - Without `--flow`: route bridge once, then rotate to match pad order.
                // - With `--flow`: pre-orient so A, B are on West and O1, O2 on East,
                //   clamp bridges to `[west_x, east_x]`, and route `C` to West if needed.
                let candidates: Vec<Layout> = if let Some(tile) = limits.tile {
                    build_tiled_candidates(board_with_o2, &ports, flag_index, tile, limits.height)
                } else if limits.flow {
                    flow_candidates(board_with_o2, &ports, limits, flag_index)
                } else {
                    perimeter_candidates(board_with_o2, &ports, limits, flag_index)
                };
                for layout in candidates {
                    visit(layout);
                }
            }
        }
    }
}
