# Four operations on one analog output

[Load the six-comparator structure](../verification/fixtures/alu_low.nbt) using the [structure instructions](guide.md#load-a-structure) or follow its [layer plan](../verification/fixtures/alu_low.svg). Point one external comparator into each marked stone. Set **A on blue** and **B on orange** to strengths 0–15. The two mode inputs take only 0 or 15. Read the dust on gold after settling.

| Mode | C on lime (`Ci`) | D on magenta | `alu4` output | A = 12, B = 7 |
| ---: | ---: | ---: | --- | ---: |
| 0 | 0 | 0 | Subtract, stopping at zero | 5 |
| 1 | 15 | 0 | Clear | 0 |
| 2 | 0 | 15 | Add, stopping at 15 | 15 |
| 3 | 15 | 15 | Pass B | 7 |

```sh
cargo run --release --locked -- design alu4 --inputs wire --3d --glitch-free --nbt target/alu.nbt --svg target/alu.svg
```

Omit `--glitch-free` to minimize device count first. Both versions use one shared input per signal and a single result. There is no carry or borrow port.

## How five comparators do four jobs

The [composer](../src/compose/alu.rs) tests whether changing one mode bit is equivalent to clearing or complementing an operand in both settings of the other bit. It checks every row before handing the reduced table to the [two-operation solver](selectors.md).

For `alu4`, one comparator computes **X = max(0, A−C)**. The other four form the same arithmetic circuit used for [selectable subtraction and addition](../verification/fixtures/select_sat_free.svg). One branch always supplies the clamped difference X−B. The other subtracts the shortfall below 15 of X+B from D. When D is high, the capped sum dominates at the dust junction. Clearing X makes those same branches produce zero or B.

The layout search tries moving the remaining ports through short chains of comparators. One extra comparator delays D so it reaches the junction closer to the new data. The six-comparator build keeps the same peak but occupies 35 floor blocks instead of 24.

## Other operations from tables

Write four 16 × 16 grids in mode order, with A selecting the row and B the column. Each character is one hex digit. Whitespace is ignored. C is the low bit and D is the high bit.

```sh
cargo run --release --locked -- design --table examples/tables/alu_arith.hex --inputs wire --3d --nbt target/arith.nbt
cargo run --release --locked -- design --table examples/tables/alu_bus.hex --inputs wire --3d --max 2 --nbt target/bus.nbt
```

| Mode | [Arithmetic table](../examples/tables/alu_arith.hex) | [Bus table](../examples/tables/alu_bus.hex) |
| ---: | --- | --- |
| 0 | max(0, A−B) | max(A,B) |
| 1 | min(15, A+B) | B |
| 2 | max(0, 15−A−B) | A |
| 3 | 15−max(0, A−B) | 0 |

The arithmetic table uses both operands in all four modes. The solver routes an absolute difference between A and D, giving A or 15−A. C selects subtraction or addition. The bus can use two subtractors feeding one dust pad. The [driver search](../src/design/select.rs) matches the rows covered by each branch across all four modes.

The solver accepts one 1,024-row wire target without tiling. It tries the shared core first, then pairs partial drivers if composition fails. Search and routing are bounded. Some tables will have no result, and a successful layout has no optimality guarantee.

## Combining arithmetic and comparisons

`design alu-mix --inputs wire --3d --flow` selects capped A+B, clamped A−B, minimum or maximum in that order. The [stacked selector](../src/synthesis/modes.rs) searches for a common input pitch and shares A, B, C and D across four planes. Two side inputs on each final subtractor silence that plane whenever either mode bit disagrees. The surviving value rises to the east pad. Each plane has its own arithmetic circuit. The [17 × 11 × 23 build](../verification/fixtures/alu_mix.nbt) uses 126 comparators and 32 repeaters.

Rust verifies all 24 permutations of these four planes. Vanilla tests the order above. Across 1,024 standard trials it settled in 47.648 mean / 60 peak game ticks and glitched on 554 trials. On 4,352 stress trials it took 38.962 / 60 and glitched on 659. The simulator counted one fewer standard glitch trial.

## Vanilla Java 26.4.1 results

Each pair ran side by side in 72-game-tick windows, alternating which build was driven first. Standard covers all 1,024 states once in shuffled order. Stress includes standard and visits all 12 directed mode changes at each fixed A,B pair, including simultaneous changes of both bits. Each pair gets a starting state and 12 transitions, bringing the total to 4,352 trials. These tests do not cover every simultaneous change of operands and controls.

| Structure | Plan, X × Y × Z | Comparators | Standard mean / peak | Stress mean / peak | Glitch trials, standard / stress | Extra changes, stress |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| [Small](../verification/fixtures/alu_small.nbt) | [6 × 3 × 4](../verification/fixtures/alu_small.svg) | 5 | 3.541 / 6 | 3.157 / 6 | 262 / 941 | 1,022 |
| [Small, delayed D](../verification/fixtures/alu_low.nbt) | [5 × 3 × 7](../verification/fixtures/alu_low.svg) | 6 | 3.541 / 6 | 3.538 / 6 | 71 / 120 | 124 |
| [Arithmetic](../verification/fixtures/alu_arith.nbt) | [4 × 3 × 7](../verification/fixtures/alu_arith.svg) | 9 | 5.379 / 10 | 4.276 / 10 | 502 / 1,244 | 1,391 |
| [Arithmetic, delayed C](../verification/fixtures/alu_arith_low.nbt) | [4 × 3 × 11](../verification/fixtures/alu_arith_low.svg) | 12 | 6.350 / 10 | 6.354 / 10 | 400 / 806 | 891 |
| [Bus](../verification/fixtures/alu_bus.nbt) | [5 × 2 × 2](../verification/fixtures/alu_bus.svg) | 2 | 1.764 / 2 | 1.593 / 2 | 0 / 0 | 0 |

All five had **zero final errors**. Delaying D settled sooner on 655 stress trials, tied on 2,183 and took longer on 1,514. Delaying C in the arithmetic build was faster on 86, tied on 2,433 and slower on 1,833. The timings are game ticks after subtracting two ticks for the external comparator. Dimensions include supports.

The probe samples the pad every game tick for 36 ticks. Delay is the first tick from which the result stays correct. A [glitch](glitches.md) is any change beyond the one needed if the starting and final values differ. **Wait for the result to settle.** The peaks and glitch counts describe these traces and positions only.

Reproduce the [exports](../verification/exports.txt) and run the [headless tests](../verification/README.md#reproduce) with a local Java Edition installation.

```sh
python verification/run.py --alu
python verification/run.py --alu --stress
python verification/run.py --check target/arith.nbt examples/tables/alu_arith.hex
```
