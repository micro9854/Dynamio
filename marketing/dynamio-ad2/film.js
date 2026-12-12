// Dynamio 0.1.1 ad: a pure function of time. window.seek(t) paints frame t (see lib/motion.js).
// Timing is in beats on the song's own beat map (beats.json "map": the track's tempo wobbles, so
// u is interpolated between measured beats instead of a fixed grid). docs/shotlist.md is the plan.
// Every UI pixel is a real capture (Dynamio snapshots, a real Calculator window); the dock's
// magnification and the genie use Dynamio's own maths (dock.slint grow-at, genie.rs layout).
import * as M from './lib/motion.js';

const { W, H, E, clamp, lerp, prog, springU, SPRING, font, layout, text, rrect, noise1, hash01 } = M;

const C = {
  field: '#0b0907', gold: '#ffc46b', amber: '#c8862e', peach: '#e8b48a', white: '#f6efe8', dim: '#b9ab9d',
};
const DISPLAY = 'Display', UI = 'UI';

// ------------------------------------------------------------------ the beat map
let MAP = null;
function beatOf(t) {
  const m = MAP, n = m.length;
  if (t <= m[0]) return (t - m[0]) / (m[1] - m[0]);
  if (t >= m[n - 1]) return n - 1 + (t - m[n - 1]) / (m[n - 1] - m[n - 2]);
  let lo = 0, hi = n - 1;
  while (hi - lo > 1) { const mid = (lo + hi) >> 1; if (m[mid] <= t) lo = mid; else hi = mid; }
  return lo + (t - m[lo]) / (m[lo + 1] - m[lo]);
}
function timeOf(b) {
  const m = MAP, n = m.length;
  if (b <= 0) return m[0] + b * (m[1] - m[0]);
  if (b >= n - 1) return m[n - 1] + (b - n + 1) * (m[n - 1] - m[n - 2]);
  const i = Math.floor(b);
  return m[i] + (b - i) * (m[i + 1] - m[i]);
}
const secs = (b0, s) => beatOf(timeOf(b0) + s);   // the beat that is `s` seconds after beat b0

// ------------------------------------------------------------------ helpers
const logz = (a, b, p) => a * (b / a) ** p;
const sm = (u, a, b) => E.inOutCubic(prog(u, a, b));

function place(ctx, img, cx, cy, s, { alpha = 1, blur = 0, shadow = true } = {}) {
  if (!img || alpha <= 0.002 || s <= 0) return;
  const w = img.width * s, h = img.height * s;
  ctx.save();
  ctx.globalAlpha *= clamp(alpha);
  if (blur > 0.3) ctx.filter = `blur(${blur.toFixed(1)}px)`;
  if (shadow) { ctx.shadowColor = 'rgba(0,0,0,0.55)'; ctx.shadowBlur = 60 * Math.min(s, 2); ctx.shadowOffsetY = 18 * Math.min(s, 2); }
  ctx.drawImage(img, cx - w / 2, cy - h / 2, w, h);
  ctx.restore();
}

function field(ctx, u, gather = 0) {
  ctx.fillStyle = C.field; ctx.fillRect(0, 0, W, H);
  const blooms = [
    [0.22, 0.18, 0.55, '200,134,46', 0.55],
    [0.80, 0.85, 0.60, '180,100,30', 0.45],
    [0.70, 0.10, 0.35, '255,196,107', 0.22],
  ];
  ctx.save(); ctx.globalCompositeOperation = 'lighter';
  blooms.forEach(([bx, by, r, rgb, a], i) => {
    const x = lerp(bx + 0.06 * noise1(u * 0.12, 11 + i), 0.5, gather) * W;
    const y = lerp(by + 0.05 * noise1(u * 0.1, 23 + i), 0.55, gather) * H;
    const R = lerp(r, 0.42, gather) * W;
    const g = ctx.createRadialGradient(x, y, 0, x, y, R);
    g.addColorStop(0, `rgba(${rgb},${a})`); g.addColorStop(0.45, `rgba(${rgb},${a * 0.35})`); g.addColorStop(1, `rgba(${rgb},0)`);
    ctx.fillStyle = g; ctx.fillRect(0, 0, W, H);
  });
  ctx.restore();
}

function flareText(ctx, str, x, y, size, weight, family, starts, { align = 'left', color = C.white, track = 0, u, rise = 18 }) {
  const f = font(size, weight, family);
  const L = layout(ctx, str, f, track);
  const x0 = align === 'center' ? x - L.width / 2 : x;
  ctx.save(); ctx.font = f; ctx.textAlign = 'center';
  L.glyphs.forEach((g, i) => {
    const a = prog(u, starts[i], starts[i] + 0.35);
    if (a <= 0 || g.ch === ' ') return;
    const heat = 1 - E.outCubic(prog(u, starts[i], starts[i] + 1.6));
    const k = E.outCubic(a);
    ctx.globalAlpha = k;
    if (heat > 0.02) { ctx.shadowColor = `rgba(255,190,90,${0.9 * heat})`; ctx.shadowBlur = size * 0.45 * heat; } else ctx.shadowBlur = 0;
    ctx.fillStyle = M.mix(color, C.gold, heat * 0.95);
    ctx.fillText(g.ch, x0 + g.cx, y + (1 - k) * rise);
  });
  ctx.restore();
}

// A caption set in the empty space beside the subject: left-aligned lines at (x, y).
function sideCaption(ctx, u, lines, u0, u1, x, y) {
  if (u < u0 || u > u1 + 0.6) return;
  const out = E.inCubic(prog(u, u1, u1 + 0.5));
  ctx.save();
  let n = 0;
  lines.forEach(([str, size, weight, col], li) => {
    ctx.font = font(size, weight, UI);
    let cx = x;
    str.split(' ').forEach((w) => {
      const s = u0 + n++ * 0.2;
      const k = E.outCubic(prog(u, s, s + 0.7));
      const ww = ctx.measureText(w + ' ').width;
      if (k > 0) {
        const heat = 1 - E.outCubic(prog(u, s, s + 1.4));
        ctx.globalAlpha = k * (1 - out);
        ctx.shadowColor = `rgba(0,0,0,0.6)`; ctx.shadowBlur = 18;
        ctx.fillStyle = M.mix(col, C.gold, heat * 0.85); ctx.textAlign = 'left';
        ctx.fillText(w, cx, y + li * size * 1.25 + (1 - k) * 22 - out * 14);
      }
      cx += ww;
    });
  });
  ctx.restore();
}

// Caption: per word rising, with a gold flare on each word as it lands. `y` is the baseline.
function caption(ctx, u, str, u0, u1, y = H - 92) {
  if (u < u0 || u > u1 + 0.6) return;
  const out = E.inCubic(prog(u, u1, u1 + 0.5));
  const f = font(50, 560, UI);
  const words = str.split(' ');
  ctx.save(); ctx.font = f;
  const widths = words.map((w) => ctx.measureText(w + ' ').width);
  const total = widths.reduce((a, b) => a + b, 0) - ctx.measureText(' ').width;
  let x = W / 2 - total / 2;
  const top = y < H / 2;
  const band = top ? ctx.createLinearGradient(0, y + 150, 0, 0) : ctx.createLinearGradient(0, y - 170, 0, y + 92);
  band.addColorStop(0, 'rgba(8,6,5,0)'); band.addColorStop(1, `rgba(8,6,5,${0.72 * (1 - out)})`);
  ctx.fillStyle = band;
  if (top) ctx.fillRect(0, 0, W, y + 150); else ctx.fillRect(0, y - 170, W, H - (y - 170));
  words.forEach((w, i) => {
    const s = u0 + i * 0.22;
    const k = E.outCubic(prog(u, s, s + 0.7));
    if (k > 0) {
      ctx.globalAlpha = k * (1 - out);
      const heat = 1 - E.outCubic(prog(u, s, s + 1.4));
      ctx.shadowColor = `rgba(255,190,90,${0.8 * heat})`; ctx.shadowBlur = 22 * heat;
      ctx.fillStyle = M.mix(C.white, C.gold, heat * 0.8);
      ctx.textAlign = 'left';
      ctx.fillText(w, x, y + (1 - k) * 22 - out * 14);
    }
    x += widths[i];
  });
  ctx.restore();
}

// ------------------------------------------------------------------ the desktop world (screen px)
// Everything below is laid out on a 1920x1080 desktop, filmed by a camera {s, fx, fy}.
const DS = 1.32;                                  // dock snapshot px -> screen px (132 % display)
const PILL_BOTTOM = 1080 - 8 * DS;                // the dock floats 8 px above the screen edge
const ICON = 44, GAP = 6, GROW = 16, REACH = ICON * 2.2;   // dock.slint
const CALC = { x: 600, y: 380 };                 // where the Calculator window sits

const S = {};
function canvasOf(w, h) { const c = document.createElement('canvas'); c.width = w; c.height = h; return c; }

// Cut each icon out of a real dock snapshot by its difference from the pill's own colour.
function cutIcon(img, cx, bgAt) {
  const c = canvasOf(img.width, img.height), cc = c.getContext('2d', { willReadFrequently: true });
  cc.drawImage(img, 0, 0);
  const bg = cc.getImageData(bgAt[0], bgAt[1], 1, 1).data;
  const box = cc.getImageData(cx - 22, 27, 44, 44);
  const d = box.data;
  for (let i = 0; i < d.length; i += 4) {
    const diff = Math.abs(d[i] - bg[0]) + Math.abs(d[i + 1] - bg[1]) + Math.abs(d[i + 2] - bg[2]) + Math.abs(d[i + 3] - bg[3]);
    d[i + 3] = Math.round(d[i + 3] * clamp((diff - 6) / 30));
  }
  const out = canvasOf(44, 44); out.getContext('2d').putImageData(box, 0, 0);
  return out;
}

function prepare(IMG) {
  const g = IMG.dock, gc = canvasOf(g.width, g.height).getContext('2d', { willReadFrequently: true });
  gc.drawImage(g, 0, 0);
  const px = (x, y) => { const d = gc.getImageData(x, y, 1, 1).data; return `rgba(${d[0]},${d[1]},${d[2]},${(d[3] / 255).toFixed(3)})`; };
  S.pillFill = px(100, 21);
  S.pillEdge = px(100, 16);
  S.sep = px(87, 49);
  S.dot = px(216, 75);
  S.launcher = cutIcon(g, 59, [100, 21]);
  S.apps = [116, 166, 216, 266, 316].map((cx) => cutIcon(g, cx, [100, 21]));
  S.running = [false, false, true, true, false];
  S.calcIcon = cutIcon(IMG.calcDock, 366, [100, 21]);
  // the Calculator window with Windows 11's rounded corners
  const cw = IMG.calc.width, ch = IMG.calc.height;
  const win = canvasOf(cw, ch), wc = win.getContext('2d');
  rrect(wc, 0, 0, cw, ch, 8 * DS); wc.clip(); wc.drawImage(IMG.calc, 0, 0);
  S.calc = win;
  // grain
  const gr = canvasOf(W + 256, H + 256), grc = gr.getContext('2d'), id = grc.createImageData(gr.width, gr.height);
  const r = M.mulberry32(42);
  for (let i = 0; i < id.data.length; i += 4) { const v = r() * 255; id.data[i] = id.data[i + 1] = id.data[i + 2] = v; id.data[i + 3] = 255; }
  grc.putImageData(id, 0, 0); S.grain = gr;
}

// ---- pointer: one path through the whole film, in screen px
const CALC_MIN = { x: CALC.x + 205, y: CALC.y + 19 };    // Calculator's minimize button
function dockX(lx) { return 960 + lx * DS; }
const ICON_Y = PILL_BOTTOM - (9 + 22) * DS;              // icon centre line
const PATH = [
  // [beat, x, y]  (eased between keys)
  [13.4, dockX(-250), ICON_Y + 6],
  [14.2, dockX(-200), ICON_Y],
  [17.0, dockX(190), ICON_Y - 2],
  [19.4, dockX(-10), ICON_Y + 2],
  [20.4, dockX(20), ICON_Y],
  [21.8, CALC_MIN.x, CALC_MIN.y],
  [23.4, CALC_MIN.x - 30, CALC_MIN.y + 260],
  [24.3, dockX(153.5), ICON_Y],
  [25.9, CALC_MIN.x, CALC_MIN.y],
  [29.2, CALC_MIN.x + 60, CALC_MIN.y + 320],
];
function pointerAt(u) {
  if (u <= PATH[0][0]) return { x: PATH[0][1], y: PATH[0][2] };
  for (let i = 0; i < PATH.length - 1; i++) {
    const [a, ax, ay] = PATH[i], [b, bx, by] = PATH[i + 1];
    if (u <= b) { const e = E.inOutCubic(prog(u, a, b)); return { x: lerp(ax, bx, e), y: lerp(ay, by, e) }; }
  }
  const l = PATH[PATH.length - 1]; return { x: l[1], y: l[2] };
}
const CLICKS = [22.0, 24.4, 26.0];
function drawPointer(ctx, u, alpha) {
  if (alpha <= 0) return;
  const p = pointerAt(u);
  const press = Math.max(...CLICKS.map((c) => 1 - Math.abs(u - c) / 0.18).map((v) => clamp(v)));
  const s = DS * 1.15 * (1 - 0.12 * press);
  ctx.save(); ctx.globalAlpha = alpha; ctx.translate(p.x, p.y); ctx.scale(s, s);
  ctx.beginPath();
  ctx.moveTo(0, 0); ctx.lineTo(0, 17); ctx.lineTo(4.2, 13); ctx.lineTo(7, 19.5); ctx.lineTo(9.6, 18.4); ctx.lineTo(6.9, 12.2); ctx.lineTo(12.4, 12.2); ctx.closePath();
  ctx.shadowColor = 'rgba(0,0,0,0.45)'; ctx.shadowBlur = 4; ctx.shadowOffsetY = 1.5;
  ctx.fillStyle = '#fff'; ctx.fill();
  ctx.shadowColor = 'transparent'; ctx.lineWidth = 1.1; ctx.strokeStyle = '#111'; ctx.stroke();
  ctx.restore();
}

// ---- dock: the real pill and icons, magnified exactly like dock.slint
function dockState(u) {
  const born = u < 20.2 ? 0 : clamp(springU(u, 20.2, SPRING.gentle));
  const icons = S.apps.map((img, i) => ({ img, running: S.running[i], born: 1 }));
  if (born > 0) icons.push({ img: S.calcIcon, running: true, born, calc: true });
  const k = icons.length;
  // pointer in dock-logical coordinates (lagged ~50 ms: the widths ease after the pointer)
  const lag = secs(u, -0.05);
  const p = pointerAt(lag);
  const lx = (p.x - 960) / DS, ly = (p.y - PILL_BOTTOM) / DS;
  const pointing = ly > -64 && ly < 2 && Math.abs(lx) < 230 && u > 13.6 && u < 20.6;
  const baseW = 20 + ICON + 1 + k * ICON + (k + 1) * GAP;
  const grow = (centre) => {
    const d = Math.abs(lx - centre);
    return !pointing || d >= REACH ? 0 : GROW * (1 + Math.cos((d / REACH) * Math.PI)) / 2;
  };
  const launcherC = -baseW / 2 + 10 + ICON / 2;
  const items = [{ launcher: true, w: ICON + grow(launcherC) }];
  icons.forEach((ic, i) => {
    const c = -baseW / 2 + 10 + ICON + GAP + 1 + GAP + i * (ICON + GAP) + ICON / 2;
    items.push({ ...ic, w: (ICON + grow(c)) * ic.born });
  });
  const pillW = 20 + items[0].w + 1 + items.slice(1).reduce((a, it) => a + it.w, 0) + GAP * (k + 1);
  let x = -pillW / 2 + 10;
  items.forEach((it, i) => {
    it.x = x; x += it.w + GAP;
    if (i === 0) x += 1 + GAP;   // separator
  });
  return { items, pillW };
}
// The icon rect (screen px) an app's window pours into.
function calcIconRect(u) {
  const st = dockState(u), it = st.items.find((i) => i.calc);
  const w = ICON * 0.82 * DS, cx = dockX(it.x + it.w / 2);
  return { x: cx - w / 2, y: PILL_BOTTOM - (9 + ICON / 2) * DS - w / 2, w, h: w };
}

function drawDock(ctx, u, away = 0) {
  const st = dockState(u);
  ctx.save();
  ctx.translate(960, PILL_BOTTOM + away * 110 * DS); ctx.scale(DS, DS);
  // shadow, pill, edge
  ctx.save(); ctx.filter = 'blur(14px)'; ctx.fillStyle = 'rgba(0,0,0,0.5)';
  rrect(ctx, -st.pillW / 2 + 6, -64 + 10, st.pillW - 12, 60, 22); ctx.fill(); ctx.restore();
  rrect(ctx, -st.pillW / 2, -64, st.pillW, 64, 22);
  ctx.fillStyle = S.pillFill; ctx.fill();
  ctx.lineWidth = 1; ctx.strokeStyle = S.pillEdge; ctx.stroke();
  st.items.forEach((it, i) => {
    const size = it.w;
    if (i === 0) {
      ctx.drawImage(S.launcher, it.x, -9 - size, size, size);
      const sx = it.x + size + GAP;
      ctx.fillStyle = S.sep; ctx.fillRect(sx, -64 + 64 * 0.275 - 3, 1, 64 * 0.45);
      return;
    }
    const sz = size * (it.calc ? 1 : 1);
    ctx.save(); ctx.globalAlpha *= it.born;
    ctx.drawImage(it.img, it.x, -9 - sz, sz, sz);
    if (it.running) { ctx.fillStyle = S.dot; rrect(ctx, it.x + size / 2 - 2.5, -6, 5, 4, 2); ctx.fill(); }
    ctx.restore();
  });
  ctx.restore();
}

// ---- windows
function winShadow(ctx, x, y, w, h, r, a) {
  ctx.save(); ctx.globalAlpha *= a; ctx.filter = 'blur(26px)'; ctx.fillStyle = 'rgba(0,0,0,0.6)';
  rrect(ctx, x + 6, y + 18, w - 12, h, r); ctx.fill(); ctx.restore();
}

// genie.rs `layout`, line for line.
function smoothstep(a, b, x) { const t = clamp((x - a) / (b - a)); return t * t * (3 - 2 * t); }
function easeInOut(t) { t = clamp(t); return t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2; }
function genieLayout(from, to, p, strips) {
  const bend = easeInOut(p / 0.4);
  const pour = clamp((p - 0.12) / 0.88) ** 1.7;
  const ft = from.y, fh = from.h, tt = to.y, th = to.h;
  const fl = from.x, fr = from.x + from.w, tl = to.x, tr = to.x + to.w;
  const neck = Math.max(tt - ft, 1), lead = 0.6;
  const yOf = (s) => { const r = clamp(pour * (1 + lead) - (1 - s) * lead); return (ft + s * fh) + ((tt + s * th) - (ft + s * fh)) * r; };
  const edges = (y) => { const k = smoothstep(0, 1, clamp((y - ft) / neck)) * Math.max(bend, y >= tt ? 1 : 0); return [fl + (tl - fl) * k, fr + (tr - fr) * k]; };
  const rows = [];
  for (let k = 0; k < strips; k++) {
    const y0 = yOf(k / strips), y1 = yOf((k + 1) / strips);
    const [l, r] = edges((y0 + y1) / 2);
    rows.push([l, y0, r, y1]);
  }
  return rows;
}
function drawGenie(ctx, img, from, to, p) {
  const fade = 1 - smoothstep(0.94, 1, p);
  const strips = Math.max(48, Math.min(360, Math.round(from.h / 3)));
  const rows = genieLayout(from, to, p, strips);
  ctx.save(); ctx.globalAlpha *= fade;
  rows.forEach(([l, y0, r, y1], k) => {
    if (r - l < 0.25 || y1 - y0 < 0.01) return;
    const sy = (img.height * k) / strips, sh = img.height / strips;
    ctx.drawImage(img, 0, sy, img.width, sh, l, y0, r - l, y1 - y0 + 0.6);
  });
  ctx.restore();
}

// The Calculator's state: open, pouring into the dock (genie at 1x, then 3x slow-mo), back.
const G1 = 22.0, G2 = 26.0;
function calcState(u) {
  if (u < 20.2) return { open: 0 };
  const g1end = secs(G1, 0.5), g2end = secs(G2, 1.5);
  if (u < G1) return { open: clamp(prog(u, 20.2, secs(20.2, 0.2))) };
  if (u < g1end) return { genie: prog(u, G1, g1end) };
  if (u < 24.5) return { open: 0 };
  if (u < G2) return { open: 1, reopened: true };
  if (u < g2end) return { genie: prog(u, G2, g2end), slow: true };
  return { open: 0 };
}
function drawCalc(ctx, u) {
  const st = calcState(u);
  const from = { x: CALC.x, y: CALC.y, w: S.calc.width, h: S.calc.height };
  if (st.genie != null) { drawGenie(ctx, S.calc, from, calcIconRect(u), st.genie); return st; }
  if (!st.open) return st;
  const s = lerp(0.94, 1, E.outCubic(st.open));
  ctx.save(); ctx.globalAlpha *= st.open;
  M.zoomAbout(ctx, s, from.x + from.w / 2, from.y + from.h / 2);
  winShadow(ctx, from.x, from.y, from.w, from.h, 10, 1);
  ctx.drawImage(S.calc, from.x, from.y);
  ctx.restore();
  return st;
}

// ---- the fullscreen photo window (scene 2): a window that goes fullscreen at beat 8
const FS_ON = 8, FS_OFF = 10.6;
function photoRect(u) {
  const R0 = { x: 520, y: 210, w: 880, h: 495 };
  const grow = E.inQuad(prog(u, 6.8, FS_ON));
  const back = E.outCubic(prog(u, FS_OFF, 11.4));
  const f = grow * (1 - back);
  const s = logz(1, 1920 / R0.w, f);
  const cx = lerp(R0.x + R0.w / 2, 960, f), cy = lerp(R0.y + R0.h / 2, 540, f);
  const w = Math.min(1920, R0.w * s), h = Math.min(1080, R0.h * s);
  return { x: cx - w / 2, y: cy - h / 2, w, h, r: 10 * (1 - f), full: f > 0.999 };
}
function drawPhoto(ctx, u, IMG) {
  if (u < 5.3 || u > 12.4) return;
  const open = E.outCubic(prog(u, 5.3, secs(5.3, 0.22)));
  const close = E.inCubic(prog(u, 11.8, 12.4));
  const R = photoRect(u);
  ctx.save(); ctx.globalAlpha *= open * (1 - close);
  M.zoomAbout(ctx, lerp(0.94, 1, open) * lerp(1, 0.94, close), R.x + R.w / 2, R.y + R.h / 2);
  if (!R.full) winShadow(ctx, R.x, R.y, R.w, R.h, R.r, 1);
  rrect(ctx, R.x, R.y, R.w, R.h, R.r); ctx.clip();
  // cover-fit the photo, with a slow drift so it reads as a playing video
  const iw = IMG.lake.width, ih = IMG.lake.height, k = Math.max(R.w / iw, R.h / ih) * (1.06 + 0.01 * (u - 5));
  ctx.drawImage(IMG.lake, R.x + R.w / 2 - (iw * k) / 2 - 10 * (u - 5), R.y + R.h / 2 - (ih * k) / 2, iw * k, ih * k);
  ctx.restore();
}

// What the desktop shows at beat u (screen px, before the camera).
function desktopWorld(ctx, u, IMG) {
  ctx.drawImage(IMG.sunset, 0, 0, W, H);
  drawPhoto(ctx, u, IMG);
  const full = u >= FS_ON && u < FS_OFF;
  // the dock slides away while a fullscreen app is in front (480 ms), and back
  const away = clamp(E.inCubic(prog(u, FS_ON, secs(FS_ON, 0.48))) - E.outCubic(prog(u, FS_OFF, secs(FS_OFF, 0.48))));
  drawCalc(ctx, u);
  drawDock(ctx, u, away);
  if (!full) ctx.drawImage(IMG.bar, 8, 8);       // the bar: gone the frame fullscreen starts
  drawPointer(ctx, u, clamp(prog(u, 13.4, 13.9)) * (1 - prog(u, 29.4, 29.9)));
}

// ------------------------------------------------------------------ camera
const CAMS = [
  // [beat, s, fx, fy]
  [5.0, 1.0, 960, 540],
  [12.2, 1.035, 960, 540],
  [13.4, 3.1, 960, ICON_Y - 4],
  [20.2, 3.25, 960, ICON_Y - 4],
  [21.4, 1.3, 960, 748],
  [25.6, 1.31, 960, 748],
  [26.6, 1.34, 960, 756],
  [29.0, 1.36, 960, 756],
];
function camAt(u) {
  const c = camPath(u);
  const kick = u >= FS_ON ? Math.exp(-(timeOf(u) - timeOf(FS_ON)) * 9) : 0;
  return { ...c, s: c.s * (1 + 0.035 * kick) };
}
function camPath(u) {
  if (u <= CAMS[0][0]) return { s: CAMS[0][1], fx: CAMS[0][2], fy: CAMS[0][3] };
  for (let i = 0; i < CAMS.length - 1; i++) {
    const [a, as, ax, ay] = CAMS[i], [b, bs, bx, by] = CAMS[i + 1];
    if (u <= b) { const e = E.inOutCubic(prog(u, a, b)); return { s: logz(as, bs, e), fx: lerp(ax, bx, e), fy: lerp(ay, by, e) }; }
  }
  const l = CAMS[CAMS.length - 1]; return { s: l[1], fx: l[2], fy: l[3] };
}
function filmDesktop(ctx, u, IMG, { s, fx, fy }, { alpha = 1, blur = 0 } = {}) {
  ctx.save(); ctx.globalAlpha *= alpha;
  if (blur > 0.3) ctx.filter = `blur(${blur.toFixed(1)}px)`;
  ctx.translate(W / 2, H / 2); ctx.scale(s, s); ctx.translate(-fx, -fy);
  desktopWorld(ctx, u, IMG);
  ctx.restore();
}

// ------------------------------------------------------------------ scene 1: what's new (0..5)
function sceneHook(ctx, u, IMG) {
  field(ctx, u);
  const bar = IMG.bar;
  const p = E.inOutCubic(prog(u, 0, 2.6));
  const push = E.inCubic(prog(u, 3.9, 5.0));
  const s = logz(2.6, 0.94, p) * (1 + 0.006 * u) * logz(1, 3.2, push);
  const fx = lerp(236, 952, E.inOutCubic(prog(u, 0, 2.5)));
  const cy = lerp(H * 0.5, H * 0.33, E.inOutCubic(prog(u, 1.2, 2.8))) - push * 200;
  const blur = 3 * (1 - E.outCubic(prog(u, 0, 1.0))) + 12 * push;
  ctx.save(); ctx.globalAlpha = 1 - push * 0.8;
  ctx.translate(W / 2, cy); ctx.scale(s, s); ctx.translate(-fx, -bar.height / 2);
  if (blur > 0.3) ctx.filter = `blur(${(blur / s).toFixed(2)}px)`;
  ctx.shadowColor = 'rgba(0,0,0,0.6)'; ctx.shadowBlur = 40; ctx.shadowOffsetY = 12;
  ctx.drawImage(bar, 0, 0);
  ctx.restore();
  const wa = 1 - E.inCubic(prog(u, 3.9, 4.7));
  if (u > 0.7 && wa > 0) {
    ctx.save(); ctx.globalAlpha = wa;
    const lift = 60 * E.inCubic(prog(u, 3.9, 4.7));
    const starts = [...'Dynamio'].map((_, i) => 0.8 + i * 0.17);
    const f = font(168, 680, DISPLAY);
    ctx.font = f; const ww = layout(ctx, 'Dynamio', f, -3).width;
    const pillW = 190, gap = 34, x0 = W / 2 - (ww + gap + pillW) / 2, by = H * 0.33 + 196 - lift;
    flareText(ctx, 'Dynamio', x0, by, 168, 680, DISPLAY, starts, { u, track: -3, rise: 26 });
    // the version pill pops in beside the wordmark
    const k = springU(u, 2.2, SPRING.bouncy);
    if (k > 0) {
      const px = x0 + ww + gap, py = by - 104;
      ctx.save(); ctx.translate(px + pillW / 2, py + 40); ctx.scale(k, k);
      rrect(ctx, -pillW / 2, -40, pillW, 80, 40); ctx.fillStyle = C.peach; ctx.fill();
      text(ctx, '0.1.1', 0, 17, font(50, 650, UI), '#2a1d12', 'center');
      ctx.restore();
    }
    const q = E.outCubic(prog(u, 2.8, 3.6));
    if (q > 0) { ctx.globalAlpha = wa * q; text(ctx, 'Smoother than ever.', W / 2, by + 86 + (1 - q) * 16, font(54, 540, UI), C.white, 'center', 1); }
    ctx.restore();
  }
  // the desktop resolves out of the blur behind the push
  const d = prog(u, 4.1, 5.0);
  if (d > 0) {
    const e = E.outCubic(d);
    const cam = { s: logz(0.82, 1, e), fx: 960, fy: 540 };
    filmDesktop(ctx, 5, IMG, cam, { alpha: e, blur: 18 * (1 - e) });
  }
}

// ------------------------------------------------------------------ scenes 2-4: on the desktop
function sceneDesktop(ctx, u, IMG) {
  field(ctx, u);
  const cam = camAt(u);
  // the hand-off to the end card: the desktop recedes into the field
  const out = E.inOutCubic(prog(u, 29.6, 31.0));
  if (out > 0) {
    ctx.save(); ctx.globalAlpha = 1 - E.inCubic(prog(u, 30.3, 31.0));
    const s = logz(1, 0.34, out);
    ctx.translate(W / 2, lerp(H / 2, H * 0.3, out)); ctx.scale(s, s); ctx.translate(-W / 2, -H / 2);
    rrect(ctx, 0, 0, W, H, 40 * out / s); ctx.clip();
    filmDesktop(ctx, u, IMG, cam, { blur: 6 * out });
    ctx.restore();
  } else filmDesktop(ctx, u, IMG, cam);

  // scene 2: the measured number, where the bar was
  const st = E.outCubic(prog(u, FS_ON + 0.08, FS_ON + 0.6)) * (1 - E.inCubic(prog(u, FS_OFF - 0.4, FS_OFF)));
  if (st > 0) {
    ctx.save(); ctx.globalAlpha = st;
    const x = 64, y = 118 + (1 - st) * 14;
    ctx.font = font(52, 540, UI); const w1 = ctx.measureText('Bar hidden in ').width;
    ctx.font = font(52, 720, UI); const w2 = ctx.measureText('55 ms').width;
    rrect(ctx, x - 26, y - 58, w1 + w2 + 52, 82, 41); ctx.fillStyle = 'rgba(12,9,7,0.66)'; ctx.fill();
    text(ctx, 'Bar hidden in', x, y, font(52, 540, UI), C.white);
    text(ctx, '55 ms', x + w1, y, font(52, 720, UI), C.gold);
    ctx.restore();
  }
  caption(ctx, u, 'Go fullscreen. The bar steps aside, instantly.', 5.6, 10.3, H - 200);
  caption(ctx, u, 'A dock that moves like water.', 14.0, 20.0);
  if (calcState(u).slow) {
    const k = E.outCubic(prog(u, G2, G2 + 0.4)) * (1 - prog(u, secs(G2, 1.5) - 0.2, secs(G2, 1.5)));
    const c = camAt(u), x = W / 2 + (CALC.x - 40 - c.fx) * c.s - 300, y = H / 2 + (CALC.y + 60 - c.fy) * c.s;
    ctx.save(); ctx.globalAlpha = k;
    rrect(ctx, x - 22, y - 46, 330, 66, 33); ctx.fillStyle = 'rgba(12,9,7,0.6)'; ctx.fill();
    text(ctx, '3× slow motion', x, y, font(40, 600, UI), C.peach);
    ctx.restore();
  }
  sideCaption(ctx, u, [['Minimize like macOS.', 72, 640, C.white], ['At 120 fps.', 72, 640, C.peach]], 21.6, 29.4, 1100, 250);
}

// ------------------------------------------------------------------ scene 5: end card (31..37)
function sceneEnd(ctx, u, IMG) {
  field(ctx, u, 1);
  const k = springU(u, 30.9, SPRING.gentle);
  const bk = springU(u, 31.2, SPRING.gentle);
  place(ctx, IMG.bar, W / 2, H * 0.30 - (1 - bk) * 30, 0.62 * (1 + 0.004 * (u - 31)), { alpha: bk });
  const starts = [...'Dynamio'].map((_, i) => 30.9 + i * 0.07);
  ctx.save(); M.zoomAbout(ctx, lerp(1.06, 1, k), W / 2, H * 0.56);
  flareText(ctx, 'Dynamio', W / 2, H * 0.58, 220, 700, DISPLAY, starts, { align: 'center', u, track: -5, rise: 30 });
  ctx.restore();
  const line = (str, y, size, weight, col, u0, step) => {
    const words = str.split(' ');
    ctx.save(); ctx.font = font(size, weight, UI);
    const ws = words.map((w) => ctx.measureText(w + ' ').width);
    let x = W / 2 - (ws.reduce((a, b) => a + b, 0) - ctx.measureText(' ').width) / 2;
    words.forEach((w, i) => {
      const s0 = u0 + i * step, q = E.outCubic(prog(u, s0, s0 + 0.8));
      if (q > 0) {
        const heat = 1 - E.outCubic(prog(u, s0, s0 + 1.6));
        ctx.globalAlpha = q; ctx.shadowColor = `rgba(255,190,90,${0.8 * heat})`; ctx.shadowBlur = 24 * heat;
        ctx.fillStyle = M.mix(col, C.gold, heat * 0.9); ctx.textAlign = 'left';
        ctx.fillText(w, x, y + (1 - q) * 20);
      }
      x += ws[i];
    });
    ctx.restore();
  };
  line('Your desktop, reimagined.', H * 0.58 + 116, 60, 520, C.white, 31.9, 0.3);
  line('v0.1.1 · free on GitHub', H * 0.58 + 206, 50, 600, C.peach, 33.4, 0.25);
}

// ------------------------------------------------------------------ post: grain + vignette
function post(ctx, u) {
  const v = ctx.createRadialGradient(W / 2, H / 2, H * 0.45, W / 2, H / 2, H * 1.05);
  v.addColorStop(0, 'rgba(0,0,0,0)'); v.addColorStop(1, 'rgba(0,0,0,0.42)');
  ctx.fillStyle = v; ctx.fillRect(0, 0, W, H);
  const frame = Math.floor(u * 40);
  ctx.save(); ctx.globalAlpha = 0.05; ctx.globalCompositeOperation = 'overlay';
  ctx.drawImage(S.grain, -Math.floor(hash01(frame, 3) * 256), -Math.floor(hash01(frame, 7) * 256));
  ctx.restore();
}

// ------------------------------------------------------------------ hits (in song beats; sfx.mjs voices them)
const HITS = [
  [0, 'open on the bar', 'swell', { len: 1.0 }],
  [0.8, 'Dynamio', 'type', { n: 7, len: 1.1 }],
  [2.2, '0.1.1 pill', 'pop', { pitch: 'D6' }],
  [3.9, 'push through', 'riser', { len: 0.6 }],
  [5.0, 'desktop', 'impact'],
  [5.3, 'window opens', 'blip', { pitch: 'A5' }],
  [6.8, 'window grows', 'whoosh', { len: 0.7, from: 400, to: 3600 }],
  [FS_ON, 'fullscreen: bar gone', 'impact'],
  [FS_ON, 'weight', 'sub', { len: 0.6 }],
  [FS_ON + 0.3, '55 ms', 'tick'],
  [FS_OFF, 'leave fullscreen', 'whoosh', { len: 0.5, from: 3200, to: 600 }],
  [11.8, 'window closes', 'blip', { pitch: 'E5' }],
  [12.2, 'down to the dock', 'whoosh', { len: 0.6, from: 900, to: 300 }],
  [20.2, 'Calculator icon grows in', 'pop', { pitch: 'A5' }],
  [20.6, 'pull back', 'whoosh', { len: 0.5, from: 500, to: 2400 }],
  [G1, 'minimize', 'click'],
  [G1, 'pour', 'whoosh', { len: 0.5, from: 2600, to: 300, pan: 0.2 }],
  [24.4, 'dock click', 'click'],
  [G2, 'minimize again', 'click'],
  [G2, 'slow pour', 'whoosh', { len: 1.5, from: 1800, to: 200, pan: 0.2 }],
  [30.9, 'pull back', 'swell', { len: 0.9 }],
  [30.9, 'end card', 'impact'],
  [31.6, 'Dynamio', 'bell', { pitch: 'A6' }],
];

M.film({
  fonts: [font(100, 700, DISPLAY), font(40, 500, UI)],
  images: {
    bar: 'assets/snaps/islands-bar.png',
    dock: 'assets/snaps/dock-dock.png', calcDock: 'assets/snaps/calc-dock.png',
    calc: 'assets/calc.png',
    sunset: 'assets/walls/sunset.jpg', lake: 'assets/walls/lake.jpg',
  },
  hits: HITS,
  samples: 8,
  init(ctx, IMG) {
    MAP = M.GRID.map;
    prepare(IMG);
    // landing beats -> the end of each genie, and a tick as the pointer passes each dock icon
    HITS.push([secs(G1, 0.5), 'lands in the dock', 'pop', { pitch: 'D6' }]);
    HITS.push([secs(G2, 1.5), 'lands (slow)', 'pop', { pitch: 'D6' }]);
    let prev = null;
    for (let b = 13.6; b < 20.4; b += 0.01) {
      const st = dockState(b), lx = (pointerAt(b).x - 960) / DS;
      const near = st.items.slice(1).findIndex((it) => Math.abs(lx - (it.x + it.w / 2)) < 3);
      if (near >= 0 && near !== prev) HITS.push([b, `pass icon ${near}`, 'tick', { gain: 0.5 }]);
      prev = near >= 0 ? near : prev;
    }
    // HITS are in song beats; the renderer reads beats on the linear grid in beats.json
    HITS.forEach((h) => { h[0] = (timeOf(h[0]) - M.GRID.offset) / M.GRID.period; });
    HITS.sort((a, b) => a[0] - b[0]);
  },
  draw(ctx, ug, t, IMG) {
    const u = beatOf(t);
    if (u < 5.0) sceneHook(ctx, u, IMG);
    else if (u < 30.9) sceneDesktop(ctx, u, IMG);
    else sceneEnd(ctx, u, IMG);
  },
  post(ctx, ug, t) { post(ctx, beatOf(t)); },
});
