// Pixel-art isometric engine shared by the artboards; build.mjs inlines it.
// World units: 1 tile = 32x16 px. x grows right-down, y grows left-down, z is in px.
const Office = (() => {
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const mk = (w, h) => { const c = document.createElement('canvas'); c.width = w; c.height = h; const g = c.getContext('2d'); g.imageSmoothingEnabled = false; return g; };
  const rgb = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16));
  const mix = (a, b, t) => { const A = rgb(a), B = rgb(b); return '#' + A.map((v, i) => Math.round(v + (B[i] - v) * t).toString(16).padStart(2, '0')).join(''); };
  const dk = (c, t = .25) => mix(c, '#1c1038', t);
  const lt = (c, t = .25) => mix(c, '#fff4d6', t);

  // ---- crisp primitives -------------------------------------------------
  function poly(g, pts, col) {
    g.fillStyle = col;
    const ys = pts.map(p => p[1]), y0 = Math.ceil(Math.min(...ys) - .5), y1 = Math.ceil(Math.max(...ys) - .5);
    for (let y = y0; y < y1; y++) {
      const yc = y + .5, xs = [];
      pts.forEach((a, i) => { const b = pts[(i + 1) % pts.length]; if ((a[1] <= yc) !== (b[1] <= yc)) xs.push(a[0] + (yc - a[1]) / (b[1] - a[1]) * (b[0] - a[0])); });
      xs.sort((a, b) => a - b);
      for (let i = 0; i + 1 < xs.length; i += 2) { const a = Math.ceil(xs[i] - .5), b = Math.ceil(xs[i + 1] - .5); if (b > a) g.fillRect(a, y, b - a, 1); }
    }
  }
  function line(g, a, b, col) {
    g.fillStyle = col;
    const n = Math.max(Math.abs(b[0] - a[0]), Math.abs(b[1] - a[1]), 1);
    for (let i = 0; i <= n; i++) g.fillRect(Math.floor(a[0] + (b[0] - a[0]) * i / n), Math.floor(a[1] + (b[1] - a[1]) * i / n), 1, 1);
  }
  class Iso {
    constructor(g, ox, oy) { this.g = g; this.ox = ox; this.oy = oy; }
    p(x, y, z = 0) { return [this.ox + (x - y) * 16, this.oy + (x + y) * 8 - z]; }
    flat(x, y, w, d, z, c) { poly(this.g, [this.p(x, y, z), this.p(x + w, y, z), this.p(x + w, y + d, z), this.p(x, y + d, z)], c); }
    // plane facing left-down (constant y) and plane facing right-down (constant x)
    L(x0, x1, y, z0, z1, c) { poly(this.g, [this.p(x0, y, z1), this.p(x1, y, z1), this.p(x1, y, z0), this.p(x0, y, z0)], c); }
    R(y0, y1, x, z0, z1, c) { poly(this.g, [this.p(x, y1, z1), this.p(x, y0, z1), this.p(x, y0, z0), this.p(x, y1, z0)], c); }
    box(x, y, z, w, d, h, c, o = {}) {
      this.L(x, x + w, y + d, z, z + h, o.l || dk(c, .16));
      this.R(y, y + d, x + w, z, z + h, o.r || dk(c, .36));
      this.flat(x, y, w, d, z + h, o.t || c);
      if (!o.plain && (w > .3 || d > .3)) {
        const e = lt(o.t || c, .35);
        line(this.g, this.p(x, y + d, z + h), this.p(x + w, y + d, z + h), e);
        line(this.g, this.p(x + w, y + d, z + h), this.p(x + w, y, z + h), e);
      }
    }
  }

  // ---- people: layered, every part takes its own colour --------------------
  const SKIN = ['#ffe0c2', '#f6c79b', '#e0a070', '#b8764a', '#8a5234', '#5c3524'];
  const HAIR = ['#2b2230', '#5a3524', '#9a5a2c', '#e0a840', '#c8482c', '#b8b4c8', '#e06aa0', '#4a8ad8'];
  const CLOTH = ['#e2543f', '#f0a030', '#58a860', '#3a9ab0', '#4a68d0', '#8a58c8', '#e0e0ec', '#3a3a52'];
  const PW = 34, PH = 46, cache = new Map();
  function person(look, pose = 'idle', f = 0, back = false, flip = false) {
    const key = JSON.stringify(look) + pose + f + back + flip;
    if (cache.has(key)) return cache.get(key);
    const px = new Array(PW * PH).fill(null);
    const r = (x, y, w, h, c) => { for (let j = y; j < y + h; j++) for (let i = x; i < x + w; i++) if (i >= 0 && j >= 0 && i < PW && j < PH) px[j * PW + i] = c; };
    const { skin, hair, hairCol, top, topCol, legCol, fem, face = 'normal', acc = [] } = look;
    const sk = skin, skD = mix(dk(sk, .16), '#d04828', .12), hc = hairCol, hD = dk(hc, .3), hL = lt(hc, .28);
    const tc = topCol, tD = dk(tc, .24), tL = lt(tc, .25), lc = legCol, lD = dk(lc, .25);
    const sit = pose === 'type' || pose === 'sit' || pose === 'raise-sit';
    const bob = (pose === 'idle' || sit || pose === 'cup') && f % 2 ? 1 : 0;
    const Y = (sit ? 3 : 0) + (pose === 'walk' && f % 2 ? -1 : 0) + bob;
    const sleeve = top === 'remera' || top === 'overol' ? sk : tc, sleeveD = sleeve === sk ? skD : tD;

    // hair that falls behind the body
    if (hair === 'largo') { r(8, 10 + Y, 17, 17, hD); r(9, 27 + Y, 14, 1, hD); }
    if (hair === 'coleta' && !back) { r(5, 10 + Y, 4, 8, hc); r(4, 12 + Y, 3, 8, hc); r(4, 18 + Y, 2, 4, hD); }
    // legs
    const skirt = top === 'vestido';
    if (sit) { r(12, 33, 9, 4, skirt ? tD : lc); r(12, 36, 9, 1, skirt ? tD : lD); }
    else {
      const a = pose === 'walk' ? [0, -2, 0, 0][f % 4] : 0, b = pose === 'walk' ? [0, 0, 0, -2][f % 4] : 0;
      const ax = pose === 'walk' ? [1, 0, -1, 0][f % 4] : 0, leg = skirt ? sk : lc, legD = skirt ? skD : lD, shoe = '#3a2c3c';
      r(12, 30, 9, 3, lc);
      r(12 + ax, 32, 4, 7 + a, leg); r(12 + ax, 32, 1, 7 + a, legD); r(12 + ax, 39 + a, 5, 2, shoe); r(12 + ax, 39 + a, 5, 1, lt(shoe, .2));
      r(17 - ax, 32, 4, 7 + b, leg); r(17 - ax, 32, 1, 7 + b, legD); r(17 - ax, 39 + b, 5, 2, shoe); r(17 - ax, 39 + b, 5, 1, lt(shoe, .2));
      if (skirt) { r(11, 30, 11, 3, tc); r(10, 33, 13, 2, tc); r(10, 34, 13, 1, tD); }
    }
    // torso
    r(11, 22 + Y, 11, 9, tc); r(11, 22 + Y, 2, 9, tD); r(12, 30 + Y, 9, 1, tD); r(17, 23 + Y, 4, 1, tL);
    if (fem) { px[(27 + Y) * PW + 11] = null; px[(27 + Y) * PW + 21] = null; px[(26 + Y) * PW + 21] = null; px[(26 + Y) * PW + 11] = null; }
    r(15, 21 + Y, 4, 2, skD);
    if (!back) {
      if (top === 'camisa') { r(14, 22 + Y, 6, 2, '#ffffff'); r(16, 22 + Y, 2, 1, skD); r(16, 23 + Y, 2, 6, look.tie || '#d04040'); r(17, 28 + Y, 1, 2, look.tie || '#d04040'); }
      if (top === 'saco') { r(14, 22 + Y, 6, 5, '#f4f0ea'); r(15, 27 + Y, 4, 1, '#f4f0ea'); r(16, 23 + Y, 2, 5, look.tie || '#d04040'); r(13, 22 + Y, 1, 5, tL); r(20, 22 + Y, 1, 5, tL); r(17, 29 + Y, 1, 1, '#f0d070'); }
      if (top === 'buzo') { r(12, 21 + Y, 10, 2, tL); r(15, 22 + Y, 4, 1, tD); r(15, 24 + Y, 1, 3, '#f4f0ea'); r(18, 24 + Y, 1, 3, '#f4f0ea'); r(14, 28 + Y, 6, 2, tD); }
      if (top === 'bata') { r(15, 22 + Y, 4, 9, look.tie || '#58a8b8'); r(14, 22 + Y, 1, 9, '#c8c4d8'); r(19, 22 + Y, 1, 9, '#c8c4d8'); r(20, 26 + Y, 1, 2, '#d04040'); }
      if (top === 'overol') { r(13, 25 + Y, 7, 6, lc); r(13, 22 + Y, 1, 3, lc); r(19, 22 + Y, 1, 3, lc); r(15, 26 + Y, 3, 2, lD); }
      if (top === 'vestido') { r(14, 22 + Y, 6, 1, tL); r(12, 29 + Y, 9, 1, tL); }
    } else if (top === 'buzo') r(12, 21 + Y, 9, 4, tD);
    // arms
    const arm = (x, y, h) => { r(x, y, 3, h, sleeve); r(x, y, 1, h, sleeveD); if (sleeve === sk) { r(x, y, 3, 3, tc); r(x, y, 1, 3, tD); } r(x, y + h, 3, 2, sk); };
    if (pose === 'type' || pose === 'sit') {
      const u = pose === 'type' ? f % 2 : 0, ay = 28 + Y;
      if (back) { r(8, 23 + Y, 3, 5, tc); r(22, 23 + Y, 3, 5, tc); r(8, 23 + Y, 1, 5, tD); }
      else {
        r(9, 23 + Y, 3, 5, tc); r(9, 23 + Y, 1, 5, tD); r(21, 23 + Y, 3, 5, tc);
        r(11, ay - u, 5, 2, sleeve); r(16, ay - u, 2, 2, sk); r(19, ay - 1 + u, 3, 2, sleeve); r(21, ay + u, 2, 2, sk);
      }
    } else {
      const sw = pose === 'walk' ? [1, 0, -1, 0][f % 4] : 0;
      arm(8 + sw, 23 + Y, 5);
      if (pose === 'raise' || pose === 'raise-sit') { const w = f % 2; r(21, 23 + Y, 6, 3, tc); r(26 + w, 13 + Y, 3, 11, sleeve); r(26 + w, 19 + Y, 3, 6, tc); r(26 + w, 10 + Y, 3, 3, sk); r(28 + w, 9 + Y, 1, 1, sk); }
      else if (pose === 'cup') { r(21, 23 + Y, 3, 4, tc); r(19, 26 + Y, 4, 2, sleeve); r(18, 25 + Y, 2, 2, sk); r(17, 22 + Y, 3, 4, '#f8f4ec'); r(17, 22 + Y, 3, 1, '#7a4a2c'); }
      else arm(22 - sw, 23 + Y, 5);
    }
    // head
    r(10, 9 + Y, 14, 12, sk); r(11, 8 + Y, 12, 1, sk); r(11, 21 + Y, 12, 1, skD); r(10, 9 + Y, 2, 12, skD); r(12, 20 + Y, 10, 1, mix(sk, skD, .5));
    if (!back) {
      r(8, 15 + Y, 2, 3, skD); r(9, 16 + Y, 1, 1, sk);
      const eye = '#2a1c34', closed = f === 9;
      if (closed) { r(14, 16 + Y, 2, 1, eye); r(20, 16 + Y, 2, 1, eye); }
      else { r(14, 14 + Y, 2, 3, eye); r(20, 14 + Y, 2, 3, eye); r(14, 14 + Y, 1, 1, '#ffffff'); r(20, 14 + Y, 1, 1, '#ffffff'); }
      if (fem) { r(13, 13 + Y, 3, 1, eye); r(20, 13 + Y, 3, 1, eye); }
      else { r(13, 12 + Y, 3, 1, hD); r(20, 12 + Y, 3, 1, hD); }
      if (face === 'pecas') { r(12, 18 + Y, 1, 1, skD); r(14, 18 + Y, 1, 1, skD); r(22, 18 + Y, 1, 1, skD); }
      else { r(12, 17 + Y, 2, 1, mix(sk, '#f06858', .4)); r(22, 17 + Y, 1, 1, mix(sk, '#f06858', .4)); }
      r(18, 16 + Y, 1, 2, skD);
      const m = fem ? '#c83c50' : dk(sk, .5);
      if (face === 'sonrisa') { r(17, 19 + Y, 3, 1, m); r(16, 18 + Y, 1, 1, m); r(20, 18 + Y, 1, 1, m); }
      else if (face === 'serio') r(17, 19 + Y, 3, 1, m);
      else if (face === 'barba') { r(12, 18 + Y, 3, 3, hD); r(12, 19 + Y, 11, 3, hD); r(15, 18 + Y, 7, 1, hD); r(17, 19 + Y, 3, 1, '#f0b0a0'); }
      else r(17, 19 + Y, 2, 1, m);
    }
    // hair
    const cap = () => { r(12, 5 + Y, 10, 1, hc); r(10, 6 + Y, 14, 1, hc); r(9, 7 + Y, 16, 3, hc); };
    if (back && hair !== 'rapado') {
      cap(); r(9, 10 + Y, 16, 8, hc); r(10, 18 + Y, 14, 2, hD); r(9, 10 + Y, 2, 8, hD); r(15, 7 + Y, 6, 1, hL); r(13, 8 + Y, 3, 1, hL);
      if (hair === 'largo') { r(9, 18 + Y, 16, 9, hc); r(10, 27 + Y, 14, 1, hD); r(12, 18 + Y, 1, 9, hD); r(17, 19 + Y, 1, 8, hD); r(21, 18 + Y, 1, 9, hD); }
      if (hair === 'melena') { r(8, 12 + Y, 18, 8, hc); r(9, 20 + Y, 16, 1, hD); }
      if (hair === 'coleta') { r(15, 10 + Y, 4, 14, hc); r(15, 10 + Y, 4, 1, '#f0d070'); r(15, 11 + Y, 1, 13, hD); }
    } else if (hair === 'rapado') { const s = mix(sk, hc, .55); r(12, 6 + Y, 10, 1, s); r(10, 7 + Y, 14, 3, s); r(9, 9 + Y, 3, 5, s); if (back) r(10, 9 + Y, 14, 7, s); }
    else if (hair !== 'rizado') {
      cap(); r(9, 10 + Y, 3, 5, hc); r(8, 9 + Y, 2, 5, hD); r(24, 9 + Y, 1, 4, hc);
      r(15, 7 + Y, 6, 1, hL); r(13, 8 + Y, 3, 1, hL);
      if (hair === 'corto') { r(11, 10 + Y, 9, 1, hc); r(12, 11 + Y, 4, 1, hc); r(19, 10 + Y, 5, 1, hD); }
      if (hair === 'puntas') { [[10, 3], [13, 1], [17, 2], [21, 3]].forEach(([x, y]) => { r(x, y + 1 + Y, 3, 5, hc); r(x + 1, y + Y, 2, 1, hL); }); r(12, 10 + Y, 3, 2, hc); r(17, 10 + Y, 3, 1, hc); r(21, 10 + Y, 3, 2, hc); }
      if (hair === 'melena') { r(8, 10 + Y, 4, 11, hc); r(8, 10 + Y, 1, 11, hD); r(24, 9 + Y, 2, 11, hc); r(11, 10 + Y, 13, 1, hc); r(12, 11 + Y, 5, 1, hc); r(8, 20 + Y, 3, 1, hD); }
      if (hair === 'largo') { r(8, 10 + Y, 4, 16, hc); r(8, 10 + Y, 1, 16, hD); r(24, 9 + Y, 2, 15, hc); r(12, 10 + Y, 5, 2, hc); r(20, 10 + Y, 4, 1, hc); }
      if (hair === 'coleta') { r(12, 10 + Y, 7, 1, hc); r(12, 11 + Y, 3, 1, hc); r(8, 9 + Y, 2, 2, '#f0d070'); }
      if (hair === 'rodete') { r(14, 1 + Y, 6, 4, hc); r(15, 0 + Y, 4, 1, hc); r(15, 1 + Y, 3, 1, hL); r(14, 5 + Y, 6, 1, '#f0d070'); r(12, 10 + Y, 4, 1, hc); r(19, 10 + Y, 5, 1, hc); }
    }
    if (hair === 'rizado') {
      const blob = [[13, 2, 8, 1], [11, 3, 13, 2], [9, 5, 17, 3], [8, 8, 19, 2]]; blob.forEach(([x, y, w, h]) => r(x, y + Y, w, h, hc));
      if (back) r(8, 9 + Y, 19, 10, hc); else { r(7, 9 + Y, 5, 9, hc); r(24, 9 + Y, 3, 8, hc); r(12, 10 + Y, 12, 1, hD); }
      [[13, 4], [18, 3], [22, 6], [10, 8], [16, 7], [9, 13], [25, 11]].forEach(([x, y]) => r(x, y + Y, 2, 1, hL)); [[15, 9], [20, 8], [11, 6], [8, 16]].forEach(([x, y]) => r(x, y + Y, 2, 1, hD));
    }
    // accessories
    if (acc.includes('gorra')) { r(10, 4 + Y, 13, 1, tL); r(9, 5 + Y, 16, 4, tc); r(9, 8 + Y, 16, 1, tD); if (!back) r(17, 9 + Y, 11, 2, tD); }
    if (acc.includes('anteojos') && !back) { const c = '#33283c'; r(12, 13 + Y, 5, 1, c); r(12, 17 + Y, 5, 1, c); r(12, 13 + Y, 1, 5, c); r(17, 14 + Y, 1, 3, c); r(18, 14 + Y, 1, 1, c); r(19, 13 + Y, 5, 1, c); r(19, 17 + Y, 5, 1, c); r(23, 13 + Y, 1, 5, c); r(10, 14 + Y, 2, 1, c); r(16, 14 + Y, 1, 1, '#d8f0ff'); r(22, 14 + Y, 1, 1, '#d8f0ff'); }
    if (acc.includes('auriculares')) { r(11, 3 + Y, 12, 1, '#33304a'); r(9, 4 + Y, 3, 2, '#33304a'); r(22, 4 + Y, 3, 2, '#33304a'); r(7, 12 + Y, 4, 6, '#e8584a'); r(7, 12 + Y, 1, 6, '#a83a40'); if (back) r(24, 12 + Y, 3, 6, '#e8584a'); }

    // coloured outline from the neighbouring colour
    const out = px.slice();
    for (let y = 0; y < PH; y++) for (let x = 0; x < PW; x++) if (!px[y * PW + x]) {
      const n = (x && px[y * PW + x - 1]) || (x < PW - 1 && px[y * PW + x + 1]) || (y && px[(y - 1) * PW + x]) || (y < PH - 1 && px[(y + 1) * PW + x]);
      if (n) out[y * PW + x] = dk(n, .72);
    }
    const g = mk(PW, PH);
    out.forEach((c, i) => { if (c) { g.fillStyle = c; g.fillRect(flip ? PW - 1 - i % PW : i % PW, i / PW | 0, 1, 1); } });
    cache.set(key, g.canvas);
    return g.canvas;
  }
  const portrait = (look, scale = 2, f = 0) => { const s = person(look, 'idle', f), g = mk(24 * scale, 24 * scale); g.drawImage(s, 5, 0, 24, 24, 0, 0, 24 * scale, 24 * scale); g.canvas.setAttribute('aria-hidden', 'true'); return g.canvas; };

  // ---- furniture: fn(iso, theme) draws around tile (0,0) -------------------
  const F = {
    // desk along x, the user sits on the back side (front) or on the front side (back)
    desk(i, T, o) {
      const c = o.c || T.wood, w = o.w || 1.8;
      i.box(.05, .1, 0, .12, .75, 13, dk(c, .3), { plain: 1 }); i.box(w - .17, .1, 0, .12, .75, 13, dk(c, .3), { plain: 1 });
      if (o.front) { i.box(.05, .72, 1, w - .1, .1, 12, dk(c, .12), { plain: 1 }); i.L(.3, w - .3, .83, 4, 10, dk(c, .02)); }
      else { i.box(w - .62, .15, 1, .5, .65, 12, dk(c, .08), { plain: 1 }); i.L(w - .55, w - .2, .81, 8, 11, lt(c, .2)); i.L(w - .55, w - .2, .81, 3, 6, lt(c, .2)); }
      i.box(0, 0, 13, w, .9, 2, c);
      const m = '#38344c';
      if (o.front) { i.box(.62, .42, 15, .3, .2, 2, m, { plain: 1 }); i.box(.42, .46, 17, .75, .08, 10, m, { l: '#4a4662' }); i.L(.72, .86, .55, 21, 24, T.glow); i.box(1.35, .3, 15, .16, .16, 4, '#f0ece0', { plain: 1 }); i.box(.1, .3, 15, .28, .38, 2, '#f4efe2', { plain: 1 }); }
      else { i.box(.75, .16, 15, .3, .2, 2, m, { plain: 1 }); i.box(.4, .2, 17, .95, .08, 13, m); i.L(.46, 1.29, .29, 18, 29, '#141c34'); i.box(.5, .58, 15, .7, .2, 1, '#d8d4e4', { plain: 1 }); i.box(1.4, .5, 15, .14, .14, 4, o.mug || '#e8584a', { plain: 1 }); }
    },
    chair(i, T, o) { const c = o.c || '#4a4a6c'; i.box(.42, .42, 1, .16, .16, 7, '#2c2838', { plain: 1 }); i.box(.2, .2, 0, .6, .6, 1, '#2c2838', { plain: 1 }); i.box(.18, .18, 8, .64, .64, 3, c); if (o.back) i.box(.18, .74, 11, .64, .12, 11, c); else i.box(.18, .08, 11, .64, .12, 16, c); },
    plant(i, T) { i.box(.28, .28, 0, .44, .44, 9, '#c8683c'); const g = i.g, [x, y] = i.p(.5, .5, 9); const l = (dx, dy, w, h, c) => { g.fillStyle = c; g.fillRect(x + dx, y + dy, w, h); };
      [['#1f5c44', 0], ['#2f8a54', 1], ['#5cb860', 2]].forEach(([c, k]) => { l(-9 + k, -9, 6 - k, 3, c); l(4, -11 + k, 6 - k, 3, c); l(-7 + k, -16, 6 - k, 4, c); l(2, -18 + k, 6 - k, 3, c); l(-3 + k, -22, 5 - k, 6, c); l(-2, -14, 4 - k, 14 - k * 4, c); }); },
    cooler(i) { i.box(.25, .25, 0, .5, .5, 15, '#e8e8f0'); i.box(.32, .32, 15, .36, .36, 10, '#7cc8e8', { t: '#b8ecf8' }); i.R(.35, .5, .76, 8, 11, '#4a90d0'); },
    coffee(i, T) { i.box(0, 0, 0, 2.2, .8, 15, T.wood2); i.L(.1, 1, .81, 2, 13, dk(T.wood2, .05)); i.L(1.15, 2.1, .81, 2, 13, dk(T.wood2, .05)); i.box(0, 0, 15, 2.2, .8, 2, '#f0e8dc'); i.box(.25, .15, 17, .6, .45, 13, '#40384c'); i.L(.35, .75, .61, 19, 24, '#1c1828'); i.L(.38, .5, .61, 26, 28, '#f05840'); i.box(1.15, .3, 17, .16, .16, 4, '#f8f4ec', { plain: 1 }); i.box(1.45, .3, 17, .16, .16, 4, '#f0a030', { plain: 1 }); i.box(1.75, .3, 17, .16, .16, 4, '#58a8b8', { plain: 1 }); },
    sofa(i, T, o) { const c = o.c || T.sofa; i.box(0, 0, 0, 2.6, .3, 18, c); i.box(0, .3, 2, 2.6, .7, 7, lt(c, .12)); i.box(0, .1, 0, .3, .95, 12, c); i.box(2.3, .1, 0, .3, .95, 12, c); line(i.g, i.p(1.3, .3, 9), i.p(1.3, 1, 9), dk(c, .3)); i.box(.45, .32, 9, .45, .15, 8, T.accent, { plain: 1 }); },
    table(i, T) { i.box(.2, .2, 0, .12, .12, 7, dk(T.wood, .3), { plain: 1 }); i.box(1.1, .6, 0, .12, .12, 7, dk(T.wood, .3), { plain: 1 }); i.box(0, 0, 7, 1.4, .9, 2, T.wood); i.box(.3, .3, 9, .4, .3, 1, '#e8584a', { plain: 1 }); i.box(.9, .4, 9, .14, .14, 4, '#f8f4ec', { plain: 1 }); },
    shelf(i, T) { i.box(0, 0, 0, 1.8, .45, 42, T.wood2); for (let s = 0; s < 3; s++) { const z = 3 + s * 13; i.L(.08, 1.72, .46, z, z + 10, dk(T.wood2, .55)); const cs = ['#e8584a', '#f0c050', '#58a8b8', '#8a70d0', '#f0ece0', '#5cb860']; for (let b = 0, x = .13; x < 1.55; b++, x += .14) if ((b * 7 + s * 5) % 6) i.L(x, x + .12, .46, z, z + 5 + (b * 3 + s) % 5, cs[(b + s * 2) % 6]); } },
    server(i) { i.box(0, 0, 0, .9, .8, 40, '#34304a'); for (let k = 0; k < 6; k++) i.L(.08, .82, .81, 3 + k * 6, 7 + k * 6, '#181628'); },
    lamp(i, T) { i.box(.35, .35, 0, .3, .3, 1, '#38344c', { plain: 1 }); i.box(.47, .47, 1, .06, .06, 30, '#58546c', { plain: 1 }); i.box(.28, .28, 30, .44, .44, 9, '#ffd98a', { l: '#ffe8b0', r: '#f0b860', t: '#fff4d0' }); },
    board(i, T) { i.box(0, .3, 0, .08, .1, 34, '#8884a0', { plain: 1 }); i.box(2.1, .3, 0, .08, .1, 34, '#8884a0', { plain: 1 }); i.box(-.05, .3, 12, 2.3, .1, 24, '#c8c4d8'); i.L(.02, 2.18, .41, 14, 34, '#fbfaf4'); [['#f0c050', .15], ['#7cc8a0', .7], ['#f08870', 1.25], ['#8ab4f0', 1.75]].forEach(([c, x], k) => { i.L(x, x + .33, .41, 25, 31, c); if (k % 2) i.L(x, x + .33, .41, 17, 23, lt(c, .3)); }); },
    trophy(i) { i.box(.3, .3, 0, .4, .4, 12, '#5a4a6c'); i.box(.38, .38, 12, .24, .24, 3, '#c08020', { plain: 1 }); i.box(.32, .32, 15, .36, .36, 7, '#f0c040'); },
    arcade(i) { i.box(0, 0, 0, .95, .85, 38, '#5a3aa0'); i.L(.1, .85, .86, 20, 32, '#12182c'); i.box(0, .6, 14, .95, .4, 3, '#e8584a'); i.L(.05, .9, .86, 33, 37, '#f0c040'); },
    rug(i, T, o) { i.flat(0, 0, o.w, o.d, 0, o.c); i.flat(.12, .12, o.w - .24, o.d - .24, 0, lt(o.c, .22)); i.flat(.24, .24, o.w - .48, o.d - .48, 0, o.c); },
  };
  const spriteCache = new Map();
  function sprite(kind, T, o = {}) {
    const k = kind + T.id + JSON.stringify(o); if (spriteCache.has(k)) return spriteCache.get(k);
    const W = kind === 'rug' ? 400 : 140, H = kind === 'rug' ? 220 : 130, ox = W / 2, oy = kind === 'rug' ? 10 : 70, g = mk(W, H); F[kind](new Iso(g, ox, oy), T, o);
    const s = { c: g.canvas, ox, oy }; spriteCache.set(k, s); return s;
  }

  const THEMES = {
    dia: { id: 'dia', floor: ['#d8a468', '#cf9a5e', '#e0ae74'], seam: '#b47e48', wallL: '#f0dcc0', wallR: '#dcc0a4', trim: '#a86a44', edge: '#8a5438', sky: ['#7cc8f0', '#a8def4', '#d8f2f4'], wood: '#b87444', wood2: '#8c5840', sofa: '#3a8a8c', accent: '#f0b040', glow: '#7ce0f0', light: 'rgba(255,240,180,.20)' },
    noche: { id: 'noche', floor: ['#3c3c68', '#38385f', '#424270'], seam: '#2c2c50', wallL: '#54508c', wallR: '#423e74', trim: '#2a2850', edge: '#24224a', sky: ['#1c2050', '#38306c', '#7c4884'], wood: '#8a5a70', wood2: '#5c4468', sofa: '#a8447c', accent: '#48c8d0', glow: '#58f0e0', light: 'rgba(110,220,240,.10)' },
    bosque: { id: 'bosque', floor: ['#8a9c80', '#84967a', '#92a488'], seam: '#6c7e68', wallL: '#e8e4cc', wallR: '#ccc8ae', trim: '#5c6c50', edge: '#4a5a48', sky: ['#f0a878', '#f4c890', '#f8e4b4'], wood: '#c89860', wood2: '#7c6248', sofa: '#c86848', accent: '#f0d070', glow: '#a0f0b0', light: 'rgba(255,220,150,.20)' },
  };
  // floor slab + two back walls. windows: {l:[y...], r:[x...]}
  function room(w, d, T, o = {}) {
    const H = o.h || 50, g = mk((w + d) * 16 + 20, (w + d) * 8 + H + 24), i = new Iso(g, d * 16 + 10, H + 8), n = 4;
    i.L(0, w, d, -9, 0, T.edge); i.R(0, d, w, -9, 0, dk(T.edge, .3));
    for (let x = 0; x < w; x++) for (let y = 0; y < d; y++) {
      if (o.tile) i.flat(x, y, 1, 1, 0, (x + y) % 2 ? T.floor[0] : T.floor[2]);
      else for (let k = 0; k < n; k++) i.flat(x, y + k / n, 1, 1 / n, 0, T.floor[(x * 5 + y * 3 + k * 7 + (x * y) % 3) % 3]);
    }
    if (!o.tile) for (let y = 0; y < d; y++) for (let k = 0; k < n; k += 2) { line(g, i.p(0, y + k / n), i.p(w, y + k / n), T.seam); const s = (y * 3 + k * 2) % 4; for (let x = s; x < w; x += 4) line(g, i.p(x, y + k / n), i.p(x, y + (k + 2) / n), T.seam); }
    // walls
    i.L(0, w, 0, 0, H, T.wallL); i.R(0, d, 0, 0, H, T.wallR);
    i.L(0, w, 0, 0, 5, T.trim); i.R(0, d, 0, 0, 5, dk(T.trim, .2)); i.L(0, w, 0, H * .36, H * .36 + 1, dk(T.wallL, .12)); i.R(0, d, 0, H * .36, H * .36 + 1, dk(T.wallR, .12));
    i.L(0, w, 0, 5, H * .36, dk(T.wallL, .06)); i.R(0, d, 0, 5, H * .36, dk(T.wallR, .06));
    line(g, i.p(0, 0, 0), i.p(0, 0, H), dk(T.wallR, .25));
    poly(g, [i.p(-.2, -.2, H), i.p(w, -.2, H), i.p(w, 0, H), i.p(0, 0, H)], T.trim); poly(g, [i.p(-.2, -.2, H), i.p(0, 0, H), i.p(0, d, H), i.p(-.2, d, H)], lt(T.trim, .15));
    i.R(-.2, 0, w, 0, H, dk(T.trim, .3)); i.L(-.2, 0, d, 0, H, T.trim);
    const sky = (put, a, b) => { const z0 = H * .42, z1 = H * .88; put(a - .06, b + .06, z0 - 2, z1 + 2, T.trim); const s = (z1 - z0) / 3; [2, 1, 0].forEach((c, k) => put(a, b, z0 + s * k, z0 + s * (k + 1), T.sky[c])); [.1, .35, .55, .75].forEach((q, k) => { const x = a + (b - a) * q; put(x, Math.min(b, x + .28), z0, z0 + 4 + (k * 5) % 9, dk(T.sky[1], T.id === 'noche' ? .5 : .28)); }); if (T.id === 'noche') [.15, .3, .5, .8].forEach((q, k) => put(a + (b - a) * q, a + (b - a) * q + .05, z0 + 4 + (k % 3), z0 + 5 + (k % 3), '#ffd880')); put((a + b) / 2 - .03, (a + b) / 2 + .03, z0, z1, T.trim); put(a - .1, b + .1, z0 - 4, z0 - 2, lt(T.trim, .3)); };
    (o.r || []).forEach(x => { sky((a, b, z0, z1, c) => i.L(a, b, 0, z0, z1, c), x, x + 1.8); g.globalAlpha = 1; poly(g, [i.p(x, .3), i.p(x + 1.8, .3), i.p(x + 2.6, 2.6), i.p(x + .8, 2.6)], T.light); });
    (o.l || []).forEach(y => { sky((a, b, z0, z1, c) => i.R(a, b, 0, z0, z1, c), y, y + 1.8); poly(g, [i.p(.3, y), i.p(.3, y + 1.8), i.p(2.6, y + 2.6), i.p(2.6, y + .8)], T.light); });
    (o.art || []).forEach(([side, a, c]) => { const q = side === 'r' ? (x, X, z, Z, k) => i.L(x, X, 0, z, Z, k) : (x, X, z, Z, k) => i.R(x, X, 0, z, Z, k); q(a, a + .9, H * .45, H * .82, T.trim); q(a + .08, a + .82, H * .49, H * .78, c); q(a + .2, a + .5, H * .52, H * .66, lt(c, .5)); q(a + .45, a + .7, H * .52, H * .72, dk(c, .3)); });
    return { c: g.canvas, ox: d * 16 + 10, oy: H + 8 };
  }

  // ---- live scene -----------------------------------------------------------
  class Scene {
    constructor(canvas, { scale = 3, theme = 'dia', origin, sky }) {
      this.el = canvas; this.scale = scale; this.T = THEMES[theme]; this.origin = origin; this.rooms = []; this.things = []; this.actors = []; this.onframe = []; this.t = 0;
      const fit = () => { const b = canvas.getBoundingClientRect(); if (!b.width) return; if (typeof scale === 'function') this.scale = Math.max(1, Math.floor(scale(b.width, b.height))); canvas.width = Math.ceil(b.width / this.scale); canvas.height = Math.ceil(b.height / this.scale); this.o = this.origin(canvas.width, canvas.height); if (this.ready) this.draw(); };
      this.fit = fit; new ResizeObserver(fit).observe(canvas); fit(); this.sky = sky;
    }
    addRoom(x, y, w, d, o) { const T = o.theme ? THEMES[o.theme] : this.T; const r = { x, y, s: room(w, d, T, o), w, d, T }; this.rooms.push(r); return r; }
    put(kind, x, y, o = {}, T = this.T) { const flat = kind === 'rug'; const t = { x, y, s: sprite(kind, T, o), flat, depth: o.depth ?? x + y + ({ desk: 1.35, sofa: 1.6, coffee: 1.4, shelf: 1.0, board: 1.2, table: 1.1 }[kind] || 1), fx: null }; if (kind === 'desk' && !o.front) t.fx = 'screen'; if (kind === 'server') t.fx = 'led'; if (kind === 'arcade') t.fx = 'game'; t.on = true; t.T = T; this.things.push(t); return t; }
    person(a) { const p = Object.assign({ pose: 'idle', back: false, flip: false, path: [], phase: Math.random() * 9 }, a); this.actors.push(p); return p; }
    walk(p, path, done) { p.path = path.slice(); p.done = done; p.lift = 0; if (still) { const e = path[path.length - 1]; p.x = e[0]; p.y = e[1]; p.path = []; done && done(); this.draw(); } }
    at(x, y, z = 0) { return [this.o[0] + (x - y) * 16, this.o[1] + (x + y) * 8 - z]; }
    css(x, y, z = 0) { return this.at(x, y, z).map(v => Math.round(v) * this.scale); }
    step(dt) {
      this.t += dt;
      for (const p of this.actors) if (p.path.length) {
        const [tx, ty] = p.path[0], dx = tx - p.x, dy = ty - p.y, L = Math.hypot(dx, dy), v = 2.1 * dt;
        if (L <= v) { p.x = tx; p.y = ty; p.path.shift(); if (!p.path.length) { p.walking = false; p.done && p.done(p); } }
        else { p.x += dx / L * v; p.y += dy / L * v; p.walking = true; if (Math.abs(dx) > Math.abs(dy)) { p.wb = dx < 0; p.wf = dx < 0; } else { p.wb = dy < 0; p.wf = dy > 0; } }
      }
    }
    fx(g, t, x, y) {
      const i = new Iso(g, x, y), n = this.t, r = k => ((Math.sin(k * 127.1) * 43758.5) % 1 + 1) % 1;
      if (t.fx === 'screen' && t.on) { const off = Math.floor(n * 3); for (let k = 0; k < 5; k++) { const q = r(k + off), ind = Math.floor(r(k + off + 9) * 3) * .07; i.L(.5 + ind, .5 + ind + .12 + q * .45, .29, 19.5 + k * 2, 20.5 + k * 2, ['#58f0c8', '#f0c050', '#8ab4f8', '#f08870'][Math.floor(q * 4)]); } }
      if (t.fx === 'led') for (let k = 0; k < 6; k++) for (let j = 0; j < 4; j++) i.L(.15 + j * .16, .22 + j * .16, .81, 4 + k * 6, 6 + k * 6, r(k * 5 + j + Math.floor(n * 4 + j)) > .5 ? '#5cf0a0' : '#285048');
      if (t.fx === 'game') { const b = Math.abs((n * .7) % 1 - .5); i.L(.2 + b, .3 + b, .86, 27, 29, '#f0f080'); i.L(.2 + b * .8, .5 + b * .8, .86, 21, 22, '#58f0c8'); i.L(.15, .3, .86, 29, 31, '#f05878'); i.L(.5, .65, .86, 29, 31, '#f05878'); }
    }
    draw() {
      const g = this.el.getContext('2d'), o = this.o; if (!o) return; g.imageSmoothingEnabled = false; g.clearRect(0, 0, this.el.width, this.el.height);
      if (this.sky) this.sky(g, this.el.width, this.el.height, this.t);
      const room = r => { const [x, y] = this.at(r.x, r.y); g.drawImage(r.s.c, Math.round(x - r.s.ox), Math.round(y - r.s.oy)); };
      const all = [...this.things.map(t => ({ t, d: t.flat ? -99 : t.depth, r: t.room })), ...this.actors.filter(a => !a.hidden).map(a => ({ a, d: a.x + a.y + (a.walking || a.path.length ? .5 : a.lift || .5), r: a.room }))].sort((p, q) => p.d - q.d);
      const item = e => {
        if (e.t) { const [x, y] = this.at(e.t.x, e.t.y).map(Math.round); g.drawImage(e.t.s.c, x - e.t.s.ox, y - e.t.s.oy); if (e.t.fx) this.fx(g, e.t, x, y); }
        else {
          const a = e.a, w = a.path.length > 0, pose = w ? 'walk' : a.pose, T = this.t + a.phase; let f = w ? Math.floor(T * 7) % 4 : Math.floor(T * (pose === 'type' ? 5 : 1.6)) % 2; if (still) f = 0;
          if (!w && pose === 'idle' && T % 4 < .14 && !still) f = 9;
          const sit = !w && (pose === 'type' || pose === 'sit' || pose === 'raise-sit'), [x, y] = this.at(a.x, a.y, sit ? 6 : 0).map(Math.round);
          if (!sit) { g.fillStyle = 'rgba(28,16,56,.28)'; g.fillRect(x - 7, y - 2, 14, 4); g.fillRect(x - 5, y - 3, 10, 6); }
          if (a.sel) { const c = '#fff4d6', q = still ? 0 : Math.round(Math.sin(this.t * 4)); g.fillStyle = '#1c1038'; g.fillRect(x - 5, y - 53 + q, 10, 4); g.fillRect(x - 3, y - 49 + q, 6, 2); g.fillRect(x - 1, y - 47 + q, 2, 2); g.fillStyle = c; g.fillRect(x - 4, y - 52 + q, 8, 2); g.fillRect(x - 2, y - 50 + q, 4, 2); }
          g.drawImage(person(a.look, pose, f, w ? a.wb : a.back, w ? a.wf : a.flip), x - 17, y - 41);
        }
      };
      // dimmed rooms go first and are veiled together, so nothing shows through
      const dim = this.rooms.filter(r => r.dim); dim.forEach(room); all.filter(e => e.r && e.r.dim).forEach(item);
      if (dim.length) { g.globalCompositeOperation = 'source-atop'; g.fillStyle = 'rgba(27,27,29,.5)'; g.fillRect(0, 0, this.el.width, this.el.height); g.globalCompositeOperation = 'source-over'; }
      this.rooms.filter(r => !r.dim).forEach(room); all.filter(e => !(e.r && e.r.dim)).forEach(item);
      this.onframe.forEach(fn => fn(this.t));
    }
    run() { this.ready = true; this.draw(); if (still) return; let last = performance.now(); const loop = n => { if (n - last >= 33) { this.step(Math.min(.1, (n - last) / 1000)); last = n; if (!document.hidden) this.draw(); } requestAnimationFrame(loop); }; requestAnimationFrame(loop); }
  }

  // ---- cast (same people in every artboard) ------------------------------------
  const CAST = {
    osdy: { skin: SKIN[1], hair: 'corto', hairCol: HAIR[0], top: 'saco', topCol: '#3c4c8c', legCol: '#2c3460', face: 'barba', tie: '#e8a030', acc: [] },
    lisha: { skin: SKIN[2], hair: 'largo', hairCol: HAIR[1], top: 'saco', topCol: '#b83c5c', legCol: '#5c2440', fem: true, face: 'sonrisa', tie: '#f0d070', acc: [] },
    bruno: { skin: SKIN[4], hair: 'rapado', hairCol: HAIR[0], top: 'saco', topCol: '#3c7c60', legCol: '#28483c', face: 'sonrisa', tie: '#f4f0ea', acc: ['anteojos'] },
    worker: { skin: SKIN[1], hair: 'puntas', hairCol: HAIR[3], top: 'overol', topCol: '#f0a030', legCol: '#3c68b0', face: 'normal', acc: ['auriculares'] },
    verify: { skin: SKIN[0], hair: 'rodete', hairCol: HAIR[4], top: 'bata', topCol: '#f0f0f8', legCol: '#50507c', fem: true, face: 'serio', acc: ['anteojos'] },
    explore: { skin: SKIN[3], hair: 'rizado', hairCol: HAIR[0], top: 'buzo', topCol: '#4aa06c', legCol: '#6c5440', fem: true, face: 'sonrisa', acc: [] },
  };
  return { still, SKIN, HAIR, CLOTH, CAST, THEMES, Scene, person, portrait, sprite, mk, mix, dk, lt };
})();
