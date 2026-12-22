// Exercise the exact worker and bytes shipped in the offline download.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { runInNewContext } from "node:vm";

const html = readFileSync(new URL("../target/Hexwire.html", import.meta.url), "utf8");
const script = (id) =>
  html
    .split('<script id="' + id + '"')[1]
    .split(/^[^>]*>/)[1]
    .split("</script>")[0];
const lib = JSON.parse(script("catalog"));
const module = new WebAssembly.Module(Buffer.from(script("wasm"), "base64"));
assert.deepEqual(WebAssembly.Module.imports(module), [
  { module: "env", name: "progress", kind: "function" },
]);
let message;
let updates = [];
const self = {
  postMessage: (m) => {
    if (m.progress) updates.push(m.progress);
    else message = m;
  },
};
runInNewContext(script("worker"), { self, TextEncoder, TextDecoder });
let id = 0;
function send(op, data = {}) {
  updates = [];
  self.onmessage({ data: { module: id ? null : module, id: ++id, command: { op, ...data } } });
  assert.equal(message.id, id);
  if (message.error) throw new Error(message.error);
  return message.result;
}
const formats = { nbt: "palette", litematic: "BlockStatePalette", schem: "Schematic" };
let builds = 0;
for (const { outputs, variants } of lib) {
  for (const [name, data] of Object.entries(variants)) {
    const input = { outputs, fixture: [...Buffer.from(data, "base64")] };
    const r = send("build", input);
    assert.equal(r.pads.length, outputs.length);
    assert.equal(r.trials, Math.max(r.rows, 512));
    for (const [from, to] of [
      [0, r.rows - 1],
      [r.rows - 1, 0],
      [0, 147],
      [147, 57],
    ]) {
      const { frames } = send("trace", { from, to });
      assert.ok(
        frames.every((f) => f.length === r.cells.length && f.every((n) => n >= 0 && n <= 15)),
        name,
      );
      if (name === "sort" && to === 147)
        assert.deepEqual(
          Array.from(r.pads, (i) => frames.at(-1)[i]),
          [3, 9],
        );
      if (name === "sort" && to === 57)
        assert.deepEqual(
          Array.from(r.pads, (i) => frames.at(-1)[i]),
          [3, 9],
        );
    }
    for (const [format, marker] of Object.entries(formats)) {
      const bytes = send(format);
      assert.ok(gunzipSync(bytes).includes(marker), name);
      if (name === "sort" && format === "nbt")
        writeFileSync(new URL("../target/studio-sort.nbt", import.meta.url), bytes);
      if (format !== "schem") {
        const check = send("compare", { outputs, fixture: [...bytes] });
        assert.deepEqual(check.cells, r.cells, name);
      }
    }
    builds++;
  }
}
const design = { source: "output low = min(A,B)", wire: true, rank: "devices" };
const { pads } = send("build", design);
assert.ok(updates.length >= 1, "expected at least one live progress update");
const live = updates.at(-1);
assert.equal(live.power.length, live.cells.length);
assert.ok(Array.isArray(live.nbt) && live.nbt.length > 0);
const reloaded = send("compare", { source: design.source, fixture: live.nbt });
assert.equal(reloaded.cells.length, live.cells.length);
assert.throws(() => send("build", { ...design, source: "output bad =" }));
assert.throws(() => send("trace", { from: 0, to: 256 }));
assert.equal(send("trace", { from: 0, to: 147 }).frames.at(-1)[pads[0]], 3);
for (const rank of ["speed", "floor", "quiet"]) {
  const sub = send("build", { source: "output diff = sat_sub(A,B)", wire: true, rank });
  const { frames } = send("trace", { from: 0, to: 147 });
  assert.equal(frames[0][sub.pads[0]], 0);
  assert.equal(frames.at(-1)[sub.pads[0]], 6);
}
// Bitwise programs fit without the lookup tables Studio cannot show.
const bits = send("build", { source: "output o = A ^ B", wire: true, rank: "devices" });
assert.ok(bits.devices < 60 && !bits.fallback);
assert.equal(send("trace", { from: 0, to: 0xca }).frames.at(-1)[bits.pads[0]], 6);
// Imports recover the function, keep ports and save in the file's own format.
const fixture = (name) => {
  for (const { variants } of lib) if (variants[name]) return [...Buffer.from(variants[name], "base64")];
};
let improved = 0;
for (const [name, rank, format] of [
  ["fast_adder", "devices", "nbt"],
  ["fast_adder", "devices", "litematic"],
  ["fast_adder", "devices", "schem"],
  ["wire_split_add", "speed", "nbt"],
  ["full_adder", "quiet", "nbt"],
]) {
  let file = fixture(name);
  if (format !== "nbt") {
    const { outputs } = lib.find((g) => g.variants[name]);
    send("build", { outputs, fixture: file });
    file = [...send(format)];
  }
  const raw = send("inspect", { file });
  assert.equal(raw.problem, null, name);
  assert.equal(raw.format, format);
  const plain = send("build", { file });
  assert.equal(plain.cells.length, raw.cells.length);
  assert.deepEqual(plain.ports, raw.ports);
  assert.equal(plain.changes.length, 0);
  assert.deepEqual([...send("original")], file, "an unchanged import returns the same bytes");
  const better = send("build", { file, ...raw.ports, improve: rank });
  assert.deepEqual(better.tables, plain.tables);
  assert.deepEqual(better.ports, plain.ports);
  assert.deepEqual(better.size, plain.size);
  if (rank === "devices") assert.ok(better.devices <= plain.devices, name);
  if (rank === "speed") assert.ok(better.peak <= plain.peak, name);
  if (rank === "quiet") assert.ok(better.glitches <= plain.glitches, name);
  assert.equal(better.before.devices, plain.devices);
  if (updates.length) {
    const kept = send("build", { file, improve: rank, kept: updates.at(-1).nbt });
    assert.equal(kept.changes.length > 0, true);
  }
  send("build", { file, improve: rank });
  const saved = [...send("original")];
  const again = send("compare", { file: saved });
  assert.equal(again.devices, better.devices);
  assert.deepEqual(again.tables, plain.tables);
  improved += better.changes.length > 0;
  // The recovered table alone is enough for a redesign.
  if (name === "wire_split_add") {
    const outputs = plain.names.map((n, i) => ({ name: n, hex: plain.tables[i] }));
    const fresh = send("compare", { outputs, wire: true, rank: "devices" });
    assert.ok(fresh.devices <= plain.devices && !fresh.fallback);
  }
}
assert.ok(improved > 0, "expected at least one improved import");
const sorter = fixture("sort");
const guess = send("inspect", { file: sorter }).ports;
assert.throws(() => send("build", { file: sorter, inputs: { A: [0, 47, 0] }, pads: guess.pads }), /port/);
assert.throws(() => send("inspect", { file: sorter.slice(0, 60) }));
console.log(
  "Verified",
  builds,
  "builds across",
  lib.length,
  "functions, all three exports, custom compilation and imports.",
);
