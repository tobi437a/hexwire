mod dag;
mod modes;
pub mod optimize;
pub(crate) mod rom;
use crate::{
    design::{Constraints, Design, RankMode},
    grid::Grid,
    layout::{Footprint, Layout, Pos},
    settled::rank_layout,
};

fn finish(layout: Layout, targets: &[Vec<u8>], limits: Constraints) -> Result<Design, String> {
    // Full ROMs expose both pads on the roof. Their inputs are on
    // opposite edges. Flow designs must also expose the eastern face.
    if limits.flow && !crate::compose::ports_valid(&layout, true) {
        return Err("expanded layout has inaccessible ports".into());
    }
    let devices = layout.devices();
    let Pos(w, h, l) = Grid::new(&layout)?.size;
    if devices > limits.budget
        || h > limits.height.unwrap_or(2)
        || limits.size.is_some_and(|Footprint(x, z)| w > x || l > z)
    {
        return Err(format!(
            "expanded layout needs {w} x {h} x {l} and {devices} devices"
        ));
    }
    let (depth, timing) = rank_layout(&layout, targets, limits.rank == RankMode::GlitchFree)?;
    if depth > limits.depth {
        return Err(format!("expanded layout needs depth {depth}"));
    }
    Ok(Design {
        layout,
        devices,
        depth,
        timing,
        cells: vec![],
        pads: vec![],
    })
}

pub fn lookup(targets: &[Vec<u8>], limits: Constraints) -> Result<Design, String> {
    if !targets.iter().all(|t| t.len() == 256) || limits.flow {
        return Err("ROM needs 256-row targets without --flow or tiling".into());
    }
    for (signal, maps) in dag::projections(targets) {
        if let Some((board, input)) = address(signal, limits)
            && let Ok(d) = finish(rom::remap(board, input, &maps), targets, limits)
        {
            return Ok(d);
        }
    }
    finish(rom::build(targets, limits.inputs), targets, limits)
}

pub fn fallback(
    targets: &[Vec<u8>],
    mut compact: Constraints,
    limits: Constraints,
) -> Result<Design, String> {
    if compact.tile.is_none()
        && (targets[0].len() != 1024
            || (compact.inputs == crate::design::InputMode::Wire && targets.len() == 1))
    {
        if limits.height.is_some() && compact.height.is_none() {
            compact.height = Some(crate::design::DEFAULT_HEIGHT);
        }
        let result = match targets[0].len() {
            256 => dag::route::<4>(targets, compact),
            512 => dag::route::<8>(targets, compact),
            1024 => dag::route::<16>(targets, compact),
            _ => None,
        };
        if let Some(design) = result {
            return Ok(design);
        }
    }
    if targets[0].len() > 256
        && targets.len() == 1
        && limits.height.is_some()
        && limits.inputs == crate::design::InputMode::Wire
        && limits.tile.is_none()
    {
        return finish(modes::build(&targets[0])?, targets, limits);
    }
    lookup(targets, limits)
}

fn address(signal: Vec<u8>, limits: Constraints) -> Option<(Layout, crate::layout::Block)> {
    use crate::{
        circuit::{A, B, Mode::Compare},
        layout::{Block::*, Dir::*},
    };
    for id in [A, B] {
        if signal
            .iter()
            .enumerate()
            .all(|(i, &v)| v as usize == if id == A { i / 16 } else { i % 16 })
        {
            let input = if limits.inputs == crate::design::InputMode::Wire {
                InputWire(id)
            } else {
                Source(id)
            };
            return Some((Layout::default(), input));
        }
    }
    // Bring a planar arithmetic result to the decoder's north edge.
    let mut board = crate::design::search(
        &[signal],
        Constraints {
            flow: true,
            inputs: limits.inputs,
            budget: 5,
            ..Default::default()
        },
    )
    .ok()?
    .layout;
    let Pos(x, h, z) = board.pads()[0];
    let z0 = board.bounds().0.2;
    for (p, b) in &mut board.0 {
        *p = p.offset(-12 - x, -h, 2 - z0);
        if *b == Pad {
            *b = Wire;
        }
    }
    let bend = z + 2 - z0;
    board.0.extend([
        (Pos(-11, 0, bend), Comparator(West, Compare)),
        (Pos(-10, 0, bend), Solid),
        (Pos(-10, 0, 0), Solid),
    ]);
    for k in 1..bend {
        board.0.push((Pos(-10, 0, k), Comparator(South, Compare)));
    }
    for k in -9..0 {
        board.0.push((Pos(k, 0, 0), Comparator(West, Compare)));
    }
    Some((board, Wire))
}
