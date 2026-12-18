# Minecraft benchmarks

[Project overview](../README.md) · [Usage guide](../docs/guide.md)

The runner uses JDK 25 and Python 3.11+ with a temporary world under `target/` and logs to `target/gametest.log`. Structures export in Java 1.21.1 format (DataVersion 3955) and are tested in vanilla **Java Edition 26.4.1** via headless GameTest (`verification/run.py` + `verification/Probe.java`). Java 1.21.1 runtime compatibility is untested.

## References and comparison limits

- **Capped sum reference (`4 × 4`, 5 cmp, 4.535/8):** Reconstruction of [ReddinX's three-subtractor method](https://www.minecraftforum.net/forums/minecraft-java-edition/redstone-discussion-and/redstone-creations/2577457-3x3-4-bit-analog-adder) with two barrel readers and a dust pad.
- **Half adder reference (`8 × 9`, 11 cmp, 1 rep, 7.172/10):** Reconstruction of [mrcgamer and Cferliga's two-branch method](https://www.reddit.com/r/redstone/comments/rvzxjy/) and [dust-subtracted masking](https://www.reddit.com/r/redstone/comments/1ubth9x/very_small_hex_half_adder/), using three barrels per input and end portal frames for strength 15.
- **Outside benchmark:** [Stackable carry-in adders](https://www.reddit.com/r/redstone/comments/1ll9jpi/) and the [LRA 16-digit carry-cancel adder](https://mattbatwings.github.io/lra/archives/ADD012-Hexadecimal-Carry-Cancel-Adder-hex-cca-16nibbles/) target multi-digit 3D/tiled buses.

Original player builds may differ from our reconstructions. All 52 benchmark configurations passed both **512 standard** and **2,016 stress** trials (`0` errors each).

## Standard results (512 trials, game ticks)

| Build | Footprint | Cmp / Rep | Inputs | Mean | Peak | Stress mean |
| --- | ---: | ---: | --- | ---: | ---: | ---: |
| [min](../examples/min.nbt) (`v1_min`: 4×3, 4.688) | 4 × 4 | 4 / 0 | 1/1 barrel | 3.777 | 6 | 3.394 |
| [max](../examples/max.nbt) | 5 × 1 | 2 / 0 | 1/1 barrel | 1.840 | 2 | 1.615 |
| [abs](../examples/abs.nbt) | 5 × 5 | 5 / 0 | 1/1 barrel | 3.672 | 4 | 3.853 |
| [carry](../examples/carry.nbt) | 4 × 3 | 3 / 1 | 1/1 barrel | 3.680 | 8 | 3.260 |
| [fast_carry](../examples/fast_carry.nbt) (`--fast`) | 4 × 3 | 4 / 1 | 1/1 barrel | 3.336 | 8 | 3.297 |
| [sort](../examples/sort.nbt) | 5 × 4 | 5 / 0 | 1/1 barrel | 3.918 | 6 | 3.770 |
| [overflow](../examples/overflow.nbt) | 3 × 5 | 3 / 1 | 1/1 barrel | 4.883 | 8 | 4.510 |
| [sat_add](../examples/sat_add.nbt) | 3 × 5 | 5 / 0 | 1/1 barrel | 4.531 | 8 | 3.188 |
| [split_add](../examples/split_add.nbt) | 6 × 4 | 6 / 0 | 1/1 barrel | 5.617 | 8 | 5.429 |
| [subtractor](../examples/subtractor.nbt) (`--compact`) | 6 × 4 | 7 / 1 | 1/1 barrel | 6.957 | 10 | 6.797 |
| [shallow_subtractor](../examples/shallow_subtractor.nbt) | 7 × 4 | 6 / 2 | 1/1 barrel | 5.113 | 8 | 5.375 |
| [compact_subtractor](../examples/compact_subtractor.nbt) | 5 × 4 | 6 / 1 | 1/1 (int. flag) | 5.113 | 8 | 5.375 |
| [adder](../examples/adder.nbt) | 6 × 6 | 9 / 2 | 1/1 barrel | 7.781 | 10 | 7.647 |
| [fast_adder](../examples/fast_adder.nbt) (`--fast`) | 6 × 6 | 10 / 2 | 1/1 barrel | 7.457 | 10 | 7.401 |
| [compact_adder](../examples/compact_adder.nbt) | 5 × 7 | 9 / 1 | 1/1 (int. flag) | 7.781 | 10 | 7.647 |
| [full_borrow](../examples/full_borrow.nbt) | 4 × 5 | 5 / 2 | 1/1/1 barrel | 2.590 | 8 | 2.599 |
| [full_carry](../examples/full_carry.nbt) | 5 × 5 | 6 / 2 | 1/1/1 barrel | 3.801 | 12 | 3.868 |
| [full_subtractor](../examples/full_subtractor.nbt) | 13 × 8 | 13 / 6 | 1/1/1 barrel | 11.039 | 16 | 10.927 |
| [full_adder](../examples/full_adder.nbt) | 13 × 11 | 17 / 6 | 1/1/1 barrel | 15.609 | 20 | 15.277 |
| [wire_min](../examples/wire_min.nbt) (`--flow`) | 4 × 3 | 3 / 0 | 1/1 wire* | 3.695 | 4 | 3.208 |
| [wire_carry](../examples/wire_carry.nbt) (`--flow`) | 4 × 4 | 2 / 1 | 1/1 wire* | 2.320 | 6 | 2.294 |
| [wire_sat_add](../examples/wire_sat_add.nbt) (`--flow`) | 4 × 5 | 3 / 0 | 1/1 wire* | 3.125 | 6 | 2.218 |
| [wire_split_add](../examples/wire_split_add.nbt) | 5 × 4 | 4 / 0 | 1/1 wire* | 3.691 | 6 | 3.478 |
| [wire_sort](../examples/wire_sort.nbt) | 5 × 5 | 4 / 0 | 1/1 wire* | 3.621 | 6 | 3.225 |

*\*Wire-input builds are driven by an external `barrel + comparator` outside the perimeter; `Probe.java` subtracts 2 game ticks for the external driver comparator so delay measures settling from the input stone.*

## Spatial search (X × Y × Z including supports)

| Build and plan | Size | Cmp / Rep | Mean / peak | Stress mean | Faster / slower in 512 vs baseline |
| --- | --- | --- | --- | --- | --- |
| [stack_max](../examples/stack_max.svg) | 3 × 4 × 1 | 2 / 0 | 1.840 / 2 | 1.615 | 0 / 0 vs max |
| [stack_abs](../examples/stack_abs.svg) | 4 × 3 × 4 | 5 / 0 | 3.672 / 4 | 3.853 | 0 / 0 vs abs |
| [wire_abs](../examples/wire_abs.svg) | 4 × 3 × 3 | 4 / 0 | 2.484 / 4 | 2.666 | 334 / 15 vs barrel abs |
| [wire_full_borrow](../examples/wire_full_borrow.svg) | 8 × 3 × 2 | 4 / 2 | 2.957 / 6 | 2.904 | 30 / 59 vs barrel full_borrow |
| [wire_full_carry](../examples/wire_full_carry.svg) | 5 × 4 × 4 | 5 / 2 | 3.391 / 8 | 3.450 | 90 / 0 vs barrel full_carry |
| [wire_subtractor](../examples/wire_subtractor.svg) (internal borrow) | 4 × 3 × 6 | 5 / 1 | 5.293 / 6 | 5.223 | 84 / 114 vs barrel compact_subtractor |
| [spatial_adder](../examples/spatial_adder.svg) | 6 × 2 × 7 | 7 / 2 | 6.945 / 10 | 7.305 | 253 / 130 vs adder |

All seven standard means and peaks matched Rust. Stacked barrel max and abs tied their baselines on every stress trial. The wire comparisons change the input interface. The half adder stayed flat and took six extra floor cells, winning 998 and losing 698 stress trials. [CLI tests](../tests/cli.rs) reproduce all seven exports.

## Key paired A/B comparisons

- **`min` vs `v1_min` (`4 × 4` vs `4 × 3`, both 4 cmp):** Tick-aware ranking cuts mean delay from 4.688 to 3.777 (faster on 328/512 vs 153 slower; stress 1,235 faster vs 430 slower), trading 4 extra floor cells. Also beats 3-comparator duplicated-barrel `old_min` (4.402) on 321/512.
- **`fast_adder` vs `adder` and `reference_adder`:** Adding 1 comparator in the same 6 × 6 footprint cuts mean delay from 7.781 to 7.457 (faster on 253/512 vs 207 slower; stress 910 vs 752). Versus 8 × 9 `reference_adder` (7.172, 3 barrels/input), `fast_adder` is faster on 141/512 and slower on 202/512 while using half the floor area.
- **`fast_carry` vs `carry` (both `4 × 3`):** Adding 1 comparator lowers standard mean from 3.680 to 3.336 (140 faster, 133 slower), though stress mean is slightly higher (3.297 vs 3.260).
- Direct diode priority now puts the B reader next to the half subtractor. At the same 7 × 4 and 8 devices it cuts mean delay from 5.621 to 5.113. It beats [the previous layout](before/v1_shallow_subtractor.nbt) on 114/512 trials, loses none and ties the compact variant on all 512.
- The 13 × 8 full subtractor uses this stage and improves from 11.422 to 11.039 ticks with the same 19 devices. Against [its predecessor](before/v1_full_subtractor.nbt) it wins 116 trials and loses 33 (424 wins and 116 losses in stress). Rust estimated 10.977 ticks for this planar build. Later same-priority update order remains approximate.
- Wire carry uses 4 × 4 and ties the [3 × 6 layout](before/v2_wire_carry.nbt) on all 512 standard trials. Compared with [the first 4 × 4 layout](before/v1_wire_carry.nbt), separating the second comparator from the repeater cuts mean delay from 3.008 to 2.320 ticks (102 wins, no losses).
- **Wire vs barrel builds:** `wire_sat_add` beats `sat_add` on 360/512 (0 slower); `wire_split_add` beats `split_add` on 493/512 (0 slower); `wire_min` beats `min` on 21/512 (0 slower) and cuts peak from 6 to 4 ticks; `wire_sort` beats `sort` on 157/512 vs 74 slower.
- **Earlier baselines:** `sort` beats `v1_sort` (4/512, 0 slower); `abs` cuts 1 comparator vs `v1_abs` (5 × 5 vs 4 × 4, exact tie on all 512/2,016 trials); `sat_add` ties `reference` in stress (3.188) and edges it in standard (4.531 vs 4.535, 60 faster vs 59 slower) in 1 fewer cell.

## Reproduce

```sh
python verification/run.py
python verification/run.py --stress
python verification/run.py --3d
python verification/run.py --3d --stress
python verification/run.py --check target/custom.nbt examples/borrow.hex examples/tolerance.hex
```

The probe drives all 52 builds in the same ticks (reversing update order on alternating trials) over 36-tick windows. Two-input builds run 512 standard (2 shuffled passes of 256) and 2,016 stress trials (carry/borrow boundary flips and single-input sweeps). Three-input builds run all 512 `(A, B, C)` states in standard and 2,016 trials in stress (2 full passes plus `C` toggles at carry/borrow boundaries). `--check` accepts 256- or 512-digit `.hex` tables.

## 3D signal traces

The separate `--3d` runs also require Rust. They export the layouts from [probes.rs](../src/probes.rs) into a temporary datapack and run them side by side in vanilla Java 26.4.1.

| Fixtures | What they exercise |
| --- | --- |
| stairs, glass_step | Two driven ends, attenuation and one-way ascent |
| cut_step, glass_ceiling | Conductive and transparent blocks above the lower dust |
| strong_fork | One powered block feeding dust above and below, then a repeater |
| weak_tap | Dust on stone feeding a subtractor while lower dust stays off |
| side_turn | Dust turns toward a comparator side and stops powering stone straight ahead |
| wire_subtractor | Same-tick input order through dust and weak stone, including two external reader ticks |
| read_through | Barrel override through stone, including a change to strength 15 from above |
| crossover | Independent crossing buses with two blocks of vertical separation and binary C |

Rust checks independent pad formulas on all 256 or 512 input states. The server scans every layer and records positions, dust arms and all 64 dust, comparator and repeater strengths. Rust replays the actual transitions in batches of 512, carrying the previous row across batches. It checks every game tick, including odd ticks and the remainder of each 36-tick window after settling. Missing signals, wrong shapes, truncated traces or any differing sample fail the run.

All ten passed with **0 discrepancies** across 1,179,648 standard readings and 4,644,864 stress readings. Stress includes the standard trials. This result covers the tested structures, drive order and transitions. Other update orders and arbitrary layouts still need in-game checks.
