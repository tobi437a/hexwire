# Minecraft benchmarks

[Project overview](../README.md) · [Build guide](../docs/guide.md)

The examples use the Java 1.21.1 structure format (DataVersion 3955). The game tested here was **Java Edition 26.4.1**, which loaded those files directly through its template manager. Compatibility with the 1.21.1 game itself remains untested.

## Player designs and comparison limits

- **Capped addition** uses [ReddinX's three-subtractor method](https://www.minecraftforum.net/forums/minecraft-java-edition/redstone-discussion-and/redstone-creations/2577457-3x3-4-bit-analog-adder). The test adds two barrel readers and a dust output.
- **Sum and carry** uses a reconstruction based on [mrcgamer and Cferliga's two branches](https://www.reddit.com/r/redstone/comments/rvzxjy/) and the [compact half adder's dust subtraction and carry masking](https://www.reddit.com/r/redstone/comments/1ubth9x/very_small_hex_half_adder/). The implementation follows the corrected formula in mrcgamer's comment. The reference computes excess separately for carry and sum, gives both outputs dust pads and uses three copies of each input. Hexwire shares that calculation and the inputs. The reconstruction uses a comparator side input for masking in place of the described target block.
- **Outside the benchmark** are [a stackable adder with carry-in](https://www.reddit.com/r/redstone/comments/1ll9jpi/) and the [Logical Redstone Archive's 16-digit carry-cancel adder](https://mattbatwings.github.io/lra/archives/ADD012-Hexadecimal-Carry-Cancel-Adder-hex-cca-16nibbles/). They solve larger problems.

The two references implement published ideas in our own test layouts. The reference layouts use end portal frames with eyes as constant sources. Hexwire uses full barrels or redstone blocks. Each footprint includes input barrels and output pads. The authors’ original builds may differ in size and timing.

## Standard results

Each Hexwire build below uses one barrel per input. Footprints include the barrels and output pads. Delays are in game ticks across the 512-trial standard run.

| Build | Footprint | Comparators | Repeaters | Mean game ticks | Longest observed | Errors |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| [Minimum](../examples/min.nbt) | 4 × 3 | 4 | 0 | 4.688 | 6 | 0/512 |
| [Maximum](../examples/max.nbt) | 5 × 1 | 2 | 0 | 1.840 | 2 | 0/512 |
| [Absolute difference](../examples/abs.nbt) | 5 × 5 | 5 | 0 | 3.672 | 4 | 0/512 |
| [Carry](../examples/carry.nbt) | 4 × 3 | 3 | 1 | 3.695 | 8 | 0/512 |
| [Sorter](../examples/sort.nbt) | 5 × 4 | 5 | 0 | 3.918 | 6 | 0/512 |
| [Carry and excess over 16](../examples/overflow.nbt) | 3 × 5 | 3 | 1 | 4.938 | 8 | 0/512 |
| [Capped sum](../examples/sat_add.nbt) | 3 × 5 | 5 | 0 | 4.535 | 8 | 0/512 |
| [Capped sum and excess](../examples/split_add.nbt) | 6 × 4 | 6 | 0 | 5.617 | 8 | 0/512 |
| [Half subtractor (compact edge)](../examples/subtractor.nbt) | 6 × 4 | 7 | 1 | 6.957 | 10 | 0/512 |
| [Half subtractor (depth 4 edge)](../examples/shallow_subtractor.nbt) | 7 × 4 | 6 | 2 | 5.113 | 8 | 0/512 |
| [Half subtractor (interior borrow)](../examples/compact_subtractor.nbt) | 5 × 4 | 6 | 1 | 5.113 | 8 | 0/512 |
| [Half adder (exposed carry)](../examples/adder.nbt) | 6 × 6 | 9 | 2 | 7.789 | 10 | 0/512 |
| [Half adder (interior carry)](../examples/compact_adder.nbt) | 5 × 7 | 9 | 1 | 7.789 | 10 | 0/512 |

### Paired comparisons against earlier Hexwire builds

- **Sorter (`sort` vs `v1_sort` and `min + max`):** Using one reader and a strongly powered stone fork shrank the sorter from 6 comparators in 4 × 6 (24 cells) to 5 comparators in 5 × 4 (20 cells). In the 512-trial run, the new sorter tied `v1_sort` on 508 trials and finished sooner on 4 (mean 3.918 vs 3.934; stress: 11 faster, 2,005 same, 0 slower). Compared with running `min` and `max` side by side (6 comparators total, two pairs of barrels, mean 4.723), the sorter finished sooner on 328 trials, tied on 31 and took longer on 153.
- **Absolute difference (`abs` vs `v1_abs`):** Strongly powered turns cut `abs` from 6 comparators to 5 while tying `v1_abs` on all 512 standard trials and all 2,016 stress trials (mean 3.672, peak 4). The trade-off is a larger rectangle: 5 × 5 (25 cells) versus 4 × 4 (16 cells). Passing `--size 4x4` keeps the 6-comparator build.
- **Half subtractor variants:** Default `design wrap-sub borrow` prioritizes footprint after device count and picks a 6 × 4, depth-5 build (7 comparators, 1 repeater, mean 6.957, peak 10). Adding `--depth 4` trades 4 floor cells (7 × 4) and swaps one comparator for a second repeater, cutting mean delay to 5.113 and peak to 8 — faster than the compact edge build on 456 of 512 trials (1,402 of 2,016 in stress) and never slower. It ties the 7-device, 5 × 4 interior-borrow build on every trial.
- **Half adder (`adder` vs earlier versions):** The solver-discovered 6 × 6 adder exposes both pads on the perimeter and tied both the old hand-coded 7 × 5 interior-carry build (`v4_adder`) and the new solver-discovered 5 × 7 interior-carry build (`compact_adder`) on all 512 standard trials and all 2,016 stress trials (mean 7.789, peak 10). Compared with adding an underfloor carry tap to `v4_adder` (`wired_adder`, 8 × 5 plus an extra support layer, mean 7.813), the new 6 × 6 build finished sooner on 6 standard trials (13 in stress) and never took longer. Compared with the earlier 6 × 6 exposed-carry build (`v3_adder`, mean 8.215), it was faster on 147 trials, tied on 295 and slower on 70.

### Addition and player references

| Reconstructed reference | Footprint | Comparators | Repeaters | Mean game ticks | Longest observed | Errors |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Capped sum | 4 × 4 | 5 | 0 | 4.535 | 8 | 0/512 |
| Sum and carry | 8 × 9 | 11 | 1 | 7.172 | 10 | 0/512 |

The Hexwire capped adder tied the reconstruction on all 512 trials. Its 3 × 5 rectangle uses one fewer floor cell and is one block longer.

The Hexwire half adder uses 36 floor cells versus 72 for the reconstruction, exposes both outputs on the perimeter, and uses one pair of input barrels versus three. It tied on 358 trials and took longer on 154 (mean 7.789 vs 7.172; both peaked at 10 ticks).

## Run the tests

Install vanilla Java Edition 26.4.1 through the launcher, JDK 25 and Python 3.11+. Run `python verification/run.py` from the repository. Use `--minecraft PATH` and `--jdk PATH` for custom installation roots. The script runs the installed game code locally in a temporary world under `target`. The console log is written to `target/gametest.log`. No Minecraft binaries are distributed.

The [probe](Probe.java) places all 30 configurations in the same GameTest world, allows 40 ticks to settle and applies the same input pair to all builds within each tick, reversing build order on alternate trials. It verifies barrel levels and reads actual output dust power every game tick. Delay is the first tick from which all outputs stay correct for the remainder of a 36-tick window. An unchanged correct output can score zero. The test visits every input pair in two shuffled orders. This samples transitions and does not guarantee glitch-free operation, a worst-case bound across every transition or a sustainable clock rate.

Run `python verification/run.py --stress` to include transitions between every pair of states summing to 15 and 16 in both directions, every transition between `A = B` and `A = B − 1` in both directions (borrow boundary), plus sweeps that change one input at a time. All 30 configurations passed all 2,016 trials each. These include the standard 512 trials.

### Check a custom build

To measure a new design in the same world, pass its structure and one or two expected tables to `--check`. The probe reads the tables independently of the Rust solver, in the same order as the gold pads. It checks every input pair even for a function that uses only one barrel. Use a structure produced by `design` and keep the exported orientation.

```sh
cargo run --release -- design --table examples/borrow.hex --table examples/tolerance.hex --max 6 --depth 3 --size 4x7 --nbt target/custom.nbt
python verification/run.py --check target/custom.nbt examples/borrow.hex examples/tolerance.hex
```

Look for `HEXWIRE custom failures=0/512` (mean 4.250, longest 6 on this example) and the final verified trial count. The same option works with `--stress` (0/2,016, mean 4.185, longest 6). A table contains 256 hexadecimal digits ordered by A then B. Whitespace is ignored.
