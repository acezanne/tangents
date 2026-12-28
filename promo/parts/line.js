// The neon line: the wordmark, the wave and the screenshot frame's edge are all drawn with it.
// Strokes, inks and widths are the app's (apps/tangents/src/ui/wordmark.rs; site/site.js draws the
// same word). A change there is copied here by hand.
const Line = (() => {
  const STROKES = [[[34,108],[15,116],[2,134],[8,156],[28,168],[70,169],[102,160],[140,151],[180,142],[222,134]],[[146,4],[133,55],[118,110],[104,165],[101,205],[105,246]],[[354,83],[332,84],[298,110],[262,154],[232,200],[228,218],[244,220],[274,188],[310,132],[334,90],[326,120],[316,170],[310,200],[316,216],[332,208],[362,175],[400,126],[426,102],[420,126],[408,166],[398,196],[410,198],[440,162],[475,124],[500,105],[496,132],[490,166],[492,188],[508,182],[540,154],[575,125],[607,102],[585,110],[562,138],[554,162],[566,172],[588,160],[608,134],[606,170],[592,235],[565,300],[536,350],[516,382],[510,386],[518,370],[538,320],[570,260],[605,215],[640,180],[665,150],[688,118],[694,110],[686,120],[670,150],[656,180],[655,196],[670,188],[710,158],[745,134],[760,126],[756,146],[750,175],[746,196],[760,188],[790,162],[820,142],[828,150],[830,190],[832,232],[842,228],[870,195],[900,155],[904,120],[902,92],[910,68],[932,53],[954,62],[962,90],[961,118],[970,126],[1000,122],[1040,115],[1075,100],[1102,75],[1115,55],[1120,42],[1110,36],[1103,46],[1112,62],[1140,90],[1175,132],[1205,165],[1220,192],[1215,206],[1180,211],[1140,203],[1108,188],[1086,165],[1082,145],[1095,128],[1112,120]],[[992,7],[982,50],[970,110],[960,160],[956,186]]];
  const HANDLES = [[0, 0], [2, 5], [2, 43], [2, 59], [3, 0], [2, 92], [2, STROKES[2].length - 1]];
  const INKS = [[0x7f, 0xe3, 0xff], [0x7f, 0x9b, 0xff], [0xa7, 0x7b, 0xff], [0xc9, 0xa2, 0xff], [0xff, 0x8f, 0xd8]];
  // Where the colours start (light blue at the t) and how much of their cycle the word spans.
  const INK_AT = 0.02, SPAN = 0.7;
  const mix = (a, b, t) => a + (b - a) * t;
  const len = (a, b) => Math.hypot(b[0] - a[0], b[1] - a[1]);
  const rgba = (c, a) => `rgba(${c.map(Math.round)},${a})`;
  const white = (c, t) => c.map((v) => mix(v, 255, t));
  const ink = (x) => {
    x = (((x % 1) + 1) % 1) * INKS.length;
    const i = Math.floor(x), f = x - i, t = f * f * (3 - 2 * f), b = INKS[(i + 1) % INKS.length];
    return INKS[i].map((v, k) => mix(v, b[k], t));
  };
  // A smooth line through points (Catmull-Rom), as many short pieces.
  const smooth = (s, steps = 10) => {
    const at = (i) => s[Math.min(Math.max(i, 0), s.length - 1)], out = [s[0]];
    for (let i = 0; i + 1 < s.length; i++) {
      const [a, b, c, d] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
      const p = [b, [b[0] + (c[0] - a[0]) / 6, b[1] + (c[1] - a[1]) / 6], [c[0] - (d[0] - b[0]) / 6, c[1] - (d[1] - b[1]) / 6], c];
      for (let k = 1; k <= steps; k++) {
        const t = k / steps, u = 1 - t, w = [u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t];
        out.push([0, 1].map((n) => w.reduce((v, q, j) => v + q * p[j][n], 0)));
      }
    }
    return out;
  };
  // A 2d context for a canvas `w` by `h`, sharp at the screen's scale.
  const context = (canvas, w, h) => {
    const r = window.devicePixelRatio || 1;
    canvas.width = w * r; canvas.height = h * r; canvas.style.width = w + 'px'; canvas.style.height = h + 'px';
    const g = canvas.getContext('2d'); g.scale(r, r); return g;
  };
  // The tube along `pts`: a thin bright core in faint halos. `colour(t)`, t from 0 to 1 along it.
  const tube = (g, pts, { colour, scale = 1, alpha = 1 }) => {
    g.lineCap = 'butt'; g.lineJoin = 'round';
    for (let i = 0; i + 1 < pts.length; i += 6) {
      const j = Math.min(i + 6, pts.length - 1), c = colour((i + j) / 2 / (pts.length - 1));
      const run = (to) => { g.beginPath(); pts.slice(i, to + 1).forEach((p) => g.lineTo(p[0], p[1])); };
      run(j);
      for (const [w, a] of [[11, 0.04], [6, 0.08], [3.2, 0.2]]) { g.lineWidth = w * scale; g.strokeStyle = rgba(c, a * alpha); g.stroke(); }
      if (alpha === 1) run(Math.min(j + 1, pts.length - 1));
      g.lineWidth = 1.6 * scale; g.strokeStyle = rgba(white(c, 0.35), alpha); g.stroke();
    }
  };
  const disc = (g, p, r, style) => { g.beginPath(); g.arc(p[0], p[1], r, 0, 7); g.fillStyle = style; g.fill(); };
  const ring = (g, p, r, w, style) => { g.beginPath(); g.arc(p[0], p[1], r, 0, 7); g.lineWidth = w; g.strokeStyle = style; g.stroke(); };

  // The word, its left end at `x`, its top at `y`, `k` times the size it was traced at.
  // `glow` draws the light behind it, `draw` the line itself with its rings.
  const wordmark = ({ x, y, k, scale = 1 }) => {
    const to = (p) => [x + k * p[0], y + k * p[1]];
    const line = STROKES.map((s) => smooth(s).map(to));
    const sizes = line.map((s) => s.slice(1).reduce((n, p, i) => n + len(s[i], p), 0)), total = sizes.reduce((a, b) => a + b);
    const starts = sizes.map((_, i) => sizes.slice(0, i).reduce((a, b) => a + b, 0));
    const colour = (i) => (t) => ink(INK_AT + SPAN * (starts[i] + t * sizes[i]) / total);
    return {
      glow(g, layers) {
        const { width: w, height: h } = g.canvas, scale = g.getTransform().a;
        for (const { width, blur, alpha, tint = 0 } of layers) {
          // The whole word in one piece first, then blurred: where strokes cross there is no more light.
          const whole = new OffscreenCanvas(w, h), o = whole.getContext('2d');
          o.scale(scale, scale); o.lineCap = o.lineJoin = 'round'; o.lineWidth = width;
          line.forEach((s, i) => {
            // One gradient a stroke, left to right: the line runs that way, near enough for a light.
            const xs = s.map((p) => p[0]), a = Math.min(...xs), b = Math.max(...xs), f = o.createLinearGradient(a, 0, b, 0);
            for (let n = 0; n <= 8; n++) f.addColorStop(n / 8, rgba(colour(i)(n / 8).map((v, c) => mix(v, [186, 172, 222][c], tint)), 1));
            o.strokeStyle = f; o.beginPath(); s.forEach((p) => o.lineTo(p[0], p[1])); o.stroke();
          });
          g.save(); g.setTransform(1, 0, 0, 1, 0, 0); g.filter = `blur(${blur * scale}px)`; g.globalAlpha = alpha; g.drawImage(whole, 0, 0); g.restore();
        }
      },
      draw(g) {
        line.forEach((s, i) => {
          tube(g, s, { colour: colour(i), scale });
          for (const t of [0, 1]) {
            const c = colour(i)(t), p = s[t * (s.length - 1)];
            disc(g, p, 4.6 * scale, rgba(c, 0.06)); disc(g, p, 3.2 * scale, rgba(c, 0.1)); disc(g, p, 1.6 * scale, rgba(white(c, 0.6), 1));
          }
        });
        for (const [s, i] of HANDLES) ring(g, to(STROKES[s][i]), 3.3 * scale, 1.1 * scale, 'rgba(242,240,255,.66)');
      },
    };
  };

  // The wave line across a picture `w` wide, about the height `y`, as on the welcome screen: level,
  // with a slow swell, falling away at both edges. `swell` is how far it moves.
  const swellAt = (u) => 0.42 - 0.3 * Math.cos(u * 11.5 - 0.6) * (0.4 + u) + 2 * (Math.exp(-u / 0.03) + Math.exp((u - 1) / 0.03));
  const wave = (g, { w, y, swell, scale = 1, alpha = 1, colour = () => [150, 140, 190] }) =>
    tube(g, Array.from({ length: 301 }, (_, i) => [w * i / 300, y + swell * swellAt(i / 300)]), { colour, scale, alpha });

  return { ink, rgba, white, smooth, context, tube, disc, ring, wordmark, wave };
})();
