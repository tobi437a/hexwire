//! Structural paths use the same directed dust graph as simulation.
use super::*;
use crate::{settled::inputs_for, specs::Targets};

impl Compiled {
    pub fn analyze(&self, rows: usize, verbose: bool) -> Targets {
        let values = self.settled(&inputs_for::<16>());
        let mut parents = vec![Vec::new(); values.len()];
        let mut delay = vec![0; values.len()];
        for w in &self.dust {
            parents[w.id] = w.paths.iter().map(|&(i, _)| i).collect();
        }
        for d in &self.devices {
            parents[d.id] = d.inputs().collect();
            delay[d.id] = 2 * d.block.delay();
        }
        // Dust paths have already been collapsed to their active sources.
        // Visit each pad's fan-in, recording one longest path at each join.
        let mut time = vec![0; values.len()];
        let mut prev = vec![None; values.len()];
        let mut live = vec![false; values.len()];
        let mut targets = Targets::default();
        for (n, &pad) in self.pads.iter().enumerate() {
            let mut work = vec![(pad, false)];
            while let Some((id, visited)) = work.pop() {
                if live[id] {
                    continue;
                }
                if !visited {
                    work.push((id, true));
                    work.extend(parents[id].iter().map(|&i| (i, false)));
                    continue;
                }
                live[id] = true;
                prev[id] = parents[id].iter().copied().max_by_key(|&i| time[i]);
                time[id] = delay[id] + prev[id].map_or(0, |i| time[i]);
            }
            let table: Vec<_> = (0..rows).map(|i| values[pad].at(i)).collect();
            let label = if rows == 256 {
                [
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
                    "complement",
                    "xor",
                    "and",
                    "or",
                ]
                .into_iter()
                .find(|k| crate::specs::builtin(k).is_ok_and(|t| t.as_slice() == table))
            } else {
                [
                    "full-carry",
                    "full-sum",
                    "full-borrow",
                    "full-diff",
                    "alu-mix",
                    "alu4",
                ]
                .into_iter()
                .find(|k| crate::specs::design_builtin(k).is_ok_and(|t| t == table))
            }
            .unwrap_or("table");
            let mut path = vec![];
            let mut next = Some(pad);
            while let Some(id) = next {
                path.push(format!("{:?}", self.grid.cells[id].0));
                next = prev[id];
            }
            path.reverse();
            println!(
                "Output O{} ({label}) at {:?}, strength {}..{}.",
                n + 1,
                self.grid.cells[pad].0,
                table.iter().min().unwrap(),
                table.iter().max().unwrap()
            );
            println!(
                "  Critical path (structural, {} game ticks): {}",
                time[pad],
                if verbose || path.len() <= 10 {
                    path.join(" -> ")
                } else {
                    format!(
                        "{} -> ... -> {} ({} nodes, use --verbose)",
                        path[0],
                        path.last().unwrap(),
                        path.len()
                    )
                }
            );
            targets.push(label.into(), table);
        }
        let redundant: Vec<_> = self
            .devices
            .iter()
            .filter(|d| !live[d.id])
            .map(|d| self.grid.cells[d.id].0)
            .collect();
        println!(
            "Redundant devices outside all output paths: {}",
            redundant.len()
        );
        for p in redundant {
            println!("  {p:?}");
        }
        if verbose {
            for (id, &(p, b)) in self.grid.cells.iter().enumerate() {
                if !b.dust() && delay[id] == 0 {
                    continue;
                }
                let (lo, hi) = (0..rows)
                    .map(|i| values[id].at(i))
                    .fold((15, 0), |(lo, hi), v| (lo.min(v), hi.max(v)));
                println!("  {p:?} {b:?} strength {lo}..{hi}");
            }
            for w in &self.dust {
                for &(driver, loss) in &w.paths {
                    println!(
                        "  {:?} -> {:?} dust loss {loss}",
                        self.grid.cells[driver].0, self.grid.cells[w.id].0
                    );
                }
            }
        }
        targets
    }
}
