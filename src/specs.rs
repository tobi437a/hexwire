use crate::{
    circuit::Circuit,
    search::{Spec, extend, table, table3},
};

pub fn builtin(name: &str) -> Result<Spec, String> {
    Ok(match name {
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
    match name {
        "full-sum" => Ok(table3(|a, b, c| (a + b + u8::from(c > 0)) % 16)),
        "full-carry" => Ok(table3(|a, b, c| {
            15 * u8::from(a + b + u8::from(c > 0) >= 16)
        })),
        "full-diff" => Ok(table3(|a, b, c| (16 + a - b - u8::from(c > 0)) % 16)),
        "full-borrow" => Ok(table3(|a, b, c| 15 * u8::from(a < b + u8::from(c > 0)))),
        _ => builtin(name).map(|s| s.to_vec()),
    }
}

pub fn parse_design_table(text: &str) -> Result<Vec<u8>, String> {
    let mut digits = Vec::new();
    for ch in text.chars().filter(|c| !c.is_whitespace()) {
        let v = ch.to_digit(16).ok_or("expected 256 or 512 hex digits")? as u8;
        digits.push(v);
    }
    if matches!(digits.len(), 256 | 512) {
        Ok(digits)
    } else {
        Err(format!(
            "expected 256 or 512 hex digits, got {}",
            digits.len()
        ))
    }
}

pub fn align_tables(tables: &mut [Vec<u8>]) {
    if tables.iter().any(|t| t.len() == 512) {
        for t in tables {
            if t.len() == 256 {
                let copy = t.clone();
                t.extend(copy);
            }
        }
    }
}

pub fn parse_table(text: &str) -> Result<Spec, String> {
    let mut spec = [0; 256];
    let mut chars = text.chars().filter(|c| !c.is_whitespace());
    for cell in &mut spec {
        *cell = chars
            .next()
            .and_then(|ch| ch.to_digit(16))
            .ok_or("expected 256 hex digits")? as u8;
    }
    if chars.next().is_some() {
        return Err("too many digits, expected 256".into());
    }
    Ok(spec)
}

pub fn verify(circuit: &Circuit, specs: &[Spec]) -> Result<(), String> {
    for a in 0..16 {
        for b in 0..16 {
            let outputs = circuit.evaluate(a, b);
            if !outputs.iter().copied().eq(specs
                .iter()
                .map(|t| t[usize::from(a) * 16 + usize::from(b)]))
            {
                return Err(format!("verification failed at A={a}, B={b}: {outputs:?}"));
            }
        }
    }
    Ok(())
}

// Provide intermediate truth tables, letting the search choose all wiring.
pub fn split_add() -> Circuit {
    let c = extend(&Circuit::default(), &builtin("sat-add").unwrap(), 3)
        .0
        .unwrap();
    let sum = c.outputs[0];
    let mut c = extend(&c, &builtin("excess").unwrap(), 1).0.unwrap();
    c.outputs.insert(0, sum);
    c
}

pub fn adder() -> Circuit {
    let mut c = split_add();
    let mut stage = |spec, budget| {
        c = extend(&c, &spec, budget)
            .0
            .expect("adder stage within budget");
        c.outputs[0]
    };
    let carry = stage(builtin("carry").unwrap(), 3);
    stage(table(|a, b| (a + b).saturating_sub(16)), 1);
    let sum = stage(builtin("wrap").unwrap(), 2);
    c.outputs = vec![sum, carry];
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{circuit::B, search::synthesize};
    #[test]
    fn staged_adder_matches_arithmetic() {
        verify(
            &split_add(),
            &[builtin("sat-add").unwrap(), builtin("excess").unwrap()],
        )
        .unwrap();
        verify(
            &adder(),
            &[builtin("wrap").unwrap(), builtin("carry").unwrap()],
        )
        .unwrap();
    }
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
            verify(&solution, &[t]).unwrap();
        }
    }
    #[test]
    fn tables() {
        for s in ["a".repeat(255), "g".repeat(256), "0".repeat(257)] {
            assert!(parse_table(&s).is_err());
        }
        let row = "0123456789ABCDEF\n";
        let t = parse_table(&row.repeat(16)).unwrap();
        let c = synthesize(&t, 0).0.unwrap();
        assert_eq!(c.outputs, [B]);
        verify(&c, &[t]).unwrap();
    }
}
