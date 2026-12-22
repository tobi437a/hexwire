# Analyze and optimize an existing build

[Studio](studio.md#import-and-improve-a-build) does this without a terminal. Use a standalone, feed-forward circuit. Start by checking which ports Hexwire found. Run the following from the repository root with stable Rust.

```sh
cargo run --release --locked -- analyze examples/spatial_adder.nbt --emit-tables target/adder
cargo run --release --locked -- design alu-mix --3d --inputs wire --flow --litematic target/mix.litematic
cargo run --release --locked -- analyze target/mix.litematic --verbose
cargo run --release --locked -- optimize target/mix.litematic --preserve-ports --fast --output target/fast.litematic
cargo run --release --locked -- optimize target/mix.litematic --glitch-free --output target/quiet.litematic
```

The half adder has two input barrels and two outputs. Hexwire recovers `O1_wrap.hex` and `O2_carry.hex` from the blocks. At A = 9 and B = 7, the first pad reads 0 and the second reads 15. Use the [table format](guide.md#design-cli) to inspect the other rows. A name such as `wrap` means the computed table matches a built-in function. Unrecognized functions get the name `table` and the same optimization checks.

## Selecting ports

For an unmarked build, give the positions of the actual input blocks and output dust, including the floor in Y. For example, these coordinates select the [sorter](../examples/sort.nbt).

```sh
hexwire analyze examples/sort.nbt --input A=4,1,3 --input B=3,1,2 --pad 0,1,0 --pad 4,1,0
```

- Coordinates start at the minimum corner of the region, even for a negative selection size. Output order is increasing Y, Z, X. Use the same flags for `optimize`.
- By default a barrel or solid block on blue, orange, lime or magenta concrete marks A, B, C or D. Dust on gold marks the outputs. Without input markers Hexwire can infer one or two empty barrels in scan order. Without gold it looks for one isolated dust endpoint driven directly by a diode.
- Supplying any `--input` replaces **all** automatic input choices. Likewise `--pad` replaces all automatic outputs. Check the printed assignments. Omitted blocks are internal, including barrels treated as constants.
- Choose one physical block per input and one or two dust pads. A and B span 0–15. C and D take only 0 and 15. D requires a solid block. Strongly power wire input blocks from outside the circuit. The input driver is outside the timing measurement.

## Reading the report

Dimensions include supports and empty margins. Materials count placed blocks. Each pad has a settled strength range and a structural critical path. This path adds the delays of devices along one longest dependency chain. Passive dust and stone cost zero ticks. Devices can update together or have constant inputs, so measured settling time can differ. `--verbose` lists the path nodes, every device and wire's strength range, losses from drivers to dust and all proposed edits.

Devices outside every pad's fan-in are flagged as redundant. Removing a block can still change another wire's shape. The search tries replacements in connected windows of up to five devices, checking the remaining devices and pads on every input row. It also tunes repeater delays from one to four redstone ticks. A redstone tick lasts two game ticks.

| Priority | What wins |
| --- | --- |
| Default | Fewest devices, then peak and mean game ticks |
| `--fast` | Lowest peak, then mean, then device count across both speed-first and device-first searches |
| `--glitch-free` | Fewest transitions with extra changes, then fewest extra changes and devices |

For two or four modes the report also counts glitches on every ordered mode change at each fixed A/B pair. With `--glitch-free` this check can veto a rewrite or a delay adjustment that looks good on the shuffled sample.

The search always keeps ports in place. `--preserve-ports` makes that explicit. The output must be a **new file in the same format**. The exporter keeps region placement, size, unchanged materials, pad arms and inventories, then reads the result back and verifies the layout and every settled row before saving. If no candidate wins it copies the original. This is a local search with no optimality guarantee.

## Scope and limits

- Gzipped Java structures with one palette, a single Litematic v5–7 region or a Sponge `.schem` v2–3 (saved as v3). Maximum 48 blocks per side, 8,192 non-air blocks, 512 active devices and 16 MiB compressed or decompressed. NBT depth, array and tag counts are bounded.
- Comparators, unlocked repeaters, dust, standing and wall torches, targets, redstone blocks, level-one composters, cakes, barrels, most full solid blocks (stone, wood, wool, concrete, bricks, lamps and similar), glass, glowstone and any dry top or double slab. Include the supports. Dust must match the shape computed from the included neighbors.
- Fixed barrel contents support plain wooden shovels, wooden swords, water buckets, stone, cobblestone, dirt, redstone and sticks. Unrecognized stack sizes, loot tables and item components are rejected.
- Feedback, locking, entities other than supported block entities, pending updates, waterlogged parts, unsupported blocks and repeated input markers are rejected, with positions. Replace levers and buttons by an input marker. Import one digit of a multi-digit or tiled build at a time.
- The guarantee covers declared ports and settled strengths in the model. Pulse shapes and timing can change. Outside connections, saved transient power, burnout, coordinate-dependent update order and mod placement are outside the check. Test a copy where it will be used before connecting memory.

## Vanilla results

Run `python verification/run.py --imports` and then `python verification/run.py --imports --stress`. The runner creates a fresh mixed ALU Litematic, optimizes it twice, and uses an independent Java reader to place all three in the same vanilla 26.4.1 test world. It checks each result against separate formulas for capped addition, clamped subtraction, minimum and maximum. This tests a Hexwire build. No player schematic or Litematica mod was used.

All three stayed at **17 × 11 × 23** with four wire inputs and one dust pad. All passed 1,024 standard trials and 4,352 stress trials, including every ordered mode change at fixed operands. Delays below are mean / peak game ticks, excluding the external comparator.

| Build | Comparators + repeaters | Standard delay | Glitch trials | Stress delay | Glitch trials |
| --- | ---: | ---: | ---: | ---: | ---: |
| Imported original | 126 + 32 | 47.648 / 60 | 554 | 38.962 / 60 | 659 |
| `--fast` | 85 + 16 | 38.873 / 46 | 629 | 29.288 / 46 | 1,560 |
| `--glitch-free` | 104 + 20 | 39.605 / 46 | 551 | 33.281 / 46 | 551 |

In stress, `--fast` settled earlier on 3,911 trials and later on 100. The quieter option settled earlier on 3,912 and later on none. Use the latter when extra changes matter, and still allow the output to settle. The standard Rust estimate for the fast build was 646 glitch trials versus 629 observed in vanilla. Sampling and update order limit the prediction.
