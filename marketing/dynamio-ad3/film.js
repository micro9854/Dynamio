// Dynamio 0.1.2 ad: a pure function of time. window.seek(t) paints frame t (see lib/motion.js).
// Timing is in beats (u) on the measured grid (135 bpm); docs/shotlist.md is the plan.
// Every window is a real capture (Notepad with Dynamio's own config, Paint, Calculator) taken at
// the sizes the tiler gives it; the bar is a real Dynamio snapshot on desktop 1 and desktop 2.
// Tiles, gaps and the window animation use Dynamio's own numbers (tiling.rs): outer gap 10, inner
// gap 8, the Hyprland curve (0.05, 0.9, 0.1, 1.05) over 260 ms, new windows popping from 88 %.
import * as M from './lib/motion.js';

const { W, H, E, clamp, lerp, prog, springU, SPRING, font, layout, text, rrect, noise1, hash01 } = M;

const C = {
  field: '#0a0f0e', sage: '#b3c2b7', mint: '#d6e6da', deep: '#36443a', white: '#f2f5f2', dim: '#9fb0a6',
  onSage: '#212923',
};
const DISPLAY = 'Display', UI = 'UI';

const P = () => M.GRID.period;
const secs = (b, s) => b + s / P();             // the beat `s` seconds after beat b
const logz = (a, b, p) => a * (b / a) ** p;

// ------------------------------------------------------------------ Hyprland's curve, as tiling.rs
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
const ANIM = 0.26;                                 // seconds

// ------------------------------------------------------------------ tiles (screen px, 1920x1080)
const R = (x, y, w, h) => ({ x, y, w, h });
const FULL = R(10, 66, 1900, 1004);
const L = R(10, 66, 946, 1004), RR = R(964, 66, 946, 1004);
const RT = R(964, 66, 946, 498), RB = R(964, 572, 946, 498);
// after Win+Alt+Right twice (ratio 0.5 -> 0.6): avail 1892 -> 1135 | 757
const L2 = R(10, 66, 1135, 1004), RT2 = R(1153, 66, 757, 498), RB2 = R(1153, 572, 757, 498);

// Each window's tile over time: [beat, rect, {pop}]. Moves run on the Hyprland curve.
const DROP = 46;                                   // Win+drag release
const TRACKS = {
  notepad: { desk: 1, keys: [[8, FULL, true], [12, L], [20, RT], [24, RT2]] },
  calc: { desk: 1, keys: [[12, RR, true], [16, RT], [20, L], [24, L2], [DROP, RB2]] },
  paint: { desk: 1, keys: [[16, RB, true], [24, RB2], [DROP, L2]] },
  notepad2: { desk: 2, img: 'notepad', keys: [[53, FULL, true], [55.5, L]] },
  calc2: { desk: 2, img: 'calc', keys: [[55.5, RR, true]] },
};
const ORDER = ['notepad', 'calc', 'paint', 'notepad2', 'calc2'];

function lerpR(a, b, p) { return R(lerp(a.x, b.x, p), lerp(a.y, b.y, p), lerp(a.w, b.w, p), lerp(a.h, b.h, p)); }
function shift(r, dx, dy) { return R(r.x + dx, r.y + dy, r.w, r.h); }

// ------------------------------------------------------------------ pointer (one path, screen px)
const PATH = [
  [30.4, 720, 900], [31.6, 520, 520], [34.0, 1460, 330], [37.0, 1520, 850], [40.0, 1490, 800],
  [43.0, 1500, 830], [45.6, 560, 600], [DROP, 560, 600], [47.6, 640, 660],
];
const GRAB = { u: 43, x: 1500, y: 830 };
function pointerAt(u) {
  if (u <= PATH[0][0]) return { x: PATH[0][1], y: PATH[0][2] };
  for (let i = 0; i < PATH.length - 1; i++) {
    const [a, ax, ay] = PATH[i], [b, bx, by] = PATH[i + 1];
    if (u <= b) { const e = E.inOutCubic(prog(u, a, b)); return { x: lerp(ax, bx, e), y: lerp(ay, by, e) }; }
  }
  const l = PATH[PATH.length - 1]; return { x: l[1], y: l[2] };
}
const pointerAlpha = (u) => clamp(prog(u, 30.4, 30.9)) * (1 - prog(u, 47.4, 48.0));

function windowRect(name, u) {
  const tr = TRACKS[name], keys = tr.keys;
  if (u < keys[0][0]) return null;
  if (name === 'paint' && u >= GRAB.u && u < DROP) {
    const p = pointerAt(u);
    return { r: shift(RB2, p.x - GRAB.x, p.y - GRAB.y), pop: 1, held: true };
  }
  let i = 0;
  while (i + 1 < keys.length && keys[i + 1][0] <= u) i++;
  const [kb, rect, pop] = keys[i];
  const p = HYPR(prog(u, kb, secs(kb, ANIM)));
  if (i === 0) return { r: rect, pop: pop ? p : 1 };
  let from = keys[i - 1][1];
  if (name === 'paint' && kb === DROP) { const q = pointerAt(DROP); from = shift(RB2, q.x - GRAB.x, q.y - GRAB.y); }
  return { r: lerpR(from, rect, p), pop: 1 };
}

// ------------------------------------------------------------------ virtual desktops
const SWITCH = [[50, 2], [58, 1], [64, 2], [66, 1]];
const SLIDE = 0.36;                                // seconds
// x offset of each desktop's windows (desktop 1 at 0 when shown)
function deskOffset(desk, u) {
  let cur = 1, x1 = 0;
  for (const [b, to] of SWITCH) {
    if (u < b) break;
    const e = E.inOutCubic(prog(u, b, secs(b, SLIDE)));
    // going to 2 slides everything left; back to 1 slides right
    x1 = to === 2 ? -W * e : -W * (1 - e);
    cur = to;
  }
  return desk === 1 ? x1 : x1 + W;
}
function barDesk(u) {
  let d = 1;
  for (const [b, to] of SWITCH) if (u >= secs(b, SLIDE * 0.4)) d = to;
  return d;
}

// ------------------------------------------------------------------ helpers
function field(ctx, u, gather = 0) {
  ctx.fillStyle = C.field; ctx.fillRect(0, 0, W, H);
  const blooms = [
    [0.2, 0.2, 0.55, '70,120,118', 0.55],
    [0.82, 0.82, 0.6, '60,96,90', 0.5],
    [0.72, 0.12, 0.36, '179,194,183', 0.16],
  ];
  ctx.save(); ctx.globalCompositeOperation = 'lighter';
  blooms.forEach(([bx, by, r, rgb, a], i) => {
    const x = lerp(bx + 0.06 * noise1(u * 0.12, 11 + i), 0.5, gather) * W;
    const y = lerp(by + 0.05 * noise1(u * 0.1, 23 + i), 0.55, gather) * H;
    const Rr = lerp(r, 0.42, gather) * W;
    const g = ctx.createRadialGradient(x, y, 0, x, y, Rr);
    g.addColorStop(0, `rgba(${rgb},${a})`); g.addColorStop(0.45, `rgba(${rgb},${a * 0.35})`); g.addColorStop(1, `rgba(${rgb},0)`);
    ctx.fillStyle = g; ctx.fillRect(0, 0, W, H);
  });
  ctx.restore();
}

function flareText(ctx, str, x, y, size, weight, family, starts, { align = 'left', color = C.white, track = 0, u, rise = 18 }) {
  const f = font(size, weight, family);
  const Lt = layout(ctx, str, f, track);
  const x0 = align === 'center' ? x - Lt.width / 2 : x;
  ctx.save(); ctx.font = f; ctx.textAlign = 'center';
  Lt.glyphs.forEach((g, i) => {
    const a = prog(u, starts[i], starts[i] + 0.35);
    if (a <= 0 || g.ch === ' ') return;
    const heat = 1 - E.outCubic(prog(u, starts[i], starts[i] + 1.6));
    const k = E.outCubic(a);
    ctx.globalAlpha = k;
    if (heat > 0.02) { ctx.shadowColor = `rgba(200,235,215,${0.9 * heat})`; ctx.shadowBlur = size * 0.45 * heat; } else ctx.shadowBlur = 0;
    ctx.fillStyle = M.mix(color, C.mint, heat * 0.95);
    ctx.fillText(g.ch, x0 + g.cx, y + (1 - k) * rise);
  });
  ctx.restore();
}

// Caption: per word rising, a mint flare on each word as it lands. `y` is the baseline.
function caption(ctx, u, str, u0, u1, y = H - 92) {
  if (u < u0 || u > u1 + 0.6) return;
  const out = E.inCubic(prog(u, u1, u1 + 0.5));
  const f = font(50, 560, UI);
  const words = str.split(' ');
  ctx.save(); ctx.font = f;
  const widths = words.map((w) => ctx.measureText(w + ' ').width);
  const total = widths.reduce((a, b) => a + b, 0) - ctx.measureText(' ').width;
  let x = W / 2 - total / 2;
  const band = ctx.createLinearGradient(0, y - 190, 0, y + 92);
  band.addColorStop(0, 'rgba(6,10,9,0)'); band.addColorStop(1, `rgba(6,10,9,${0.78 * (1 - out)})`);
  ctx.fillStyle = band; ctx.fillRect(0, y - 190, W, H - (y - 190));
  words.forEach((w, i) => {
    const s = u0 + i * 0.22;
    const k = E.outCubic(prog(u, s, s + 0.7));
    if (k > 0) {
      ctx.globalAlpha = k * (1 - out);
      const heat = 1 - E.outCubic(prog(u, s, s + 1.4));
      ctx.shadowColor = `rgba(200,235,215,${0.8 * heat})`; ctx.shadowBlur = 22 * heat;
      ctx.fillStyle = M.mix(C.white, C.mint, heat * 0.8);
      ctx.textAlign = 'left';
      ctx.fillText(w, x, y + (1 - k) * 22 - out * 14);
    }
    x += widths[i];
  });
  ctx.restore();
}

// Key caps: [labels], shown u0..u1, pressed on `press` (the keys dip and flash sage).
function keycaps(ctx, u, labels, u0, press, u1, { x = 84, y = H - 250 } = {}) {
  if (u < u0 || u > u1 + 0.5) return;
  const out = E.inCubic(prog(u, u1, u1 + 0.45));
  ctx.save();
  ctx.font = font(40, 620, UI);
  // a dark plate under the caps, so they read as an overlay and not as part of an app
  const widths = labels.map((lab) => Math.max(84, ctx.measureText(lab).width + 52));
  const plateW = widths.reduce((a, w) => a + w, 0) + 44 * (labels.length - 1) + 40;
  const pk = clamp(springU(u, u0, SPRING.gentle));
  ctx.save(); ctx.globalAlpha = pk * (1 - out);
  ctx.filter = 'blur(6px)'; rrect(ctx, x - 22, y - 22, plateW + 4, 128, 32); ctx.fillStyle = 'rgba(4,8,7,0.88)'; ctx.fill();
  ctx.filter = 'none'; ctx.lineWidth = 2; ctx.strokeStyle = 'rgba(179,194,183,0.35)'; ctx.stroke();
  ctx.restore();
  let cx = x;
  labels.forEach((lab, i) => {
    const k = springU(u, u0 + i * 0.12, SPRING.bouncy);
    const w = Math.max(84, ctx.measureText(lab).width + 52), h = 84;
    const down = press == null ? 0 : clamp(1 - Math.abs(u - (press + i * 0.04)) / 0.35) * (u < press + 1.2 ? 1 : 0);
    const held = press != null && u >= press && u < u1 ? 1 : 0;
    const lit = Math.max(down, held * 0.85);
    ctx.save();
    ctx.globalAlpha = clamp(k) * (1 - out);
    ctx.translate(cx + w / 2, y + h / 2 + (1 - k) * 30 + lit * 5 + out * 20);
    // cap
    ctx.shadowColor = 'rgba(0,0,0,0.5)'; ctx.shadowBlur = 24; ctx.shadowOffsetY = 10 * (1 - lit * 0.6);
    rrect(ctx, -w / 2, -h / 2, w, h, 18); ctx.fillStyle = M.mix('#1b2320', C.mint, lit); ctx.fill();
    ctx.shadowColor = 'transparent';
    ctx.lineWidth = 2; ctx.strokeStyle = M.mix('#3d4b44', C.mint, lit); ctx.stroke();
    text(ctx, lab, 0, 14, font(40, 620, UI), M.mix(C.white, C.onSage, lit), 'center');
    ctx.restore();
    cx += w;
    if (i < labels.length - 1) {
      ctx.save(); ctx.globalAlpha = clamp(k) * (1 - out);
      text(ctx, '+', cx + 22, y + h / 2 + 14 + (1 - k) * 30, font(40, 500, UI), C.dim, 'center');
      ctx.restore();
      cx += 44;
    }
  });
  ctx.restore();
}

// ------------------------------------------------------------------ desktop world
const S = {};
function canvasOf(w, h) { const c = document.createElement('canvas'); c.width = w; c.height = h; return c; }
function prepare(IMG) {
  // the wallpaper, cover-fitted to the screen once
  const wl = canvasOf(W, H), wc = wl.getContext('2d');
  const iw = IMG.peaks.width, ih = IMG.peaks.height, k = Math.max(W / iw, H / ih);
  wc.drawImage(IMG.peaks, (W - iw * k) / 2, (H - ih * k) / 2, iw * k, ih * k);
  S.wall = wl;
  // windows with Windows 11's rounded corners (8 px at 132 %)
  S.win = {};
  for (const n of ['notepad', 'calc', 'paint']) {
    S.win[n] = {};
    for (const sz of ['full', 'half', 'quarter']) {
      const img = IMG[`${n}_${sz}`], c = canvasOf(img.width, img.height), cc = c.getContext('2d');
      rrect(cc, 0, 0, img.width, img.height, 10); cc.clip(); cc.drawImage(img, 0, 0);
      S.win[n][sz] = c;
    }
  }
  const gr = canvasOf(W + 256, H + 256), grc = gr.getContext('2d'), id = grc.createImageData(gr.width, gr.height);
  const r = M.mulberry32(42);
  for (let i = 0; i < id.data.length; i += 4) { const v = r() * 255; id.data[i] = id.data[i + 1] = id.data[i + 2] = v; id.data[i + 3] = 255; }
  grc.putImageData(id, 0, 0); S.grain = gr;
}

function captureFor(name, r) {
  const set = S.win[name];
  if (r.w > 1300) return set.full;
  return r.h > 720 ? set.half : set.quarter;
}

function drawWindow(ctx, name, st, { border = 0, dx = 0 } = {}) {
  const img = captureFor(TRACKS[name].img || name, st.r);
  const r = shift(st.r, dx, 0);
  if (r.x > W + 40 || r.x + r.w < -40) return;
  const s = lerp(0.88, 1, st.pop), a = clamp(st.pop * 1.6);
  ctx.save();
  ctx.globalAlpha *= a;
  M.zoomAbout(ctx, s * (st.held ? 0.985 : 1), r.x + r.w / 2, r.y + r.h / 2);
  ctx.save(); ctx.filter = 'blur(22px)'; ctx.fillStyle = `rgba(0,0,0,${st.held ? 0.7 : 0.5})`;
  rrect(ctx, r.x + 6, r.y + 16, r.w - 12, r.h, 12); ctx.fill(); ctx.restore();
  ctx.drawImage(img, r.x, r.y, r.w, r.h);
  if (border > 0.01) {
    // focus border: the theme's primary, as Dynamio sets it through DWM
    ctx.globalAlpha *= border;
    rrect(ctx, r.x + 1, r.y + 1, r.w - 2, r.h - 2, 10);
    ctx.lineWidth = 4; ctx.strokeStyle = C.sage; ctx.stroke();
  }
  ctx.restore();
}

function hoveredAt(u) {
  if (pointerAlpha(u) <= 0) return null;
  if (u >= GRAB.u && u < DROP) return 'paint';
  const p = pointerAt(u);
  let hit = null;
  for (const n of ['notepad', 'calc', 'paint']) {
    const st = windowRect(n, u);
    if (st && p.x >= st.r.x && p.x <= st.r.x + st.r.w && p.y >= st.r.y && p.y <= st.r.y + st.r.h) hit = n;
  }
  return hit;
}
// border strength: fades in over ~0.1 s after the 50 ms dwell, out when the pointer leaves
function borderOf(name, u) {
  const step = 0.02;
  let v = 0;
  for (let b = u - secs(0, 0.15); b <= u; b += step) v = hoveredAt(b) === name ? Math.min(1, v + step / secs(0, 0.1)) : Math.max(0, v - step / secs(0, 0.08));
  return v;
}

function drawPointer(ctx, u) {
  const a = pointerAlpha(u);
  if (a <= 0) return;
  const p = pointerAt(u);
  const held = u >= GRAB.u && u < DROP;
  const press = Math.max(clamp(1 - Math.abs(u - GRAB.u) / 0.2), clamp(1 - Math.abs(u - DROP) / 0.2));
  const s = 1.32 * 1.15 * (1 - 0.12 * press);
  ctx.save(); ctx.globalAlpha = a; ctx.translate(p.x, p.y); ctx.scale(s, s);
  if (held) {
    // Windows' move cursor while the window is carried
    ctx.shadowColor = 'rgba(0,0,0,0.45)'; ctx.shadowBlur = 4; ctx.shadowOffsetY = 1.5;
    ctx.fillStyle = '#fff'; ctx.strokeStyle = '#111'; ctx.lineWidth = 1.1;
    ctx.beginPath();
    const arm = 11, hw = 1.6, hd = 4.2;
    for (let i = 0; i < 4; i++) {
      ctx.save(); ctx.rotate((i * Math.PI) / 2);
      ctx.moveTo(-hw, 0); ctx.lineTo(-hw, -arm + hd); ctx.lineTo(-hd, -arm + hd); ctx.lineTo(0, -arm - 1); ctx.lineTo(hd, -arm + hd); ctx.lineTo(hw, -arm + hd); ctx.lineTo(hw, 0);
      ctx.restore();
    }
    ctx.fill(); ctx.shadowColor = 'transparent'; ctx.stroke();
  } else {
    ctx.beginPath();
    ctx.moveTo(0, 0); ctx.lineTo(0, 17); ctx.lineTo(4.2, 13); ctx.lineTo(7, 19.5); ctx.lineTo(9.6, 18.4); ctx.lineTo(6.9, 12.2); ctx.lineTo(12.4, 12.2); ctx.closePath();
    ctx.shadowColor = 'rgba(0,0,0,0.45)'; ctx.shadowBlur = 4; ctx.shadowOffsetY = 1.5;
    ctx.fillStyle = '#fff'; ctx.fill();
    ctx.shadowColor = 'transparent'; ctx.lineWidth = 1.1; ctx.strokeStyle = '#111'; ctx.stroke();
  }
  ctx.restore();
}

function desktopWorld(ctx, u, IMG) {
  ctx.drawImage(S.wall, 0, 0);
  // stacking: the carried window and the newest on top
  const order = ORDER.slice();
  if (u >= GRAB.u && u < secs(DROP, ANIM)) { order.splice(order.indexOf('paint'), 1); order.push('paint'); }
  for (const n of order) {
    const st = windowRect(n, u);
    if (!st) continue;
    const dx = deskOffset(TRACKS[n].desk, u);
    drawWindow(ctx, n, st, { dx, border: TRACKS[n].desk === 1 ? borderOf(n, u) : 0 });
  }
  // the bar never moves: Dynamio keeps it on every desktop
  ctx.drawImage(barDesk(u) === 2 ? IMG.bar2 : IMG.bar1, 8, 8);
  drawPointer(ctx, u);
}

// ------------------------------------------------------------------ camera
const CAMS = [
  // [beat, s, fx, fy]
  [8.0, 1.0, 960, 540],
  [28.6, 1.04, 960, 548],
  [31.0, 1.05, 965, 560],
  [41.6, 1.075, 965, 560],
  [43.6, 1.04, 960, 552],
  [48.6, 1.0, 960, 540],
  [70.0, 1.03, 960, 540],
];
function camAt(u) {
  let c;
  if (u <= CAMS[0][0]) c = { s: CAMS[0][1], fx: CAMS[0][2], fy: CAMS[0][3] };
  else {
    c = null;
    for (let i = 0; i < CAMS.length - 1 && !c; i++) {
      const [a, as, ax, ay] = CAMS[i], [b, bs, bx, by] = CAMS[i + 1];
      if (u <= b) { const e = E.inOutCubic(prog(u, a, b)); c = { s: logz(as, bs, e), fx: lerp(ax, bx, e), fy: lerp(ay, by, e) }; }
    }
    if (!c) { const l = CAMS[CAMS.length - 1]; c = { s: l[1], fx: l[2], fy: l[3] }; }
  }
  // while the pointer is on screen the camera leans after it (lagged, so it trails the hand)
  const lean = clamp(prog(u, 30.2, 31.4)) * (1 - prog(u, 46.4, 48.4));
  if (lean > 0) {
    const p = pointerAt(u - 0.6);
    c.fx += lean * 0.22 * (p.x - 960); c.fy += lean * 0.14 * (p.y - 560);
  }
  // a small kick on each layout change and desktop switch
  let kick = 0;
  for (const b of [8, 12, 16, 20, 24, DROP, 50, 58, 64, 66]) if (u >= b) kick = Math.max(kick, Math.exp(-(u - b) * P() * 10));
  return { ...c, s: c.s * (1 + 0.012 * kick) };
}
function filmDesktop(ctx, u, IMG, { s, fx, fy }, { alpha = 1, blur = 0 } = {}) {
  ctx.save(); ctx.globalAlpha *= alpha;
  if (blur > 0.3) ctx.filter = `blur(${blur.toFixed(1)}px)`;
  ctx.translate(W / 2, H / 2); ctx.scale(s, s); ctx.translate(-fx, -fy);
  desktopWorld(ctx, u, IMG);
  ctx.restore();
}

// ------------------------------------------------------------------ scene 1: hook (u < 8)
function sceneHook(ctx, u, IMG) {
  field(ctx, u);
  const bar = IMG.bar1;
  const p = E.inOutCubic(prog(u, -1.4, 2.4));
  const push = E.inCubic(prog(u, 6.9, 8.0));
  const s = logz(2.6, 0.94, p) * (1 + 0.006 * (u + 1.4)) * logz(1, 3.2, push);
  const fx = lerp(88, 952, E.inOutCubic(prog(u, -1.2, 2.3)));
  const cy = lerp(H * 0.5, H * 0.33, E.inOutCubic(prog(u, 0.6, 2.6))) - push * 200;
  const blur = 3 * (1 - E.outCubic(prog(u, -1.4, 0.2))) + 12 * push;
  ctx.save(); ctx.globalAlpha = 1 - push * 0.8;
  ctx.translate(W / 2, cy); ctx.scale(s, s); ctx.translate(-fx, -bar.height / 2);
  if (blur > 0.3) ctx.filter = `blur(${(blur / s).toFixed(2)}px)`;
  ctx.shadowColor = 'rgba(0,0,0,0.6)'; ctx.shadowBlur = 40; ctx.shadowOffsetY = 12;
  ctx.drawImage(bar, 0, 0);
  ctx.restore();
  const wa = 1 - E.inCubic(prog(u, 6.9, 7.7));
  if (u > 0 && wa > 0) {
    ctx.save(); ctx.globalAlpha = wa;
    const lift = 60 * E.inCubic(prog(u, 6.9, 7.7));
    const starts = [...'Dynamio'].map((_, i) => 0.6 + i * 0.17);
    const f = font(168, 680, DISPLAY);
    ctx.font = f; const ww = layout(ctx, 'Dynamio', f, -3).width;
    const pillW = 190, gap = 34, x0 = W / 2 - (ww + gap + pillW) / 2, by = H * 0.33 + 196 - lift;
    flareText(ctx, 'Dynamio', x0, by, 168, 680, DISPLAY, starts, { u, track: -3, rise: 26 });
    const k = springU(u, 2.0, SPRING.bouncy);
    if (k > 0) {
      const px = x0 + ww + gap, py = by - 104;
      ctx.save(); ctx.translate(px + pillW / 2, py + 40); ctx.scale(k, k);
      rrect(ctx, -pillW / 2, -40, pillW, 80, 40); ctx.fillStyle = C.sage; ctx.fill();
      text(ctx, '0.1.2', 0, 17, font(50, 650, UI), C.onSage, 'center');
      ctx.restore();
    }
    // "Now it tiles." lands word by word on beats 4, 5, 6
    ctx.font = font(64, 560, UI);
    const words = ['Now', 'it', 'tiles.'], ws = words.map((w) => ctx.measureText(w + ' ').width);
    let x = W / 2 - (ws.reduce((a, b) => a + b, 0) - ctx.measureText(' ').width) / 2;
    words.forEach((w, i) => {
      const s0 = 4 + i, q = E.outCubic(prog(u, s0 - 0.15, s0 + 0.45));
      if (q > 0) {
        const heat = 1 - E.outCubic(prog(u, s0, s0 + 1.6));
        ctx.globalAlpha = wa * q; ctx.shadowColor = `rgba(200,235,215,${0.8 * heat})`; ctx.shadowBlur = 24 * heat;
        ctx.fillStyle = M.mix(i === 2 ? C.sage : C.white, C.mint, heat * 0.8); ctx.textAlign = 'left';
        ctx.fillText(w, x, by + 104 + (1 - q) * 18);
      }
      x += ws[i];
    });
    ctx.restore();
  }
  const d = prog(u, 7.1, 8.0);
  if (d > 0) {
    const e = E.outCubic(d);
    filmDesktop(ctx, 8, IMG, { s: logz(0.82, 1, e), fx: 960, fy: 540 }, { alpha: e, blur: 18 * (1 - e) });
  }
}

// ------------------------------------------------------------------ scenes 2-5: on the desktop
function sceneDesktop(ctx, u, IMG) {
  field(ctx, u);
  const cam = camAt(u);
  const out = E.inOutCubic(prog(u, 71.0, 72.4));
  if (out > 0) {
    ctx.save(); ctx.globalAlpha = 1 - E.inCubic(prog(u, 71.7, 72.4));
    const s = logz(1, 0.34, out);
    ctx.translate(W / 2, lerp(H / 2, H * 0.3, out)); ctx.scale(s, s); ctx.translate(-W / 2, -H / 2);
    rrect(ctx, 0, 0, W, H, (40 * out) / s); ctx.clip();
    filmDesktop(ctx, u, IMG, cam, { blur: 6 * out });
    ctx.restore();
  } else filmDesktop(ctx, u, IMG, cam);

  keycaps(ctx, u, ['Win', 'Shift', '←'], 18.9, 20, 21.6);
  keycaps(ctx, u, ['Win', 'Alt', '→'], 22.9, 24, 25.6);
  keycaps(ctx, u, ['Win'], 42.2, 42.9, DROP + 0.4);
  keycaps(ctx, u, ['Win', '2'], 48.9, 50, 51.6);
  keycaps(ctx, u, ['Win', '1'], 56.9, 58, 59.6);
  keycaps(ctx, u, ['Win', '2'], 63.0, 64, 64.9);
  keycaps(ctx, u, ['Win', '1'], 65.2, 66, 67.4);

  caption(ctx, u, 'Windows tile themselves.', 8.8, 15.2);
  caption(ctx, u, 'Like Hyprland. On Windows.', 16.3, 22.6);
  caption(ctx, u, 'Swap, resize and float from the keyboard.', 24.4, 29.6);
  caption(ctx, u, 'Focus follows your mouse.', 31.0, 36.6);
  caption(ctx, u, 'No clicking needed.', 37.2, 41.4);
  caption(ctx, u, 'Hold Win. Drag from anywhere.', 42.4, 48.2);
  caption(ctx, u, 'Win + 1…9: a desktop for every task.', 50.6, 56.6);
  caption(ctx, u, 'Every layout stays where you left it.', 58.6, 63.4);
  caption(ctx, u, 'Your bar and wallpaper come along.', 66.6, 70.6);
}

// ------------------------------------------------------------------ scene 6: end card (u >= 72)
function sceneEnd(ctx, u, IMG) {
  field(ctx, u, 1);
  const punch = Math.exp(-Math.max(0, u - 81) * P() * 7) * (u >= 81 ? 1 : 0);
  const bk = springU(u, 72.6, SPRING.gentle);
  M.zoomAbout(ctx, 1 + 0.03 * punch, W / 2, H / 2);
  const bar = barDesk(u) === 2 ? IMG.bar2 : IMG.bar1;
  ctx.save(); ctx.globalAlpha = clamp(bk);
  const bs = 0.62 * (1 + 0.004 * (u - 72));
  ctx.translate(W / 2, H * 0.27 - (1 - bk) * 30); ctx.scale(bs, bs);
  ctx.shadowColor = 'rgba(0,0,0,0.55)'; ctx.shadowBlur = 50; ctx.shadowOffsetY = 16;
  ctx.drawImage(bar, -bar.width / 2, -bar.height / 2);
  ctx.restore();
  const k = springU(u, 72.4, SPRING.gentle);
  const starts = [...'Dynamio'].map((_, i) => 72.3 + i * 0.1);
  ctx.save(); M.zoomAbout(ctx, lerp(1.06, 1, k), W / 2, H * 0.53);
  flareText(ctx, 'Dynamio', W / 2, H * 0.55, 220, 700, DISPLAY, starts, { align: 'center', u, track: -5, rise: 30 });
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
        ctx.globalAlpha = q; ctx.shadowColor = `rgba(200,235,215,${0.8 * heat})`; ctx.shadowBlur = 24 * heat;
        ctx.fillStyle = M.mix(col, C.mint, heat * 0.9); ctx.textAlign = 'left';
        ctx.fillText(w, x, y + (1 - q) * 20);
      }
      x += ws[i];
    });
    ctx.restore();
  };
  line('Tiling · Focus follows mouse · Workspaces', H * 0.55 + 112, 54, 520, C.white, 74.4, 0.3);
  line('v0.1.2 · free on GitHub', H * 0.55 + 200, 50, 600, C.sage, 77.0, 0.3);
}

// ------------------------------------------------------------------ post: grain + vignette
function post(ctx, u) {
  const v = ctx.createRadialGradient(W / 2, H / 2, H * 0.45, W / 2, H / 2, H * 1.05);
  v.addColorStop(0, 'rgba(0,0,0,0)'); v.addColorStop(1, 'rgba(0,0,0,0.4)');
  ctx.fillStyle = v; ctx.fillRect(0, 0, W, H);
  const frame = Math.floor(u * 40);
  ctx.save(); ctx.globalAlpha = 0.05; ctx.globalCompositeOperation = 'overlay';
  ctx.drawImage(S.grain, -Math.floor(hash01(frame + 9999, 3) * 256), -Math.floor(hash01(frame + 9999, 7) * 256));
  ctx.restore();
}

// ------------------------------------------------------------------ hits (beats; sfx.mjs voices them)
const HITS = [
  [-1.4, 'open on the bar', 'swell', { len: 1.2 }],
  [0.6, 'Dynamio', 'type', { n: 7, len: 1.2 }],
  [2.0, '0.1.2 pill', 'pop', { pitch: 'D6' }],
  [4, 'Now', 'tick'], [5, 'it', 'tick'], [6, 'tiles.', 'pop', { pitch: 'A5' }],
  [6.9, 'push through', 'riser', { len: 0.5 }],
  [8, 'desktop + Notepad', 'impact'],
  [8, 'Notepad pops', 'blip', { pitch: 'A5' }],
  [12, 'Calculator joins', 'whoosh', { len: 0.35, from: 2600, to: 700, pan: 0.3 }],
  [12, 'Calculator pops', 'blip', { pitch: 'C#6' }],
  [16, 'Paint joins', 'whoosh', { len: 0.35, from: 2600, to: 700, pan: 0.3 }],
  [16, 'Paint pops', 'blip', { pitch: 'E6' }],
  [20, 'Win+Shift+Left', 'click'],
  [20, 'swap', 'whoosh', { len: 0.35, from: 900, to: 2600, pan: -0.2 }],
  [24, 'Win+Alt+Right', 'click'],
  [24, 'grow', 'whoosh', { len: 0.3, from: 700, to: 1800, pan: -0.1 }],
  [31.6, 'focus Calculator', 'tick', { gain: 0.7 }],
  [34.0, 'focus Notepad', 'tick', { gain: 0.7 }],
  [37.0, 'focus Paint', 'tick', { gain: 0.7 }],
  [42.9, 'Win held', 'click'],
  [GRAB.u, 'grab', 'click'],
  [44.0, 'carry', 'whoosh', { len: 0.9, from: 1400, to: 500, pan: -0.3 }],
  [DROP, 'drop + swap', 'thud'],
  [50, 'Win+2', 'impact'],
  [50, 'slide left', 'whoosh', { len: 0.36, from: 3000, to: 600, pan: -0.4 }],
  [53, 'Notepad on desktop 2', 'blip', { pitch: 'A5' }],
  [55.5, 'Calculator on desktop 2', 'blip', { pitch: 'C#6' }],
  [58, 'Win+1', 'click'],
  [58, 'slide right', 'whoosh', { len: 0.36, from: 600, to: 3000, pan: 0.4 }],
  [64, 'Win+2 again', 'whoosh', { len: 0.3, from: 3000, to: 600, pan: -0.4 }],
  [66, 'Win+1 again', 'whoosh', { len: 0.3, from: 600, to: 3000, pan: 0.4 }],
  [71.0, 'pull back', 'swell', { len: 1.2 }],
  [72.4, 'end card', 'impact'],
  [73, 'Dynamio', 'bell', { pitch: 'A6' }],
  [81, 'final hit', 'impact'],
];

M.film({
  fonts: [font(100, 700, DISPLAY), font(40, 500, UI)],
  images: {
    bar1: 'assets/snaps/d1-bar.png', bar2: 'assets/snaps/d2-bar.png',
    peaks: 'assets/walls/peaks.jpg',
    notepad_full: 'assets/win/notepad-full.png', notepad_half: 'assets/win/notepad-half.png', notepad_quarter: 'assets/win/notepad-quarter.png',
    calc_full: 'assets/win/calc-full.png', calc_half: 'assets/win/calc-half.png', calc_quarter: 'assets/win/calc-quarter.png',
    paint_full: 'assets/win/paint-full.png', paint_half: 'assets/win/paint-half.png', paint_quarter: 'assets/win/paint-quarter.png',
  },
  hits: HITS,
  // more sub-frames where things move fast (the carried window, the desktop slides)
  samples: (t) => {
    const u = M.U(t);
    if (SWITCH.some(([b]) => u > b - 0.1 && u < secs(b, SLIDE) + 0.1)) return 32;
    if ((u > GRAB.u && u < secs(DROP, ANIM) + 0.2) || (u > 6.8 && u < 8.2)) return 20;
    return 8;
  },
  init(ctx, IMG) { prepare(IMG); },
  draw(ctx, u, t, IMG) {
    if (u < 8) sceneHook(ctx, u, IMG);
    else if (u < 72.4) sceneDesktop(ctx, u, IMG);
    else sceneEnd(ctx, u, IMG);
  },
  post(ctx, u) { post(ctx, u); },
});
