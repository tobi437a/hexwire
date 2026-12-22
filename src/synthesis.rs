mod bitwise;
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

/// Builds this large only come from the table generators.
pub fn is_table(d: &Design) -> bool {
    d.devices > 200
}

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

// The default pass gives up early to stay responsive. Spend more effort
// before settling for thousands of devices, starting with exact routing.
fn rescue(targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
    let patient = Constraints {
        effort: 4,
        ..limits
    };
    let torches: &[bool] = if limits.torches {
        &[true, false]
    } else {
        &[false]
    };
    let mut found: Vec<Design> = torches
        .iter()
        .filter_map(|&torches| {
            crate::design::search(targets, Constraints { torches, ..patient }).ok()
        })
        .collect();
    if found.is_empty() {
        found.extend(with_flag(targets, patient));
    }
    if found.is_empty() {
        let circuit = match targets {
            [t] if t.len() == 256 => {
                let spec = t.as_slice().try_into().unwrap();
                crate::search::beam::solve(spec, crate::search::beam::MAX.min(limits.budget))
            }
            _ => None,
        };
        found.extend(
            circuit
                .as_ref()
                .and_then(|c| dag::route_circuit(c, targets, limits)),
        );
        if found.is_empty() {
            found.extend(match targets[0].len() {
                256 => dag::weave::<4>(targets, circuit.as_ref(), limits),
                _ => dag::weave::<8>(targets, circuit.as_ref(), limits),
            });
        }
    }
    found
        .into_iter()
        .min_by_key(|d| d.physical_score(limits.rank))
}

fn bits(targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
    let [target] = targets else { return None };
    if limits.tile.is_some() {
        return None;
    }
    let mut best: Option<Design> = None;
    for layout in bitwise::build(target, limits.inputs) {
        let Ok(mut d) = finish(layout, targets, limits) else {
            continue;
        };
        let _ =
            crate::physical::rewrite::shrink(&mut d, targets, limits, |_, _| true, |_, _| Ok(()));
        debug_assert!(crate::compose::ports_valid(&d.layout, true));
        let score = |d: &Design| d.physical_score(limits.rank);
        if best.as_ref().is_none_or(|b| score(&d) < score(b)) {
            best = Some(d);
        }
    }
    best
}

// A carry can split a wrapped result into two easy halves even when the
// builder only asked for the result. Build the pair, then cover its pad.
fn with_flag(targets: &[Vec<u8>], limits: Constraints) -> Option<Design> {
    use crate::layout::Block::{Pad, Wire};
    let [value] = targets else { return None };
    if value.len() != 256 {
        return None;
    }
    let mut best: Option<Design> = None;
    for flag in ["carry", "borrow"] {
        let flag = crate::specs::builtin(flag).unwrap().to_vec();
        let pair = [value.clone(), flag];
        // Both halves should at least be simpler than the whole table.
        let Ok(mut d) = crate::design::search(&pair, limits) else {
            continue;
        };
        let pads = d.layout.pads();
        for (p, b) in &mut d.layout.0 {
            if *b == Pad && *p == pads[1] {
                *b = Wire;
            }
        }
        let Ok((depth, timing)) = rank_layout(&d.layout, targets, true) else {
            continue;
        };
        (d.depth, d.timing) = (depth, timing);
        d.cells.clear();
        d.pads.clear();
        // Drop devices that only served the hidden flag.
        let _ =
            crate::physical::rewrite::shrink(&mut d, targets, limits, |_, _| true, |_, _| Ok(()));
        if best
            .as_ref()
            .is_none_or(|b| d.physical_score(limits.rank) < b.physical_score(limits.rank))
        {
            best = Some(d);
        }
    }
    best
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
        if targets[0].len() < 1024
            && limits.height.is_some()
            && let Some(design) = rescue(targets, compact)
        {
            return Ok(design);
        }
    }
    if let Some(design) = bits(targets, limits) {
        return Ok(design);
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

#[test]
fn reasonable_requests_never_fall_back_to_a_table() {
    use crate::{design::InputMode, specs::builtin};
    let table = |n: &str| builtin(n).unwrap().to_vec();
    let options = optimize::Options::default();
    for (names, torches, most) in [
        (&["wrap", "carry"][..], false, 8),
        (&["wrap", "carry"], true, 8),
        (&["wrap"], false, 7),
    ] {
        let targets: Vec<_> = names.iter().map(|n| table(n)).collect();
        let limits = Constraints {
            inputs: InputMode::Wire,
            torches,
            ..Default::default()
        };
        let expanded = Constraints {
            budget: usize::MAX,
            depth: usize::MAX,
            height: Some(48),
            ..limits
        };
        let d = options.build(&targets, limits, expanded).unwrap();
        assert!(d.devices <= most && !is_table(&d), "{names:?}");
        let (depth, timing) = rank_layout(&d.layout, &targets, false).unwrap();
        assert_eq!(depth, d.depth);
        assert_eq!(timing.worst, d.timing.worst);
    }
}
