//! Carry-cancel synthesis on a fixed four-high slice. The two one-way dust
//! ladders are independent max networks. The more recent generate or cancel
//! source wins because it has fewer hops to the tap. Propagate drives neither.
use crate::{
    circuit::{A, B, FULL, Mode::*},
    layout::{
        Block::{self, *},
        Dir::*,
        Layout, Pos,
    },
    search::Signal,
    specs,
};

mod flags;
pub use flags::place_flags;

fn differences(y: i32, board: &mut Layout, generate_y: i32, borrow: bool, sum: bool) {
    let mut put = |x, h, z, b: Block| board.0.push((Pos(x, y + h, z), b));
    let buf = Comparator(West, Compare);
    let sub = Comparator(West, Sub);
    // Borrow compares B with A instead of 15-A. Equal digits propagate.
    if borrow {
        put(0, 0, 0, InputWire(A));
        put(1, 0, 0, buf);
    } else {
        put(0, 0, 0, Barrel(15));
        put(0, 0, -1, InputWire(A));
        put(1, 0, -1, Wire);
        put(1, 0, 0, sub);
    }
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
        put(4, h, z, sub);
        put(5, h, z, Solid);
        if sum {
            put(5, h, z + h, Comparator(dir, Compare));
            put(5, h, z + 2 * h, Solid);
            if h == 1 {
                put(5, 0, z, Wire);
            }
        }
    }
}

pub(crate) fn half_stage(generate_y: i32) -> Layout {
    let mut board = Layout::default();
    differences(0, &mut board, generate_y, false, false);
    board
}

#[cfg(not(target_arch = "wasm32"))]
mod adder {
    use super::differences;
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

    const PITCH: i32 = 4;
    pub(crate) const MAX_DIGITS: usize = 4;

    // The two opposed comparators must subtract. Compare would pass a
    // nonzero tie when both rails must float. Only the sum needs mode search.
    #[derive(Clone, Copy)]
    struct Slice {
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
            if inputs[FULL].apply(&blocked, Sub) != p
                || g.max(&inputs[C].apply(&blocked, Sub)) != cout
            {
                return Err("invalid carry-cancel decomposition".into());
            }
            let excess = b.apply(&x, Sub);
            let deficit = x.apply(&b, Sub);
            if excess.boost() != g || deficit.boost() != k {
                return Err("invalid opposing differences".into());
            }
            for bits in 0..8 {
                let [high, low, merge] =
                    std::array::from_fn(|i| if bits & (1 << i) == 0 { Compare } else { Sub });
                let above = excess.apply(&no_cin, high);
                let below = inputs[FULL].apply(&deficit.apply(&cin, low).max(&cout), merge);
                if above.max(&below) == sum {
                    return Ok(Self { high, low, merge });
                }
            }
            Err("no carry-cancel slice matches all 512 rows".into())
        }
    }

    #[derive(Clone, Copy)]
    enum Operation {
        Sum(Slice),
        Flag { borrow: bool, raw: bool },
    }

    impl Operation {
        fn sum(self) -> bool {
            matches!(self, Self::Sum(_))
        }

        fn borrow(self) -> bool {
            matches!(self, Self::Flag { borrow: true, .. })
        }

        fn raw(self) -> bool {
            matches!(self, Self::Flag { raw: true, .. })
        }
    }

    fn digit(y: i32, board: &mut Layout, output: Operation) {
        differences(y, board, 1, output.borrow(), output.sum());
        let mut put = |x, h, z, b: Block| board.0.push((Pos(x, y + h, z), b));
        let buf = Comparator(West, Compare);
        let sub = Comparator(West, Sub);
        if !output.sum() {
            put(5, 0, 2, Wire);
        }
        put(6, 0, 2, Repeater(West, 1));
        put(6, -1, 0, Wire);
        put(7, -1, 0, Repeater(West, 1));

        let Operation::Sum(slice) = output else {
            return;
        };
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
        put(13, 1, 1, Barrel(15));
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
        put(9, 0, 2, Repeater(West, 1));
        put(10, 0, 2, Solid);
        put(10, 0, 1, Wire);
        put(12, 1, 0, Solid);
        for z in -2..=1 {
            put(11, 1, z, Wire);
        }
        put(12, 1, -2, Wire);
        put(13, 1, -2, Repeater(West, 1));
        put(14, 1, -2, Solid);
        put(14, 1, -1, Repeater(North, 1));
    }

    fn assemble(n: i32, output: Operation) -> Layout {
        let mut board = Layout::default();
        for i in 0..n {
            digit(PITCH * i, &mut board, output);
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
        if !output.sum() {
            // Inject directly at the foot and decode only once at the last tap.
            let top = PITCH * (n - 1);
            board.0.extend([
                (Pos(6, -2, 2), InputWire(C)),
                (Pos(8, top, 2), Comparator(West, Sub)),
            ]);
            if output.raw() {
                board.0.push((Pos(9, top, 2), Pad));
            } else {
                board
                    .0
                    .extend([(Pos(9, top, 2), Repeater(West, 1)), (Pos(10, top, 2), Pad)]);
            }
            return board;
        }
        board.0.push((Pos(0, -2, 4), InputWire(C)));
        board.0.push((Pos(1, -2, 4), Repeater(West, 1)));
        for x in 2..=5 {
            board.0.push((Pos(x, -2, 4), Wire));
        }
        for z in 2..=3 {
            board.0.push((Pos(5, -2, z), Wire));
        }
        board.0.push((Pos(6, -2, 2), Repeater(West, 1)));
        let top = PITCH * (n - 1) + 1;
        board.0.push((Pos(15, top, -2), Pad));
        board
    }

    // Sweep all 512 local rows at each position against the Cartesian product
    // of the other digits' K/P/G classes. Check every pad, not only the active one.
    fn verify(c: &Compiled, n: usize, output: Operation) -> Result<usize, String> {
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
                        b[i] = Signal::constant(if output.borrow() {
                            [15, 8, 0][t]
                        } else {
                            [0, 7, 15][t]
                        });
                    }
                    if output.borrow() {
                        let borrows: [u8; 512] = std::array::from_fn(|r| {
                            15 * u8::from(a[i].at(r) < b[i].at(r) + carry.at(r) / 15)
                        });
                        carry = Signal::pack(&borrows);
                    } else {
                        let sums: [u8; 512] =
                            std::array::from_fn(|r| a[i].at(r) + b[i].at(r) + carry.at(r) / 15);
                        if output.sum() {
                            targets.push(Signal::pack(&sums.map(|x| x % 16)));
                        }
                        carry = Signal::pack(&sums.map(|x| 15 * (x / 16)));
                    }
                }
                // On the highest layer the north carry pad scans before the sum.
                targets.insert(if output.sum() { n - 1 } else { 0 }, carry);
                let vals = c.settled_by(|p, id| match id {
                    A => a[(p.1 / PITCH) as usize],
                    B => b[(p.1 / PITCH) as usize],
                    _ => inputs[id],
                });
                for (&pad, t) in c.pads.iter().zip(targets) {
                    let actual = if output.raw() {
                        vals[pad].boost()
                    } else {
                        vals[pad]
                    };
                    if actual != t {
                        let r = (0..512).find(|&r| actual.at(r) != t.at(r)).unwrap();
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

    pub(crate) fn flag(
        n: usize,
        borrow: bool,
        raw: bool,
    ) -> Result<(Layout, usize, usize), String> {
        let output = Operation::Flag { borrow, raw };
        let board = assemble(n as i32, output);
        let c = Compiled::build(&board, 1)?;
        let rows = verify(&c, n, output)?;
        Ok((board, c.levels.len(), rows))
    }

    pub fn run(mut args: impl Iterator<Item = String>) -> Result<(), String> {
        let mut n = None;
        let mut export = crate::export::Exports::default();
        let mut profile = crate::profile::Profile::default();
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
                "--profile" => profile.parse(&mut args)?,
                flag if crate::export::Exports::accepts(flag) => export.parse(flag, &mut args)?,
                _ => return Err(format!("unknown or repeated cca option '{arg}'")),
            }
        }
        let n = n.unwrap_or(MAX_DIGITS);
        let output = Operation::Sum(Slice::synthesize()?);
        let mut board = assemble(n as i32, output);
        profile.materialize(&mut board)?;
        let compiled = Compiled::build(&board, n + 1)?;
        let rows = verify(&compiled, n, output)?;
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
        let mut names: Vec<_> = (0..n).map(|i| format!("Sum {i}")).collect();
        names.insert(n - 1, "Cout".into());
        export.save_plan(&board, depth, &names)?;
        export.save_build(&compiled.grid)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn one_span_has_constant_depth_and_independent_digits() {
            let output = Operation::Sum(Slice::synthesize().unwrap());
            for n in 1..=MAX_DIGITS {
                let board = assemble(n as i32, output);
                let c = Compiled::build(&board, n + 1).unwrap();
                assert_eq!(c.levels.len(), 9);
                assert_eq!(
                    verify(&c, n, output).unwrap(),
                    [512, 3072, 13824, 55296][n - 1]
                );
            }
        }
        #[test]
        fn missing_cancel_injection_is_detected() {
            let output = Operation::Sum(Slice::synthesize().unwrap());
            let mut board = assemble(4, output);
            board.0.retain(|&(p, _)| p != Pos(7, 3, 0));
            let c = Compiled::build(&board, 5).unwrap();
            assert!(verify(&c, 4, output).is_err());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use adder::run;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use adder::{MAX_DIGITS, flag};
