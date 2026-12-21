use crate::layout::{Block::*, Layout};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    #[default]
    Default,
    Survival,
    Creative,
    Computational,
    Silent,
    Pistonless,
    Torchless,
}

impl Profile {
    pub fn parse(&mut self, args: &mut impl Iterator<Item = String>) -> Result<(), String> {
        if *self != Self::Default {
            return Err("repeated --profile".into());
        }
        *self = match args.next().as_deref() {
            Some("survival") => Self::Survival,
            Some("creative") => Self::Creative,
            Some("computational") => Self::Computational,
            Some("silent") => Self::Silent,
            Some("pistonless") => Self::Pistonless,
            Some("torchless") => Self::Torchless,
            _ => return Err(
                "expected --profile survival|creative|computational|silent|pistonless|torchless"
                    .into(),
            ),
        };
        Ok(())
    }

    // Keep the original barrel if its full cube is used for support,
    // power transmission or dust isolation. Input barrels stay adjustable.
    pub fn materialize(self, layout: &mut Layout) -> Result<(), String> {
        if matches!(self, Self::Creative | Self::Survival) {
            let grid = crate::grid::Grid::schematic(layout)?;
            for (p, b) in &mut layout.0 {
                let Barrel(n) = *b else { continue };
                let clear = grid.at(p.above()).is_none()
                    && matches!(grid.at(p.below()), Some(Solid | Conductor))
                    && crate::grid::DIRS.into_iter().all(|d| {
                        let q = p.step(d);
                        !matches!(grid.at(q), Some(Wire | Pad | WallTorch(_)))
                            && !matches!(grid.at(q),Some(Comparator(f,_)|Repeater(f,_)) if f==d)
                    });
                *b = match self {
                    Self::Creative if clear && n > 0 => Lectern(n),
                    Self::Survival if clear && (2..=14).contains(&n) && n % 2 == 0 => Cake(n),
                    Self::Survival => Furnace(n),
                    _ => *b,
                };
            }
        }
        self.check(layout)
    }

    pub fn check(self, layout: &Layout) -> Result<(), String> {
        for &(_, b) in &layout.0 {
            let denied = match self {
                Self::Silent => matches!(b, StickyPiston(_) | Bulb),
                Self::Pistonless => matches!(b, StickyPiston(_)),
                Self::Torchless => b.torch(),
                Self::Computational => b.sequential() || matches!(b, Cake(_) | Lectern(_)),
                _ => false,
            };
            if denied {
                return Err(format!("{self:?} profile excludes {b:?}"));
            }
        }
        Ok(())
    }
}
