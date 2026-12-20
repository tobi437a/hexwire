use crate::{
    circuit::Circuit,
    search::{Spec, table, table3},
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
    match name {
        "alu-mix" => Ok([
            table(|a, b| (a + b).min(15)),
            table(u8::saturating_sub),
            table(u8::min),
            table(u8::max),
        ]
        .concat()),
        "alu4" => Ok([
            table(u8::saturating_sub),
            table(|_, _| 0),
            table(|a, b| (a + b).min(15)),
            table(|_, b| b),
        ]
        .concat()),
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

pub fn align_tables(tables: &mut [Vec<u8>]) {
    if tables.iter().any(|t| t.len() == 512) {
        for t in tables {
            if t.len() == 256 {
                t.extend_from_within(..);
            }
        }
    }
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
            verify(&solution, &[t]).unwrap();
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
        assert_eq!(c.outputs, [B]);
        verify(&c, &[t]).unwrap();
    }
}
