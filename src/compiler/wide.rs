//! Schoolbook arithmetic over base-16 digits. Each net has one driver and
//! any number of taps. Horizontal trunks run below the module connections.
use super::{Node, Op, Program, Type};
use crate::{
    circuit::{A, B, Mode::*},
    design::InputMode,
    export::Exports,
    grid::Grid,
    layout::{Block::*, Dir::*, Layout, Pos},
    physical::Compiled,
    search::{Signal, table},
    synthesis::rom,
};

mod cells;
#[derive(Clone, Copy)]
struct Net {
    index: usize,
    peak: u8,
}

struct Span {
    start: i32,
    end: i32,
    lane: i32,
    readers: usize,
}

#[derive(Default)]
struct Machine {
    board: Layout,
    spans: Vec<Span>,
    occupied: Vec<bool>,
    x: i32,
}

impl Machine {
    fn allocate(&mut self, x: i32, peak: u8) -> Net {
        let i = self
            .occupied
            .iter()
            .position(|&used| !used)
            .unwrap_or_else(|| {
                self.occupied.push(false);
                self.occupied.len() - 1
            });
        self.occupied[i] = true;
        let index = self.spans.len();
        self.spans.push(Span {
            start: x,
            end: x,
            lane: -6 * i as i32,
            readers: 1,
        });
        Net { index, peak }
    }
    fn release(&mut self, net: Net) {
        let span = &mut self.spans[net.index];
        span.readers -= 1;
        if span.readers == 0 {
            self.occupied[(-span.lane / 6) as usize] = false;
        }
    }
    fn input(&mut self, k: usize) -> Net {
        let id = self.allocate(0, 15);
        self.board
            .0
            .push((Pos(0, 0, self.spans[id.index].lane), InputWire(k)));
        id
    }
    // Dust on a strongly powered trunk stone can climb without attenuation.
    fn tap(&mut self, id: Net, x: i32, end: i32, pad: bool) {
        let span = &mut self.spans[id.index];
        span.end = span.end.max(x);
        let z = span.lane;
        let mut put = |y, d, b| self.board.0.push((Pos(x, y, z + d), b));
        put(1, 0, Wire);
        for y in 1..=2 {
            put(y, 2 * y - 1, Comparator(North, Compare));
            put(y, 2 * y, Solid);
            put(y + 1, 2 * y, Wire);
        }
        for i in 5..=end - z {
            put(
                3,
                i,
                if i % 2 != 0 {
                    Comparator(North, Compare)
                } else if pad && i == end - z {
                    Pad
                } else {
                    Solid
                },
            );
        }
    }
    // The support of each dust is a lossless read point one layer down.
    fn drive(&mut self, x: i32, peak: u8) -> Net {
        let id = self.allocate(x, peak);
        let z = self.spans[id.index].lane;
        for i in (6..8 - z).rev() {
            self.board.0.push((
                Pos(x, 3, z + i),
                if i % 2 != 0 {
                    Comparator(South, Compare)
                } else if i == 6 {
                    Wire
                } else {
                    Solid
                },
            ));
        }
        for y in (1..=3).rev() {
            self.board
                .0
                .push((Pos(x, y - 1, z + 2 * y - 1), Comparator(South, Compare)));
            self.board.0.push((Pos(x, y - 1, z + 2 * y - 2), Wire));
        }
        id
    }
    fn stage(
        &mut self,
        l: Net,
        r: Net,
        mul: bool,
        carry: bool,
    ) -> Result<(Net, Option<Net>), String> {
        // Bound allocation before expanding another ROM or long trunk.
        if self.x >= 800 || self.occupied.len() > 32 {
            return Err("word expression exceeds the routing budget".into());
        }
        let peak = if mul {
            l.peak * r.peak
        } else {
            l.peak + r.peak
        };
        let carry = carry && peak >= 16;
        let (width, inputs, outputs, cell) = if mul {
            (48, [8, -16], [-10, 10], cells::product(carry))
        } else {
            (20, [2, -2], [6, -8], cells::add(carry))
        };
        let center = self.x + width / 2;
        self.x += width;
        self.tap(l, center + inputs[0], 6, false);
        self.tap(r, center + inputs[1], 6, false);
        self.board
            .0
            .extend(cell.0.into_iter().map(|(p, b)| (p.offset(center, 0, 0), b)));
        let low = self.drive(center + outputs[0], peak.min(15));
        let high = carry.then(|| self.drive(center + outputs[1], peak / 16));
        Ok((low, high))
    }

    // Lower each live expression once. Digit arithmetic is modulo the
    // requested output width, so higher partial products can be omitted.
    fn lower(&mut self, program: &Program, count: usize) -> Result<Vec<Net>, String> {
        let nodes = &program.graph.nodes;
        let mut readers = vec![0usize; nodes.len()];
        for node in nodes {
            if let Node::Apply(Op::Add | Op::Mul, l, r) = node {
                readers[*l] += 1;
                readers[*r] += 1;
            } else if !matches!(node, Node::Input(_)) {
                return Err(
                    "uint8 expressions support addition and multiplication of input words".into(),
                );
            }
        }
        let inputs = [
            [self.input(A), self.input(A)],
            [self.input(B), self.input(B)],
        ];
        let mut words: Vec<Vec<Net>> = vec![];
        for (i, node) in nodes.iter().enumerate() {
            let word = match *node {
                Node::Input(k) => inputs[k].to_vec(),
                Node::Apply(op, a, b) => self.combine(op, &words[a], &words[b], count)?,
                _ => unreachable!(),
            };
            for net in &word {
                self.spans[net.index].readers += readers[i].saturating_sub(1);
            }
            words.push(word);
        }
        Ok(std::mem::take(&mut words[program.outputs[0].value]))
    }

    fn combine(&mut self, op: Op, a: &[Net], b: &[Net], count: usize) -> Result<Vec<Net>, String> {
        let mut columns = vec![vec![]; count];
        if op == Op::Mul {
            for (i, &l) in a.iter().enumerate() {
                for (j, &r) in b.iter().enumerate() {
                    let k = i + j;
                    if k >= count {
                        continue;
                    }
                    let (lo, hi) = self.stage(l, r, true, k + 1 < count)?;
                    columns[k].push(lo);
                    if let Some(hi) = hi {
                        columns[k + 1].push(hi)
                    }
                }
            }
            for &net in a.iter().chain(b) {
                self.release(net)
            }
        } else {
            for word in [a, b] {
                for (col, &digit) in columns.iter_mut().zip(word) {
                    col.push(digit);
                }
            }
        }
        let mut outputs = vec![];
        for i in 0..count {
            while columns[i].len() > 1 {
                let a = columns[i].remove(0);
                let b = columns[i].remove(0);
                let (sum, carry) = self.stage(a, b, false, i + 1 < count)?;
                // Recycle a lane only after its last consumer has tapped it.
                self.release(a);
                self.release(b);
                columns[i].push(sum);
                if let Some(c) = carry {
                    columns[i + 1].push(c)
                }
            }
            if let Some(&v) = columns[i].first() {
                outputs.push(v)
            }
        }
        Ok(outputs)
    }

    fn finish(mut self, outputs: &[Net], count: usize) -> Layout {
        for i in 0..count {
            let x = self.x + 4 + i as i32 * 4;
            if let Some(&id) = outputs.get(i) {
                self.tap(id, x, 8, true)
            } else {
                self.board.0.push((Pos(x, 3, 8), Pad))
            }
        }
        for Span {
            start, end, lane, ..
        } in self.spans
        {
            // Internal drivers end in dust. Its first reader, just like the
            // reader of an input stone, must be a comparator.
            for x in start + 1..=end {
                self.board.0.push((
                    Pos(x, 0, lane),
                    if x % 2 == 1 {
                        Comparator(West, Compare)
                    } else {
                        Solid
                    },
                ));
            }
        }
        self.board
    }
}

fn verify(c: &Compiled, program: &Program) -> Result<(), String> {
    // Keep memory independent of the Cartesian product. Each batch exercises
    // both low digits at all strengths, with one high-digit pair fixed.
    let mut values = vec![];
    let mut expected = [0i64; 256];
    for high in 0..256 {
        let a = high / 16 * 16;
        let b = high % 16 * 16;
        for (i, v) in expected.iter_mut().enumerate() {
            program.evaluate(
                [a + (i / 16) as i64, b + (i % 16) as i64, 0, 0],
                &mut values,
            )?;
            *v = values[program.outputs[0].value];
        }
        let vals = c.settled_by::<4>(|p, k| {
            let hi = if k == A { a } else { b };
            let digit = -p.2 / 6 % 2;
            if digit == 1 {
                Signal::constant((hi / 16) as u8)
            } else {
                Signal::pack(&table(|x, y| if k == A { x } else { y }))
            }
        });
        for (i, &pad) in c.pads.iter().enumerate() {
            let target = expected.map(|v| ((v >> (4 * i)) & 15) as u8);
            if vals[pad] != Signal::pack(&target) {
                let r = (0..256).find(|&r| vals[pad].at(r) != target[r]).unwrap();
                return Err(format!(
                    "digit {i} at A={}, B={} reads {}, expected {}",
                    a + (r / 16) as i64,
                    b + (r % 16) as i64,
                    vals[pad].at(r),
                    target[r]
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn build(
    program: Program,
    mut args: impl Iterator<Item = String>,
) -> Result<(), String> {
    let mut export = Exports::default();
    let mut profile = crate::profile::Profile::default();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--profile" => profile.parse(&mut args)?,
            "--litematic" => export.parse(&flag, &mut args)?,
            "--inputs" if args.next().as_deref() == Some("wire") => (),
            _ => {
                return Err(format!(
                    "word builds use wire inputs and --litematic FILE. Unsupported option '{flag}'"
                ));
            }
        }
    }
    let unsupported = "word builds need two uint8 inputs and one uint8 or uint16 sum or product";
    if program.inputs.len() != 2
        || program.inputs.iter().any(|(_, t)| *t != Type::UInt(8))
        || program.outputs.len() != 1
    {
        return Err(unsupported.into());
    }
    let out = &program.outputs[0];
    if !matches!(out.ty, Type::UInt(8 | 16)) {
        return Err(unsupported.into());
    }
    let count = usize::from(out.ty.width() / 4);
    let mut machine = Machine::default();
    let outputs = machine.lower(&program, count)?;
    let mut board = machine.finish(&outputs, count);
    profile.materialize(&mut board)?;
    let c = Compiled::from_grid(Grid::schematic(&board)?, count)?;
    verify(&c, &program)?;
    let Pos(w, h, l) = c.grid.size;
    println!(
        "{w} x {h} x {l} including supports, {} devices, depth {}.",
        board.devices(),
        c.levels.len()
    );
    println!("Verified all 65536 input pairs on the placed layout. Settled outputs only.");
    println!(
        "{} (blue) and {} (orange) each use two west input stones, low digit first from south to north.",
        program.inputs[0].0, program.inputs[1].0
    );
    println!(
        "Read {} on {count} gold pads, low digit first from west to east.",
        out.name
    );
    export.save_schematics(&c.grid)
}
