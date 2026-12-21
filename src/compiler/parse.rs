use super::*;

struct Parser<'s> {
    tokens: Vec<(&'s str, usize, usize)>,
    cursor: usize,
    graph: Graph,
    names: HashMap<&'s str, Id>,
    inputs: Vec<(String, Type)>,
    outputs: Vec<(&'s str, Option<Type>, Option<Id>)>,
}

pub(super) fn program(source: &str) -> Result<Program, String> {
    let mut tokens = vec![];
    for (i, line) in source.lines().enumerate() {
        let mut rest = line;
        while !rest.is_empty() {
            let c = rest.chars().next().unwrap();
            if rest.starts_with("//") || c == '#' {
                break;
            }
            if c.is_whitespace() {
                rest = &rest[c.len_utf8()..];
                continue;
            }
            let n = if c.is_ascii_alphanumeric() || c == '_' {
                rest.bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count()
            } else if ["=>", "==", "!=", "<=", ">=", "<<", ">>"]
                .iter()
                .any(|op| rest.starts_with(op))
            {
                2
            } else {
                c.len_utf8()
            };
            tokens.push((&rest[..n], i + 1, line.len() - rest.len() + 1));
            if tokens.len() > 16384 {
                return Err("source exceeds 16384 tokens".into());
            }
            rest = &rest[n..];
        }
    }
    tokens.push(("", source.lines().count() + 1, 1));
    let mut p = Parser {
        tokens,
        cursor: 0,
        graph: Graph::default(),
        names: HashMap::new(),
        inputs: vec![],
        outputs: vec![],
    };
    p.read().map_err(|why| {
        let (token, line, col) = p.tokens[p.cursor];
        format!(
            "{line}:{col}: {why} near '{}'",
            if token.is_empty() {
                "end of file"
            } else {
                token
            }
        )
    })
}

impl<'s> Parser<'s> {
    fn peek(&self) -> &'s str {
        self.tokens[self.cursor].0
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.peek() == s {
            self.cursor += 1;
            true
        } else {
            false
        }
    }
    fn need(&mut self, s: &str) -> Result<(), String> {
        if self.eat(s) {
            Ok(())
        } else {
            Err(format!("expected '{s}'"))
        }
    }
    fn name(&mut self) -> Result<&'s str, String> {
        let s = self.peek();
        if !s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            || matches!(s, "input" | "output" | "let" | "match")
        {
            return Err("expected an identifier".into());
        }
        self.cursor += 1;
        Ok(s)
    }
    fn ty(&mut self) -> Result<Type, String> {
        if self.eat("hex") {
            Ok(Type::UInt(4))
        } else if self.eat("uint8") {
            Ok(Type::UInt(8))
        } else if self.eat("uint16") {
            Ok(Type::UInt(16))
        } else if self.eat("bit") {
            Ok(Type::Bits(1))
        } else if self.eat("bits") {
            self.need("[")?;
            let n = if self.eat("2") {
                2
            } else {
                self.need("1")?;
                1
            };
            self.need("]")?;
            Ok(Type::Bits(n))
        } else {
            Err("expected hex, bit, bits[1], bits[2], uint8 or uint16".into())
        }
    }
    fn input(&mut self, name: &'s str, ty: Type) -> Result<(), String> {
        if ty == Type::UInt(16) {
            return Err("uint16 is an output type".into());
        }
        let v = self.graph.intern(Node::Input(self.inputs.len()));
        self.names.insert(name, v);
        self.inputs.push((name.into(), ty));
        let mut bits = 0;
        let mut digits = 0;
        for (_, t) in &self.inputs {
            match t {
                Type::Bits(n) => bits += n,
                Type::UInt(_) => digits += 1,
            }
        }
        if bits > 2 || digits > 2 {
            return Err("at most two data inputs and two control bits".into());
        }
        Ok(())
    }
    fn inferred_type(&self, root: Id) -> Type {
        // A comparison is a numeric 0/1 internally and a full-strength
        // flag at a bit output. Preserve this across aliases and matches.
        let mut flags = Vec::with_capacity(root + 1);
        for node in &self.graph.nodes[..=root] {
            flags.push(match node {
                Node::Input(pin) => self.inputs[*pin].1 == Type::Bits(1),
                Node::Apply(op, _, _) => op.flag(),
                Node::Select(_, arms) => arms.iter().all(|&id| flags[id]),
                Node::Const(_) => false,
            });
        }
        if flags[root] {
            Type::Bits(1)
        } else {
            Type::UInt(4)
        }
    }
    fn read(&mut self) -> Result<Program, String> {
        if self.peek() != "input" {
            self.input("A", Type::UInt(4))?;
            self.input("B", Type::UInt(4))?;
        }
        let mut body = false;
        while !self.peek().is_empty() {
            let kind = self.peek();
            let declaration = self.eat("input") || self.eat("output") || self.eat("let");
            let name = self.name()?;
            let output = self.outputs.iter().position(|o| o.0 == name);
            if self.names.contains_key(name) || (declaration && output.is_some()) {
                return Err(format!("duplicate declaration or assignment '{name}'"));
            }
            if kind == "input" {
                if body {
                    return Err("declare inputs first".into());
                }
                self.need(":")?;
                let ty = self.ty()?;
                self.input(name, ty)?;
            } else {
                body = true;
                let mut slot = output;
                if kind == "output" {
                    let ty = if self.eat(":") {
                        Some(self.ty()?)
                    } else {
                        None
                    };
                    if self.outputs.len() == 2 {
                        return Err("design supports up to two output digits".into());
                    }
                    slot = Some(self.outputs.len());
                    self.outputs.push((name, ty, None));
                } else if kind != "let" && slot.is_none() {
                    return Err(format!("undeclared output '{name}'"));
                }
                if kind != "output" || self.peek() == "=" {
                    self.need("=")?;
                    let mut v = self.expr(0, 0)?;
                    if let Some(i) = slot {
                        let ty = self.outputs[i].1.unwrap_or_else(|| self.inferred_type(v));
                        if ty == Type::Bits(2) {
                            return Err("use bit or hex for an output".into());
                        }
                        self.outputs[i].1 = Some(ty);
                        self.outputs[i].2 = Some(v);
                        // Reusing an output reads its declared width.
                        let mask = self.graph.intern(Node::Const((1 << ty.width()) - 1));
                        v = self.graph.apply(Op::And, v, mask);
                    }
                    self.names.insert(name, v);
                }
            }
            self.eat(";");
        }
        if self.outputs.is_empty() {
            return Err("expected at least one output".into());
        }
        let mut outputs = vec![];
        for &(name, ty, value) in &self.outputs {
            let value = value.ok_or_else(|| format!("missing assignment for '{name}'"))?;
            outputs.push(Output {
                name: name.into(),
                ty: ty.unwrap(),
                value,
            });
        }
        // Remove unused bindings and folded operands without recursively walking long chains.
        let mut used = vec![false; self.graph.nodes.len()];
        for o in &outputs {
            used[o.value] = true
        }
        for (i, node) in self.graph.nodes.iter().enumerate().rev() {
            if used[i] {
                match node {
                    Node::Apply(_, a, b) => {
                        used[*a] = true;
                        used[*b] = true
                    }
                    Node::Select(c, arms) => {
                        used[*c] = true;
                        for &a in arms {
                            used[a] = true
                        }
                    }
                    _ => (),
                }
            }
        }
        let mut ids = vec![0; used.len()];
        let mut graph = Graph::default();
        for (i, node) in self.graph.nodes.iter().enumerate() {
            if used[i] {
                ids[i] = graph.intern(match node {
                    Node::Apply(op, a, b) => Node::Apply(*op, ids[*a], ids[*b]),
                    Node::Select(c, arms) => {
                        Node::Select(ids[*c], arms.iter().map(|&a| ids[a]).collect())
                    }
                    _ => node.clone(),
                })
            }
        }
        for out in &mut outputs {
            out.value = ids[out.value]
        }
        Ok(Program {
            graph,
            inputs: std::mem::take(&mut self.inputs),
            outputs,
        })
    }
    fn expr(&mut self, min: u8, depth: usize) -> Result<Id, String> {
        use Op::*;
        if depth > 64 {
            return Err("expression nesting exceeds 64".into());
        }
        let d = depth + 1;
        let mut lhs = if self.eat("(") {
            let id = self.expr(0, d)?;
            self.need(")")?;
            id
        } else if self.eat("-") {
            let zero = self.graph.intern(Node::Const(0));
            let id = self.expr(10, d)?;
            self.graph.apply(Sub, zero, id)
        } else if self.eat("match") {
            self.selection(d)?
        } else if self.peek().starts_with(|c: char| c.is_ascii_digit()) {
            let s = self.peek();
            let n = if let Some(hex) = s.strip_prefix("0x") {
                i64::from_str_radix(hex, 16)
            } else {
                s.parse()
            }
            .map_err(|_| "invalid integer")?;
            self.cursor += 1;
            self.graph.intern(Node::Const(n))
        } else {
            let name = self.name()?;
            if self.eat("(") {
                let op = match name {
                    "min" => Min,
                    "max" => Max,
                    "sat_add" => SatAdd,
                    "sat_sub" => SatSub,
                    "abs" => Abs,
                    _ => return Err(format!("unknown function '{name}'")),
                };
                let a = self.expr(0, d)?;
                let b = if op == Abs {
                    a
                } else {
                    self.need(",")?;
                    self.expr(0, d)?
                };
                self.need(")")?;
                self.graph.apply(op, a, b)
            } else {
                *self
                    .names
                    .get(name)
                    .ok_or_else(|| format!("unknown signal '{name}'"))?
            }
        };
        loop {
            let (p, op) = match self.peek() {
                "==" => (1, Eq),
                "!=" => (1, Ne),
                "<" => (1, Lt),
                "<=" => (1, Le),
                ">" => (1, Gt),
                ">=" => (1, Ge),
                "|" => (2, Or),
                "^" => (3, Xor),
                "&" => (4, And),
                "<<" => (5, Shl),
                ">>" => (5, Shr),
                "+" => (6, Add),
                "-" => (6, Sub),
                "*" => (7, Mul),
                "/" => (7, Div),
                "%" => (7, Rem),
                _ => break,
            };
            if p < min {
                break;
            }
            self.cursor += 1;
            let rhs = self.expr(p + 1, d)?;
            lhs = self.graph.apply(op, lhs, rhs);
        }
        Ok(lhs)
    }
    fn selection(&mut self, d: usize) -> Result<Id, String> {
        let name = self.name()?;
        let Some((_, Type::Bits(bits))) = self.inputs.iter().find(|(n, _)| n == name) else {
            return Err("match needs a bit or bits[2] input".into());
        };
        let mut arms = vec![None; 1 << bits];
        self.need("{")?;
        while !self.eat("}") {
            let index = self
                .peek()
                .parse::<usize>()
                .map_err(|_| "expected a mode number")?;
            let slot = arms.get_mut(index).ok_or("mode out of range")?;
            if slot.is_some() {
                return Err(format!("duplicate mode {index}"));
            }
            self.cursor += 1;
            self.need("=>")?;
            *slot = Some(self.expr(0, d)?);
            if !self.eat(",") {
                self.need("}")?;
                break;
            }
        }
        let arms = arms
            .into_iter()
            .enumerate()
            .map(|(i, a)| a.ok_or_else(|| format!("missing mode {i}")))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self.graph.intern(Node::Select(self.names[name], arms)))
    }
}
