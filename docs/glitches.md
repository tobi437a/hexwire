# Reducing output glitches

Use `design --glitch-free` when extra output changes matter more than device count. The search can spend spare devices on delay matching. Use `--max` to cap the total and `--depth` to limit the longest chain.

```sh
cargo run --release -- design carry --2d --glitch-free --nbt low_carry.nbt
cargo run --release -- design full-sum full-carry --3d --glitch-free --svg low_stack_full_adder.svg --nbt low_stack_full_adder.nbt
```

**Read the reported counts before connecting a latch.** The CLI still exports the best candidate when glitches remain and prints a warning. A zero count covers only the tested transitions and update orders. It cannot rule out pulses within a game tick, skewed input arrivals, or effects from downstream circuitry. With `--slices`, the score covers one slice.

## What counts

Each pad may change once when its old and new strengths differ. A pad that should hold steady gets no free change. For example, `3 → 7 → 12` has one extra change and `0 → 15 → 0` has two. Both count as one affected trial. If Sum and Carry each change once at different times to reach their new strengths, that alone counts as zero. A bus can still show a mixed value before both pads settle.

Hexwire ranks by affected trials, then extra changes summed over all pads, then the default device, timing and size criteria. Choose only one of `--glitch-free`, `--fast` and `--compact`.

- The [simulator](../src/settled.rs) starts from the settled previous input, samples at tick zero and after every two-game-tick diode step for 512 transitions. The physical simulator queues each change in arrival order within its priority. With `--glitch-free`, a second run reverses the order of device checks between dust updates. It uses the worse pair of glitch counts from the two runs. Latency uses the normal order.
- The bounded search keeps the ordinary winner in contention. It tries [compare-mode buffers](../src/design/delay.rs) on shorter paths into gates and dust merges. Each adds one redstone tick (two game ticks) and preserves analog levels. The [composer](../src/compose.rs) also tries both sum polarities, delayed carry-in readers and short repeater chains on dust runs. It checks every winning layout against all 256 or 512 input states.

## Measured in vanilla Java 26.4.1

The [GameTest probe](../verification/README.md#reproduce) drives paired barrel-input builds in the same ticks with alternating drive order. Each cell below shows the ordinary build → `--glitch-free` for the same placement mode. All final outputs passed. The 2,016 stress trials include the 512 standard trials.

| Target and mode | Devices | Affected / 512 | Extra changes / 512 trials | Affected / 2,016 | Extra changes / 2,016 trials |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Carry](../verification/fixtures/low_carry.nbt) `--2d` | 4 → 5 | 42 → 0 | 84 → 0 | 65 → 0 | 130 → 0 |
| [Half adder](../verification/fixtures/low_adder.nbt) `--2d` | 11 → 12 | 349 → 296 | 546 → 537 | 913 → 809 | 1,355 → 1,337 |
| [Full adder](../verification/fixtures/low_full_adder.nbt) `--2d` | 23 → 24 | 402 → 394 | 706 → 717 | 1,523 → 1,512 | 2,609 → 2,718 |
| [Full adder](../verification/fixtures/low_stack_full_adder.nbt) `--3d` | 20 → 21 | 349 → 247 | 614 → 353 | 1,326 → 955 | 2,283 → 1,353 |
| [Full subtractor](../verification/fixtures/low_stack_full_subtractor.nbt) `--3d` | 18 → 22 | 222 → 222 | 307 → 291 | 887 → 887 | 1,237 → 1,185 |

| Structure | X × Y × Z | Standard mean ticks | Stress mean ticks | Peak ticks, both | Stress faster / tied / slower |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Carry](../verification/fixtures/low_carry.nbt) | 4 × 2 × 3 | 3.680 → 3.336 | 3.260 → 3.297 | 8 | 481 / 1,026 / 509 |
| [Half adder](../verification/fixtures/low_adder.nbt) | 6 × 2 × 6 | 7.781 → 8.262 | 7.647 → 8.157 | 10 | 127 / 1,256 / 633 |
| [Planar full adder](../verification/fixtures/low_full_adder.nbt) | 13 × 2 × 11 | 15.609 → 16.168 | 15.277 → 15.872 | 20 | 213 / 1,110 / 693 |
| [Spatial full adder](../verification/fixtures/low_stack_full_adder.nbt) | 11 × 3 × 9 | 14.320 → 14.367 | 14.047 → 14.274 | 20 | 172 / 1,464 / 380 |
| [Spatial full subtractor](../verification/fixtures/low_stack_full_subtractor.nbt) | 11 × 3 × 8 | 9.453 → 11.027 | 9.401 → 10.973 | 16 | 0 / 1,301 / 715 |

The 3D full adder reduced affected stress trials by 28% and extra changes by 41%. In 2D the full adder had 11 fewer affected trials but **109 more extra changes**. The full subtractor spent four extra repeaters without reducing the number of affected trials. Prefer the ordinary versions of those two builds if timing matters.

For the 3D full adder with delay matching, the simulator and the standard suite both counted 247 affected trials and 353 extra changes. The previous simulator predicted 353 affected trials. Vanilla can resolve simultaneous updates differently from either simulated order. Test the exported circuit in its intended orientation and wait for both outputs to settle.
