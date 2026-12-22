// Orthographic voxel renderer. Each block occupies one grid cell. Sort
// back to front along all three axes before drawing its exposed faces.
const palette = {
  smooth_stone: "#ced6d8",
  smooth_stone_slab: "#bbc9d0",
  glass: "#b3e2e8",
  gold_block: "#ffd052",
  blue_concrete: "#539bec",
  orange_concrete: "#ff984b",
  lime_concrete: "#90d369",
  magenta_concrete: "#df83c8",
  barrel: "#c18a50",
  redstone_wire: "#e94632",
  redstone_block: "#ec443a",
  redstone_torch: "#ff5349",
  redstone_wall_torch: "#ff5349",
  comparator: "#aa9fa0",
  repeater: "#877fa1",
  composter: "#a77649",
  target: "#edd5ae",
  cake: "#ffdbcb",
};
const directions = { north: [0, -1], east: [1, 0], south: [0, 1], west: [-1, 0] };
// Imported builds keep their own blocks. Dyed ones share their dye's color.
const dyes = {
  white: "#e9ecec",
  light_gray: "#a5a49b",
  gray: "#6b7175",
  black: "#4a4c52",
  brown: "#99714f",
  red: "#c4504a",
  orange: "#ff984b",
  yellow: "#f5cf53",
  lime: "#90d369",
  green: "#6b8c42",
  cyan: "#3fa3a8",
  light_blue: "#77c3e6",
  blue: "#539bec",
  purple: "#9a5cc2",
  magenta: "#df83c8",
  pink: "#f0a5c0",
};
function blockColor(kind) {
  if (palette[kind]) return palette[kind];
  const dye = Object.keys(dyes)
    .sort((a, b) => b.length - a.length)
    .find((d) => kind.startsWith(d + "_"));
  if (dye) return dyes[dye];
  if (/_(planks|log|wood|stem|hyphae|slab)$/.test(kind)) return "#c6a06c";
  return "#c9cbcf";
}
const color = (hex, light) => {
  const n = parseInt(hex.slice(1), 16);
  const channel = (shift) => Math.round(((n >> shift) & 255) * light);
  return "rgb(" + [channel(16), channel(8), channel(0)] + ")";
};

class Scene {
  constructor(canvas, inspect) {
    this.canvas = canvas;
    this.ctx = canvas.getContext("2d");
    this.tags = true;
    this.layer = null;
    this.reset();
    new ResizeObserver(() => this.draw()).observe(canvas);
    let drag;
    canvas.onpointerdown = (e) => {
      canvas.setPointerCapture(e.pointerId);
      drag = [e.clientX, e.clientY, this.yaw, this.pitch, this.dx, this.dy];
    };
    canvas.onpointermove = (e) => {
      if (!drag) {
        const hit = this.pick(e.offsetX, e.offsetY);
        inspect(hit);
        return;
      }
      inspect(null);
      const x = e.clientX - drag[0],
        y = e.clientY - drag[1];
      if (e.shiftKey || e.buttons === 2) {
        this.dx = drag[4] + x;
        this.dy = drag[5] + y;
      } else {
        this.yaw = drag[2] + x / 120;
        this.pitch = drag[3] + y / 140;
      }
      this.draw();
    };
    canvas.onpointerup = (e) => {
      if (drag && Math.hypot(e.clientX - drag[0], e.clientY - drag[1]) < 5)
        this.onpick?.(this.pick(e.offsetX, e.offsetY));
    };
    canvas.onlostpointercapture = () => (drag = null);
    canvas.oncontextmenu = (e) => e.preventDefault();
    canvas.onpointerleave = () => inspect(null);
    canvas.onwheel = (e) => {
      if (!e.ctrlKey) {
        e.preventDefault();
        this.zoomBy(Math.exp(-e.deltaY * 0.001));
      }
    };
    canvas.onkeydown = (e) => {
      switch (e.key) {
        case "ArrowLeft":
          this.yaw -= 0.18;
          break;
        case "ArrowRight":
          this.yaw += 0.18;
          break;
        case "ArrowUp":
          this.pitch += 0.14;
          break;
        case "ArrowDown":
          this.pitch -= 0.14;
          break;
        case "Home":
          this.reset();
          break;
        case "+":
        case "=":
          this.zoomBy(1.2);
          break;
        case "-":
          this.zoomBy(1 / 1.2);
          break;
        default:
          return;
      }
      e.preventDefault();
      this.draw();
    };
  }
  reset(top = false) {
    this.yaw = top ? 0 : 0.65;
    this.pitch = top ? Math.PI / 2 : 0.79;
    this.dx = this.dy = 0;
    this.zoom = 1;
    this.draw();
  }
  zoomBy(factor) {
    this.zoom = Math.min(6, Math.max(0.35, this.zoom * factor));
    this.draw();
  }
  pick(x, y) {
    return this.hits?.findLast((hit) => this.ctx.isPointInPath(hit.path, x * this.ratio, y * this.ratio))
      ?.i;
  }
  draw() {
    if (!this.build || !this.power) return;
    const c = this.ctx,
      el = this.canvas,
      w = el.clientWidth,
      h = el.clientHeight;
    if (!w || !h) return;
    const dpr = (this.ratio = Math.min(2, devicePixelRatio));
    el.width = Math.round(w * dpr);
    el.height = Math.round(h * dpr);
    c.scale(dpr, dpr);
    this.pitch = Math.min(Math.PI / 2, Math.max(0.21, this.pitch));
    const a = Math.cos(this.yaw),
      b = Math.sin(this.yaw);
    const v = Math.sin(this.pitch),
      u = Math.cos(this.pitch);
    const [W, H, L] = this.build.size;
    const height = this.layer === null ? H : this.solo ? 1 : this.layer + 1;
    const floor = this.layer !== null && this.solo ? this.layer : 0;
    const scale =
      this.zoom *
      Math.min(
        (w - 62) / (W * Math.abs(a) + L * Math.abs(b) + 0.35),
        (h - 112) / ((W * Math.abs(b) + L * Math.abs(a)) * v + height * u + 0.28),
        144,
      );
    const pt = (x, y, z) => {
      x -= W / 2;
      y -= height / 2 + floor;
      z -= L / 2;
      return [
        w / 2 + this.dx + scale * (a * x - b * z),
        h / 2 + this.dy + 16 + scale * ((b * x + a * z) * v - y * u),
      ];
    };
    this.hits = [];
    let i;
    const face = (points, fill, stroke = null, width = 1, hit = false) => {
      const path = new Path2D();
      points.forEach(([x, y, z], k) => path[k ? "lineTo" : "moveTo"](...pt(x, y, z)));
      path.closePath();
      if (fill) {
        c.fillStyle = fill;
        c.fill(path);
      }
      if (stroke) {
        c.lineWidth = width;
        c.strokeStyle = stroke;
        c.stroke(path);
      }
      if (hit) this.hits.push({ path, i });
    };
    const rect = (x, y, z, s, t) => [
      [x, y, z],
      [x + s, y, z],
      [x + s, y, z + t],
      [x, y, z + t],
    ];
    const slab = (x, y, z, s, t, fill) => face(rect(x, y, z, s, t), fill);
    const box = (x, y, z, s, r, t, fill, outline = "#25363836") => {
      const nx = x + s,
        ny = y + r,
        nz = z + t,
        X = b >= 0 ? nx : x,
        Z = a >= 0 ? nz : z;
      const line = scale > 21 ? 0.85 : 0.35;
      if (u > 0.001) {
        face(
          [
            [X, y, z],
            [X, ny, z],
            [X, ny, nz],
            [X, y, nz],
          ],
          color(fill, 0.69),
          outline,
          line,
          true,
        );
        face(
          [
            [x, y, Z],
            [nx, y, Z],
            [nx, ny, Z],
            [x, ny, Z],
          ],
          color(fill, 0.83),
          outline,
          line,
          true,
        );
      }
      face(rect(x, ny, z, s, t), fill, outline, line, true);
    };
    const order = this.build.cells
      .map((cell, i) => ({ ...cell, i }))
      .filter((p) => p.y >= floor && p.y < floor + height);
    const depth = (p) => p.y + Math.sign(b) * p.x + Math.sign(a) * p.z;
    order.sort((p, q) => depth(p) - depth(q));
    const badges = [];
    if (this.layer === null) {
      c.shadowColor = "#1c393f40";
      c.shadowBlur = scale * 0.27 * dpr;
      c.shadowOffsetY = scale * 0.13 * dpr;
      for (const { x, y, z } of order) if (y === 0) slab(x, -0.025, z, 1, 1, "#aab9ba");
      c.shadowColor = "transparent";
    } else {
      for (let x = 0; x < W; x++)
        for (let z = 0; z < L; z++) face(rect(x, floor, z, 1, 1), "#e5edeb", "#9fb9b9", 0.8);
    }
    for (const cell of order) {
      const { x, y, z, kind: k, props: p, port } = cell;
      i = cell.i;
      const power = this.power[i],
        fill = blockColor(k);
      const ink = power ? color("#ff4a30", 0.6 + power / 36) : "#722b32";
      const [fx, fz] = directions[p.facing] || [0, 0];
      const torch = (X, Y, Z, on) => {
        box(X - 0.055, Y, Z - 0.055, 0.11, 0.25, 0.11, "#936144");
        if (on) {
          c.shadowColor = "#ff4221cc";
          c.shadowBlur = scale * 0.13 * dpr;
        }
        box(X - 0.092, Y + 0.2, Z - 0.092, 0.184, 0.16, 0.184, on ? "#ff5432" : "#772d32");
        c.shadowColor = "transparent";
        if (on) slab(X - 0.05, Y + 0.365, Z - 0.05, 0.1, 0.1, "#ffdf75");
      };
      let high = y + 1;
      if (k === "redstone_wire") {
        high = y + 0.025;
        const dust = (X, Z, s, t) => {
          if (power) {
            c.shadowColor = "#ff462680";
            c.shadowBlur = scale * 0.09 * dpr;
          }
          face(rect(X, high, Z, s, t), ink, null, 0, true);
          c.shadowColor = "transparent";
        };
        dust(x + 0.34, z + 0.34, 0.32, 0.32);
        for (const [dir, [dx, dz]] of Object.entries(directions)) {
          if (p[dir] === "none") continue;
          dust(
            x + 0.5 + dx * 0.25 - (dx ? 0.25 : 0.085),
            z + 0.5 + dz * 0.25 - (dz ? 0.25 : 0.085),
            dx ? 0.5 : 0.17,
            dz ? 0.5 : 0.17,
          );
          if (p[dir] === "up")
            box(
              x + 0.5 + dx * 0.48 - (dx ? 0.02 : 0.08),
              y,
              z + 0.5 + dz * 0.48 - (dz ? 0.02 : 0.08),
              dx ? 0.04 : 0.16,
              1,
              dz ? 0.04 : 0.16,
              ink,
              null,
            );
        }
        if (power) slab(x + 0.43, high + 0.002, z + 0.43, 0.14, 0.14, "#ff8b66");
      } else if (k === "comparator" || k === "repeater") {
        high = y + 0.49;
        box(x + 0.01, y, z + 0.01, 0.98, 0.14, 0.98, k === "comparator" ? "#eee8df" : "#d6d4e5");
        const local = (r, s) => [x + 0.5 + fx * r - fz * s, y + 0.145, z + 0.5 + fz * r + fx * s];
        face([local(-0.42, 0), local(0.25, 0.32), local(0.25, -0.32)], ink);
        face([local(-0.3, 0), local(0.2, 0.19), local(0.2, -0.19)], "#f5ece2");
        const bulbs =
          k === "comparator"
            ? [
                [0.23, -0.24, power],
                [0.23, 0.24, power],
                [-0.27, 0, p.mode === "subtract"],
              ]
            : [
                [-0.3, 0, power],
                [0.03 + (Number(p.delay) - 1) * 0.12, 0, power],
              ];
        bulbs.sort(([r, s], [t, m]) => (r - t) * (b * fx + a * fz) + (s - m) * (a * fx - b * fz));
        for (const [r, s, on] of bulbs) torch(...local(r, s), on);
      } else if (k.includes("torch")) {
        high = y + 0.7;
        box(x + 0.44 - fx * 0.26, y, z + 0.44 - fz * 0.26, 0.12, 0.36, 0.12, "#97643d");
        torch(x + 0.5 - fx * 0.26, y + 0.34, z + 0.5 - fz * 0.26, power);
      } else {
        const half = k.endsWith("_slab") && p.type !== "double";
        if (k.endsWith("glass")) c.globalAlpha = 0.48;
        box(x, y + (half ? 0.5 : 0), z, 1, half ? 0.5 : 1, 1, fill);
        c.globalAlpha = 1;
        if (k === "barrel" || k === "composter") {
          for (const j of [0.13, 0.72]) box(x - 0.002, y + j, z - 0.002, 1.004, 0.095, 1.004, "#625046");
          slab(x + 0.045, y + 1, z + 0.045, 0.91, 0.91, "#85562e");
          for (let j = 0; j < 5; j++)
            slab(x + 0.07 + j * 0.175, y + 1, z + 0.07, 0.155, 0.86, j % 2 ? "#db9e58" : "#d0934e");
          slab(x + 0.33, y + 1, z + 0.33, 0.34, 0.34, "#513e32");
          slab(x + 0.38, y + 1, z + 0.38, 0.24, 0.24, "#918172");
        } else if (k === "smooth_stone" || k === "gold_block" || half) {
          face(rect(x + 0.046, y + 1, z + 0.046, 0.908, 0.908), null, "#ffffff65", 1);
          if (scale > 24)
            for (let j = 1; j <= 4; j++) {
              const spot = (x * 17 + y * 7 + z * 23 + j * 31) % 81;
              slab(
                x + 0.08 + (spot % 9) * 0.09,
                y + 1,
                z + 0.08 + Math.floor(spot / 9) * 0.09,
                0.12,
                0.06,
                j % 2 ? "#ffffff33" : "#40516115",
              );
            }
        }
        if (port) face(rect(x + 0.035, y + 1, z + 0.035, 0.93, 0.93), null, portColor(port), 2.6);
      }
      if (i === this.selected) face(rect(x, high + 0.01, z, 1, 1), "#18dcd644", "#006a65", 3);
      if (port && this.tags) badges.push({ pos: pt(x + 0.5, high, z + 0.5), port, power });
    }
    const labels = [];
    c.font = 'bold 12px "Segoe UI",sans-serif';
    c.textAlign = "center";
    c.textBaseline = "middle";
    for (const {
      pos: [x, y],
      port,
      power,
    } of badges.sort((a, b) => a.pos[1] - b.pos[1])) {
      const X = Math.max(29, Math.min(w - 29, x));
      let Y = y - 28;
      while (labels.some(([a, b]) => Math.abs(X - a) < 54 && Math.abs(Y - b) < 26)) Y -= 27;
      if (Y < 14 || Y > h || x < 0 || x > w) continue;
      labels.push([X, Y]);
      c.strokeStyle = "#263737bb";
      c.lineWidth = 1.5;
      c.beginPath();
      c.moveTo(x, y);
      c.lineTo(X, Y);
      c.stroke();
      c.fillStyle = portColor(port);
      c.beginPath();
      c.arc(x, y, 4, 0, Math.PI * 2);
      c.fill();
      c.stroke();
      c.fillStyle = "#183136";
      c.beginPath();
      c.roundRect(X - 25, Y - 12, 50, 24, 6);
      c.fill();
      c.fillStyle = portColor(port);
      c.fillText(port, X - 10, Y);
      c.fillStyle = "#fff";
      c.fillText(power, X + 11, Y);
    }
  }
}

function portColor(port) {
  return { A: "#76bfff", B: "#ffad69", C: "#9ee384", D: "#ff9ddf" }[port] || "#ffdb72";
}
