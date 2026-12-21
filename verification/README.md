# Minecraft benchmarks

[Project overview](../README.md) · [Studio checks](../docs/studio.md#rebuild-and-check-the-download) · [Usage guide](../docs/guide.md) · [Examples](../examples/) · [Benchmark fixtures](fixtures/) · [Earlier builds](before/)

The runner uses JDK 25 and Python 3.11+ with a temporary world under `target/` and logs to `target/gametest.log`. Structures export in Java 1.21.1 format (DataVersion 3955) and are tested in vanilla **Java Edition 26.4.1** via headless GameTest (`verification/run.py` + `verification/Probe.java`). Java 1.21.1 runtime compatibility is untested.

## References and comparison limits

- **Capped sum reference (`4 × 4`, 5 cmp, 4.535/8):** Reconstruction of [ReddinX's three-subtractor method](https://www.minecraftforum.net/forums/minecraft-java-edition/redstone-discussion-and/redstone-creations/2577457-3x3-4-bit-analog-adder) with two barrel readers and a dust pad.
- **Half adder reference (`8 × 9`, 11 cmp, 1 rep, 7.172/10):** Reconstruction of [mrcgamer and Cferliga's two-branch method](https://www.reddit.com/r/redstone/comments/rvzxjy/) and [dust-subtracted masking](https://www.reddit.com/r/redstone/comments/1ubth9x/very_small_hex_half_adder/), using three barrels per input and end portal frames for strength 15.
- **Outside benchmark:** [Stackable carry-in adders](https://www.reddit.com/r/redstone/comments/1ll9jpi/) and the [LRA 16-digit carry-cancel adder](https://mattbatwings.github.io/lra/archives/ADD012-Hexadecimal-Carry-Cancel-Adder-hex-cca-16nibbles/) target multi-digit 3D/tiled buses.

Original player builds may differ from our reconstructions. All 95 general benchmark configurations passed both **512 standard** and **2,016 stress** trials with zero final errors. The [standing and survival range detectors](../docs/primitives.md#vanilla-verification) tied on all 2,016 stress trials at 1.456 mean / 4 peak game ticks. See [six selector builds and their timings](../docs/selectors.md) and [output glitches](../docs/glitches.md) for changes before settling.

## Standard results (512 trials, game ticks)
| Build | Footprint | Cmp / Rep | Inputs | Mean | Peak | Stress mean |
| --- | ---: | ---: | --- | ---: | ---: | ---: |
| [min](fixtures/min.nbt) (`v1_min`: 4×3, 4.688) | 4 × 4 | 4 / 0 | 1/1 barrel | 3.777 | 6 | 3.394 |
| [max](fixtures/max.nbt) | 5 × 1 | 2 / 0 | 1/1 barrel | 1.840 | 2 | 1.615 |
| [abs](fixtures/abs.nbt) | 5 × 5 | 5 / 0 | 1/1 barrel | 3.672 | 4 | 3.853 |
| [carry](fixtures/carry.nbt) | 4 × 3 | 3 / 1 | 1/1 barrel | 3.680 | 8 | 3.260 |
| [fast_carry](fixtures/fast_carry.nbt) (`--fast`) | 4 × 3 | 4 / 1 | 1/1 barrel | 3.336 | 8 | 3.297 |
| [sort](../examples/sort.nbt) | 5 × 4 | 5 / 0 | 1/1 barrel | 3.918 | 6 | 3.770 |
| [overflow](fixtures/overflow.nbt) | 3 × 5 | 3 / 1 | 1/1 barrel | 4.883 | 8 | 4.510 |
| [sat_add](fixtures/sat_add.nbt) | 3 × 5 | 5 / 0 | 1/1 barrel | 4.531 | 8 | 3.188 |
| [split_add](fixtures/split_add.nbt) | 6 × 4 | 6 / 0 | 1/1 barrel | 5.617 | 8 | 5.429 |
| [subtractor](fixtures/subtractor.nbt) (`--compact`) | 6 × 4 | 7 / 1 | 1/1 barrel | 6.957 | 10 | 6.797 |
| [shallow_subtractor](fixtures/shallow_subtractor.nbt) | 7 × 4 | 6 / 2 | 1/1 barrel | 5.113 | 8 | 5.375 |
| [compact_subtractor](fixtures/compact_subtractor.nbt) | 5 × 4 | 6 / 1 | 1/1 (int. flag) | 5.113 | 8 | 5.375 |
| [adder](fixtures/adder.nbt) | 6 × 6 | 9 / 2 | 1/1 barrel | 7.781 | 10 | 7.647 |
| [fast_adder](fixtures/fast_adder.nbt) (`--2d --fast`) | 6 × 6 | 10 / 2 | 1/1 barrel | 7.453 | 10 | 7.460 |
| [compact_adder](fixtures/compact_adder.nbt) | 5 × 7 | 9 / 1 | 1/1 (int. flag) | 7.781 | 10 | 7.647 |
| [full_borrow](fixtures/full_borrow.nbt) | 4 × 5 | 5 / 2 | 1/1/1 barrel | 2.590 | 8 | 2.599 |
| [full_carry](fixtures/full_carry.nbt) | 5 × 5 | 6 / 2 | 1/1/1 barrel | 3.801 | 12 | 3.868 |
| [full_subtractor](fixtures/full_subtractor.nbt) | 13 × 8 | 13 / 6 | 1/1/1 barrel | 11.039 | 16 | 10.927 |
| [full_adder](fixtures/full_adder.nbt) | 13 × 11 | 17 / 6 | 1/1/1 barrel | 15.609 | 20 | 15.277 |
| [wire_min](fixtures/wire_min.nbt) (`--flow`) | 4 × 3 | 3 / 0 | 1/1 wire* | 3.695 | 4 | 3.208 |
| [wire_carry](fixtures/wire_carry.nbt) (`--flow`) | 4 × 4 | 2 / 1 | 1/1 wire* | 2.320 | 6 | 2.294 |
| [wire_sat_add](fixtures/wire_sat_add.nbt) (`--flow`) | 4 × 5 | 3 / 0 | 1/1 wire* | 3.125 | 6 | 2.218 |
| [wire_split_add](fixtures/wire_split_add.nbt) | 5 × 4 | 4 / 0 | 1/1 wire* | 3.691 | 6 | 3.478 |
| [wire_sort](fixtures/wire_sort.nbt) | 5 × 5 | 4 / 0 | 1/1 wire* | 3.621 | 6 | 3.225 |
| [auto_wire_min](fixtures/auto_wire_min.svg) (`--flow`) | 4 × 3 | 2 / 0 | 1/1 wire* | 1.973 | 4 | 1.815 |
| [auto_wire_sort](fixtures/auto_wire_sort.svg) | 6 × 3 | 4 / 0 | 1/1 wire* | 2.113 | 4 | 2.191 |
| [auto_wire_carry](fixtures/auto_wire_carry.svg) (`--flow`) | 3 × 4 | 2 / 1 | 1/1 wire* | 2.320 | 6 | 2.294 |
| [auto_wire_sat_add](fixtures/auto_wire_sat_add.svg) (`--flow`) | 3 × 6 | 3 / 0 | 1/1 wire* | 3.125 | 6 | 2.218 |
| [auto_sat_add](fixtures/auto_sat_add.svg) | 5 × 4 | 5 / 0 | 1/1 barrel | 4.340 | 8 | 3.094 |
| [auto_full_carry](fixtures/auto_full_carry.svg) (3 high) | 5 × 5 | 6 / 2 | 1/1/1 barrel | 3.734 | 10 | 3.801 |

*\*Wire-input builds are driven by an external `barrel + comparator` outside the perimeter; `Probe.java` subtracts 2 game ticks for the external driver comparator so delay measures settling from the input stone.*

## Spatial search (X × Y × Z including supports)
| Build and plan | Size | Cmp / Rep | Mean / peak | Stress mean | Faster / slower in 512 vs baseline |
| --- | --- | --- | --- | --- | --- |
| [stack_max](fixtures/stack_max.svg) | 3 × 4 × 1 | 2 / 0 | 1.840 / 2 | 1.615 | 0 / 0 vs max |
| [stack_abs](fixtures/stack_abs.svg) | 4 × 3 × 4 | 5 / 0 | 3.672 / 4 | 3.853 | 0 / 0 vs abs |
| [wire_abs](fixtures/wire_abs.svg) | 4 × 3 × 3 | 4 / 0 | 2.484 / 4 | 2.666 | 334 / 15 vs barrel abs |
| [wire_full_borrow](fixtures/wire_full_borrow.svg) | 8 × 3 × 2 | 4 / 2 | 2.957 / 6 | 2.904 | 30 / 59 vs barrel full_borrow |
| [wire_full_carry](fixtures/wire_full_carry.svg) | 5 × 4 × 4 | 5 / 2 | 3.391 / 8 | 3.450 | 90 / 0 vs barrel full_carry |
| [wire_subtractor](fixtures/wire_subtractor.svg) (internal borrow) | 4 × 3 × 6 | 5 / 1 | 5.293 / 6 | 5.223 | 84 / 114 vs barrel compact_subtractor |
| [spatial_adder](../examples/spatial_adder.svg) | 6 × 2 × 7 | 7 / 2 | 6.945 / 10 | 7.305 | 253 / 130 vs adder |
| [stack_full_adder](fixtures/stack_full_adder.svg) | 11 × 3 × 9 | 14 / 6 | 14.320 / 20 | 14.047 | 211 / 13 vs full_adder |
| [wire_full_adder](fixtures/wire_full_adder.svg) | 10 × 3 × 10 | 14 / 5 | 13.504 / 20 | 13.438 | 382 / 73 vs full_adder |
| [flow_full_adder](fixtures/flow_full_adder.svg) (`--flow`) | 10 × 4 × 12 | 14 / 7 | 13.211 / 18 | 13.269 | 407 / 77 vs full_adder |
| [stack_full_subtractor](fixtures/stack_full_subtractor.svg) | 11 × 3 × 8 | 12 / 6 | 9.453 / 16 | 9.401 | 406 / 0 vs full_subtractor |
| [wire_full_subtractor](fixtures/wire_full_subtractor.svg) (`--flow`) | 8 × 4 × 11 | 12 / 7 | 12.102 / 16 | 12.047 | 64 / 180 vs full_subtractor |
| [tile_carry](fixtures/tile_carry.svg) (`--tile z:3`) | 6 × 4 × 2 | 2 / 1 | 2.320 / 6 | 2.294 | 3-wide horizontal pitch |
| [tile_half_adder](fixtures/tile_half_adder.svg) (`--tile y:3`) | 5 × 3 × 7 | 7 / 2 | 6.324 / 8 | 6.473 | 3-tall vertical pitch |
| [tile_full_adder](fixtures/tile_full_adder.svg) (`--tile y:4`) | 10 × 7 × 12 | 14 / 9 | 13.262 / 18 | 13.314 | 4-tall carry-chained pitch (`Cout → Cin`) |
| [tile_full_subtractor](fixtures/tile_full_subtractor.svg) (`--tile y:5`) | 8 × 8 × 11 | 12 / 8 | 12.117 / 16 | 12.058 | 5-tall borrow-chained pitch (`Bout → Bin`) |
| [tiled2_carry](fixtures/tiled2_carry.nbt) (`--tile z:3 --slices 2`) | 6 × 4 × 5 | 4 / 2 | 3.359 / 6 | 2.854 | 2 independent slices, 0 interference |
| [tiled2_abs](fixtures/tiled2_abs.nbt) (`--tile y:4 --slices 2`) | 4 × 7 × 3 | 8 / 0 | 2.840 / 4 | 2.909 | 2 stacked slices, 0 interference |
| [tiled2_full_adder](fixtures/tiled2_full_adder.nbt) (`--tile y:4 --slices 2`) | 10 × 11 × 12 | 28 / 18 | 19.301 / 32 | 19.465 | 2-digit chained hex adder |
| [tiled2_full_subtractor](fixtures/tiled2_full_subtractor.nbt) (`--tile y:5 --slices 2`) | 8 × 13 × 11 | 24 / 16 | 16.668 / 30 | 16.657 | 2-digit chained hex subtractor |

The [flow adder](fixtures/flow_full_adder.svg) beat `wire_full_adder` on 114/512 trials (40 slower, 425/238 in stress) and cut peak delay from 20 to 18. The wire full subtractor uses 15% less floor than the planar barrel build but takes 1.06 more game ticks on average.

## Multi-digit carry-cancel suite
Run `python verification/run.py --cca` and add `--stress` for 2,016 trials. This separate suite drives one to four digits and compares two and four against ripple in the same 72-tick windows. [Results, trial mix and rail checks](../docs/cca.md#verification) use different inputs from the two-slice tests above.
Run `python verification/run.py --instant` for [17 experimental links and controls](../docs/instant.md), each at four rotations and three positions. Add `--stress` for 64 cycles per setting and 512 mixed arithmetic trials per drive order. See `target/instant.csv` for delays and failed cycles, including deliberately fast inputs.
## Key paired A/B comparisons
- The updated solver swapped the A and B barrels on `fast_adder` without changing the wiring. It averaged 7.453 ticks vs 7.457 for [its predecessor](before/v1_fast_adder.nbt) over 512 trials (79 faster, 78 slower). Over 2,016 trials the new build averaged 7.460 vs 7.401 (502 faster, 514 slower) with 591 vs 574 glitch trials. Both peaked at 10. The new 4 × 3 `low_carry` tied [the 3 × 4 build](before/v1_low_carry.nbt) on every trial with zero observed glitches.
- Each `auto_` build competes against its matching `--2d` build above. In stress, wire minimum settled sooner on 1,404 trials and later on 0, wire sorter on 948/190 and full carry on 23/0. Barrel capped sum improved on 249 and regressed on 200 at a cost of five extra floor cells. Wire capped sum and wire carry saved two and four floor cells respectively with identical timing.
- **`min`, `fast_adder`, `fast_carry`:** Tick-aware `min` (`4 × 4`) cuts mean delay vs `v1_min` (`4 × 3`) from 4.688 to 3.777 (328/153; beats `old_min` 4.402 on 321/512). `fast_adder` (6 × 6, 12 devices) cuts `adder` 7.781→7.453 (253 faster, 183 slower). It beats `reference_adder` (7.172, 8 × 9) on 172 trials and loses on 213 in half the area. `fast_carry` lowers standard mean 3.680→3.336 (140/133; stress 3.297 vs 3.260).
- **Subtractors & wire carry:** Direct diode priority cuts `shallow_subtractor` 5.621→5.113 (114/0 vs `v1_shallow_subtractor`, ties `compact_subtractor`) and `full_subtractor` 11.422→11.039 (116/33 vs `v1_full_subtractor`). `wire_carry` (`4 × 4`) ties `v2_wire_carry` (`3 × 6`) and cuts `v1_wire_carry` 3.008→2.320 (102/0).
- **2D wire vs barrel & earlier baselines:** `wire_sat_add` beats `sat_add` 360/0; `wire_split_add` beats `split_add` 493/0; `wire_min` beats `min` 21/0 (peak 6→4); `wire_sort` beats `sort` 157/74; `sort` beats `v1_sort` 4/0; `abs` cuts 1 cmp vs `v1_abs` (exact tie); `sat_add` ties `reference` in stress (3.188) and edges it in standard (4.531 vs 4.535, 60/59).
## Reproduce
[Export commands](exports.txt) list the fixture name, expected files and arguments after `hexwire`. Append `--nbt FILE` and, for `nbt+svg`, `--svg FILE`. Use `--litematic FILE` for schematics. [CLI tests](../tests/cli.rs) compare fresh plans and decompressed structures. The runner copies the structures from [examples](../examples/) or [fixtures](fixtures/), plus [earlier baselines](before/).
```sh
python verification/run.py            # 95 builds, 512 standard trials (add --stress for 2,016)
python verification/run.py --3d       # 23 mechanics probes (add --stress for 10,523,520 readings)
python verification/run.py --alu      # eight builds, 1,024 states (use --imports to add three fresh Litematics)
python verification/run.py --check examples/sort.nbt examples/tables/min.hex examples/tables/max.hex
```
The general probe drives all builds in the same ticks and alternates drive order over 36-tick windows. It reads pads before each drive and every game tick. Each pad gets one allowed change if its endpoints differ. `extra_changes` counts all remaining changes and `glitch_trials` counts trials with any extras. Standard trials cover two shuffled passes for two inputs or all 512 `(A, B, C)` states. The [fixed-port tests](../docs/routing.md#vanilla-results) also check deadlines, kept stone and a stacked pair with external readers. Stress adds boundary cases including `C` toggles. Two-slice tests use distinct inputs and carry/borrow-propagate pairs.

Run `python verification/run.py --primitives` for 64 steps on each of [50 component builds](../docs/primitives.md#vanilla-verification). Add `--stress` for 512 steps. Both use fresh NBTs and 24 game ticks per step. The [ALU suite](../docs/alu.md) uses 72 ticks and checks independent mode formulas. All eight passed both runs. With `--imports`, the [original and two optimized schematics](../docs/import.md#vanilla-results) also passed 1,024 standard and 4,352 stress trials each. Java decodes the files independently and compares their pads against the same formulas. A `--check` with one 1,024-digit table selects it automatically. Run `python verification/run.py --rom` for [240-tick lookup tests](../docs/synthesis.md), also available with `--stress` or `--check FILE.nbt FIRST.hex [SECOND.hex]`. Run `python verification/coverage.py` for anonymous table synthesis. For [8-bit multiplication](../docs/language.md#two-8-bit-inputs), `python verification/run.py --word` compiles the program, decodes its schematic into a vanilla template and checks 16 products over 1,600 ticks each. Add `--stress` for 64 products including the original 16. The reported delays exclude the external driver.
## 3D signal traces
Run `cargo run --locked -- probes-3d target/probes` to inspect the probe structures without launching Minecraft. `--3d` exports [19 fixed and four synthesized builds](../src/probes.rs) into a temporary datapack. Vanilla Java 26.4.1 checks positions, dust arms and dry top slabs. Rust compares 145 dust, diode and torch signals every game tick. **0 discrepancies** in 2,672,640 standard and 10,523,520 stress readings (includes standard). The 36-tick drive interval does not test torch burnout.
Three regression tests cover queued updates that survive a temporary input change (`pending_compare`), equal-priority scheduling order (`queue_order`) and two branches from one powered stone (`dust_fork`). Absolute coordinates can still change dust update order. Test critical circuits where you plan to use them.
In a separate one-off replay of 69 builds, including 50 single-slice designs, the previous simulator disagreed on 116,036 of 79,325,568 signal readings across 19 builds. The revised simulator matched all readings on those same recordings. The maintained `--3d` suite above covers the smaller regression set.
