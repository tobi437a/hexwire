# Minecraft benchmarks

[Project overview](../README.md) · [Build guide](../docs/guide.md)

The examples use the Java 1.21.1 structure format (DataVersion 3955). The game tested here was **Java Edition 26.4.1**, which loaded those files directly through its template manager. Compatibility with the 1.21.1 game itself remains untested.

## Player designs and comparison limits

- **Capped addition** uses [ReddinX's three-subtractor method](https://www.minecraftforum.net/forums/minecraft-java-edition/redstone-discussion-and/redstone-creations/2577457-3x3-4-bit-analog-adder). The test adds two barrel readers and a dust output.
- **Sum and carry** uses a reconstruction based on [mrcgamer and Cferliga's two branches](https://www.reddit.com/r/redstone/comments/rvzxjy/) and the [compact half adder's dust subtraction and carry masking](https://www.reddit.com/r/redstone/comments/1ubth9x/very_small_hex_half_adder/). The implementation follows the corrected formula in mrcgamer's comment. The reference computes excess separately for carry and sum, gives both outputs dust pads and uses three copies of each input. Hexwire shares that calculation and the inputs. The reconstruction uses a comparator side input for masking in place of the described target block.
- **Outside the benchmark** are [a stackable adder with carry-in](https://www.reddit.com/r/redstone/comments/1ll9jpi/) and the [Logical Redstone Archive's 16-digit carry-cancel adder](https://mattbatwings.github.io/lra/archives/ADD012-Hexadecimal-Carry-Cancel-Adder-hex-cca-16nibbles/). They solve larger problems.

The two references implement published ideas in our own test layouts. The reference layouts use end portal frames with eyes as constant sources. Hexwire uses full barrels or redstone blocks. Each footprint includes input barrels and output pads. The authors’ original builds may differ in size and timing.

## Standard results

Each Hexwire build below uses one barrel per input. Footprints include the barrels and output pads. Delays are in game ticks.

| Build | Footprint | Comparators | Repeaters | Mean game ticks | Longest observed | Errors |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| [Minimum](../examples/min.nbt) | 4 × 3 | 4 | 0 | 4.688 | 6 | 0/512 |
| [Maximum](../examples/max.nbt) | 5 × 1 | 2 | 0 | 1.840 | 2 | 0/512 |
| [Absolute difference](../examples/abs.nbt) | 4 × 4 | 6 | 0 | 3.672 | 4 | 0/512 |
| [Carry](../examples/carry.nbt) | 4 × 3 | 3 | 1 | 3.695 | 8 | 0/512 |
| [Sorter](../examples/sort.nbt) | 4 × 6 | 6 | 0 | 3.934 | 6 | 0/512 |
| [Carry and excess over 16](../examples/overflow.nbt) | 3 × 5 | 3 | 1 | 4.938 | 8 | 0/512 |
| [Capped sum](../examples/sat_add.nbt) | 3 × 5 | 5 | 0 | 4.535 | 8 | 0/512 |
| [Capped sum and excess](../examples/split_add.nbt) | 6 × 4 | 6 | 0 | 5.617 | 8 | 0/512 |
| [Sum and carry](../examples/adder.nbt) | 7 × 5 | 9 | 1 | 7.789 | 10 | 0/512 |
| [Sum and carry with external carry tap](../docs/guide.md#addition-with-carry-output) | 8 × 5 | 9 | 2 | 7.813 | 10 | 0/512 |

### One sorter or two circuits

The paired test compared the sorter with running the minimum and maximum builds side by side. The two independent circuits are ready when both outputs settle, so the probe takes the larger delay on each trial. The sorter averaged 3.934 ticks versus 4.723 for the separate circuits and finished sooner in 328 trials, tied in 31 and took longer in 153. Both options use six comparators and peaked at six ticks. The sorter uses one pair of input barrels in a 24-cell footprint. The two independent rectangles total 17 cells before separation and wiring and use two pairs of barrels.

### Addition and player references

| Reconstructed reference | Footprint | Comparators | Repeaters | Mean game ticks | Longest observed | Errors |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Capped sum | 4 × 4 | 5 | 0 | 4.535 | 8 | 0/512 |
| Sum and carry | 8 × 9 | 11 | 1 | 7.172 | 10 | 0/512 |

The Hexwire capped adder tied the reconstruction on all 512 trials. Its 3 × 5 rectangle uses one fewer floor cell and is one block longer.

The Hexwire half adder uses 35 floor cells versus 72 for the reconstruction, and one pair of input barrels versus three. It tied on 358 trials and took longer on 154.

The 7 × 5 measurements use the interior carry pad. The external tap adds a repeater under the eastern edge and dust outside, with an extra layer of supports. In a separate build in the same world, measuring that dust tied the interior pad on 506 trials and took longer on six.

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
