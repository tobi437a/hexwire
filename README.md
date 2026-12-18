# Hexwire

Hexwire searches for small redstone circuits in Rust and exports them as Minecraft Java structures. Each input carries a number from 0 to 15.

Try the [6 × 6 adder](examples/adder.nbt) with one barrel per input. Set each barrel to signal strength 9 and the sum reads 2. The carry lights up to indicate another 16, giving 18 in total. The [capped adder](examples/sat_add.nbt) stops at 15.

## How does it compare?

Hexwire’s adder uses **half the floor space** of our reconstruction of a player design. It takes about **one extra game tick** to settle on average. Both took at most 10 game ticks in these trials.

| Circuit | Footprint | Comparators | Repeaters | Mean ticks | Peak ticks |
| --- | ---: | ---: | ---: | ---: | ---: |
| Sum + carry · Hexwire | **6 × 6** | 9 | 2 | 8.215 | 10 |
| Sum + carry · player reference | 8 × 9 | 11 | 1 | **7.172** | 10 |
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
```

[Search targets and build diagram](docs/guide.md) · [Benchmarks and reproduction steps](verification/README.md)
