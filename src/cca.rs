//! Carry-cancel synthesis on a fixed four-high slice. The two one-way dust
//! ladders are independent max networks. The more recent generate or cancel
//! source wins because it has fewer hops to the tap. Propagate drives neither.
use crate::{
    circuit::{A, B, C, FULL, Mode, Mode::*, ONE},
    layout::{
        Block::{self, *},
        Dir::*,
        Layout, Pos,
    },
    physical::Compiled,
    search::Signal,
    settled::inputs_for,
    specs,
};

mod flags;
pub use flags::place_flags;

const PITCH: i32 = 4;
const MAX_DIGITS: usize = 4;

// Search the modes of the two opposed magnitude comparators and the
// carry-adjusted sum branches. Both magnitudes also feed the flag repeaters.
// Sharing those signals avoids a separate half adder in every digit.
struct Slice {
    generate: Mode,
    cancel: Mode,
    high: Mode,
    low: Mode,
    merge: Mode,
}

impl Slice {
    fn synthesize() -> Result<Self, String> {
        let inputs = inputs_for::<8>();
        let x = inputs[FULL].apply(&inputs[A], Sub);
        let b = inputs[B];
        let one = inputs[ONE];
        let no_cin = one.apply(&inputs[C], Sub);
        let cin = one.apply(&no_cin, Sub);
        let target = |name| {
            specs::design_builtin(name).map(|mut t| {
                if t.len() == 256 {
                    t.extend_from_within(..);
                }
                Signal::<8>::pack(&t)
            })
        };
        let (g, p, k) = (target("generate")?, target("propagate")?, target("cancel")?);
        let (sum, cout) = (target("full-sum")?, target("full-carry")?);
        // The bus implements G OR (P AND Cin), with P implicit when both rails float.
        let blocked = g.max(&k);
        if inputs[FULL].apply(&blocked, Sub) != p || g.max(&inputs[C].apply(&blocked, Sub)) != cout
        {
            return Err("invalid carry-cancel decomposition".into());
        }
        for bits in 0..32 {
            let [generate, cancel, high, low, merge] =
                std::array::from_fn(|i| if bits & (1 << i) == 0 { Compare } else { Sub });
            let excess = b.apply(&x, generate);
            let deficit = x.apply(&b, cancel);
            if excess.boost() != g || deficit.boost() != k {
                continue;
            }
            let above = excess.apply(&no_cin, high);
            let below = inputs[FULL].apply(&deficit.apply(&cin, low).max(&cout), merge);
            if above.max(&below) == sum {
                return Ok(Self {
                    generate,
                    cancel,
                    high,
                    low,
                    merge,
                });
            }
        }
        Err("no carry-cancel slice matches all 512 rows".into())
    }
}

fn differences(y: i32, board: &mut Layout, slice: &Slice, generate_y: i32, transport: bool) {
    let mut put = |x, h, z, b: Block| board.0.push((Pos(x, y + h, z), b));
    let buf = Comparator(West, Compare);
    let sub = Comparator(West, Sub);
    // Fan 15-A and B out onto two decks, computing both differences in parallel.
    put(0, 0, 0, FullBarrel);
    put(0, 0, -1, InputWire(A));
    put(1, 0, -1, Wire);
    put(1, 0, 0, sub);
    put(0, 0, 2, InputWire(B));
    put(1, 0, 2, buf);
    put(2, 0, 0, Solid);
    put(2, 0, 2, Solid);
    for (h, z, other, dir) in [(generate_y, 2, 0, North), (-generate_y, 0, 2, South)] {
        for lane in [0, 2] {
            put(2, h, lane, Wire);
            put(3, h, lane, if lane == z { Solid } else { buf });
        }
        put(4, h, other, Solid);
        put(4, h, 1, Wire);
        put(
            4,
            h,
            z,
            Comparator(West, if z == 2 { slice.generate } else { slice.cancel }),
        );
        put(5, h, z, Solid);
        if !transport {
            continue;
        }
        put(5, h, z + h, Comparator(dir, Compare));
        put(5, h, z + 2 * h, Solid);
        if h == 1 {
            put(5, 0, z, Wire);
        }
    }
}

fn digit(y: i32, board: &mut Layout, slice: &Slice) {
    differences(y, board, slice, 1, true);
    let mut put = |x, h, z, b: Block| board.0.push((Pos(x, y + h, z), b));
    let buf = Comparator(West, Compare);
    let sub = Comparator(West, Sub);
    put(6, 0, 2, Repeater(West));
    put(6, -1, 0, Wire);
    put(7, -1, 0, Repeater(West));

    // Transport each magnitude losslessly, one comparator per three cells.
    put(5, 0, 4, Wire);
    for x in 6..=11 {
        put(x, 0, 4, [buf, Solid, Wire][x as usize % 3]);
        put(x, -1, -2, [Wire, buf, Solid][x as usize % 3]);
    }
    put(12, -1, -2, Wire);
    put(12, -1, -1, Comparator(North, Compare));
    put(12, -1, 0, Solid);
    put(12, 0, 0, Wire);

    // Sample before injection. Even the longest Cin path has strength 3
    // here, so one further dust hop is safe before clamping to 0/1.
    put(8, -2, 2, sub);
    put(9, -2, 2, Solid);
    put(10, -2, 2, Wire);
    put(11, -2, 2, Solid);
    put(11, -1, 2, Wire);
    put(10, -1, 3, Source(ONE));
    put(11, -1, 3, sub);
    put(12, -1, 3, Solid);
    put(12, 0, 3, Wire);
    put(11, 0, 2, Source(ONE));
    put(12, 0, 2, sub);
    put(13, 0, 2, Solid);
    put(13, 0, 1, Wire);
    // Below 16, invert the adjusted deficit. Cout masks this branch,
    // including the case A+B=15 and Cin=1.
    put(13, 0, 0, Comparator(West, slice.low));
    put(14, 0, 0, Solid);
    put(14, 1, 0, Wire);
    put(13, 1, 1, FullBarrel);
    put(14, 1, 1, Comparator(West, slice.merge));
    put(15, 1, 1, Solid);
    put(15, 1, 2, Pad);

    // Above 15 the wrapped sum is the excess minus (1-Cin).
    put(12, 0, 4, Comparator(West, slice.high));
    put(13, 0, 4, Solid);
    put(13, 1, 4, Wire);
    put(14, 1, 4, buf);
    put(15, 1, 4, Solid);
    put(15, 1, 3, Comparator(South, Compare));

    // Carry leaving this digit
    put(8, 0, 2, sub);
    put(9, 0, 2, Repeater(West));
    put(10, 0, 2, Solid);
    put(10, 0, 1, Wire);
    put(12, 1, 0, Solid);
    for z in -2..=1 {
        put(11, 1, z, Wire);
    }
    put(12, 1, -2, Wire);
    put(13, 1, -2, Repeater(West));
    put(14, 1, -2, Solid);
    put(14, 1, -1, Repeater(North));
}

fn assemble(n: i32, slice: &Slice) -> Layout {
    let mut board = Layout::default();
    for i in 0..n {
        digit(PITCH * i, &mut board, slice);
    }
    // Cin starts at -2. K injects at 4i-1, G at 4i, so even the last
    // tap is within 14 hops. Glass prevents a higher digit driving a lower one.
    for y in -2..=PITCH * (n - 1) {
        let step = y & 1;
        for p in [Pos(7, y, 2 + step), Pos(8, y, 1 - step)] {
            board.0.push((p, Wire));
            board.0.push((p.below(), Glass));
        }
    }
    board.0.push((Pos(0, -2, 4), InputWire(C)));
    board.0.push((Pos(1, -2, 4), Repeater(West)));
    for x in 2..=5 {
        board.0.push((Pos(x, -2, 4), Wire));
    }
    for z in 2..=3 {
        board.0.push((Pos(5, -2, z), Wire));
    }
    board.0.push((Pos(6, -2, 2), Repeater(West)));
    let top = PITCH * (n - 1) + 1;
    board.0.push((Pos(15, top, -2), Pad));
    board
}

// Sweep all 512 local rows at each position against the Cartesian product
// of the other digits' K/P/G classes. Check every pad, not only the active one.
fn verify(c: &Compiled, n: usize) -> Result<usize, String> {
    let inputs = inputs_for::<8>();
    let contexts = 3_usize.pow(n as u32 - 1);
    for active in 0..n {
        for mut pattern in 0..contexts {
            let mut a = [Signal::<8>::default(); MAX_DIGITS];
            let mut b = a;
            let mut targets = vec![];
            let mut carry = inputs[C];
            for i in 0..n {
                if i == active {
                    a[i] = inputs[A];
                    b[i] = inputs[B];
                } else {
                    let t = pattern % 3;
                    pattern /= 3;
                    a[i] = Signal::constant([0, 8, 15][t]);
                    b[i] = Signal::constant([0, 7, 15][t]);
                }
                let sums: [u8; 512] =
                    std::array::from_fn(|r| a[i].at(r) + b[i].at(r) + carry.at(r) / 15);
                targets.push(Signal::pack(&sums.map(|x| x % 16)));
                carry = Signal::pack(&sums.map(|x| 15 * (x / 16)));
            }
            // On the highest layer the north carry pad scans before the sum.
            targets.insert(n - 1, carry);
            let vals = c.settled_by(|p, id| match id {
                A => a[(p.1 / PITCH) as usize],
                B => b[(p.1 / PITCH) as usize],
                _ => inputs[id],
            });
            for (&pad, t) in c.pads.iter().zip(targets) {
                if vals[pad] != t {
                    let r = (0..512).find(|&r| vals[pad].at(r) != t.at(r)).unwrap();
                    return Err(format!(
                        "pad {:?} got {} expected {} for {:?} {:?} cin {}",
                        c.grid.cells[pad].0,
                        vals[pad].at(r),
                        t.at(r),
                        a.map(|s| s.at(r)),
                        b.map(|s| s.at(r)),
                        inputs[C].at(r)
                    ));
                }
            }
        }
    }
    Ok(n * contexts * 512)
}

pub fn run(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut n = None;
    let mut svg = None;
    let mut nbt = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--slices" if n.is_none() => {
                n = Some(
                    args.next()
                        .and_then(|v| v.parse::<usize>().ok())
                        .filter(|v| (1..=MAX_DIGITS).contains(v))
                        .ok_or("cca requires --slices 1..4 (one passive span)")?,
                )
            }
            "--svg" if svg.is_none() => svg = Some(args.next().ok_or("missing SVG path")?),
            "--nbt" if nbt.is_none() => nbt = Some(args.next().ok_or("missing NBT path")?),
            _ => return Err(format!("unknown or repeated cca option '{arg}'")),
        }
    }
    if svg.is_some() && svg == nbt {
        return Err("use different files for SVG and NBT".into());
    }
    let n = n.unwrap_or(MAX_DIGITS);
    let board = assemble(n as i32, &Slice::synthesize()?);
    let compiled = Compiled::build(&board, n + 1)?;
    let rows = verify(&compiled, n)?;
    let devices = board.devices();
    let depth = compiled.levels.len();
    let Pos(w, h, l) = compiled.grid.size;
    println!(
        "{n}-digit carry-cancel adder, {w} x {h} x {l} including supports, {devices} devices, depth {depth}"
    );
    println!(
        "Verified {rows} cases across all digit positions and generate/propagate/cancel contexts."
    );
    println!(
        "West inputs and east sums are least significant first, bottom to top. The northernmost gold pad is Cout."
    );
    if let Some(path) = svg {
        let mut names: Vec<_> = (0..n).map(|i| format!("Sum {i}")).collect();
        names.insert(n - 1, "Cout".into());
        std::fs::write(&path, crate::plan::svg(&board, devices, depth, &names))
            .map_err(|e| format!("{path}: {e}"))?;
        println!("Saved {path}.");
    }
    if let Some(path) = nbt {
        crate::save(path, board, crate::InputMode::Wire)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_span_has_constant_depth_and_independent_digits() {
        let slice = Slice::synthesize().unwrap();
        for n in 1..=MAX_DIGITS {
            let board = assemble(n as i32, &slice);
            let c = Compiled::build(&board, n + 1).unwrap();
            assert_eq!(c.levels.len(), 9);
            assert_eq!(verify(&c, n).unwrap(), [512, 3072, 13824, 55296][n - 1]);
        }
    }
    #[test]
    fn missing_cancel_injection_is_detected() {
        let mut board = assemble(4, &Slice::synthesize().unwrap());
        board.0.retain(|&(p, _)| p != Pos(7, 3, 0));
        let c = Compiled::build(&board, 5).unwrap();
        assert!(verify(&c, 4).is_err());
    }
}
