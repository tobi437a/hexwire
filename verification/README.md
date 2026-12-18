# Minecraft benchmarks

[Project overview](../README.md) · [Usage guide](../docs/guide.md)

Structures export in Java 1.21.1 format (DataVersion 3955) and are tested in vanilla **Java Edition 26.4.1** via headless GameTest (`verification/run.py` + `verification/Probe.java`). Java 1.21.1 runtime compatibility is untested.

## References and comparison limits

- **Capped sum reference (`4 × 4`, 5 cmp, 4.535/8):** Reconstruction of [ReddinX's three-subtractor method](https://www.minecraftforum.net/forums/minecraft-java-edition/redstone-discussion-and/redstone-creations/2577457-3x3-4-bit-analog-adder) with two barrel readers and a dust pad.
- **Half adder reference (`8 × 9`, 11 cmp, 1 rep, 7.172/10):** Reconstruction of [mrcgamer and Cferliga's two-branch method](https://www.reddit.com/r/redstone/comments/rvzxjy/) and [dust-subtracted masking](https://www.reddit.com/r/redstone/comments/1ubth9x/very_small_hex_half_adder/), using three barrels per input and end portal frames for strength 15.
- **Outside benchmark:** [Stackable carry-in adders](https://www.reddit.com/r/redstone/comments/1ll9jpi/) and the [LRA 16-digit carry-cancel adder](https://mattbatwings.github.io/lra/archives/ADD012-Hexadecimal-Carry-Cancel-Adder-hex-cca-16nibbles/) target multi-digit 3D/tiled buses.

Reconstructions are our own test layouts; original player builds may differ in size and timing. All 42 committed configurations passed both **512 standard** and **2,016 stress** trials (`0` errors each).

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
| [shallow_subtractor](../examples/shallow_subtractor.nbt) | 7 × 4 | 6 / 2 | 1/1 barrel | 5.621 | 8 | 5.638 |
| [compact_subtractor](../examples/compact_subtractor.nbt) | 5 × 4 | 6 / 1 | 1/1 (int. flag) | 5.113 | 8 | 5.375 |
| [adder](../examples/adder.nbt) | 6 × 6 | 9 / 2 | 1/1 barrel | 7.781 | 10 | 7.647 |
| [fast_adder](../examples/fast_adder.nbt) (`--fast`) | 6 × 6 | 10 / 2 | 1/1 barrel | 7.457 | 10 | 7.401 |
| [compact_adder](../examples/compact_adder.nbt) | 5 × 7 | 9 / 1 | 1/1 (int. flag) | 7.781 | 10 | 7.647 |
| [full_borrow](../examples/full_borrow.nbt) | 4 × 5 | 5 / 2 | 1/1/1 barrel | 2.590 | 8 | 2.599 |
| [full_carry](../examples/full_carry.nbt) | 5 × 5 | 6 / 2 | 1/1/1 barrel | 3.801 | 12 | 3.868 |
| [full_subtractor](../examples/full_subtractor.nbt) | 13 × 8 | 13 / 6 | 1/1/1 barrel | 11.422 | 16 | 11.282 |
| [full_adder](../examples/full_adder.nbt) | 13 × 11 | 17 / 6 | 1/1/1 barrel | 15.609 | 20 | 15.277 |
| [wire_min](../examples/wire_min.nbt) (`--flow`) | 4 × 3 | 3 / 0 | 1/1 wire* | 3.695 | 4 | 3.208 |
| [wire_carry](../examples/wire_carry.nbt) (`--flow`) | 4 × 4 | 2 / 1 | 1/1 wire* | 3.008 | 6 | 2.652 |
| [wire_sat_add](../examples/wire_sat_add.nbt) (`--flow`) | 4 × 5 | 3 / 0 | 1/1 wire* | 3.125 | 6 | 2.218 |
| [wire_split_add](../examples/wire_split_add.nbt) | 5 × 4 | 4 / 0 | 1/1 wire* | 3.691 | 6 | 3.478 |
| [wire_sort](../examples/wire_sort.nbt) | 5 × 5 | 4 / 0 | 1/1 wire* | 3.621 | 6 | 3.225 |

*\*Wire-input builds are driven by an external `barrel + comparator` outside the perimeter; `Probe.java` subtracts 2 game ticks for the external driver comparator so delay measures settling from the input stone.*

## Key paired A/B comparisons

- **`min` vs `v1_min` (`4 × 4` vs `4 × 3`, both 4 cmp):** Tick-aware ranking cuts mean delay from 4.688 to 3.777 (faster on 328/512 vs 153 slower; stress 1,235 faster vs 430 slower), trading 4 extra floor cells. Also beats 3-comparator duplicated-barrel `old_min` (4.402) on 321/512.
- **`fast_adder` vs `adder` and `reference_adder`:** Adding 1 comparator in the same 6 × 6 footprint cuts mean delay from 7.781 to 7.457 (faster on 253/512 vs 207 slower; stress 910 vs 752). Versus 8 × 9 `reference_adder` (7.172, 3 barrels/input), `fast_adder` is faster on 141/512 and slower on 202/512 while using half the floor area.
- **`fast_carry` vs `carry` (both `4 × 3`):** Adding 1 comparator lowers standard mean from 3.680 to 3.336 (140 faster, 133 slower), though stress mean is slightly higher (3.297 vs 3.260).
- **Subtractor variants:** Default `shallow_subtractor` (7 × 4, depth 4) beats `subtractor` (6 × 4, depth 5, 6.957/10) on 342/512 (0 slower), but trails `compact_subtractor` (5.113/8) on 114/512 because its `read(B)` routes through stone+dust instead of pointing directly into the subtractor (`DiodeBlock.shouldPrioritize`).
- **Wire vs barrel builds:** `wire_sat_add` beats `sat_add` on 360/512 (0 slower); `wire_split_add` beats `split_add` on 493/512 (0 slower); `wire_min` beats `min` on 21/512 (0 slower) and cuts peak from 6 to 4 ticks; `wire_sort` beats `sort` on 157/512 vs 74 slower.
- **Earlier baselines:** `sort` beats `v1_sort` (4/512, 0 slower); `abs` cuts 1 comparator vs `v1_abs` (5 × 5 vs 4 × 4, exact tie on all 512/2,016 trials); `sat_add` ties `reference` in stress (3.188) and edges it in standard (4.531 vs 4.535, 60 faster vs 59 slower) in 1 fewer cell.

## Reproduce

Requires vanilla Java Edition 26.4.1, JDK 25, and Python 3.11+. Runs in a temporary world under `target/` and logs to `target/gametest.log`.

```sh
python verification/run.py
python verification/run.py --stress
python verification/run.py --check target/custom.nbt examples/borrow.hex examples/tolerance.hex
```

The probe drives all 42 builds in the same ticks (reversing update order on alternating trials) over 36-tick windows. Two-input builds run 512 standard (2 shuffled passes of 256) and 2,016 stress trials (carry/borrow boundary flips and single-input sweeps). Three-input builds run all 512 `(A, B, C)` states in standard and 2,016 trials in stress (2 full passes plus `C` toggles at carry/borrow boundaries). `--check` accepts 256- or 512-digit `.hex` tables.
