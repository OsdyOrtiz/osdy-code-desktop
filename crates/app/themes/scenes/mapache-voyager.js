// Mapache Voyager: it starts as Mapache Neon Tokyo, up to the rose and the petal that covers the
// window. Behind the petal a ship crosses space; an asteroid fills the window; and behind that
// the raccoon lives in a space city, watching a ringed planet on the horizon. The story takes
// 19 s, once; then, every 16 s, it turns around and shows you its rose.

// =============================================================== in Tokyo ==
// Mapache Neon Tokyo's close-up, as the app ships it, without what only its wide shot shows.

const S = 4; // one art pixel, in window pixels (shared by every sprite)

const TN = {
  night: '#16161e', bg: '#1a1b26', storm: '#1f2335', hi: '#292e42', gutter: '#3b4261',
  black: '#414868', dark3: '#545c7e', comment: '#565f89', fgDark: '#a9b1d6', fg: '#c0caf5',
  blue: '#7aa2f7', cyan: '#7dcfff', mag: '#bb9af7', yel: '#e0af68', ora: '#ff9e64',
  red: '#f7768e', rose: '#ff007c', pink: '#ff86e5', green: '#9ece6a',
};
const WIN_WARM = ['#ff9ecf', '#ffd1ea', TN.pink, TN.yel];
const WIN_COOL = [TN.blue, TN.cyan, TN.mag, '#c9a6ff', '#9b5fd6'];
const NEON = [TN.rose, TN.cyan, TN.mag, TN.blue, TN.pink];

const pick = (arr, k) => arr[Math.min(arr.length - 1, Math.floor(k * arr.length))];
const snap = v => Math.round(v / S) * S;

// Scene-local clock: the intro is timed from the first frame this script draws,
// so it works whether or not the app resets `t` on launch.
let first = null;

// ---------------------------------------------------------------- layout ---
// Everything static is built once per window size and reused every frame.
let layout = null, layoutKey = '';

function buildLayout(W, H) {
  const L = {
    farY: snap(H * 0.8), far: [], farLights: [], mid: [], windows: [], signs: [],
    stars: [],
  };

  // Stars in three sizes, denser and smaller toward the top.
  for (let i = 0; i < 120; i++) {
    const r = hash(i, 11);
    L.stars.push({
      x: hash(i, 12) * W, y: Math.pow(hash(i, 13), 1.5) * H * 0.62,
      s: r > 0.94 ? 3 : r > 0.7 ? 2 : 1, ph: hash(i, 14) * TAU, sp: 0.3 + hash(i, 15),
    });
  }

  // The centered close-up sees slightly past the wide shot's right edge.
  L.cityRight = W * 1.07 + S;
  // Far skyline: pale, taller toward the edges so the center stays calm.
  let x = -S * 6, i = 0;
  while (x < L.cityRight + S * 6) {
    const w = S * (6 + Math.floor(hash(i, 21) * 14));
    const edge = Math.abs((x + w / 2) / W - 0.5) * 2;
    const h = snap(H * (0.08 + 0.12 * hash(i, 22) + 0.1 * edge * edge));
    L.far.push({ x: snap(x), w, h, spire: hash(i, 23) > 0.78 });
    for (let k = 0; k < 7; k++) {
      if (hash(i, 30 + k) < 0.5) continue;
      L.farLights.push(light({
        x: snap(x + S + hash(i, 40 + k) * (w - 2 * S)),
        y: snap(L.farY - h + S * 2 + hash(i, 50 + k) * (h - S * 2)),
        id: i * 16 + k, col: pick(hash(i, 60 + k) > 0.5 ? WIN_WARM : WIN_COOL, hash(i, 70 + k)),
      }));
    }
    x += w + (hash(i, 24) > 0.8 ? S * 3 : 0);
    i++;
  }

  // Mid buildings: darker silhouettes with windows and neon signs.
  x = -S * 3; i = 0;
  while (x < L.cityRight + S * 3) {
    const w = S * (14 + Math.floor(hash(i, 61) * 16));
    const edge = Math.abs((x + w / 2) / W - 0.5) * 2;
    const h = snap(H * (0.1 + 0.09 * hash(i, 62) + 0.24 * edge * edge));
    const b = { x: snap(x), w, h, top: H - h, body: hex(mix(rgb('#1c1638'), rgb('#271c4c'), hash(i, 63))) };
    L.mid.push(b);

    const cols = Math.floor((w / S - 2) / 3), rows = Math.floor((h / S - 5) / 4);
    const warm = hash(i, 64) > 0.45;
    for (let c = 0; c < cols; c++) for (let r = 0; r < rows; r++) {
      const id = i * 1009 + c * 37 + r;
      if (hash(id, 1) > 0.55) continue; // not every slot is a window
      L.windows.push(light({
        x: b.x + S * (2 + c * 3), y: b.top + S * (4 + r * 4), id,
        col: pick(warm ? WIN_WARM : WIN_COOL, hash(id, 2)), tv: hash(id, 5) > 0.95,
      }));
    }

    // A vertical neon sign hanging off some taller buildings.
    if (h > H * 0.2 && hash(i, 65) > 0.45) {
      const chars = 3 + Math.floor(hash(i, 66) * 3);
      const glyphs = [];
      for (let k = 0; k < chars; k++) {
        let bits = Math.floor(hash(i * 7 + k, 67) * 512);
        if (bits.toString(2).split('1').length < 5) bits |= 0b010111010; // keep glyphs readable
        glyphs.push(bits);
      }
      const right = hash(i, 68) > 0.5;
      L.signs.push({
        x: right ? b.x + w - S * 2 : b.x - S * 3, y: b.top + S * (5 + Math.floor(hash(i, 69) * 4)),
        glyphs, col: pick(NEON, hash(i, 70)), id: i,
      });
    }
    x += w + (hash(i, 71) > 0.85 ? S * 2 : 0);
    i++;
  }

  L.skytreeX = snap(W * 0.24); L.towerX = snap(W * 0.67);
  L.skytreeY = snap(Math.max(H * 0.08, H * 0.68 - SKYTREE.h * S));
  // Use one roofline under BOTH feet. Previously a high roof hid the right
  // leg while the left ran down into a gap, reading as a stray slash.
  const half = TOKYO_TOWER.w * S / 2;
  L.towerRoof = L.farY;
  for (const b of L.far) {
    if (b.x < L.towerX + half && b.x + b.w > L.towerX - half)
      L.towerRoof = Math.min(L.towerRoof, L.farY - b.h - (b.spire ? 5 * S : 0));
  }
  buildNear(L, W, H);
  L.closePanX = CLOSE_Z * (L.perch[0] - W / 2);
  L.closePanY = CLOSE_Z * (L.perch[1] - MAPACHE.front.h * S / 2 - H / 2);
  return L;
}

// Near layer: elevated track, rooftops, the Mapache's ledge, power lines.
function buildNear(L, W, H) {
  L.trackY = snap(H * 0.8);
  L.pillars = [];
  for (let x = snap(W * 0.03); x < L.cityRight; x += S * 46) L.pillars.push(x);

  // Rooftops: a busy cluster at the left, low roofs in the middle, and the
  // ledge at the bottom-right where the Mapache ends up.
  L.roofs = [];
  let x = -S * 2, i = 0;
  while (x < W * 0.72) {
    const w = S * (18 + Math.floor(hash(i, 81) * 20));
    const left = x < W * 0.32;
    const h = snap(H * (left ? 0.07 + 0.07 * hash(i, 82) : 0.025 + 0.025 * hash(i, 82)));
    L.roofs.push({ x: snap(x), w, h, tank: left && hash(i, 83) > 0.4, ac: hash(i, 84) > 0.35, id: i });
    x += w;
    i++;
  }
  L.ledge = { x: snap(W * 0.72), w: W, h: snap(H * 0.16) };
  L.perch = [snap(W * 0.92), H - L.ledge.h];        // where the Mapache sits, near the right edge

  // Two utility poles with sagging wires across the left cluster.
  const p1 = [snap(W * 0.05), snap(H * 0.66)], p2 = [snap(W * 0.36), snap(H * 0.72)];
  L.poles = [p1, p2];
  L.wires = [0, 1, 2].map(k => {
    const pts = [], dy = k * S * 2;
    for (let s = 0; s <= 24; s++) {
      const u = s / 24;
      pts.push(lerp(p1[0], p2[0], u), lerp(p1[1], p2[1], u) + dy + Math.sin(u * Math.PI) * H * 0.035);
    }
    return pts;
  });

  L.petals = [];
  for (let i = 0; i < 34; i++) {
    const r = hash(i, 91), tier = r > 0.8 ? 2 : r > 0.45 ? 1 : 0; // 0 far, 1 mid, 2 near
    if (i % 3 === 0) continue; // the original's branch petals, unseen in the close-up
    L.petals.push({ i, tier, x0: hash(i, 92), y0: hash(i, 93), sp: hash(i, 94), spin: 0.6 + hash(i, 95) * 1.6 });
  }
}

// Symmetric silhouettes, not symmetric shading. A [height, row] repeats
// a course of steel or rock; all expansion happens before the first frame.
function centeredArt(courses, palette) {
  const rows = [];
  for (const course of courses) {
    if (typeof course === 'string') rows.push(course);
    else rows.push(...Array(course[0]).fill(course[1]));
  }
  const w = Math.max(...rows.map(row => row.length));
  return pixels(rows.map(row => ('.'.repeat((w - row.length) >> 1) + row).padEnd(w, '.')), palette);
}
const tone = (a, b, k) => hex(mix(rgb(a), rgb(b), k));

// Broad fields of peach save pixel runs for the craters and rose-gold limb.
const MOON = centeredArt([
  'hhhhhhhhh', 'hhhhhhhhhhppppp', 'hhhpppppppppppppppp',
  'hhppppppppppppppppppp', 'hppppppppppppcpppppppps',
  'pppppppppppppcccpppppppps', 'pppppcppppppppccpppppppps',
  'ppppcccppppppppppppppppppps', 'pppppccppppppppppppppppppps',
  [2, 'pppppppppppppppppppppppppppps'], [2, 'pppppppppppppppppppppppppppppps'],
  'ppppppppppppppppppppppppccpppps', 'pppppppppppppppppppppppcccpcpps',
  'ppppppppppppppppppppppppccpppss', [2, 'pppppppppppppppppppppppppppppss'],
  'ppppppppccppppppppppppppppppsss', 'pppppppccccpppppppppppppppppsss',
  'pppppppcccspppppppppppppppsss', 'ppppppppssppcpppppppppppppsss',
  'pppppppppppcccpspppppppssss', 'ppppppppppssspppppppppsssss',
  'ppppppppppppppppppppsssss', 'pppppppppppppppppppssssss',
  'pppppppppppppppssssss', 'pppppppppppssssssss', 'sssssssssssssss', 'sssssssss',
], {
  h: shade(TN.ora, 0.8), p: tone(shade(TN.ora, 0.62), shade(TN.red, 0.64), 0.48),
  s: tone(shade(TN.ora, 0.46), TN.red, 0.25), c: tone(TN.red, TN.fgDark, 0.48),
});

// Two or three piled banks, with a pink-lilac crest only on the high edge.
const MIST_INK = { h: tone(shade(TN.pink, 0.52), TN.mag, 0.26), v: TN.mag,
  m: tone(TN.mag, '#9b5fd6', 0.68), d: '#724fa1' };
const CLOUDS = [
  pixels([
    '........................hhhhhhhh', '.....................vvvvvvvvvvvvvv',
    '...........hhhhh....vvvvvvvvvvvvvvvvv', '........vvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvv',
    '......mmmmvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvv...hhh',
    '...mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmvvvvvv',
    'mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm',
    '.......ddddddddddddddddddddddddddddddddddmmmmmm', '.............dddddddddddddddddddd',
  ], MIST_INK),
  pixels([
    '.............hhhhhhhh', '..........vvvvvvvvvvvvvv', '.........vvvvvvvvvvvvvvvvv.......hhhhh',
    '.....hhhhvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvv', '...vvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvv',
    'mmmmmmmmmmmmmmmmmmvvvvvvvvvvvvvvvvvvvvvvvvvvvv',
    '....mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm',
    '.......ddddddddddddddmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm',
    '...................dddddddddddddddddddddddddddd',
  ], MIST_INK),
];
// Sprite, phase across the sky, height, wind (window px/s), opacity, mirror.
const CLOUD_BANDS = [
  [1, 0.14, 0.095, 5, 0.59, true], [0, 0.83, 0.13, 6, 0.55, false],
  [0, 0.38, 0.235, 8, 0.65, true], [1, 0.95, 0.315, 10, 0.58, false],
  [1, 0.07, 0.385, 7, 0.53, true],
];

// Fuji: a broken lip of snow feeds narrow gullies. Long, unbroken runs
// describe the lit western face and the violet eastern face. At the foot
// the two colours converge AND lose opacity; no opaque bottom stripe.
function fujiArt() {
  const pal = { w: shade(TN.fg, 0.88), i: tone(TN.fg, TN.mag, 0.42),
    l: tone(TN.blue, TN.mag, 0.68), v: '#8972cc', d: '#7055a7' };
  const summit = ['wwwwwii', 'wwwwwwwiii', 'wwwwwwwiiii', 'wwwwwwiwwiii', 'wwwwiwwiiwiiii',
    'wwwwiwwwiiwiiiiv', 'wwwllwwwiiwiiiivv', 'wwlllwwliiwviiivvv', 'wllllwwllivvviiivvvv',
    'lllllwwllivvviidddvvv', 'llllwllllivvvviddddvvv', 'lllllllllivvvvidddddvvv',
    'lllllllllivvvvdddddddvvv', 'lllllllllvvvvdddddddddvvv'];
  // The crease inside each face trails downhill, broadening below the ice.
  const slopes = [[11, 2, 7, 9], [12, 3, 8, 10], [13, 3, 9, 11], [14, 4, 10, 13],
    [16, 4, 12, 14], [17, 5, 13, 16], [19, 5, 15, 17], [22, 5, 16, 20],
    [24, 6, 18, 22], [27, 6, 20, 25], [30, 6, 23, 28], [33, 6, 26, 31]]
    .map(([sun, ridge, flank, shade]) => [2, 'l'.repeat(sun) + 'v'.repeat(ridge)
      + 'l'.repeat(flank) + 'd'.repeat(shade)]);
  const skirts = [];
  for (let i = 0; i < 12; i++) {
    // Two uppercase ranges keep these haze colours separate from the summit.
    const k = (i + 1) / 12, left = String.fromCharCode(65 + i), shadow = String.fromCharCode(78 + i);
    const a = Math.round(255 * (1 - smoothstep(0, 1, k))).toString(16).padStart(2, '0');
    pal[left] = tone(pal.l, '#9b5fd6', k) + a; pal[shadow] = tone(pal.d, '#9b5fd6', k) + a;
    skirts.push(left.repeat(68 + i * 4) + shadow.repeat(33 + i * 3));
  }
  return centeredArt(summit.concat(slopes, skirts), pal);
}
const FUJI = fujiArt();

// Skytree: needle, icy spiral gallery, broad Tembo Deck, tapering tripod.
const SKYTREE = centeredArt([
  [8, 'w'], [6, 'c'], [4, 'b'], 'www', [6, 'ccc'],
  'wwwww', 'ccccccc', 'bbbbb', [8, 'ccb'], 'www', [3, 'bbb'],
  'wwwwwww', 'wwwwwwwww', 'ccccccccccc', 'bbbbbbbbb', 'vvvvv',
  [7, 'ccbb'], [3, 'bccc'], [4, 'ccbbb'], [4, 'cc.vb'], 'ccccccc',
  [5, 'cc..vbb'], 'bbbbbbbbb', [5, 'bc..v..bb'], 'vbbbbbbbbbbbv',
], { w: shade(TN.cyan, 0.8), c: TN.cyan, b: TN.blue, v: TN.comment });

// Tokyo Tower: alternating vermilion and ivory on the aerial, two amber
// lantern decks, open X-braces and a flared arch at street level.
const TOKYO_TOWER = centeredArt([
  [4, 'p'], [3, 'r'], [2, 'p'], [3, 'r'], 'ppp', [3, 'ooo'], 'ppp',
  'yyyyy', 'wwwww', 'rrrrr', [3, 'orr'], 'o.o', 'oro', 'ppp',
  'o.r.o', 'oo.oo', 'r.r.r', 'oo.oo', 'ooooo',
  'rr...rr', 'r.r.r.r', 'o..r..o', 'r.r.r.r', 'rr...rr', 'ooooooo',
  'yyyyyyyyy', 'wwwwwwwww', 'rryyyyyrr', 'rrrrrrrrr',
  'oo.....oo', 'or.r.r.ro', 'or..r..ro', 'rr..o..rr', 'rr.r.r.rr',
  'oo.r...r.oo', 'orr.....rro', 'ooooooooooo', 'rr.r...r.rr',
  'rr...r.r...rr', 'rr....r....rr', 'rr...r.r...rr', 'rr..r.....r..rr',
  'rr.r.......r.rr', 'ooooooooooooooo', 'oorrr.....rrroo', 'orr.........rro',
  'orr...........rro', 'rrr.............rrr', 'ssrr...........rrss',
], { r: '#df5846', s: tone(TN.black, TN.red, 0.38), o: TN.ora, p: shade(TN.ora, 0.77),
  y: TN.yel, w: shade(TN.yel, 0.68) });

// ---------------------------------------------------------------- sprites --
// Neon rose petals: three sizes, three tumble frames each (open, half, edge-on).
const PP = { r: TN.rose, h: TN.pink, d: '#a3004f' };
const PETALS = [
  [pixels(['.rh', 'drr'], PP), pixels(['rrh'], PP), pixels(['rh'], PP)],
  [pixels(['..rh', '.rrh', 'rrr.', 'dr..'], PP), pixels(['.rrh', 'drr.'], PP), pixels(['rrh'], PP)],
  [pixels(['....rh.', '..rrrhh', '.rrrrh.', 'rrrrh..', 'drr....'], PP),
   pixels(['...rrh.', '.rrrrhh', 'ddrrr..'], PP),
   pixels(['..rrh', 'ddrr.'], PP)],
];

// Lens-close rose petal, built once: an obovate blade whose top edge rolls
// back on the right (the paler underside shows above a dark crease), a cup
// lit from the upper left, and faint veins fanning out of a narrow claw.
function wipePetalArt(w, h) {
  const centre = v => w / 2 - 0.5 + 1.4 * Math.sin(v * Math.PI) - 1.2 * v * v; // a gentle bow
  const half = v => {
    const cap = v < 0.38 ? Math.sqrt(Math.max(0, 1 - ((0.38 - v) / 0.38) ** 2)) : 1;
    const taper = v < 0.38 ? 1 : 1 - 0.88 * ((v - 0.38) / 0.62) ** 1.5;
    return (w / 2 - 0.5) * cap * taper;
  };
  const shape = [];
  for (let y = 0; y < h; y++) {
    shape.push([]);
    for (let x = 0; x < w; x++) {
      // A soft wave on the rim keeps the top from reading as a geometric arc.
      const v = (y + 0.5 + 0.9 * Math.sin(x * 0.55 + 1)) / h;
      shape[y].push(v > 0 && Math.abs(x - centre(v)) <= half(v));
    }
  }
  const inside = (x, y) => y >= 0 && y < h && x >= 0 && x < w && shape[y][x];
  const rows = [];
  for (let y = 0; y < h; y++) {
    let row = '';
    for (let x = 0; x < w; x++) {
      if (!inside(x, y)) { row += '.'; continue; }
      const v = (y + 0.5) / h, u = (x - centre(v)) / Math.max(0.5, half(v));
      let lip = 0; while (inside(x, y - lip - 1)) lip++;       // depth below the rim
      let side = 0; while (inside(x + side + 1, y)) side++;    // depth from the right edge
      // The reflexed edge: widest at the top right, wrapping a little way
      // down the right side, then a dark crease where it folds back.
      const roll = Math.max(1 + Math.round(4 * smoothstep(-0.25, 0.85, u)),
        v < 0.5 ? Math.round(9 * (1 - v / 0.5)) - side : 0);
      if (lip < roll || (v < 0.5 && side < 3 * (1 - v / 0.5))) {
        row += lip === 0 && u < 0.1 ? 'w' : 'h'; continue;
      }
      if (!inside(x - 1, y) || !inside(x + 1, y) || !inside(x, y + 1)) { row += 'k'; continue; }
      if ((lip === roll && u > -0.45) || (v < 0.55 && side < 4.2 * (1 - v / 0.55) + 0.5)) {
        row += 'D'; continue;                                   // shadow under the roll
      }
      // Cup shading: bright upper-left, deep toward the right and the claw.
      // Cup shading: the rim is lit, the blade deepens toward the claw and
      // the right, and the edges stay a touch brighter than the hollow.
      let s = 0.86 - 0.78 * v - 0.2 * u + 0.12 * Math.abs(u) - 0.4 * Math.max(0, v - 0.72);
      if (lip >= 3 && lip <= 5 && u < -0.25 && u > -0.85) s += 0.32;    // sheen below the lit rim
      const bx = w / 2 - 1.5, by = h + 1, ang = Math.atan2(x - bx, by - y);
      const vein = [-0.3, 0.02, 0.32].some(a => Math.abs(ang - a) < 0.035);
      // Banded, not dithered, and veins only near the claw: a rotated run
      // costs path points, so fewer runs keep the wipe frames under 3 ms.
      if (vein && v > 0.55 && v < 0.92) s += 0.17;
      row += s > 0.98 ? 'h' : s > 0.56 ? 'p' : s > 0.24 ? 'r' : s > 0.04 ? 'd' : 'D';
    }
    rows.push(row);
  }
  return rows;
}
const WIPE_PETAL = pixels(wipePetalArt(30, 34),
  { ...PP, k: '#610d49', p: '#ff429c', w: '#ffd6f6', D: '#78063f' });

// Mapache Coder, hand-pixelled from the avatar turnaround. k = outline,
// f/d/l/w = fur, m/n = mask/nose, b/B = glasses, v/p = iris/pupil,
// h/s/H = hoodie and folds, a = embroidery, T/t = tail rings.
const MP = {
  k: '#180e24', f: '#9d83b0', d: '#806593', l: '#b3a0c2', w: '#e9c6e7',
  m: '#2f1a44', n: '#130a1b', b: '#2e5bc9', B: '#7aa2f7', v: '#9b4dff', p: '#2a0a6e',
  h: '#352568', s: '#2a1d55', H: '#44317e', a: '#b44ce8', T: '#d4abea', t: '#5e3483',
  // Face detail (MapacheVtuber PALETTE: white, eye_light, eye_rim, nose_hi).
  W: '#fbf9fb', o: '#d2b0ff', g: '#4a1c8c', y: '#6a5a7a', x: '#f0dcf6', z: '#c8a6df', M: '#3a2152',
  // Tail rings: tail letters r/q stay for the hoodie palette; M = mask2.
  r: '#bb8dd5', q: '#4a2668',
  // Gamer Bomber in this theme's colors: violet jacket, pale tee, pink trim, cyan ribs, blue denim.
  J: '#5a3cae', j: '#44298c', i: '#2e1c66', L: '#7a5cd0', e: '#f6ecff',
  N: '#ff6fb5', P: '#4fe3ff', R: '#c2447f', D: '#4b5fa3', E: '#36437d',
  F: '#6b82c9', C: '#4fe3ff', S: '#dccdf2',
};

// Sprite layers are row arrays in body coordinates (row 0 = first body row).
// `over` draws `top` over `base` wherever `top` is not transparent.
function over(base, top) {
  return base.map((row, y) => {
    const t = top[y] || '';
    let out = '';
    for (let x = 0; x < Math.max(row.length, t.length); x++) {
      const c = t[x];
      out += c && c !== '.' ? c : row[x] || '.';
    }
    return out;
  });
}
// Sparse layer: [row, column, text] entries on a 20-row body grid.
function layer(entries, rows = 20) {
  const out = Array(rows).fill('');
  for (const [y, x, s] of entries) out[y] = over([out[y].padEnd(x, '.')], ['.'.repeat(x) + s])[0];
  return out;
}
// Swap letters, optionally only inside rows [from, to).
function recolor(rows, map, from = 0, to = rows.length) {
  return rows.map((row, y) => y < from || y >= to ? row : row.replace(/./g, c => map[c] || c));
}
// Remove a tail baked into a drawing: tail letters right of `minCol`, then
// the outline pixels that no longer touch anything but outline or air.
function stripTail(rows, minCol) {
  const g = rows.map(r => [...r.padEnd(36, '.')]);
  const at = (x, y) => (g[y] && g[y][x]) || '.';
  g.forEach(r => r.forEach((c, x) => { if (x >= minCol && (c === 'T' || c === 't')) r[x] = '.'; }));
  for (let pass = 0; pass < 3; pass++) {
    g.forEach((r, y) => r.forEach((c, x) => {
      if (c !== 'k' || x < minCol) return;
      const solid = [[1, 0], [-1, 0], [0, 1], [0, -1]].some(([dx, dy]) => !'.k'.includes(at(x + dx, y + dy)));
      if (!solid) r[x] = '.';
    }));
  }
  return g.map(r => r.join(''));
}

// Raccoon tails in the head's fur colours with dark mask-coloured rings,
// generated once by a ring/tuft script (rounder, short, tufts at every ring
// seam, shaded low and right, lit high and left) and pasted as literals.
// Facing the viewer the tail rises behind the right hip. From behind it leaves the spine, rounds over the seat and
// curls up past the right elbow, drawn over the body.
const TAIL_UP = [
  '',
  '',
  '',
  '',
  '..............................kk',
  '.............................kmmk',
  '............................kmMmmk',
  '............................kmMMmk',
  '...........................kmMMMmk',
  '...........................klfffddk',
  '...........................kMfffdddk',
  '..........................kmMMMMmdk',
  '.........................kllMMMMmk',
  '........................kkllffffmk',
  '.......................kllMMfffdddk',
  '.......................kllfMMMfdddk',
  '........................kffMMMmddk',
  '.......................kffffMmmmk',
  '.......................kffffdmmk',
  '........................kkdddmk',
];
const TAIL_CURL = [
  '',
  '',
  '',
  '..............................k',
  '............................kkmk',
  '...........................kmMmmk',
  '...........................kmMMmk',
  '...........................kmMMmk',
  '..........................kmMMMmmk',
  '.........................klmMMMmk',
  '....................k.kkkkllfMMmk',
  '..................kklkllmmMfffdmk',
  '.................klllmmlMMMMffddk',
  '.................klllMMffMMMMfddk',
  '.................kfffMMfffMMmdddk',
  '................kffffMMffffmmmdk',
  '................kffffMMMfdddmkk',
  '.................kdddmmmddddk',
  '.................kdddmmmdddk',
  '.................kdddmkkdkk',
];
const TAIL_CURL_LIFT = [
  '',
  '',
  '..............................kk',
  '.............................kmmkk',
  '............................kmMMmmk',
  '............................kmMMmmk',
  '............................kmMMmk',
  '...........................kmMMMmk',
  '..........................kmMMMmdk',
  '.........................kllMMMmmk',
  '....................k.kkkmllfMMmmk',
  '..................kklkllmmMffffmmk',
  '.................klllmmlMMMMffdddk',
  '.................klllMMffMMMMfddk',
  '.................kfffMMfffMMmdddk',
  '................kffffMMffffmmmdk',
  '................kffffMMMfdddmkk',
  '.................kdddmmmddddk',
  '.................kdddmmmdddk',
  '.................kdddmkkdkk',
];

// All drawings share the same registration: 24 rows of head above 20 of
// shoulders, paws and seat. Only the transparent right margin is omitted.
function mapacheArt(head, body) {
  return pixels(head.concat(body).map(row => row.padEnd(36, '.')), MP);
}

const FRONT_BROW = [
  '.......kk.................kk',
  '......kwwk...............kllk',
  '......kwmlk.............klmwk',
  '.....klwmmlk.....kkk...klmmlk',
  '.....klwmmmlkkkkkllfkkklmmmlk',
  '.....klwmmmllwwllllffffmmmmlk',
  '.....klwmmdlllllfffffffddmmlk',
  '.....kllddllwwllffffflllffdlk',
  '......kddllwwwwllfffllwwllfdk',
  '......kdllllllllfffflllllllddk',
];
const FRONT_EYES = [
  '.....kdmBBBbbbbbbffBBBbbbbbbmddk',
  '.....kmmBmmmmmmmbbbBmmmmmmmbmmmk',
  '....kdmmBmzzzzzmbddBmzzzzzmbmmmdk',
  '....kfmmBmxWvvxmbffBmxWvvxmbmmmfk',
  '...kflmmBmxvppxmbllBmxvppxmbmmmlfk',
  '....klmmBmmzovzmbllBmmzovzmbmmmlk',
];
const BLINK_EYES = [
  FRONT_EYES[0], FRONT_EYES[1],
  '....kdmmBmmmmmmmbddBmmmmmmmbmmmdk',
  '....kfmmBmmddd mbl lBmmddd mbmmmfk'.replace(/ /g, 'm'),
  '...kflmmBmdnnndmbllBmdnnndmbmmmlfk',
  '....klmmBmmmmmmmbllBmmmmmmmbmmmlk',
];
const FRONT_MUZZLE = [
  '...klmmmbbbbbbbbbnnbbbbbbbbbmmmldk',
  '..klwwmmmmmmmwwwynnnwwwmmmmmmmwwldk',
  '...klwwwwwllwwwwwnnwwwwllwwwwwwldk',
  '..kdllwwwwwwwwwwwnwwwwwwwwwwwlllddk',
  '....kdlllwwwwwwmwmwmwwwwwwlllddk',
  '.....kddllllwwwwmwmwwwwllllddk',
  '.......kkddlllllllllllllddkk',
  '..........kkkddfffffffddkk',
];
const FRONT_BODY = [
  '.........kHHaakwwwwwwkaHHk',
  '........kHHamBakwwwwkamBahk',
  '.......kHHHamBaklllkHamBahhk',
  '......kHHhhhaaHHhhhHhhaahhssk',
  '.....kHahhshhHahhhhhhaHhhahhsk',
  '....klllkHshhHahhhhhhaHhshaask',
  '....kwlfdkhhHhhaHhhahaHhshhhsk',
  '....kllldkhhHhahhhahhhahshhssk..kk',
  '.....kddkHhhHhhaHahhhaHhshsssk.kTTk',
  '......ksHHhshhhhhhhhhhhhsHssskkTTTk',
  '.......kssshhHhhhhhhHhhhsHHssktTTTk',
  '........kkkhhhHHHHHHhhhsksllkttttk',
  '........kHHsshhhhhhhhhsskwlfkttttk',
  '.......kHHhhHssssssssHHhhkddkTTTtk',
  '......kHHhhhhshhkkhhshhhhHkkTTTTk',
  '......kHhhhhhsskk..ksshhhhHkTTtk',
  '......kthHHHHhk....khHHHHhtkttk',
  '.....kttaaathsk....kstaaattkkk',
  '.....kwlllllldk....kdlllllwk',
  '......kkkkkkkk......kkkkkkk',
];

// The nearer lens remains broad through the first turn; the far lens and
// far cheek foreshorten, then disappear as the nose breaks the silhouette.
const QUARTER_HEAD = [
  '.........kk..............kk',
  '........kwlk............kwlk',
  '........kwmlk..........kwmlk',
  '.......klwmmk....kkk..klmmdk',
  '.......klwmmlkkkkllfkklmmmdk',
  '.......klwmllwwllllfffmmmmdk',
  '.......kldllllllfffffffddmdk',
  '.......kfllwllffffllwwllffdk',
  '......kllwwwwlfffllwwwwllffdk',
  '......kflllllfffllllllllllfdk',
  '.....kmBBbbbbffBBBbbbbbbmffddk',
  '....kmmBmmmmbbbBmmmmmmmbbBBBdk',
  '....kmmBzzzmbdfBmzzzzzmbmbbbfk',
  '...kmmmBWvxmbffBmxWvvxmbmmmfdk',
  '...klmmBppxmbllBmxvppxmbmmmlfdk',
  '..klwmmBmzomblwBmmzovzmbmmlffdk',
  '...klmmbbbbbnnnbbbbbbbbbmmlddfk',
  '..kwwwwmmwwnnnnwwmmmmmmmwwlllddk',
  '...kllwwwwwwnnwwwwwwwwwwwllllfk',
  '...kllwwwwwwnwwwwwwwwwwlllllddk',
  '....kllwwmmwmwwmmwwwwlllllddk',
  '.....kdlllwwwwwwwwwlllldddkk',
  '.......kddlllllllfllldddkk',
  '.........kkddfffffffddkk',
];
const QUARTER_BODY = [
  '.........kHakwlllwwkkaaaHk',
  '........kHamBkwllwkHamBmahk',
  '........kHamBhkwwkHammBmahsk',
  '.......kHhaahhhkkHHhaaaahhssk',
  '.......kHHHhahhhhhahHHahhhssk',
  '......kHhahhahhhhhahHaahhhssk',
  '.....kHlkhHhhahhahhhhhhshhhsk',
  '.....kwlkHhhaHhahhahhssHahhsk..kk',
  '.....kldkhhhhahhhahhhsshaassk.kTTk',
  '......kdkHHhhhhhhhhhhshhHHsskktTTk',
  '.......kshHHhhhhhhhhhshhhhsskTTTtk',
  '........ksshHHHHHhhhhsHHsssktttttk',
  '........kHhsshhhhhhsskslllkttttTk',
  '.......kHHhHsssssssshkwlfdkTTTTTk',
  '......kHHhhhsHHhhhhshklddkTTTTtk',
  '......kHhhssshhhhhssshkkktttttk',
  '.....kthHHHskhhhhhssskttttttkk',
  '....kttaaatkkstaaatsskTTTkkk',
  '....kwlllllkdwlllllldkkkk',
  '.....kkkkkkkkkkkkkkkk',
];
const SIDE_HEAD = [
  '...................kk',
  '..................kwlk',
  '.................kwmlk',
  '............kkk.klmmdk',
  '..........kkllfkllmmdk',
  '.........klllllllmmdldkk',
  '........klllllllflddfffdk',
  '.......kllwwllffffdfffffdk',
  '.......klwwwllffflllfffffdk',
  '......kdllllffffllffffffffdk',
  '.......kBBbbbfflfffffffffddk',
  '.......kBmmmbbbBBBBBBfllffdk',
  '.......kBWvxbmmbbbbbbflffddk',
  '.......kBpvxbmmmmmmfffffdddk',
  '......kmBpozbmmmmmlllfffdddk',
  '.....kwwBmvmbmmmmllllffdddfk',
  '..kkkwwwbbbbwmmmwwwllffdddldk',
  'knnnnwwwwwwwwwwwwwllllfffdddk',
  'knnnwwwwwwwwwwwwwlllllfdddk',
  '.kkmwwwwwwwwwwwwllllffdddk',
  '...kkkmmwwwwwwlllllffddkk',
  '.....kdllwwwwllllfffddkk',
  '.......kdllllllfffddkk',
  '.........kkddfffddkk',
];
const SIDE_BODY = [
  '..........klwllkkaaaHHkk',
  '.........kHkwlkHamBmaHHHk',
  '.........kHhkkHamBBmahHHHk',
  '........kHhhhhHammmahhHHsk',
  '........kHhahhHhaaaHhhhssk',
  '........kHhahhsHHhHaahsssk',
  '........kHhahhsHaaHhhHsssk',
  '........kHhhhhshaaHhhHssk......kk',
  '........kHhhhshHHhHaahssk.....kTTk',
  '........kHHhhshHHhhhahsk.....kTTTk',
  '.......kHHhhhhshhhhhsssk....ktTTtk',
  '......kHHHhhhhshHHhhhhsk...ktttttk',
  '.....kHHHhhhhhsshHHHsssk..kttttTtk',
  '.....kHhhhhhhssksllldksskkTTTTTTk',
  '.....kHhhhhsssskwlffdksskTTTTTTtk',
  '......kHhhssshhkllfdkssskttTTttk',
  '.....kttHHkshhhskkkkssskttttttk',
  '....kttaaakstttaaathssktTTTtkk',
  '...kwlllllkwlllllllddkTTTTkk',
  '....kkkkkkkkkkkkkkkkkkkkkk',
];

// Facing the city: fur direction and cheek tufts, not a second face. A
// sliver of blue at each temple is all we see of the glasses from here.
const BACK_HEAD = [
  '.......kk.................kk',
  '......kwlk...............klwk',
  '......kwmdk.............kdmwk',
  '.....klwmmdk.....kkk...kdmmlk',
  '.....klwmmmdkkkkkllfkkkdmmmlk',
  '.....kldmmllllllllffffffmmddk',
  '.....klflllllllllllfffffffddk',
  '.....kfflllllllllllfffffffddk',
  '......kddlllllllllllfffffddk',
  '......kflllllllllllfffffffdk',
  '......kmdllllllllllfffffffdmk',
  '.....kBmmlllllllllffffffffmbk',
  '.....kbmmflllllllffffffffdmbk',
  '.....kmmmffffffffffffffffdmmk',
  '....kwmmffffffffffffffffdddmmk',
  '...kwmmffffffffffffffffddddmmwk',
  '....kwlfffffffffffffffdddddlwk',
  '..kllddfffffffffffffddddddddldk',
  '...kllddddfffffffddddddddddldk',
  '....kdlddddddddddddddddddddddk',
  '.....kddddddddddddddddddddddk',
  '......kkddddddddddddddddddkk',
  '........kkddddddddddddddkk',
  '..........kkkddddddddkkk',
];
const TILT_HEAD = [
  '.........kk',
  '........kwlk',
  '.......klwmdk............kk',
  '.......klwmmdk..........klwk',
  '......klwmmmdkkk.......kdmwk',
  '......kldmmlllllkkkkkkkfmmlk',
  '......klfllllllllllfffffmmdk',
  '......kffllllllllllfffffffdk',
  '.......kddllllllllllffffffdk',
  '......kflllllllllllfffffffdk',
  '......kBmllllllllllfffffffddk',
  '.....kbmmlllllllllffffffffdmk',
  '.....kmmmflllllllffffffffdmbk',
  '....kwmmfffffffffffffffffdmbk',
  '...kwmmfffffffffffffffffddmmk',
  '....kwlffffffffffffffffdddmmk',
  '..kwlfffffffffffffffffddddmlwk',
  '...klldfffffffffffffddddddflk',
  '....klldddfffffffdddddddddddldk',
  '.....kdddddddddddddddddddddldk',
  '......kdddddddddddddddddddldk',
  '.......kdddddddddddddddddddk',
  '........kkdddddddddddddddkk',
  '..........kkkddddddddkkk',
];
// The hood folds into a low point between the shoulders. The tail crosses
// the seated haunch and curls up on the right, its bands following the bend.
const BACK_SHOULDERS = [
  '.........kHHHHHHHHHHHHHsk',
  '........kHHhllllllllHHHHsk',
  '.......kHHHHHHHHHHHHHHhhssk',
  '......kHHHhhhhhhhhhhhhhHhhsk',
];
const BACK_SLEEVES = [
  '.....kHHhhHhhhhhhhhhhhHhhHhsk',
  '....klldkhsHhhhhhhhhhHshHahhsk',
  '....kwlfkHssHhhhhhhhHsshhaahsk',
  '....klllkHHssHhhhhhHssHhHHhssk..kk',
  '.....kdkHHHshsHHHHHssHhhhhsssk.kTTk',
  '......kHHhhshhhssssshhhhhHssskkTTTk',
  '.......kssshhhhhhhhhhhhhhHsskTTTTtk',
  '........kkkhhhhhhhhhhhhsksllktttttk',
  '.........kHhhhHHhhhhhHhskwlfktttttk',
  '........kHHhhHHhhhhHHhhskldkTTTTTtk',
];
const LOWERED_SLEEVE = [
  '.....kHHhhHhhhhhhhhhhhHhhHhsk',
  '.....kHahhsHhhhhhhhhhHshHahhsk',
  '....kHhaahssHhhhhhhhHsshhaahsk',
  '....kHHhHHhssHhhhhhHssHhHHhssk..kk',
  '....kHHhHHhshsHHHHHssHhhhhsssk.kTTk',
  '....kHhhhhsshhhssssshhhhhHssskkTTTk',
  '....kHHhhsshhhhhhhhhhhhhhHsskTTTTtk',
  '....kssshskhhhhhhhhhhhhsksllktttttk',
  '....kllldkHhhhHHhhhhhHhskwlfktttttk',
  '....kwlfkHHhhHHhhhhHHhhskldkTTTTTtk',
];
// The seat without its tail: the tail is a separate layer drawn over it.
const BACK_SEAT = [
  '.......kHHHhhhhhhHHhhhhhhssk',
  '......kHhhHHHHHHhhhhhhhhhssk',
  '......kHhhhssssssshhhhhhhssk',
  '......khhhssskkkkksssshhhssk',
  '......kdlllkk.....kkssllldk',
  '.......kkkkk.......kkkkkkk',
];
// One ear folds a fraction lower with the blink.
const BLINK_BROW = ['..........................kk', '......kk.................kllk',
  '.....kwmlk..............klmwk'].concat(FRONT_BROW.slice(3));
// Bodies per outfit, all without a tail.
const HOODIE = {
  front: stripTail(FRONT_BODY, 27),
  quarter: stripTail(QUARTER_BODY, 22),
  side: stripTail(SIDE_BODY, 22),
  back: stripTail(BACK_SHOULDERS.concat(BACK_SLEEVES), 28).concat(BACK_SEAT),
  backArm: stripTail(BACK_SHOULDERS.concat(LOWERED_SLEEVE), 28).concat(BACK_SEAT),
};

// Gamer Bomber (MapacheVtuber `_bomber`): navy jacket open over a cream tee
// with a magenta gamepad, neon trim on the opening, orange and magenta rib
// stripes on collar, cuffs and hem, headphones on the collar, jeans, sneakers.
const JACKET = { H: 'J', h: 'j', s: 'i', a: 'j', m: 'k', B: 'C' };
const DENIM = { H: 'F', h: 'D', s: 'E', t: 'E', a: 'D', k: 'k' };
const SNEAKER = { t: 'e', a: 'N', h: 'e', H: 'e', s: 'S', w: 'S', l: 'S', f: 'S', d: 'R' };
function dress(rows, legsFrom, shoesFrom, patches) {
  let out = recolor(rows, JACKET, 0, legsFrom);
  out = recolor(out, DENIM, legsFrom, shoesFrom);
  out = recolor(out, SNEAKER, shoesFrom);
  return over(out, layer(patches));
}
const tee = (y, x, logo = 'eeeee') => [y, x, 'Ne' + logo + 'eN'];
const BOMBER = {
  front: dress(HOODIE.front, 12, 17, [
    [0, 10, 'RPPR'], [0, 22, 'PPR'],
    [1, 11, 'kCCk'], [2, 11, 'kCCk'], [1, 21, 'kCCk'], [2, 21, 'kCCk'],
    tee(3, 13), tee(4, 13), tee(5, 13, 'RReRR'), tee(6, 13, 'RRRRR'), tee(7, 13, 'ReeeR'),
    tee(8, 13), tee(9, 13), tee(10, 13),
    [5, 9, 'RP'], [6, 10, 'RP'], [7, 10, 'RP'], [8, 9, 'RP'],
    [10, 24, 'RPPR'], [11, 11, 'RPPPPPPPPPPPR'],
  ]),
  quarter: dress(HOODIE.quarter, 12, 17, [
    [0, 10, 'RPR'], [0, 21, 'PPR'],
    [1, 11, 'kCk'], [2, 11, 'kCk'], [1, 20, 'kCCk'], [2, 20, 'kCCk'],
    [3, 13, 'NeeeeeN'], [4, 13, 'NeeeeeN'], [5, 13, 'NRReRRN'], [6, 13, 'NRRRRRN'],
    [7, 13, 'NReeeRN'], [8, 13, 'NeeeeeN'], [9, 13, 'NeeeeeN'], [10, 13, 'NeeeeeN'],
    [6, 9, 'P'], [7, 9, 'R'], [8, 9, 'P'],
    [11, 9, 'RPPPPPPPPPPPR'], [11, 22, 'RPPR'],
  ]),
  side: dress(HOODIE.side, 14, 17, [
    [1, 16, 'kCCk'], [2, 16, 'kCCCk'], [3, 16, 'kkkk'],
    [2, 10, 'N'], [3, 9, 'eN'], [4, 9, 'eN'], [5, 9, 'eN'], [6, 9, 'eN'], [7, 9, 'eN'], [8, 9, 'eN'],
    [5, 17, 'RPR'], [6, 16, 'RPPPR'], [7, 17, 'RPR'],
    [12, 16, 'RPPR'], [13, 6, 'RPPPPPPPR'],
  ]),
  back: dress(HOODIE.back, 14, 18, [
    [0, 10, 'RRRRRRRRRRRRRR'], [1, 11, 'PPPPPPPP'],
    [4, 6, 'kC'], [4, 27, 'Ck'],
    [5, 25, 'RPR'], [6, 25, 'PPP'], [7, 25, 'RPR'],
    [5, 9, 'R'], [6, 9, 'P'], [7, 9, 'R'],
    [10, 25, 'RPR'], [13, 9, 'RPPPPPPPPPPPPPR'],
  ]),
};
BOMBER.backArm = dress(HOODIE.backArm, 14, 18, [
  [0, 10, 'RRRRRRRRRRRRRR'], [1, 11, 'PPPPPPPP'],
  [4, 6, 'kC'], [4, 27, 'Ck'],
  [5, 25, 'RPR'], [6, 25, 'PPP'], [7, 25, 'RPR'],
  [11, 5, 'RPPR'], [10, 25, 'RPR'], [13, 9, 'RPPPPPPPPPPPPPR'],
]);
const OUTFIT = 'bomber'; // 'bomber' or 'hoodie'
const OUTFITS = { hoodie: HOODIE, bomber: BOMBER };

function buildMapache(body) {
  const facing = (head, b, tail) => mapacheArt(head, over(tail, b));
  const away = (head, b, tail) => mapacheArt(head, over(b, tail));
  return {
    front: facing(FRONT_BROW.concat(FRONT_EYES, FRONT_MUZZLE), body.front, TAIL_UP),
    frontBlink: facing(BLINK_BROW.concat(BLINK_EYES, FRONT_MUZZLE), body.front, TAIL_UP),
    threeQuarter: facing(QUARTER_HEAD, body.quarter, TAIL_UP),
    side: facing(SIDE_HEAD, body.side, TAIL_UP.map(r => r.slice(3))),
    back: away(BACK_HEAD, body.back, TAIL_CURL),
    backTilt: away(TILT_HEAD, body.back, TAIL_CURL_LIFT),
    backTail: away(BACK_HEAD, body.back, TAIL_CURL_LIFT),
    backArm: away(BACK_HEAD, body.backArm, TAIL_CURL),
  };
}
const MAPACHE = buildMapache(OUTFITS[OUTFIT]);

const ROSE_PAL = { ...PP, k: '#290f2a', g: '#245950', l: '#438579' };
const ROSE_STEM = ['..kgk..', '.lkgklk', '.kllglk', '..kkgk.', '...kgk.', '....g..'];
const ROSE_ROWS = [
  ['..kk.k.', '.khrkrk', 'krdhrdk', 'krrdrdk', '.krrdk.', '..kdk..', ...ROSE_STEM],
  ['..kk.k.', '.khhkhk', 'khrhrrk', 'krrdhrk', '.khrrk.', '..kdk..', ...ROSE_STEM],
];
const ROSE = ROSE_ROWS.map(rows => pixels(rows, ROSE_PAL));

// Grip in art pixels relative to Mapache's bottom-center; rose cell (4, 9)
// lies in the paw. Use this same pivot when the flower leaves the hand.
const ROSE_ATTACH = { x: -12, y: -13 };
const GRIP_QUARTER = { x: -11, y: -12 }, GRIP_SIDE = { x: 0, y: -6 };
const GRIP_LOW = { x: -12, y: -7 };
function drawRose(g, x, y, frame = 0, alpha = 1, flip = false) {
  const art = ROSE[frame];
  g.pixels(art, x - (flip ? art.w - 4 : 4) * S, y - 9 * S, S, alpha, flip);
}

function drawMapache(g, x, y, pose, alpha = 1, flip = false) {
  const art = MAPACHE[pose];
  g.pixels(art, x - art.w * S / 2, y - art.h * S, S, alpha, flip);
}

// ---------------------------------------------------------------- camera ---
// The petal glides in and out over ~0.7 s each so it reads smoothly at 24 fps;
// the hold (COVER_AT..REVEAL_AT) and the pull-back timing are unchanged.
const WIPE_IN = 10.75, COVER_AT = 11.5, REVEAL_AT = 11.76, WIPE_OUT = 12.45;
const CLOSE_Z = 2.4, PULL_AT = COVER_AT + 0.05, WIDE_AT = 15;
const wideCam = { z: 1, x: 0, y: 0 }, camState = { ...wideCam };
function camera(lt) {
  if (lt >= WIDE_AT) return wideCam;
  const close = 1 - smoothstep(PULL_AT, WIDE_AT, lt);
  // Zoom in log space so the scale changes at an even perceived rate (a
  // linear zoom rushes at the end). Pan in scaled window pixels: the sprite's
  // midpoint, not its feet, is centered. Tying the pan to the zoom keeps the
  // ledge attached and the Mapache on a straight path to its corner.
  const drift = smoothstep(1.5, 2, lt) * (1 - smoothstep(4.5, 5, lt));
  camState.z = Math.pow(CLOSE_Z, close);
  const k = (camState.z - 1) / (CLOSE_Z - 1);
  camState.x = layout.closePanX * k + 3 * drift * Math.sin(lt);
  camState.y = layout.closePanY * k + 2 * drift * Math.sin(lt * 1.3);
  return camState;
}

function applyCamera(g, cam, parallax, W, H) {
  const z = 1 + (cam.z - 1) * parallax;
  g.translate(W / 2 - cam.x * parallax, H / 2 - cam.y * parallax);
  g.scale(z);
  g.translate(-W / 2, -H / 2);
}

// ---------------------------------------------------------- choreography ---
const RELEASE = 9.25, TURN_BEAT = 0.45;
const TURN = ['front', 'threeQuarter', 'side', 'back'];
const breath = t => 1 + Math.sin(t * 1.6);
function poseAt(t) {
  if (t < 5) return (t > 1.72 && t < 1.9) || (t > 4.1 && t < 4.28) ? 'frontBlink' : 'front';
  if (t < 7) return TURN[Math.min(3, Math.floor((t - 5) / TURN_BEAT))];
  if (t < 9) return t > 7.15 && t < 7.86 ? 'backTail' : 'back';
  if (t < 11) return 'backArm';
  return 'back';
}

// Fall displacement from the lowered paw, in world pixels. The blossom is
// six art pixels above the grip and swings around it as the stem turns.
const fallX = u => -18 * S * u, fallY = (u, H) => H * 0.38 * u * u;
const fallAngle = u => -3.3 * u;
function drawHero(g, L, H, t) {
  const x = L.perch[0], y = L.perch[1] + breath(t), pose = poseAt(t);
  if (t < RELEASE) {
    const frame = Math.floor(t * 2.4) % 2;
    if (pose === 'side') {
      // The near paw crosses the torso in profile; keep the bloom in view.
      drawMapache(g, x, y, pose);
      drawRose(g, x + GRIP_SIDE.x * S, y + GRIP_SIDE.y * S, frame);
      return;
    }
    const grip = pose === 'threeQuarter' ? GRIP_QUARTER : pose === 'backArm' ? GRIP_LOW : ROSE_ATTACH;
    drawRose(g, x + grip.x * S, y + grip.y * S, frame);
  } else if (t < 11) {
    const u = (t - RELEASE) / (11 - RELEASE);
    g.save();
    g.translate(x + GRIP_LOW.x * S + fallX(u), L.perch[1] + breath(RELEASE) + GRIP_LOW.y * S + fallY(u, H));
    g.rotate(fallAngle(u));
    drawRose(g, 0, 0, Math.floor(t * 2.4) % 2);
    g.restore();
  }
  drawMapache(g, x, y, pose);
}

// Screen-space like the ambient petals. At release the close-up is fixed
// and centered, so project each launch point once for its whole trajectory.
const SHED_AT = [0.08, 0.24, 0.4, 0.53];
function drawLoosePetals(g, W, H, t) {
  const drop = (t - RELEASE) / (11 - RELEASE);
  for (let i = 0; i < SHED_AT.length; i++) {
    const u = SHED_AT[i], age = (drop - u) * (11 - RELEASE);
    if (age < 0 || age >= 0.75) continue;
    const angle = fallAngle(u);
    const dx = GRIP_LOW.x * S + fallX(u) + 6 * S * Math.sin(angle);
    const dy = MAPACHE.front.h * S / 2 + breath(RELEASE) + GRIP_LOW.y * S + fallY(u, H) - 6 * S * Math.cos(angle);
    const x = W / 2 + CLOSE_Z * dx - age * (42 + 12 * i) + 5 * Math.sin(age * 7 + i);
    const y = H / 2 + CLOSE_Z * dy + age * (18 + 62 * age);
    // Centered on its frame so the tumble never shifts the petal sideways.
    const art = PETALS[1][Math.floor(age * 5 + i) % 3];
    const a = smoothstep(0, 0.08, age) * (1 - smoothstep(0.4, 0.75, age));
    g.pixels(art, x - art.w * S / 2, y - art.h * S / 2, S, a);
  }
}

// ----------------------------------------------------------------- draw ----
function drawStars(g, L, lt) {
  for (const s of L.stars) {
    const a = 0.25 + 0.6 * (0.5 + 0.5 * Math.sin(lt * s.sp + s.ph));
    if (s.s === 3) { // a little cross for the brightest ones
      g.rect(s.x - 1, s.y - 3, 2, 6, TN.fg, a);
      g.rect(s.x - 3, s.y - 1, 6, 2, TN.fg, a);
    } else {
      g.rect(s.x, s.y, s.s + 1, s.s + 1, s.s === 2 ? TN.fg : TN.comment, a);
    }
  }
}

function drawCityGlow(g, W, H, lt) {
  g.gradient(0, H * 0.4, W, H * 0.6, 180, '#4a1d7a00', '#8a2a8a77');
  g.glow(W * 0.2, H * 0.82, W * 0.34, '#9b5fd6', 0.16);
  g.glow(W * 0.6, H * 0.86, W * 0.38, '#ff6fb5', 0.13 + 0.03 * Math.sin(lt * 0.2));
  g.glow(W * 0.92, H * 0.8, W * 0.28, TN.blue, 0.14);
}

function drawMoonAndClouds(g, W, H, lt) {
  const x = W * 0.82, y = Math.max(H * 0.17, (MOON.h / 2 + 2) * S);
  g.glow(x, y, MOON.w * S * 0.94, TN.red, 0.15 + 0.035 * Math.sin(lt * 0.29));
  g.pixels(MOON, x - MOON.w * S / 2, y - MOON.h * S / 2, S);
  for (const [index, phase, band, wind, alpha, flip] of CLOUD_BANDS) {
    const art = CLOUDS[index], width = art.w * S, span = W + width;
    g.pixels(art, (phase * span + lt * wind) % span - width, band * H, S, alpha, flip);
  }
}

function drawTowers(g, L, lt, leftEdge) {
  const sx = L.skytreeX, sy = L.skytreeY, tx = L.towerX, ty = L.towerRoof - TOKYO_TOWER.h * S;
  if (sx + 14 * S > leftEdge) { // The Skytree is entirely off camera in the intro.
    g.glow(sx, sy + 40 * S, 14 * S, TN.cyan, 0.16 + 0.025 * Math.sin(lt * 0.78));
    const foot = sy + SKYTREE.h * S;
    if (foot < L.farY) g.rect(sx - SKYTREE.w * S / 2, foot, SKYTREE.w * S, L.farY - foot, TN.black);
    g.pixels(SKYTREE, sx - SKYTREE.w * S / 2, sy, S, 0.93);
    g.rect(sx - S / 2, sy - S, S, S, TN.red, 0.22 + 0.76 * smoothstep(-0.15, 0.95, Math.sin(lt * 1.34)));
  }
  g.glow(tx, ty + 38 * S, 13 * S, TN.ora, 0.16 + 0.025 * Math.sin(lt * 0.65 + 1));
  const width = TOKYO_TOWER.w * S, left = tx - width / 2;
  g.rect(left, L.towerRoof, width, L.farY - L.towerRoof, '#2b2054');
  g.rect(left, L.towerRoof, width, S, '#46307a');
  g.pixels(TOKYO_TOWER, left, ty, S, 0.95);
  g.rect(tx - S / 2, ty - S, S, S, TN.red, 0.22 + 0.76 * smoothstep(-0.15, 0.95, Math.sin(lt * 1.15 + 2)));
}

// The part of a parallax layer the window shows, in that layer's world
// pixels. Shapes wholly outside it are skipped: a cheaper frame keeps the
// scene at the full 24 fps, and nothing visible changes.
const view = { l: 0, r: 0, t: 0, b: 0 };
function viewOf(cam, parallax, W, H) {
  const z = 1 + (cam.z - 1) * parallax, px = cam.x * parallax, py = cam.y * parallax;
  view.l = (px - W / 2) / z + W / 2 - S; view.r = (W / 2 + px) / z + W / 2 + S;
  view.t = (py - H / 2) / z + H / 2 - S; view.b = (H / 2 + py) / z + H / 2 + S;
  return view;
}
const seen = (v, x, y, w, h) => x + w > v.l && x < v.r && y + h > v.t && y < v.b;

function drawFar(g, L, lt, v) {
  for (const b of L.far) {
    if (b.x + b.w < v.l || b.x > v.r) continue;
    g.rect(b.x, L.farY - b.h, b.w, b.h + 400, '#2b2054');
    g.rect(b.x, L.farY - b.h, b.w, S, '#46307a');               // rim lit by the city glow
    if (b.spire) {
      const sx = b.x + snap(b.w / 2), sy = L.farY - b.h - S * 4;
      g.rect(sx, sy, S, S * 4, '#46307a');
      const a = 0.3 + 0.7 * smoothstep(0, 1, 0.5 + 0.5 * Math.sin(lt * 1.2 + b.x));
      g.rect(sx, sy - S, S, S, TN.red, a * 0.8);
    }
  }
  for (const w of L.farLights) {
    if (!seen(v, w.x, w.y, S, S)) continue;
    const a = lightLevel(w, lt, 0.5);
    if (a > 0.05) g.rect(w.x, w.y, S, S, w.col, a * 0.45);
  }
}

// On/off level of one light: each window keeps its state for a while, then
// fades to its next state. Lights switch on one by one during the first 1.5 s.
// Light constants (period, phase, switch-on time) are precomputed by `light()`.
function light(o) {
  o.p = 7 + hash(o.id, 3) * 22; o.ph = hash(o.id, 4); o.on = hash(o.id, 7) * 1.5;
  return o;
}

function lightLevel(w, lt, odds) {
  if (lt < w.on) return 0;
  const k = lt / w.p + w.ph, e = Math.floor(k), f = k - e;
  const cur = hash(w.id, 100 + e) < odds ? 1 : 0;
  const level = f < 0.9 ? cur : lerp(cur, hash(w.id, 101 + e) < odds ? 1 : 0, smoothstep(0.9, 1, f));
  return lt < w.on + 0.25 ? level * smoothstep(w.on, w.on + 0.25, lt) : level;
}

function drawMid(g, L, H, lt, v) {
  for (const b of L.mid) {
    if (b.x + b.w < v.l || b.x > v.r) continue;
    g.rect(b.x, b.top, b.w, b.h + 400, b.body);
    g.rect(b.x, b.top, b.w, S, '#3d2b6e');
    g.rect(b.x + S, b.top - S * 2, S * 3, S * 2, b.body);       // roof box
  }
  for (const w of L.windows) {
    if (!seen(v, w.x, w.y, S * 2, S * 2)) continue;
    let a = lightLevel(w, lt, 0.4);
    if (w.tv) a *= 0.55 + 0.45 * noise(w.id, lt * 2.5);         // a TV flickering inside
    if (a > 0.05) g.rect(w.x, w.y, S * 2, S * 2, w.col, a * 0.85);
  }
  for (const s of L.signs) {
    const h = S * (s.glyphs.length * 4 + 1);
    if (seen(v, s.x - h, s.y - h, S * 5 + 2 * h, 3 * h)) drawSign(g, s, lt); // glow reaches ~h
  }
}

function drawSign(g, s, lt) {
  const n = s.glyphs.length, h = S * (n * 4 + 1), w = S * 5;
  const on = smoothstep(0.6 + s.id % 5 * 0.15, 1 + s.id % 5 * 0.15, lt);
  // Steady neon with a soft hum and an occasional slow dip, no strobe.
  let a = (0.82 + 0.18 * noise(s.id, lt * 2)) * (1 - 0.55 * smoothstep(0.45, 0.7, noise(s.id * 3.1, lt * 0.35)));
  a *= on;
  if (on <= 0) return;
  g.glow(s.x + w / 2, s.y + h / 2, h * 0.9, s.col, 0.16 * a);
  g.rect(s.x, s.y, w, h, '#241a48', 0.85 * on); // backing fades in with the sign, never a black box
  g.rect(s.x, s.y, w, S, s.col, a); g.rect(s.x, s.y + h - S, w, S, s.col, a);
  g.rect(s.x, s.y, S, h, s.col, a * 0.8); g.rect(s.x + w - S, s.y, S, h, s.col, a * 0.8);
  for (const [c, r, n] of signRuns(s)) {
    g.rect(s.x + S * (1 + c), s.y + S * (1 + r), S * n, S, TN.fg, a * 0.9);
  }
}

// A sign's lit glyph pixels merged into horizontal runs, found on first use:
// one rect per run instead of one per pixel, the same picture.
function signRuns(s) {
  if (!s.runs) {
    s.runs = [];
    s.glyphs.forEach((bits, k) => {
      for (let r = 0; r < 3; r++) for (let c = 0; c < 3; c++) {
        if (!(bits & (1 << (r * 3 + c)))) continue;
        let n = 1;
        while (c + n < 3 && bits & (1 << (r * 3 + c + n))) n++;
        s.runs.push([c, k * 4 + r, n]);
        c += n - 1;
      }
    });
  }
  return s.runs;
}

function drawPlane(g, W, H, lt) {
  const k = (lt / 46 + 0.35) % 1;
  if (k > 0.6) return;                                        // off screen most of the cycle
  const x = lerp(-60, W + 60, k / 0.6), y = H * (0.14 - 0.05 * k);
  g.rect(x, y, 2, 2, TN.fg, 0.55);
  const blink = smoothstep(0.55, 1, Math.sin(lt * 3.2));
  g.rect(x - 6, y + 1, 2, 2, TN.red, 0.2 + 0.8 * blink);
  g.glow(x - 5, y + 2, 7, TN.red, 0.2 * blink);
}

function drawTrack(g, L, W, H, lt) {
  const y = L.trackY;
  for (const px of L.pillars) g.rect(px, y + S * 2, S * 3, H - y, '#160f2c');
  // A Yamanote-green train crosses every 26 s, taking 9 s.
  const k = ((lt - 4) / 26) % 1;
  if (lt > 4 && k < 0.35) {
    const cars = 6, carW = S * 26, len = cars * (carW + S);
    const x0 = lerp(-len, L.cityRight + S * 10, k / 0.35), ty = y - S * 7;
    // Never snap moving things to the art grid: S-pixel jumps judder (GUIDE.md).
    for (let c = 0; c < cars; c++) {
      const cx = x0 + c * (carW + S);
      if (cx > L.cityRight || cx + carW < 0) continue;
      g.rect(cx, ty, carW, S * 7, '#2a2552');
      g.rect(cx, ty, carW, S, '#46407a');
      g.rect(cx, ty + S * 5, carW, S, TN.cyan, 0.85);
      for (let wx = 2; wx < 24; wx += 4) g.rect(cx + S * wx, ty + S * 2, S * 3, S * 2, '#e6ecff', 0.8);
    }
    const head = x0 + len;
    g.glow(head, ty + S * 4, 40, '#e6ecff', 0.22);
  }
  g.rect(-S, y, L.cityRight + S * 2, S * 2, '#1c1638');
  g.rect(-S, y, L.cityRight + S * 2, S, '#3d2b6e');
}

function drawNear(g, L, W, H, lt) {
  for (const r of L.roofs) {
    const top = H - r.h;
    g.rect(r.x, top, r.w, r.h + 400, '#130e26');
    g.rect(r.x, top, r.w, S, '#33265c');
    if (r.tank) {                                             // water tank on legs
      const tx = r.x + S * 3;
      g.rect(tx + S, top - S * 4, S, S * 4, '#130e26'); g.rect(tx + S * 6, top - S * 4, S, S * 4, '#130e26');
      g.rect(tx, top - S * 11, S * 8, S * 7, '#1a1333'); g.rect(tx, top - S * 11, S * 8, S, '#33265c');
      g.rect(tx + S, top - S * 12, S * 6, S, '#1a1333');
    }
    if (r.ac) {                                               // AC unit with a tiny status light
      const ax = r.x + r.w - S * 9;
      g.rect(ax, top - S * 3, S * 6, S * 3, '#1a1333'); g.rect(ax, top - S * 3, S * 6, S, '#33265c');
      const a = 0.4 + 0.6 * smoothstep(0, 1, 0.5 + 0.5 * Math.sin(lt * 0.8 + r.id));
      g.rect(ax + S * 4, top - S * 2, S, S, TN.green, a);
    }
  }
  // The Mapache's ledge: a parapet with a faint magenta neon trim.
  const l = L.ledge, top = H - l.h;
  g.rect(l.x, top, l.w, l.h + 400, '#110c24');
  g.rect(l.x, top, l.w, S, '#3a2a66');
  g.rect(l.x, top + S, l.w, S, TN.mag, 0.35 + 0.08 * noise(3, lt * 0.8));
  g.glow(l.x + (W - l.x) / 2, top + S, (W - l.x) * 0.5, TN.mag, 0.08);
  // Poles and wires.
  for (const p of L.poles) {
    g.rect(p[0], p[1] - S * 2, S * 2, H - p[1] + S * 2, '#0f0a1f');
    g.rect(p[0] - S * 3, p[1], S * 8, S, '#0f0a1f');
  }
  for (const w of L.wires) g.polyline(w, '#0c0818', 0.9, 2);
}

function drawPetals(g, L, W, H, lt) {
  // Wrap well outside the window so neither a petal nor its glow pops in.
  const span = H + 100, spanX = W + 80;
  for (const p of L.petals) {
    const fall = [9, 16, 28][p.tier] * (0.8 + 0.4 * p.sp);
    const wind = noise(p.i, lt * 0.12);
    const y = (p.y0 * span + lt * fall) % span - 50;
    const x = ((p.x0 * spanX + lt * fall * 0.9 + 60 * wind) % spanX + spanX) % spanX - 40;
    // One spin drives both the frame and the mirror, so the petal turns over
    // exactly when it is edge-on: open, half, edge, then the other face.
    const spin = Math.sin(lt * p.spin + p.i), turn = Math.abs(spin);
    const art = PETALS[p.tier][turn > 0.66 ? 0 : turn > 0.33 ? 1 : 2];
    const a = [0.45, 0.7, 0.95][p.tier];
    if (p.tier === 2) g.glow(x, y, 26, TN.rose, 0.18);
    // Centered on the frame: the tumble never shifts the petal's position.
    g.pixels(art, x - art.w * S / 2, y - art.h * S / 2, S, a, spin < 0);
  }
}

function drawPetalWipe(g, W, H, lt) {
  if (lt <= WIPE_IN || lt >= WIPE_OUT) return;
  const enter = smoothstep(WIPE_IN, COVER_AT, lt), exit = smoothstep(REVEAL_AT, WIPE_OUT, lt);
  const glide = smoothstep(WIPE_IN, WIPE_OUT, lt) - 0.5;
  // Overscan both dimensions: the opaque face, not just its transparent
  // bounding box, must hide the start of the pull-back on any aspect ratio.
  // Taller windows need more height: the blade tapers toward its claw.
  const art = WIPE_PETAL, peak = Math.max(1.34 * W / art.w, 1.8 * H / art.h);
  const size = peak * (lerp(0.065, 1, enter * enter) + 0.12 * exit);
  const x = lerp(-2 * peak, W / 2, enter) + (W / 2 + art.w * peak * 0.85) * exit + W * 0.06 * glide;
  const y = H * (lerp(0.89, 0.50, enter) - 0.09 * Math.sin(Math.PI * enter) - 0.33 * exit);
  // The halo trails the rim; a little roll and drift carry on through the hold.
  g.glow(x - size * 4, y + size, art.w * size * 0.62, TN.rose, 0.20);
  g.save();
  g.translate(x, y);
  g.rotate(-1.18 + 1.06 * enter + 0.59 * exit + 0.15 * glide);
  g.scale(1, lerp(0.36, 1, enter) - 0.38 * exit);
  // Pivot on the widest part of the blade, not the box centre.
  g.pixels(art, -art.w * size / 2, -art.h * size * 0.42, size);
  g.restore();
}

// The original's sky, over the theme's own.
const TOKYO_SKY = ['#0c0a22', '#1a1240', '#2a1a52', '#45206a', '#6a2a78'];
function tokyo(g, W, H, lt) {
  for (let i = 0; i < 4; i++) g.gradient(0, H * i / 4, W, H / 4 + 1, 180, TOKYO_SKY[i], TOKYO_SKY[i + 1]);
  const key = W + 'x' + H;
  if (key !== layoutKey) { layout = buildLayout(W, H); layoutKey = key; }
  const L = layout, cam = camera(lt);

  drawStars(g, L, lt);
  drawCityGlow(g, W, H, lt);
  drawMoonAndClouds(g, W, H, lt);

  g.save(); applyCamera(g, cam, 0.6, W, H);
  g.pixels(FUJI, W * 0.50 - FUJI.w * S / 2, Math.max(H * 0.29, H * 0.69 - FUJI.h * S), S, 0.94);
  const farLeft = W / 2 + (cam.x * 0.6 - W / 2) / (1 + (cam.z - 1) * 0.6);
  drawTowers(g, L, lt, farLeft);
  drawFar(g, L, lt, viewOf(cam, 0.6, W, H));
  // Haze between far and mid: separates the layers and sells the distance.
  g.gradient(-W, L.farY - H * 0.16, W * 3, H * 0.3, 180, '#3a226600', '#3a2266aa');
  g.restore();

  g.save(); applyCamera(g, cam, 0.85, W, H);
  drawMid(g, L, H, lt, viewOf(cam, 0.85, W, H));
  g.restore();

  g.save(); applyCamera(g, cam, 0.92, W, H);
  drawTrack(g, L, W, H, lt);
  g.restore();

  g.save(); applyCamera(g, cam, 1, W, H);
  drawNear(g, L, W, H, lt);
  drawHero(g, L, H, lt);
  g.restore();

  drawPlane(g, W, H, lt);
  drawPetals(g, L, W, H, lt);
  if (lt >= RELEASE && lt < 11) drawLoosePetals(g, W, H, lt);
}

// ================================================================ the trip ==
const PINK = '#ff6fb5', CYAN = '#4fe3ff', AMBER = '#ffb347', BLUSH = '#ffd1ea', STAR = '#e6ecff', NIGHT = '#0c0820';

// Story beats, in seconds from the first frame. Tokyo's petal hides the window at 11.5–11.76.
const LAUNCH = 11.6, ROCK_IN = 16.4, ROCK_COVER = 17.4, ROCK_LEAVES = 17.6, ROCK_OUT = 18.7, ARRIVE = 17.5;

// Shapes tested per pixel, back to front; each part gets its own shading and a dark edge.
const SHIP_INK = { k: NIGHT, h: '#ffffff', w: '#dfe4f5', s: '#aab1cc', d: '#7a80a6', e: '#4b4f78', q: '#ffa6d2', P: PINK, R: '#b83f7d', B: CYAN, b: '#2499c4', c: '#a8f4ff', g: '#23306cb8', G: '#ffffff38', A: AMBER,
  1: '#6a55c0', 2: '#3d2c86', 3: '#2a1d62', 4: '#1a1142' };
const within = (pts, x, y) => {
  let hit = false;
  for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
    const [ax, ay] = pts[i], [bx, by] = pts[j];
    if (ay > y !== by > y && x < (bx - ax) * (y - ay) / (by - ay) + ax) hit = !hit;
  }
  return hit;
};
const oval = (x, y, cx, cy, rx, ry) => Math.hypot((x - cx) / rx, (y - cy) / ry);
function shipArt(w, h, parts, ink) {
  return pixels(Array.from({ length: h }, (_, y) => Array.from({ length: w }, (_, x) => {
    let part = null;
    for (const p of parts) if (p[0](x, y)) part = p;
    if (!part) return '.';
    if (ink) return ink;
    return part[2] !== 'bare' && [[1, 0], [-1, 0], [0, 1], [0, -1]].some(([dx, dy]) => !part[0](x + dx, y + dy)) ? 'k' : part[1](x, y);
  }).join('')), ink ? { [ink]: '#150d36' } : SHIP_INK);
}
Object.assign(SHIP_INK, { w: '#e9e4fb', s: '#b9aee0', d: '#8073b8', e: '#40356f', l: '#f7a8cf', t: '#2f2466', m: '#1c1546', n: '#120a1c',
  5: '#c3b2d4', 6: '#9d83b0', 7: '#77608c', 8: '#2f1a44', 9: '#f3ddf2', 0: '#4a2f63', x: '#54799c', y: '#33527a', z: '#22395c', u: '#15253f', o: '#d9822e' });
const lit = (v, inks) => inks[v < -.72 ? 0 : v < -.05 ? 1 : v < .55 ? 2 : 3];
// Parked in the city: the same outline, smaller.
const parked = (parts, k) => shipArt(Math.ceil(SHIP_W / k), Math.ceil(SHIP_H / k), [[(x, y) => parts.some(p => p[0](x * k, y * k)), () => 'k']], 'x');
// The head-on ship: it flies toward you, the raccoon facing you behind the windshield.
const SHIP_W = 164, SHIP_H = 82, MID = 81.5;
const half = f => (x, y) => f(Math.abs(x - MID), y, x < MID); // both sides from one: distance to the middle
const inDome = half((d, y) => oval(d, y, 0, 27, 25, 26) < 1 && y < 42);
const ringed = (d, y, cx, cy, r) => Math.hypot(d - cx, y - cy);
const BACK = [
  [half((d, y) => within([[20, 40], [30, 40], [56, 5], [50, 3]], d, y)), half((d, y, left) => y < 9 ? 'B' : left ? (y < 20 ? 'l' : 'P') : (y < 20 ? 'P' : 'R'))],
  [half((d, y) => within([[18, 41], [80, 62], [81, 68], [74, 70], [18, 58]], d, y)), half((d, y, left) => d > 76 ? 'A' : y > 44 + d * .29 && y < 47 + d * .29 ? 'P' : y < 44 + d * .29 ? (left ? 'h' : 'w') : left ? 's' : 'd')],
  [half((d, y) => within([[0, 60], [5, 60], [3, 80], [0, 80]], d, y)), half((d, y, left) => y > 74 ? 'B' : left ? 'P' : 'R')],
  [inDome, (x, y) => Math.abs(x - MID) > 15 && y > 16 && Math.abs(x - MID) < 20 ? 't' : 'm', 'bare'],
];
const FRONT = [
  [half((d, y) => ringed(d, y, 42, 53, 13) < 13.2), half((d, y, left) => { const e = ringed(d, y, 42, 53); return e > 10 ? (y < 47 ? (left ? 'h' : 'w') : y < 57 ? 's' : 'd') : e > 8.4 ? 'P' : e > 6.6 ? 'e' : e > 4 ? 'b' : e > 2 ? 'B' : 'c'; })],
  [half((d, y) => (oval(d, y, 0, 49, 31, 17) < 1 && y > 36 || within([[22, 34], [27, 32], [31, 46], [24, 48]], d, y)) && !(inDome(MID + d, y) && y < 40 - d * .06)), half((d, y, left) => {
    if (inDome(MID + d, y - 2.6) || (d > 20 && inDome(MID + d - 3, y))) return left ? 'l' : 'P';
    if (oval(d, y, 17, 52, 7, 4.4) < 1) return oval(d, y, 17, 52, 7, 4.4) < .55 ? 'h' : 'A';
    if (d < 7 && y > 46 && y < 60) return y > 57 || d > 5.4 ? 'R' : y < 49 ? 'l' : 'P';
    if (y > 59 && d < 20 && d > 7) return Math.floor(d) % 3 ? 't' : 'd';
    return y < 44 ? 'h' : y < 51 ? (left ? 'w' : 's') : y < 58 ? 's' : 'd';
  })],
];
const SHIP_BACK = shipArt(SHIP_W, SHIP_H, BACK), SHIP = shipArt(SHIP_W, SHIP_H, FRONT), SHIP_SHADOW = parked([...BACK, ...FRONT], 1.9);
const SHIP_GLASS = shipArt(SHIP_W, SHIP_H, [[(x, y) => { const e = oval(x, y, MID, 27, 25, 26), l = x + y * .6; return inDome(x, y) && (e > .94 || (l > 104 && l < 108 && e < .88) || (l > 110 && l < 112 && e < .88)); }, (x, y) => oval(x, y, MID, 27, 25, 26) > .94 ? 'c' : 'G', 'bare']]);
const PILOTS = [FRONT_EYES, BLINK_EYES].map(eyes => pixels(FRONT_BROW.concat(eyes, FRONT_MUZZLE, BOMBER.front.slice(0, 8)), MP));
function ship(g, x, y, Z, t) {
  const roll = Math.sin(t * .9), at = x + 7 * Z * roll, top = y + 2 * Z * Math.sin(t * 1.4), beat = .8 + .2 * Math.sin(t * 23);
  for (const side of [-42, 42]) { g.glow(at + (MID + side) * Z, top + 53 * Z, 34 * Z, CYAN, .26 * beat); }
  g.glow(at + MID * Z, top + 48 * Z, 70 * Z, '#7a4cc2', .25);
  g.pixels(SHIP_BACK, at, top, Z);
  const pilot = PILOTS[(t + .4) % 2.6 < .16 ? 1 : 0];
  g.pixels(pilot, at + (MID - 17.5) * Z, top + 10 * Z + Math.sin(t * 2.2) * Z * .5, Z);
  g.pixels(SHIP_GLASS, at, top, Z);
  g.pixels(SHIP, at, top, Z);
  for (const side of [-42, 42]) g.circle(at + (MID + side + .5) * Z, top + 53.5 * Z, 3.4 * Z, '#eaffff', .5 * beat);
  for (const side of [-17, 17]) g.glow(at + (MID + side) * Z, top + 52 * Z, 13 * Z, '#fff4d8', .4);
}
// Head-on, stars open out from the middle, longer and brighter as they come close.
function rush(g, W, H, S, age) {
  const cx = W / 2, cy = H * .46, reach = Math.hypot(W, H) * .56;
  for (let i = 0; i < 105; i++) {
    const p = (hash(i, 31) + age * (.16 + .3 * hash(i, 32))) % 1, a = TAU * hash(i, 33), d = reach * p ** 2.2 + 12, back = d * (1 - .16 * p), c = Math.cos(a), s = Math.sin(a);
    g.line(cx + c * back, cy + s * back, cx + c * d, cy + s * d, hash(i, 34) > .75 ? BLUSH : hash(i, 34) > .6 ? CYAN : STAR, smoothstep(0, .25, p) * .85, 1.2 + 2.6 * p);
  }
}

// Asteroids: a lumpy outline, a lit upper left, and a few bowls with their own shade.
function rockArt(R, seed, bowls) {
  const rows = [], edge = a => R * (.9 + .09 * Math.sin(a * 3 + seed) + .05 * Math.sin(a * 7 + seed * 2));
  for (let y = -R; y <= R; y++) {
    let row = '';
    for (let x = -R; x <= R; x++) {
      const d = Math.hypot(x, y), rim = edge(Math.atan2(y, x));
      if (d > rim) { row += '.'; continue; }
      let c = d > rim - 1 ? 'k' : x + y < -R * .75 ? 'h' : x + y < R * .25 ? 'l' : x + y < R * .85 ? 'b' : 'd';
      for (const [bx, by, br] of bowls) {
        const e = Math.hypot(x - bx * R, y - by * R) / (br * R);
        if (e < 1 && c !== 'k') c = e > .72 ? (x - bx * R + y - by * R > 0 ? 'h' : 'd') : 'd';
      }
      row += c;
    }
    rows.push(row);
  }
  return pixels(rows, { h: '#a892d4', l: '#8570b4', b: '#685596', d: '#483a72', k: '#2a2050' });
}
const ROCK = rockArt(17, 1, [[-.35, -.3, .26], [.3, .1, .32], [-.2, .45, .2], [.35, -.5, .15], [-.62, .12, .13]]);

// The ship holds the middle of the window while space runs past it.
function voyage(g, W, H, t) {
  const S = clamp(Math.round(Math.min(H / 170, W / 230)), 2, 7), Z = clamp(Math.round(Math.min(W * .6 / SHIP_W, H * .6 / SHIP_H)), 2, 16), age = t - LAUNCH;
  g.glow(W * .2 - age * 9, H * .25, H * .55, '#7a4cc2', .2);
  g.glow(W * .85 - age * 14, H * .8, H * .6, PINK, .1);
  rush(g, W, H, S, age);
  // It comes from far ahead while the petal slides away, then holds the middle.
  const near = lerp(.12, 1, smoothstep(.1, 1.9, age)), y = H / 2 + S * noise(age * 3, 5);
  g.save(); g.translate(W / 2, y); g.scale(near); ship(g, -SHIP_W / 2 * Z, -SHIP_H / 2 * Z, Z, t); g.restore();
}

// An asteroid tumbles in from ahead, fills the window, and leaves behind it another place.
function asteroid(g, W, H, t) {
  if (t <= ROCK_IN || t >= ROCK_OUT) return;
  const enter = smoothstep(ROCK_IN, ROCK_COVER, t), exit = smoothstep(ROCK_LEAVES, ROCK_OUT, t);
  const peak = Math.hypot(W, H) / 2 / 12, size = peak * (lerp(.035, 1, enter ** 2.4) + .1 * exit);
  const x = lerp(W * 1.02, W / 2, enter) - (W / 2 + 20 * peak) * exit, y = lerp(H * .1, H / 2, enter) + H * .25 * exit;
  g.save();
  g.translate(x, y);
  g.rotate(-.9 + .9 * enter - .45 * exit);
  g.pixels(ROCK, -ROCK.w * size / 2, -ROCK.h * size / 2, size);
  g.restore();
}

// ----------------------------------------------------------------- planet --
// The globe's surface is a map of color patches by longitude, one strip per row. Each frame
// only turns the map, so patches glide across instead of stepping from drawing to drawing.
const R = 21, RING = 40, LEAN = .2;
const BANDS = ['#8a55c8', '#a86ad8', '#7a4cc2', '#c76fd0', '#9b5fd6', '#6a3fae', '#8a55c8'];
const STRIPS = Array.from({ length: 2 * R + 1 }, (_, i) => {
  const y = i - R, band = clamp(Math.floor((y / R + 1) * 3.5), 0, 6), patches = [], N = 120;
  const ink = k => {
    const a = k / N * TAU, storm = Math.hypot(Math.sin((a - 1.2) / 2) * 2 / .5, (y / R - .36) / .17);
    if (storm < 1) return storm < .55 ? '#ffd1ea' : '#ff8cc6';
    const v = fbm(Math.cos(a) * 1.5 + 7, Math.sin(a) * 1.5, y * .17, 3);
    return v > .13 ? shade(BANDS[band], .24) : v < -.15 ? shade(BANDS[band], -.24) : null;
  };
  for (let k = 0, from = 0; k < N; k++) if (k === N - 1 || ink(k + 1) !== ink(from)) { if (ink(from)) patches.push({ at: (from + k + 1) / 2 / N * TAU, half: (k + 1 - from) / 2 / N * TAU, ink: ink(from) }); from = k + 1; }
  return { y, half: Math.floor(Math.sqrt(R * R - y * y) + .3) + .5, base: BANDS[band], patches, pace: 1 + .18 * Math.sin(band * 2.1) };
});
const onRing = (x, y) => Math.hypot(x / RING, (y + x * LEAN) / 11);
const shadowArt = (() => {
  const rows = [];
  for (let y = -R; y <= R; y++) {
    let row = '';
    for (let x = -R; x <= R; x++) {
      const e = onRing(x, y - 3), lit = (-x - y) / (R * 1.5);
      const level = (lit > .45 ? -1 : lit > -.12 ? 0 : lit > -.45 ? 1 : lit > -.72 ? 2 : 3) + (e > .7 && e < 1 && y + x * LEAN > 2 ? 1 : 0);
      row += Math.abs(x) > STRIPS[y + R].half ? '.' : '-.abcc'[level + 1];
    }
    rows.push(row);
  }
  return pixels(rows, { '-': '#ffffff24', a: '#0c082059', b: '#0c08208c', c: '#0c0820b8' });
})();
const ringArt = front => {
  const rows = [];
  for (let y = -19; y <= 19; y++) {
    let row = '';
    for (let x = -RING; x <= RING; x++) {
      const e = onRing(x, y);
      row += e > 1 || e < .68 || (y + x * LEAN >= 0) !== front ? '.' : e > .92 ? 's' : e > .8 ? 'r' : 'q';
    }
    rows.push(row);
  }
  return pixels(rows, { r: '#dcbcfa', s: '#9a74d0', q: '#f08cc4' });
};
const RING_BACK = ringArt(false), RING_FRONT = ringArt(true);
const ICE = Array.from({ length: 54 }, (_, i) => ({ k: .7 + .27 * hash(i, 61), at: TAU * hash(i, 62), ink: hash(i, 63) > .5 ? '#ffffff' : PINK }));
const MOONLET = pixels(['.ww.', 'wwws', 'wwss', '.ss.'], { w: '#e8ebfa', s: '#a8aec8' });
function planet(g, cx, cy, S, t) {
  const y = cy + 3 * Math.sin(t * .22), turn = t * TAU / 46;
  const m = t * .16 + 2.4, mx = Math.cos(m) * 48 * S, my = Math.sin(m) * 12 * S - mx * LEAN;
  const half = front => {
    g.pixels(front ? RING_FRONT : RING_BACK, cx - (RING + .5) * S, y - 19.5 * S, S);
    for (const i of ICE) { // ice carried around by the ring, the inner lanes faster
      const a = i.at + t * .2 / i.k, s = Math.sin(a);
      if (s >= 0 === front) { const x = Math.cos(a) * i.k * RING; g.rect(cx + x * S, y + (s * i.k * 11 - x * LEAN) * S, S * 1.4, S * .6, i.ink, .75); }
    }
    if (Math.sin(m) >= 0 === front) g.pixels(MOONLET, cx + mx - 2 * S, y + my - 2 * S, S);
  };
  g.glow(cx, y, R * S * 3, '#9b5fd6', .22);
  half(false);
  for (const s of STRIPS) {
    const top = y + (s.y - .5) * S;
    g.rect(cx - s.half * S, top, s.half * 2 * S, S + .5, s.base);
    for (const p of s.patches) {
      const a = ((p.at + turn * s.pace) % TAU + TAU) % TAU - Math.PI, from = Math.max(-Math.PI / 2, a - p.half), to = Math.min(Math.PI / 2, a + p.half);
      if (to > from) { const x = Math.sin(from) * s.half; g.rect(cx + x * S, top, (Math.sin(to) * s.half - x) * S, S + .5, p.ink); }
    }
  }
  g.pixels(shadowArt, cx - (R + .5) * S, y - (R + .5) * S, S);
  half(true);
}

// ------------------------------------------------------------- space city --
// Three rows of towers with haze between them, each row darker and sharper than the one behind;
// the planet lights their left sides. Landmarks: a slim beacon tower, a garden
// under glass, and the ship's landing pad.
const ROW = [
  { body: '#3b2975', lit: '#4a3689', dark: '#332366', rim: '#54409a', floor: '#6a55b0' },
  { body: '#271a59', lit: '#3a2a7c', dark: '#1e1348', rim: '#5845a6', floor: '#6c5ab8' },
  { body: '#170f3b', lit: '#2c2067', dark: '#0f0929', rim: '#7460cc', floor: '#54449a' },
];
const BLOSSOM = pixels(['...hpp....', '.hppppph..', 'hpppphppp.', 'pppprppppr', '.prppprpr.', '...pkkr...', '....kk....', '....kk....', '...kkk....'], { h: '#ffd1ea', p: '#ff8cc6', r: '#d1558f', k: '#3a2048' });
let city = null;
function buildCity(W, H) {
  const S = clamp(Math.round(Math.min(H / 170, W / 230)), 2, 7), snap = v => Math.round(v / S) * S;
  const c = { W, H, S, rows: [[], [], []], lights: [], tubes: [], beacons: [], stars: [], x: snap(Math.min(W * .875, W - 21 * S)), y: snap(H * .86) };
  c.ledge = Math.min(snap(W * .74), c.x - 24 * S);
  for (let i = 0; i < 80; i++) c.stars.push({ x: hash(i, 21) * W, y: hash(i, 22) ** 1.2 * H * .66, size: hash(i, 23) > .85 ? 4 : hash(i, 23) > .4 ? 3 : 2, phase: TAU * hash(i, 24), speed: .3 + .7 * hash(i, 25) });
  const put = (row, x, y, w, h, ink) => c.rows[row].push([x, y, w, h, ink]);
  // One block: lit on the left, dark on the right, a bright roofline.
  const block = (row, x, y, w, h) => {
    const k = ROW[row], side = Math.max(S, Math.round(w / S * .2) * S);
    put(row, x, y, w, h, k.body); put(row, x, y, w, S, k.rim);
    if (row) put(row, x, y + S, side, h - S, k.lit); // the far row is too hazy for sides
    if (row === 2) put(row, x + w - side, y + S, side, h - S, k.dark);
  };
  const tower = (row, x, top, n, kind, id) => {
    const w = n * S, mid = x + Math.floor(n / 2) * S, k = ROW[row], seed = id * 17 + row;
    block(row, x, top, w, H - top);
    if (kind === 1) for (let j = 1, a = n - 4; a > 1 && j < 5; j++, a -= 4) block(row, mid - Math.floor(a / 2) * S, top - 4 * j * S, a * S, 4 * S); // stepped crown
    if (kind === 2) for (let j = 1, r = n / 2; j < r; j++) { const a = Math.round(Math.sqrt(r * r - j * j)); put(row, mid - a * S, top - j * S, 2 * a * S, S, j > r * .6 ? k.rim : k.lit); } // dome
    if (kind === 3) for (let j = 1; j < n * .7; j++) put(row, x, top - j * S, w - Math.floor(j * 1.4) * S, S, j % 4 ? k.lit : k.rim); // slanted roof
    if (kind === 4) for (const at of [3, 9]) { put(row, x - 4 * S, top + at * S, w + 8 * S, 2 * S, k.lit); put(row, x - 4 * S, top + (at + 2) * S, w + 8 * S, S, k.dark); if (row === 2) c.tubes.push([x - 3 * S, top + (at + 2) * S, w + 6 * S, S, at === 3 ? CYAN : PINK, seed + at]); } // ring decks
    if (hash(seed, 1) > .45) { const up = (5 + Math.floor(7 * hash(seed, 2))) * S, from = top - (kind === 1 ? 4 * Math.min(4, Math.floor((n - 3) / 4)) : kind === 2 ? Math.floor(n / 2) - 1 : 0) * S; if (kind !== 3) { put(row, mid, from - up, S, up, k.rim); if (row) c.beacons.push({ x: mid, y: from - up - S, i: seed }); } }
    for (let y = top + 3 * S, f = 0; y < H - S && f < [2, 6, 11][row]; y += 3 * S, f++) { // floors: dim strips, a few warm windows
      const a = 2 + Math.floor((n - 4) * .5 * hash(seed, f, 3)), len = Math.max(1, Math.floor((n - 2 - a) * hash(seed, f, 4)));
      if (hash(seed, f, 5) < .62) put(row, x + a * S, y, len * S, S, k.floor);
      if (row && hash(seed, f, 6) < (row === 2 ? .6 : .3)) c.lights.push({ row, x: x + (2 + Math.floor((n - 4) * hash(seed, f, 7))) * S, y, ink: [AMBER, AMBER, PINK, CYAN, BLUSH][Math.floor(5 * hash(seed, f, 8))], phase: TAU * hash(seed, f, 9), speed: .1 + .2 * hash(seed, f, 10) });
    }
  };
  const cols = W / S;
  for (let x = -2, i = 0; x < cols; i++) { const n = 5 + Math.floor(9 * hash(i, 61)), u = Math.abs(2 * x / cols - 1); tower(0, x * S, snap(H * (.74 - .08 * u - .1 * hash(i, 62))), n, Math.floor(5 * hash(i, 63)), i); x += n + Math.floor(3 * hash(i, 64)); }
  for (let x = -4, i = 0; x < cols; i++) { const n = 8 + Math.floor(9 * hash(i, 66)), u = Math.abs(2 * x / cols - 1); tower(1, x * S, snap(H * (.82 - .15 * u * u - .09 * hash(i, 67))), n, Math.floor(5 * hash(i, 68)), i); x += n + 1 + Math.floor(5 * hash(i, 69)); }
  // The near row is composed by hand: left edge, width in pixels of art, height, and shape.
  [[-.01, 15, .55, 3], [.055, 12, .66, 2], [.112, 9, .6, 4], [.155, 14, .74, 3], [.222, 12, .82, 2], [.285, 11, .78, 1], [.34, 9, .83, 2], [.375, 9, .87, 0], [.592, 11, .84, 3], [.65, 12, .81, 1], [.79, 15, .63, 2], [.86, 11, .6, 4], [.93, 20, .62, 1]].forEach(([u, top, h, kind], i) => tower(2, snap(u * W), snap(h * H), top, kind, i + 40));
  c.garden = { x: snap(.5 * W), y: snap(.8 * H) };
  c.spire = { x: snap(.695 * W), y: snap(.625 * H) };
  c.pad = { x: snap(.638 * W), y: snap(.67 * H) };
  return c;
}
// The beacon tower: a short mast with one slow light, and two ring decks.
function spire(g, c, t) {
  const { S, H, spire: { x, y } } = c;
  g.rect(x, y - 9 * S, S, 9 * S, '#5845a6');
  g.rect(x, y - 10 * S, S, S, PINK, .3 + .7 * (.5 + .5 * Math.sin(t * 1.1)) ** 3);
  for (let k = 0; k < 4; k++) { const half = 1 + k, top = y + k * 6 * S; g.rect(x - half * S, top, 2 * half * S, k < 3 ? 6 * S : H - top, '#21164f'); g.rect(x - half * S, top, S, k < 3 ? 6 * S : H - top, '#5845a6'); }
  for (const [at, w, ink] of [[4, 5, CYAN], [14, 7, PINK]]) { g.rect(x - w * S, y + at * S, 2 * w * S, S, '#8a76de'); g.rect(x - (w - 1) * S, y + (at + 1) * S, 2 * (w - 1) * S, S, ink, .65 + .2 * Math.sin(t * .9 + w)); }
}
function garden(g, c, t) {
  const { S, garden: { x, y } } = c, R = 21;
  g.glow(x, y - 7 * S, 30 * S, PINK, .17 + .03 * Math.sin(t * .6));
  path().arc(x, y, R * S, Math.PI, TAU).close().fill('#8fb8ff', .13);
  [[-15, 0], [-5, 1], [5, 0]].forEach(([dx, dy], i) => g.pixels(BLOSSOM, x + dx * S, y + (dy - 9) * S, S, .95, i === 1));
  for (let i = 0; i < 5; i++) { const p = (t * .09 + hash(i, 87)) % 1; g.rect(x + (-12 + 24 * hash(i, 88) + 2 * Math.sin(t + i)) * S, y - (9 - 9 * p) * S, S * .8, S * .6, BLUSH, .8 * Math.sin(Math.PI * p)); }
  path().arc(x, y, R * S, Math.PI, TAU).stroke('#a8d4ff', .5, S * .6);
  path().arc(x, y, (R - 3) * S, Math.PI * 1.15, Math.PI * 1.4).stroke('#ffffff', .35, S * .6);
  // The terrace under it: a wide block with a neon lip and a few lit floors.
  const left = x - (R + 2) * S, wide = (2 * R + 4) * S;
  g.rect(left, y, wide, c.H - y, '#1a1140'); g.rect(left, y, 4 * S, c.H - y, '#2c2067'); g.rect(left + wide - 4 * S, y, 4 * S, c.H - y, '#110a2c');
  g.rect(left - S, y, wide + 2 * S, 2 * S, '#7460cc'); g.rect(left, y + 2 * S, wide, S, PINK, .6 + .15 * Math.sin(t * .8));
  for (let f = 0; f < 7; f++) {
    const top = y + (6 + 4 * f) * S, from = 6 + Math.floor(10 * hash(f, 89)), n = 2 + Math.floor(3 * hash(f, 90));
    g.rect(left + from * S, top, (30 - from + 6 * hash(f, 92)) * S, S, '#54449a', .8);
    for (let k = 0; k < n; k++) g.rect(left + (from + 2 + k * 7) * S, top, 2 * S, S, [AMBER, BLUSH, CYAN][(f + k) % 3], .35 + .45 * (.5 + .5 * Math.sin(t * .25 + f * 2 + k * 3)));
  }
}
// A star falls now and then; the lanes never line up.
function meteors(g, W, H, t) {
  for (let i = 0; i < 7; i++) {
    const near = i % 3 === 0, every = 5 + 4 * hash(i, 51), age = t + every * hash(i, 52), k = Math.floor(age / every), p = (age - k * every) / (near ? 1.1 : 1.6);
    if (p >= 1) continue;
    const run = (near ? .42 : .24) * W * p, x = W * (.25 + .9 * hash(i, k, 53)) - run, y = H * (-.04 + .3 * hash(i, k, 54)) + run * .5;
    const len = (near ? .13 : .07) * W * smoothstep(0, .3, p), fade = Math.sin(Math.PI * p) * (near ? 1 : .6);
    for (let j = 0; j < 5; j++) g.line(x + len * j / 5, y - len * j / 10, x + len * (j + 1) / 5, y - len * (j + 1) / 10, j < 1 ? '#ffffff' : BLUSH, fade * (1 - j / 5) ** 1.5, (near ? 3 : 2) * (1 - j / 7));
    if (near) g.glow(x, y, 16, BLUSH, .5 * fade);
  }
}

// It watches the horizon. Every 16 s it turns around, holds its rose up to you, and turns back.
const LOOK_EVERY = 16, LOOK_AT = 8.5, TURN_STEP = .38, SHOW = 3.6;
function resident(g, c, t) {
  const { S, x } = c, y = c.y + 1 + Math.sin(t * 1.6), age = t % LOOK_EVERY - LOOK_AT, back = 4 * TURN_STEP + SHOW - age;
  const put = pose => { const art = MAPACHE[pose]; g.pixels(art, x - 18 * S, y - art.h * S, S); };
  const bloom = (ax, ay) => g.pixels(ROSE[Math.floor(t * 2.4) % 2], x + (ax - 4) * S, y + (ay - 9) * S, S);
  if (age < 0 || back < 0) return put(Math.sin(t * 1.2 + .45 * Math.sin(t * .47)) > .4 ? 'backTail' : 'back');
  const edge = Math.min(age, back);
  if (edge < TURN_STEP) { put('side'); return bloom(0, -6); }
  if (edge < 2 * TURN_STEP) { bloom(-11, -12); return put('threeQuarter'); }
  // The rose leans out from the paw, toward you, swaying a little while it is held up.
  const held = smoothstep(2 * TURN_STEP + .2, 2 * TURN_STEP + .9, edge), lean = held * (-.75 + .09 * Math.sin(age * 2.6));
  const bx = x - 12 * S + Math.sin(lean) * 6 * S, by = y - 13 * S - Math.cos(lean) * 6 * S;
  g.glow(bx, by, 14 * S, '#ff007c', .24 * held);
  g.save(); g.translate(x - 12 * S, y - 13 * S); g.rotate(lean); g.pixels(ROSE[Math.floor(t * 2.4) % 2], -4 * S, -9 * S, S); g.restore();
  put(age > 2.6 && age < 2.77 ? 'frontBlink' : 'front');
  for (let i = 0; i < 4; i++) { // glints around the flower
    const p = (t * .8 + i / 4) % 1, a = i * 1.1 + 1.4;
    g.rect(bx + Math.cos(a) * (5 + 4 * p) * S, by - Math.sin(a) * (5 + 4 * p) * S, S * .8, S * .8, '#ffd6f6', held * Math.sin(Math.PI * p));
  }
}

function spaceCity(g, W, H, t) {
  if (!city || city.W !== W || city.H !== H) city = buildCity(W, H);
  const c = city, { S } = c, P = Math.max(2, S - 1);
  for (const s of c.stars) g.rect(s.x, s.y, s.size, s.size, STAR, .3 + .6 * (.5 + .5 * Math.sin(s.phase + t * s.speed)));
  meteors(g, W, H, t);
  planet(g, Math.max(W * .14, 42 * P), Math.max(H * .21, 36 + 24 * P), P, t);
  g.gradient(0, H * .36, W, H * .5, 180, '#ff6fb500', PINK, .26);
  const row = k => {
    for (const [x, y, w, h, ink] of c.rows[k]) g.rect(x, y, w, h, ink);
    for (const l of c.lights) if (l.row === k) g.rect(l.x, l.y, S, S, l.ink, .2 + .7 * smoothstep(-.35, .35, Math.sin(l.phase + t * l.speed)));
  };
  const haze = (from, ink, a) => g.gradient(0, H * from, W, H * (1 - from), 180, ink + '00', ink, a);
  row(0);
  haze(.5, '#8a3f9e', .34);
  spire(g, c, t);
  // The ship that brought it, parked far off: only a shadow on its landing pad.
  const r = Math.max(1, Math.floor(S * .34)), { x: px, y: py } = c.pad;
  g.pixels(SHIP_SHADOW, px - SHIP_SHADOW.w / 2 * r, py - SHIP_SHADOW.h * r, r);
  g.rect(px - 8 * S, py, 16 * S, 2 * S, '#1e1348'); g.rect(px - 3 * S, py, 6 * S, H - py, '#1e1348');
  row(1);
  haze(.62, '#6a3596', .3);
  garden(g, c, t);
  row(2);
  for (const [x, y, w, h, ink, i] of c.tubes) g.rect(x, y, w, h, ink, .75 + .15 * Math.sin(t * .8 + i));
  for (const b of c.beacons) g.rect(b.x, b.y, S, S, b.i % 2 ? PINK : CYAN, .25 + .7 * (.5 + .5 * Math.sin(t * 1.1 + b.i * 2)) ** 3);
  for (let i = 0; i < 14; i++) { // traffic in two lanes, one each way
    const dir = i % 2 ? 1 : -1, span = W + 80, at = (hash(i, 41) * span + t * (26 + 16 * hash(i, 42))) % span, x = dir > 0 ? at - 40 : W + 40 - at, y = H * (dir > 0 ? .665 : .625) + 4 * S * hash(i, 43) + 2 * Math.sin(t * .7 + i);
    g.rect(x, y, S * 1.6, S * .6, dir > 0 ? AMBER : CYAN, .85); g.rect(x - dir * S * 3, y, S * 3, S * .4, dir > 0 ? AMBER : CYAN, .25);
  }
  g.glow(c.x, c.y - 22 * S, 50 * S, '#7a4cc2', .24);
  g.rect(c.ledge, c.y, W - c.ledge, H - c.y, '#120b2c');
  g.rect(c.ledge - S, c.y, W - c.ledge + S, 2 * S, '#4a3290');
  g.rect(c.ledge - S, c.y + 2 * S, W - c.ledge + S, S, CYAN, .5 + .1 * Math.sin(t * .9));
  resident(g, c, t);
}

// ------------------------------------------------------------------ story --
SCENES['mapache-voyager'] = {
  draw(g, now) {
    first ??= now;
    const t = now - first, W = g.width, H = g.height;
    if (t < LAUNCH) tokyo(g, W, H, t); else if (t < ARRIVE) voyage(g, W, H, t); else spaceCity(g, W, H, t - ARRIVE);
    drawPetalWipe(g, W, H, t);
    asteroid(g, W, H, t);
  },
};
