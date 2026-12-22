const $ = (id) => document.getElementById(id);
const library = JSON.parse($("catalog").textContent);
const icons = {
  library: "M4 4v16M9 4v16M14 5l5 14",
  add: "M5 12h14M12 5v14",
  minus: "M5 12h14",
  prev: "M6 5v14M18 5l-9 7 9 7z",
  next: "M18 5v14M6 5l9 7-9 7z",
  play: "M7 4l12 8-12 8z",
  pause: "M8 5v14M16 5v14",
  left: "M15 5l-7 7 7 7",
  right: "M9 5l7 7-7 7",
  search: "M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0M15 15l6 6",
  share: "M9 8V5h11v15H9v-4M3 12h12m-4-4 4 4-4 4",
  download: "M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5",
  import: "M3 18V5h7l3 3h8v3M3 19l3-7h16l-3 7z",
  layers: "M2 7l10-5 10 5-10 5zM2 12l10 5 10-5M2 17l10 5 10-5",
  tag: "M3 3h9l9 9-9 9-9-9zM8 8h.1",
  chart: "M4 19V9m8 10V4m8 15v-6",
  reset: "M4 10a8 8 0 1 1 1 7M4 4v6h6",
  close: "M6 6l12 12M6 18 18 6",
  compare: "M4 7h16l-4-4M20 17H4l4 4",
  check: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0M8 12l3 3 6-7",
  spark: "M13 2 4 14h7l-1 8 10-12h-8z",
};
function icon(el, name) {
  el.querySelector("svg")?.remove();
  el.insertAdjacentHTML(
    "afterbegin",
    '<svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="' +
      icons[name] +
      '"/></svg>',
  );
}
document.querySelectorAll("[data-icon]").forEach((el) => icon(el, el.dataset.icon));
function add(parent, tag, text = "", className = "") {
  const el = document.createElement(tag);
  el.textContent = text;
  el.className = className;
  parent.append(el);
  return el;
}
function clear(id) {
  $(id).replaceChildren();
  return $(id);
}
function row(parent, key, value) {
  const el = add(parent, "div", "", "row");
  add(el, "span", key);
  add(el, "b", value);
  return el;
}
let timeout;
function notice(message) {
  clearTimeout(timeout);
  $("status").textContent = message;
  $("status").hidden = false;
  timeout = setTimeout(() => ($("status").hidden = true), 6500);
}
function modal(title) {
  pause();
  $("modalTitle").textContent = title;
  $("modal").showModal();
  return clear("body");
}
$("close").onclick = () => $("modal").close();
function tab(a, b, first) {
  $(a + "Tab").setAttribute("aria-pressed", first);
  $(b + "Tab").setAttribute("aria-pressed", !first);
}
const panels = { libraryTab: "library", designTab: "designer", importerTab: "importer" };
function left(shown) {
  for (const [button, panel] of Object.entries(panels)) {
    $(button).setAttribute("aria-pressed", panel === shown);
    $(panel).hidden = panel !== shown;
  }
}
for (const [button, panel] of Object.entries(panels)) $(button).onclick = () => left(panel);
const decode = (s) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0));
const wasm = WebAssembly.compile(decode($("wasm").textContent));
const workerURL = URL.createObjectURL(new Blob([$("worker").textContent], { type: "text/javascript" }));
function session(module) {
  const worker = new Worker(workerURL);
  let count = 0;
  const waiting = new Map();
  worker.onmessage = ({ data: { id, error, result, progress } }) => {
    const task = waiting.get(id);
    if (!task) return;
    if (progress) {
      task.onProgress?.(progress);
      return;
    }
    waiting.delete(id);
    if (error) task.reject(new Error(error));
    else task.resolve(result);
  };
  worker.onerror = () => stop("Could not run the WebAssembly worker.");
  function stop(reason = "Cancelled") {
    worker.terminate();
    for (const task of waiting.values()) task.reject(new Error(reason));
    waiting.clear();
  }
  return {
    stop,
    send: (command, onProgress) =>
      new Promise((resolve, reject) => {
        const id = ++count;
        waiting.set(id, { resolve, reject, onProgress });
        worker.postMessage({ id, command, module: id === 1 ? module : null });
      }),
  };
}
const scene = new Scene($("scene"), (i) => {
  $("inspect").hidden = i == null;
  if (i == null) return;
  const activeBoard = scene.build || board;
  const cell = activeBoard?.cells[i];
  if (!cell) return;
  const value = signal(cell) ? " · Power " + scene.power[i] : "";
  $("inspect").textContent = coords(cell) + " · " + describe(cell) + value;
});
$("plus").onclick = () => scene.zoomBy(1.2);
$("minus").onclick = () => scene.zoomBy(1 / 1.2);
$("reset").onclick = () => scene.reset();
$("top").onclick = () => scene.reset(scene.pitch !== Math.PI / 2 || scene.yaw !== 0);
$("tags").onclick = () => {
  scene.tags = !scene.tags;
  $("tags").setAttribute("aria-pressed", scene.tags);
  scene.draw();
};

let active,
  pending,
  board,
  spec,
  group,
  kin,
  failure,
  frames,
  from = 0,
  to = 0,
  tick = 0,
  layer = 0,
  timer;
const choices = new Map();
function symbol(g) {
  const name = g.outputs[0].name;
  if (g.title === "Sorter") return "⇅";
  if (g.title.includes("ALU")) return "◇";
  if (g.title.includes("adder")) return "+";
  if (g.title.includes("subtractor")) return "−";
  return (
    {
      carry: "↗",
      "full-carry": "↗",
      "full-borrow": "↘",
      abs: "Δ",
      min: "↓",
      max: "↑",
      eq: "=",
      ne: "≠",
      torch_le: "≤",
      "within:2": "≈",
      "range:3:8": "[ ]",
      slab_loss4: "−4",
      select_mux: "⑂",
      select_sat: "±",
      select_wrap: "%",
      select_abs: "Δ",
      select_min: "⇅",
      wrap: "+",
      and: "∧",
      or: "∨",
      xor: "⊻",
    }[name] || "◇"
  );
}
function list() {
  const q = $("search").value.toLowerCase().trim();
  const el = clear("list");
  library.forEach((g) => {
    const variants = Object.keys(g.variants);
    if (
      ![g.title, g.note, ...variants, ...g.outputs.map((o) => o.name)].join(" ").toLowerCase().includes(q)
    )
      return;
    const button = add(el, "button");
    button.setAttribute("aria-current", group === g);
    add(button, "b", symbol(g)).ariaHidden = "true";
    add(button, "span", g.title);
    if (variants.length > 1) add(button, "small", variants.length).title = "Designs";
    button.onclick = () => openSpec({ id: variants[0] });
  });
  $("count").textContent = el.childElementCount + (el.childElementCount === 1 ? " circuit" : " circuits");
  if (!el.childElementCount) add(el, "p", "No matches. Try “adder” or “ALU”.");
}
$("search").oninput = list;
// Imported files by number. A spec refers to one with `file`.
const imports = new Map();
const groupOf = (s) => findGroup(s.id || s.fn || imports.get(s.file)?.fn);
const family = (s) => groupOf(s)?.title ?? s.source ?? "file " + s.file;
const titleOf = (s) => imports.get(s.file)?.base || groupOf(s)?.title || "Custom circuit";
const findGroup = (id) => library.find((g) => Object.hasOwn(g.variants, id));
const firstId = (g) => Object.keys(g.variants)[0];
for (const g of library) $("function").add(new Option(g.title, firstId(g)));
$("function").add(new Option("Custom program…", "custom"));
function formMode() {
  const id = $("function").value;
  $("codeLabel").hidden = id !== "custom";
  const alu = findGroup(id)?.outputs[0].name.startsWith("alu");
  $("mode").disabled = !!alu;
  if (alu) $("mode").value = "wire";
}
$("function").onchange = formMode;
$("designer").onsubmit = (e) => {
  e.preventDefault();
  const fn = $("function").value;
  const s = {
    fn,
    wire: $("mode").value === "wire",
    rank: $("rank").value,
    torches: $("torches").checked,
  };
  if (fn === "custom") s.source = $("code").value;
  openSpec(s);
};
function command(s, op = "build", preview = 0) {
  const g = findGroup(s.id || s.fn);
  const source = imports.get(s.file);
  if (source && !s.redesign)
    return { op, file: source.bytes, ...source.ports, improve: s.improve, kept: s.kept, preview };
  if (source) s = { ...s, outputs: source.outputs };
  if (s.id) return { op, outputs: g.outputs, fixture: [...decode(g.variants[s.id])] };
  const outputs = s.outputs || g?.outputs;
  if (s.kept) return { op, outputs, source: s.source, fixture: s.kept };
  return { op, outputs, source: s.source, rank: s.rank, wire: s.wire, torches: s.torches, preview };
}
function label(s) {
  if (s.id) {
    const id = s.id;
    if (id.startsWith("low_") || id.endsWith("_low"))
      return id.includes("stack") ? "Low glitches · 3D" : "Low glitches";
    if (id.startsWith("auto_")) return "Auto";
    if (id.startsWith("stack_") || id.startsWith("spatial_")) return "Spatial";
    if (id.startsWith("fast_")) return "Speed";
    if (id.startsWith("compact_")) return "Compact";
    if (id.startsWith("shallow_")) return "Shallow";
    if (id.startsWith("flow_") || id === "select_sat") return "West to east";
    if (id === "wire_adder") return "Fewest devices";
    if (id.endsWith("_opt")) return "Optimized";
    if (id.endsWith("_free")) return "Flexible ports";
    return "Standard";
  }
  const priority = { speed: "Speed", devices: "Devices", floor: "Floor", quiet: "Glitches" };
  if (s.file && !s.redesign)
    return s.improve
      ? "Improved · " + priority[s.improve] + (s.kept ? " · best so far" : "")
      : "Your build";
  return (
    (s.redesign ? "Redesign · " : "") +
    priority[s.rank] +
    (s.torches ? " · torches allowed" : "") +
    (s.kept ? " · best so far" : "")
  );
}
function inputMode(r) {
  const input = r.cells.find((c) => c.port && !c.port.startsWith("O"));
  return !input ? "No" : input.kind === "barrel" ? "Barrel" : "Wire";
}
let bestProgress = null;
function busy(value, live = false) {
  $("busy").hidden = !value;
  $("busy").classList.toggle("live", value && live);
  $("cancel").hidden = !active && !live;
  $("cancel").textContent = live ? "Stop & keep best" : "Cancel";
  if (!live) $("busy").querySelector("span").textContent = "Generating and verifying…";
  const raw = document.body.classList.contains("raw");
  for (const id of ["export", "share", "compare", "buildTab", "resultsTab"])
    $(id).disabled = value || !active || raw;
  if (spec?.file) $("share").disabled = true;
  $("share").title = spec?.file ? "Imported builds have no share code. Export the file instead." : "";
  for (const id of ["improve", "redesign", "openImport"]) $(id).disabled = value;
}
$("cancel").onclick = () => pending?.stop(bestProgress ? "KeepBest" : "Cancelled");
const keyOf = ({ against, ...s }) => JSON.stringify({ ...s, kept: !!s.kept });
async function openSpec(s, start) {
  pause();
  pending?.stop();
  bestProgress = null;
  busy(true, false);
  let job;
  let previewed = false;
  let g = groupOf(s);
  let same = board && family(s) === kin;
  let next = start ?? (same ? [from, to] : [0, 9 * 16 + 3]);
  failure = null;
  try {
    job = pending = session(await wasm);
    const result = await job.send(command(s, "build", next[1]), (p) => {
      if (pending !== job) return;
      bestProgress = p;
      scene.build = p;
      scene.power = p.power;
      scene.selected = null;
      scene.layer = null;
      if (!previewed) {
        scene.reset();
        previewed = true;
      } else {
        scene.draw();
      }
      document.body.classList.remove("raw");
      $("title").textContent = titleOf(s);
      $("variant").textContent = inputMode(p) + " inputs · " + label(s) + " · searching…";
      results(p, true);
      busy(true, true);
      $("busy").querySelector("span").textContent =
        "Best so far: " +
        p.devices +
        " devices · " +
        p.mean.toFixed(2) +
        " / " +
        p.peak +
        " ticks · still searching…";
    });
    if (pending !== job) return;
    if (s.file) learn(imports.get(s.file), result);
    result.against = imports.get(s.against)?.stats;
    g = groupOf(s);
    same = board && family(s) === kin;
    if (Math.max(...next) >= result.rows) next = [0, 9 * 16 + 3];
    const trace = await job.send({ op: "trace", from: next[0], to: next[1] });
    if (pending !== job) return;
    active?.stop();
    active = job;
    bestProgress = null;
    board = result;
    spec = s;
    group = g;
    kin = family(s);
    document.body.classList.remove("raw");
    if (!same) choices.clear();
    choices.set(keyOf(s), { s, result });
    [from, to] = next;
    layer = 0;
    scene.build = result;
    scene.power = trace.frames.at(-1);
    scene.selected = null;
    scene.layer = null;
    scene.reset();
    if (g) $("function").value = firstId(g);
    else if (s.source) {
      $("function").value = "custom";
      $("code").value = s.source;
    }
    $("mode").value = inputMode(board) === "Wire" ? "wire" : "barrel";
    $("rank").value = s.rank || "devices";
    $("torches").checked = s.torches ?? board.cells.some((c) => c.kind.includes("torch"));
    formMode();
    $("title").textContent = titleOf(s);
    $("variant").textContent = inputMode(board) + " inputs · " + label(s);
    $("variant").title = s.id || (s.kept ? "Best build found before stopping" : "Generated in this session");
    $("note").textContent = s.file
      ? importNote(s)
      : g?.note || s.source + "\n" + board.names.map((name, i) => "O" + (i + 1) + " = " + name).join(" · ");
    list();
    results();
    buildMode(false);
    controls();
    setFrames(trace.frames);
    if (matchMedia("(max-width:680px)").matches) $("center").scrollIntoView();
    return true;
  } catch (e) {
    if (job !== active) job?.stop();
    const saved = e.message === "KeepBest" && job === pending ? bestProgress : null;
    bestProgress = null;
    if (saved) {
      pending = null;
      const opened = await openSpec({ ...s, kept: saved.nbt }, next);
      notice(
        "Stopped search — kept best build found so far (" +
          saved.devices +
          " devices, " +
          saved.peak +
          " peak ticks).",
      );
      return opened;
    }
    if (previewed && board) {
      scene.build = board;
      scene.power = frames?.at(tick);
      scene.reset();
      $("title").textContent = titleOf(spec);
      $("variant").textContent = inputMode(board) + " inputs · " + label(spec);
      results();
    }
    if (!active) $("busy").querySelector("span").textContent = "Unable to open the studio. " + e.message;
    failure = plain(e.message);
    if (e.message !== "Cancelled") notice(failure);
    return false;
  } finally {
    if (job === pending) {
      pending = null;
      if (active) busy(false);
    }
  }
}

function nameOf(k) {
  const name =
    {
      redstone_wire: "redstone dust",
      redstone_wall_torch: "redstone torch",
    }[k] || k.replaceAll("_", " ");
  return name[0].toUpperCase() + name.slice(1);
}
function signal(c) {
  return (
    c.port ||
    c.fixed != null ||
    [
      "comparator",
      "repeater",
      "redstone_wire",
      "redstone_torch",
      "redstone_wall_torch",
      "redstone_block",
      "composter",
    ].includes(c.kind)
  );
}
function coords(c) {
  return "X" + c.x + " Y" + c.y + " Z" + c.z;
}
function shovels(n) {
  return n === 15 ? 27 : Math.max(n, 2 * n - 2);
}
function describe(c) {
  const k = c.kind,
    p = c.props;
  let text = nameOf(k);
  if (k === "comparator" || k === "repeater") {
    const out = { north: "south", south: "north", east: "west", west: "east" }[p.facing];
    text += " → " + out + " · " + (p.mode || p.delay + " redstone tick" + (p.delay === "1" ? "" : "s"));
  }
  if (k === "smooth_stone_slab") text += " · upper half";
  if (k === "redstone_wall_torch") text += " · points " + p.facing;
  if (k === "composter") text += " · level 1";
  if (c.fixed != null) {
    if (k === "barrel" && !board?.format) text += " · " + shovels(c.fixed) + " wooden shovels";
    if (k === "cake") text += " · " + p.bites + " bites taken";
    text += " · strength " + c.fixed;
  }
  if (c.port?.startsWith("O")) text += " · " + c.port + (board?.format ? "" : " on gold");
  else if (c.port) text += " · " + c.port + (k === "barrel" ? " input" : " · strongly power");
  return text;
}
function results(r = board, searching = false) {
  const badge = clear("verified");
  icon(badge, "check");
  add(badge, "span", (searching ? "Best so far · " : "Verified · ") + r.rows.toLocaleString() + " states");
  const m = clear("metrics");
  const old = r.changes?.length ? r.before : r.against;
  const metric = (name, now, was, unit = "") => {
    const value = row(m, name, now + unit).lastChild;
    if (old && was !== now) {
      const s = document.createElement("s");
      s.textContent = was;
      s.setAttribute("aria-label", "Before " + was);
      value.prepend(s);
    }
  };
  metric("Size (X × Y × Z)", r.size.join(" × "), r.against?.size.join(" × ") || r.size.join(" × "));
  metric("Devices", r.devices, old?.devices);
  metric("Mean delay", r.mean.toFixed(3), old?.mean.toFixed(3), " game ticks");
  metric("Peak delay", r.peak, old?.peak, " game ticks");
  metric("Glitch trials", r.glitches, old?.glitches, " / " + r.trials);
  $("warning").hidden = !r.fallback;
  $("warning").textContent = r.fallback
    ? "No compact circuit found for this function, so this is a lookup table with " +
      r.devices.toLocaleString() +
      " devices. It works, but try splitting the function into simpler steps."
    : "";
  changes(r);
  const items = new Map();
  for (const { kind } of r.cells) {
    const title = nameOf(kind);
    const part = items.get(title) || { kind, n: 0 };
    part.n++;
    items.set(title, part);
  }
  const materials = clear("materials");
  for (const [name, { kind, n }] of [...items].sort((a, b) => b[1].n - a[1].n)) {
    const el = row(materials, name, n);
    const square = add(el, "i");
    square.style.background = blockColor(kind);
    el.prepend(square);
  }
  $("total").textContent = r.cells.length + " blocks";
  const fill = r.cells.reduce((n, c) => n + (c.kind === "barrel" && c.fixed ? shovels(c.fixed) : 0), 0);
  if (fill && !r.format)
    add(
      materials,
      "p",
      "Fixed barrels need " + fill + " wooden shovels in total. See Build for each fill level.",
      "fine",
    );
}
function changes(r) {
  const el = clear("changes");
  if (!r.changes?.length) return;
  const head = add(el, "div", "", "row heading");
  add(head, "h2", "Changes");
  add(head, "span", r.changes.length + " blocks").className = "fine";
  add(el, "p", "Replace these in your build, or export the improved file. Leave everything else alone.");
  for (const was of r.changes) {
    const c = r.cells[was.i];
    const button = add(el, "button");
    add(button, "b", "X" + c.x + " Y" + c.y + " Z" + c.z);
    const text = add(button, "span", describe(c));
    add(text, "div", "was " + describe(was), "fine");
    button.onclick = () => {
      scene.selected = scene.selected === was.i ? null : was.i;
      for (const other of el.querySelectorAll("button"))
        other.setAttribute("aria-pressed", other === button && scene.selected !== null);
      scene.draw();
    };
  }
}
function buildMode(on) {
  tab("results", "build", !on);
  $("results").hidden = on;
  $("build").hidden = !on;
  $("right").scrollTop = 0;
  scene.selected = null;
  scene.layer = on ? layer : null;
  if (on) steps();
  scene.reset(on);
}
$("resultsTab").onclick = () => buildMode(false);
$("buildTab").onclick = () => buildMode(true);
$("down").onclick = () => {
  layer--;
  steps();
};
$("up").onclick = () => {
  layer++;
  steps();
};
$("solo").onchange = steps;
function steps() {
  const height = board.size[1];
  $("layer").textContent = "Layer " + (layer + 1) + " of " + height;
  $("up").disabled = layer === height - 1;
  $("down").disabled = layer === 0;
  scene.layer = layer;
  scene.solo = $("solo").checked;
  scene.selected = null;
  const el = clear("steps");
  const order = board.cells.map((c, i) => ({ ...c, i })).filter((c) => c.y === layer);
  const late = (c) => Number(c.kind === "redstone_wall_torch");
  order.sort((a, b) => late(a) - late(b) || a.z - b.z || a.x - b.x);
  for (const c of order) {
    const button = add(el, "button");
    add(button, "b", "X" + c.x + " Z" + c.z);
    add(button, "span", describe(c));
    button.onclick = () => {
      scene.selected = scene.selected === c.i ? null : c.i;
      for (const other of el.children)
        other.setAttribute("aria-pressed", other === button && scene.selected !== null);
      scene.draw();
    };
  }
  if (!order.length) add(el, "p", "Leave this layer empty.");
  scene.draw();
}

const places = { A: 16, B: 1, C: 256, D: 512 };
const level = (index, k) =>
  k === "A" || k === "B" ? Math.floor(index / places[k]) % 16 : index & places[k] ? 15 : 0;
const pins = () => Object.keys(places).filter((k) => board.cells.some((c) => c.port === k));
const describeInputs = (index) =>
  pins()
    .map((k) => k + " " + level(index, k))
    .join(", ");
let revision = 0;
function controls() {
  const panel = clear("inputs");
  for (const k of pins()) {
    const label = add(panel, "label");
    const display = row(label, k, level(to, k));
    const input = add(label, "input");
    input.type = "range";
    input.min = 0;
    input.max = 15;
    input.step = "AB".includes(k) ? 1 : 15;
    input.value = level(to, k);
    input.setAttribute("aria-label", "Input " + k);
    const color = { A: "#3074c4", B: "#d36b1b", C: "#479336", D: "#b544aa" }[k];
    input.style.accentColor = color;
    display.style.color = color;
    let start;
    input.oninput = async () => {
      pause();
      start ??= to;
      from = start;
      const delta = Number(input.value) - level(to, k);
      to += places[k] * ("AB".includes(k) ? delta : delta / 15);
      display.lastChild.textContent = input.value;
      const rev = ++revision,
        job = active;
      try {
        const data = await job.send({ op: "trace", from, to });
        if (rev === revision && job === active) setFrames(data.frames);
      } catch (e) {
        if (job === active) notice(e.message);
      }
    };
    input.onchange = () => (start = undefined);
  }
  if (!panel.children.length) add(panel, "span", "Constant output");
  const out = clear("outputs");
  board.names.forEach((name, i) => {
    const el = add(out, "div");
    el.title = name;
    add(el, "b", "O" + (i + 1));
    add(el, "strong");
  });
}
function setFrames(next) {
  frames = next;
  $("time").max = 2 * (frames.length - 1);
  $("transition").textContent = pins().length
    ? describeInputs(from) + "  →  " + describeInputs(to) + "  ·  Game ticks"
    : "No input transition";
  showTick(+$("time").max);
}
function showTick(n) {
  if (!frames) return;
  const max = +$("time").max;
  tick = Math.max(0, Math.min(n, max));
  $("time").value = tick;
  $("tick").textContent = "Tick " + tick + " / " + max;
  $("forward").disabled = tick === max;
  $("back").disabled = tick === 0;
  $("play").disabled = !max;
  scene.power = frames[Math.floor(tick / 2)];
  scene.draw();
  board.pads.forEach((p, i) => ($("outputs").children[i].lastChild.textContent = scene.power[p]));
}
function pause() {
  clearInterval(timer);
  timer = null;
  icon($("play"), "play");
  $("play").setAttribute("aria-label", "Play transition");
}
$("play").onclick = () => {
  if (timer) return pause();
  if (tick === +$("time").max) showTick(0);
  icon($("play"), "pause");
  $("play").setAttribute("aria-label", "Pause transition");
  timer = setInterval(() => {
    showTick(tick + 1);
    if (tick === +$("time").max) pause();
  }, 330);
};
$("time").oninput = () => {
  pause();
  showTick(+$("time").value);
};
$("back").onclick = () => {
  pause();
  showTick(tick - 1);
};
$("forward").onclick = () => {
  pause();
  showTick(tick + 1);
};

$("compare").onclick = async () => {
  const el = modal("Compare designs");
  add(
    el,
    "p",
    "Same function, simulated on the same transitions. Choose any row to open it. Generate another priority in Design to add a row.",
  );
  const wrap = add(el, "div", "", "table");
  const table = add(wrap, "table");
  const head = add(table, "tr");
  for (const name of ["Design", "Devices", "X × Y × Z", "Mean", "Peak", "Glitches"])
    add(head, "th", name);
  try {
    for (const id of Object.keys(group?.variants || {})) {
      const s = { id };
      if (choices.has(keyOf(s))) continue;
      const job = active;
      const result = await job.send(command(s, "compare"));
      if (job !== active) return;
      choices.set(keyOf(s), { s, result });
    }
    for (const { s, result: r } of choices.values()) {
      const current = keyOf(s) === keyOf(spec);
      const tr = add(table, "tr", "", current ? "active" : "");
      const button = add(add(tr, "td"), "button", label(s));
      button.title = s.id || "Generated";
      button.onclick = () => {
        $("modal").close();
        if (!current) openSpec(s);
      };
      add(tr.firstChild, "small", inputMode(r) + " inputs");
      for (const value of [r.devices, r.size.join("×"), r.mean.toFixed(3), r.peak, r.glitches])
        add(tr, "td", value);
    }
    add(
      el,
      "p",
      "Delay in game ticks · Glitches per " +
        board.trials +
        " trials. Check input type and port positions before swapping builds.",
      "fine",
    );
  } catch (e) {
    add(el, "p", e.message);
  }
};
$("export").onclick = () => {
  const el = modal("Export circuit");
  const own = spec.file && !spec.redesign;
  add(
    el,
    "p",
    own
      ? "The first option is your own file with only the changed blocks replaced. The others rebuild the circuit from Hexwire’s standard blocks."
      : "Java 1.21.1 block data. Exports include supports and fixed containers. Set the inputs after placement.",
  );
  for (const [op, title] of [
    ...(own ? [["original", "Your file and materials"]] : []),
    ["litematic", "Litematica"],
    ["nbt", "Java structure"],
    ["schem", "Sponge v3"],
  ]) {
    const button = add(el, "button");
    icon(button, "download");
    add(button, "span", title);
    const extension = op === "original" ? board.format : op;
    add(button, "b", "." + extension);
    button.onclick = async () => {
      try {
        const bytes = await active.send({ op });
        const link = document.createElement("a");
        link.href = URL.createObjectURL(new Blob([bytes], { type: "application/octet-stream" }));
        const name = imports.get(spec.file)?.base || spec.fn;
        const goal = spec.improve ? "improved-" + spec.improve : spec.rank;
        link.download = (spec.id || [name, goal].filter(Boolean).join("-")) + "." + extension;
        link.click();
        setTimeout(() => URL.revokeObjectURL(link.href), 30000);
        $("modal").close();
      } catch (e) {
        add(el, "p", e.message);
      }
    };
  }
};
function shareCode() {
  const { kept, against, ...shared } = spec;
  const raw = JSON.stringify({ s: shared, from, to });
  return "HW1-" + btoa(String.fromCharCode(...new TextEncoder().encode(raw)));
}
function parseCode(text) {
  const raw = text.trim().split("#").at(-1);
  if (!raw.startsWith("HW1-") || raw.length > 20000) throw new Error("Expected an HW1 share code.");
  const value = JSON.parse(new TextDecoder().decode(decode(raw.slice(4))));
  const s = value.s;
  if (!s || ![value.from, value.to].every((v) => Number.isInteger(v) && v >= 0 && v < 1024))
    throw new Error("Invalid input values.");
  const start = [value.from, value.to];
  if (typeof s.id === "string" && findGroup(s.id)) return [{ id: s.id }, start];
  if (
    typeof s.fn !== "string" ||
    (!findGroup(s.fn) && s.fn !== "custom") ||
    !["devices", "floor", "quiet", "speed"].includes(s.rank)
  )
    throw new Error("Unknown design.");
  const clean = { fn: s.fn, wire: s.wire === true, torches: s.torches === true, rank: s.rank };
  if (s.fn === "custom") {
    if (typeof s.source !== "string" || s.source.length > 2048) throw new Error("Invalid program.");
    clean.source = s.source;
  }
  return [clean, start];
}
$("share").onclick = () => {
  const el = modal("Share circuit");
  add(
    el,
    "p",
    "Copy the specification and input transition. Anyone with Hexwire can paste it into Open shared spec.",
  );
  const area = add(el, "textarea");
  area.rows = 4;
  area.readOnly = true;
  area.setAttribute("aria-label", "Share code");
  area.value = (location.protocol === "https:" ? location.href.split("#")[0] + "#" : "") + shareCode();
  area.select();
  const copy = add(el, "button", "Copy specification", "primary");
  copy.onclick = async () => {
    try {
      await navigator.clipboard.writeText(area.value);
      copy.textContent = "Copied";
    } catch {
      area.select();
      copy.textContent = "Use your browser’s Copy command";
    }
  };
};
$("load").onclick = () => {
  const el = modal("Open shared spec");
  const area = add(el, "textarea");
  area.placeholder = "Paste an HW1 code or link";
  area.rows = 4;
  area.focus();
  const message = add(el, "p");
  add(el, "button", "Open circuit", "primary").onclick = () => {
    try {
      const args = parseCode(area.value);
      $("modal").close();
      openSpec(...args);
    } catch {
      message.textContent = "Invalid specification. Paste the complete HW1 code or link.";
    }
  };
};

// Import. `draft` is the file being set up, shown raw until its ports are
// known. Reading it turns the draft into an ordinary design in this session.
let draft, picking;
const plain = (message) =>
  message
    .replace(/,? (supply|specify) --.*$/, ". Choose the missing ports below.")
    .replace(/Pos\((\d+), (\d+), (\d+)\)/g, "X$1 Y$2 Z$3")
    .replaceAll("minecraft:", "")
    .replace(/^./, (c) => c.toUpperCase());
const at = (c) => [c.x, c.y, c.z];
const loose =
  /^(redstone_(wire|torch|wall_torch|block)|comparator|repeater|target|cake|composter|glowstone|.*glass|.*_slab)$/;
function candidates(name) {
  const { cells } = draft.info;
  const all = cells.map((c, i) => i);
  if (name.startsWith("O")) return all.filter((i) => cells[i].kind === "redstone_wire");
  // A comparator can read a barrel through a block. A powered block only
  // matters beside or below something that reads it.
  const reads = new Set(
    cells.filter((c) => /^(redstone_wire|comparator|repeater)$/.test(c.kind)).map((c) => at(c).join()),
  );
  const near = ({ x, y, z }) =>
    [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0], [0, -1, 0]].some(([a, b, c]) =>
      reads.has([x + a, y + b, z + c].join()),
    );
  const barrel = (i) => Number(cells[i].kind === "barrel");
  return all
    .filter((i) => (barrel(i) ? name !== "D" : !loose.test(cells[i].kind) && near(cells[i])))
    .sort((a, b) => barrel(b) - barrel(a) || a - b);
}
function portList() {
  const el = clear("ports");
  for (const name of ["A", "B", "C", "D", "O1", "O2"]) {
    const line = add(el, "div", "", "port");
    add(line, "b", name);
    const select = add(line, "select");
    select.setAttribute(
      "aria-label",
      { C: "Input C, 0 or 15", D: "Input D, 0 or 15" }[name] ||
        (name.startsWith("O") ? "Output " : "Input ") + name,
    );
    select.add(new Option("Not used", ""));
    for (const i of candidates(name)) {
      const c = draft.info.cells[i];
      select.add(new Option(coords(c) + " · " + nameOf(c.kind), i));
    }
    const now = draft.ports[name];
    if (now != null && ![...select.options].some((o) => o.value === String(now)))
      select.add(new Option(coords(draft.info.cells[now]), now));
    select.value = now ?? "";
    select.onchange = () => assign(name, select.value === "" ? null : +select.value);
    const pick = add(line, "button", "Pick", "pick");
    pick.setAttribute("aria-pressed", picking === name);
    pick.setAttribute("aria-label", "Pick " + name + " in the preview");
    pick.onclick = () => {
      picking = picking === name ? null : name;
      showRaw();
    };
  }
}
function assign(name, i) {
  for (const other of Object.keys(draft.ports)) if (draft.ports[other] === i) draft.ports[other] = null;
  draft.ports[name] = i;
  picking = null;
  showRaw(i);
}
// Show the file as it is, before any port or function is known.
function showRaw(selected = null) {
  pause();
  pending?.stop();
  const fresh = !document.body.classList.contains("raw");
  document.body.classList.add("raw");
  document.body.classList.toggle("picking", !!picking);
  const cells = draft.info.cells.map((c) => ({ ...c }));
  for (const [name, i] of Object.entries(draft.ports)) if (i != null) cells[i].port = name;
  scene.build = { ...draft.info, cells };
  scene.power = cells.map(() => 0);
  scene.selected = selected;
  scene.layer = null;
  if (fresh) scene.reset();
  else scene.draw();
  $("title").textContent = draft.base;
  $("variant").textContent = picking
    ? "Click the block for " + picking + ". Top view can help."
    : "Imported file · " + draft.info.size.join(" × ");
  $("portPanel").hidden = draft.info.blocked;
  $("openImport").hidden = false;
  $("improver").hidden = true;
  portList();
  if (!pending) busy(false);
}
scene.onpick = (i) => {
  if (!picking || i == null) return;
  if (candidates(picking).includes(i)) assign(picking, i);
  else
    notice(
      picking.startsWith("O")
        ? "Pick redstone dust for an output."
        : "Pick the barrel, or the solid block that receives the signal, next to dust or a comparator.",
    );
};
async function loadFile(file) {
  if (!file) return;
  left("importer");
  if (file.size > 1 << 24) return notice("That file is larger than 16 MB.");
  const base = file.name.replace(/\.[^.]*$/, "");
  const bytes = [...new Uint8Array(await file.arrayBuffer())];
  const job = session(await wasm);
  try {
    const info = await job.send({ op: "inspect", file: bytes });
    const find = (p) => info.cells.findIndex((c) => at(c).join() === p.join());
    const ports = {};
    for (const [name, p] of Object.entries(info.ports.inputs)) ports[name] = find(p);
    info.ports.pads.slice(0, 2).forEach((p, i) => (ports["O" + (i + 1)] = find(p)));
    draft = { base, bytes, info, ports };
  } catch (e) {
    return notice(plain(e.message));
  } finally {
    job.stop();
  }
  picking = null;
  $("fileName").textContent = file.name;
  $("fileInfo").textContent =
    draft.info.size.join(" × ") + " · " + draft.info.cells.length + " blocks · choose another";
  $("importBody").hidden = false;
  $("importHelp").hidden = true;
  $("importProblem").textContent = draft.info.problem
    ? plain(draft.info.problem) + (draft.info.blocked ? ". Replace it, save the file and import it again." : "")
    : "";
  document.body.classList.remove("raw");
  showRaw();
  if (!draft.info.problem) await readBuild();
}
async function readBuild() {
  const { base, bytes, info, ports } = draft;
  const place = (name) => at(info.cells[ports[name]]);
  const used = (names) => names.filter((n) => ports[n] != null);
  if (!used(["A", "B", "C", "D"]).length || !used(["O1", "O2"]).length) {
    $("importProblem").textContent = "Choose at least one input and one output under Ports.";
    return;
  }
  const id = imports.size + 1;
  const inputs = Object.fromEntries(used(["A", "B", "C", "D"]).map((n) => [n, place(n)]));
  imports.set(id, { base, bytes, ports: { inputs, pads: used(["O1", "O2"]).map(place) } });
  picking = null;
  document.body.classList.remove("picking");
  const ok = await openSpec({ file: id });
  $("importProblem").textContent = ok || !failure ? "" : failure;
  if (!ok) return;
  draft.id = id;
  $("openImport").hidden = true;
  $("improver").hidden = false;
}
// Name the recovered function, so library designs can stand beside it.
function learn(source, result) {
  if (source.outputs || !result.tables) return;
  source.outputs = result.names.map((name, i) => ({ name, hex: result.tables[i] }));
  const { size, devices, mean, peak, glitches } = result;
  source.stats = { size, devices, mean, peak, glitches };
  source.wire = inputMode(result) === "Wire" || result.rows > 512;
  const match = library.find(
    (g) =>
      g.outputs.length === source.outputs.length &&
      g.outputs.every((o, i) => {
        const mine = source.outputs[i];
        return o.hex ? o.hex === mine.hex : o.name === mine.name;
      }),
  );
  if (match) source.fn = firstId(match);
}
function importNote(s) {
  const text = "This build computes " + board.names
    .map((name, i) => "O" + (i + 1) + " = " + (name === "table" ? "a custom table" : name))
    .join(" and ") + ".";
  const nothing = " No better version found with the ports in place. Try a redesign, or another priority.";
  const known = " The library has this function too. Compare designs shows how yours measures up.";
  return text + (s.improve && !board.changes.length ? nothing : "") + (group ? known : "");
}
$("openImport").onclick = readBuild;
$("improve").onclick = () => openSpec({ file: draft.id, improve: $("improveRank").value });
$("redesign").onclick = () => {
  const { fn, wire } = imports.get(draft.id);
  const goal = { wire, rank: $("improveRank").value, torches: $("improveTorches").checked, against: draft.id };
  openSpec(fn ? { fn, ...goal } : { file: draft.id, redesign: true, ...goal });
};
$("file").onchange = () => {
  loadFile($("file").files[0]);
  $("file").value = "";
};
$("drop").onkeydown = (e) => {
  if (e.key !== "Enter" && e.key !== " ") return;
  e.preventDefault();
  $("file").click();
};
addEventListener("dragover", (e) => {
  if (!e.dataTransfer.types.includes("Files")) return;
  e.preventDefault();
  document.body.classList.add("dropping");
});
addEventListener("dragleave", (e) => {
  if (!e.relatedTarget) document.body.classList.remove("dropping");
});
addEventListener("drop", (e) => {
  if (!e.dataTransfer.files.length) return;
  e.preventDefault();
  document.body.classList.remove("dropping");
  loadFile(e.dataTransfer.files[0]);
});
list();
async function startStudio() {
  await openSpec({ id: firstId(library[0]) });
  if (location.hash.startsWith("#HW1-") && active) {
    try {
      await openSpec(...parseCode(location.hash));
    } catch {
      notice("Could not read the shared specification.");
    }
  }
}
startStudio();
