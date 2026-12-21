# Carry-cancel hex addition

[Four-digit structure](../examples/cca4.nbt) · [Layer plan](../examples/cca4.svg) · [Loading structures](guide.md#load-a-structure)

```sh
cargo run --release --locked -- cca --slices 4 --nbt target/cca.nbt --svg target/cca.svg
python verification/run.py --cca
python verification/run.py --cca --stress
```

To export individual flags, try `design generate cancel --inputs wire` or `design generate propagate --inputs wire --flow`. The latter shares the adder’s input stage and exposes a separate propagate pad. Standalone propagate uses the spatial search included by default.

Choose one through four digits with `--slices` (default four). Both exports include the entire adder. Use the existing `design full-sum full-carry --inputs wire --tile y:4 --slices N` for ripple addition.

## Connecting a computer

Drive each west input stone with a comparator. Supply one hex digit per blue A and orange B pair and drive the single lime Cin with 0 or 15. Read the east gold-backed dust with comparators. Digits run bottom to top, least significant first. Cout is 0 or 15. Wait for the outputs to settle before latching them.

Coordinates are local to the unrotated structure, with X east, Y up, Z south and digit index i starting at zero.

| Port | X | Y | Z |
| --- | ---: | ---: | ---: |
| A | 0 | 3 + 4i | 1 |
| B | 0 | 3 + 4i | 4 |
| Cin | 0 | 1 | 6 |
| Sum | 15 | 4 + 4i | 4 |
| Cout | 15 | 4 × digits | 0 |

For example, set A to `0x12FF`, B to `0xED00` and Cin to 15. All four sums should read zero and Cout should read 15. On the top layer Cout scans before the highest sum.

## How the carry crosses four digits without extra game ticks

[The synthesizer](../src/cca.rs) searches eight sum comparator settings on a fixed two-branch layout against the 512-row full-adder tables. For a digit total T = A + B, it shares the magnitudes max(T − 15, 0) and max(15 − T, 0) between the sum and the bus. Both magnitude comparators must subtract so a tie leaves both lines off. Repeaters convert positive magnitudes to strength 15. For just the final flag, see [experimental carry and borrow](instant.md).

| Target | When active | Action |
| --- | --- | --- |
| `generate` (alias `carry`) | T > 15 | Drive the generate line |
| `propagate` | T = 15 | Leave both lines alone |
| `cancel` | T < 15 | Drive the cancel line |

Both dust lines climb glass steps. Cin starts on the generate line at Y = 1. Digit i injects cancel at Y = 2 + 4i or generate at Y = 3 + 4i. Each step costs one strength. The most recent active source wins, so subtracting cancel from generate gives a positive signal exactly when the carry is set. The last tap is 14 hops from Cin. A fifth digit would need another span.

Each slice reads the lines before and after injection. Its low branch inverts the carry-adjusted deficit and is suppressed by Cout. Its high branch subtracts 1 from the excess only when the incoming carry is clear. The branches merge on the sum pad. Only the passive climb adds zero game ticks. Source repeaters, decoders and sum logic still take time.

## Verification

Rust varies every A, B and external Cin at each position with all combinations of representative generate, propagate and cancel pairs elsewhere. It checks every output in 55,296 four-digit cases. An exhaustive four-digit sweep would require 2³³ input words.

Vanilla Java 26.4.1 ran the six builds together, reversing drive order each trial. Every eight trials include a Cin toggle through all propagates, four forced generate or cancel positions, and two random words. Shorter builds take the low digits. This workload emphasizes long carries and differs from the general two-slice suite.

All passed 512 standard and 2,016 stress trials, including the standard prefix. The probe checks every ladder dust strength against the live injecting repeaters every game tick, including transients. All 10,450,944 stress readings matched. Delay starts after the external comparator's two game ticks and ends when all pads stay correct for the remainder of the 72-tick window.

| Build | X × Y × Z | Comparators + repeaters | Standard mean / peak | Stress mean / peak |
| --- | --- | ---: | ---: | ---: |
| [CCA 1](../verification/fixtures/cca1.nbt) | 16 × 5 × 7 | 22 + 7 | 13.223 / 18 | 13.142 / 18 |
| [CCA 2](../verification/fixtures/cca2.nbt) | 16 × 9 × 7 | 44 + 12 | 15.402 / 18 | 15.457 / 18 |
| [Ripple 2](../verification/fixtures/tiled2_full_adder.nbt) | 10 × 11 × 12 | 28 + 18 | 17.965 / 30 | 18.069 / 32 |
| [CCA 3](../verification/fixtures/cca3.nbt) | 16 × 13 × 7 | 66 + 17 | 16.906 / 18 | 16.868 / 18 |
| [CCA 4](../examples/cca4.nbt) | 16 × 17 × 7 | 88 + 22 | 17.023 / 18 | 17.005 / 18 |
| [Ripple 4](../verification/fixtures/tiled4_full_adder.nbt) | 10 × 19 × 12 | 56 + 36 | 29.543 / 46 | 29.655 / 46 |

Four-digit CCA settled sooner on 1,826 stress trials, tied on 76 and took longer on 114. At two digits the counts were 1,055, 309 and 652. The four-digit build saves eight floor cells but needs six more blocks east to west and 18 more devices. These are paired comparisons with Hexwire's ripple layouts. Timing can vary with block update order and the adder can glitch before settling.
