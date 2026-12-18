# Hexwire

Hexwire searches for small redstone circuits in Rust and exports them as Minecraft Java structures. Each input carries a number from 0 to 15.

Set both input barrels to strength 9. The [hex half adder](examples/adder.nbt) gives **2 and a carry** worth 16. The [split adder](examples/split_add.nbt) gives **15 and 3**, two signals that add up to 18. The [capped adder](examples/sat_add.nbt) stops at 15.

## How does it compare?

Hexwire’s half adder uses **35 floor cells versus 72** for our reconstruction of a player design. It takes **0.62 more game ticks** to settle on average. Both took at most 10 game ticks in these trials. The 7 × 5 build has an interior carry pad. A tested [underfloor connection](docs/guide.md#addition-with-carry-output) extends it to 8 × 5.

| Circuit | Footprint | Comparators | Repeaters | Mean ticks | Peak ticks |
| --- | ---: | ---: | ---: | ---: | ---: |
| Sum + carry · Hexwire | **7 × 5** | 9 | 1 | 7.789 | 10 |
| Sum + carry · player reference | 8 × 9 | 11 | 1 | **7.172** | 10 |
| Capped + excess · Hexwire | 7 × 4 | 6 | 0 | 5.617 | 8 |
| Capped · Hexwire | 4 × 4 | 5 | 0 | 4.535 | 8 |
| Capped · player reference | 4 × 4 | 5 | 0 | 4.535 | 8 |

We rebuilt the references from [ReddinX’s capped adder](https://www.minecraftforum.net/forums/minecraft-java-edition/redstone-discussion-and/redstone-creations/2577457-3x3-4-bit-analog-adder) and two player descriptions of [overflow handling](https://www.reddit.com/r/redstone/comments/rvzxjy/) and [dust subtraction](https://www.reddit.com/r/redstone/comments/1ubth9x/very_small_hex_half_adder/). These numbers measure our reconstructions, including inputs and outputs. The sum-and-carry reference uses three barrels per input.

We ran all 256 input pairs twice in the same **Java Edition 26.4.1** world. All builds passed the 512 timing trials and the extended [1,520-trial test](verification/README.md), which includes those trials.

## Try it

[Load the examples in Minecraft](docs/guide.md#load-a-structure) or use stable Rust and Cargo to search for a circuit and export your own build.

```sh
cargo run --release -- solve sat-add
cargo run --release -- solve --table examples/min.hex
cargo run --release -- adder --nbt adder.nbt
cargo run --release -- split-add --nbt split_add.nbt
```

[Search targets and build diagram](docs/guide.md) · [Benchmarks and reproduction steps](verification/README.md)
