// Leasing Atlántida: satin ribbons in the brand red and silver sweep slowly
// along the window edges, like the swooshes on leasingatlantida.com, while
// the extruded "L" mark floats in the lower-right corner with a breathing
// glow and fine motes of light rise past it. A pixel scene (draw(g, t)).
//
// Brand palette from leasingatlantida.com: UI red #D9272E, gray #77777A,
// logo gradient #C12333 -> #AD212F -> #A1202D.

const SKY = '#1b1315';
const PAL = {
  red: { back: '#430e14', dark: '#7a1620', mid: '#c8242e', light: '#ff7276', rim: '#ff9fa2' },
  silver: { back: '#262123', dark: '#453f41', mid: '#7f7b7d', light: '#e6e1e2', rim: '#f6f2f2' },
};

// The isotipo, traced from the logo SVG in its own units (53.1 x 46.8).
const MARK_W = 53.1, MARK_H = 46.8;
const MARK = path()
  .moveTo(1.5, 0).curveTo(0.7, 0, 0, 0.7, 0, 1.5).lineTo(0, 26.7)
  .curveTo(0, 38.9, 7.8, 46.8, 20, 46.8).lineTo(30.4, 46.8)
  .curveTo(31.2, 46.8, 31.9, 46.1, 31.9, 45.3).lineTo(31.9, 32.9)
  .curveTo(31.9, 32.1, 31.2, 31.4, 30.4, 31.4).lineTo(23.8, 31.4)
  .curveTo(23, 31.4, 19, 31.3, 19, 26.6).lineTo(19, 1.6)
  .curveTo(19, 0.7, 18.3, 0, 17.4, 0).close()
  .moveTo(22.8, 6.8).curveTo(21.9, 6.8, 21.3, 7.5, 21.3, 8.3).lineTo(21.3, 22.5)
  .curveTo(21.3, 23.3, 22, 24, 22.8, 24).lineTo(30.4, 24)
  .curveTo(31.3, 24, 34.2, 24.1, 34.2, 28.8).lineTo(34.2, 45.2)
  .curveTo(34.2, 46.1, 34.9, 46.7, 35.7, 46.7).lineTo(51.6, 46.7)
  .curveTo(52.5, 46.7, 53.1, 46, 53.1, 45.2).lineTo(53.1, 26.9)
  .curveTo(53.1, 14.7, 45.3, 6.8, 33.1, 6.8).close();

// Builds an SVG path string into a path() builder (M L H V C S Z, absolute
// and relative) and returns it with its bounds [x0, y0, x1, y1].
function svgPath(d) {
  const tok = d.match(/[a-zA-Z]|-?(?:\d*\.\d+|\d+\.?)/g), p = path(), box = [1e9, 1e9, -1e9, -1e9];
  let i = 0, cmd = '', x = 0, y = 0, sx = 0, sy = 0, cx = 0, cy = 0, open = false;
  const num = () => parseFloat(tok[i++]);
  const see = (px, py) => {
    box[0] = Math.min(box[0], px); box[1] = Math.min(box[1], py);
    box[2] = Math.max(box[2], px); box[3] = Math.max(box[3], py);
  };
  while (i < tok.length) {
    if (/[a-zA-Z]/.test(tok[i])) cmd = tok[i++];
    const rel = cmd === cmd.toLowerCase(), C = cmd.toUpperCase();
    const ox = rel ? x : 0, oy = rel ? y : 0;
    if (C === 'Z') {
      p.close(); open = false; x = cx = sx; y = cy = sy;
      if (i < tok.length && !/[a-zA-Z]/.test(tok[i])) break;
      continue;
    }
    if (C === 'M') {
      if (open) p.close();
      x = sx = ox + num(); y = sy = oy + num(); p.moveTo(x, y); open = true;
      cmd = rel ? 'l' : 'L';
    } else if (C === 'L') { x = ox + num(); y = oy + num(); p.lineTo(x, y); }
    else if (C === 'H') { x = ox + num(); p.lineTo(x, y); }
    else if (C === 'V') { y = oy + num(); p.lineTo(x, y); }
    else if (C === 'C' || C === 'S') {
      let x1, y1;
      if (C === 'C') { x1 = ox + num(); y1 = oy + num(); } else { x1 = 2 * x - cx; y1 = 2 * y - cy; }
      const x2 = ox + num(), y2 = oy + num();
      x = ox + num(); y = oy + num();
      p.curveTo(x1, y1, x2, y2, x, y); see(x1, y1); see(x2, y2);
      cx = x2; cy = y2; see(x, y);
      continue;
    } else break;
    cx = x; cy = y; see(x, y);
  }
  return { p, box };
}

// The "Leasing Atlántida" wordmark, traced from the same logo SVG.
const WORD = svgPath('M260.1,46l10.4-30.3c1.4-4.1,3.4-5.7,6.4-5.7c2.9,0,5,1.8,6.3,5.7L293.4,46h-8.8l-2.4-8.1H271l-2.3,8.1H260.1z M280.2,31.4l-3.7-12.6l-3.6,12.6H280.2z M322.4,10v27.5c0,1.9,0.8,2.8,2.8,2.8c0.8,0,1.5-0.1,2.3-0.3l0.8,5.8c-1.6,0.3-3.6,0.6-5.2,0.6c-6,0-8.5-2.6-8.5-7.9V10H322.4z M330.2,37.4c0-4.9,2.2-7.9,7.8-8.8c2.7-0.4,5.1-0.5,7.7-0.6c0-2.5-1.3-3.4-4.2-3.4c-3.3,0-7.1,0.4-9.8,0.7l-0.6-5.9c2.8-0.5,6.9-1.1,10.9-1.1c6.2,0,11.3,1.8,11.3,9v11c0,1.9-0.1,3.5-0.2,5.4c-3.3,2-7.4,2.7-12.2,2.7C333.3,46.3,330.2,43.4,330.2,37.4 M345.7,33.1c-1.7,0.1-3.6,0.2-5.1,0.6c-1.9,0.5-2.7,1.1-2.7,3.7c0,2.3,1.4,3,3.8,3c1.2,0,2.6-0.1,3.9-0.5c0.1-1.1,0.2-2.4,0.2-3.7V33.1z M345.1,15.4h-5.9l4-6.8h7.8L345.1,15.4z M367.1,46h-7.8V26.4c0-1.9,0.1-3.5,0.2-5.4c3.3-1.9,7.6-2.7,12.1-2.7c10.1,0,11.2,4.3,11.2,10.4V46H375V29.3c0-3.3-0.6-4.7-4.4-4.7c-1.2,0-2.5,0.2-3.4,0.5c-0.1,1.1-0.2,2.4-0.2,3.7V46z M406.9,12.2c0-2.8,1-3.9,4.2-3.9c3.2,0,4.2,1.1,4.2,3.9c0,2.8-1,3.9-4.2,3.9C408,16.1,406.9,15,406.9,12.2 M407.2,18.3h7.9V46h-7.9V18.3z M437.2,10h7.8v28.3c0,1.9-0.1,3.5-0.2,5.4c-3.1,1.9-7.4,2.7-11.2,2.7c-9.2,0-13.1-3.3-13.1-14c0-10.6,3.9-14,12.3-14c1.4,0,3,0.1,4.4,0.4V10z M434.2,24.6c-5.7,0-5.9,3.3-5.9,7.7c0,3.9,0.2,7.8,5.2,7.8c1.2,0,2.6-0.2,3.5-0.5c0.1-1.1,0.2-2.4,0.2-3.7V25C436.3,24.8,435.1,24.6,434.2,24.6 M449.9,37.4c0-4.9,2.2-7.9,7.8-8.8c2.7-0.4,5.1-0.5,7.8-0.6c0-2.5-1.3-3.4-4.2-3.4c-3.3,0-7.1,0.4-9.8,0.7l-0.6-5.9c2.8-0.5,6.9-1.1,10.9-1.1c6.2,0,11.3,1.8,11.3,9v11c0,1.9-0.1,3.5-0.2,5.4c-3.3,2-7.4,2.7-12.2,2.7C453,46.3,449.9,43.4,449.9,37.4 M465.4,33.1c-1.7,0.1-3.6,0.2-5.1,0.6c-1.9,0.5-2.7,1.1-2.7,3.7c0,2.3,1.4,3,3.8,3c1.2,0,2.6-0.1,3.9-0.5c0.1-1.1,0.2-2.4,0.2-3.7V33.1z M396.1,10v8.3h6.8v6.5h-6.8v12.7c0,1.9,0.8,2.8,2.8,2.8c0.8,0,1.6,0,2.5-0.1l0.6,5.6c-1.6,0.3-3.6,0.6-5.2,0.6c-6,0-8.5-2.6-8.5-7.9V10H396.1z M303.6,10v8.3h6.8v6.5h-6.8v12.7c0,1.9,0.8,2.8,2.8,2.8c0.8,0,1.6,0,2.5-0.1l0.6,5.6c-1.6,0.3-3.6,0.6-5.2,0.6c-6,0-8.5-2.6-8.5-7.9V10H303.6z M139.9,17.6c-4.1,0-8.3,0.6-11.1,1.1l0.6,6.1c2.8-0.4,6.6-0.8,10-0.8c3,0,4.3,0.9,4.3,3.5c-2.7,0.1-5.2,0.2-7.9,0.7c-5.7,0.9-8,4-8,9c0,6.1,3.1,9.1,11,9.1c4.9,0,9.1-0.7,12.5-2.7c0.2-1.9,0.2-3.5,0.2-5.5V26.8C151.6,19.4,146.3,17.6,139.9,17.6 M143.7,35.9c0,1.3,0,2.6-0.2,3.8c-1.3,0.5-2.7,0.5-4,0.5c-2.5,0-3.9-0.7-3.9-3c0-2.6,0.8-3.3,2.8-3.8c1.6-0.4,3.5-0.5,5.2-0.6V35.9z M82.9,34.8V9.4h-8.5v27.4c0,8.9,6.2,9.3,12.9,9.3c2.2,0,7.2-0.2,9.7-0.3V39h-9.8C83.6,39,82.9,38.2,82.9,34.8 M112.2,17.6c-9.4,0-12.6,4.2-12.6,14.3c0,8.3,2.5,14.4,12.1,14.4c5.5,0,9.5-0.6,12.4-1.1l-0.7-6.1c-2.9,0.4-6.3,0.8-10.1,0.8c-3.7,0-5.5-0.8-5.7-4.1l4.3-0.2c3.8-0.2,9.5-0.8,12.7-1.4c0.1-0.8,0.1-1.6,0.1-2.4C124.5,23.1,122.5,17.6,112.2,17.6 M116.5,29.5c-1.3,0.2-3.7,0.4-5.3,0.5l-3.9,0.2c0-3.6,0.6-6.3,4.9-6.3c3.2,0,4.3,1.6,4.3,4.7C116.5,28.9,116.5,29.3,116.5,29.5 M168.4,28.8c-2.2-0.8-4.6-1.1-4.6-3c0-1.9,2.6-1.9,4.8-1.9c2.6,0,4.9,0.4,7.2,0.9l0.8-5.8c-3.7-0.9-6.5-1.3-10.6-1.3c-5.6,0-10.1,1.9-10.1,8.4c0,6,4.6,7.7,8.8,9c2,0.6,4.1,0.8,4.1,2.9c0,2.2-2.8,2.1-4.8,2.1c-2.1,0-5.8-0.5-7.8-0.9l-0.8,6c2.9,0.8,6.9,1.3,10.3,1.3c6.2,0,11.1-1.9,11.1-8.7C176.9,31.3,173,30.3,168.4,28.8 M207,17.6c-4.6,0-9,0.8-12.4,2.7c-0.2,1.9-0.2,3.5-0.2,5.5V46h8V28.4c0-1.3,0-2.6,0.2-3.7c0.9-0.3,2.2-0.6,3.5-0.6c3.9,0,4.5,1.4,4.5,4.8v17h8V28.3C218.4,22,217.3,17.6,207,17.6 M247,20.4c-3.1-1.9-7.6-2.7-11.5-2.7c-9.2,0-13.4,3.3-13.4,14c0,10.6,4,14,12.6,14c1.4,0,3.1-0.2,4.5-0.4v0.4c0,3-1.6,4.5-4.8,4.5c-0.4,0-2.5,0-2.8,0v6.4c0.5,0,2.9,0,3.9,0c6.4,0,11.7-1.8,11.7-9.3V25.9C247.2,23.9,247.1,22.3,247,20.4 M239.2,38.9c-0.9,0.3-2.1,0.4-3.1,0.4c-5.8,0-6-3.4-6-7.6c0-3.7,0.4-7.7,5.4-7.7c1.3,0,2.7,0.2,3.5,0.5c0.1,1.1,0.2,2.5,0.2,3.8V38.9z M185.4,6.8c-3.5,0-4.6,1.2-4.6,4.3c0,3.1,1.1,4.3,4.6,4.3c3.5,0,4.6-1.2,4.6-4.3C190.1,8,188.9,6.8,185.4,6.8 M181.4,46h8.1V18h-8.1V46z');

// The motto, as on the site's banner: "Crece con los grandes en Leasing".
const SOFT = '#d9cfd0', BRAND = '#ff4a52';
const MOTTO = [['Crece con los ', SOFT], ['grandes', BRAND, true], [' en ', SOFT], ['Leasing', '#ffffff', true]];

// Ribbons, far to near. p: four Bezier control points as shares of the
// window (x, y pairs); w: half-width as a share of min(W, H); depth: how far
// the color sinks toward the sky; span/spin/ph: the satin twist along the
// ribbon, its drift speed and phase.
const RIBBONS = [
  { p: [-.15, .34, .04, .12, .2, .03, .44, -.12], w: .03, depth: .6, pal: 'silver', span: 2.2, spin: .07, ph: 1.3 },
  { p: [.62, -.15, .8, .04, .96, .14, 1.15, .42], w: .028, depth: .55, pal: 'red', span: 2.6, spin: .09, ph: 4.0 },
  { p: [-.15, .8, .25, .64, .55, 1.04, 1.15, .84], w: .05, depth: .3, pal: 'silver', span: 2.4, spin: .1, ph: 2.2 },
  { p: [-.12, 1.12, .05, .72, .1, .45, -.08, .1], w: .04, depth: .15, pal: 'red', span: 3.0, spin: .12, ph: 5.1 },
  { p: [-.2, 1.02, .2, .8, .6, .98, 1.2, .58], w: .075, depth: 0, pal: 'red', span: 2.8, spin: .11, ph: .4 },
];

const SEG = 44;
// Light from the upper left and in front of the window (x, y, toward viewer).
const LX = -.4, LY = -.55, LZ = .73;

// Colors that need the helpers are built on the first frame.
let C = null;
function colors() {
  if (C) return C;
  C = { sky: rgb(SKY), pal: {}, extrude: [] };
  for (const k in PAL) {
    const p = PAL[k];
    C.pal[k] = { back: rgb(p.back), dark: rgb(p.dark), mid: rgb(p.mid), light: rgb(p.light), rim: p.rim };
  }
  const deep = rgb('#2e070b'), side = rgb('#8c1a23');
  for (let k = 0; k < 9; k++) C.extrude.push(hex(mix(deep, side, k / 8)));
  return C;
}

const xs = [], ys = [], nx = [], ny = [], ws = [], fs = [], ps = [];

function ribbon(g, r, i, t, W, H) {
  const pal = C.pal[r.pal];
  // Control points wander slowly so each ribbon breathes on its own.
  const c = [];
  for (let k = 0; k < 4; k++) {
    const amp = k === 0 || k === 3 ? .02 : .06;
    c.push(r.p[k * 2] * W + amp * W * noise(i * 7.1 + k, t * .035));
    c.push(r.p[k * 2 + 1] * H + amp * H * noise(i * 3.3 + k, t * .03 + 9));
  }
  const half = Math.min(W, H) * r.w;
  for (let s = 0; s <= SEG; s++) {
    const u = s / SEG, m = 1 - u;
    const b0 = m * m * m, b1 = 3 * m * m * u, b2 = 3 * m * u * u, b3 = u * u * u;
    xs[s] = b0 * c[0] + b1 * c[2] + b2 * c[4] + b3 * c[6];
    ys[s] = b0 * c[1] + b1 * c[3] + b2 * c[5] + b3 * c[7];
    const dx = 3 * m * m * (c[2] - c[0]) + 6 * m * u * (c[4] - c[2]) + 3 * u * u * (c[6] - c[4]);
    const dy = 3 * m * m * (c[3] - c[1]) + 6 * m * u * (c[5] - c[3]) + 3 * u * u * (c[7] - c[5]);
    const len = Math.hypot(dx, dy) || 1;
    nx[s] = -dy / len; ny[s] = dx / len;
    ps[s] = r.ph + r.span * u + t * r.spin;
    fs[s] = Math.cos(ps[s]);
    ws[s] = half * (.6 + .4 * Math.sin(Math.PI * u)) * fs[s];
  }
  // A glint that travels along the ribbon every ~40 s.
  const glint = ((t * .035 + r.ph * .13) % 1.6) - .3;
  for (let s = 0; s < SEG; s++) {
    const f = (fs[s] + fs[s + 1]) / 2, u = (s + .5) / SEG;
    // The ribbon turns by phi about its centerline: its 3D normal leans
    // from the screen normal toward the 2D edge normal as it turns.
    const phi = (ps[s] + ps[s + 1]) / 2;
    const dot = -Math.sin(phi) * (nx[s] * LX + ny[s] * LY) + Math.cos(phi) * LZ;
    const lam = clamp(f >= 0 ? dot : -dot, 0, 1);
    let col;
    if (f >= 0) {
      const spec = Math.exp(-((u - glint) * (u - glint)) / .004);
      col = mix(pal.dark, pal.mid, lam);
      col = mix(col, pal.light, clamp((lam - .72) * 2.2, 0, 1) + spec * .5 * lam);
    } else {
      col = mix(pal.back, pal.dark, lam);
    }
    col = mix(col, C.sky, r.depth);
    // Overlap the next quad by a pixel so no seam shows between them.
    const e = s + 1, ox = ny[e] * 1.2, oy = -nx[e] * 1.2;
    g.poly([
      xs[s] + nx[s] * ws[s], ys[s] + ny[s] * ws[s],
      xs[e] + nx[e] * ws[e] + ox, ys[e] + ny[e] * ws[e] + oy,
      xs[e] - nx[e] * ws[e] + ox, ys[e] - ny[e] * ws[e] + oy,
      xs[s] - nx[s] * ws[s], ys[s] - ny[s] * ws[s],
    ], hex(col), 1);
  }
  // A thin satin rim on the leading edge.
  const rim = [];
  for (let s = 0; s <= SEG; s++) rim.push(xs[s] + nx[s] * ws[s], ys[s] + ny[s] * ws[s]);
  g.polyline(rim, pal.rim, .3 * (1 - r.depth), 1);
}

function motes(g, t, W, H, near) {
  const span = H + 40;
  for (let i = 0; i < 120; i++) {
    const h = hash(i, 1), layer = h < .55 ? 0 : h < .88 ? 1 : 2;
    if ((layer === 2) !== near) continue;
    const v = [5, 9, 15][layer], r = [1, 1.6, 2.4][layer];
    const y = span - ((hash(i, 2) * span + t * v) % span) - 20;
    const x = hash(i, 3) * W + 24 * noise(i * 1.7, t * .06);
    const edge = smoothstep(.1, .32, Math.abs(x / W - .5));
    const tw = .5 + .5 * Math.sin(t * (.5 + hash(i, 4)) + i * 2.3);
    const a = [.4, .6, .85][layer] * (.35 + .65 * tw) * (.25 + .75 * edge);
    g.circle(x, y, r, layer === 2 ? '#ffb4b7' : '#e9dcdd', a);
    if (layer > 0 && tw > .6) g.glow(x, y, r * 7, '#ff6f73', .3 * a);
  }
}

// One line of monospace text in colored parts, centered on x.
function line(g, x, y, parts, size, alpha) {
  const adv = size * .6;
  let n = 0;
  for (const [s] of parts) n += s.length;
  let at = x - n * adv / 2;
  for (const [s, col, bold] of parts) {
    const word = s.trim(), lead = s.length - s.trimStart().length;
    const mid = at + (lead + word.length / 2) * adv;
    g.text(mid + 1, y + 1, word, '#000000', .55 * alpha, size, !!bold);
    g.text(mid, y, word, col, alpha, size, !!bold);
    at += s.length * adv;
  }
}

// The wordmark and the motto at the center of the window: every 40 s they
// rise into view over 3 s, stay about 8 s and drift up out of view over 3 s.
const CYCLE = 40;
function brand(g, t, W, H) {
  const u = t % CYCLE;
  const a = smoothstep(4, 7, u) * (1 - smoothstep(15, 18, u));
  if (a < .005) return;
  const m = Math.min(W, H);
  const ww = clamp(W * .36, 240, 560);              // wordmark width
  const [x0, y0, x1, y1] = WORD.box, ws = ww / (x1 - x0), wh = (y1 - y0) * ws;
  const fs = clamp(m * .028, 13, 24), gap = fs * 1.6;
  const rise = (u < 11 ? 1 : -1) * (1 - a) * 10;
  const wy = H / 2 - (wh + gap) / 2 + rise;
  for (const [dx, col, k] of [[1.5, '#000000', .45], [0, '#f6f1f1', 1]]) {
    g.save();
    g.translate(W / 2 - ww / 2 + dx, wy + dx);
    g.scale(ws);
    g.translate(-x0, -y0);
    WORD.p.fill(col, k * a);
    g.restore();
  }
  line(g, W / 2, wy + wh + gap, MOTTO, fs, a);
}

// The isotipo, floating in the lower-right corner.
function mark(g, t, W, H) {
  const size = clamp(Math.min(W, H) * .2, 80, 210); // height in pixels
  const s = size / MARK_H;
  const cx = W * .865 + 6 * noise(3.1, t * .05);
  const cy = H * .79 + 4 * Math.sin(t * .7);
  const breath = .5 + .5 * Math.sin(t * .5);
  g.glow(cx, cy, size * 1.7, '#d9272e', .14 + .1 * breath);
  g.save();
  g.translate(cx, cy);
  g.rotate(.03 * noise(7.7, t * .04));
  g.scale(s);
  g.translate(-MARK_W / 2, -MARK_H / 2);
  // Extrusion: darker copies stacked behind the face, toward the lower right.
  for (let k = 8; k >= 1; k--) {
    g.save();
    g.translate(k * .42, k * .42);
    MARK.fill(C.extrude[8 - k]);
    g.restore();
  }
  MARK.fillGradient(165, '#e2262f', '#a1202d');
  // A soft sheen whose direction turns slowly across the face.
  MARK.fillGradient(135 + 45 * Math.sin(t * .15), '#ffd0d2', '#ffd0d200', .05 + .09 * breath);
  MARK.stroke('#ff8f93', .5, .35);
  g.restore();
}

SCENES['leasing-atlantida'] = {
  draw(g, t) {
    const W = g.width, H = g.height, M = Math.max(W, H);
    colors();
    g.glow(W * .02, H * .04, M * .4, '#d9272e', .07);
    g.glow(W * .9, H * .88, M * .45, '#d9272e', .1);
    for (let i = 0; i < 3; i++) ribbon(g, RIBBONS[i], i, t, W, H);
    motes(g, t, W, H, false);
    for (let i = 3; i < RIBBONS.length; i++) ribbon(g, RIBBONS[i], i, t, W, H);
    mark(g, t, W, H);
    motes(g, t, W, H, true);
    brand(g, t, W, H);
  },
};
