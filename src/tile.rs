//! Tileable and stackable layout verification and multi-slice assembly.
//! Supports fixed-pitch horizontal tiling along +Z (`z:P`) and vertical
//! stacking along +Y (`y:P`), both for independent parallel ALU slices and
//! for carry/borrow-chained slices where `Cout` directly drives the next
//! slice's `Cin` port.
use crate::{
    circuit::{A, B, C},
    grid::{DIRS, Grid},
    layout::{Block::*, Dir, Layout, Pos},
    physical::{Compiled, check_slice_isolation},
    search::Signal,
    settled::inputs_for,
};
use std::{collections::HashMap, fmt};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TileAxis {
    /// Side-by-side horizontal tiling along +Z (pitch P blocks wide).
    Z,
    /// Vertical stacking along +Y (pitch P blocks tall, including supports).
    Y,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TileSpec {
    pub axis: TileAxis,
    pub pitch: i32,
}

impl TileSpec {
    pub fn parse(s: &str) -> Option<Self> {
        let (axis_str, pitch_str) = s.split_once(':')?;
        let axis = match axis_str {
            "z" | "Z" => TileAxis::Z,
            "y" | "Y" => TileAxis::Y,
            _ => return None,
        };
        let pitch: i32 = pitch_str.parse().ok()?;
        let min = match axis {
            TileAxis::Z => 1,
            TileAxis::Y => 2,
        };
        if !(min..=24).contains(&pitch) {
            return None;
        }
        Some(Self { axis, pitch })
    }

    pub fn delta(self) -> Pos {
        match self.axis {
            TileAxis::Z => Pos(0, 0, self.pitch),
            TileAxis::Y => Pos(0, self.pitch, 0),
        }
    }
}

impl fmt::Display for TileSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.axis {
            TileAxis::Z => write!(f, "z:{}", self.pitch),
            TileAxis::Y => write!(f, "y:{}", self.pitch),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CarryPort {
    pub cin: Pos,
    pub cout: Pos,
    pub rep: Pos,
    pub rep_dir: Dir,
}

fn shift(p: Pos, delta: Pos, k: i32) -> Pos {
    Pos(p.0 + k * delta.0, p.1 + k * delta.1, p.2 + k * delta.2)
}

/// Check that no two `InputWire` blocks collide vertically when driven by
/// external perimeter comparators (which require a support block underneath).
fn check_wire_driver_clearance(layout: &Layout) -> Result<(), String> {
    let wires: Vec<Pos> = layout
        .0
        .iter()
        .filter_map(|&(p, b)| matches!(b, InputWire(_)).then_some(p))
        .collect();
    for i in 0..wires.len() {
        for j in i + 1..wires.len() {
            let (a, b) = (wires[i], wires[j]);
            if a.0 == b.0 && a.2 == b.2 && a.1.abs_diff(b.1) <= 1 {
                return Err("stacked wire input drivers collide vertically".into());
            }
        }
    }
    Ok(())
}

/// Assemble `copies` tiled slices shifted by `tile.delta()` per slice.
/// Returns the combined `Layout` (with materialized supports) and an `owners`
/// map giving each block's slice index (`0..copies`).
pub fn assemble_slices(
    layout: &Layout,
    tile: TileSpec,
    copies: usize,
    carry: Option<CarryPort>,
) -> Result<(Layout, HashMap<Pos, usize>), String> {
    if copies == 0 {
        return Err("copies must be at least 1".into());
    }
    let single = Grid::new(layout)?;
    let delta = tile.delta();
    let mut cells = Vec::with_capacity(single.cells.len() * copies);
    let mut owners: HashMap<Pos, usize> = HashMap::with_capacity(single.cells.len() * copies);
    for k in 0..copies {
        for &(p, b) in &single.cells {
            if let Some(cp) = carry {
                // Interior Cout pad (and its gold support) is replaced by the
                // next slice's Cin smooth stone (and its support).
                if k + 1 < copies && (p == cp.cout || p == cp.cout.below()) {
                    continue;
                }
            }
            let pk = shift(p, delta, k as i32);
            let block = match carry {
                Some(cp) if k > 0 && p == cp.cin => Conductor(cp.rep_dir),
                _ => b,
            };
            if owners.insert(pk, k).is_some() {
                return Err(format!("overlapping tiled blocks at {pk:?}"));
            }
            cells.push((pk, block));
        }
    }
    let combined = Layout(cells);
    let tiled_grid = Grid::new(&combined)?;
    // Every support was already materialized in `single`, so `Grid::new` must
    // not need to add any new blocks.
    if tiled_grid.cells.len() != combined.0.len() {
        return Err("tiled assembly unexpectedly required extra supports".into());
    }
    check_wire_driver_clearance(&combined)?;
    Ok((combined, owners))
}

/// Verify that an unchained slice tiles cleanly at `tile` with aligned
/// West->East bus ports and zero cross-slice interference.
pub fn check_unchained(layout: &Layout, tile: TileSpec) -> Result<(), String> {
    let single = Grid::new(layout)?;
    match tile.axis {
        TileAxis::Z => {
            if single.size.2 > tile.pitch {
                return Err("slice exceeds horizontal tile pitch".into());
            }
        }
        TileAxis::Y => {
            if single.size.1 > tile.pitch {
                return Err("slice exceeds vertical tile pitch".into());
            }
        }
    }
    let (Pos(x0, _, _), Pos(w, _, _)) = layout.bounds();
    if w < 2 {
        return Err("tiled flow slice must be at least 2 blocks wide".into());
    }
    let east_x = x0 + w - 1;
    for &(p, b) in &layout.0 {
        if matches!(b, Source(A | B | C) | InputWire(A | B | C)) && p.0 != x0 {
            return Err("tiled inputs must sit on the West face".into());
        }
        if b == Pad && p.0 != east_x {
            return Err("tiled outputs must sit on the East face".into());
        }
    }
    let copies = if tile.pitch == 1 { 3 } else { 2 };
    let (combined, owner_map) = assemble_slices(layout, tile, copies, None)?;
    let tiled = Grid::new(&combined)?;
    let owners: Vec<usize> = tiled.cells.iter().map(|&(p, _)| owner_map[&p]).collect();
    check_slice_isolation(&single, &tiled, &owners, tile.delta(), None)
}

/// Inspect a carry-chained 3-input slice and locate its aligned `(Cin, Cout, Repeater)`.
pub fn detect_carry_port(
    layout: &Layout,
    tile: TileSpec,
    flag_index: usize,
) -> Result<CarryPort, String> {
    let single = Grid::new(layout)?;
    let pads = layout.pads();
    if pads.len() != 2 || flag_index > 1 {
        return Err("carry-chained tiling expects two output pads".into());
    }
    let cout = pads[flag_index];
    let val_pad = pads[1 - flag_index];
    let cin_list: Vec<Pos> = layout
        .0
        .iter()
        .filter_map(|&(p, b)| (b == InputWire(C)).then_some(p))
        .collect();
    if cin_list.len() != 1 {
        return Err("carry-chained tiling requires a single wire C input".into());
    }
    let cin = cin_list[0];
    let delta = tile.delta();
    if cout != shift(cin, delta, 1) {
        return Err("Cout pad is not aligned onto next slice's Cin port".into());
    }
    let (Pos(x0, _, z0), Pos(w, _, l)) = layout.bounds();
    if w < 2 {
        return Err("tiled flow slice must be at least 2 blocks wide".into());
    }
    let east_x = x0 + w - 1;
    let on_perim = |p: Pos| p.0 == x0 || p.0 == east_x || p.2 == z0 || p.2 == z0 + l - 1;
    if !on_perim(cin) {
        return Err("Cin port must sit on the perimeter".into());
    }
    if val_pad.0 != east_x {
        return Err("value output pad must sit on the East face".into());
    }
    for &(p, b) in &layout.0 {
        if matches!(b, InputWire(A | B)) && p.0 != x0 {
            return Err("A and B inputs must sit on the West face".into());
        }
    }
    // `cout` must be driven exclusively by one Repeater pointing directly into it
    // so replacing `cout` with the next slice's `Conductor` strongly powers Cin cleanly.
    let mut rep = None;
    for d in DIRS {
        let q = cout.step(d);
        if let Some(Repeater(f)) = single.at(q)
            && f == d
        {
            if rep.is_some() {
                return Err("Cout must be driven by a single repeater".into());
            }
            rep = Some((q, d));
        }
    }
    let (rep, rep_dir) = rep.ok_or("Cout must be driven directly by a repeater")?;
    // Ensure no other dust or driver touches `cout`.
    for q in DIRS
        .map(|d| cout.step(d))
        .into_iter()
        .chain([cout.above(), cout.below()])
    {
        if q == rep || q == cout.below() {
            continue;
        }
        if single
            .at(q)
            .is_some_and(|b| b.dust() || matches!(b, Comparator(..) | Repeater(_) | Source(_)))
        {
            return Err("Cout pad has extra neighbor coupling".into());
        }
    }
    Ok(CarryPort {
        cin,
        cout,
        rep,
        rep_dir,
    })
}

/// Verify that a carry-chained 3-input 2-output slice tiles cleanly at `tile`:
/// 1. `A`/`B` on West face, `Sum`/`Diff` on East face, `Cout == Cin + delta` driven by a Repeater.
/// 2. Zero block overlap and zero spurious cross-slice interference on a 2-slice stack.
/// 3. Full 512-state bit-parallel simulation of the 2-slice hardware confirms
///    slice 0's `Cout` drives slice 1's `Cin` to the exact 2-digit output.
pub fn check_chained(
    layout: &Layout,
    tile: TileSpec,
    flag_index: usize,
    targets: &[Vec<u8>],
) -> Result<CarryPort, String> {
    if targets.len() != 2 || targets[0].len() != 512 || targets[1].len() != 512 {
        return Err("carry-chained check requires two 512-row targets".into());
    }
    let cp = detect_carry_port(layout, tile, flag_index)?;
    let single = Grid::new(layout)?;
    let (two_slice, owner_map) = assemble_slices(layout, tile, 2, Some(cp))?;
    let tiled = Grid::new(&two_slice)?;
    let owners: Vec<usize> = tiled.cells.iter().map(|&(p, _)| owner_map[&p]).collect();
    check_slice_isolation(
        &single,
        &tiled,
        &owners,
        tile.delta(),
        Some((cp.rep, cp.cin)),
    )?;

    // End-to-end 512-state physical verification on the 2-slice chained hardware.
    let compiled = Compiled::build(&two_slice, 3)?;
    let settled = compiled.settled(&inputs_for::<8>());
    let val_tbl = &targets[1 - flag_index];
    let flag_tbl = &targets[flag_index];
    let mut s0_exp = vec![0u8; 512];
    let mut s1_exp = vec![0u8; 512];
    let mut c2_exp = vec![0u8; 512];
    for row in 0..512 {
        let ab = row % 256;
        let v0 = val_tbl[row];
        let c1 = flag_tbl[row];
        let row1 = if c1 > 0 { 256 + ab } else { ab };
        s0_exp[row] = v0;
        s1_exp[row] = val_tbl[row1];
        c2_exp[row] = flag_tbl[row1];
    }
    let val_pad0 = layout.pads()[1 - flag_index];
    let val_pad1 = shift(val_pad0, tile.delta(), 1);
    let cout_pad1 = shift(cp.cout, tile.delta(), 1);
    let check_pad = |pos: Pos, expected: &[u8], label: &str| -> Result<(), String> {
        let id = compiled
            .grid
            .id(pos)
            .ok_or_else(|| format!("missing {label} pad in 2-slice assembly"))?;
        if settled[id] != Signal::<8>::pack(expected) {
            return Err(format!("2-slice chained mismatch on {label}"));
        }
        Ok(())
    };
    check_pad(val_pad0, &s0_exp, "slice 0 value")?;
    check_pad(val_pad1, &s1_exp, "slice 1 value")?;
    check_pad(cout_pad1, &c2_exp, "slice 1 carry-out")?;
    Ok(cp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        circuit::{FULL, Mode::Compare},
        layout::Dir::*,
    };

    #[test]
    fn parses_tile_specs() {
        assert_eq!(
            TileSpec::parse("z:2"),
            Some(TileSpec {
                axis: TileAxis::Z,
                pitch: 2
            })
        );
        assert_eq!(
            TileSpec::parse("y:4"),
            Some(TileSpec {
                axis: TileAxis::Y,
                pitch: 4
            })
        );
        assert_eq!(TileSpec::parse("y:1"), None);
        assert_eq!(TileSpec::parse("z:0"), None);
        assert_eq!(TileSpec::parse("x:4"), None);
        assert_eq!(TileSpec::parse("z:25"), None);
    }

    #[test]
    fn rejects_adjacent_dust_and_arm_reshaping_across_z_slices() {
        // 1-wide buffer with a Pad at z=0: tiles at z:2 (air gap), fails at z:1 (adjacent Pads).
        let buf = Layout(vec![
            (Pos(0, 0, 0), InputWire(A)),
            (Pos(1, 0, 0), Comparator(West, Compare)),
            (Pos(2, 0, 0), Pad),
        ]);
        assert!(
            check_unchained(
                &buf,
                TileSpec {
                    axis: TileAxis::Z,
                    pitch: 2
                }
            )
            .is_ok()
        );
        assert!(
            check_unchained(
                &buf,
                TileSpec {
                    axis: TileAxis::Z,
                    pitch: 1
                }
            )
            .is_err()
        );
        // Vertical pitch y:2 stacks cleanly (floor at y=-1, components at y=0 -> height 2).
        assert!(
            check_unchained(
                &buf,
                TileSpec {
                    axis: TileAxis::Y,
                    pitch: 2
                }
            )
            .is_ok()
        );
    }

    #[test]
    fn rejects_redstone_block_leaking_downward_across_y_slices() {
        // Redstone block at y=0 directly above a Pad at y=2 would leak when stacked at y:3.
        let bad = Layout(vec![
            (Pos(0, 1, 0), InputWire(A)),
            (Pos(1, 1, 0), Comparator(West, Compare)),
            (Pos(2, 1, 0), Wire),
            (Pos(2, 0, 0), Source(FULL)),
            (Pos(2, 2, 0), Pad),
        ]);
        // Single-slice isn't even valid here because Pad can't sit on Wire, so build a valid 3-tall slice:
        let _ = bad;
        let leak = Layout(vec![
            (Pos(0, 1, 0), InputWire(A)),
            (Pos(1, 1, 0), Comparator(West, Compare)),
            (Pos(2, 1, 0), Conductor(West)),
            (Pos(2, 2, 0), Pad),
            (Pos(2, 0, 0), Source(FULL)),
        ]);
        // At y:3, slice 1's Source(FULL) at y=3 sits directly above slice 0's Pad at y=2!
        assert!(
            check_unchained(
                &leak,
                TileSpec {
                    axis: TileAxis::Y,
                    pitch: 3
                }
            )
            .is_err()
        );
        // At y:4, there is an air layer between y=2 and y=4, so it isolates cleanly.
        assert!(
            check_unchained(
                &leak,
                TileSpec {
                    axis: TileAxis::Y,
                    pitch: 4
                }
            )
            .is_ok()
        );
    }
}
