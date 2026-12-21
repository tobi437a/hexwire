//! Arithmetic stays word-sized until the physical interface is known.
mod parse;
#[cfg(test)]
mod tests;
#[cfg(not(target_arch = "wasm32"))]
mod wide;

use crate::specs::Targets;
use std::collections::HashMap;

type Id = usize;
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    And,
    Or,
    Xor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Min,
    Max,
    SatAdd,
    SatSub,
    Abs,
}

impl Op {
    fn apply(self, a: i64, b: i64) -> Option<i64> {
        use Op::*;
        Some(match self {
            Add => a.checked_add(b)?,
            Sub => a.checked_sub(b)?,
            Mul => a.checked_mul(b)?,
            Div => {
                if b == 0 {
                    0
                } else {
                    a.checked_div(b)?
                }
            }
            Rem => {
                if b == 0 {
                    0
                } else {
                    a.checked_rem(b)?
                }
            }
            Shl => a.checked_shl(b.try_into().ok()?).filter(|&v| v >> b == a)?,
            Shr => a.checked_shr(b.try_into().ok()?)?,
            And => a & b,
            Or => a | b,
            Xor => a ^ b,
            Eq => (a == b).into(),
            Ne => (a != b).into(),
            Lt => (a < b).into(),
            Le => (a <= b).into(),
            Gt => (a > b).into(),
            Ge => (a >= b).into(),
            Min => a.min(b),
            Max => a.max(b),
            SatAdd => a.checked_add(b)?.clamp(0, 15),
            SatSub => a.checked_sub(b)?.clamp(0, 15),
            Abs => a.checked_abs()?,
        })
    }
    fn flag(self) -> bool {
        matches!(
            self,
            Self::Eq | Self::Ne | Self::Lt | Self::Le | Self::Gt | Self::Ge
        )
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
enum Node {
    Input(usize),
    Const(i64),
    Apply(Op, Id, Id),
    Select(Id, Vec<Id>),
}

#[derive(Default)]
struct Graph {
    nodes: Vec<Node>,
    ids: HashMap<Node, Id>,
}
impl Graph {
    fn intern(&mut self, node: Node) -> Id {
        let n = self.nodes.len();
        *self.ids.entry(node.clone()).or_insert_with(|| {
            self.nodes.push(node);
            n
        })
    }
    fn apply(&mut self, op: Op, mut a: Id, mut b: Id) -> Id {
        use Op::*;
        if matches!(
            op,
            Add | Mul | Min | Max | Eq | Ne | And | Or | Xor | SatAdd
        ) && b < a
        {
            std::mem::swap(&mut a, &mut b);
        }
        match (&self.nodes[a], &self.nodes[b], op) {
            (Node::Const(x), Node::Const(y), _)
                if !op.flag()
                    && let Some(v) = op.apply(*x, *y) =>
            {
                return self.intern(Node::Const(v));
            }
            (_, Node::Const(0), Add | Sub | Or | Xor | Shl | Shr)
            | (_, Node::Const(1), Mul | Div) => return a,
            (Node::Const(0), _, Add | Or | Xor) | (Node::Const(1), _, Mul) => return b,
            (_, _, Min | Max | Or | And) if a == b => return a,
            (_, _, Sub | Xor) if a == b => return self.intern(Node::Const(0)),
            _ => (),
        }
        self.intern(Node::Apply(op, a, b))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Type {
    UInt(u8),
    Bits(u8),
}
impl Type {
    fn width(self) -> u8 {
        match self {
            Self::UInt(n) | Self::Bits(n) => n,
        }
    }
}

struct Output {
    name: String,
    ty: Type,
    value: Id,
}
pub struct Program {
    graph: Graph,
    inputs: Vec<(String, Type)>,
    outputs: Vec<Output>,
}
pub fn parse(source: &str) -> Result<Program, String> {
    parse::program(source)
}

impl Program {
    fn evaluate(&self, args: [i64; 4], values: &mut Vec<i64>) -> Result<(), String> {
        values.clear();
        for node in &self.graph.nodes {
            values.push(match node {
                Node::Input(i) => args[*i],
                Node::Const(v) => *v,
                Node::Apply(op, a, b) => op
                    .apply(values[*a], values[*b])
                    .ok_or_else(|| format!("overflow or invalid shift in {op:?} at {args:?}"))?,
                Node::Select(control, arms) => values[arms[values[*control] as usize]],
            });
        }
        Ok(())
    }
    fn wide(&self) -> bool {
        self.inputs.iter().any(|(_, t)| *t == Type::UInt(8))
    }
    fn pins(&self) -> Vec<(u8, i64, &'static str)> {
        let mut data = 0;
        let mut controls = 0;
        self.inputs
            .iter()
            .map(|(_, ty)| match ty {
                Type::UInt(_) => {
                    data += 1;
                    if data == 1 {
                        (4, 15, "A")
                    } else {
                        (0, 15, "B")
                    }
                }
                Type::Bits(n) => {
                    controls += n;
                    match (*n, controls) {
                        (2, _) => (8, 3, "C (low), D (high)"),
                        (_, 1) => (8, 1, "C"),
                        _ => (9, 1, "D"),
                    }
                }
            })
            .collect()
    }
    pub fn tables(&self) -> Result<Targets, String> {
        if self.wide() {
            return Err("uint8 inputs require a word build".into());
        }
        let pins = self.pins();
        let controls: u8 = self
            .inputs
            .iter()
            .map(|(_, t)| match t {
                Type::Bits(n) => *n,
                _ => 0,
            })
            .sum();
        let mut result = Targets::default();
        for out in &self.outputs {
            let count = out.ty.width().div_ceil(4);
            for i in 0..count {
                let label = if count == 1 {
                    out.name.clone()
                } else {
                    format!("{}_{}", out.name, i)
                };
                result.push(label, vec![]);
            }
        }
        if result.tables.len() > 2 || (controls == 2 && result.tables.len() > 1) {
            return Err(
                "design supports up to two output digits, or one with two control bits".into(),
            );
        }
        let mut values = Vec::new();
        for row in 0..(256 << controls) {
            let mut args = [0; 4];
            for (slot, &(shift, mask, _)) in args.iter_mut().zip(&pins) {
                *slot = (row >> shift) & mask
            }
            self.evaluate(args, &mut values)?;
            let mut tables = result.tables.iter_mut();
            for out in &self.outputs {
                let value = values[out.value];
                for i in 0..out.ty.width().div_ceil(4) {
                    let digit = match out.ty {
                        Type::Bits(1) => 15 * (value & 1),
                        _ => (value >> (4 * i)) & 15,
                    };
                    tables.next().unwrap().push(digit as u8);
                }
            }
        }
        Ok(result)
    }
    pub fn single_table(&self) -> Result<Vec<u8>, String> {
        let mut targets = self.tables()?;
        if targets.tables.len() != 1 {
            return Err("expected a single output digit".into());
        }
        Ok(targets.tables.remove(0))
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn compile(self, args: impl Iterator<Item = String>) -> Result<(), String> {
        if self.wide() {
            return wide::build(self, args);
        }
        let targets = self.tables()?;
        let labels = self
            .inputs
            .iter()
            .zip(self.pins())
            .map(|((name, _), (_, _, pin))| format!("{name} = {pin}"))
            .collect::<Vec<_>>();
        println!("Inputs: {}", labels.join(", "));
        let mode = targets.tables[0].len() > 256;
        crate::cli::run_design(args, targets, mode)
    }
}
