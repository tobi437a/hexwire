# Write a Hexwire program

Save an expression in a UTF-8 `.hw` file. This [proximity detector](../examples/programs/near.hw) lights up when A and B differ by at most two.

```text
output enabled = abs(A - B) <= 2
```

```sh
cargo run --release --locked -- compile examples/programs/near.hw --inputs wire --3d --torches --nbt near.nbt --svg near.svg --emit-tables target/near
python verification/run.py --check near.nbt target/near/O1_enabled.hex
```

The [six-device structure](../verification/fixtures/within_two.nbt) uses five comparators and a torch. With A = 4 and B = 6 the gold pad reads 15. Change B to 7 and it settles at 0. See the [layer plan](../verification/fixtures/within_two.svg). The compiled circuit passed 512 vanilla trials with a mean of 2.613 game ticks, a peak of 6 and no observed glitches. Without `--torches` the compiler looks for a torchless design.

## Switching operations

[This program](../examples/programs/alu.hw) reproduces the [mixed ALU](alu.md#combining-arithmetic-and-comparisons). Drive C and D at 0 or 15. For mode 2, turn on D only.

```text
input A: hex
input B: hex
input mode: bits[2]
output result: hex

result = match mode {
    0 => sat_add(A, B),
    1 => sat_sub(A, B),
    2 => min(A, B),
    3 => max(A, B),
}
```

```sh
cargo run --release --locked -- compile examples/programs/alu.hw --3d --flow --nbt alu.nbt
cargo run --release --locked -- compile examples/programs/alu.hw --3d --flow --optimize --glitch-free --litematic quiet.litematic
```

The first command reproduces the 158-device build. In 1,024 vanilla trials it settled correctly every time, averaging 47.648 game ticks with a peak of 60. The pad glitched during 554 trials. Wait for it to settle before sampling.

## Language rules

- Omitting all input declarations supplies `A` and `B` as hex digits. Otherwise declare inputs first. Names are case sensitive. Use letters, digits and underscores, starting with a letter or underscore. Comments begin with `#` or `//`. Semicolons are optional.
- Up to two `hex` inputs map in declaration order to blue A and orange B. Control inputs use `bit`, `bits[1]` or `bits[2]` and occupy at most two pins, lime C then magenta D. The low bit comes first. Programs with controls default to wire inputs.
- A `match` takes a control input. Cover each numeric mode exactly once, in any order. Separate arms with commas.
- Define intermediates with `let`. Use a signal after its assignment. Declare each output once and assign it exactly once, either immediately or later. Pad numbers follow declaration order.
- Integers are decimal or hexadecimal (`0xf`). Intermediates use signed 64-bit arithmetic. Subtraction can go negative, so `abs(A - B)` works in both orders. Integer division truncates toward zero. Division and remainder by zero return zero. Overflow and invalid shift counts in evaluated operations give errors.
- From tightest to loosest, use parentheses and function calls, unary minus, `* / %`, `+ -`, `<< >>`, `&`, `^`, `|`, then `== != < <= > >=`. Equal precedence groups left to right. Functions are `min(x,y)`, `max(x,y)`, `abs(x)`, `sat_add(x,y)` and `sat_sub(x,y)`. The last two clamp to 0–15.
- Comparisons are 0 or 1 inside expressions. A comparison output infers `bit`, which drives 0 or 15. A single control bit and a match with all flag arms also infer `bit`. Other digit outputs default to `hex`. Assignment keeps the low bits of the declared width. An explicit `hex` comparison therefore drives 0 or 1.
- A digit program has up to two output pads, or one with two control bits. A `uint8` result uses two pads, low digit first. For example, `output product: uint8 = A * B` uses both pads for a 4 × 4-bit product.

```text
let total = A + B
output sum: hex = total
output carry = total >= 16
```

The compiler keeps an arithmetic graph, folds constants, shares repeated expressions and drops unreachable operations. It evaluates digit programs in [table order](guide.md) and passes the results to the same search, [optimization](optimization.md), placement and simulation used by `design`. The usual constraints apply. `--emit-tables DIR` writes one table per pad. Single-pad programs also work as `design --table file.hw`, `solve --table file.hw` (256 rows) and [site modules](routing.md) such as `module diff @diff.hw A B`.

## Two 8-bit inputs

```text
input A: uint8
input B: uint8
output product: uint16 = A * B
```

```sh
cargo run --release --locked -- compile examples/programs/product.hw --litematic product.litematic
python verification/run.py --word --stress
```

[Download the multiplier](../verification/fixtures/product8.litematic). Use an empty area **409 × 55 × 141** (X × Y × Z). Keep the circuit loaded. Preserve the contents of all 6,048 fixed barrels when pasting or building. The 90,732 blocks include 23,164 comparators and 4,426 repeaters.

- Strongly power the four west stones. From south to north they are A low, A high, B low, B high. Each accepts 0–15.
- Read four pads from west to east, least significant digit first. With both inputs at 255, expect 1, 0, 14, 15 for `0xfe01`.
- Rust checks all 65,536 pairs on the connected layout. In vanilla Java 26.4.1, the [word probe](../verification/WordProbe.java) saw 0 final errors across 64 trials, mean 1,353.875 and peak 1,478 game ticks. The peak is about 74 seconds at 20 ticks per second. Allow time to settle. Other transitions and glitches are unmeasured.

The word backend supports expressions built from two `uint8` inputs with `+`, `*` and shared bindings, producing a single `uint8` or `uint16` result. It multiplies pairs of hex digits with [analog lookup circuits](synthesis.md), adds partial products by column and reuses a wire lane after its last reader. It skips unreachable carries and digits beyond the result width. Larger expressions can exceed the routing or simulation budget.

Word builds use wire inputs and `--litematic` export only. They can exceed ordinary structure sizes and have their own placement algorithm. Digit programs support NBT, SVG, Litematic and [Sponge v3](studio.md#build-in-minecraft). Litematics use one region, format 6.1 and Java data version 3955. The output was checked with [Litemapy](https://github.com/SmylerMC/litemapy). The probe reads the packed region into a vanilla template. Actual mod placement and survival construction are untested.
