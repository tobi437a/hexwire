# Hexwire

Hexwire searches for small analog redstone circuits in Rust. Each wire carries a number from 0 to 15. Give it a two-input truth table and it searches comparator networks in order of gate count, breaking ties by depth. It can also build a two-output 4-bit adder and export structures for Minecraft Java Edition 1.21.1.

## Try it

Use stable Rust with Cargo and run these commands from the repository root.

```sh
cargo run --release -- solve sat-add
cargo run --release -- solve --table examples/min.hex
cargo run --release -- solve carry --max 5
cargo run --release -- adder --nbt adder.nbt
```

For saturating addition, the search finds the following circuit.

```text
g1 = sub(15, A)
g2 = sub(g1, B)
g3 = sub(15, g2)
```

Here `sub(r, s)` returns `max(0, r - s)`. The middle gate computes the distance from the sum to 15, clamped to zero, so the final gate returns `min(A + B, 15)`. The other primitive, `cmp(r, s)`, passes through the rear strength when it is at least the side strength and returns zero otherwise. See [comparator behavior and block states](https://minecraft.wiki/w/Redstone_Comparator).

### Search targets

| Target | Output | Minimum logical gates | Depth |
| --- | --- | ---: | ---: |
| `sub` | A minus B, clamped at zero | 1 | 1 |
| `cmp` | A if A ≥ B, else 0 | 1 | 1 |
| `complement` | 15 − A | 1 | 1 |
| `min` | smaller input | 2 | 2 |
| `excess` | max(0, A + B − 15) | 2 | 2 |
| `sat-add` | min(15, A + B) | 3 | 3 |
| `max` | larger input | 4 | 3 |
| `abs` | absolute difference | 5 | 4 |
| `carry` | 15 if A + B ≥ 16, else 0 | 5 | 5 |
| `wrap` | (A + B) mod 16 | >6 | unknown |

These bounds apply to a single-output, acyclic network with two-input comparators, free fan-out, lossless edges and sources A, B, 0, 1 and 15. They exclude dust merges, wire decay and physical routing costs. Depth counts comparator stages along the longest path.

The default budget is four gates. Use `--max N` for 0 through 6. A budget miss returns a nonzero exit code. For a custom function, supply 256 hexadecimal digits, ordered by A then B. Each row in [min.hex](examples/min.hex) fixes A and sweeps B from 0 to 15. Whitespace is ignored.

### Addition with carry output

`adder` synthesizes a sequence of intermediate truth tables. Each search can reuse all earlier signals. The stages compute the saturated sum, excess over 15, carry, excess over 16, then the wrapped sum. This yields **10 logical comparators at depth 7**. The decomposition is hand-selected, so global minimality remains open.

For example, 9 + 7 produces sum 0 and carry 15. With 15 + 15 the sum is 14 and carry is 15. Carry uses full signal strength for true.

This is a hexadecimal half adder. It has no carry input. The exported [6 × 6 build](examples/adder.nbt) needs **one barrel for A and one for B**. The printed comparator network is a logic model. For export, a separate [layout search](src/joint.rs) targets the same two truth tables with dust and repeaters available.

The top layer looks like this with north at the top. Arrows point toward the output of each device.

```text
--  ..  S>  ##  ..  --
..  S^  C^  15  S>  SUM
C^  15  ##  --  R^  C^
##  --  B   S>  ..  ..
A   ##  C>  S^  Rv  --
--  --  --  15  OUT --
```

`S` means subtract, `C` compare, `R` one-tick repeater, `15` full barrel, `##` smooth stone, `..` dust and `--` air. SUM and OUT are dust on gold blocks for the wrapped sum and carry respectively. A is on blue concrete and B on orange. Use smooth stone under the remaining components.

The search starts with a hand-designed output stage. One branch computes how far the total falls short of 15, the other how far it exceeds 15. When the total is 16 or more, the carry suppresses the first branch and a two-piece dust path reduces the excess by one. The solver tries different input orders, turns, buffers and through-block barrel reads. It pairs branches by matching barrel coordinates, rejects interference and checks all 256 inputs. It minimizes comparator plus repeater count, then footprint, then occupied cells within this family of candidates.

## Headless Minecraft results

The examples use the Java 1.21.1 structure format (DataVersion 3955). The game tested here was **Java Edition 26.4.1**, which loaded those files directly through its template manager. Compatibility with the 1.21.1 game itself remains untested.

### Player designs and comparison limits

- **Capped addition** uses [ReddinX's three-subtractor method](https://www.minecraftforum.net/forums/minecraft-java-edition/redstone-discussion-and/redstone-creations/2577457-3x3-4-bit-analog-adder). The test adds two barrel readers and a dust output.
- **Sum and carry** uses a reconstruction based on [mrcgamer and Cferliga's two branches](https://www.reddit.com/r/redstone/comments/rvzxjy/) and the [compact half adder's dust subtraction and carry masking](https://www.reddit.com/r/redstone/comments/1ubth9x/very_small_hex_half_adder/). I used the corrected formula in mrcgamer's comment. The reference computes excess separately for carry and sum, gives both outputs dust pads and uses three copies of each input. Hexwire shares that calculation and the inputs. The reconstruction uses a comparator side input for masking in place of the described target block.
- **Outside the benchmark** are [a stackable adder with carry-in](https://www.reddit.com/r/redstone/comments/1ll9jpi/) and the [Logical Redstone Archive's 16-digit carry-cancel adder](https://mattbatwings.github.io/lra/archives/ADD012-Hexadecimal-Carry-Cancel-Adder-hex-cca-16nibbles/). They solve larger problems.

The two references implement published ideas in our own test layouts. All measurements include the input and output connections. The reference layouts use end portal frames with eyes as constant sources. Hexwire uses full barrels or redstone blocks. The numbers describe these specific implementations, so they cannot establish a record against the authors' original builds.

| Build | Footprint | Comparators | Repeaters | Mean game ticks | Longest observed | Errors |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Capped, hand-built reference | 4 × 4 | 5 | 0 | 4.535 | 8 | 0/512 |
| Capped, original Hexwire | 4 × 5 | 6 | 0 | 5.941 | 10 | 0/512 |
| Capped, current Hexwire | 4 × 4 | 5 | 0 | 4.535 | 8 | 0/512 |
| Sum and carry, original Hexwire | 9 × 16 | 28 | 0 | 14.180 | 18 | 0/512 |
| Sum and carry, previous Hexwire | 7 × 14 | 18 | 2 | 10.297 | 12 | 0/512 |
| Sum and carry, reconstructed reference | 8 × 9 | 11 | 1 | 7.172 | 10 | 0/512 |
| Sum and carry, current Hexwire | 6 × 6 | 9 | 2 | 8.215 | 10 | 0/512 |

The capped adder tied the reconstruction in all 512 trials. For sum and carry, Hexwire used half the reference footprint and settled about one game tick later on average. It finished sooner on 70 trials, tied on 141 and took longer on 301. Compared with [the previous 7 × 14 build](verification/before/v2_adder.nbt) it finished sooner on 357, tied on 143 and took longer on 12.

To reproduce, install vanilla Java Edition 26.4.1 through the launcher, JDK 25 and Python 3.11+. Run `python verification/run.py` from the repository. Use `--minecraft PATH` and `--jdk PATH` for custom installation roots. The script runs the installed game code locally in a temporary world under `target`. The console log is written to `target/gametest.log`. No Minecraft binaries are distributed.

The [probe](verification/Probe.java) places all seven builds in the same GameTest world, allows 40 ticks to settle and applies the same input pair to all builds within each tick, reversing build order on alternate trials. It verifies barrel levels and reads actual output dust power every game tick. Delay is the first tick from which all outputs stay correct for the remainder of a 36-tick window. An unchanged correct output can score zero. The test visits every input pair in two shuffled orders. This samples transitions and does not guarantee glitch-free operation, a worst-case bound across every transition or a sustainable clock rate.

Run `python verification/run.py --stress` to include transitions between every pair of states summing to 15 and 16 in both directions, plus sweeps that change one input at a time. All seven builds passed all 1,520 trials each. These include the standard 512 trials.

## Load a structure

The repository includes two gzip-compressed [Java structure files](https://minecraft.wiki/w/Structure_file).

| File | Size (X × Y × Z) | Outputs |
| --- | --- | --- |
| [sat_add.nbt](examples/sat_add.nbt) | 4 × 2 × 4 | saturated sum |
| [adder.nbt](examples/adder.nbt) | 6 × 2 × 6 | wrapped sum, carry |

1. In a Java 26.4.1 test world, put the file under `generated/hexwire/structure/` in the world folder. Java 1.21.1 uses `generated/hexwire/structures/`. Load `hexwire:adder` or `hexwire:sat_add` with a [structure block](https://minecraft.wiki/w/Structure_Block) in Load mode. Use an empty area with clearance on every side. Unoccupied cells in the template leave existing blocks in place.
2. Set **A** on blue concrete and **B** on orange concrete. Empty barrels give 0 and full barrels give 15. Leave all barrels named **15** full.
3. After the circuit settles, inspect the power of the dust on gold blocks. With no rotation the northern output is sum and the southern one is carry. As a smoke test, fill every A and B barrel completely and expect 14 and 15 on the two-output adder.

The exporter substitutes a full barrel where a redstone block would power an adjacent comparator by accident. It also recognizes a three-comparator chain that converts any positive power to 15 and replaces it with a single repeater when fed by another gate.

The general single-output router works backward from its output. It tries either side port and inserts straight buffers to resolve collisions. It can copy shared branches, including input barrels, to avoid signal loss. The router can fail within its search budget and requires a logical comparator at the output. Shared inputs and deliberate dust attenuation are currently specific to the half adder.

## Implementation and checks

- [Search](src/search.rs) packs 256 rows into four bit planes. A bitwise borrow chain computes subtraction and comparison. Iterative deepening uses fixed-size stack storage. It skips duplicate functions, interchangeable gate orderings and prefixes with too many disconnected outputs to finish.
- [Verification](src/specs.rs) evaluates each result with scalar arithmetic on all 256 pairs. Before export, [the layout checker](src/layout.rs) follows the placed blocks and their directions to evaluate the same input space again.
- [Tests](tests/cli.rs) cover CLI failures, custom input and decompressed structure fixtures. Unit tests cross-check the search against unpruned enumeration through two gates.

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

Next steps are latency-aware layout scoring, generalizing shared wiring beyond the half adder and exploring 3D placement. For performance experiments on a busy machine, build both variants first, warm up, interleave paired runs in alternating AB/BA order on identical inputs and report paired ratios with dispersion. Recheck outputs and search counts before interpreting timing differences.
