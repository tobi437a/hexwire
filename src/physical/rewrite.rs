//! Resynthesize small connected windows in place. The physical grid is the
//! source of truth, so this also works after composition discards the DAG.
use super::*;
use crate::{
    design::{Constraints, Design, RankMode},
    settled::{inputs_for, rank_layout},
};

// Try the four physical settings at each existing repeater. Changing
// one delay can mask or expose a pulse elsewhere, so recheck every pad.
pub fn tune(
    d: &mut Design,
    targets: &[Vec<u8>],
    rank: RankMode,
    mut permit: impl FnMut(&Layout) -> Result<bool, String>,
) -> Result<(), String> {
    if d.devices > 512 {
        return Ok(());
    }
    let score = |t| rank.score(t, d.devices, [0; 3]);
    d.timing = rank_layout(&d.layout, targets, true)?.1;
    for i in 0..d.layout.0.len() {
        if rank == RankMode::GlitchFree && d.timing.glitches.trials == 0 {
            break;
        }
        let Repeater(dir, mut best) = d.layout.0[i].1 else {
            continue;
        };
        for delay in 1..=4 {
            if delay == best {
                continue;
            }
            d.layout.0[i].1 = Repeater(dir, delay);
            if let Ok((_, t)) = rank_layout(&d.layout, targets, true)
                && score(t) < score(d.timing)
                && permit(&d.layout)?
            {
                best = delay;
                d.timing = t;
            }
        }
        d.layout.0[i].1 = Repeater(dir, best);
    }
    Ok(())
}

const WIDTH: usize = 5;
type Patch = Vec<(usize, Block)>;

// Explicit layout slots are a prefix of Grid::cells, before implicit floors.
// Keep the slots stable throughout a pass, including after a splice.
fn windows(net: &Compiled) -> Vec<Vec<usize>> {
    let mut parents = vec![vec![]; net.grid.cells.len()];
    let mut wire = vec![None; parents.len()];
    let mut active = vec![false; parents.len()];
    for d in &net.devices {
        active[d.id] = true;
    }
    for w in &net.dust {
        wire[w.id] = Some(w);
    }
    for d in &net.devices {
        for i in d.inputs() {
            if let Some(w) = wire[i] {
                parents[d.id].extend(w.paths.iter().map(|p| p.0).filter(|&j| active[j]));
            } else if active[i] {
                parents[d.id].push(i);
            }
        }
    }
    net.levels
        .iter()
        .rev()
        .flatten()
        .map(|&j| {
            let mut ids = vec![net.devices[j].id];
            let mut i = 0;
            while i < ids.len() && ids.len() < WIDTH {
                for &k in &parents[ids[i]] {
                    if !ids.contains(&k) {
                        ids.push(k);
                        if ids.len() == WIDTH {
                            break;
                        }
                    }
                }
                i += 1;
            }
            ids
        })
        .collect()
}

// Search both passive routes and shorter active networks. In particular
// retaining a different last diode can make a multi-device bypass possible
// even when neither of the corresponding single substitutions works.
fn choices(board: &Layout, ids: &[usize]) -> Vec<Patch> {
    let mut out = vec![];
    for n in (1..=ids.len()).rev() {
        for passive in [Solid, Wire] {
            let patch: Patch = ids[..n].iter().map(|&i| (i, passive)).collect();
            out.push(patch.clone());
            if n < 2 {
                continue;
            }
            for end in [0, n - 1] {
                let i = ids[end];
                let (Comparator(d, _) | Repeater(d, _)) = board.0[i].1 else {
                    continue;
                };
                for b in [
                    Comparator(d, Mode::Sub),
                    Comparator(d, Mode::Compare),
                    Repeater(d, 1),
                ] {
                    let mut alt = patch.clone();
                    alt[end].1 = b;
                    out.push(alt);
                }
            }
        }
    }
    out
}

// Rebuilding a large ROM after every edit would be quadratic. Pack
// repeated buffer substitutions into one verified transaction.
fn runs(net: &Compiled) -> Vec<Patch> {
    let mut patches = vec![vec![], vec![]];
    for d in &net.devices {
        let (p, Comparator(dir, Mode::Compare)) = net.grid.cells[d.id] else {
            continue;
        };
        if d.side.is_empty()
            && matches!(net.grid.at(p.step(dir)), Some(Comparator(f, _)) if f == dir)
            && matches!(net.grid.at(p.step(dir.opposite())), Some(Comparator(f, _)) if f == dir)
        {
            patches[(p.0 + p.2).rem_euclid(2) as usize].push((d.id, Solid));
        }
    }
    patches.retain(|p| !p.is_empty());
    patches
}

struct Snapshot<const W: usize> {
    net: Compiled,
    values: Vec<Signal<W>>,
}

impl<const W: usize> Snapshot<W> {
    fn new(layout: &Layout, pads: usize) -> Result<Self, String> {
        let net = Compiled::build(layout, pads)?;
        let values = net.settled(&inputs_for::<W>());
        Ok(Self { net, values })
    }

    fn splice(
        &self,
        base: &Design,
        targets: &[Vec<u8>],
        limits: Constraints,
        patch: &[(usize, Block)],
        permit: &impl Fn(&Grid, &Grid) -> bool,
    ) -> Option<(Self, Design)> {
        let mut layout = base.layout.clone();
        let mut inside = vec![false; layout.0.len()];
        for &(i, b) in patch {
            layout.0[i].1 = b;
            inside[i] = true;
        }
        let next = Self::new(&layout, targets.len()).ok()?;
        let depth = next.net.levels.len();
        let devices = next.net.devices.len();
        if devices >= base.devices
            || depth > limits.depth.max(base.depth)
            || next.net.grid.size != self.net.grid.size
            || !permit(&self.net.grid, &next.net.grid)
        {
            return None;
        }
        // Every external consumer and pad must keep its entire truth
        // vector, including fanout crossing a dust junction. This checks
        // all reachable boundary tuples, not just the timing sample.
        if self
            .net
            .devices
            .iter()
            .map(|d| d.id)
            .filter(|&i| !inside[i])
            .chain(self.net.pads.iter().copied())
            .any(|i| self.values[i] != next.values[i])
        {
            return None;
        }
        let timing = rank_layout(&layout, targets, true).ok()?.1;
        if limits.rank.score(timing, devices, [0; 3])
            >= limits.rank.score(base.timing, base.devices, [0; 3])
        {
            return None;
        }
        Some((
            next,
            Design {
                layout,
                depth,
                timing,
                devices,
                cells: vec![],
                pads: vec![],
            },
        ))
    }
}

fn reduce<const W: usize>(
    d: &mut Design,
    targets: &[Vec<u8>],
    limits: Constraints,
    permit: impl Fn(&Grid, &Grid) -> bool,
    mut accepted: impl FnMut(&Design, usize) -> Result<(), String>,
) -> Result<usize, String> {
    let mut state = Snapshot::<W>::new(&d.layout, targets.len())?;
    let mut changes = 0;
    loop {
        let before = changes;
        if d.devices > 512 {
            for patch in runs(&state.net) {
                if let Some((new, candidate)) = state.splice(d, targets, limits, &patch, &permit) {
                    state = new;
                    *d = candidate;
                    changes += 1;
                    accepted(d, changes)?;
                    break;
                }
            }
        } else {
            // Re-extract overlapping windows on the next pass.
            let mut used = vec![false; d.layout.0.len()];
            for ids in windows(&state.net) {
                if ids.iter().any(|&i| used[i]) {
                    continue;
                }
                for patch in choices(&d.layout, &ids) {
                    if let Some((new, candidate)) =
                        state.splice(d, targets, limits, &patch, &permit)
                    {
                        for (i, _) in patch {
                            used[i] = true;
                        }
                        state = new;
                        *d = candidate;
                        changes += 1;
                        accepted(d, changes)?;
                        break;
                    }
                }
            }
        }
        if before == changes {
            return Ok(changes);
        }
    }
}

pub(crate) fn shrink(
    d: &mut Design,
    targets: &[Vec<u8>],
    limits: Constraints,
    permit: impl Fn(&Grid, &Grid) -> bool,
    accepted: impl FnMut(&Design, usize) -> Result<(), String>,
) -> Result<usize, String> {
    match targets[0].len() {
        256 => reduce::<4>(d, targets, limits, permit, accepted),
        512 => reduce::<8>(d, targets, limits, permit, accepted),
        1024 => reduce::<16>(d, targets, limits, permit, accepted),
        _ => Err("unsupported truth table length".into()),
    }
}

#[test]
fn shrink_connected_chains_to_a_fixed_point_with_two_pads() {
    use crate::{layout::Dir::West, search::table, settled::rank_layout};
    let targets = [table(|a, _| a).to_vec(), table(|_, b| b).to_vec()];
    let mut layout = Layout::default();
    for (input, z) in [(A, 0), (B, 3)] {
        layout.0.push((Pos(0, 0, z), Source(input)));
        for x in 1..=7 {
            layout
                .0
                .push((Pos(x, 0, z), Comparator(West, Mode::Compare)));
        }
        layout.0.push((Pos(8, 0, z), Pad));
    }
    let (depth, timing) = rank_layout(&layout, &targets, true).unwrap();
    let mut d = Design {
        devices: layout.devices(),
        layout,
        depth,
        timing,
        cells: vec![],
        pads: vec![],
    };
    let before = d.layout.pads();
    let state = Snapshot::<4>::new(&d.layout, 2).unwrap();
    assert_eq!(windows(&state.net)[0].len(), WIDTH);
    let limits = Constraints::default();
    // Both pads must still work even if only one chain is edited.
    assert!(
        state
            .splice(&d, &targets, limits, &[(7, Solid), (6, Solid)], &|_, _| {
                true
            })
            .is_none()
    );
    assert!(shrink(&mut d, &targets, limits, |_, _| true, |_, _| Ok(())).unwrap() > 1);
    assert_eq!(d.layout.pads(), before);
    assert_eq!(d.devices, d.layout.devices());
    assert!(d.devices < 14 && d.depth < depth);
    assert_eq!(
        rank_layout(&d.layout, &targets, true).unwrap(),
        (d.depth, d.timing)
    );
    assert_eq!(
        shrink(&mut d, &targets, limits, |_, _| true, |_, _| Ok(())).unwrap(),
        0
    );
}
