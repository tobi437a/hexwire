# Hexwire

Hexwire designs analog redstone circuits for Minecraft Java Edition. Give it one or two functions of signal strengths A and B. It searches for the logic, places the blocks, checks all 256 input pairs and exports a build plan and a structure.

```sh
cargo run --release -- design min max --svg sort.svg --nbt sort.nbt
```

This makes a [two-number sorter](examples/sort.nbt). Set the barrels to 12 and 5 in either order. The first gold pad reads 5 and the second reads 12. The two outputs share one pair of barrels.

![Generated sorter floor plan with comparator directions and output pads](examples/sort.svg)

## Measured in Minecraft

| Build | Footprint | Devices | Mean game ticks | Longest observed |
| --- | ---: | ---: | ---: | ---: |
| [Two-number sorter](examples/sort.nbt) | 5 × 4 | 5 | 3.918 | 6 |
| [Larger input](examples/max.nbt) | 5 × 1 | 2 | 1.840 | 2 |
| [Absolute difference](examples/abs.nbt) | 5 × 5 | 5 | 3.672 | 4 |
| [Smaller input](examples/min.nbt) | 4 × 3 | 4 | 4.688 | 6 |
| [Capped sum](examples/sat_add.nbt) | 3 × 5 | 5 | 4.535 | 8 |
| [Capped sum and excess](examples/split_add.nbt) | 6 × 4 | 6 | 5.617 | 8 |
| [Hex half subtractor](examples/shallow_subtractor.nbt) | 7 × 4 | 8 | 5.113 | 8 |
| [Hex half adder](examples/adder.nbt) | 6 × 6 | 11 | 7.789 | 10 |

Each build uses one barrel per input and puts every output pad on the perimeter. Devices include comparators and repeaters. These builds passed the 512-trial standard test and the 2,016-trial stress test in Java 26.4.1.

The general solver now synthesizes both the [hex half adder](examples/adder.svg) (`design wrap carry`) and the [hex half subtractor](examples/shallow_subtractor.svg) (`design wrap-sub borrow --depth 4`) directly from their truth tables. The half adder uses 36 floor cells versus 72 in our [reconstruction of a player method](verification/README.md#player-designs-and-comparison-limits) with one pair of input barrels instead of three; it averages 0.62 more game ticks and ties the peak of 10 ticks.

[Load builds and design your own](docs/guide.md) · [Results and reproduction](verification/README.md)
