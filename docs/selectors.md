# Switch between two analog operations

Drive A and B at strengths 0–15 and set the lime input C to 0 or 15. Read the one gold-backed dust pad after settling. For example, with A = 12 and B = 7 the [four-comparator circuit](../verification/fixtures/select_sat_free.nbt) gives **5** at C = 0 and **15** at C = 15.

```sh
cargo run --release --locked -- design --table examples/tables/select_sat.hex --inputs wire --3d --max 4 --nbt target/select.nbt --svg target/select.svg
```

Each [table](../examples/tables/) contains two 16 × 16 grids, first C = 0 and then C = 15. Rows select A, columns select B. The solver reads only the digits. Use [the export commands](../verification/exports.txt) for exact reproduction.

| Structure | C = 0 | C = 15 | Plan, X × Y × Z | Comparators + repeaters |
| --- | --- | --- | --- | ---: |
| [Mux](../verification/fixtures/select_mux.nbt) | A | B | [4 × 2 × 5](../verification/fixtures/select_mux.svg) | 3 + 0 |
| [Difference](../verification/fixtures/select_abs.nbt) | max(0, A−B) | absolute difference | [4 × 4 × 7](../verification/fixtures/select_abs.svg) | 5 + 0 |
| [Min/max](../verification/fixtures/select_min.nbt) | min(A,B) | max(A,B) | [11 × 4 × 6](../verification/fixtures/select_min.svg) | 19 + 2 |
| [Saturating](../verification/fixtures/select_sat.nbt) | max(0, A−B) | min(15, A+B) | [4 × 4 × 6](../verification/fixtures/select_sat.svg) | 5 + 0 |
| [Saturating, flexible ports](../verification/fixtures/select_sat_free.nbt) | max(0, A−B) | min(15, A+B) | [4 × 3 × 4](../verification/fixtures/select_sat_free.svg) | 4 + 0 |
| [Wrapping](../verification/fixtures/select_wrap.nbt) | (A+B) mod 16 | (A−B) mod 16 | [10 × 4 × 9](../verification/fixtures/select_wrap.svg) | 17 + 2 |

All six use one wire input per operand and one for C. All except the flexible build take inputs on the west and give the result on the east. Dimensions include supports. See [loading and wiring](guide.md#load-a-structure).

## How the solver shares logic

- **Saturating arithmetic** keeps the clamped difference active in both modes. A second branch subtracts the deficit below 15 from C. When C is 15, the capped sum always dominates the difference, so a dust junction selects the right result without a separate switch.
- **Wrapping arithmetic** matches columns across the two halves. The second half reorders B into (−B) mod 16. The solver routes a conditional negation into one shared adder and removes redundant carry wiring. Here C = 0 selects addition.
- **Min/max** uses the fact that the second half is always at least the first. Two stacked circuits share input stones. One computes the minimum and the other computes 15 minus the maximum. Subtracting the latter from C and merging with the minimum selects the result.

The [driver search](../src/design/select.rs) pairs partial answers by the rows they cover. It tries up to three devices per initial branch, adds masks and isolation, then routes a shortlist of graphs up to seven devices. The [spatial composer](../src/compose/select.rs) can also reverse ordered halves, match columns or stack two planar stages with aligned inputs. This fallback requires wire inputs, one 512-row analog output and no tiling. The search can miss solutions. The layouts have no optimality guarantee.

## Vanilla Java 26.4.1

The [general suite](../verification/README.md#reproduce) drives the builds together, alternating drive order. The probe checks the operations independently of the input files. Mean / peak delay is in game ticks after the external input comparator. Standard covers all 512 states. Stress includes those trials and reaches 2,016 transitions.

| Build | Standard | Stress | Stress trials with glitches |
| --- | ---: | ---: | ---: |
| Mux | 2.387 / 4 | 2.313 / 4 | 27 |
| Difference | 3.309 / 4 | 3.251 / 4 | 335 |
| Min/max | 12.449 / 14 | 12.139 / 14 | 911 |
| Saturating | 4.160 / 8 | 4.057 / 8 | 993 |
| Saturating, flexible ports | 2.660 / 6 | 2.620 / 6 | 291 |
| Wrapping | 13.555 / 16 | 13.407 / 16 | 1,560 |

All six had zero final errors. The flexible saturating build settled sooner on 1,141 stress trials, tied on 874 and took longer on one. Its port positions can require more wiring in a larger machine.

**Wait before latching.** The wrapping build changed more than necessary on 1,560 stress trials. The measured peaks cover this workload. They do not guarantee a safe clock period for every transition or world position.
