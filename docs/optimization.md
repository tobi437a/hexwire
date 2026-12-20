# Choosing a circuit

Use `--optimize` to shrink an untiled design. Use `--pareto` to compare builds, including intermediate rewrites. Both switches work with built-in targets and custom tables. Ordinary commands keep their previous search and export choices.

```sh
cargo run --release --locked -- design carry --2d --pareto
cargo run --release --locked -- design carry --2d --pareto --pick 2 --nbt carry.nbt --svg carry.svg
cargo run --release --locked -- design alu-mix --3d --inputs wire --flow --optimize --nbt mix.nbt
```

For planar carry, row 1 uses four devices. Row 2 uses five in the same 4 × 3 floor, lowering estimated mean delay from 3.680 to 3.336 game ticks. Both peak at eight. The second row had no simulated glitches in the sample. This does not guarantee safe latch timing.

## Reading the choices

- The star marks the build used for the report, SVG and NBT. The default is row 1. Repeat the same options with `--pick N` to choose another. Changing constraints or priorities can reorder the rows.
- Hexwire searches for fewer devices, lower latency, smaller floor area and fewer glitches. It also tries the compact ranking, which favors area at equal device count. Automatic geometry considers both planar and spatial searches. This can take longer than a single search.
- A build leaves the list if another is at least as good on **every** measured cost and better on one. Costs are device count, peak and total game ticks, floor area, height, glitch trials and extra pad changes. Equal cost vectors share a row. One row can win every category.
- Timing uses 512 simulated transitions, or 1,024 for four modes. Glitches use the worse of two simulated update orders. The search is bounded. The list compares candidates it found, with no global optimality guarantee.

## How local replacement works

The [rewriter](../src/physical/rewrite.rs) starts with placed blocks. It follows actual drivers back through dust and powered stone, collecting connected groups of up to five devices. This also works on large composed layouts without saved equations.

1. Compute the settled signal at every device and output over the complete input table.
2. Try shorter routes in the same occupied positions. Replace groups with stone or dust, optionally retaining a comparator or repeater at an end and trying both comparator modes.
3. Recompile connectivity and reject invalid supports, backfeeding, feedback or mismatched signals. Every device outside the group and every pad must retain its settled value for every input row. This covers reachable combinations of boundary signals. A replacement is specific to its surrounding circuit.
4. Simulate both update orders on the whole board. Accept only strictly smaller networks improving the chosen ranking. Rebuild the groups and repeat until a pass accepts nothing.

Above 512 devices the search batches alternating straight comparator bypasses to avoid rebuilding a full ROM for every block. The same end-to-end checks apply. Rewrites keep the dimensions and port positions of their starting board. They can make glitches worse. The [mixed ALU measurements](alu.md#combining-arithmetic-and-comparisons) show why it helps to keep alternatives.

## Logical search

```sh
cargo run --release --locked -- solve sat-add --sat --max 3
cargo run --release --locked -- solve wrap --beam --max 12
```

All three methods use A, B, 0, 1 and 15, one output, lossless connections, free fan-out and compare or subtract gates. The default limit is four. Each returned network is checked independently on all 256 rows.

- Default enumeration minimizes count and then depth through six gates.
- [SAT](../src/search/sat.rs) checks counts in ascending order through six. It encodes gate modes and pins once, adding input rows as counterexamples disprove candidates. Unsatisfiability even on a subset rules out that count. For capped addition it proves a lower bound of three and returns a three-gate circuit. SAT does not minimize depth.
- [Beam search](../src/search/beam.rs) supports bounds through 12 gates. It retains up to 96 new signals per round based on agreement with the target or its complement. A meet-in-the-middle step indexes side inputs on positive target rows and checks exact subtraction on all rows, including zeros. Bounded equality saturation explores equivalent subtraction orders and symmetric minimum expressions before extracting a shared network. A miss establishes no lower bound.

For a single 256-row target, optimized design also tries routing the beam result with the same input and placement constraints. Logical gate counts exclude readers, power loss and routing. A logical solution alone cannot be exported as a structure.
