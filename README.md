# Hexwire

Hexwire synthesizes planar analog redstone circuits for Minecraft Java Edition. Give it one or two truth tables over signal strengths `A`, `B`, and optional binary carry/borrow-in `C` (`0` or `15`). It searches for the logic, places and routes the blocks, simulates discrete game-tick latency, verifies all 256 or 512 input states, and exports an SVG floor plan and Java `.nbt` structure.

```sh
cargo run --release -- design min max --svg sort.svg --nbt sort.nbt
cargo run --release -- design sat-add --inputs wire --flow --svg wire_sat_add.svg --nbt wire_sat_add.nbt
cargo run --release -- design full-sum full-carry --svg full_adder.svg --nbt full_adder.nbt
```

![Generated sorter floor plan with comparator directions and output pads](examples/sort.svg)

The [3D verification suite](verification/README.md#3d-signal-traces) covers eight hand-built stacks. All 3,193,344 signal readings in the stress run matched vanilla Java 26.4.1. Automated routing remains planar.

## Measured in Minecraft (Java 26.4.1)

Barrel builds use one barrel per input and place every output pad on the perimeter (except `--internal-flag`). Wire builds (`--inputs wire`) expose strongly powered perimeter input stones (`-2` game ticks subtracted for the external testbench comparator). Every build below passed 512 standard trials and 2,016 stress trials with `0` errors.

| Build | Interface | Footprint | Devices | Mean ticks | Peak |
| --- | --- | ---: | ---: | ---: | ---: |
| [Larger input](examples/max.nbt) | Barrel | 5 × 1 | 2 | 1.840 | 2 |
| [Smaller input](examples/min.nbt) | Barrel | 4 × 4 | 4 | 3.777 | 6 |
| [Absolute difference](examples/abs.nbt) | Barrel | 5 × 5 | 5 | 3.672 | 4 |
| [Two-number sorter](examples/sort.nbt) | Barrel | 5 × 4 | 5 | 3.918 | 6 |
| [Capped sum](examples/sat_add.nbt) | Barrel | 3 × 5 | 5 | 4.531 | 8 |
| [Capped sum & excess](examples/split_add.nbt) | Barrel | 6 × 4 | 6 | 5.617 | 8 |
| [Hex half subtractor](examples/shallow_subtractor.nbt) | Barrel | 7 × 4 | 8 | 5.113 | 8 |
| [Hex half adder](examples/adder.nbt) | Barrel | 6 × 6 | 11 | 7.781 | 10 |
| [Hex half adder (`--fast`)](examples/fast_adder.nbt) | Barrel | 6 × 6 | 12 | 7.457 | 10 |
| [Hex full borrow-out](examples/full_borrow.nbt) | 3-in barrel | 4 × 5 | 7 | 2.590 | 8 |
| [Hex full carry-out](examples/full_carry.nbt) | 3-in barrel | 5 × 5 | 8 | 3.801 | 12 |
| [Hex full subtractor](examples/full_subtractor.nbt) | 3-in barrel | 13 × 8 | 19 | 11.039 | 16 |
| [Hex full adder](examples/full_adder.nbt) | 3-in barrel | 13 × 11 | 23 | 15.609 | 20 |
| [Capped sum (`--flow`)](examples/wire_sat_add.nbt) | Wire W→E | 4 × 5 | 3 | 3.125 | 6 |
| [Capped sum & excess](examples/wire_split_add.nbt) | Wire | 5 × 4 | 4 | 3.691 | 6 |
| [Carry (`--flow`)](examples/wire_carry.nbt) | Wire W→E | 3 × 6 | 3 | 2.320 | 6 |
| [Smaller input (`--flow`)](examples/wire_min.nbt) | Wire W→E | 4 × 3 | 3 | 3.695 | 4 |

Tick-aware ranking cut barrel `min` from 4.688 to 3.777 ticks at 4 comparators, discovered a 6 × 6 `--fast` half adder at 7.457 ticks (12 devices, one barrel per input vs 7.172 ticks in our 8 × 9, 3-barrel-per-input player reconstruction), and `--inputs wire` trims 1–2 devices and 1.4–1.9 mean ticks on bus-driven circuits.

[Usage and CLI flags](docs/guide.md) · [Benchmarks and verification](verification/README.md)
