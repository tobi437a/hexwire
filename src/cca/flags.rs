//! Expose the carry decisions separately through the ordinary design CLI.
use super::*;
use crate::{
    circuit::{Gate, INPUTS},
    design::{Cell, Constraints, Design, InputMode, Output},
    fabric::Placer,
    grid::Grid,
    settled::{rank_layout, time_network},
    stages::depth,
    tile::check_unchained,
};

// For G/K alone, let the general placer arrange the shared difference pair.
fn opposed(targets: &[Vec<u8>], limits: Constraints, generate_first: bool) -> Option<Design> {
    let mut placer = Placer::for_limits(targets, limits);
    placer.fuel_per_offer = 300_000;
    let sub = |rear, side| {
        Cell::Logic(Gate {
            rear,
            side,
            mode: Sub,
        })
    };
    let signals: Vec<_> = targets.iter().map(|t| Signal::<4>::pack(t)).collect();
    for read in [false, true] {
        if !read && limits.inputs == InputMode::Barrel {
            continue;
        }
        let mut cells = vec![sub(FULL, A)];
        let b = if read {
            cells.push(Cell::Read(B));
            INPUTS + 1
        } else {
            B
        };
        let g = INPUTS + cells.len();
        cells.extend([
            sub(b, INPUTS),
            sub(INPUTS, b),
            Cell::Boost(g),
            Cell::Boost(g + 1),
        ]);
        let mut pads = [g + 2, g + 3].map(|driver| Output {
            driver,
            merge: None,
            loss: 0,
        });
        if !generate_first {
            pads.reverse();
        }
        let d = depth(&cells);
        if cells.len() <= limits.budget && d <= limits.depth {
            placer.offer(&cells, &pads, d, time_network(&cells, &pads, &signals, d));
        }
    }
    placer.best
}

pub fn place_flags(targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
    let generate = specs::builtin("generate").ok()?;
    let cancel = specs::builtin("cancel").ok()?;
    let propagate = specs::builtin("propagate").ok()?;
    if let [first, second] = targets
        && ((first == &generate && second == &cancel) || (first == &cancel && second == &generate))
    {
        return opposed(targets, limits, first == &generate);
    }
    let position = targets.iter().position(|t| t == &propagate)?;
    let height = limits.height?;
    let mut board = Layout::default();
    let extra = targets.get(1 - position);
    if extra.is_some_and(|t| t != &generate && t != &cancel) {
        return None;
    }
    // Flip the two decks to put an optional G/K pad in the requested scan order.
    let h = if position == 0 { 1 } else { -1 };
    let upper = if extra.is_some_and(|t| t == &cancel) {
        -h
    } else {
        h
    };
    differences(0, &mut board, &Slice::synthesize().ok()?, upper, false);
    if limits.inputs == InputMode::Barrel {
        let mut readers = vec![];
        for (p, block) in &mut board.0 {
            if let InputWire(id) = *block {
                readers.extend([
                    (p.step(West), Comparator(West, Compare)),
                    (p.offset(-2, 0, 0), Source(id)),
                ]);
                *block = Solid;
            }
        }
        board.0.extend(readers);
    }
    // Both flags at zero leave the strength-15 rear untouched.
    for z in [0, 2] {
        board.0.extend([
            (Pos(5, 0, z), Wire),
            (Pos(6, 0, z), Repeater(West, 1)),
            (Pos(7, 0, z), Wire),
        ]);
    }
    board.0.extend([
        (Pos(6, 0, 1), Barrel(15)),
        (Pos(7, 0, 1), Comparator(West, Sub)),
        (Pos(8, 0, 1), Pad),
    ]);
    if let Some(t) = extra {
        let (z, dir, step) = if t == &generate {
            (2, North, 1)
        } else {
            (0, South, -1)
        };
        let out = z + 2 * step;
        board.0.extend([
            (Pos(5, h, z + step), Repeater(dir, 1)),
            (Pos(5, h, out), Solid),
            (Pos(6, h, out), Wire),
            (Pos(7, h, out), Repeater(West, 1)),
            (Pos(8, h, out), Pad),
        ]);
    }
    let Pos(w, h, l) = Grid::new(&board).ok()?.size;
    let devices = board.devices();
    if h > height || devices > limits.budget || limits.size.is_some_and(|s| w > s.0 || l > s.1) {
        return None;
    }
    if let Some(tile) = limits.tile {
        check_unchained(&board, tile).ok()?;
    }
    let (depth, timing) = rank_layout(
        &board,
        targets,
        limits.rank == crate::design::RankMode::GlitchFree,
    )
    .ok()?;
    (depth <= limits.depth).then_some(Design {
        layout: board,
        depth,
        timing,
        devices,
        cells: vec![],
        pads: vec![],
    })
}
