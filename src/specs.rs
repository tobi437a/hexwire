use crate::{
    circuit::Circuit,
    search::{Spec, table},
};

pub fn builtin(name: &str) -> Result<Spec, String> {
    let level = |s: &str| {
        s.parse::<u8>()
            .ok()
            .filter(|&v| v < 16)
            .ok_or("expected a strength in 0..15")
    };
    if let Some(s) = name.strip_prefix("within:") {
        let n = level(s)?;
        return Ok(table(|a, b| 15 * u8::from(a.abs_diff(b) <= n)));
    }
    if let Some(s) = name.strip_prefix("range:") {
        let (lo, hi) = s.split_once(':').ok_or("expected range:LOW:HIGH")?;
        let (lo, hi) = (level(lo)?, level(hi)?);
        if lo > hi {
            return Err("range lower bound exceeds upper bound".into());
        }
        return Ok(table(|a, _| 15 * u8::from((lo..=hi).contains(&a))));
    }
    Ok(match name {
        "eq" => table(|a, b| 15 * u8::from(a == b)),
        "ne" => table(|a, b| 15 * u8::from(a != b)),
        "xor" => table(|a, b| a ^ b),
        "and" => table(|a, b| a & b),
        "or" => table(|a, b| a | b),
        "mul-lo" => table(|a, b| a * b % 16),
        "mul-hi" => table(|a, b| a * b / 16),
        "div" => table(|a, b| a.checked_div(b).unwrap_or(0)),
        "mod" => table(|a, b| a.checked_rem(b).unwrap_or(0)),
        "avg" => table(|a, b| (a + b) / 2),
        "inc" => table(|a, _| (a + 1).min(15)),
        "dec" => table(|a, _| a.saturating_sub(1)),
        "shl" => table(|a, b| a.checked_shl(b.into()).unwrap_or(0) & 15),
        "shr" => table(|a, b| a.checked_shr(b.into()).unwrap_or(0)),
        "bit" => table(|a, b| 15 * (a.checked_shr(b.into()).unwrap_or(0) & 1)),
        "set-bit" => table(|a, b| a | (1u8.checked_shl(b.into()).unwrap_or(0) & 15)),
        "priority" => table(|a, b| if a != 0 { a } else { b }),
        "signed-min" => table(|a, b| (a ^ 8).min(b ^ 8) ^ 8),
        "sub" => table(u8::saturating_sub),
        "cmp" => table(|a, b| if a >= b { a } else { 0 }),
        "min" => table(u8::min),
        "max" => table(u8::max),
        "abs" => table(u8::abs_diff),
        "sat-add" => table(|a, b| (a + b).min(15)),
        "excess" => table(|a, b| (a + b).saturating_sub(15)),
        "propagate" => table(|a, b| 15 * u8::from(a + b == 15)),
        "cancel" => table(|a, b| 15 * u8::from(a + b < 15)),
        "generate" | "carry" => table(|a, b| 15 * u8::from(a + b >= 16)),
        "wrap" => table(|a, b| (a + b) % 16),
        "wrap-sub" => table(|a, b| (16 + a - b) % 16),
        "borrow" => table(|a, b| 15 * u8::from(a < b)),
        "complement" => table(|a, _| 15 - a),
        _ => return Err(format!("unknown target '{name}', see --help")),
    })
}

pub fn design_builtin(name: &str) -> Result<Vec<u8>, String> {
    let source = match name {
        "alu-mix" => include_str!("../examples/programs/alu.hw"),
        "alu4" => {
            "input A:hex input B:hex input m:bits[2]
                   output y = match m {0=>sat_sub(A,B),1=>0,2=>sat_add(A,B),3=>B}"
        }
        "full-sum" => "input A:hex input B:hex input C:bit output sum = A+B+C",
        "full-carry" => "input A:hex input B:hex input C:bit output carry = A+B+C >= 16",
        "full-diff" => "input A:hex input B:hex input C:bit output diff = A-B-C",
        "full-borrow" => "input A:hex input B:hex input C:bit output borrow = A < B+C",
        _ => return builtin(name).map(|s| s.to_vec()),
    };
    crate::compiler::parse(source)?.single_table()
}

pub fn recognize(table: &[u8]) -> Option<&'static str> {
    const TWO: &[&str] = &[
        "min",
        "max",
        "sub",
        "cmp",
        "sat-add",
        "excess",
        "carry",
        "wrap",
        "borrow",
        "wrap-sub",
        "abs",
        "eq",
        "ne",
        "complement",
        "xor",
        "and",
        "or",
        "mul-lo",
        "mul-hi",
        "div",
        "mod",
        "avg",
        "inc",
        "dec",
        "shl",
        "shr",
        "bit",
        "set-bit",
        "priority",
        "signed-min",
        "propagate",
        "cancel",
    ];
    const MULTI: &[&str] = &[
        "full-carry",
        "full-sum",
        "full-borrow",
        "full-diff",
        "alu-mix",
        "alu4",
    ];
    if table.len() == 256 {
        TWO.iter()
            .copied()
            .find(|k| builtin(k).is_ok_and(|t| t.as_slice() == table))
    } else {
        MULTI
            .iter()
            .copied()
            .find(|k| design_builtin(k).is_ok_and(|t| t == table))
    }
}

#[derive(Default)]
pub struct Targets {
    pub names: Vec<String>,
    pub tables: Vec<Vec<u8>>,
}

impl Targets {
    pub fn emit(&self, dir: &str) -> Result<(), String> {
        use std::fs;
        fs::create_dir_all(dir).map_err(|e| format!("{dir}: {e}"))?;
        for (i, (name, table)) in self.names.iter().zip(&self.tables).enumerate() {
            let path = std::path::Path::new(dir).join(format!("O{}_{name}.hex", i + 1));
            let mut text = String::new();
            for row in table.as_chunks::<16>().0 {
                for &v in row {
                    text.push(char::from_digit(v.into(), 16).unwrap());
                }
                text.push('\n');
            }
            fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            println!("Saved {}.", path.display());
        }
        Ok(())
    }

    pub fn push(&mut self, name: String, table: Vec<u8>) {
        self.names.push(name);
        self.tables.push(table);
    }

    pub fn align(&mut self) -> Result<(), String> {
        if !(1..=2).contains(&self.tables.len()) {
            return Err("design expects one or two targets".into());
        }
        let rows = self.tables.iter().map(Vec::len).max().unwrap();
        if rows == 1024 && self.tables.len() > 1 {
            return Err("four-mode design needs one 1024-row target".into());
        }
        for table in &mut self.tables {
            if table.len() < rows {
                table.extend_from_within(..);
            }
        }
        Ok(())
    }
}

pub fn parse_design_table(text: &str) -> Result<Vec<u8>, String> {
    let mut digits = Vec::new();
    for ch in text.chars().filter(|c| !c.is_whitespace()) {
        let v = ch
            .to_digit(16)
            .ok_or("expected 256, 512 or 1024 hex digits")? as u8;
        digits.push(v);
    }
    if matches!(digits.len(), 256 | 512 | 1024) {
        Ok(digits)
    } else {
        Err(format!(
            "expected 256, 512 or 1024 hex digits, got {}",
            digits.len()
        ))
    }
}

pub fn verify(circuit: &Circuit, spec: &Spec) -> Result<(), String> {
    for a in 0..16 {
        for b in 0..16 {
            let output = circuit.evaluate(a, b);
            if output != spec[usize::from(a) * 16 + usize::from(b)] {
                return Err(format!("verification failed at A={a}, B={b}: {output}"));
            }
        }
    }
    Ok(())
}

pub fn load_target(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let result = if path.extension().is_some_and(|ext| ext == "hw") {
        crate::compiler::parse(&text).and_then(|p| p.single_table())
    } else {
        parse_design_table(&text)
    };
    result.map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{circuit::B, search::synthesize};
    #[test]
    fn minimum_sizes_and_budget() {
        for (name, n) in [
            ("sub", 1),
            ("cmp", 1),
            ("min", 2),
            ("sat-add", 3),
            ("excess", 2),
        ] {
            let t = builtin(name).unwrap();
            assert!(synthesize(&t, n - 1).0.is_none());
            let solution = synthesize(&t, n).0.unwrap();
            assert_eq!(solution.gates.len(), n);
            verify(&solution, &t).unwrap();
        }
    }
    #[test]
    fn tables() {
        for s in ["a".repeat(255), "g".repeat(256), "0".repeat(257)] {
            assert!(parse_design_table(&s).is_err());
        }
        let row = "0123456789ABCDEF\n";
        let t: Spec = parse_design_table(&row.repeat(16))
            .unwrap()
            .try_into()
            .unwrap();
        let c = synthesize(&t, 0).0.unwrap();
        assert_eq!(c.output, B);
        verify(&c, &t).unwrap();
    }
}
