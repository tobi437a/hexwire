use std::fmt;

pub type Id = usize;
pub const A: Id = 0;
pub const B: Id = 1;
pub const FULL: Id = 2;
pub const ONE: Id = 3;
pub const ZERO: Id = 4;
pub const C: Id = 5;
pub const D: Id = 6;
pub const INPUTS: usize = 7;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    #[default]
    Sub,
    Compare,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Gate {
    pub rear: Id,
    pub side: Id,
    pub mode: Mode,
}

#[derive(Debug, Default)]
pub struct Circuit {
    pub gates: Vec<Gate>,
    pub outputs: Vec<Id>,
}

pub fn name(id: Id) -> String {
    match id {
        A => "A".into(),
        B => "B".into(),
        FULL => "15".into(),
        ONE => "1".into(),
        ZERO => "0".into(),
        C => "C".into(),
        D => "D".into(),
        _ => format!("g{}", id - INPUTS + 1),
    }
}

impl Circuit {
    // sub(15, cmp(sub(15, x), 15)) is 0 for x=0 and 15 otherwise.
    // A one-tick repeater does this directly when x is a driven wire.
    pub fn repeater_input(&self, id: Id) -> Option<Id> {
        let gate = |id: Id| self.gates.get(id.checked_sub(INPUTS)?).copied();
        let Gate {
            rear: FULL,
            side: cmp,
            mode: Mode::Sub,
        } = gate(id)?
        else {
            return None;
        };
        let Gate {
            rear: inv,
            side: FULL,
            mode: Mode::Compare,
        } = gate(cmp)?
        else {
            return None;
        };
        let Gate {
            rear: FULL,
            side: x,
            mode: Mode::Sub,
        } = gate(inv)?
        else {
            return None;
        };
        // A repeater cannot measure a barrel or a composter.
        (x >= INPUTS).then_some(x)
    }

    pub fn evaluate(&self, a: u8, b: u8) -> Vec<u8> {
        let mut values = vec![a, b, 15, 1, 0, 0, 0];
        for gate in &self.gates {
            let (r, s) = (values[gate.rear], values[gate.side]);
            values.push(match gate.mode {
                Mode::Sub => r.saturating_sub(s),
                Mode::Compare if r >= s => r,
                Mode::Compare => 0,
            });
        }
        self.outputs.iter().map(|&id| values[id]).collect()
    }

    pub fn depth(&self) -> usize {
        let mut depths = vec![0; INPUTS];
        for gate in &self.gates {
            depths.push(1 + depths[gate.rear].max(depths[gate.side]));
        }
        self.outputs.iter().map(|&id| depths[id]).max().unwrap_or(0)
    }
}

impl fmt::Display for Circuit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} logical comparators, depth {}",
            self.gates.len(),
            self.depth()
        )?;
        for (i, g) in self.gates.iter().enumerate() {
            let mode = match g.mode {
                Mode::Sub => "sub",
                Mode::Compare => "cmp",
            };
            writeln!(
                f,
                "  {} = {mode}({}, {})",
                name(INPUTS + i),
                name(g.rear),
                name(g.side)
            )?;
        }
        write!(
            f,
            "  output = {}",
            self.outputs
                .iter()
                .map(|&id| name(id))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}
