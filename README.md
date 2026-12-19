# Hexwire

Hexwire synthesizes planar and 3D analog redstone circuits for Minecraft Java Edition. Give it one or two truth tables over signal strengths `A`, `B`, and optional binary carry/borrow-in `C` (`0` or `15`). It searches for the logic, places and routes the blocks, simulates discrete game-tick latency, verifies all 256 or 512 input states, and exports an SVG plan and Java `.nbt` structure.

**`design` tries both planar and 3D layouts by default**, up to four blocks high including supports. Running both searches takes longer. Use `--2d` for the original planar search, `--3d` for the spatial search alone, or `--height H` to set its height limit. Vertical tiling uses the pitch as its default limit.

```sh
cargo run --release -- design min --inputs wire --flow --svg auto_wire_min.svg --nbt auto_wire_min.nbt
cargo run --release -- design full-sum full-carry --glitch-free --nbt low_stack_full_adder.nbt
cargo run --release -- cca --slices 4 --svg cca4.svg --nbt cca4.nbt
cargo run --release -- design max --compact --max 2 --svg stack_max.svg --nbt stack_max.nbt
cargo run --release -- design abs --inputs wire --max 4 --svg wire_abs.svg --nbt wire_abs.nbt
cargo run --release -- design sat-add --inputs wire --flow --svg auto_wire_sat_add.svg --nbt auto_wire_sat_add.nbt
cargo run --release -- design full-sum full-carry --inputs wire --flow --svg flow_full_adder.svg --nbt flow_full_adder.nbt
cargo run --release -- design full-sum full-carry --inputs wire --tile y:4 --slices 2 --svg tile_full_adder.svg --nbt tiled2_full_adder.nbt
```

**3D placement** can use top slabs for one-way dust steps. Add `--torches` to try standing redstone torches. The [A ≤ B circuit](examples/torch_le.svg) uses one subtract comparator and one torch in 3 × 4 × 2 blocks. The [four-step attenuator](examples/slab_loss4.svg) fits a 3 × 1 floor and stands six blocks tall including supports. [Commands and limits](docs/guide.md#3d-layouts)

**[Glitch-aware ranking](docs/glitches.md)** reduced transitions with extra output changes from 1,326 to 955 out of 2,016 on the [3D full adder](examples/low_stack_full_adder.nbt). One extra comparator fits in the same 11 × 3 × 9 space. Peak delay stayed at 20 game ticks and mean delay rose from 14.047 to 14.274. `--glitch-free` ranks candidates and reports remaining glitches. Keep sampling after settling.

**Four-digit addition** now peaks at **18 game ticks** with [carry-cancel](examples/cca4.nbt), down from 46 for [ripple](examples/tiled4_full_adder.nbt) on the same 2,016 transitions. The carry-cancel build uses 110 devices versus 92 and fits on a 16 × 7 floor versus 10 × 12. [Wiring and measurements](docs/cca.md)

![Four layers of the 3 × 4 × 1 maximum circuit, including supports](examples/stack_max.svg)

The stacked maximum above uses three floor cells instead of five, with identical delay and a larger bounding volume (12 vs 10). All 7,475,328 stress readings from [17 mechanics tests](verification/README.md#3d-signal-traces) matched vanilla Java 26.4.1.

## Measured in Minecraft (Java 26.4.1)

Outputs sit on the perimeter unless `--internal-flag` is enabled. Barrel builds use one barrel per input. Wire builds (`--inputs wire`) expose strongly powered perimeter input stones (`-2` game ticks subtracted for the external testbench comparator). Every build below passed 512 standard trials and 2,016 stress trials with `0` errors.

| Build | Interface | Footprint | Devices | Mean ticks | Peak |
| --- | --- | ---: | ---: | ---: | ---: |
| [Larger input](examples/max.nbt) | Barrel | 5 × 1 | 2 | 1.840 | 2 |
| [Smaller input](examples/min.nbt) | Barrel | 4 × 4 | 4 | 3.777 | 6 |
| [Absolute difference (`--2d`)](examples/abs.nbt) | Barrel | 5 × 5 | 5 | 3.672 | 4 |
| [Stacked absolute difference](examples/stack_abs.nbt) | Barrel | 4 × 4 | 5 | 3.672 | 4 |
| [Stacked absolute difference](examples/wire_abs.nbt) | Wire | 4 × 3 | 4 | 2.484 | 4 |
| [Stacked full carry-out](examples/wire_full_carry.nbt) | 3-in wire | 5 × 4 | 7 | 3.391 | 8 |
| [Stacked full borrow-out](examples/wire_full_borrow.nbt) | 3-in wire | 8 × 2 | 6 | 2.957 | 6 |
| [Two-number sorter](examples/sort.nbt) | Barrel | 5 × 4 | 5 | 3.918 | 6 |
| [Capped sum](examples/auto_sat_add.nbt) | Barrel | 5 × 4 | 5 | 4.340 | 8 |
| [Capped sum & excess](examples/split_add.nbt) | Barrel | 6 × 4 | 6 | 5.617 | 8 |
| [Stacked half subtractor](examples/wire_subtractor.nbt) | Wire, internal borrow | 4 × 6 | 6 | 5.293 | 6 |
| [Hex half subtractor](examples/shallow_subtractor.nbt) | Barrel | 7 × 4 | 8 | 5.113 | 8 |
| [Hex half adder (`--2d`)](examples/adder.nbt) | Barrel | 6 × 6 | 11 | 7.781 | 10 |
| [Hex half adder (default)](examples/spatial_adder.nbt) | Barrel | 6 × 7 | 9 | 6.945 | 10 |
| [Hex half adder (`--2d --fast`)](examples/fast_adder.nbt) | Barrel | 6 × 6 | 12 | 7.457 | 10 |
| [Hex full borrow-out](examples/full_borrow.nbt) | 3-in barrel | 4 × 5 | 7 | 2.590 | 8 |
| [Stacked full carry-out](examples/auto_full_carry.nbt) | 3-in barrel | 5 × 5 | 8 | 3.734 | 10 |
| [Hex full subtractor (`--2d`)](examples/full_subtractor.nbt) | 3-in barrel | 13 × 8 | 19 | 11.039 | 16 |
| [Stacked full subtractor (default)](examples/stack_full_subtractor.nbt) | 3-in barrel | 11 × 8 | 18 | 9.453 | 16 |
| [Wire full subtractor (`--flow`)](examples/wire_full_subtractor.nbt) | 3-in wire W→E | 8 × 11 | 19 | 12.102 | 16 |
| [Hex full adder (`--2d`)](examples/full_adder.nbt) | 3-in barrel | 13 × 11 | 23 | 15.609 | 20 |
| [Stacked full adder (default)](examples/stack_full_adder.nbt) | 3-in barrel | 11 × 9 | 20 | 14.320 | 20 |
| [Wire full adder (default)](examples/wire_full_adder.nbt) | 3-in wire | 10 × 10 | 19 | 13.504 | 20 |
| [Flow full adder (`--flow`)](examples/flow_full_adder.nbt) | 3-in wire W→E | 10 × 12 | 21 | 13.211 | 18 |
| [Tileable carry (`--tile z:3`)](examples/tile_carry.nbt) | Wire W→E, `z:3` | 6 × 2 | 3 | 2.320 | 6 |
| [Stackable half adder (`--tile y:3`)](examples/tile_half_adder.nbt) | Wire W→E, `y:3` | 5 × 7 | 9 | 6.324 | 8 |
| [Stackable full adder (`--tile y:4`)](examples/tile_full_adder.nbt) | 3-in wire, `y:4` | 10 × 12 | 23 | 13.262 | 18 |
| [Stackable full subtractor (`--tile y:5`)](examples/tile_full_subtractor.nbt) | 3-in wire, `y:5` | 8 × 11 | 20 | 12.117 | 16 |
| [Capped sum (`--flow`)](examples/auto_wire_sat_add.nbt) | Wire W→E | 3 × 6 | 3 | 3.125 | 6 |
| [Capped sum & excess](examples/wire_split_add.nbt) | Wire | 5 × 4 | 4 | 3.691 | 6 |
| [Carry (`--flow`)](examples/auto_wire_carry.nbt) | Wire W→E | 3 × 4 | 3 | 2.320 | 6 |
| [Smaller input (`--flow`)](examples/auto_wire_min.nbt) | Wire W→E | 4 × 3 | 2 | 1.973 | 4 |
| [Two-number sorter](examples/auto_wire_sort.nbt) | Wire | 6 × 3 | 4 | 2.113 | 4 |

The 3D placer also handles flat wins, two-stage carry/borrow composition, and fixed-pitch tiling (`--tile z:P|y:P`, `--slices N`): [spatial half adder](examples/spatial_adder.svg) cuts 2 devices and 0.836 ticks in 6 extra floor cells, [wire/flow full adders](examples/flow_full_adder.svg) remove the interior `C` barrel and cut peak delay from 20 to 18 ticks, and [stackable full adders](examples/tile_full_adder.svg) stack at a 4-block vertical pitch (`--tile y:4`) with `A`/`B` on West, `Sum` on East, `Cout` driving the next slice's `Cin`, and zero cross-slice interference (verified as 2-slice multi-digit arrays in Java 26.4.1).

[Usage and CLI flags](docs/guide.md) · [Benchmarks and verification](verification/README.md)
