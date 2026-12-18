# Hexwire

Hexwire designs analog redstone circuits for Minecraft Java Edition. Give it one or two functions of signal strengths A and B. It searches for the logic, places the blocks, checks all 256 input pairs and exports a build plan and a structure.

```sh
cargo run --release -- design min max --svg sort.svg --nbt sort.nbt
```

This makes a [two-number sorter](examples/sort.nbt). Set the barrels to 12 and 5 in either order. The first gold pad reads 5 and the second reads 12. The two outputs share one pair of barrels.

![Generated sorter floor plan with comparator directions and output pads](examples/sort.svg)

## Measured in Minecraft

| Function | Floor cells, before → after | Devices, before → after | Mean game ticks, before → after |
| --- | ---: | ---: | ---: |
| [Larger input](examples/max.nbt) | 20 → 5 | 6 → 2 | 6.164 → **1.840** |
| [Absolute difference](examples/abs.nbt) | 25 → 16 | 7 → 6 | 7.887 → **3.672** |
| [Smaller input](examples/min.nbt) | 12 → 12 | 3 → 4 | 4.402 → 4.688 |
| [Capped sum](examples/sat_add.nbt) | 16 → 15 | 5 → 5 | 4.535 → 4.535 |
| [Capped sum and excess](examples/split_add.nbt) | 28 → 24 | 6 → 6 | 5.617 → 5.617 |

These compare previous Hexwire exports with the new search. Devices include comparators and repeaters. The minimum circuit trades an extra comparator for removing a duplicate input barrel. All 22 configurations passed 512 timing trials and the extended 1,520-trial run in Java 26.4.1.

The [hex half adder](examples/adder.nbt) uses 35 floor cells versus 72 in our [reconstruction of a player method](verification/README.md#player-designs-and-comparison-limits). It averages 0.62 more game ticks and has an interior carry pad. Both peaked at 10 ticks in the timing trials.

[Load builds and design your own](docs/guide.md) · [Results and reproduction](verification/README.md)
