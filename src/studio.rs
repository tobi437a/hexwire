//! Offline browser worker. The only mutable state is the displayed build
//! and a byte buffer borrowed by JS between calls. No filesystem or WASI.
use hexwire::{
    circuit::{self, PORTS},
    compiler,
    design::{self, Constraints, InputMode, RankMode},
    import::{self, Import, Ports},
    layout::{Block::*, Layout, Pos},
    nbt,
    physical::Compiled,
    search::Signal,
    settled::{inputs_for, rank_layout},
    specs::{self, Targets},
    synthesis::{self, optimize::Options},
};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::HashMap};

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn progress(ptr: *const u8, len: usize);
}

struct Build {
    net: Compiled,
    rows: usize,
    // An imported build also saves in its own format and materials.
    original: Option<Vec<u8>>,
}

fn bytes(v: &Value) -> Result<Vec<u8>, String> {
    v.as_array()
        .ok_or("Missing file data")?
        .iter()
        .map(|n| {
            n.as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .ok_or_else(|| "Invalid file data".to_string())
        })
        .collect()
}

fn rank(req: &Value) -> Result<RankMode, String> {
    Ok(match req.as_str() {
        Some("speed") => RankMode::Fast,
        Some("floor") => RankMode::Floor,
        Some("quiet") => RankMode::GlitchFree,
        Some("devices") => RankMode::Latency,
        _ => return Err("Unknown optimization priority".into()),
    })
}

// {"inputs": {"A": [x,y,z]}, "pads": [[x,y,z]]}, either may be missing.
fn ports(req: &Value) -> Result<Ports, String> {
    let pos = |v: &Value| {
        let n = |i: usize| v[i].as_i64().filter(|n| (0..48).contains(n));
        match (n(0), n(1), n(2)) {
            (Some(x), Some(y), Some(z)) => Ok(Pos(x as i32, y as i32, z as i32)),
            _ => Err("Invalid port position".to_string()),
        }
    };
    let mut ports = Ports::default();
    for (name, v) in req["inputs"].as_object().into_iter().flatten() {
        ports.add(
            circuit::input(name).ok_or("Expected A, B, C or D")?,
            pos(v)?,
        )?;
    }
    for v in req["pads"].as_array().into_iter().flatten() {
        ports.outputs.insert(pos(v)?);
    }
    Ok(ports)
}

fn port_json(ports: &Ports) -> Value {
    let inputs: serde_json::Map<_, _> = ports
        .inputs
        .iter()
        .map(|(&k, p)| (circuit::name(k), json!([p.0, p.1, p.2])))
        .collect();
    let mut pads: Vec<_> = ports.outputs.iter().collect();
    pads.sort_by_key(|p| p.scan_order());
    let pads: Vec<_> = pads.iter().map(|p| json!([p.0, p.1, p.2])).collect();
    json!({"inputs": inputs, "pads": pads})
}

fn inspect(req: &Value) -> Result<Value, String> {
    let p = import::preview(&bytes(&req["file"])?, &ports(req)?)?;
    let cells: Vec<_> = p
        .blocks
        .iter()
        .map(|b| {
            json!({"x":b.pos.0, "y":b.pos.1, "z":b.pos.2, "kind":b.name,
                "props":b.props, "port":null, "fixed":null})
        })
        .collect();
    Ok(
        json!({"size":[p.size.0, p.size.1, p.size.2], "format":p.format, "cells":cells,
        "ports":port_json(&p.ports), "notes":p.notes, "problem":p.problem, "blocked":p.blocked}),
    )
}

fn send_progress(info: &Value) {
    let payload = info.to_string().into_bytes();
    unsafe { progress(payload.as_ptr(), payload.len()) };
}

fn stats(d: &design::Design) -> Value {
    json!({"devices":d.devices, "mean":d.timing.mean(), "peak":d.timing.worst,
        "glitches":d.timing.glitches.trials})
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
        let (Pos(x0, y0, z0), Pos(w, h, l)) = (grid.min, grid.size);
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
        Ok((
            Self {
                net,
                rows,
                original: None,
            },
            info,
        ))
    }

    // Show an imported layout in the coordinates and materials of its file.
    fn from_import(
        source: &Import,
        layout: &Layout,
        targets: &Targets,
    ) -> Result<(Self, Value), String> {
        let Targets { names, tables } = targets;
        let (mut build, mut info) =
            Self::from_layout(layout.clone(), names.clone(), tables, source.ports.rows())?;
        let kinds: HashMap<_, _> = source.names()?;
        let grid = &build.net.grid;
        let Pos(w, h, l) = source.size();
        info["size"] = json!([w, h, l]);
        let before = hexwire::grid::Grid::new(&source.layout)?;
        let mut changes = vec![];
        for (i, &(p, b)) in grid.cells.iter().enumerate() {
            let old = before.at(p);
            let cell = &mut info["cells"][i];
            (cell["x"], cell["y"], cell["z"]) = (json!(p.0), json!(p.1), json!(p.2));
            if old == Some(b) {
                if let Some(kind) = kinds.get(&p) {
                    cell["kind"] = json!(kind);
                }
            } else if let Some(old) = old {
                let nbt::State(kind, props) = nbt::state(&before, p, old);
                let props: serde_json::Map<_, _> = props
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), json!(v)))
                    .collect();
                changes.push(json!({"i":i, "kind":kind, "props":props}));
            }
        }
        info["changes"] = json!(changes);
        info["ports"] = port_json(&source.ports);
        info["format"] = json!(source.format());
        info["notes"] = json!(source.notes);
        let hex = |t: &Vec<u8>| -> String {
            let digit = |&v: &u8| char::from_digit(v.into(), 16).unwrap();
            t.iter().map(digit).collect()
        };
        info["tables"] = json!(tables.iter().map(hex).collect::<Vec<_>>());
        build.original = Some(source.draft(layout)?);
        Ok((build, info))
    }

    fn import(req: &Value) -> Result<(Self, Value), String> {
        let source = Import::open(bytes(&req["file"])?, ports(req)?)?;
        let (seed, targets) = source.analyze(false)?;
        let before = stats(&seed);
        let row = preview_row(req, source.ports.rows());
        let mut best = seed.clone();
        if !req["kept"].is_null() {
            // The best build so far of a search the user stopped.
            best = Import::open(bytes(&req["kept"])?, source.ports.clone())?
                .analyze(false)?
                .0;
        } else if !req["improve"].is_null() {
            let rank = rank(&req["improve"])?;
            let live = req["op"] == "build";
            best = source
                .improve(seed, &targets.tables, rank, |d| {
                    if !live {
                        return;
                    }
                    if let Ok((build, mut info)) = Self::from_import(&source, &d.layout, &targets) {
                        info["power"] = build.power(row);
                        info["nbt"] = json!(build.original);
                        info["before"] = before.clone();
                        send_progress(&info);
                    }
                })?
                .design;
        }
        let saved = source.export(&best, &targets.tables)?;
        let (mut build, mut info) = Self::from_import(&source, &best.layout, &targets)?;
        build.original = Some(saved);
        info["before"] = before;
        Ok((build, info))
    }

    fn power(&self, row: usize) -> Value {
        let stable = self.net.settled(&inputs_for::<16>());
        json!(stable.iter().map(|s| s.at(row)).collect::<Vec<u8>>())
    }

    fn new(req: &Value) -> Result<(Self, Value), String> {
        if !req["file"].is_null() {
            return Self::import(req);
        }
        let Targets { names, tables } = targets(req)?;
        let rows = tables.first().ok_or("Missing output")?.len();
        let mut fallback = false;
        let layout = if !req["fixture"].is_null() {
            import::library_layout(&bytes(&req["fixture"])?)?
        } else {
            let limits = Constraints {
                inputs: if req["wire"] == true {
                    InputMode::Wire
                } else {
                    InputMode::Barrel
                },
                rank: rank(&req["rank"])?,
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
            let row = preview_row(req, rows);
            let expected_tables = tables.clone();
            let preview_names = names.clone();
            let mut best_score = None;
            let d = design::with_progress(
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
                            info["power"] = preview.power(row);
                            info["nbt"] = json!(encoded.data);
                            send_progress(&info);
                        }
                    }
                },
                || Options::default().build(&tables, limits, expanded),
            )
            .map_err(|e| {
                if e.contains("no routable design") {
                    "No circuit found within Studio's 512 devices. Try the other input type, \
                     allow torches, or split the function into simpler steps."
                        .into()
                } else {
                    e
                }
            })?;
            fallback = synthesis::is_table(&d);
            d.layout
        };
        let (build, mut info) = Self::from_layout(layout, names, &tables, rows)?;
        info["fallback"] = json!(fallback);
        Ok((build, info))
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

fn preview_row(req: &Value, rows: usize) -> usize {
    let row = req["preview"].as_u64().filter(|&v| v < rows as u64);
    row.unwrap_or(0) as usize
}

fn handle(data: &[u8]) -> Result<Vec<u8>, String> {
    let req: Value = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    if req["op"] == "inspect" {
        return Ok(inspect(&req)?.to_string().into_bytes());
    }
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
            Some("original") => build.original.clone().ok_or("Not an imported build".into()),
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
