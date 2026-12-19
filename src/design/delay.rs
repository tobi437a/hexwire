//! Try matching the paths into a comparator or dust merge. Readers are
//! minimum-delay comparators, so they preserve intermediate analog levels.
use super::*;
use crate::circuit::{FULL, ONE};

fn buffered(base: &Design, only: Option<usize>, share: bool) -> (Vec<Cell>, Vec<Output>) {
    let mut cells = Vec::new();
    let mut ids: Vec<_> = (0..INPUTS).collect();
    let mut levels = vec![0; INPUTS];
    let mut pads = base.pads.clone();
    // Treat a merged output like an internal passive junction.
    for (i, cell) in base
        .cells
        .iter()
        .copied()
        .chain(
            base.pads
                .iter()
                .map(|p| Cell::Merge(p.driver, p.merge.unwrap_or(p.driver))),
        )
        .enumerate()
    {
        let (r, s, t) = cell.inputs();
        let level = levels[r]
            .max(s.map_or(0, |id| levels[id]))
            .max(t.map_or(0, |id| levels[id]));
        let mapped = cell.map_inputs(|src| {
            let mut id = ids[src];
            if !matches!(src, FULL | ONE | ZERO) && only.is_none_or(|j| i == j) {
                for _ in levels[src]..level {
                    let buffer = Cell::Read(id);
                    if share && let Some(j) = cells.iter().position(|&c| c == buffer) {
                        id = INPUTS + j;
                    } else {
                        id = INPUTS + cells.len();
                        cells.push(buffer);
                    }
                }
            }
            id
        });
        if i < base.cells.len() {
            if share
                && matches!(mapped, Cell::Read(_))
                && let Some(j) = cells.iter().position(|&c| c == mapped)
            {
                ids.push(INPUTS + j);
            } else {
                ids.push(INPUTS + cells.len());
                cells.push(mapped);
            }
            levels.push(level + usize::from(cell.is_device()));
        } else {
            let pad = &mut pads[i - base.cells.len()];
            let Cell::Merge(a, b) = mapped else {
                unreachable!()
            };
            pad.driver = a;
            pad.merge = pad.merge.map(|_| b);
        }
    }
    (cells, pads)
}

pub(super) fn balance(base: Design, targets: &[Vec<u8>], limits: Constraints) -> Design {
    if base.cells.is_empty() || base.devices >= limits.budget || base.timing.glitches.trials == 0 {
        return base;
    }
    let mut placer = Placer::for_limits(targets, limits);
    if let Some(space) = &mut placer.spatial {
        space.pass_scale = 4;
    }
    if limits.internal_flag {
        placer.interior = targets
            .iter()
            .position(|t| t.iter().all(|v| matches!(v, 0 | 15)));
    }
    let mut seen = Vec::new();
    // Try all joins together, then one at a time for tight device/area caps.
    for only in std::iter::once(None).chain((0..base.cells.len() + base.pads.len()).map(Some)) {
        for share in [true, false] {
            let (cells, pads) = buffered(&base, only, share);
            if cells == base.cells
                || cells.iter().filter(|c| c.is_device()).count() > limits.budget
                || seen.iter().any(|(c, p)| *c == cells && *p == pads)
            {
                continue;
            }
            // Delays only fill slack, so the longest chain is unchanged.
            placer.offer(&cells, &pads, base.depth, Timing::default());
            seen.push((cells, pads));
        }
    }
    match placer.best {
        Some(d) if better(&d, &base, limits.height.is_some(), limits.rank) => d,
        _ => base,
    }
}
