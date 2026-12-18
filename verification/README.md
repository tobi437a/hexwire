# Minecraft benchmarks

[Project overview](../README.md) · [Build guide](../docs/guide.md)

The examples use the Java 1.21.1 structure format (DataVersion 3955). The game tested here was **Java Edition 26.4.1**, which loaded those files directly through its template manager. Compatibility with the 1.21.1 game itself remains untested.

## Player designs and comparison limits

- **Capped addition** uses [ReddinX's three-subtractor method](https://www.minecraftforum.net/forums/minecraft-java-edition/redstone-discussion-and/redstone-creations/2577457-3x3-4-bit-analog-adder). The test adds two barrel readers and a dust output.
- **Sum and carry** uses a reconstruction based on [mrcgamer and Cferliga's two branches](https://www.reddit.com/r/redstone/comments/rvzxjy/) and the [compact half adder's dust subtraction and carry masking](https://www.reddit.com/r/redstone/comments/1ubth9x/very_small_hex_half_adder/). The implementation follows the corrected formula in mrcgamer's comment. The reference computes excess separately for carry and sum, gives both outputs dust pads and uses three copies of each input. Hexwire shares that calculation and the inputs. The reconstruction uses a comparator side input for masking in place of the described target block.
- **Outside the benchmark** are [a stackable adder with carry-in](https://www.reddit.com/r/redstone/comments/1ll9jpi/) and the [Logical Redstone Archive's 16-digit carry-cancel adder](https://mattbatwings.github.io/lra/archives/ADD012-Hexadecimal-Carry-Cancel-Adder-hex-cca-16nibbles/). They solve larger problems.

The two references implement published ideas in our own test layouts. The reference layouts use end portal frames with eyes as constant sources. Hexwire uses full barrels or redstone blocks. Each footprint includes input barrels and output pads. The authors’ original builds may differ in size and timing.

## Standard results

### Search from truth tables

The following pairs compare the old `solve` exports with [`design`](../docs/guide.md#design-a-physical-circuit). Each row measures the same function in the same game ticks. The old structures can be reproduced with `solve NAME --max 5 --nbt PATH`. They may have multiple barrels for a given input. The probe updates every copy together.

| Build | Footprint | Comparators | Repeaters | A/B barrels | Mean game ticks | Longest observed | Errors |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Minimum, solve](before/min.nbt) | 4 × 3 | 3 | 0 | 2/1 | 4.402 | 6 | 0/512 |
| [Minimum, design](../examples/min.nbt) | 4 × 3 | 4 | 0 | 1/1 | 4.688 | 6 | 0/512 |
| [Maximum, solve](before/max.nbt) | 5 × 4 | 6 | 0 | 1/2 | 6.164 | 8 | 0/512 |
| [Maximum, design](../examples/max.nbt) | 5 × 1 | 2 | 0 | 1/1 | 1.840 | 2 | 0/512 |
| [Absolute difference, solve](before/abs.nbt) | 5 × 5 | 7 | 0 | 2/2 | 7.887 | 10 | 0/512 |
| [Absolute difference, design](../examples/abs.nbt) | 4 × 4 | 6 | 0 | 1/1 | 3.672 | 4 | 0/512 |
| [Carry, solve](before/carry.nbt) | 5 × 3 | 3 | 1 | 1/1 | 3.695 | 8 | 0/512 |
| [Carry, design](../examples/carry.nbt) | 4 × 3 | 3 | 1 | 1/1 | 3.695 | 8 | 0/512 |
| [Sorter, design](../examples/sort.nbt) | 4 × 6 | 6 | 0 | 1/1 | 3.934 | 6 | 0/512 |
| [Carry and excess over 16, design](../examples/overflow.nbt) | 3 × 5 | 3 | 1 | 1/1 | 4.938 | 8 | 0/512 |

| Candidate and baseline | Faster | Tied | Slower |
| --- | ---: | ---: | ---: |
| Minimum vs solve | 149 | 186 | 177 |
| Maximum vs solve | 471 | 41 | 0 |
| Absolute difference vs solve | 485 | 27 | 0 |
| Carry vs solve | 0 | 512 | 0 |
| Sorter vs separate solve builds | 486 | 9 | 17 |
| Sorter vs separate design builds | 328 | 31 | 153 |

For sorting, the baseline is ready when **both** independent circuits are ready. The probe takes the larger delay on each trial. The two `solve` builds together averaged 6.500 ticks with a peak of 8. They used nine comparators and three copies of each input. The separate `design` builds averaged 4.723 with a peak of 6. They used six comparators and two copies of each input. Their rectangles total 17 cells before separation and wiring. The combined sorter takes 24 cells and needs just one pair of barrels.

The maximum and absolute difference layouts combine two signals on one dust pad. Minimum pays for sharing a barrel with an extra reader and a higher mean delay. Carry keeps its timing and uses a full barrel in place of a redstone block.

### Addition and player references

| Build | Footprint | Comparators | Repeaters | Mean game ticks | Longest observed | Errors |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Capped, hand-built reference | 4 × 4 | 5 | 0 | 4.535 | 8 | 0/512 |
| Capped, original Hexwire | 4 × 5 | 6 | 0 | 5.941 | 10 | 0/512 |
| Capped, [Hexwire v2](before/v2_sat_add.nbt) | 4 × 4 | 5 | 0 | 4.535 | 8 | 0/512 |
| Capped, current Hexwire | 3 × 5 | 5 | 0 | 4.535 | 8 | 0/512 |
| Sum and carry, original Hexwire | 9 × 16 | 28 | 0 | 14.180 | 18 | 0/512 |
| Sum and carry, [Hexwire v2](before/v2_adder.nbt) | 7 × 14 | 18 | 2 | 10.297 | 12 | 0/512 |
| Sum and carry, reconstructed reference | 8 × 9 | 11 | 1 | 7.172 | 10 | 0/512 |
| Sum and carry, [Hexwire v3](before/v3_adder.nbt) | 6 × 6 | 9 | 2 | 8.215 | 10 | 0/512 |
| Sum and carry, current Hexwire | 7 × 5 | 9 | 1 | 7.789 | 10 | 0/512 |
| Sum and carry, current with external carry tap | 8 × 5 | 9 | 2 | 7.813 | 10 | 0/512 |
| Capped sum and excess, [Hexwire v1](before/v1_split_add.nbt) | 7 × 4 | 6 | 0 | 5.617 | 8 | 0/512 |
| Capped sum and excess, current Hexwire | 6 × 4 | 6 | 0 | 5.617 | 8 | 0/512 |

The 3 × 5 capped adder tied both the reconstruction and v2 on every trial. It saves one floor cell but is one block longer and uses two full barrels instead of v2’s one full barrel and one redstone block. The split adder also tied its predecessor on all 512 trials, saving four floor cells.

For sum and carry, Hexwire used 35 of the reference's 72 floor cells. It tied on 358 trials and took longer on 154. Against the 6 × 6 version it finished sooner on 147, tied on 295 and took longer on 70. The new layout is one block wider and fills 28 top-layer positions compared with 27 previously.

The 7 × 5 measurements use the interior carry pad. The [external connection](../docs/guide.md#addition-with-carry-output) adds a repeater under the eastern edge and dust outside, with an extra layer of supports. Measuring that dust instead tied the interior pad on 506 trials and took longer on six. The wired variant was tested separately in the same world.

The split adder returns two strengths whose **sum** is A + B. For 9 + 7, it gives 15 and 1. The hex half adder gives 0 and a full-strength carry. Their delays measure different functions.

## Run the tests

Install vanilla Java Edition 26.4.1 through the launcher, JDK 25 and Python 3.11+. Run `python verification/run.py` from the repository. Use `--minecraft PATH` and `--jdk PATH` for custom installation roots. The script runs the installed game code locally in a temporary world under `target`. The console log is written to `target/gametest.log`. No Minecraft binaries are distributed.

The [probe](Probe.java) places all 22 configurations in the same GameTest world, allows 40 ticks to settle and applies the same input pair to all builds within each tick, reversing build order on alternate trials. It verifies barrel levels and reads actual output dust power every game tick. Delay is the first tick from which all outputs stay correct for the remainder of a 36-tick window. An unchanged correct output can score zero. The test visits every input pair in two shuffled orders. This samples transitions and does not guarantee glitch-free operation, a worst-case bound across every transition or a sustainable clock rate.

Run `python verification/run.py --stress` to include transitions between every pair of states summing to 15 and 16 in both directions, plus sweeps that change one input at a time. All 22 configurations passed all 1,520 trials each. These include the standard 512 trials.

### Check a custom build

To measure a new design in the same world, pass its structure and one or two expected tables to `--check`. The probe reads the tables independently of the Rust solver, in the same order as the gold pads. It checks every input pair even for a function that uses only one barrel. Use a structure produced by `design` and keep the exported orientation.

```sh
cargo run --release -- design --table examples/max.hex --table examples/min.hex --size 6x4 --nbt target/custom.nbt
python verification/run.py --check target/custom.nbt examples/max.hex examples/min.hex
```

Look for `HEXWIRE custom failures=0/512` and the final verified trial count. The same option works with `--stress`. A table contains 256 hexadecimal digits ordered by A then B. Whitespace is ignored.
