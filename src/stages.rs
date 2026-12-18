//! Split a value table on a binary output. Each branch must produce the
//! requested value on its own rows and zero everywhere else, so one dust
//! junction can combine them. The choice of flag and both branches comes
//! from the tables alone.
use crate::{
    circuit::{A, B, FULL, Gate, INPUTS, Id, Mode, ONE},
    design::{Cell, Constraints, Design, Output},
    fabric::Placer,
    search::{Signal, Spec},
};

pub const MAX_DEVICES: usize = 11;

enum Mask {
    None,
    Side,
    Both(Id, Mode),
}

struct Low {
    cells: Vec<Cell>,
    mask: Mask,
}

struct High {
    cells: Vec<Cell>,
    loss: u8,
    invert: bool,
}

pub struct Branches {
    flag: Signal,
    low: Signal,
    high: Signal,
    off: Vec<Low>,
    on: Vec<High>,
}

impl Branches {
    pub fn new(flag: &Spec, value: &Spec) -> Option<Self> {
        if !flag.iter().all(|v| matches!(v, 0 | 15)) {
            return None;
        }
        let split = |level| {
            Signal::pack(&std::array::from_fn(|i| {
                if flag[i] == level { value[i] } else { 0 }
            }))
        };
        let low = split(0);
        let high = split(15);
        if low == Signal::default() || high == Signal::default() {
            return None;
        }
        Some(Self {
            flag: Signal::pack(flag),
            low,
            high,
            off: Vec::new(),
            on: Vec::new(),
        })
    }

    pub fn consider(&mut self, cells: &[Cell], signals: &[Signal], levels: &[Signal; 16]) {
        let x = &signals[INPUTS + cells.len() - 1];
        // Try a direct branch, a subtractor switched off by the flag,
        // or a final gate that uses its spare side port for the flag.
        let mut accept = |mask| {
            self.off.push(Low {
                cells: cells.to_vec(),
                mask,
            })
        };
        if *x == self.low {
            accept(Mask::None);
        } else if x.apply(&self.flag, Mode::Sub) == self.low {
            accept(Mask::Side);
        }
        let sides = x.max(&self.flag);
        for r in [A, B, FULL, ONE] {
            for mode in [Mode::Sub, Mode::Compare] {
                let plain = signals[r].apply(x, mode);
                let masked = signals[r].apply(&sides, mode);
                if masked == self.low && plain != masked {
                    accept(Mask::Both(r, mode));
                }
            }
        }
        // A single wire fork must supply both the flag repeater and
        // the attenuated branch. Subtracting from the flag also lets
        // the solver invert the latter on just the selected rows.
        if x.boost() == self.flag {
            for (loss, level) in levels.iter().enumerate().take(15).skip(1) {
                let tail = x.apply(level, Mode::Sub);
                for (invert, result) in [(false, tail), (true, self.flag.apply(&tail, Mode::Sub))] {
                    if result == self.high {
                        self.on.push(High {
                            cells: cells.to_vec(),
                            loss: loss as u8,
                            invert,
                        });
                    }
                }
            }
        }
    }

    pub fn place(self, targets: &[Spec], flag: usize, limits: Constraints) -> Option<Design> {
        let mut placer = Placer::new(targets, limits.size);
        placer.interior = limits.internal_flag.then_some(flag);
        for count in 4..=limits.budget {
            for on in &self.on {
                for off in &self.off {
                    // Duplicate the repeater only if a gate consumes the
                    // flag internally. A second copy can reach the edge.
                    let shared = on.invert || !matches!(off.mask, Mask::None);
                    let base = on.cells.len()
                        + off.cells.len()
                        + 2
                        + usize::from(on.invert)
                        + usize::from(!matches!(off.mask, Mask::None));
                    if count != base && !(count == base + 1 && shared) {
                        continue;
                    }
                    let (cells, mut pads) = combine(on, off, count != base);
                    if flag == 0 {
                        pads.swap(0, 1);
                    }
                    let depth = depth(&cells);
                    if depth <= limits.depth {
                        placer.offer(&cells, &pads, depth);
                    }
                }
            }
            if placer.best.is_some() {
                break;
            }
        }
        placer.best
    }
}

fn depth(cells: &[Cell]) -> usize {
    let mut depth = [0; INPUTS + MAX_DEVICES];
    for (i, c) in cells.iter().enumerate() {
        let (r, s, t) = c.inputs();
        depth[INPUTS + i] = 1 + Some(r)
            .into_iter()
            .chain(s)
            .chain(t)
            .map(|id| depth[id])
            .max()
            .unwrap();
    }
    *depth.iter().max().unwrap()
}

// The two searches number their devices independently. Only the sources
// keep their IDs when the second branch is appended to the first.
fn combine(on: &High, off: &Low, duplicate: bool) -> (Vec<Cell>, [Output; 2]) {
    let mut cells = on.cells.clone();
    let source = INPUTS + cells.len() - 1;
    let control = push(&mut cells, Cell::Boost(source));
    let tail = push(&mut cells, Cell::Buffer(source, on.loss));
    let high = if on.invert {
        push(&mut cells, sub(control, tail))
    } else {
        tail
    };
    let offset = cells.len();
    let remap = |id| if id < INPUTS { id } else { id + offset };
    for &c in &off.cells {
        cells.push(match c {
            Cell::Read(r) => Cell::Read(r),
            Cell::Boost(r) => Cell::Boost(remap(r)),
            Cell::Logic(g) => Cell::Logic(Gate {
                rear: remap(g.rear),
                side: remap(g.side),
                ..g
            }),
            _ => unreachable!(),
        });
    }
    let x = INPUTS + cells.len() - 1;
    let low = match off.mask {
        Mask::None => x,
        Mask::Side => push(&mut cells, sub(x, control)),
        Mask::Both(rear, mode) => push(
            &mut cells,
            Cell::Dual(
                Gate {
                    rear,
                    side: x,
                    mode,
                },
                control,
            ),
        ),
    };
    let flag_driver = if duplicate {
        push(&mut cells, Cell::Boost(source))
    } else {
        control
    };
    let pads = [
        Output {
            driver: low,
            merge: Some(high),
            loss: 0,
        },
        Output {
            driver: flag_driver,
            merge: None,
            loss: 0,
        },
    ];

    (cells, pads)
}

fn sub(rear: Id, side: Id) -> Cell {
    Cell::Logic(Gate {
        rear,
        side,
        mode: Mode::Sub,
    })
}

fn push(cells: &mut Vec<Cell>, c: Cell) -> Id {
    cells.push(c);
    INPUTS + cells.len() - 1
}
