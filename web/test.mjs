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
console.log(
  "Verified",
  builds,
  "builds across",
  lib.length,
  "functions, all three exports and custom compilation.",
);
