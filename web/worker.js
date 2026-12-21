// One instance per open design. Never keep a view across a WASM call
// that may grow memory. Binary downloads start with the gzip signature.
function request(engine, command) {
  const input = new TextEncoder().encode(JSON.stringify(command));
  const ptr = engine.reserve(input.length);
  new Uint8Array(engine.memory.buffer, ptr, input.length).set(input);
  const size = engine.exchange();
  const bytes = new Uint8Array(engine.memory.buffer, engine.response(), size);
  if (bytes[0] === 31 && bytes[1] === 139) return bytes.slice();
  const result = JSON.parse(new TextDecoder().decode(bytes));
  if (result.error) throw new Error(result.error);
  return result;
}

let engine;
let activeId = 0;
function init(module) {
  const imports = {
    env: {
      progress(ptr, len) {
        const bytes = new Uint8Array(engine.memory.buffer, ptr, len);
        self.postMessage({ id: activeId, progress: JSON.parse(new TextDecoder().decode(bytes)) });
      },
    },
  };
  engine = new WebAssembly.Instance(module, imports).exports;
}
self.onmessage = ({ data: { id, module, command } }) => {
  try {
    activeId = id;
    if (module) init(module);
    self.postMessage({ id, result: request(engine, command) });
  } catch (error) {
    self.postMessage({ id, error: error.message });
  }
};
