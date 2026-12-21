//! Share export validation and the materialized grid across CLI commands.
use crate::{grid, layout, nbt, plan};
use std::fs;

#[derive(Default)]
pub(crate) struct Exports {
    pub svg: Option<String>,
    pub nbt: Option<String>,
    pub litematic: Option<String>,
    pub schem: Option<String>,
}

impl Exports {
    pub fn accepts(flag: &str) -> bool {
        matches!(flag, "--svg" | "--nbt" | "--schem" | "--litematic")
    }

    pub fn needs_grid(&self) -> bool {
        self.nbt.is_some() || self.litematic.is_some() || self.schem.is_some()
    }

    pub fn parse(
        &mut self,
        flag: &str,
        args: &mut impl Iterator<Item = String>,
    ) -> Result<(), String> {
        let path = args
            .next()
            .filter(|s| !s.starts_with("--"))
            .ok_or_else(|| format!("missing path for {flag}"))?;
        if [&self.nbt, &self.svg, &self.litematic, &self.schem]
            .into_iter()
            .flatten()
            .any(|other| other == &path)
        {
            return Err("use different files for each export".into());
        }
        let slot = match flag {
            "--schem" => &mut self.schem,
            "--litematic" => &mut self.litematic,
            "--svg" => &mut self.svg,
            "--nbt" => &mut self.nbt,
            _ => unreachable!(),
        };
        if slot.is_some() {
            return Err(format!("repeated {flag}"));
        }
        *slot = Some(path);
        Ok(())
    }

    pub fn save_schematics(&self, grid: &grid::Grid) -> Result<(), String> {
        if let Some(file) = &self.schem {
            fs::write(file, nbt::schem(grid)?).map_err(|e| format!("{file}: {e}"))?;
            println!("Saved {file}.");
        }
        if let Some(file) = &self.litematic {
            fs::write(file, nbt::litematic(grid)?).map_err(|e| format!("{file}: {e}"))?;
            println!("Saved {file}.");
        }
        Ok(())
    }

    pub fn save_plan(
        &self,
        board: &layout::Layout,
        depth: usize,
        names: &[String],
    ) -> Result<(), String> {
        if let Some(file) = &self.svg {
            fs::write(file, plan::svg(board, board.devices(), depth, names))
                .map_err(|e| format!("{file}: {e}"))?;
            println!("Saved {file}.");
        }
        Ok(())
    }

    pub fn save_build(&self, grid: &grid::Grid) -> Result<(), String> {
        self.save_schematics(grid)?;
        let Some(path) = &self.nbt else { return Ok(()) };
        let structure = nbt::encode(grid, grid.min, grid.size, |_| true)?;
        let [w, h, l] = structure.size;
        fs::write(path, structure.data).map_err(|e| format!("{path}: {e}"))?;
        let quantity = |n, singular, plural| {
            let noun = if n == 1 { singular } else { plural };
            format!("{n} {noun}")
        };
        println!(
            "Saved {path} ({w} x {h} x {l}, {}, {}, {}).",
            quantity(structure.comparators, "comparator", "comparators"),
            quantity(structure.repeaters, "repeater", "repeaters"),
            quantity(structure.torches, "torch", "torches")
        );
        use crate::circuit::{A, B, C, D};
        use layout::Block::{InputWire, Source};
        let ports = [
            (A, "A (blue)"),
            (B, "B (orange)"),
            (C, "C (lime, 0 or 15)"),
            (D, "D (magenta, 0 or 15)"),
        ];
        let labels: Vec<_> = ports
            .into_iter()
            .filter_map(|(id, label)| {
                grid.cells
                    .iter()
                    .any(|&(_, b)| b == Source(id) || b == InputWire(id))
                    .then_some(label)
            })
            .collect();
        if !labels.is_empty() {
            let action = if grid.cells.iter().any(|&(_, b)| matches!(b, InputWire(_))) {
                "Strongly power the input stones"
            } else {
                "Set the input barrels"
            };
            println!("{action} for {}.", labels.join(", "));
        }
        Ok(())
    }
}
