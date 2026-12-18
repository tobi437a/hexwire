# Minecraft benchmarks

[Project overview](../README.md) · [Build guide](../docs/guide.md)

The examples use the Java 1.21.1 structure format (DataVersion 3955). The game tested here was **Java Edition 26.4.1**, which loaded those files directly through its template manager. Compatibility with the 1.21.1 game itself remains untested.

## Player designs and comparison limits

- **Capped addition** uses [ReddinX's three-subtractor method](https://www.minecraftforum.net/forums/minecraft-java-edition/redstone-discussion-and/redstone-creations/2577457-3x3-4-bit-analog-adder). The test adds two barrel readers and a dust output.
- **Sum and carry** uses a reconstruction based on [mrcgamer and Cferliga's two branches](https://www.reddit.com/r/redstone/comments/rvzxjy/) and the [compact half adder's dust subtraction and carry masking](https://www.reddit.com/r/redstone/comments/1ubth9x/very_small_hex_half_adder/). The implementation follows the corrected formula in mrcgamer's comment. The reference computes excess separately for carry and sum, gives both outputs dust pads and uses three copies of each input. Hexwire shares that calculation and the inputs. The reconstruction uses a comparator side input for masking in place of the described target block.
- **Outside the benchmark** are [a stackable adder with carry-in](https://www.reddit.com/r/redstone/comments/1ll9jpi/) and the [Logical Redstone Archive's 16-digit carry-cancel adder](https://mattbatwings.github.io/lra/archives/ADD012-Hexadecimal-Carry-Cancel-Adder-hex-cca-16nibbles/). They solve larger problems.

The two references implement published ideas in our own test layouts. The reference layouts use end portal frames with eyes as constant sources. Hexwire uses full barrels or redstone blocks. Each footprint includes input barrels and output pads. The authors’ original builds may differ in size and timing.

## Standard results

| Build | Footprint | Comparators | Repeaters | Mean game ticks | Longest observed | Errors |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Capped, hand-built reference | 4 × 4 | 5 | 0 | 4.535 | 8 | 0/512 |
| Capped, original Hexwire | 4 × 5 | 6 | 0 | 5.941 | 10 | 0/512 |
| Capped, current Hexwire | 4 × 4 | 5 | 0 | 4.535 | 8 | 0/512 |
| Sum and carry, original Hexwire | 9 × 16 | 28 | 0 | 14.180 | 18 | 0/512 |
| Sum and carry, previous Hexwire | 7 × 14 | 18 | 2 | 10.297 | 12 | 0/512 |
| Sum and carry, reconstructed reference | 8 × 9 | 11 | 1 | 7.172 | 10 | 0/512 |
| Sum and carry, current Hexwire | 6 × 6 | 9 | 2 | 8.215 | 10 | 0/512 |

The capped adder tied the reconstruction in all 512 trials. For sum and carry, Hexwire used half the reference footprint and settled about one game tick later on average. It finished sooner on 70 trials, tied on 141 and took longer on 301. Compared with [the previous 7 × 14 build](before/v2_adder.nbt) it finished sooner on 357, tied on 143 and took longer on 12.

## Run the tests

Install vanilla Java Edition 26.4.1 through the launcher, JDK 25 and Python 3.11+. Run `python verification/run.py` from the repository. Use `--minecraft PATH` and `--jdk PATH` for custom installation roots. The script runs the installed game code locally in a temporary world under `target`. The console log is written to `target/gametest.log`. No Minecraft binaries are distributed.

The [probe](Probe.java) places all seven builds in the same GameTest world, allows 40 ticks to settle and applies the same input pair to all builds within each tick, reversing build order on alternate trials. It verifies barrel levels and reads actual output dust power every game tick. Delay is the first tick from which all outputs stay correct for the remainder of a 36-tick window. An unchanged correct output can score zero. The test visits every input pair in two shuffled orders. This samples transitions and does not guarantee glitch-free operation, a worst-case bound across every transition or a sustainable clock rate.

Run `python verification/run.py --stress` to include transitions between every pair of states summing to 15 and 16 in both directions, plus sweeps that change one input at a time. All seven builds passed all 1,520 trials each. These include the standard 512 trials.
