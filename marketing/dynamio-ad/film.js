// Dynamio ad: a pure function of time. window.seek(t) paints frame t (see lib/motion.js).
// Timing is in beats (u) on beats.json (132 bpm). docs/shotlist.md is the plan this follows.
// Every UI pixel is a real Dynamio snapshot (assets/snaps); wallpapers are the user's own.
import * as M from './lib/motion.js';

const { W, H, E, TAU, clamp, lerp, prog, bump, springU, springKeys, SPRING, font, layout, text, rrect, noise1, hash01 } = M;

const C = {
  field: '#0b0907', gold: '#ffc46b', amber: '#c8862e', peach: '#e8b48a', white: '#f6efe8', dim: '#b9ab9d',
};
const DISPLAY = 'Display', UI = 'UI';

// ------------------------------------------------------------------ hits (sfx.mjs voices these)
const HITS = [
  [0, 'open on the bar', 'swell', { len: 1.2 }],
  [4.0, 'D', 'type', { n: 7, len: 1.1 }],
  [6.6, 'wordmark settles', 'bell', { pitch: 'D6' }],
  [7.6, 'push into chip', 'riser', { len: 1.4 }],
  [8, 'drop: media page', 'impact'],
  [11.6, 'pan to system', 'whoosh', { len: 0.5, from: 500, to: 2600 }],
  [12.6, 'gauges', 'tick'], [13.0, 'gauges', 'tick'], [13.4, 'gauges', 'tick'],
  [14, 'push into launcher', 'whoosh', { len: 0.45, from: 2400, to: 500 }],
  [15, 'type firefox', 'type', { n: 7, len: 2.2 }],
  [18.5, 'firefox found', 'pop', { pitch: 'A5' }],
  [19.3, 'icon flies to dock', 'whoosh', { len: 0.4, from: 900, to: 3000, pan: 0.2 }],
  [20, 'dock lands', 'thud'],
  [21, 'lift icon', 'blip', { pitch: 'E6' }],
  [22.6, 'drop icon', 'thud', { pitch: 140, to: 60 }],
  [24, 'menu pops', 'pop', { pitch: 'D6' }],
  [25.6, 'push to wallpapers', 'whoosh', { len: 0.45 }],
  [26.2, 'Win', 'click'], [26.7, 'Alt', 'click'], [27.2, 'W', 'click'],
  [27.8, 'picker slides in', 'whoosh', { len: 0.5, from: 3000, to: 700, pan: -0.3 }],
  [29, 'select lake', 'tick'],
  [30, 'diamond wipe', 'whoosh', { len: 0.7, from: 400, to: 4200 }],
  [30, 'wipe weight', 'sub', { len: 0.8 }],
  [31.4, 'wipe closes', 'crash', { len: 1.2 }],
  [34, 'settings drops', 'pop', { pitch: 'A5' }],
  [35.6, 'start with windows', 'tick'],
  [37, 'edge style', 'click'],
  [38.4, 'islands style', 'click'],
  [39.6, 'pull back', 'swell', { len: 0.8 }],
  [40, 'end card', 'impact'],
  [40.6, 'Dynamio', 'bell', { pitch: 'A6' }],
];

// ------------------------------------------------------------------ helpers
const P = () => M.GRID.period;
const logz = (a, b, p) => a * (b / a) ** p;                 // zooms in log space
const smooth = (u, a, b) => E.inOutCubic(prog(u, a, b));

// Draw image centred at (cx, cy) with scale s; optional blur (px on screen), alpha, shadow.
function place(ctx, img, cx, cy, s, { alpha = 1, blur = 0, shadow = true, sx, sy, sw, sh } = {}) {
  if (!img || alpha <= 0.002 || s <= 0) return;
  const w = (sw ?? img.width) * s, h = (sh ?? img.height) * s;
  ctx.save();
  ctx.globalAlpha *= clamp(alpha);
  if (blur > 0.3) ctx.filter = `blur(${blur.toFixed(1)}px)`;
  if (shadow) { ctx.shadowColor = 'rgba(0,0,0,0.55)'; ctx.shadowBlur = 60 * Math.min(s, 2); ctx.shadowOffsetY = 18 * Math.min(s, 2); }
  if (sw != null) ctx.drawImage(img, sx, sy, sw, sh, cx - w / 2, cy - h / 2, w, h);
  else ctx.drawImage(img, cx - w / 2, cy - h / 2, w, h);
  ctx.restore();
}

// Soft golden blooms drifting on the dark field (the reference's light).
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

// Per-glyph gold flare: each glyph appears at its start beat, flares gold and cools to white.
function flareText(ctx, str, x, y, size, weight, family, starts, { align = 'left', color = C.white, track = 0, u, rise = 18 }) {
  const f = font(size, weight, family);
  const L = layout(ctx, str, f, track);
  const x0 = align === 'center' ? x - L.width / 2 : x;
  ctx.save(); ctx.font = f; ctx.textAlign = 'center'; ctx.letterSpacing = '0px';
  L.glyphs.forEach((g, i) => {
    const a = prog(u, starts[i], starts[i] + 0.35);
    if (a <= 0 || g.ch === ' ') return;
    const heat = 1 - E.outCubic(prog(u, starts[i], starts[i] + 1.6));
    const k = E.outCubic(a);
    ctx.globalAlpha = k;
    const gx = x0 + g.cx, gy = y + (1 - k) * rise;
    if (heat > 0.02) {
      ctx.shadowColor = `rgba(255,190,90,${0.9 * heat})`; ctx.shadowBlur = size * 0.45 * heat;
    } else ctx.shadowBlur = 0;
    ctx.fillStyle = M.mix(color, C.gold, heat * 0.95);
    ctx.fillText(g.ch, gx, gy);
  });
  ctx.restore();
}

// Caption: per word rising, low centre, with a gold flare on the leading word.
function caption(ctx, u, str, u0, u1) {
  if (u < u0 || u > u1 + 0.6) return;
  const out = E.inCubic(prog(u, u1, u1 + 0.5));
  const size = 50, f = font(size, 560, UI);
  const words = str.split(' ');
  ctx.save(); ctx.font = f;
  const widths = words.map((w) => ctx.measureText(w + ' ').width);
  const total = widths.reduce((a, b) => a + b, 0) - ctx.measureText(' ').width;
  let x = W / 2 - total / 2;
  const y = H - 92;
  // legibility: soft dark band behind the line
  const band = ctx.createLinearGradient(0, H - 260, 0, H);
  band.addColorStop(0, 'rgba(8,6,5,0)'); band.addColorStop(1, `rgba(8,6,5,${0.75 * (1 - out)})`);
  ctx.fillStyle = band; ctx.fillRect(0, H - 260, W, 260);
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

// ------------------------------------------------------------------ prepared sprites (init)
const S = {};

function canvasOf(w, h) { const c = document.createElement('canvas'); c.width = w; c.height = h; return c; }

function prepare(IMG) {
  // Dock: an empty pill (icon slots refilled from a clean bg column) + one sprite per icon.
  const d = IMG.dock, dw = d.width, dh = d.height;
  const src = canvasOf(dw, dh), sc = src.getContext('2d', { willReadFrequently: true });
  sc.drawImage(d, 0, 0);
  const empty = canvasOf(dw, dh), ec = empty.getContext('2d');
  S.slots = [58, 113, 167, 219, 266, 320];
  S.dockY = 46;
  const half = 25;
  const sd = sc.getImageData(0, 0, dw, dh).data;
  const eimg = ec.createImageData(dw, dh), ed = eimg.data;
  for (let y = 0; y < dh; y++) for (let x = 0; x < dw; x++) {
    const inSlot = sd[(y * dw + x) * 4 + 3] >= 190 && sd[(y * dw + 86) * 4 + 3] >= 190 && S.slots.some((cx) => Math.abs(x - cx) < half);
    const from = ((inSlot ? y * dw + 86 : y * dw + x)) * 4, to = (y * dw + x) * 4;   // x=86: clean bg column
    for (let k = 0; k < 4; k++) ed[to + k] = sd[from + k];
  }
  ec.putImageData(eimg, 0, 0);
  S.dockEmpty = empty;
  S.icons = S.slots.map((cx) => {
    const c = canvasOf(half * 2, dh), cc = c.getContext('2d');
    const out = cc.createImageData(half * 2, dh);
    for (let y = 0; y < dh; y++) for (let x = 0; x < half * 2; x++) {
      const X = cx - half + x, i = (y * dw + X) * 4, o = (y * half * 2 + x) * 4;
      const diff = Math.abs(sd[i] - ed[i]) + Math.abs(sd[i + 1] - ed[i + 1]) + Math.abs(sd[i + 2] - ed[i + 2]) + Math.abs(sd[i + 3] - ed[i + 3]);
      const a = clamp((diff - 6) / 30);
      out.data[o] = sd[i]; out.data[o + 1] = sd[i + 1]; out.data[o + 2] = sd[i + 2]; out.data[o + 3] = Math.round(255 * a);
    }
    cc.putImageData(out, 0, 0);
    return c;
  });

  // Launcher search field: the typed text as a mask (for per-glyph reveal) and an empty field.
  const q = IMG.q7, qc = canvasOf(q.width, q.height).getContext('2d', { willReadFrequently: true });
  qc.drawImage(q, 0, 0);
  S.field = { x: 72, y: 30, w: 268, h: 30, tx0: 80, tx1: 129 };
  const fd = qc.getImageData(S.field.x, S.field.y, S.field.w, S.field.h);
  const emptyF = canvasOf(S.field.w, S.field.h), efc = emptyF.getContext('2d');
  const ef = efc.createImageData(S.field.w, S.field.h);
  for (let y = 0; y < S.field.h; y++) {
    const ri = (y * S.field.w + 2) * 4;   // bg sample at the left of each row
    for (let x = 0; x < S.field.w; x++) {
      const i = (y * S.field.w + x) * 4;
      const inText = x + S.field.x >= S.field.tx0 - 2 && x + S.field.x <= S.field.tx1 + 2;
      const from = inText ? ri : i;
      ef.data[i] = fd.data[from]; ef.data[i + 1] = fd.data[from + 1]; ef.data[i + 2] = fd.data[from + 2]; ef.data[i + 3] = fd.data[from + 3];
    }
  }
  efc.putImageData(ef, 0, 0);
  S.fieldEmpty = emptyF;
  // glyph boundaries of "firefox" measured in the UI face, scaled to the measured ink width
  const mc = canvasOf(10, 10).getContext('2d'); mc.font = font(16, 400, UI);
  const word = 'firefox', tot = mc.measureText(word).width;
  S.cuts = [...word].map((_, i) => S.field.tx0 + ((S.field.tx1 - S.field.tx0) * mc.measureText(word.slice(0, i + 1)).width) / tot);
  // gold glow mask of the text pixels
  const mask = canvasOf(S.field.w, S.field.h), mkc = mask.getContext('2d');
  const md = mkc.createImageData(S.field.w, S.field.h);
  for (let i = 0; i < md.data.length; i += 4) {
    const l = (fd.data[i] + fd.data[i + 1] + fd.data[i + 2]) / 3;
    const a = clamp((l - 70) / 150);
    md.data[i] = 255; md.data[i + 1] = 196; md.data[i + 2] = 107; md.data[i + 3] = Math.round(255 * a);
  }
  mkc.putImageData(md, 0, 0);
  S.textMask = mask;

  // wallpaper accents for the wipe glow (as in wipe.rs: warm for the sunset, teal for the lake)
  S.wallAccent = { lake: 'rgb(120,235,220)' };
}

// ------------------------------------------------------------------ scene 1: the bar + wordmark (0..8)
function sceneBar(ctx, u, IMG) {
  field(ctx, u);
  const bar = IMG.bar;
  // pull back from the media chip to the whole bar (log zoom), then hold with a slow drift
  const p = E.inOutCubic(prog(u, 0, 4.4));
  const s = logz(2.7, 0.94, p) * (1 + 0.006 * u);
  const fx = lerp(236, 952, E.inOutCubic(prog(u, 0, 4.2)));   // focus: media chip -> bar centre
  const push = E.inCubic(prog(u, 7.0, 8.0));                    // push into the chip at the end
  const s2 = s * logz(1, 5.5, push);
  const fx2 = lerp(fx, 236, E.inOutCubic(prog(u, 6.6, 7.8)));
  const cy = lerp(H * 0.5, H * 0.36, E.inOutCubic(prog(u, 2.6, 4.6)));
  const blur = 3.5 * (1 - E.outCubic(prog(u, 0, 1.6))) + 10 * push;
  ctx.save();
  ctx.translate(W / 2, cy); ctx.scale(s2, s2); ctx.translate(-fx2, -bar.height / 2);
  if (blur > 0.3) ctx.filter = `blur(${(blur / s2).toFixed(2)}px)`;
  ctx.shadowColor = 'rgba(0,0,0,0.6)'; ctx.shadowBlur = 40; ctx.shadowOffsetY = 12;
  ctx.drawImage(bar, 0, 0);
  ctx.restore();
  // wordmark: per glyph gold flare
  const wa = 1 - E.inCubic(prog(u, 6.8, 7.6));
  if (u > 3.9 && wa > 0) {
    ctx.save(); ctx.globalAlpha = wa;
    const starts = [...'Dynamio'].map((_, i) => 4.0 + i * 0.32);
    flareText(ctx, 'Dynamio', W / 2, H * 0.36 + 190 - 40 * E.inCubic(prog(u, 6.8, 7.6)), 168, 680, DISPLAY, starts, { align: 'center', u, track: -3, rise: 26 });
    const k = E.outCubic(prog(u, 6.0, 6.9));
    if (k > 0) {
      ctx.globalAlpha = wa * k;
      text(ctx, 'A desktop shell for Windows 11', W / 2, H * 0.36 + 262 + (1 - k) * 14, font(36, 450, UI), C.dim, 'center', 1);
    }
    ctx.restore();
  }
}

// ------------------------------------------------------------------ scene 2: media + system (8..14)
function mediaDrawer(ctx, u, IMG, cx, cy, s, alpha, blur) {
  const img = IMG.media;
  place(ctx, img, cx, cy, s, { alpha, blur });
  if (alpha <= 0.01) return;
  // live bits, from the snapshot's own pixels: the art spins, the waveform breathes on the beat
  const ox = cx - (img.width * s) / 2, oy = cy - (img.height * s) / 2;
  ctx.save(); ctx.globalAlpha *= alpha;
  if (blur > 0.3) ctx.filter = `blur(${blur.toFixed(1)}px)`;
  const ax = 170, ay = 190, ar = 56;
  ctx.save();
  ctx.translate(ox + ax * s, oy + ay * s); ctx.rotate((u - 8) * 0.22);
  ctx.beginPath(); ctx.arc(0, 0, ar * s, 0, TAU); ctx.clip();
  ctx.drawImage(img, ax - ar, ay - ar, ar * 2, ar * 2, -ar * s, -ar * s, ar * 2 * s, ar * 2 * s);
  ctx.restore();
  const wx = 326, wy = 288, ww = 264, wh = 88;
  const beat = u - Math.floor(u), pulse = Math.exp(-beat * 5);
  ctx.beginPath(); ctx.rect(ox + wx * s, oy + wy * s, ww * s, wh * s); ctx.clip();
  ctx.fillStyle = 'rgb(17,13,10)'; ctx.fillRect(ox + wx * s, oy + wy * s, ww * s, wh * s);
  const sy = 0.78 + 0.32 * pulse + 0.06 * noise1(u * 3, 5);
  ctx.drawImage(img, wx, wy, ww, wh, ox + wx * s, oy + (wy + wh / 2 - (wh / 2) * sy) * s, ww * s, wh * s * sy);
  ctx.restore();
}

function sceneMediaSystem(ctx, u, IMG) {
  field(ctx, u);
  const s = 1.42 * (1 + 0.012 * (u - 8));
  const cy = H * 0.45;
  // the page springs out of the chip: from small + blurred to sharp
  const k = springU(u, 7.7, { stiffness: 200, damping: 24 });
  const pan = smooth(u, 11.6, 12.6);           // whip: media slides out left, system slides in
  const mx = lerp(W / 2, -W * 0.42, pan), sx = lerp(W * 1.42, W / 2, pan);
  const ms = s * lerp(0.35, 1, k);
  const my = lerp(H * 0.36, cy, k);
  const blur = 18 * (1 - k) + 6 * bump(pan, 0.5, 0.5);
  if (u < 13) mediaDrawer(ctx, u, IMG, mx, my, ms, clamp(k * 3), blur);
  if (pan > 0) place(ctx, IMG.system, sx, cy, s, { blur: 6 * bump(pan, 0.5, 0.5) });
  // gauges come into focus one by one: a soft peach ring sweeps each gauge
  if (u > 12.4) {
    const ox = W / 2 - (620 * s) / 2, oy = cy - (520 * s) / 2;
    [[124, 186], [310, 186], [494, 186]].forEach(([gx, gy], i) => {
      const t0 = 12.6 + i * 0.4, q = prog(u, t0, t0 + 0.9);
      if (q <= 0 || q >= 1) return;
      ctx.save();
      ctx.globalAlpha = 0.85 * (1 - q);
      ctx.strokeStyle = C.peach; ctx.lineWidth = 3;
      ctx.beginPath(); ctx.arc(ox + gx * s, oy + gy * s, (66 + 30 * E.outCubic(q)) * s, 0, TAU); ctx.stroke();
      ctx.restore();
    });
  }
  caption(ctx, u, 'Live media, right in your bar.', 8.6, 11.5);
  caption(ctx, u, 'Your system at a glance.', 12.4, 13.6);
}

// ------------------------------------------------------------------ scene 3: launcher (14..20)
function launcher(ctx, u, IMG, cx, cy, s, alpha, blur, n) {
  const base = n <= 0 ? IMG.l0 : n < 5 ? IMG.q2 : n < 7 ? IMG.q5 : IMG.q7;
  place(ctx, base, cx, cy, s, { alpha, blur });
  if (n <= 0 || alpha <= 0.01) return;
  const ox = cx - (620 * s) / 2, oy = cy - (520 * s) / 2, F = S.field;
  ctx.save(); ctx.globalAlpha *= alpha;
  if (blur > 0.3) ctx.filter = `blur(${blur.toFixed(1)}px)`;
  const cut = S.cuts[Math.min(6, Math.floor(n) - 1)];
  ctx.drawImage(S.fieldEmpty, ox + F.x * s, oy + F.y * s, F.w * s, F.h * s);
  // the real typed text, revealed glyph by glyph
  const vis = cut + 0.5 - F.x;
  ctx.drawImage(IMG.q7, F.x, F.y, vis, F.h, ox + F.x * s, oy + F.y * s, vis * s, F.h * s);
  ctx.restore();
}

function launcherCam(u) {
  const n = typedAt(u);
  const arrive = E.outCubic(prog(u, 13.7, 14.9));
  const fly = E.inCubic(prog(u, 19.0, 19.9));
  const s = logz(1.25, 1.62, E.inOutCubic(prog(u, 14, 16.5))) * logz(1, 1.2, fly);
  const caretX = n > 0 ? S.cuts[Math.min(6, n - 1)] : S.field.tx0;
  const focusX = lerp(310, lerp(250, caretX + 90, prog(u, 15, 17.8)), E.inOutCubic(prog(u, 14, 16)));
  const focusY = lerp(240, lerp(150, 110, prog(u, 17.8, 19)), E.inOutCubic(prog(u, 14, 16)));
  const cx = W / 2 + (310 - focusX) * s, cy = H * 0.53 + (260 - focusY) * s;
  return { n, arrive, fly, s, cx, cy, blur: 16 * (1 - arrive) + 12 * fly };
}

function typedAt(u) { return u < 15 ? 0 : Math.min(7, 1 + Math.floor((u - 15) / 0.38)); }

function sceneLauncher(ctx, u, IMG) {
  field(ctx, u);
  const n = typedAt(u);
  const { arrive } = launcherCam(u);
  // arrive: push through the system page into the launcher
  const sysS = 1.42 * logz(1, 3.2, E.inCubic(prog(u, 13.6, 14.3)));
  if (u < 14.3) place(ctx, IMG.system, W / 2, H * 0.45, sysS, { alpha: 1 - prog(u, 14.0, 14.3), blur: 14 * prog(u, 13.6, 14.3) });
  const { cx, cy, s, fly, blur } = launcherCam(u);
  launcher(ctx, u, IMG, cx, cy + (1 - arrive) * 60, s * lerp(0.82, 1, arrive), clamp(arrive * 2) * (1 - fly), blur, n);
  // newest glyph flares gold (mask of the real text pixels)
  if (n > 0 && u < 19.5) {
    const ox = cx - 310 * s, oy = cy + (1 - arrive) * 60 - 260 * s, F = S.field;
    ctx.save(); ctx.globalCompositeOperation = 'lighter';
    for (let i = 0; i < n; i++) {
      const t0 = 15 + i * 0.38, heat = 1 - E.outCubic(prog(u, t0, t0 + 1.4));
      if (heat <= 0.01) continue;
      const a = i === 0 ? F.tx0 - 1 : S.cuts[i - 1], b = S.cuts[i] + 1;
      ctx.globalAlpha = heat;
      ctx.shadowColor = 'rgba(255,180,80,0.95)'; ctx.shadowBlur = 18 * heat;
      ctx.drawImage(S.textMask, a - F.x, 0, b - a, F.h, ox + a * s, oy + F.y * s, (b - a) * s, F.h * s);
    }
    ctx.restore();
  }
  // found: a soft pulse along the Firefox row
  const found = prog(u, 18.5, 19.4);
  if (found > 0 && found < 1) {
    const ox = cx - 310 * s, oy = cy - 260 * s;
    ctx.save(); ctx.globalAlpha = 0.8 * (1 - found); ctx.strokeStyle = C.peach; ctx.lineWidth = 2.5;
    const g = 6 * E.outCubic(found);
    rrect(ctx, ox + (33 - g) * s, oy + (84 - g) * s, (554 + 2 * g) * s, (50 + 2 * g) * s, 12 * s); ctx.stroke();
    ctx.restore();
  }
  caption(ctx, u, 'Every app. Instantly.', 15.6, 19.0);
}

// ------------------------------------------------------------------ scene 4: dock (20..26)
const DOCK = { s: 2.6, y: H * 0.62 };
// Order animation: Firefox (slot 2) is dragged to the front (slot 0), neighbours step aside.
function dockLayout(u) {
  const drag = E.inOutCubic(prog(u, 21.2, 22.6));
  const pos = S.slots.slice();
  // icon index -> x
  const order = [0, 1, 2, 3, 4, 5];
  const x = order.map((i) => S.slots[i]);
  x[2] = lerp(S.slots[2], S.slots[0], drag);
  x[0] = lerp(S.slots[0], S.slots[1], E.inOutCubic(prog(u, 21.5, 22.3)));
  x[1] = lerp(S.slots[1], S.slots[2], E.inOutCubic(prog(u, 21.8, 22.6)));
  const lift = springU(u, 21.0, SPRING.snappy) - springU(u, 22.6, SPRING.bouncy);
  return { x, lift, pos };
}

function dockAt(ctx, u, cx, cy, s, alpha = 1, blur = 0, hoverAt = 2) {
  const d = IMG_.dock;
  ctx.save(); ctx.globalAlpha *= alpha;
  if (blur > 0.3) ctx.filter = `blur(${blur.toFixed(1)}px)`;
  const ox = cx - (d.width * s) / 2, oy = cy - (d.height * s) / 2;
  // soft shadow as its own shape (a shadow cast by a translucent image shows through it)
  ctx.save(); ctx.filter = `blur(${(22 + blur).toFixed(1)}px)`; ctx.fillStyle = 'rgba(0,0,0,0.55)';
  rrect(ctx, ox + 30 * s, oy + 22 * s, 316 * s, 52 * s, 26 * s); ctx.fill(); ctx.restore();
  ctx.drawImage(S.dockEmpty, ox, oy, d.width * s, d.height * s);
  const L = dockLayout(u);
  const order = [0, 1, 3, 4, 5, 2];   // dragged icon drawn last (on top)
  order.forEach((i) => {
    const ic = S.icons[i];
    const lifted = i === 2 ? L.lift : 0;
    const z = 1 + 0.22 * lifted;
    const w = ic.width * s * z, h = ic.height * s * z;
    const x = ox + L.x[i] * s, y = oy - lifted * 16 * s + (ic.height * s - h) / 2 + (S.dockY - 40) * s * (z - 1);
    if (lifted > 0.02) { ctx.shadowColor = 'rgba(0,0,0,0.6)'; ctx.shadowBlur = 30 * lifted; ctx.shadowOffsetY = 14 * lifted; }
    ctx.drawImage(ic, x - w / 2, y, w, h);
    ctx.shadowColor = 'transparent';
  });
  ctx.restore();
  return { ox, oy };
}
let IMG_ = null;

function sceneDock(ctx, u, IMG) {
  field(ctx, u);
  if (u < 19.9) { const c = launcherCam(u); launcher(ctx, u, IMG, c.cx, c.cy, c.s, 1 - c.fly, c.blur, 7); }
  // the dock rises in from below
  const k = springU(u, 19.6, SPRING.gentle);
  const out = E.inCubic(prog(u, 25.4, 26.2));
  const s = DOCK.s * (1 + 0.01 * (u - 20)) * logz(1, 2.6, out);
  const cy = lerp(H + 120, DOCK.y, k) - out * 260;
  const { ox, oy } = dockAt(ctx, u, W / 2 + out * 120, cy, s, 1 - out, 14 * (1 - k) + 12 * out);
  // the launcher's Firefox icon flies down into the dock slot (match on the icon)
  const fly = prog(u, 19.1, 20.1);
  if (fly > 0 && fly < 1) {
    const e = E.inOutCubic(fly);
    const c0 = launcherCam(19.1), sx = c0.cx + (71 - 310) * c0.s, sy = c0.cy + (109 - 260) * c0.s, tx = ox + S.slots[2] * s, ty = oy + (S.dockY - 2) * s;
    const x = lerp(sx, tx, e), y = lerp(sy, ty, e) - Math.sin(e * Math.PI) * 140;
    const sz = lerp(c0.s, s * 1.15, e);
    place(ctx, IMG.q7, x, y, sz, { sx: 54, sy: 92, sw: 34, sh: 34, alpha: 1 - E.inCubic(prog(fly, 0.75, 1)), shadow: true });
  }
  // the right-click menu springs open above Firefox (now at the front)
  const m = springU(u, 24.0, SPRING.snappy);
  if (m > 0 && out < 1) {
    const L = dockLayout(u), ix = ox + L.x[2] * s;
    const ms = 1.55 * lerp(0.86, 1, m);
    ctx.save(); ctx.globalAlpha = clamp(m * 2) * (1 - out);
    ctx.translate(ix + 70, oy - 10); ctx.scale(ms, ms);
    ctx.shadowColor = 'rgba(0,0,0,0.6)'; ctx.shadowBlur = 40; ctx.shadowOffsetY = 12;
    ctx.drawImage(IMG.menu, -IMG.menu.width / 2, -IMG.menu.height);
    ctx.restore();
  }
  caption(ctx, u, 'Drag to reorder. Right-click to pin.', 20.8, 25.3);
}

// ------------------------------------------------------------------ diamond wipe (wipe.rs, in canvas)
function wipeGeom(e) {
  const depth = Math.round(H * 0.055), mid = H / 2;
  const sm = (a, b, x) => { const t = clamp((x - a) / (b - a)); return t * t * (3 - 2 * t); };
  return {
    top: -depth + (mid + depth) * e, bottom: H + depth - (mid + depth) * e, depth,
    phase: 0.3 * e, glow: Math.min(1, e * 6) * (1 - sm(0.82, 1, e)),
  };
}
function toothPath(ctx, g, top) {
  const period = 2 * g.depth;
  const off = (-g.phase * period) % period;
  ctx.moveTo(-period * 2, top ? -10 : H + 10);
  for (let x = off - period * 2; x <= W + period * 2; x += period / 2) {
    const ph = Math.round((x - off) / (period / 2));
    const tip = ph % 2 !== 0;   // valley at multiples of the period, tip half way
    const y = top ? g.top + (tip ? g.depth : 0) : g.bottom - (tip ? g.depth : 0);
    ctx.lineTo(x, y);
  }
  ctx.lineTo(W + period * 2, top ? -10 : H + 10);
  ctx.closePath();
}
function edgeLine(ctx, g, top) {
  const period = 2 * g.depth, off = (-g.phase * period) % period;
  ctx.beginPath();
  for (let x = off - period * 2, i = 0; x <= W + period * 2; x += period / 2, i++) {
    const ph = Math.round((x - off) / (period / 2)), tip = ph % 2 !== 0;
    const y = top ? g.top + (tip ? g.depth : 0) : g.bottom - (tip ? g.depth : 0);
    if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
  }
}
function wipe(ctx, from, to, e, accent) {
  ctx.drawImage(from, 0, 0, W, H);
  if (e <= 0) return;
  if (e >= 1) { ctx.drawImage(to, 0, 0, W, H); return; }
  const g = wipeGeom(e);
  ctx.save();
  ctx.beginPath(); toothPath(ctx, g, true); toothPath(ctx, g, false); ctx.clip();
  ctx.drawImage(to, 0, 0, W, H);
  ctx.restore();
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

// ------------------------------------------------------------------ scene 5: keys + picker + wipe (26..34)
function keycap(ctx, label, x, y, w, u, t0) {
  const k = springU(u, t0 - 0.5, SPRING.gentle);
  if (k <= 0) return;
  const press = bump(u, t0 + 0.08, 0.22);
  const h = 140;
  ctx.save(); ctx.globalAlpha = clamp(k * 1.5);
  ctx.translate(x, y + (1 - k) * 50 + press * 8);
  ctx.shadowColor = 'rgba(0,0,0,0.6)'; ctx.shadowBlur = 30; ctx.shadowOffsetY = 14 - press * 8;
  rrect(ctx, -w / 2, -h / 2, w, h, 20); ctx.fillStyle = M.mix('#2a2420', '#5a3a1c', press); ctx.fill();
  ctx.shadowColor = 'transparent';
  ctx.lineWidth = 1.5; ctx.strokeStyle = `rgba(255,220,180,${0.18 + 0.5 * press})`; ctx.stroke();
  text(ctx, label, 0, 20, font(58, 600, UI), M.mix(C.white, C.gold, press), 'center');
  ctx.restore();
}

function desktop(ctx, u, IMG, wall, barImg = IMG.bar, barA = 1) {
  ctx.drawImage(wall, 0, 0, W, H);
  if (barA > 0) { ctx.save(); ctx.globalAlpha = barA; ctx.drawImage(barImg, 8, 8); ctx.restore(); }
}

function scenePicker(ctx, u, IMG) {
  const e = E.inOutCubic(prog(u, 30, 30 + 0.68 / P()));      // the app's own 0.68 s wipe
  // the desktop comes up behind the keys (the dock zooms out into it)
  const arrive = E.outCubic(prog(u, 25.6, 26.6));
  const cam = logz(1.35, 1.0, arrive);
  ctx.save();
  M.zoomAbout(ctx, cam, W / 2, H / 2);
  const tmp = S.wipeBuf.getContext('2d');
  wipe(tmp, IMG.sunset, IMG.lake, e, S.wallAccent.lake);
  ctx.drawImage(S.wipeBuf, 0, 0);
  ctx.drawImage(IMG.bar, 8, 8);
  ctx.restore();
  if (arrive < 1) { ctx.save(); ctx.globalAlpha = 1 - arrive; field(ctx, u); ctx.restore(); }
  // keys: Win + Alt + W
  const keysOut = E.inCubic(prog(u, 27.6, 28.2));
  if (keysOut < 1) {
    ctx.save(); ctx.globalAlpha = 1 - keysOut; ctx.translate(0, -keysOut * 40);
    keycap(ctx, 'Win', W / 2 - 300, H * 0.5, 220, u, 26.2);
    text(ctx, '+', W / 2 - 165, H * 0.5 + 18, font(52, 500, UI), C.dim, 'center');
    keycap(ctx, 'Alt', W / 2, H * 0.5, 200, u, 26.7);
    text(ctx, '+', W / 2 + 145, H * 0.5 + 18, font(52, 500, UI), C.dim, 'center');
    keycap(ctx, 'W', W / 2 + 270, H * 0.5, 140, u, 27.2);
    ctx.restore();
  }
  // the picker (real snapshots): slides in, selection steps from the sunset to the lake, closes
  const pin = springU(u, 27.7, SPRING.gentle);
  const pout = E.inCubic(prog(u, 29.7, 30.15));
  if (pin > 0 && pout < 1) {
    const step = E.inOutCubic(prog(u, 29.0, 29.45));
    const px = W / 2 + (1 - pin) * W * 0.6, py = H * 0.48;
    const ps = lerp(1.0, 0.94, pout);
    ctx.save(); ctx.globalAlpha = clamp(pin * 2) * (1 - pout);
    const dx = 76;
    place(ctx, IMG.walls0, px + step * dx, py, ps, { alpha: 1 - step, shadow: false });
    place(ctx, IMG.walls1, px - (1 - step) * dx, py, ps, { alpha: step, shadow: false });
    ctx.restore();
  }
  caption(ctx, u, 'Win + Alt + W. Pick a wallpaper.', 27.9, 29.7);
  caption(ctx, u, 'Every change, a diamond wipe.', 31.6, 33.6);
}

// ------------------------------------------------------------------ scene 6: settings (34..40)
function sceneSettings(ctx, u, IMG) {
  // the drawer drops down under the bar, as in the app; the camera glides to the toggles
  const style = u < 37 ? 'islands' : u < 38.4 ? 'edge' : 'islands';
  const barImg = { islands: IMG.bar, edge: IMG.edgeBar }[style];
  const drawerImg = style === 'edge' ? IMG.edgeDrawer : IMG.settings;
  const k = springU(u, 33.8, SPRING.snappy);
  // camera keys: [beat, [focusX, focusY, zoom]] in screen coords of the 1:1 desktop
  const dX = W / 2, dTop = 52;                 // drawer: centred under the bar
  const cam = springKeys(u, [
    [33.8, [W / 2, H / 2, 1.0]],
    [35.0, [dX + 120, dTop + 300, 2.0]],       // Start with Windows
    [36.7, [W / 2, 150, 1.55]],                // bar + style switcher
    [39.0, [W / 2, H / 2, 1.0]],
  ], SPRING.gentle);
  cam[0] = clamp(cam[0], W / (2 * cam[2]), W - W / (2 * cam[2]));
  cam[1] = clamp(cam[1], H / (2 * cam[2]), H - H / (2 * cam[2]));
  const end = E.inOutCubic(prog(u, 38.9, 39.75));
  ctx.save();
  // pull back into the dark field: the desktop becomes a card and recedes
  field(ctx, u, end);
  const card = logz(1, 0.34, end);
  ctx.translate(W / 2, lerp(H / 2, H * 0.30, end)); ctx.scale(card, card); ctx.translate(-W / 2, -H / 2);
  if (end > 0) { rrect(ctx, 0, 0, W, H, 40 * end / card); ctx.clip(); }
  ctx.save();
  ctx.translate(W / 2, H / 2); ctx.scale(cam[2], cam[2]); ctx.translate(-cam[0], -cam[1]);
  desktop(ctx, u, IMG, IMG.lake, barImg, 1);
  // style change: a quick squash on the bar
  ctx.save();
  const dy = lerp(-560, 0, k);
  ctx.globalAlpha = clamp(k * 2) * (1 - E.inCubic(prog(u, 38.8, 39.4)));
  ctx.drawImage(drawerImg, dX - drawerImg.width / 2, dTop + dy);
  // gold ring on the Start with Windows toggle
  const rp = prog(u, 35.6, 36.6);
  if (rp > 0 && rp < 1) {
    ctx.strokeStyle = C.peach; ctx.lineWidth = 2; ctx.globalAlpha = 0.9 * (1 - rp);
    ctx.beginPath(); ctx.arc(dX - 310 + 557, dTop + 300, 20 + 22 * E.outCubic(rp), 0, TAU); ctx.stroke();
  }
  ctx.restore();
  ctx.restore();
  ctx.restore();
  caption(ctx, u, 'Starts with Windows.', 35.2, 36.8);
  caption(ctx, u, 'Styled your way.', 37.0, 39.2);
}

// ------------------------------------------------------------------ scene 7: end card (40..44)
function sceneEnd(ctx, u, IMG) {
  field(ctx, u, 1);
  const k = springU(u, 39.75, SPRING.gentle);
  // the desktop card from the previous shot keeps receding behind the type
  const cardA = (1 - E.outCubic(prog(u, 39.75, 40.5))) * 0.9;
  if (cardA > 0) {
    ctx.save(); ctx.globalAlpha = cardA;
    const s = 0.34 * logz(1, 0.7, E.outCubic(prog(u, 40, 41.2)));
    ctx.translate(W / 2, H * 0.30 - 40 * prog(u, 40, 41.2)); ctx.scale(s, s); ctx.translate(-W / 2, -H / 2);
    rrect(ctx, 0, 0, W, H, 40 / s); ctx.clip();
    ctx.drawImage(IMG.lake, 0, 0, W, H); ctx.drawImage(IMG.bar, 8, 8);
    ctx.restore();
  }
  // the bar floats above the wordmark
  const bs = 0.62, bk = springU(u, 40.2, SPRING.gentle);
  place(ctx, IMG.bar, W / 2, H * 0.30 - (1 - bk) * 30, bs * (1 + 0.004 * (u - 40)), { alpha: bk });
  const starts = [...'Dynamio'].map((_, i) => 39.75 + i * 0.07);
  const zs = lerp(1.06, 1, k);
  ctx.save(); M.zoomAbout(ctx, zs, W / 2, H * 0.56);
  flareText(ctx, 'Dynamio', W / 2, H * 0.58, 220, 700, DISPLAY, starts, { align: 'center', u, track: -5, rise: 30 });
  ctx.restore();
  const words = 'Your desktop, reimagined.'.split(' ');
  ctx.save(); ctx.font = font(52, 500, UI);
  const ws = words.map((w) => ctx.measureText(w + ' ').width);
  let x = W / 2 - (ws.reduce((a, b) => a + b, 0) - ctx.measureText(' ').width) / 2;
  words.forEach((w, i) => {
    const s0 = 41.0 + i * 0.3, q = E.outCubic(prog(u, s0, s0 + 0.8));
    if (q > 0) {
      const heat = 1 - E.outCubic(prog(u, s0, s0 + 1.6));
      ctx.globalAlpha = q; ctx.shadowColor = `rgba(255,190,90,${0.8 * heat})`; ctx.shadowBlur = 24 * heat;
      ctx.fillStyle = M.mix(C.dim, C.gold, heat * 0.9); ctx.textAlign = 'left';
      ctx.fillText(w, x, H * 0.58 + 110 + (1 - q) * 20);
    }
    x += ws[i];
  });
  ctx.restore();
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

M.film({
  fonts: [font(100, 700, DISPLAY), font(40, 500, UI)],
  images: {
    bar: 'assets/snaps/islands-bar.png', edgeBar: 'assets/snaps/edge-bar.png',
    media: 'assets/snaps/media-drawer.png', system: 'assets/snaps/system-drawer.png',
    l0: 'assets/snaps/launcher0-drawer.png', q2: 'assets/snaps/q2-drawer.png', q5: 'assets/snaps/q5-drawer.png', q7: 'assets/snaps/q7-drawer.png',
    settings: 'assets/snaps/islands-drawer.png', edgeDrawer: 'assets/snaps/edge-drawer.png',
    dock: 'assets/snaps/dock-dock.png', menu: 'assets/snaps/dockmenu-menu.png',
    walls0: 'assets/snaps/walls0-walls.png', walls1: 'assets/snaps/walls1-walls.png',
    sunset: 'assets/walls/sunset.jpg', lake: 'assets/walls/lake.jpg',
  },
  hits: HITS,
  samples: 8,
  init(ctx, IMG) {
    IMG_ = IMG;
    prepare(IMG);
    S.wipeBuf = canvasOf(W, H);
    const g = canvasOf(W + 256, H + 256), gc = g.getContext('2d'), id = gc.createImageData(g.width, g.height);
    const r = M.mulberry32(42);
    for (let i = 0; i < id.data.length; i += 4) { const v = r() * 255; id.data[i] = id.data[i + 1] = id.data[i + 2] = v; id.data[i + 3] = 255; }
    gc.putImageData(id, 0, 0); S.grain = g;
  },
  draw(ctx, u, t, IMG) {
    if (u < 8) sceneBar(ctx, u, IMG);
    else if (u < 13.7) sceneMediaSystem(ctx, u, IMG);
    else if (u < 19.6) sceneLauncher(ctx, u, IMG);
    else if (u < 25.6) sceneDock(ctx, u, IMG);
    else if (u < 33.8) scenePicker(ctx, u, IMG);
    else if (u < 39.75) sceneSettings(ctx, u, IMG);
    else sceneEnd(ctx, u, IMG);
  },
  post,
});
