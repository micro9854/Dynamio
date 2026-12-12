// Dynamio "switch to Linux?" ad, 60 s: a pure function of time. window.seek(t) paints frame t.
// Timing is in beats (u) on the measured grid (113.9 bpm); docs/shotlist.md is the plan and
// docs/vo_script.md the voice. VO holds the beat each spoken line starts on: once the take is
// recorded and placed, only that table changes.
// Part 1 (u < 48) is type only. From the drop everything is a real Dynamio capture: Notepad,
// Calculator and Paint tiled at the tiler's own sizes, the bar on desktops 1 and 2 (sage palette,
// peaks wallpaper), and the dock, bars and dashboard pages in the warm palette (sunset).
import * as M from './lib/motion.js';

const { W, H, E, clamp, lerp, prog, springU, SPRING, font, layout, text, rrect, noise1, hash01, bump } = M;

const C = {
  ink: '#07090a', white: '#f2f5f2', dim: '#8d9893', mid: '#b9c2bd', red: '#ef5b4f',
  sage: '#b3c2b7', mint: '#d6e6da', onSage: '#212923', peach: '#f0b48a',
};
const DISPLAY = 'Display', UI = 'UI';

const P = () => M.GRID.period;
const secs = (b, s) => b + s / P();
const logz = (a, b, p) => a * (b / a) ** p;

// ------------------------------------------------------------------ the voice, in beats
const VO = {
  ever: 1.8, linux: 4.2, stayed: 6.2, games: 9.0,
  riced: 12, tiling: 13.8, workspaces: 15.3, andThen: 17.6, anticheat: 19.4, no: 21.2,
  choose: 24, keepWin: 28, keepGame: 30.6,
  finally: 36, wanted: 38.4,
  this: 46.4, dynamio: 48,
  tiles: 52, snaps: 55, ws: 60, focus: 68, noClick: 71,
  dock: 74.4, game: 78.4, colour: 84.2, dash: 90.2, oss: 98.2,
  sign: 104, tag: 105.6,
};

// ------------------------------------------------------------------ Hyprland's curve (tiling.rs)
function bezier(x1, y1, x2, y2) {
  const cx = (t, a, b) => 3 * a * t * (1 - t) ** 2 + 3 * b * t * t * (1 - t) + t ** 3;
  return (x) => {
    if (x <= 0) return 0; if (x >= 1) return 1;
    let lo = 0, hi = 1;
    for (let i = 0; i < 30; i++) { const m = (lo + hi) / 2; if (cx(m, x1, x2) < x) lo = m; else hi = m; }
    return cx((lo + hi) / 2, y1, y2);
  };
}
const HYPR = bezier(0.05, 0.9, 0.1, 1.05);
const ANIM = 0.26;

// ------------------------------------------------------------------ tiles (screen px)
const R = (x, y, w, h) => ({ x, y, w, h });
const FULL = R(10, 66, 1900, 1004);
const L = R(10, 66, 946, 1004), RR = R(964, 66, 946, 1004);
const RT = R(964, 66, 946, 498), RB = R(964, 572, 946, 498);
const TRACKS = {
  notepad: { desk: 1, keys: [[52, FULL, true], [54, L], [58, RT]] },
  calc: { desk: 1, keys: [[54, RR, true], [56, RT], [58, L]] },
  paint: { desk: 1, keys: [[56, RB, true]] },
  notepad2: { desk: 2, img: 'notepad', keys: [[61.2, FULL, true], [62.4, L]] },
  calc2: { desk: 2, img: 'calc', keys: [[62.4, RR, true]] },
};
const ORDER = ['notepad', 'calc', 'paint', 'notepad2', 'calc2'];
const lerpR = (a, b, p) => R(lerp(a.x, b.x, p), lerp(a.y, b.y, p), lerp(a.w, b.w, p), lerp(a.h, b.h, p));
const shift = (r, dx, dy) => R(r.x + dx, r.y + dy, r.w, r.h);

function windowRect(name, u) {
  const keys = TRACKS[name].keys;
  if (u < keys[0][0]) return null;
  let i = 0;
  while (i + 1 < keys.length && keys[i + 1][0] <= u) i++;
  const [kb, rect, pop] = keys[i];
  const p = HYPR(prog(u, kb, secs(kb, ANIM)));
  if (i === 0) return { r: rect, pop: pop ? p : 1 };
  return { r: lerpR(keys[i - 1][1], rect, p), pop: 1 };
}

// ------------------------------------------------------------------ pointer paths (screen px)
function pathAt(path, u) {
  if (u <= path[0][0]) return { x: path[0][1], y: path[0][2] };
  for (let i = 0; i < path.length - 1; i++) {
    const [a, ax, ay] = path[i], [b, bx, by] = path[i + 1];
    if (u <= b) { const e = E.inOutCubic(prog(u, a, b)); return { x: lerp(ax, bx, e), y: lerp(ay, by, e) }; }
  }
  const l = path[path.length - 1]; return { x: l[1], y: l[2] };
}
// sage desktop: focus follows the mouse across the three tiles, then down to the screen edge
const PATH1 = [[67.2, 700, 900], [68.0, 480, 560], [69.6, 1440, 320], [71.2, 1480, 830], [72.9, 1250, 1040], [73.6, 1230, 1079]];
const ptr1Alpha = (u) => clamp(prog(u, 67.2, 67.6));
// warm desktop: across the dock, settling on Steam
const DOCKPOS = { cx: 960, cy: 1032 };
const PATH2 = [[74.2, 900, 1079], [75.4, 832, 1036], [77.4, 1092, 1036], [78.6, 1092, 1036]];
const ptr2Alpha = (u) => clamp(prog(u, 74.2, 74.5)) * (1 - prog(u, 78.5, 78.8));

// ------------------------------------------------------------------ virtual desktops
const SWITCH = [[60, 2], [64, 1]];
// Hyprland's workspace slide: the windows leave fast on the same curve as the tiles
// (0.05, 0.9, 0.1, 1.05), overshoot a touch and settle; wallpaper and bar never move.
const SLIDE = 0.42;
function deskOffset(desk, u) {
  let x1 = 0;
  for (const [b, to] of SWITCH) {
    if (u < b) break;
    const e = HYPR(prog(u, b, secs(b, SLIDE)));
    x1 = to === 2 ? -W * e : -W * (1 - e);
  }
  return desk === 1 ? x1 : x1 + W;
}
function barDesk(u) { let d = 1; for (const [b, to] of SWITCH) if (u >= secs(b, SLIDE * 0.4)) d = to; return d; }

// ------------------------------------------------------------------ backgrounds
const FIELDS = {
  // part 1: cold and nearly black; sage: the peaks palette; warm: the sunset palette
  cold: { base: '#07090a', blooms: [[0.18, 0.2, 0.5, '60,74,82', 0.32], [0.85, 0.85, 0.55, '40,52,60', 0.3]] },
  sage: { base: '#0a0f0e', blooms: [[0.2, 0.2, 0.55, '70,120,118', 0.55], [0.82, 0.82, 0.6, '60,96,90', 0.5], [0.72, 0.12, 0.36, '179,194,183', 0.16]] },
  warm: { base: '#100b09', blooms: [[0.2, 0.25, 0.55, '150,84,48', 0.45], [0.8, 0.8, 0.6, '120,60,40', 0.42], [0.7, 0.1, 0.34, '240,180,138', 0.14]] },
};
function field(ctx, u, name, gather = 0) {
  const f = FIELDS[name];
  ctx.fillStyle = f.base; ctx.fillRect(0, 0, W, H);
  ctx.save(); ctx.globalCompositeOperation = 'lighter';
  f.blooms.forEach(([bx, by, r, rgb, a], i) => {
    const x = lerp(bx + 0.06 * noise1(u * 0.12, 11 + i), 0.5, gather) * W;
    const y = lerp(by + 0.05 * noise1(u * 0.1, 23 + i), 0.55, gather) * H;
    const Rr = lerp(r, 0.42, gather) * W;
    const g = ctx.createRadialGradient(x, y, 0, x, y, Rr);
    g.addColorStop(0, `rgba(${rgb},${a})`); g.addColorStop(0.45, `rgba(${rgb},${a * 0.35})`); g.addColorStop(1, `rgba(${rgb},0)`);
    ctx.fillStyle = g; ctx.fillRect(0, 0, W, H);
  });
  ctx.restore();
}

// ------------------------------------------------------------------ type
function flareText(ctx, str, x, y, size, weight, family, starts, { align = 'left', color = C.white, track = 0, u, rise = 18, flare = C.mint }) {
  const f = font(size, weight, family);
  const Lt = layout(ctx, str, f, track);
  const x0 = align === 'center' ? x - Lt.width / 2 : x;
  const fr = M.hexRgb(flare).join(',');
  ctx.save(); ctx.font = f; ctx.textAlign = 'center';
  Lt.glyphs.forEach((g, i) => {
    const a = prog(u, starts[i], starts[i] + 0.35);
    if (a <= 0 || g.ch === ' ') return;
    const heat = 1 - E.outCubic(prog(u, starts[i], starts[i] + 1.6));
    const k = E.outCubic(a);
    ctx.globalAlpha = k;
    if (heat > 0.02) { ctx.shadowColor = `rgba(${fr},${0.9 * heat})`; ctx.shadowBlur = size * 0.45 * heat; } else ctx.shadowBlur = 0;
    ctx.fillStyle = M.mix(color, flare, heat * 0.95);
    ctx.fillText(g.ch, x0 + g.cx, y + (1 - k) * rise);
  });
  ctx.restore();
  return Lt.width;
}

// Words that rise one by one from u0 (step beats apart). Returns the line's width.
function words(ctx, u, str, x, y, size, weight, family, u0, { step = 0.22, color = C.white, align = 'left', hot = {}, flare = '200,235,215', rise = 22 } = {}) {
  const ws = str.split(' ');
  ctx.save(); ctx.font = font(size, weight, family);
  const widths = ws.map((w) => ctx.measureText(w + ' ').width);
  const total = widths.reduce((a, b) => a + b, 0) - ctx.measureText(' ').width;
  let cx = align === 'center' ? x - total / 2 : x;
  ws.forEach((w, i) => {
    const s = u0 + i * step, k = E.outCubic(prog(u, s, s + 0.7));
    if (k > 0) {
      const heat = 1 - E.outCubic(prog(u, s, s + 1.4));
      ctx.globalAlpha = k;
      ctx.shadowColor = `rgba(${flare},${0.7 * heat})`; ctx.shadowBlur = size * 0.4 * heat;
      ctx.fillStyle = hot[i] || color; ctx.textAlign = 'left';
      ctx.fillText(w, cx, y + (1 - k) * rise);
    }
    cx += widths[i];
  });
  ctx.restore();
  return total;
}

// Caption (bottom, or top with y): per word rising, a flare as each lands.
function caption(ctx, u, str, u0, u1, { y = H - 92, flare = '200,235,215', tint = C.mint } = {}) {
  if (u < u0 || u > u1 + 0.6) return;
  const out = E.inCubic(prog(u, u1, u1 + 0.5));
  const top = y < H / 2;
  ctx.save(); ctx.font = font(50, 560, UI);
  const band = top ? ctx.createLinearGradient(0, y + 150, 0, 0) : ctx.createLinearGradient(0, y - 190, 0, y + 92);
  band.addColorStop(0, 'rgba(6,8,8,0)'); band.addColorStop(1, `rgba(6,8,8,${0.78 * (1 - out)})`);
  ctx.fillStyle = band;
  if (top) ctx.fillRect(0, 0, W, y + 150); else ctx.fillRect(0, y - 190, W, H - (y - 190));
  const ws = str.split(' ');
  const widths = ws.map((w) => ctx.measureText(w + ' ').width);
  let x = W / 2 - (widths.reduce((a, b) => a + b, 0) - ctx.measureText(' ').width) / 2;
  ws.forEach((w, i) => {
    const s = u0 + i * 0.2, k = E.outCubic(prog(u, s, s + 0.7));
    if (k > 0) {
      ctx.globalAlpha = k * (1 - out);
      const heat = 1 - E.outCubic(prog(u, s, s + 1.4));
      ctx.shadowColor = `rgba(${flare},${0.8 * heat})`; ctx.shadowBlur = 22 * heat;
      ctx.fillStyle = M.mix(C.white, tint, heat * 0.8); ctx.textAlign = 'left';
      ctx.fillText(w, x, y + (1 - k) * 22 - out * 14);
    }
    x += widths[i];
  });
  ctx.restore();
}

// Key caps on a dark plate; pressed on `press`.
function keycaps(ctx, u, labels, u0, press, u1, { x = 84, y = H - 250, lit: litCol = C.mint } = {}) {
  if (u < u0 || u > u1 + 0.5) return;
  const out = E.inCubic(prog(u, u1, u1 + 0.45));
  ctx.save(); ctx.font = font(40, 620, UI);
  const widths = labels.map((lab) => Math.max(84, ctx.measureText(lab).width + 52));
  const plateW = widths.reduce((a, w) => a + w, 0) + 44 * (labels.length - 1) + 40;
  const pk = clamp(springU(u, u0, SPRING.gentle));
  ctx.save(); ctx.globalAlpha = pk * (1 - out);
  ctx.filter = 'blur(6px)'; rrect(ctx, x - 22, y - 22, plateW + 4, 128, 32); ctx.fillStyle = 'rgba(4,7,7,0.88)'; ctx.fill();
  ctx.filter = 'none'; ctx.lineWidth = 2; ctx.strokeStyle = 'rgba(200,200,200,0.3)'; ctx.stroke();
  ctx.restore();
  let cx = x;
  labels.forEach((lab, i) => {
    const k = springU(u, u0 + i * 0.12, SPRING.bouncy);
    const w = widths[i], h = 84;
    const down = clamp(1 - Math.abs(u - (press + i * 0.04)) / 0.35) * (u < press + 1.2 ? 1 : 0);
    const held = u >= press && u < u1 ? 1 : 0;
    const lit = Math.max(down, held * 0.85);
    ctx.save(); ctx.globalAlpha = clamp(k) * (1 - out);
    ctx.translate(cx + w / 2, y + h / 2 + (1 - k) * 30 + lit * 5 + out * 20);
    ctx.shadowColor = 'rgba(0,0,0,0.5)'; ctx.shadowBlur = 24; ctx.shadowOffsetY = 10 * (1 - lit * 0.6);
    rrect(ctx, -w / 2, -h / 2, w, h, 18); ctx.fillStyle = M.mix('#1b1f1e', litCol, lit); ctx.fill();
    ctx.shadowColor = 'transparent';
    ctx.lineWidth = 2; ctx.strokeStyle = M.mix('#3d4542', litCol, lit); ctx.stroke();
    text(ctx, lab, 0, 14, font(40, 620, UI), M.mix(C.white, '#1d1f1e', lit), 'center');
    ctx.restore();
    cx += w;
    if (i < labels.length - 1) {
      ctx.save(); ctx.globalAlpha = clamp(k) * (1 - out);
      text(ctx, '+', cx + 22, y + h / 2 + 14 + (1 - k) * 30, font(40, 500, UI), C.dim, 'center');
      ctx.restore(); cx += 44;
    }
  });
  ctx.restore();
}

// ------------------------------------------------------------------ assets
const S = {};
let IM = null;
function canvasOf(w, h) { const c = document.createElement('canvas'); c.width = w; c.height = h; return c; }
function coverCanvas(img) {
  const c = canvasOf(W, H), cc = c.getContext('2d');
  const k = Math.max(W / img.width, H / img.height);
  cc.drawImage(img, (W - img.width * k) / 2, (H - img.height * k) / 2, img.width * k, img.height * k);
  return c;
}
function prepare(IMG) {
  IM = IMG;
  S.peaks = coverCanvas(IMG.peaks); S.sunset = coverCanvas(IMG.sunset);
  S.win = {};
  for (const n of ['notepad', 'calc', 'paint']) {
    S.win[n] = {};
    for (const sz of ['full', 'half', 'quarter']) {
      const img = IMG[`${n}_${sz}`], c = canvasOf(img.width, img.height), cc = c.getContext('2d');
      rrect(cc, 0, 0, img.width, img.height, 10); cc.clip(); cc.drawImage(img, 0, 0);
      S.win[n][sz] = c;
    }
  }
  // dock: the empty pill + one sprite per icon (as in ad 1), for the hover magnification
  const d = IMG.dock, dw = d.width, dh = d.height;
  const sc = canvasOf(dw, dh).getContext('2d', { willReadFrequently: true }); sc.drawImage(d, 0, 0);
  const sd = sc.getImageData(0, 0, dw, dh).data;
  S.slots = [58, 113, 167, 219, 266, 320]; const half = 25;
  const empty = canvasOf(dw, dh), ec = empty.getContext('2d'), eimg = ec.createImageData(dw, dh), ed = eimg.data;
  for (let y = 0; y < dh; y++) for (let x = 0; x < dw; x++) {
    const inSlot = sd[(y * dw + x) * 4 + 3] >= 190 && sd[(y * dw + 86) * 4 + 3] >= 190 && S.slots.some((cx) => Math.abs(x - cx) < half);
    const from = (inSlot ? y * dw + 86 : y * dw + x) * 4, to = (y * dw + x) * 4;
    for (let k = 0; k < 4; k++) ed[to + k] = sd[from + k];
  }
  ec.putImageData(eimg, 0, 0); S.dockEmpty = empty;
  S.icons = S.slots.map((cx) => {
    const c = canvasOf(half * 2, dh), cc = c.getContext('2d'), out = cc.createImageData(half * 2, dh);
    for (let y = 0; y < dh; y++) for (let x = 0; x < half * 2; x++) {
      const i = (y * dw + cx - half + x) * 4, o = (y * half * 2 + x) * 4;
      const diff = Math.abs(sd[i] - ed[i]) + Math.abs(sd[i + 1] - ed[i + 1]) + Math.abs(sd[i + 2] - ed[i + 2]) + Math.abs(sd[i + 3] - ed[i + 3]);
      out.data[o] = sd[i]; out.data[o + 1] = sd[i + 1]; out.data[o + 2] = sd[i + 2]; out.data[o + 3] = Math.round(255 * clamp((diff - 6) / 30));
    }
    cc.putImageData(out, 0, 0); return c;
  });
  // grain
  const gr = canvasOf(W + 256, H + 256), grc = gr.getContext('2d'), id = grc.createImageData(gr.width, gr.height);
  const r = M.mulberry32(42);
  for (let i = 0; i < id.data.length; i += 4) { const v = r() * 255; id.data[i] = id.data[i + 1] = id.data[i + 2] = v; id.data[i + 3] = 255; }
  grc.putImageData(id, 0, 0); S.grain = gr;
  S.buf = canvasOf(W, H); S.buf2 = canvasOf(W, H);
}

// ------------------------------------------------------------------ windows + pointer
function captureFor(name, r) {
  const set = S.win[name];
  if (r.w > 1300) return set.full;
  return r.h > 720 ? set.half : set.quarter;
}
function drawWindow(ctx, name, st, { border = 0, dx = 0 } = {}) {
  const img = captureFor(TRACKS[name].img || name, st.r);
  const r = shift(st.r, dx, 0);
  if (r.x > W + 40 || r.x + r.w < -40) return;
  const s = lerp(0.88, 1, st.pop);
  ctx.save(); ctx.globalAlpha *= clamp(st.pop * 1.6);
  M.zoomAbout(ctx, s, r.x + r.w / 2, r.y + r.h / 2);
  ctx.save(); ctx.filter = 'blur(22px)'; ctx.fillStyle = 'rgba(0,0,0,0.5)';
  rrect(ctx, r.x + 6, r.y + 16, r.w - 12, r.h, 12); ctx.fill(); ctx.restore();
  ctx.drawImage(img, r.x, r.y, r.w, r.h);
  if (border > 0.01) {
    ctx.globalAlpha *= border;
    rrect(ctx, r.x + 1, r.y + 1, r.w - 2, r.h - 2, 10); ctx.lineWidth = 4; ctx.strokeStyle = C.sage; ctx.stroke();
  }
  ctx.restore();
}
function hoveredAt(u) {
  if (ptr1Alpha(u) <= 0) return null;
  const p = pathAt(PATH1, u);
  let hit = null;
  for (const n of ['notepad', 'calc', 'paint']) {
    const st = windowRect(n, u);
    if (st && p.x >= st.r.x && p.x <= st.r.x + st.r.w && p.y >= st.r.y && p.y <= st.r.y + st.r.h) hit = n;
  }
  return hit;
}
function borderOf(name, u) {
  const step = 0.02; let v = 0;
  for (let b = u - secs(0, 0.15); b <= u; b += step) v = hoveredAt(b) === name ? Math.min(1, v + step / secs(0, 0.1)) : Math.max(0, v - step / secs(0, 0.08));
  return v;
}
function drawPointer(ctx, p, a, press = 0) {
  if (a <= 0) return;
  const s = 1.32 * 1.15 * (1 - 0.12 * press);
  ctx.save(); ctx.globalAlpha *= a; ctx.translate(p.x, p.y); ctx.scale(s, s);
  ctx.beginPath();
  ctx.moveTo(0, 0); ctx.lineTo(0, 17); ctx.lineTo(4.2, 13); ctx.lineTo(7, 19.5); ctx.lineTo(9.6, 18.4); ctx.lineTo(6.9, 12.2); ctx.lineTo(12.4, 12.2); ctx.closePath();
  ctx.shadowColor = 'rgba(0,0,0,0.45)'; ctx.shadowBlur = 4; ctx.shadowOffsetY = 1.5;
  ctx.fillStyle = '#fff'; ctx.fill();
  ctx.shadowColor = 'transparent'; ctx.lineWidth = 1.1; ctx.strokeStyle = '#111'; ctx.stroke();
  ctx.restore();
}

// ------------------------------------------------------------------ the sage desktop (peaks)
function sageWorld(ctx, u) {
  ctx.drawImage(S.peaks, 0, 0);
  for (const n of ORDER) {
    const st = windowRect(n, u);
    if (!st) continue;
    drawWindow(ctx, n, st, { dx: deskOffset(TRACKS[n].desk, u), border: TRACKS[n].desk === 1 ? borderOf(n, u) : 0 });
  }
  ctx.drawImage(barDesk(u) === 2 ? IM.bar2 : IM.bar1, 8, 8);
  drawPointer(ctx, pathAt(PATH1, u), ptr1Alpha(u));
}
const CAMS1 = [[48, 1.0, 960, 540], [52, 1.0, 960, 540], [59, 1.03, 960, 548], [67, 1.03, 960, 548], [68.2, 1.05, 965, 560], [73.4, 1.06, 965, 590]];
function camOf(cams, u) {
  if (u <= cams[0][0]) return { s: cams[0][1], fx: cams[0][2], fy: cams[0][3] };
  for (let i = 0; i < cams.length - 1; i++) {
    const [a, as, ax, ay] = cams[i], [b, bs, bx, by] = cams[i + 1];
    if (u <= b) { const e = E.inOutCubic(prog(u, a, b)); return { s: logz(as, bs, e), fx: lerp(ax, bx, e), fy: lerp(ay, by, e) }; }
  }
  const l = cams[cams.length - 1]; return { s: l[1], fx: l[2], fy: l[3] };
}
function kickAt(u, beats) { let k = 0; for (const b of beats) if (u >= b) k = Math.max(k, Math.exp(-(u - b) * P() * 10)); return k; }
function cam1(u) {
  const c = camOf(CAMS1, u);
  const lean = clamp(prog(u, 67.4, 68.4)) * (1 - prog(u, 73.0, 73.6));
  if (lean > 0) { const p = pathAt(PATH1, u - 0.6); c.fx += lean * 0.22 * (p.x - 960); c.fy += lean * 0.14 * (p.y - 560); }
  c.s *= 1 + 0.012 * kickAt(u, [52, 54, 56, 58, 60, 61.2, 62.4, 64]);
  return c;
}
function withCam(ctx, { s, fx, fy }, fn, { alpha = 1, blur = 0, dy = 0 } = {}) {
  ctx.save(); ctx.globalAlpha *= alpha;
  if (blur > 0.3) ctx.filter = `blur(${blur.toFixed(1)}px)`;
  ctx.translate(W / 2, H / 2 + dy); ctx.scale(s, s); ctx.translate(-fx, -fy);
  fn(ctx);
  ctx.restore();
}

// ------------------------------------------------------------------ the warm desktop (sunset)
// the dock with hover magnification (icons grow near the pointer, neighbours make room)
function dockGeom(u) {
  const a = ptr2Alpha(u);
  const p = pathAt(PATH2, u);
  const ox = DOCKPOS.cx - IM.dock.width / 2;
  const px = p.x - ox, near = a * clamp(1 - Math.max(0, Math.abs(p.y - DOCKPOS.cy) - 30) / 60);
  const sc = S.slots.map((x) => 1 + 0.55 * near * Math.exp(-(((px - x) / 52) ** 2)));
  const grow = sc.map((s) => (s - 1) * 50);
  const total = grow.reduce((a, b) => a + b, 0);
  let acc = -total / 2;
  const xs = S.slots.map((x, i) => { const v = x + acc + grow[i] / 2; acc += grow[i]; return v; });
  return { sc, xs, total };
}
function drawDock(ctx, u, reveal) {
  if (reveal <= 0.001) return;
  const d = IM.dock, g = dockGeom(u);
  const ox = DOCKPOS.cx - d.width / 2, oy = DOCKPOS.cy - d.height / 2 + (1 - reveal) * 110;
  ctx.save();
  ctx.save(); ctx.filter = 'blur(20px)'; ctx.fillStyle = 'rgba(0,0,0,0.5)';
  rrect(ctx, ox + 30 - g.total / 2, oy + 24, 316 + g.total, 52, 26); ctx.fill(); ctx.restore();
  // pill: caps + a stretched middle, so it widens with the magnified icons
  const cap = 40, ext = g.total / 2;
  ctx.drawImage(S.dockEmpty, 0, 0, cap, d.height, ox - ext, oy, cap, d.height);
  ctx.drawImage(S.dockEmpty, cap, 0, d.width - 2 * cap, d.height, ox - ext + cap, oy, d.width - 2 * cap + g.total, d.height);
  ctx.drawImage(S.dockEmpty, d.width - cap, 0, cap, d.height, ox + d.width - cap + ext, oy, cap, d.height);
  S.icons.forEach((ic, i) => {
    const s = g.sc[i], w = ic.width * s, h = ic.height * s, ax = ox + g.xs[i], ay = oy + 72;
    ctx.drawImage(ic, ax - w / 2, ay - 72 * s, w, h);
  });
  ctx.restore();
}
// [beat, bar shown] the bar and dock step aside for the full-screen app and come back
const FS = { in: 78.6, out: 82.4 };
function warmWorld(ctx, u, { dockReveal = 0 } = {}) {
  ctx.drawImage(S.sunset, 0, 0);
  // the full-screen app: grows from the Steam icon to the whole screen
  const g1 = E.inOutCubic(prog(u, FS.in, FS.in + 0.7)), g0 = E.inOutCubic(prog(u, FS.out, FS.out + 0.7));
  const f = g1 * (1 - g0);
  if (f > 0.001) {
    const sx = DOCKPOS.cx - IM.dock.width / 2 + S.slots[5], sy = DOCKPOS.cy - 4;
    const x = lerp(sx - 24, 0, f), y = lerp(sy - 24, 0, f), w = lerp(48, W, f), h = lerp(48, H, f);
    ctx.save(); ctx.globalAlpha = clamp(f * 3);
    rrect(ctx, x, y, w, h, lerp(14, 0, f));
    const gr = ctx.createRadialGradient(x + w / 2, y + h * 0.45, 0, x + w / 2, y + h / 2, Math.max(w, h) * 0.7);
    gr.addColorStop(0, '#1a2430'); gr.addColorStop(1, '#05070a');
    ctx.fillStyle = gr; ctx.fill();
    ctx.restore();
  }
  // bar and dock step aside (drawn over the app, so the move is seen), and come back
  const gone = E.inOutCubic(prog(u, FS.in + 0.5, FS.in + 1.3)) * (1 - E.inOutCubic(prog(u, FS.out - 0.4, FS.out + 0.3)));
  drawDock(ctx, u, dockReveal * (1 - gone));
  ctx.drawImage(IM.dockBar, 8, 8 - gone * 70);
  drawPointer(ctx, pathAt(PATH2, u), ptr2Alpha(u), bump(u, 78.2, 0.25));
}
const CAMS2 = [[74.3, 1.0, 960, 540], [75.4, 2.3, 980, 845], [77.0, 2.3, 1020, 845], [78.3, 2.3, 1060, 845], [79.0, 1.0, 960, 540], [83, 1.0, 960, 540], [86, 1.025, 960, 540], [88.6, 1.0, 960, 540]];

// ------------------------------------------------------------------ part 1: type only (u < 48)
function scenePart1(ctx, u) {
  field(ctx, u, 'cold');
  const X = 200;
  // a slow push on the whole type layer
  ctx.save(); M.zoomAbout(ctx, 1 + 0.0025 * u, W * 0.4, H * 0.5);

  // 1: "Ever wanted to switch to / Linux? / but stayed, because of your games?"
  if (u < 12) {
    const out = E.inCubic(prog(u, 10.9, 11.8));
    ctx.save(); ctx.globalAlpha = 1 - out; ctx.translate(0, -out * 90);
    if (out > 0) ctx.filter = `blur(${(out * 14).toFixed(1)}px)`;
    words(ctx, u, 'Ever wanted to switch to', X + 8, 360, 58, 500, UI, VO.ever, { color: C.mid });
    if (u < VO.linux) {
      const ws = 'Ever wanted to switch to'.split(' ');
      const n = ws.filter((_, i) => u >= VO.ever + i * 0.22 + 0.15).length;
      ctx.save(); ctx.font = font(58, 500, UI);
      const cx = X + 8 + (n ? ctx.measureText(ws.slice(0, n).join(' ') + ' ').width : 0);
      ctx.restore();
      const on = Math.floor(Math.max(0, u) * 2) % 2 === 0 || (u > VO.ever && u < VO.ever + 1.4);
      ctx.save(); ctx.globalAlpha = clamp(prog(u, -0.4, 0.2)) * (on ? 1 : 0);
      ctx.fillStyle = C.mint; ctx.fillRect(cx, 312, 28, 58); ctx.restore();
    }
    const k = springU(u, VO.linux, SPRING.snappy);
    if (k > 0) {
      ctx.save(); M.zoomAbout(ctx, lerp(1.25, 1, clamp(k)), X + 300, 560);
      flareText(ctx, 'Linux?', X, 610, 270, 720, DISPLAY, [...'Linux?'].map((_, i) => VO.linux + i * 0.07), { u, track: -6, rise: 40, flare: '#cfe0ff' });
      ctx.restore();
    }
    words(ctx, u, 'but stayed, because of', X + 8, 760, 58, 500, UI, VO.stayed, { color: C.mid });
    ctx.save(); ctx.font = font(58, 500, UI); const w0 = ctx.measureText('but stayed, because of ').width; ctx.restore();
    words(ctx, u, 'your games?', X + 8 + w0, 760, 58, 700, UI, VO.games, { color: C.white, step: 0.3 });
    ctx.restore();
  }

  // 2: "Riced desktops. Tiling. Workspaces. And then… ANTI-CHEAT says no."
  if (u >= 11.6 && u < 24.4) {
    const fall = (i) => E.inCubic(prog(u, VO.no + 0.1 + i * 0.08, VO.no + 1.1 + i * 0.08));
    const lines = [['Riced desktops.', VO.riced, '#7f8a86'], ['Tiling.', VO.tiling, '#aab4af'], ['Workspaces.', VO.workspaces, C.white]];
    const dimmed = E.inOutCubic(prog(u, VO.anticheat - 0.3, VO.anticheat + 0.4));
    lines.forEach(([s, u0, col], i) => {
      const k = E.outCubic(prog(u, u0, u0 + 0.8));
      if (k <= 0) return;
      const f = fall(i);
      ctx.save(); ctx.globalAlpha = k * (1 - 0.88 * dimmed) * (1 - f);
      const z = lerp(1.35, 1, k);
      ctx.translate(X, 330 + i * 150 + f * 260); ctx.scale(z, z); ctx.rotate(f * (i % 2 ? 0.12 : -0.1));
      const bl = (1 - k) * 18 + dimmed * 6; if (bl > 0.3) ctx.filter = `blur(${bl.toFixed(1)}px)`;
      text(ctx, s, 0, 0, font(124, 700, DISPLAY), col, 'left', -3);
      ctx.restore();
    });
    {
      const f = fall(3);
      ctx.save(); ctx.globalAlpha = (1 - 0.88 * dimmed) * (1 - f); ctx.translate(0, f * 240);
      words(ctx, u, 'And then…', X + 8, 790, 58, 500, UI, VO.andThen, { color: C.mid });
      ctx.restore();
    }
    // ANTI-CHEAT slams in centre-right, the strike lands on "no"
    const k = springU(u, VO.anticheat, SPRING.snappy);
    if (k > 0) {
      const out = E.inCubic(prog(u, 23.4, 24.3));
      ctx.save(); ctx.globalAlpha = clamp(k * 2) * (1 - out);
      const cx = W / 2 - out * 300, cy = 600;
      ctx.translate(cx, cy); ctx.scale(lerp(1.5, 1, clamp(k)), lerp(1.5, 1, clamp(k)));
      M.shake(ctx, u, VO.no, 10, 5);
      ctx.font = font(196, 760, DISPLAY);
      const tw = ctx.measureText('ANTI-CHEAT').width;
      ctx.shadowColor = 'rgba(0,0,0,0.6)'; ctx.shadowBlur = 40;
      text(ctx, 'ANTI-CHEAT', -tw / 2, 0, font(196, 760, DISPLAY), C.white);
      ctx.shadowBlur = 0;
      const st = E.outCubic(prog(u, VO.no, VO.no + 0.35));
      if (st > 0) {
        ctx.fillStyle = C.red; ctx.save(); ctx.rotate(-0.04);
        ctx.fillRect(-tw / 2 - 30, -78, (tw + 60) * st, 26); ctx.restore();
      }
      ctx.restore();
      ctx.save(); ctx.globalAlpha = 1 - out;
      words(ctx, u, 'says no.', cx + 220, cy + 120, 64, 700, UI, VO.no + 0.1, { color: C.red, flare: '239,91,79' });
      ctx.restore();
    }
  }

  // 3: "So what if you didn't have to choose? Keep Windows. Keep every game."
  if (u >= 23.8 && u < 36.4) {
    const out = E.inCubic(prog(u, 34.8, 35.9));
    ctx.save(); ctx.globalAlpha = 1 - out; ctx.translate(0, -out * 80);
    if (out > 0) ctx.filter = `blur(${(out * 16).toFixed(1)}px)`;
    words(ctx, u, "So what if you didn't have to choose?", X + 8, 380, 60, 520, UI, VO.choose, { color: C.mid, step: 0.26 });
    const kw = springU(u, VO.keepWin, SPRING.gentle);
    if (kw > 0) flareText(ctx, 'Keep Windows.', X, 590, 168, 720, DISPLAY, [...'Keep Windows.'].map((_, i) => VO.keepWin + i * 0.045), { u, track: -4, rise: 30, flare: '#dfe8e3' });
    if (u > VO.keepGame) {
      const w = flareText(ctx, 'Keep every ', X, 780, 168, 720, DISPLAY, [...'Keep every '].map((_, i) => VO.keepGame + i * 0.045), { u, track: -4, rise: 30, flare: '#dfe8e3' });
      flareText(ctx, 'game.', X + w, 780, 168, 720, DISPLAY, [...'game.'].map((_, i) => VO.keepGame + 0.55 + i * 0.06), { u, track: -4, rise: 30, color: C.sage });
    }
    ctx.restore();
  }

  ctx.restore();
}

// the desktop that bleeds through part 1's last line, then snaps sharp on the drop
function desktopReveal(ctx, u) {
  const a = E.inOutCubic(prog(u, 35.4, 40));
  if (a <= 0) return;
  const build = prog(u, 36, 48);
  const s = logz(1.32, 1.1, E.inOutCubic(build));
  const blur = lerp(42, 14, E.inOutCubic(build));
  withCam(ctx, { s, fx: 960, fy: 540 }, (c) => { c.drawImage(S.peaks, 0, 0); c.drawImage(IM.bar1, 8, 8); }, { alpha: a * lerp(0.35, 0.6, build), blur });
  // a light leak (sage into warm) creeping in from the right edge
}
function lightLeak(ctx, u) {
  const a = E.inOutCubic(prog(u, 25.5, 31)) * (1 - E.inOutCubic(prog(u, 46.5, 48)));
  if (a <= 0) return;
  ctx.save(); ctx.globalCompositeOperation = 'lighter';
  const x = W * lerp(1.25, 0.95, E.inOutCubic(prog(u, 25.5, 47))) + 40 * noise1(u * 0.2, 5);
  const g = ctx.createRadialGradient(x, H * 0.35, 0, x, H * 0.35, W * 0.55);
  g.addColorStop(0, `rgba(179,194,183,${0.32 * a})`); g.addColorStop(0.5, `rgba(120,150,130,${0.12 * a})`); g.addColorStop(1, 'rgba(0,0,0,0)');
  ctx.fillStyle = g; ctx.fillRect(0, 0, W, H);
  ctx.restore();
}

// ------------------------------------------------------------------ the drop + sage desktop (48..74)
function sceneSage(ctx, u) {
  field(ctx, u, 'sage');
  const snap = E.outCubic(prog(u, VO.dynamio, VO.dynamio + 0.9));
  let c = cam1(u);
  if (snap < 1) c = { ...c, s: c.s * logz(1.1, 1, snap) };
  // the whip down to the dock: this world slides up, the warm one rises behind it
  const whip = E.inOutCubic(prog(u, 73.5, 74.3));
  withCam(ctx, c, (k) => sageWorld(k, u), { blur: 14 * (1 - snap), dy: -whip * H });
  if (whip > 0) withCam(ctx, { s: 1, fx: 960, fy: 540 }, (k) => warmWorld(k, u, { dockReveal: springU(u, 73.9, SPRING.gentle) }), { dy: (1 - whip) * H });

  // the wordmark on the drop
  const wk = prog(u, VO.dynamio - 0.05, VO.dynamio + 0.2), wout = E.inCubic(prog(u, 50.6, 51.6));
  if (wk > 0 && wout < 1) {
    ctx.save(); ctx.globalAlpha = 0.45 * (1 - wout); ctx.fillStyle = '#050807'; ctx.fillRect(0, 0, W, H); ctx.restore();
    ctx.save(); ctx.globalAlpha = 1 - wout; ctx.translate(0, -wout * 60);
    M.zoomAbout(ctx, lerp(1.08, 1, E.outCubic(prog(u, VO.dynamio, VO.dynamio + 1.2))) * (1 + 0.004 * (u - 48)), W / 2, H / 2);
    flareText(ctx, 'Dynamio', W / 2, H / 2 + 80, 250, 720, DISPLAY, [...'Dynamio'].map((_, i) => VO.dynamio - 0.05 + i * 0.05), { align: 'center', u, track: -6, rise: 26 });
    ctx.restore();
  }
  keycaps(ctx, u, ['Win', 'Shift', '←'], 57.0, 58, 59.4);
  keycaps(ctx, u, ['Win', '2'], 59.0, 60, 61.4);
  keycaps(ctx, u, ['Win', '1'], 63.0, 64, 65.4);
  caption(ctx, u, 'Hyprland-style tiling.', VO.tiles + 0.3, 54.8);
  caption(ctx, u, 'Every window snaps into place.', VO.snaps, 59.2);
  caption(ctx, u, 'Win + 1…9: a new workspace, just like Linux.', VO.ws + 0.4, 66.8);
  caption(ctx, u, 'Focus follows your mouse.', VO.focus + 0.2, 70.7);
  caption(ctx, u, 'No clicking.', VO.noClick, 73.2);
}

// ------------------------------------------------------------------ warm desktop: dock, full screen, palette (74..90)
function sceneWarm(ctx, u) {
  field(ctx, u, 'warm');
  const c = camOf(CAMS2, u);
  c.s *= 1 + 0.012 * kickAt(u, [FS.in + 0.4, 84, 86]);
  const dockReveal = springU(u, 73.9, SPRING.gentle) * (u < FS.out ? 1 : 1 - E.inOutCubic(prog(u, FS.out + 0.8, FS.out + 1.4)));
  // palette flips: sunset/warm -> peaks/sage (84) -> sunset/warm (86); the wallpaper wipes, then the bar recolours
  const w1 = E.inOutCubic(prog(u, 84, 84 + 0.68 / P())), w2 = E.inOutCubic(prog(u, 86, 86 + 0.68 / P()));
  const b1 = E.inOutCubic(prog(u, 84.9, 85.7)), b2 = E.inOutCubic(prog(u, 86.9, 87.7));
  if (u < 84) {
    withCam(ctx, c, (k) => warmWorld(k, u, { dockReveal }));
  } else {
    // build each state as wallpaper + bar, then wipe between them
    const A = S.buf.getContext('2d'), B = S.buf2.getContext('2d');
    const first = u < 86;
    const e = first ? w1 : w2;
    const from = first ? S.sunset : S.peaks, to = first ? S.peaks : S.sunset, accent = first ? 'rgb(190,215,200)' : 'rgb(255,190,140)';
    wipe(A, from, to, e, accent);
    const bk = first ? b1 : b2;
    const barFrom = first ? IM.dockBar : IM.bar1, barTo = first ? IM.bar1 : IM.dockBar;
    withCam(ctx, c, (k) => {
      k.drawImage(S.buf, 0, 0);
      k.save(); k.globalAlpha = 1 - bk; k.drawImage(barFrom, 8, 8); k.globalAlpha = bk; k.drawImage(barTo, 8, 8); k.restore();
    });
  }
  // into the dashboard: the camera pushes up to the bar
  caption(ctx, u, 'A dock that moves like water,', VO.dock, 78.2, { y: 150 });
  caption(ctx, u, 'and a bar that gets out of the way when you game.', VO.game, 83.2, { y: 150 });
  caption(ctx, u, 'Every colour, pulled straight from your wallpaper.', VO.colour, 89.2);
}

// ------------------------------------------------------------------ Dynamio's wallpaper wipe (wipe.rs)
function wipeGeom(e) {
  const depth = Math.round(H * 0.055), mid = H / 2;
  const sm = (a, b, x) => { const t = clamp((x - a) / (b - a)); return t * t * (3 - 2 * t); };
  return { top: -depth + (mid + depth) * e, bottom: H + depth - (mid + depth) * e, depth, phase: 0.3 * e, glow: Math.min(1, e * 6) * (1 - sm(0.82, 1, e)) };
}
function toothPath(ctx, g, top) {
  const period = 2 * g.depth, off = (-g.phase * period) % period;
  ctx.moveTo(-period * 2, top ? -10 : H + 10);
  for (let x = off - period * 2; x <= W + period * 2; x += period / 2) {
    const tip = Math.round((x - off) / (period / 2)) % 2 !== 0;
    ctx.lineTo(x, top ? g.top + (tip ? g.depth : 0) : g.bottom - (tip ? g.depth : 0));
  }
  ctx.lineTo(W + period * 2, top ? -10 : H + 10); ctx.closePath();
}
function edgeLine(ctx, g, top) {
  const period = 2 * g.depth, off = (-g.phase * period) % period;
  ctx.beginPath();
  for (let x = off - period * 2, i = 0; x <= W + period * 2; x += period / 2, i++) {
    const tip = Math.round((x - off) / (period / 2)) % 2 !== 0;
    const y = top ? g.top + (tip ? g.depth : 0) : g.bottom - (tip ? g.depth : 0);
    if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
  }
}
function wipe(ctx, from, to, e, accent) {
  ctx.drawImage(from, 0, 0, W, H);
  if (e <= 0) return;
  if (e >= 1) { ctx.drawImage(to, 0, 0, W, H); return; }
  const g = wipeGeom(e);
  ctx.save(); ctx.beginPath(); toothPath(ctx, g, true); toothPath(ctx, g, false); ctx.clip();
  ctx.drawImage(to, 0, 0, W, H); ctx.restore();
  if (g.glow > 0) {
    ctx.save(); ctx.globalCompositeOperation = 'lighter'; ctx.lineJoin = 'miter';
    for (const top of [true, false]) {
      edgeLine(ctx, g, top);
      ctx.strokeStyle = accent; ctx.globalAlpha = 0.35 * g.glow; ctx.lineWidth = 26; ctx.filter = 'blur(12px)'; ctx.stroke();
      ctx.filter = 'none'; ctx.globalAlpha = 0.95 * g.glow; ctx.lineWidth = 3.2; ctx.stroke();
    }
    ctx.restore();
  }
}

// ------------------------------------------------------------------ dashboard (90..98)
const PAGES = [['launcher', 89.9], ['media', 93], ['system', 95]];
const DSCALE = 1.42;
function sceneDash(ctx, u) {
  field(ctx, u, 'warm');
  // the desktop behind, pushed back and dimmed
  const back = E.inOutCubic(prog(u, 88.6, 90.6));
  const leave = E.inOutCubic(prog(u, 97.4, 98.4));
  ctx.save(); ctx.globalAlpha = 1 - leave;
  withCam(ctx, { s: logz(1.0, 1.1, back), fx: 960, fy: lerp(540, 480, back) }, (k) => { k.drawImage(S.sunset, 0, 0); }, { blur: 12 * back });
  ctx.fillStyle = `rgba(8,5,4,${0.45 * back})`; ctx.fillRect(0, 0, W, H);
  // bar: the capture that matches the page on screen
  let page = 0; for (let i = 0; i < PAGES.length; i++) if (u >= PAGES[i][1] + 0.3) page = i;
  const bars = [IM.launcherBar, IM.mediaBar, IM.systemBar];
  ctx.drawImage(u < 90 ? IM.dockBar : bars[page], 8, 8 - leave * 70);
  // the drawer unfolds from the bar, then whips page to page (both on screen)
  const open = springU(u, 90.0, SPRING.gentle) * (1 - E.inCubic(prog(u, 97.3, 98.1)));
  if (open > 0.001) {
    const dw = 620 * DSCALE, dh = 520 * DSCALE, cx = W / 2, top = 120;
    let off = 0;
    for (let i = 1; i < PAGES.length; i++) off += E.inOutCubic(prog(u, PAGES[i][1], PAGES[i][1] + 0.9));
    ctx.save();
    // unfold: a clip that grows down from the bar
    const hh = dh * clamp(open);
    rrect(ctx, cx - dw / 2 - 2000, top - 20, dw + 4000, hh + 60, 0); ctx.clip();
    PAGES.forEach(([n], i) => {
      const x = cx + (i - off) * (dw + 90);
      if (x < -dw || x > W + dw) return;
      ctx.save(); ctx.translate(x, top + (1 - clamp(open)) * -40);
      ctx.shadowColor = 'rgba(0,0,0,0.55)'; ctx.shadowBlur = 50; ctx.shadowOffsetY = 18;
      ctx.drawImage(IM[n], -dw / 2, 0, dw, dh);
      ctx.restore();
    });
    ctx.restore();
  }
  ctx.restore();
  keycaps(ctx, u, ['Win'], 89.0, 90, 91.2, { lit: C.peach });
  caption(ctx, u, 'Launcher, media, system stats: one tap of Win.', VO.dash, 97.2, { flare: '255,200,160', tint: C.peach });
}

// ------------------------------------------------------------------ bar styles + open source (98..104)
function sceneBars(ctx, u) {
  field(ctx, u, 'warm');
  const names = [['Floating', IM.floating, 98.2], ['Islands', IM.islands, 99.2], ['Edge', IM.edge, 100.2]];
  const out = E.inOutCubic(prog(u, 103.3, 104.2));
  const s = 1.5 * (1 + 0.006 * (u - 98));
  names.forEach(([label, img, u0], i) => {
    const k = springU(u, u0, SPRING.bouncy);
    const y = lerp(H / 2, 300 + i * 200, clamp(k)) - out * (300 - i * 40);
    const a = clamp(prog(u, 97.8, 98.4)) * (1 - out);
    ctx.save(); ctx.globalAlpha = a;
    ctx.translate(W / 2, y); ctx.scale(s, s);
    ctx.shadowColor = 'rgba(0,0,0,0.55)'; ctx.shadowBlur = 40; ctx.shadowOffsetY = 14;
    ctx.drawImage(img, -img.width / 2, -img.height / 2);
    ctx.restore();
    const lk = E.outCubic(prog(u, u0 + 0.2, u0 + 0.9));
    if (lk > 0) {
      ctx.save(); ctx.globalAlpha = lk * (1 - out);
      text(ctx, label, 160, y - 52 + (1 - lk) * 12, font(40, 620, UI), C.peach);
      ctx.restore();
    }
  });
  caption(ctx, u, 'Open source. Completely free.', VO.oss + 0.2, 103.2, { flare: '255,200,160', tint: C.peach });
}

// ------------------------------------------------------------------ end card (104..)
function sceneEnd(ctx, u) {
  field(ctx, u, 'sage', 1);
  const inA = E.outCubic(prog(u, 103.8, 104.5));
  const punch = Math.exp(-Math.max(0, u - 112) * P() * 7) * (u >= 112 ? 1 : 0);
  ctx.save(); ctx.globalAlpha = inA;
  M.zoomAbout(ctx, (1 + 0.03 * punch) * (1 + 0.003 * (u - 104)), W / 2, H / 2);
  const bk = springU(u, 104.3, SPRING.gentle);
  ctx.save(); ctx.globalAlpha *= clamp(bk);
  ctx.translate(W / 2, H * 0.22 - (1 - bk) * 30); ctx.scale(0.62, 0.62);
  ctx.shadowColor = 'rgba(0,0,0,0.55)'; ctx.shadowBlur = 50; ctx.shadowOffsetY = 16;
  ctx.drawImage(IM.bar1, -IM.bar1.width / 2, -IM.bar1.height / 2);
  ctx.restore();
  const k = springU(u, VO.sign, SPRING.gentle);
  ctx.save(); M.zoomAbout(ctx, lerp(1.06, 1, clamp(k)), W / 2, H * 0.5);
  flareText(ctx, 'Dynamio', W / 2, H * 0.5, 230, 720, DISPLAY, [...'Dynamio'].map((_, i) => VO.sign + i * 0.09), { align: 'center', u, track: -5, rise: 30 });
  ctx.restore();
  words(ctx, u, 'The Linux look, without leaving your games behind.', W / 2, H * 0.5 + 110, 52, 540, UI, VO.tag, { align: 'center', step: 0.24 });
  words(ctx, u, 'Free on GitHub · github.com/micro9854/Dynamio', W / 2, H * 0.5 + 210, 46, 620, UI, 109, { align: 'center', step: 0.28, color: C.sage });
  ctx.restore();
}

// ------------------------------------------------------------------ post: glitch, flash, grain, vignette
function post(ctx, u) {
  // a short slice glitch on "says no" (after the motion blur, or the average erases it)
  const gl = u >= VO.no && u < VO.no + 0.55 ? 1 - prog(u, VO.no, VO.no + 0.55) : 0;
  if (gl > 0) {
    const frame = Math.floor(u * 60);
    const src = S.buf.getContext('2d'); src.clearRect(0, 0, W, H); src.drawImage(ctx.canvas, 0, 0);
    for (let i = 0; i < 9; i++) {
      const y = Math.floor(hash01(frame * 17 + i, 3) * H), h = 10 + Math.floor(hash01(frame * 17 + i, 5) * 70);
      const dx = (hash01(frame * 17 + i, 7) - 0.5) * 160 * gl;
      ctx.drawImage(S.buf, 0, y, W, h, dx, y, W, h);
    }
    ctx.save(); ctx.globalCompositeOperation = 'lighter'; ctx.globalAlpha = 0.35 * gl;
    ctx.drawImage(S.buf, 8 * gl, 0); ctx.restore();
  }
  // the one full flash: the drop
  const fl = u >= VO.dynamio ? Math.exp(-(u - VO.dynamio) * P() * 9) : 0;
  if (fl > 0.01) { ctx.save(); ctx.globalAlpha = 0.85 * fl; ctx.fillStyle = '#eef6f1'; ctx.fillRect(0, 0, W, H); ctx.restore(); }
  const v = ctx.createRadialGradient(W / 2, H / 2, H * 0.45, W / 2, H / 2, H * 1.05);
  v.addColorStop(0, 'rgba(0,0,0,0)'); v.addColorStop(1, 'rgba(0,0,0,0.4)');
  ctx.fillStyle = v; ctx.fillRect(0, 0, W, H);
  const frame = Math.floor(u * 40);
  ctx.save(); ctx.globalAlpha = u < 48 ? 0.08 : 0.05; ctx.globalCompositeOperation = 'overlay';
  ctx.drawImage(S.grain, -Math.floor(hash01(frame + 9999, 3) * 256), -Math.floor(hash01(frame + 9999, 7) * 256));
  ctx.restore();
}

// ------------------------------------------------------------------ hits (beats; sfx.mjs voices them)
const HITS = [
  [0.6, 'open', 'swell', { len: 1.4 }],
  [VO.linux, 'Linux?', 'thud', { pitch: 70, to: 45 }],
  [VO.games, 'your games', 'tick'],
  [VO.riced, 'riced', 'tick'], [VO.tiling, 'tiling', 'tick'], [VO.workspaces, 'workspaces', 'tick'],
  [VO.anticheat, 'ANTI-CHEAT', 'thud'],
  [VO.no, 'says no', 'impact'],
  [VO.keepWin, 'Keep Windows', 'pop', { pitch: 'A5' }],
  [VO.keepGame + 0.55, 'Keep every game', 'pop', { pitch: 'C#6' }],
  [VO.dynamio, 'into the drop', 'riser', { len: 2.4 }],
  [VO.dynamio, 'the drop', 'impact'],
  [VO.dynamio, 'Dynamio', 'bell', { pitch: 'E6' }],
  [52, 'Notepad pops', 'blip', { pitch: 'A5' }],
  [54, 'Calculator joins', 'whoosh', { len: 0.35, from: 2600, to: 700, pan: 0.3 }],
  [54, 'Calculator pops', 'blip', { pitch: 'C#6' }],
  [56, 'Paint joins', 'whoosh', { len: 0.35, from: 2600, to: 700, pan: 0.3 }],
  [56, 'Paint pops', 'blip', { pitch: 'E6' }],
  [58, 'Win+Shift+Left', 'click'],
  [58, 'swap', 'whoosh', { len: 0.35, from: 900, to: 2600, pan: -0.2 }],
  [60, 'Win+2', 'click'],
  [60, 'slide left', 'whoosh', { len: 0.36, from: 3000, to: 600, pan: -0.4 }],
  [61.2, 'Notepad on desktop 2', 'blip', { pitch: 'A5' }],
  [62.4, 'Calculator on desktop 2', 'blip', { pitch: 'C#6' }],
  [64, 'Win+1', 'click'],
  [64, 'slide right', 'whoosh', { len: 0.36, from: 600, to: 3000, pan: 0.4 }],
  [68.0, 'focus Calculator', 'tick', { gain: 0.7 }],
  [69.6, 'focus Notepad', 'tick', { gain: 0.7 }],
  [71.2, 'focus Paint', 'tick', { gain: 0.7 }],
  [74.0, 'whip down to the dock', 'whoosh', { len: 0.45, from: 2400, to: 500 }],
  [74.2, 'dock rises', 'pop', { pitch: 'D5' }],
  [75.4, 'hover', 'tick', { gain: 0.5 }], [76.2, 'hover', 'tick', { gain: 0.5 }], [77.0, 'hover', 'tick', { gain: 0.5 }],
  [78.2, 'click Steam', 'click'],
  [FS.in + 0.4, 'full screen', 'sub', { len: 0.6 }],
  [FS.out + 0.3, 'back', 'whoosh', { len: 0.4, from: 600, to: 2200 }],
  [84, 'palette: sage', 'pop', { pitch: 'D6' }],
  [86, 'palette: warm', 'pop', { pitch: 'F#6' }],
  [88.6, 'push to the bar', 'pop', { pitch: 'A6' }],
  [90, 'Win', 'click'],
  [90, 'dashboard unfolds', 'whoosh', { len: 0.4, from: 700, to: 2400 }],
  [93, 'to Media', 'whoosh', { len: 0.4, from: 2600, to: 700, pan: -0.3 }],
  [95, 'to System', 'whoosh', { len: 0.4, from: 2600, to: 700, pan: -0.3 }],
  [98.2, 'Floating', 'pop', { pitch: 'A5' }], [99.2, 'Islands', 'pop', { pitch: 'C#6' }], [100.2, 'Edge', 'pop', { pitch: 'E6' }],
  [VO.sign, 'end card', 'impact'],
  [VO.sign + 0.6, 'Dynamio', 'bell', { pitch: 'A6' }],
  [112, 'final hit', 'impact'],
];

M.film({
  fonts: [font(100, 700, DISPLAY), font(40, 500, UI)],
  images: {
    bar1: 'assets/snaps/d1-bar.png', bar2: 'assets/snaps/d2-bar.png', dockBar: 'assets/snaps/dock-bar.png', dock: 'assets/snaps/dock-dock.png',
    launcherBar: 'assets/snaps/launcher0-bar.png', mediaBar: 'assets/snaps/media-bar.png', systemBar: 'assets/snaps/system-bar.png',
    launcher: 'assets/snaps/launcher0-drawer.png', media: 'assets/snaps/media-drawer.png', system: 'assets/snaps/system-drawer.png',
    floating: 'assets/snaps/floating-bar.png', islands: 'assets/snaps/islands-bar.png', edge: 'assets/snaps/edge-bar.png',
    peaks: 'assets/walls/peaks.jpg', sunset: 'assets/walls/sunset.jpg',
    notepad_full: 'assets/win/notepad-full.png', notepad_half: 'assets/win/notepad-half.png', notepad_quarter: 'assets/win/notepad-quarter.png',
    calc_full: 'assets/win/calc-full.png', calc_half: 'assets/win/calc-half.png', calc_quarter: 'assets/win/calc-quarter.png',
    paint_full: 'assets/win/paint-full.png', paint_half: 'assets/win/paint-half.png', paint_quarter: 'assets/win/paint-quarter.png',
  },
  hits: HITS,
  samples: (t) => {
    const u = M.U(t);
    const near = (a, b) => u > a && u < b;
    if (SWITCH.some(([b]) => near(b - 0.1, secs(b, SLIDE) + 0.1)) || near(73.4, 74.5) || PAGES.some(([, b]) => near(b - 0.1, b + 1.0))) return 32;
    if (near(47.9, 49.2) || near(FS.in, FS.in + 1.6) || near(FS.out, FS.out + 1.6) || near(VO.no - 0.1, VO.no + 1.4)) return 20;
    return 8;
  },
  init(ctx, IMG) { prepare(IMG); },
  draw(ctx, u) {
    if (u < VO.dynamio) { scenePart1(ctx, u); desktopReveal(ctx, u); lightLeak(ctx, u); scenePart1Top(ctx, u); }
    else if (u < 74.3) sceneSage(ctx, u);
    else if (u < 88.6) sceneWarm(ctx, u);
    else if (u < 98) sceneDash(ctx, u);
    else if (u < 104) sceneBars(ctx, u);
    else sceneEnd(ctx, u);
  },
  post(ctx, u) { post(ctx, u); },
});

// part 1 draws its type above the desktop reveal: redraw the type layer on top once the desktop shows
function scenePart1Top(ctx, u) {
  if (u < 35.4) return;
  // the type of section 4 again, over the blurred desktop (the field underneath is covered by it)
  ctx.save();
  M.zoomAbout(ctx, 1 + 0.0025 * u, W * 0.4, H * 0.5);
  const X = 200;
  const out = E.inCubic(prog(u, 44.4, 45.6));
  ctx.save(); ctx.globalAlpha = 1 - out; ctx.translate(0, -out * 70);
  if (out > 0) ctx.filter = `blur(${(out * 16).toFixed(1)}px)`;
  words(ctx, u, 'And finally get', X + 8, 420, 60, 520, UI, VO.finally, { color: C.mint });
  flareText(ctx, 'the desktop you', X, 600, 150, 720, DISPLAY, [...'the desktop you'].map((_, i) => VO.wanted + i * 0.04), { u, track: -4, rise: 28 });
  flareText(ctx, 'actually wanted.', X, 760, 150, 720, DISPLAY, [...'actually wanted.'].map((_, i) => VO.wanted + 1.1 + i * 0.04), { u, track: -4, rise: 28 });
  ctx.restore();
  const k = E.outCubic(prog(u, VO.this, VO.this + 0.6));
  if (k > 0) {
    ctx.save(); ctx.globalAlpha = k; M.zoomAbout(ctx, lerp(0.94, 1.04, prog(u, VO.this, VO.dynamio)), W / 2, H / 2);
    words(ctx, u, 'This… is', W / 2, H / 2 + 24, 78, 600, UI, VO.this, { align: 'center', step: 0.7 });
    ctx.restore();
  }
  ctx.restore();
}
