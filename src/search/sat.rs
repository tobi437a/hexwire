//! Counterexample-guided bounded synthesis. Structure variables are shared
//! across rows. Every counterexample adds a new copy of the datapath.
use super::*;
use varisat::{ExtendFormula, Lit, Solver};

struct Slot {
    rear: Vec<(usize, Lit)>,
    side: Vec<(usize, Lit)>,
    subtract: Lit,
}

fn pin(s: &mut Solver, end: usize) -> Vec<(usize, Lit)> {
    let choices: Vec<_> = (0..end)
        .filter(|&i| !matches!(i, C | D | ZERO))
        .map(|i| (i, s.new_lit()))
        .collect();
    s.add_clause(&choices.iter().map(|&(_, l)| l).collect::<Vec<_>>());
    for (i, &(_, x)) in choices.iter().enumerate() {
        for &(_, y) in &choices[..i] {
            s.add_clause(&[!x, !y]);
        }
    }
    choices
}

type Word = [Lit; 4];

fn mux(s: &mut Solver, choices: &[(usize, Lit)], values: &[Word]) -> Word {
    std::array::from_fn(|bit| {
        let v = s.new_lit();
        for &(src, pick) in choices {
            let x = values[src][bit];
            s.add_clause(&[!pick, !x, v]);
            s.add_clause(&[!pick, x, !v]);
        }
        v
    })
}

fn gate(s: &mut Solver, sub: Lit, rear: Word, side: Word, low: Lit) -> Word {
    let mut borrow = low;
    let diff: Word = std::array::from_fn(|i| {
        let (a, b, c) = (rear[i], side[i], borrow);
        let x = s.new_lit();
        borrow = s.new_lit();
        // Full subtractor. Borrow out is majority(!a,b,c).
        for (u, v) in [(!a, b), (!a, c), (b, c)] {
            s.add_clause(&[!u, !v, borrow]);
            s.add_clause(&[u, v, !borrow]);
        }
        for mask in 0u8..8 {
            let when = |lit: Lit, bit: usize| if mask & (1u8 << bit) != 0 { !lit } else { lit };
            s.add_clause(&[
                when(a, 0),
                when(b, 1),
                when(c, 2),
                if mask.count_ones() % 2 == 1 { x } else { !x },
            ]);
        }
        x
    });
    std::array::from_fn(|i| {
        let y = s.new_lit();
        s.add_clause(&[!borrow, !y]);
        for (select, v) in [(sub, diff[i]), (!sub, rear[i])] {
            s.add_clause(&[!select, !y, v]);
            s.add_clause(&[!select, borrow, y, !v]);
        }
        y
    })
}

fn at_size(spec: &Spec, count: usize) -> Result<Option<Circuit>, String> {
    let mut s = Solver::new();
    let low = s.new_lit();
    s.add_clause(&[!low]);
    let slots: Vec<_> = (INPUTS..INPUTS + count)
        .map(|id| {
            let rear = pin(&mut s, id);
            let side = pin(&mut s, id);
            // Equal pins, zero pins and unused gates cannot occur in a
            // minimum circuit. All smaller sizes have already been excluded.
            for ((_, a), (_, b)) in rear.iter().zip(&side) {
                s.add_clause(&[!*a, !*b]);
            }
            Slot {
                rear,
                side,
                subtract: s.new_lit(),
            }
        })
        .collect();
    for i in 0..count - 1 {
        let consumers: Vec<_> = slots[i + 1..]
            .iter()
            .flat_map(|g| g.rear.iter().chain(&g.side))
            .filter_map(|&(id, l)| (id == INPUTS + i).then_some(l))
            .collect();
        s.add_clause(&consumers);
    }
    let inputs = crate::settled::inputs_for::<4>();
    let target = Signal::pack(spec);
    let mut row = spec.iter().position(|&x| x != 0).unwrap();
    loop {
        let mut values: Vec<Word> = inputs
            .iter()
            .map(|v| std::array::from_fn(|i| if v.at(row) & (1 << i) != 0 { !low } else { low }))
            .collect();
        for slot in &slots {
            let rear = mux(&mut s, &slot.rear, &values);
            let side = mux(&mut s, &slot.side, &values);
            values.push(gate(&mut s, slot.subtract, rear, side, low));
        }
        for (i, &lit) in values.last().unwrap().iter().enumerate() {
            s.add_clause(&[if spec[row] & (1 << i) != 0 { lit } else { !lit }]);
        }
        if !s.solve().map_err(|e| e.to_string())? {
            return Ok(None);
        }
        let model = s.model().ok_or("missing SAT model")?;
        let read = |opts: &[(usize, Lit)]| opts.iter().find(|(_, l)| model.contains(l)).unwrap().0;
        let mut signals = inputs.to_vec();
        let mut gates = Vec::new();
        for g in &slots {
            let rear = read(&g.rear);
            let side = read(&g.side);
            let mode = if model.contains(&g.subtract) {
                Mode::Sub
            } else {
                Mode::Compare
            };
            gates.push(Gate { rear, side, mode });
            signals.push(signals[rear].apply(&signals[side], mode));
        }
        let result = signals.last().unwrap();
        if *result == target {
            return Ok(Some(Circuit {
                gates,
                outputs: vec![INPUTS + count - 1],
            }));
        }
        row = (0..256).find(|&r| result.at(r) != spec[r]).unwrap();
    }
}

pub fn solve(spec: &Spec, max: usize) -> Result<Option<Circuit>, String> {
    if let (Some(c), _) = synthesize(spec, 0) {
        return Ok(Some(c));
    }
    for n in 1..=max {
        if let Some(c) = at_size(spec, n)? {
            return Ok(Some(c));
        }
    }
    Ok(None)
}

#[test]
fn agrees_with_enumeration() {
    for name in ["sub", "cmp", "min", "max", "sat-add", "abs", "xor"] {
        let spec = crate::specs::builtin(name).unwrap();
        let result = solve(&spec, 3).unwrap();
        let size = |c: &Circuit| c.gates.len();
        assert_eq!(
            result.as_ref().map(size),
            synthesize(&spec, 3).0.as_ref().map(size)
        );
        if let Some(c) = result {
            crate::specs::verify(&c, &[spec]).unwrap();
        }
    }
}
