use crate::circuit::{Id, Mode};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Footprint(pub i32, pub i32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Pos(pub i32, pub i32, pub i32);

impl Pos {
    pub fn inside(self, Pos(w, h, l): Pos) -> bool {
        let Pos(x, y, z) = self;
        (0..w).contains(&x) && (0..h).contains(&y) && (0..l).contains(&z)
    }

    pub fn step(self, dir: Dir) -> Pos {
        let Pos(x, y, z) = self;
        match dir {
            Dir::West => Pos(x - 1, y, z),
            Dir::East => Pos(x + 1, y, z),
            Dir::North => Pos(x, y, z - 1),
            Dir::South => Pos(x, y, z + 1),
        }
    }

    pub fn offset(self, dx: i32, dy: i32, dz: i32) -> Self {
        Self(self.0 + dx, self.1 + dy, self.2 + dz)
    }

    pub fn above(self) -> Self {
        Self(self.0, self.1 + 1, self.2)
    }

    pub fn below(self) -> Self {
        Self(self.0, self.1 - 1, self.2)
    }

    pub fn rotate(self) -> Self {
        Self(-self.2, self.1, self.0)
    }

    pub fn flip_z(self) -> Self {
        Self(self.0, self.1, -self.2)
    }

    pub fn scan_order(self) -> (i32, i32, i32) {
        (self.1, self.2, self.0)
    }
}

// Java's 'facing' property points back toward the rear input.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Dir {
    West,
    East,
    North,
    South,
}

impl Dir {
    pub fn parse(s: &str) -> Result<Dir, String> {
        match s {
            "west" => Ok(Dir::West),
            "east" => Ok(Dir::East),
            "north" => Ok(Dir::North),
            "south" => Ok(Dir::South),
            _ => Err(format!("expected west, east, north or south, got '{s}'")),
        }
    }

    pub fn rotate(self) -> Self {
        match self {
            Self::West => Self::North,
            Self::East => Self::South,
            Self::North => Self::East,
            Self::South => Self::West,
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::West => Self::East,
            Self::East => Self::West,
            Self::North => Self::South,
            Self::South => Self::North,
        }
    }

    pub fn flip_z(self) -> Self {
        match self {
            Self::North => Self::South,
            Self::South => Self::North,
            d => d,
        }
    }

    pub fn sides(self) -> [Dir; 2] {
        match self {
            Self::West | Self::East => [Self::North, Self::South],
            Self::North | Self::South => [Self::West, Self::East],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Block {
    Comparator(Dir, Mode),
    Repeater(Dir, u8),
    Torch,
    WallTorch(Dir), // direction toward the support
    Target,
    Furnace(u8),
    Lectern(u8),
    Cake(u8),
    Observer(Dir), // direction toward the observed block
    Bulb,
    StickyPiston(Dir), // direction toward the power input
    PoweredRail(Dir),
    Source(Id),
    InputWire(Id),
    Barrel(u8),
    Solid,
    Glass,
    TopSlab,
    Conductor,
    Wire,
    Pad,
}

#[derive(Default, Debug, Clone)]
pub struct Layout(pub Vec<(Pos, Block)>);

impl Block {
    fn direction(&mut self) -> Option<&mut Dir> {
        match self {
            Self::Comparator(d, _)
            | Self::Repeater(d, _)
            | Self::WallTorch(d)
            | Self::Observer(d)
            | Self::StickyPiston(d)
            | Self::PoweredRail(d) => Some(d),
            _ => None,
        }
    }

    pub fn torch(self) -> bool {
        matches!(self, Self::Torch | Self::WallTorch(_))
    }

    pub fn sequential(self) -> bool {
        matches!(
            self,
            Self::Observer(_) | Self::Bulb | Self::StickyPiston(_) | Self::PoweredRail(_)
        )
    }

    pub fn delay(self) -> usize {
        match self {
            Self::Repeater(_, n) => n.into(),
            _ => 1,
        }
    }
}

impl Layout {
    pub fn rotate(&mut self) {
        for (p, b) in &mut self.0 {
            *p = p.rotate();
            if let Some(d) = b.direction() {
                *d = d.rotate();
            }
        }
    }

    pub fn flip_z(&mut self) {
        for (p, b) in &mut self.0 {
            *p = p.flip_z();
            if let Some(d) = b.direction() {
                *d = d.flip_z();
            }
        }
    }

    pub fn devices(&self) -> usize {
        self.0
            .iter()
            .filter(|(_, b)| {
                matches!(
                    b,
                    Block::Comparator(..)
                        | Block::Repeater(..)
                        | Block::Observer(_)
                        | Block::Bulb
                        | Block::StickyPiston(_)
                ) || b.torch()
            })
            .count()
    }

    pub fn pads(&self) -> Vec<Pos> {
        let mut pads: Vec<_> = self
            .0
            .iter()
            .filter_map(|&(p, b)| (b == Block::Pad).then_some(p))
            .collect();
        pads.sort_by_key(|&p| p.scan_order());
        pads
    }

    pub fn at(&self, p: Pos) -> Option<Block> {
        self.0.iter().find(|(q, _)| *q == p).map(|&(_, b)| b)
    }

    pub fn bounds(&self) -> (Pos, Pos) {
        let mut min = self.0.first().map_or(Pos(0, 0, 0), |&(p, _)| p);
        let mut max = min;
        for &(Pos(x, y, z), _) in &self.0 {
            min = Pos(min.0.min(x), min.1.min(y), min.2.min(z));
            max = Pos(max.0.max(x), max.1.max(y), max.2.max(z));
        }
        (
            min,
            Pos(max.0 - min.0 + 1, max.1 - min.1 + 1, max.2 - min.2 + 1),
        )
    }
}
