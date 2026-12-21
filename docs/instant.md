# Instant wire experiments

Use `instant` to build a standalone link. The normal design, import and optimization commands never select these experiments. All sizes include supports. All times below are **game ticks**.

```sh
cargo run --release --locked -- instant bus --span 12 --min 4 --nbt target/bus.nbt --svg target/bus.svg
cargo run --release --locked -- instant borrow --slices 4 --raw --litematic target/borrow.litematic
cargo run --release --locked -- instant hybrid --nbt target/gate.nbt
python verification/run.py --instant
python verification/run.py --instant --stress
```

All eight commands accept `--nbt`, `--litematic` and `--svg`. [Load the structure](guide.md#load-a-structure) in empty space. Strongly power the marked stones. Use 0 or 15 for binary signals. Read gold-backed dust with comparators, keeping other dust away from the pads.

## Choose a link

- **Three destinations** · `bus --span N --min S` takes one binary A on blue. Each pad is N steps from A, counting the fork. N is 3–47, S is 1–14. The first dust gets 15 and the others lose one per hop. The builder places the fewest repeaters on this straight trunk that still leave at least S at all three taps. It keeps the fork and taps passive. A repeater can follow 15 dust, so placing each one as far along as possible maximizes remaining reach. `--buffered` forces one at the entrance. The default 12-step line reaches strength 4 in the same tick. Asking for 14 costs two ticks.
- **Carry and borrow** · `carry` reports A + B + Cin ≥ 16ⁿ. `borrow` reports A < B + Bin. Choose `--slices 1..4` (default four). Feed A and B on blue and orange from the west, low digits at the bottom. Mount a lever on the west face of the recessed lime-marked input stone, or drive it strongly from the west. High counts as one. For example, 0xFFFF + 0 flips carry with Cin, and 0x1234 − 0x1234 flips borrow with Bin.
- **Faster flag readout** · Both flags share the [carry-cancel ladders](cca.md). Carry compares B with 15 − A, borrow compares B with A. A tie propagates the lower digit’s decision. Only the top deck decodes the flag. `--raw` omits the final repeater, saving two ticks and one block of width. Treat **any positive value** as true. A four-digit propagation can leave strength 1, so read directly. The default restores 15. Neither variant produces sum or difference digits. The four-digit builds use 34 devices in 11 × 17 × 5 for carry and 11 × 17 × 4 for borrow. The raw versions use 33.
- **Binary control of arithmetic** · `hybrid` outputs max(A − B, 0) when C is low and clears it when C is high. Drive A from the west, B from the south and C from the north. Dust carries C directly to the second subtractor. Use `--buffered` to insert a repeater on C when changing operands at the same time.
- **Comparator priming** · `prime` exports a comparator with a binary A input. One tick before a known edge, switch A to the opposite level and back within the same tick. The pending comparator update samples the real edge a tick sooner. The pulse source is external. Without advance notice the same comparator takes two ticks. Counting from the start of priming also takes two.
- **Edge pulses** · `observer` watches dust. `rail --span 1..9` watches the last powered rail (default nine). The rails follow A immediately. The observer produces a two-tick pulse on each sufficiently spaced change. A pulse alone does not encode the new level.
- **Mechanical relay** · `piston --stages 1..12` chains sticky pistons and redstone blocks. Leave one empty extension space per stage. Retraction can unpower the entire chain in a single block-event phase. The measured falling delay was one tick, even with three stages. Activation took three ticks per stage. Short pulses can leave blocks behind. Test in a disposable world.

## Vanilla measurements

The table measures isolated input edges on Java 26.4.1. On the flags all digits propagate. On the hybrid A = 13 and B = 4 stay fixed. Rise and fall refer to the **input**. For observers the delay ends when the corresponding pulse begins. Gap is the shortest reliable low interval after a 20-tick high. Period is the shortest reliable high + low cycle with equal halves. Divide 20 by period for cycles per second at 20 TPS.

| Command or control | Rise | Fall | Gap | Period | Cycles/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| `bus` | 0 | 0 | 1 | 2 | 10 |
| `bus --buffered` or `bus --min 14` | 2 | 2 | 2 | 4 | 5 |
| `carry` or `borrow`, one or four digits | 4 | 4 | 2 | 4 | 5 |
| `carry --raw` or `borrow --raw`, four digits | 2 | 2 | 2 | 4 | 5 |
| Ordinary comparator | 2 | 2 | 2 | 4 | 5 |
| `prime` with advance pulse | 1 | 1 | 2 | 4 | 5 |
| `observer` or `rail` | 2 | 2 | 4 | 8 | 2.5 |
| `piston --stages 1` | 3 | 1 | 3 | 6 | 3.33 |
| `piston --stages 3` | 9 | 1 | 3 | 18 | 1.11 |
| `hybrid` | 2 | 2 | 2 | 4 | 5 |
| `hybrid --buffered` | 4 | 4 | 3 | 6 | 3.33 |

The standard and stress runs passed at these rates across all 204 placements. Faster inputs did fail. For example, the buffered bus missed the required waveform in 756 of 768 stress cycles at period 2. The passive bus passed all 768. No rotation or location changed the measured edge delays or reliable rates.

### When all inputs change

The following stress results count trials with extra pad changes out of 512 in each order. Peak includes the testbench’s two-tick analog readers. All final outputs were correct at all 12 placements per configuration. The counts in each column were identical across placements.

| Four-digit flag or arithmetic gate | Peak | A first | C first |
| --- | ---: | ---: | ---: |
| Carry | 14 | 60 | 61 |
| Carry, raw | 12 | 58 | 58 |
| Borrow | 14 | 102 | 100 |
| Borrow, raw | 12 | 66 | 66 |
| Hybrid | 6 | 106 | 106 |
| Hybrid, buffered | 6 | 0 | 0 |

A two-tick control response is useful when the data is already stable. If the operands and control change together, the buffered hybrid had fewer glitches with the same six-tick peak. The raw flags save a repeater and two ticks, but a change between two positive strengths also counts as a pad change.

## What the tests cover

[Rust](../src/instant.rs) checks all 630 span and minimum-strength pairs, all 512 hybrid rows and 55,296 digit cases for each four-digit flag variant. The flag test varies every digit with all combinations of generate, propagate and cancel at the other positions. It checks the raw flag as a bit. The Java test independently checks exact raw strengths.

[GameTest](../verification/InstantProbe.java) loads 17 fresh NBT configurations at four rotations and three positions each. Two positions are inside a chunk and one crosses a loaded chunk boundary. The probe pulls wall levers on the binary ports and samples immediately, then every game tick. Zero means visible in the same callback. It also pulls on and off in one callback, checking the passive bus pads, ladder taps and rail states between changes.

Each placement runs one slow reference and 12 reset and 12 clock settings. Each setting repeats eight cycles in standard or 64 in stress. The test compares the full output waveform with the isolated delays, including the final return to idle. Merged or missing pulses fail that setting. Trials alternate drive order. The probe reloads the piston structures between settings, never between cycles. Shorter settings deliberately probe failure. The reported operating range must pass.

The arithmetic test separately changes operands and control together. It replays 64 or 512 transitions per order, restoring the starting word between drives and alternating which order goes first. A then B from low to high with C last is paired with C first then B and A from high to low. Each window lasts 24 ticks, including two ticks for the external analog readers. A lever drives C directly.

See `target/instant.csv` for each placement, its edge delays, mixed-input peak and glitch trials by drive order, and failed cycle counts for low intervals and half-periods 1 through 12. The next run replaces the file. A glitch trial has more than one output change. The probe samples game ticks and can miss shorter transients outside the explicit same-tick checks.

These measurements cover the listed lengths, placements and input schedules. They do not establish safe rates for arbitrary loads, unloaded chunks, other game versions or mod placement.
