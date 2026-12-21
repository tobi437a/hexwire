//! Offline browser worker. The only mutable state is the displayed build
//! and a byte buffer borrowed by JS between calls. No filesystem or WASI.
use hexwire::{
    circuit::{self, PORTS},
    compiler,
    design::{self, Constraints, InputMode, RankMode},
    import,
    layout::{Block::*, Layout, Pos},
    nbt,
    physical::Compiled,
    search::Signal,
    settled::{inputs_for, rank_layout},
    specs::{self, Targets},
    synthesis::optimize::Options,
};
use serde_json::{Value, json};
use std::cell::RefCell;

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn progress(ptr: *const u8, len: usize);
}

struct Build {
    net: Compiled,
    rows: usize,
}

fn targets(req: &Value) -> Result<Targets, String> {
    if let Some(source) = req["source"].as_str() {
        return compiler::parse(source)?.tables();
    }
    let mut result = Targets::default();
    for spec in req["outputs"].as_array().ok_or("Missing outputs")? {
        let name = spec["name"].as_str().ok_or("Missing output name")?;
        let table = match spec["hex"].as_str() {
            Some(data) => specs::parse_design_table(data)?,
            None => specs::design_builtin(name)?,
        };
        result.push(name.to_owned(), table);
    }
    result.align()?;
    Ok(result)
}

impl Build {
    fn from_layout(
        layout: Layout,
        names: Vec<String>,
        tables: &[Vec<u8>],
        rows: usize,
    ) -> Result<(Self, Value), String> {
        let (_, t) = rank_layout(&layout, tables, true)?;
        let net = Compiled::build(&layout, tables.len())?;
        let grid = &net.grid;
        let Pos(w, h, l) = grid.size;
        let Pos(x0, y0, z0) = grid.min;
        let mut cells = vec![];
        for (i, &(p @ Pos(x, y, z), b)) in grid.cells.iter().enumerate() {
            let nbt::State(kind, props) = nbt::state(grid, p, b);
            let port = match b {
                Source(id) | InputWire(id) if PORTS.contains(&id) => Some(circuit::name(id)),
                Pad => Some(format!(
                    "O{}",
                    net.pads.iter().position(|&j| j == i).unwrap() + 1
                )),
                _ => None,
            };
            let fixed = match b {
                Barrel(n) | Cake(n) | Furnace(n) | Lectern(n) => Some(n),
                _ => None,
            };
            let props: serde_json::Map<_, _> = props
                .into_iter()
                .map(|(k, v)| (k.to_string(), json!(v)))
                .collect();
            cells.push(json!({"x":x-x0, "y":y-y0, "z":z-z0, "kind":kind,
                "props":props, "port":port, "fixed":fixed}));
        }
        let info = json!({"size":[w,h,l], "names":names, "cells":cells, "rows":rows, "pads":net.pads,
            "devices": layout.devices(), "mean": t.mean(), "peak":t.worst,
            "glitches":t.glitches.trials, "trials":t.trials});
        Ok((Self { net, rows }, info))
    }

    fn new(req: &Value) -> Result<(Self, Value), String> {
        let Targets { names, tables } = targets(req)?;
        let rows = tables.first().ok_or("Missing output")?.len();
        let layout = if let Some(bytes) = req["fixture"].as_array() {
            let bytes = bytes
                .iter()
                .map(|n| {
                    n.as_u64()
                        .and_then(|v| u8::try_from(v).ok())
                        .ok_or("Invalid library data")
                })
                .collect::<Result<Vec<_>, _>>()?;
            import::library_layout(&bytes)?
        } else {
            let limits = Constraints {
                inputs: if req["wire"] == true {
                    InputMode::Wire
                } else {
                    InputMode::Barrel
                },
                rank: match req["rank"].as_str() {
                    Some("speed") => RankMode::Fast,
                    Some("floor") => RankMode::Floor,
                    Some("quiet") => RankMode::GlitchFree,
                    Some("devices") => RankMode::Latency,
                    _ => return Err("Unknown optimization priority".into()),
                },
                torches: req["torches"] == true,
                ..Default::default()
            };
            let expanded = Constraints {
                height: Some(48),
                budget: 512,
                depth: 512,
                ..limits
            };
            let report_live = req["op"] == "build";
            let preview_row = req["preview"]
                .as_u64()
                .filter(|&v| v < rows as u64)
                .unwrap_or(0) as usize;
            let expected_tables = tables.clone();
            let preview_names = names.clone();
            let mut best_score = None;
            let inputs = inputs_for::<16>();
            design::with_progress(
                move |candidate, seen_targets| {
                    if !report_live || seen_targets != expected_tables.as_slice() {
                        return;
                    }
                    let score = candidate.physical_score(limits.rank);
                    if best_score.is_some_and(|b| score >= b) {
                        return;
                    }
                    best_score = Some(score);
                    if let Ok((preview, mut info)) = Self::from_layout(
                        candidate.layout.clone(),
                        preview_names.clone(),
                        &expected_tables,
                        rows,
                    ) {
                        let grid = &preview.net.grid;
                        if let Ok(encoded) = nbt::encode(grid, grid.min, grid.size, |_| true) {
                            let stable = preview.net.settled(&inputs);
                            let power: Vec<u8> = stable.iter().map(|s| s.at(preview_row)).collect();
                            info["power"] = json!(power);
                            info["nbt"] = json!(encoded.data);
                            let payload = info.to_string().into_bytes();
                            unsafe { progress(payload.as_ptr(), payload.len()) };
                        }
                    }
                },
                || Options::default().build(&tables, limits, expanded),
            )?
            .layout
        };
        Self::from_layout(layout, names, &tables, rows)
    }

    fn trace(&self, req: &Value) -> Result<Vec<u8>, String> {
        let row = |key: &str| {
            req[key]
                .as_u64()
                .filter(|&v| v < self.rows as u64)
                .map(|v| v as usize)
                .ok_or("Invalid input row")
        };
        let (from, to) = (row("from")?, row("to")?);
        let inputs = inputs_for::<16>();
        let stable = self.net.settled(&inputs);
        let next = inputs.map(|v| Signal::constant(v.at(to)));
        let mut frames = vec![];
        self.net.simulate(&stable, &[from; 512], &next, |signals| {
            frames.push(signals.iter().map(|v| v.at(0)).collect::<Vec<_>>());
            true
        });
        if frames
            .last()
            .unwrap()
            .iter()
            .zip(stable)
            .any(|(&n, s)| n != s.at(to))
        {
            return Err("The trace did not settle to the verified state".into());
        }
        Ok(json!({"frames":frames}).to_string().into_bytes())
    }
}

fn handle(data: &[u8]) -> Result<Vec<u8>, String> {
    let req: Value = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    ACTIVE.with_borrow_mut(|current| {
        if req["op"] == "build" || req["op"] == "compare" {
            let (build, info) = Build::new(&req)?;
            if req["op"] == "build" {
                *current = Some(build);
            }
            return Ok(info.to_string().into_bytes());
        }
        let build = current.as_ref().ok_or("Generate a circuit first")?;
        let grid = &build.net.grid;
        match req["op"].as_str() {
            Some("trace") => build.trace(&req),
            Some("nbt") => Ok(nbt::encode(grid, grid.min, grid.size, |_| true)?.data),
            Some("litematic") => nbt::litematic(grid),
            Some("schem") => nbt::schem(grid),
            _ => Err("Invalid operation".into()),
        }
    })
}

thread_local! {
    static ACTIVE: RefCell<Option<Build>> = const { RefCell::new(None) };
    static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

// The worker copies the request before calling exchange, then reads the
// refreshed pointer. A response is either JSON (including errors) or gzip.
#[unsafe(no_mangle)]
pub extern "C" fn reserve(len: usize) -> *mut u8 {
    BUFFER.with_borrow_mut(|b| {
        b.resize(len, 0);
        b.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn exchange() -> usize {
    BUFFER.with_borrow_mut(|b| {
        *b = handle(b).unwrap_or_else(|e| json!({"error":e}).to_string().into_bytes());
        b.len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn response() -> *const u8 {
    BUFFER.with_borrow(|b| b.as_ptr())
}
