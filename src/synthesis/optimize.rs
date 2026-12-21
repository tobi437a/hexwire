//! Keep whole verified builds, including an unmodified seed when removing
//! devices makes some other objective worse.
use super::{dag, fallback, lookup};
use crate::{
    design::{self, Constraints, Design, RankMode},
    grid::Grid,
    layout::{Block::Repeater, Pos},
    physical::rewrite,
    profile::Profile,
    search::beam,
    settled::rank_layout,
};

#[derive(Default)]
pub struct Options {
    pub optimize: bool,
    pub pareto: bool,
    pub pick: Option<usize>,
    pub rom: bool,
    pub planar: bool,
}

struct Candidate {
    design: Design,
    start: usize,
    changes: usize,
    size: Pos,
}

impl Candidate {
    fn costs(&self) -> [u32; 7] {
        let Pos(x, y, z) = self.size;
        let t = self.design.timing;
        [
            self.design.devices as u32,
            t.worst.into(),
            t.total,
            (x * z) as u32,
            y as u32,
            t.glitches.trials,
            t.glitches.extra,
        ]
    }
}

fn dominates(a: &[u32; 7], b: &[u32; 7]) -> bool {
    a.iter().zip(b).all(|(x, y)| x <= y)
}

#[derive(Default)]
struct Frontier(Vec<Candidate>);

impl Frontier {
    fn offer(
        &mut self,
        design: Design,
        start: usize,
        changes: usize,
        limits: Constraints,
    ) -> Result<(), String> {
        if design.devices > limits.budget || design.depth > limits.depth {
            return Ok(());
        }
        let size = Grid::new(&design.layout)?.size;
        let c = Candidate {
            design,
            start,
            changes,
            size,
        };
        let cost = c.costs();
        if self.0.iter().any(|b| dominates(&b.costs(), &cost)) {
            return Ok(());
        }
        self.0.retain(|b| !dominates(&cost, &b.costs()));
        self.0.push(c);
        Ok(())
    }

    fn report(&self, selected: usize) {
        println!("Pareto designs found (estimated game ticks, dimensions include supports)");
        println!("    #  devices   peak    mean       X x  Y x  Z    glitches   extra  best for");
        let labels = [
            (0, "fewest devices"),
            (1, "fastest"),
            (3, "smallest floor"),
            (5, "fewest glitches"),
        ];
        for (i, c) in self.0.iter().enumerate() {
            let Pos(x, y, z) = c.size;
            let t = c.design.timing;
            let costs = c.costs();
            let best: Vec<_> = labels
                .iter()
                .filter_map(|&(j, label)| {
                    let key = |k: [u32; 7]| (k[j], if j == 1 || j == 5 { k[j + 1] } else { 0 });
                    self.0
                        .iter()
                        .all(|other| key(costs) <= key(other.costs()))
                        .then_some(label)
                })
                .collect();
            println!(
                "{} {:>3}  {:>7}  {:>5}  {:>6.3}      {x:>2} x {y:>2} x {z:>2}   {:>4}/{:<4}  {:>5}  {}",
                if selected == i + 1 { "*" } else { " " },
                i + 1,
                c.design.devices,
                t.worst,
                t.mean(),
                t.glitches.trials,
                t.trials,
                t.glitches.extra,
                best.join(", ")
            );
        }
        if self.0.len() > 1 {
            println!("Use --pick N with the same options to export a different row.");
        }
    }
}

// Score the actual materialized board, including substitutions in
// composed stages and ROMs where no logical cells survive.
fn materialize(d: &mut Design, targets: &[Vec<u8>], limits: Constraints) -> Result<(), String> {
    if limits.profile == Profile::Default {
        return Ok(());
    }
    let mut layout = d.layout.clone();
    limits.profile.materialize(&mut layout)?;
    if layout.0 != d.layout.0 {
        let (depth, timing) = rank_layout(&layout, targets, true)?;
        if depth == d.depth && timing == rank_layout(&d.layout, targets, true)?.1 {
            d.layout = layout;
            d.timing = timing;
        }
    }
    Ok(())
}

// Try the four physical settings at each existing repeater. Changing
// one delay can mask or expose a pulse elsewhere, so recheck every pad.
fn balance(d: &mut Design, targets: &[Vec<u8>], limits: Constraints) -> Result<(), String> {
    if limits.profile == Profile::Default || limits.tile.is_some() || d.devices > 512 {
        return Ok(());
    }
    let score = |t| RankMode::GlitchFree.score(t, d.devices, [0; 3]);
    d.timing = rank_layout(&d.layout, targets, true)?.1;
    for i in 0..d.layout.0.len() {
        if d.timing.glitches.trials == 0 {
            break;
        }
        let Repeater(dir, mut best) = d.layout.0[i].1 else {
            continue;
        };
        for delay in 1..=4 {
            if delay == best {
                continue;
            }
            d.layout.0[i].1 = Repeater(dir, delay);
            if let Ok((_, t)) = rank_layout(&d.layout, targets, true)
                && score(t) < score(d.timing)
            {
                best = delay;
                d.timing = t;
            }
        }
        d.layout.0[i].1 = Repeater(dir, best);
    }
    Ok(())
}

impl Options {
    pub fn build(
        &self,
        targets: &[Vec<u8>],
        limits: Constraints,
        expanded: Constraints,
    ) -> Result<Design, String> {
        let auto = !self.planar && limits.height.is_none();
        let compact = |l| {
            if auto {
                design::search_auto(targets, l)
            } else {
                design::search(targets, l)
            }
        };
        if self.pick.is_some() && !self.pareto {
            return Err("--pick requires --pareto".into());
        }
        if !self.optimize && !self.pareto {
            let mut d = if self.rom {
                lookup(targets, expanded)
            } else {
                compact(limits).or_else(|err| {
                    fallback(targets, limits, expanded).map_err(|why| format!("{err}. {why}"))
                })
            }?;
            materialize(&mut d, targets, limits)?;
            if limits.rank == RankMode::GlitchFree {
                balance(&mut d, targets, limits)?;
            }
            return Ok(d);
        }
        if limits.tile.is_some() {
            return Err("optimization requires an untiled design".into());
        }
        let mut seeds = vec![];
        let mut geometries = vec![limits];
        if auto {
            geometries.push(Constraints {
                height: Some(design::DEFAULT_HEIGHT),
                ..limits
            });
        }
        if !self.rom {
            if self.pareto {
                for &l in &geometries {
                    for rank in [
                        RankMode::Latency,
                        RankMode::Compact,
                        RankMode::Fast,
                        RankMode::GlitchFree,
                        RankMode::Floor,
                    ] {
                        if let Ok(d) = design::search(targets, Constraints { rank, ..l }) {
                            seeds.push(d);
                        }
                    }
                }
            } else if let Ok(d) = compact(limits) {
                seeds.push(d);
            }

            // Give wider logical candidates the same routers and port
            // restrictions as the small enumerator.
            if let [t] = targets
                && let Ok(spec) = t.as_slice().try_into()
                && let Some(c) = beam::solve(spec, beam::MAX.min(limits.budget))
            {
                for &l in &geometries {
                    if let Some(d) = dag::route_circuit(&c, targets, l) {
                        seeds.push(d);
                    }
                }
            }
        }
        if seeds.is_empty() {
            // A large initial build may shrink into the requested budget.
            // Check the final depth and count again before admission.
            let relaxed = Constraints {
                budget: usize::MAX,
                depth: usize::MAX,
                ..expanded
            };
            seeds.push(if self.rom {
                lookup(targets, relaxed)?
            } else {
                fallback(targets, limits, relaxed)?
            });
        }
        let mut front = Frontier::default();
        for (i, seed) in seeds.iter().enumerate() {
            if seeds[..i].iter().any(|d| d.layout.0 == seed.layout.0) {
                continue;
            }
            let mut d = seed.clone();
            materialize(&mut d, targets, limits)?;
            (d.depth, d.timing) = rank_layout(&d.layout, targets, true)?;
            let start = d.devices;
            front.offer(d.clone(), start, 0, expanded)?;
            // A fast, aggressive splice can block a quieter later one.
            // Keep each nondominated intermediate, even within a pass.
            let ranks: &[RankMode] = if self.pareto {
                &[RankMode::Latency, RankMode::GlitchFree]
            } else {
                std::slice::from_ref(&limits.rank)
            };
            for &rank in ranks {
                let mut current = d.clone();
                rewrite::shrink(
                    &mut current,
                    targets,
                    Constraints { rank, ..expanded },
                    |candidate, changes| front.offer(candidate.clone(), start, changes, expanded),
                )?;
            }
        }
        if limits.profile != Profile::Default
            && (self.pareto || limits.rank == RankMode::GlitchFree)
        {
            for c in front
                .0
                .iter()
                .map(|c| (c.design.clone(), c.start, c.changes))
                .collect::<Vec<_>>()
            {
                let (mut d, start, changes) = c;
                balance(&mut d, targets, limits)?;
                front.offer(d, start, changes, expanded)?;
            }
        }
        if front.0.is_empty() {
            return Err("no optimized layout fits the device and depth limits".into());
        }
        front
            .0
            .sort_by_cached_key(|c| c.design.physical_score(limits.rank));
        let pick = self.pick.unwrap_or(1);
        if !(1..=front.0.len()).contains(&pick) {
            return Err(format!("expected --pick 1..{}", front.0.len()));
        }
        if self.pareto {
            front.report(pick);
        }
        let c = front.0.swap_remove(pick - 1);
        println!(
            "Local rewrites: {} accepted, {} -> {} devices.",
            c.changes, c.start, c.design.devices
        );
        Ok(c.design)
    }
}

#[test]
fn keep_a_glitch_tradeoff_but_remove_dominated_results() {
    let a = [5, 6, 40, 12, 2, 4, 8];
    let b = [6, 6, 40, 12, 2, 1, 1];
    let c = [6, 6, 40, 12, 2, 4, 8];
    assert!(!dominates(&a, &b) && !dominates(&b, &a));
    assert!(dominates(&a, &c) && dominates(&b, &c));
}

#[test]
fn balance_a_merge_without_adding_a_device() {
    use crate::{
        circuit::{A, B},
        layout::{Block::*, Dir::*, Layout},
        search::table,
    };
    let targets = [table(|a, b| 15 * u8::from(a.max(b) > 0)).to_vec()];
    let layout = Layout(vec![
        (Pos(0, 0, 0), InputWire(A)),
        (Pos(1, 0, 0), Repeater(West, 1)),
        (Pos(2, 0, 0), Repeater(West, 1)),
        (Pos(3, 0, 0), Repeater(West, 1)),
        (Pos(4, 0, 0), Pad),
        (Pos(5, 0, 0), Repeater(East, 1)),
        (Pos(6, 0, 0), InputWire(B)),
    ]);
    let (depth, timing) = rank_layout(&layout, &targets, true).unwrap();
    let mut d = Design {
        devices: layout.devices(),
        layout,
        depth,
        timing,
        cells: vec![],
        pads: vec![],
    };
    balance(
        &mut d,
        &targets,
        Constraints {
            profile: Profile::Computational,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(timing.glitches.trials > 0);
    assert_eq!(d.timing.glitches.trials, 0);
    assert_eq!(d.layout.0[5].1, Repeater(East, 3));
    assert_eq!(d.timing.worst, 6);
    assert_eq!(d.layout.devices(), 4);
}
