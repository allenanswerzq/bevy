// HTML5 Canvas 2D runtime for bee_js.
//
// Evaluated after BevyDOM.js. Hooks HTMLCanvasElement.prototype.getContext("2d")
// and installs CanvasRenderingContext2D, Path2D, DOMMatrix, ImageData,
// CanvasGradient, CanvasPattern, OffscreenCanvas, ResizeObserver, and a minimal
// Intl.NumberFormat fallback. Drawing commands batch into globalThis.__bevy for
// native vello_cpu rasterization in bee_render; pixel readback and path hit
// tests flush on demand through the lazy local engine.

(() => {
  const host = globalThis.__bevy;
  if (!host || typeof host.canvasAlloc !== "function") return;

  // ---- Command queue -------------------------------------------------------

  const pendingOps = [];
  let lastTargetId = 0;

  function pushOp(canvasId, op) {
    if (canvasId !== lastTargetId) {
      pendingOps.push({ Target: canvasId });
      lastTargetId = canvasId;
    }
    pendingOps.push(op);
  }

  function flushOps() {
    if (pendingOps.length === 0) return;
    host.canvasOps(JSON.stringify(pendingOps));
    pendingOps.length = 0;
  }

  // ---- Color, length & font parsing ----------------------------------------

  const COLOR_CACHE_LIMIT = 2048;
  const colorCache = new Map();

  function parseColor(input) {
    if (typeof input !== "string") return null;
    const key = input.trim();
    if (!key) return null;
    const cached = colorCache.get(key);
    if (cached !== undefined) return cached;
    const parsed = host.canvasParseColor(key);
    const value = Array.isArray(parsed) && parsed.length === 4 ? parsed : null;
    if (colorCache.size >= COLOR_CACHE_LIMIT) colorCache.clear();
    colorCache.set(key, value);
    return value;
  }

  const clampByte = (v) => Math.max(0, Math.min(255, Math.round(v * 255)));
  const toHexByte = (v) => clampByte(v).toString(16).padStart(2, "0");

  function formatColor(rgba) {
    const aByte = clampByte(rgba[3]);
    if (aByte === 255) {
      return "#" + toHexByte(rgba[0]) + toHexByte(rgba[1]) + toHexByte(rgba[2]);
    }
    const alpha = Number(Math.max(0, Math.min(1, rgba[3])).toFixed(6));
    return `rgba(${clampByte(rgba[0])}, ${clampByte(rgba[1])}, ${clampByte(rgba[2])}, ${alpha})`;
  }

  const NUM_RE = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)(px|pt|pc|em|rem|in|cm|mm)$/;
  const ANGLE_RE = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)(deg|rad|grad|turn)$/;

  function parseCssLength(raw, fontSizePx) {
    if (typeof raw === "number") return Number.isFinite(raw) ? raw : null;
    if (typeof raw !== "string") return null;
    const s = raw.trim().toLowerCase();
    if (s === "0") return 0;
    const m = NUM_RE.exec(s);
    if (!m) return null;
    const val = Number(m[1]);
    if (!Number.isFinite(val)) return null;
    switch (m[2]) {
      case "px": return val;
      case "pt": return val * (96 / 72);
      case "pc": return val * 16;
      case "em": return val * (fontSizePx || 16);
      case "rem": return val * 16;
      case "in": return val * 96;
      case "cm": return val * (96 / 2.54);
      case "mm": return val * (96 / 25.4);
      default: return null;
    }
  }

  function parseAngleDeg(raw) {
    const s = String(raw).trim().toLowerCase();
    if (s === "0") return 0;
    const m = ANGLE_RE.exec(s);
    if (!m) return null;
    const val = Number(m[1]);
    if (!Number.isFinite(val)) return null;
    switch (m[2]) {
      case "deg": return val;
      case "rad": return val * (180 / Math.PI);
      case "grad": return val * 0.9;
      case "turn": return val * 360;
      default: return null;
    }
  }

  function parsePercentOrNumber(raw) {
    const s = String(raw).trim();
    if (s.endsWith("%")) {
      const n = Number(s.slice(0, -1));
      return Number.isFinite(n) ? n / 100 : null;
    }
    const n = Number(s);
    return Number.isFinite(n) ? n : null;
  }

  const FONT_SIZES = new Map([
    ["xx-small", 9],
    ["x-small", 10],
    ["small", 13],
    ["medium", 16],
    ["large", 18],
    ["x-large", 24],
    ["xx-large", 32],
    ["xxx-large", 48],
  ]);
  const FONT_PREFIX_KEYWORDS = new Set([
    "normal", "small-caps", "none", "italic", "oblique", "bold", "bolder", "lighter",
    "ultra-condensed", "extra-condensed", "condensed", "semi-condensed",
    "semi-expanded", "expanded", "extra-expanded", "ultra-expanded",
  ]);

  function parseFontSizePx(token) {
    const sizePart = token.split("/")[0].trim().toLowerCase();
    if (FONT_SIZES.has(sizePart)) return FONT_SIZES.get(sizePart);
    if (sizePart.endsWith("%")) {
      const n = Number(sizePart.slice(0, -1));
      return Number.isFinite(n) && n >= 0 ? n * 0.16 : null;
    }
    const px = parseCssLength(sizePart, 16);
    return px !== null && px >= 0 ? px : null;
  }

  function parseFontShorthand(input) {
    if (typeof input !== "string") return null;
    const trimmed = input.trim();
    if (!trimmed) return null;

    const tokens = [];
    for (let i = 0; i < trimmed.length; ) {
      while (i < trimmed.length && /\s/.test(trimmed[i])) i++;
      if (i >= trimmed.length) break;
      const start = i;
      const ch = trimmed[i];
      if (ch === '"' || ch === "'") {
        i++;
        while (i < trimmed.length && trimmed[i] !== ch) i += trimmed[i] === "\\" ? 2 : 1;
        if (i < trimmed.length) i++;
      } else {
        while (i < trimmed.length && !/\s/.test(trimmed[i])) i++;
      }
      tokens.push({ start, text: trimmed.slice(start, i) });
    }

    let sizeIdx = -1;
    let sizePx = 10;
    for (let t = 0; t < tokens.length; t++) {
      const tok = tokens[t].text;
      const px = parseFontSizePx(tok);
      if (px !== null) {
        sizeIdx = t;
        sizePx = px;
        break;
      }
      const lower = tok.toLowerCase();
      if (FONT_PREFIX_KEYWORDS.has(lower)) continue;
      const weight = Number(lower);
      if (Number.isFinite(weight) && weight >= 1 && weight <= 1000) continue;
      return null;
    }

    if (sizeIdx < 0 || sizeIdx + 1 >= tokens.length) return null;
    const family = trimmed.slice(tokens[sizeIdx + 1].start).trim();
    if (!family) return null;
    return { font: trimmed, sizePx: Math.max(0.5, Math.min(2048, sizePx)) };
  }

  // ---- CSS filter parser ---------------------------------------------------

  function splitTopLevelTokens(str) {
    const parts = [];
    let depth = 0;
    let start = -1;
    for (let i = 0; i < str.length; i++) {
      const ch = str[i];
      if (ch === "(") {
        if (start < 0) start = i;
        depth++;
      } else if (ch === ")") {
        depth--;
        if (depth < 0) return null;
      } else if (depth === 0 && /\s/.test(ch)) {
        if (start >= 0) {
          parts.push(str.slice(start, i));
          start = -1;
        }
      } else if (start < 0) {
        start = i;
      }
    }
    if (depth !== 0) return null;
    if (start >= 0) parts.push(str.slice(start));
    return parts;
  }

  const UNIT_FILTERS = new Map([
    ["brightness", ["Brightness", false]],
    ["contrast", ["Contrast", false]],
    ["grayscale", ["Grayscale", true]],
    ["invert", ["Invert", true]],
    ["opacity", ["Opacity", true]],
    ["saturate", ["Saturate", false]],
    ["sepia", ["Sepia", true]],
  ]);

  function parseFilterList(input, fontSizePx) {
    if (typeof input !== "string") return null;
    const trimmed = input.trim();
    if (!trimmed || trimmed.toLowerCase() === "none") return [];

    const list = [];
    for (let i = 0; i < trimmed.length; ) {
      while (i < trimmed.length && /\s/.test(trimmed[i])) i++;
      if (i >= trimmed.length) break;
      const nameStart = i;
      while (i < trimmed.length && /[a-zA-Z-]/.test(trimmed[i])) i++;
      const name = trimmed.slice(nameStart, i).toLowerCase();
      if (!name || trimmed[i] !== "(") return null;
      const argStart = ++i;
      let depth = 1;
      while (i < trimmed.length && depth > 0) {
        if (trimmed[i] === "(") depth++;
        else if (trimmed[i] === ")") depth--;
        i++;
      }
      if (depth !== 0) return null;
      const arg = trimmed.slice(argStart, i - 1).trim();

      const unitFilter = UNIT_FILTERS.get(name);
      if (unitFilter) {
        const [variant, clamp] = unitFilter;
        const v = arg === "" ? 1 : parsePercentOrNumber(arg);
        if (v === null || v < 0) return null;
        list.push({ [variant]: clamp ? Math.min(1, v) : v });
      } else if (name === "blur") {
        const px = arg === "" ? 0 : parseCssLength(arg, fontSizePx);
        if (px === null || px < 0) return null;
        list.push({ Blur: px });
      } else if (name === "hue-rotate") {
        const deg = arg === "" ? 0 : parseAngleDeg(arg);
        if (deg === null) return null;
        list.push({ HueRotate: deg });
      } else if (name === "drop-shadow") {
        const tokens = splitTopLevelTokens(arg);
        if (!tokens || tokens.length < 2 || tokens.length > 4) return null;
        const lengths = [];
        let color = null;
        for (const tok of tokens) {
          const px = parseCssLength(tok, fontSizePx);
          if (px !== null) {
            lengths.push(px);
          } else if (color === null) {
            color = parseColor(tok);
            if (!color) return null;
          } else {
            return null;
          }
        }
        if (lengths.length < 2 || lengths.length > 3) return null;
        const blur = lengths.length === 3 ? lengths[2] : 0;
        if (blur < 0) return null;
        list.push({
          DropShadow: { dx: lengths[0], dy: lengths[1], blur, color: color ?? [0, 0, 0, 1] },
        });
      } else {
        return null;
      }
    }
    return list;
  }

  // ---- Base64 encoding for toDataURL ---------------------------------------

  const B64_ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

  function bytesToBase64(bytes) {
    if (typeof globalThis.Buffer === "function") {
      return globalThis.Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength).toString(
        "base64"
      );
    }
    let out = "";
    for (let i = 0; i < bytes.length; i += 3) {
      const b0 = bytes[i];
      const b1 = i + 1 < bytes.length ? bytes[i + 1] : 0;
      const b2 = i + 2 < bytes.length ? bytes[i + 2] : 0;
      out += B64_ALPHABET[b0 >> 2];
      out += B64_ALPHABET[((b0 & 3) << 4) | (b1 >> 4)];
      out += i + 1 < bytes.length ? B64_ALPHABET[((b1 & 15) << 2) | (b2 >> 6)] : "=";
      out += i + 2 < bytes.length ? B64_ALPHABET[b2 & 63] : "=";
    }
    return out;
  }

  // ---- DOMMatrixReadOnly / DOMMatrix ---------------------------------------

  const IDENTITY = () => [1, 0, 0, 1, 0, 0];

  function mul2d(m1, m2) {
    return [
      m1[0] * m2[0] + m1[2] * m2[1],
      m1[1] * m2[0] + m1[3] * m2[1],
      m1[0] * m2[2] + m1[2] * m2[3],
      m1[1] * m2[2] + m1[3] * m2[3],
      m1[0] * m2[4] + m1[2] * m2[5] + m1[4],
      m1[1] * m2[4] + m1[3] * m2[5] + m1[5],
    ];
  }

  function extract2dMatrix(init) {
    if (init == null) return IDENTITY();
    if (init instanceof DOMMatrixReadOnly) return init._m.slice();
    if (Array.isArray(init) || ArrayBuffer.isView(init)) {
      if (init.length === 6) {
        return [+init[0], +init[1], +init[2], +init[3], +init[4], +init[5]];
      }
      if (init.length === 16) {
        return [+init[0], +init[1], +init[4], +init[5], +init[12], +init[13]];
      }
      throw new TypeError("DOMMatrix requires 6 or 16 elements");
    }
    if (typeof init === "string") {
      const trimmed = init.trim();
      if (!trimmed || trimmed === "none") return IDENTITY();
      let m = IDENTITY();
      const fnRe = /([a-zA-Z0-9]+)\s*\(([^)]*)\)/g;
      for (let match; (match = fnRe.exec(trimmed)) !== null; ) {
        const fn = match[1].toLowerCase();
        const args = match[2].split(/[\s,]+/).filter(Boolean);
        if (fn === "matrix" && args.length === 6) {
          m = mul2d(m, args.map(Number));
        } else if (fn === "translate" && args.length >= 1) {
          const tx = parseCssLength(args[0], 16) ?? Number(args[0]);
          const ty = args.length > 1 ? (parseCssLength(args[1], 16) ?? Number(args[1])) : 0;
          m = mul2d(m, [1, 0, 0, 1, tx || 0, ty || 0]);
        } else if (fn === "scale" && args.length >= 1) {
          const sx = Number(args[0]);
          const sy = args.length > 1 ? Number(args[1]) : sx;
          m = mul2d(m, [sx, 0, 0, sy, 0, 0]);
        } else if (fn === "rotate" && args.length === 1) {
          const rad = (parseAngleDeg(args[0]) ?? Number(args[0])) * (Math.PI / 180);
          const c = Math.cos(rad);
          const s = Math.sin(rad);
          m = mul2d(m, [c, s, -s, c, 0, 0]);
        }
      }
      return m;
    }
    if (typeof init === "object") {
      return [
        +(init.a ?? init.m11 ?? 1),
        +(init.b ?? init.m12 ?? 0),
        +(init.c ?? init.m21 ?? 0),
        +(init.d ?? init.m22 ?? 1),
        +(init.e ?? init.m41 ?? 0),
        +(init.f ?? init.m42 ?? 0),
      ];
    }
    return IDENTITY();
  }

  class DOMMatrixReadOnly {
    constructor(init) {
      this._m = extract2dMatrix(init);
    }
    get a() { return this._m[0]; }
    get b() { return this._m[1]; }
    get c() { return this._m[2]; }
    get d() { return this._m[3]; }
    get e() { return this._m[4]; }
    get f() { return this._m[5]; }
    get m11() { return this._m[0]; }
    get m12() { return this._m[1]; }
    get m13() { return 0; }
    get m14() { return 0; }
    get m21() { return this._m[2]; }
    get m22() { return this._m[3]; }
    get m23() { return 0; }
    get m24() { return 0; }
    get m31() { return 0; }
    get m32() { return 0; }
    get m33() { return 1; }
    get m34() { return 0; }
    get m41() { return this._m[4]; }
    get m42() { return this._m[5]; }
    get m43() { return 0; }
    get m44() { return 1; }
    get is2D() { return true; }
    get isIdentity() {
      const m = this._m;
      return m[0] === 1 && m[1] === 0 && m[2] === 0 && m[3] === 1 && m[4] === 0 && m[5] === 0;
    }
    translate(tx = 0, ty = 0) {
      return new DOMMatrix(mul2d(this._m, [1, 0, 0, 1, +tx, +ty]));
    }
    scale(sx = 1, sy = sx) {
      return new DOMMatrix(mul2d(this._m, [+sx, 0, 0, +sy, 0, 0]));
    }
    scaleNonUniform(sx = 1, sy = 1) {
      return this.scale(sx, sy);
    }
    rotate(deg = 0) {
      const rad = +deg * (Math.PI / 180);
      const c = Math.cos(rad);
      const s = Math.sin(rad);
      return new DOMMatrix(mul2d(this._m, [c, s, -s, c, 0, 0]));
    }
    rotateFromVector(x = 0, y = 0) {
      return x === 0 && y === 0
        ? new DOMMatrix(this._m)
        : this.rotate(Math.atan2(y, x) * (180 / Math.PI));
    }
    skewX(deg = 0) {
      return new DOMMatrix(mul2d(this._m, [1, 0, Math.tan(+deg * (Math.PI / 180)), 1, 0, 0]));
    }
    skewY(deg = 0) {
      return new DOMMatrix(mul2d(this._m, [1, Math.tan(+deg * (Math.PI / 180)), 0, 1, 0, 0]));
    }
    flipX() { return new DOMMatrix(mul2d(this._m, [-1, 0, 0, 1, 0, 0])); }
    flipY() { return new DOMMatrix(mul2d(this._m, [1, 0, 0, -1, 0, 0])); }
    multiply(other) { return new DOMMatrix(mul2d(this._m, extract2dMatrix(other))); }
    inverse() {
      const [a, b, c, d, e, f] = this._m;
      const det = a * d - b * c;
      if (!det) return new DOMMatrix([NaN, NaN, NaN, NaN, NaN, NaN]);
      return new DOMMatrix([
        d / det, -b / det, -c / det, a / det,
        (c * f - d * e) / det, (b * e - a * f) / det,
      ]);
    }
    transformPoint(point = {}) {
      const x = point.x ?? 0;
      const y = point.y ?? 0;
      const z = point.z ?? 0;
      const w = point.w ?? 1;
      const [a, b, c, d, e, f] = this._m;
      return { x: a * x + c * y + e * w, y: b * x + d * y + f * w, z, w };
    }
    toFloat32Array() {
      const [a, b, c, d, e, f] = this._m;
      return new Float32Array([a, b, 0, 0, c, d, 0, 0, 0, 0, 1, 0, e, f, 0, 1]);
    }
    toFloat64Array() {
      const [a, b, c, d, e, f] = this._m;
      return new Float64Array([a, b, 0, 0, c, d, 0, 0, 0, 0, 1, 0, e, f, 0, 1]);
    }
    toJSON() {
      const [a, b, c, d, e, f] = this._m;
      return {
        a, b, c, d, e, f,
        m11: a, m12: b, m13: 0, m14: 0,
        m21: c, m22: d, m23: 0, m24: 0,
        m31: 0, m32: 0, m33: 1, m34: 0,
        m41: e, m42: f, m43: 0, m44: 1,
        is2D: true,
        isIdentity: this.isIdentity,
      };
    }
    toString() { return "matrix(" + this._m.join(", ") + ")"; }
    static fromMatrix(other) { return new this(other); }
    static fromFloat32Array(arr) { return new this(arr); }
    static fromFloat64Array(arr) { return new this(arr); }
  }

  class DOMMatrix extends DOMMatrixReadOnly {
    get a() { return this._m[0]; }
    set a(v) { this._m[0] = +v; }
    get b() { return this._m[1]; }
    set b(v) { this._m[1] = +v; }
    get c() { return this._m[2]; }
    set c(v) { this._m[2] = +v; }
    get d() { return this._m[3]; }
    set d(v) { this._m[3] = +v; }
    get e() { return this._m[4]; }
    set e(v) { this._m[4] = +v; }
    get f() { return this._m[5]; }
    set f(v) { this._m[5] = +v; }
    get m11() { return this._m[0]; }
    set m11(v) { this._m[0] = +v; }
    get m12() { return this._m[1]; }
    set m12(v) { this._m[1] = +v; }
    get m21() { return this._m[2]; }
    set m21(v) { this._m[2] = +v; }
    get m22() { return this._m[3]; }
    set m22(v) { this._m[3] = +v; }
    get m41() { return this._m[4]; }
    set m41(v) { this._m[4] = +v; }
    get m42() { return this._m[5]; }
    set m42(v) { this._m[5] = +v; }
    setMatrixValue(list) { this._m = extract2dMatrix(String(list)); return this; }
    translateSelf(tx = 0, ty = 0) { this._m = mul2d(this._m, [1, 0, 0, 1, +tx, +ty]); return this; }
    scaleSelf(sx = 1, sy = sx) { this._m = mul2d(this._m, [+sx, 0, 0, +sy, 0, 0]); return this; }
    rotateSelf(deg = 0) {
      const rad = +deg * (Math.PI / 180);
      const c = Math.cos(rad);
      const s = Math.sin(rad);
      this._m = mul2d(this._m, [c, s, -s, c, 0, 0]);
      return this;
    }
    rotateFromVectorSelf(x = 0, y = 0) {
      return x === 0 && y === 0 ? this : this.rotateSelf(Math.atan2(y, x) * (180 / Math.PI));
    }
    skewXSelf(deg = 0) {
      this._m = mul2d(this._m, [1, 0, Math.tan(+deg * (Math.PI / 180)), 1, 0, 0]);
      return this;
    }
    skewYSelf(deg = 0) {
      this._m = mul2d(this._m, [1, Math.tan(+deg * (Math.PI / 180)), 0, 1, 0, 0]);
      return this;
    }
    multiplySelf(other) { this._m = mul2d(this._m, extract2dMatrix(other)); return this; }
    preMultiplySelf(other) { this._m = mul2d(extract2dMatrix(other), this._m); return this; }
    invertSelf() { this._m = this.inverse()._m; return this; }
  }

  // ---- ImageData -----------------------------------------------------------

  class ImageData {
    constructor(a, b, c, d) {
      if (a instanceof Uint8ClampedArray) {
        const width = Math.trunc(Number(b));
        if (!(width > 0)) throw new RangeError("ImageData width must be positive");
        const totalPixels = a.length / 4;
        if (a.length % 4 !== 0 || totalPixels % width !== 0) {
          throw new RangeError("ImageData buffer size does not match width");
        }
        const computedHeight = totalPixels / width;
        let height = computedHeight;
        let settings = c;
        if (typeof c === "number") {
          height = Math.trunc(c);
          if (height !== computedHeight) {
            throw new RangeError("ImageData height does not match buffer length");
          }
          settings = d;
        }
        this.data = a;
        this.width = width;
        this.height = height;
        this.colorSpace = settings?.colorSpace ?? "srgb";
      } else {
        const width = Math.trunc(Number(a));
        const height = Math.trunc(Number(b));
        if (!(width > 0) || !(height > 0)) {
          throw new RangeError("ImageData dimensions must be positive");
        }
        this.width = width;
        this.height = height;
        this.data = new Uint8ClampedArray(width * height * 4);
        this.colorSpace = c?.colorSpace ?? "srgb";
      }
    }
  }

  // ---- Path2D & shared path builders ---------------------------------------

  function parseCornerRadius(entry) {
    if (entry && typeof entry === "object") {
      const x = entry.x === undefined ? 0 : Number(entry.x);
      const y = entry.y === undefined ? 0 : Number(entry.y);
      if (!Number.isFinite(x) || !Number.isFinite(y)) return null;
      if (x < 0 || y < 0) throw new RangeError("roundRect radius must not be negative");
      return [x, y];
    }
    const n = Number(entry);
    if (!Number.isFinite(n)) return null;
    if (n < 0) throw new RangeError("roundRect radius must not be negative");
    return [n, n];
  }

  function normalizeRoundRectRadii(radii) {
    if (radii === undefined) return [[0, 0], [0, 0], [0, 0], [0, 0]];
    if (
      typeof radii === "number" ||
      (radii && typeof radii === "object" && !(Symbol.iterator in radii))
    ) {
      const r = parseCornerRadius(radii);
      return r ? [r, r, r, r] : null;
    }
    const items = Array.from(radii);
    if (items.length === 0 || items.length > 4) {
      throw new RangeError("roundRect radii list must contain between 1 and 4 entries");
    }
    const parsed = [];
    for (const item of items) {
      const r = parseCornerRadius(item);
      if (!r) return null;
      parsed.push(r);
    }
    switch (parsed.length) {
      case 1: return [parsed[0], parsed[0], parsed[0], parsed[0]];
      case 2: return [parsed[0], parsed[1], parsed[0], parsed[1]];
      case 3: return [parsed[0], parsed[1], parsed[2], parsed[1]];
      default: return parsed;
    }
  }

  const applyAffinePt = (m, x, y) => [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];

  function appendTransformedEllipse(
    out, m, cx, cy, rx, ry, rot, startAngle, endAngle, ccw, hasCurrent
  ) {
    let delta = endAngle - startAngle;
    const tau = Math.PI * 2;
    if (ccw) {
      if (delta <= -tau) delta = -tau;
      else {
        delta %= tau;
        if (delta >= 0) delta -= tau;
      }
    } else if (delta >= tau) {
      delta = tau;
    } else {
      delta %= tau;
      if (delta <= 0) delta += tau;
    }

    const segments = Math.max(1, Math.ceil(Math.abs(delta) / (Math.PI / 2)));
    const step = delta / segments;
    const k = (4 / 3) * Math.tan(step / 4);
    const cosR = Math.cos(rot);
    const sinR = Math.sin(rot);
    const evalPt = (theta) => {
      const lx = rx * Math.cos(theta);
      const ly = ry * Math.sin(theta);
      return applyAffinePt(m, cx + lx * cosR - ly * sinR, cy + lx * sinR + ly * cosR);
    };
    const evalTan = (theta) => {
      const tx = -rx * Math.sin(theta);
      const ty = ry * Math.cos(theta);
      const wx = tx * cosR - ty * sinR;
      const wy = tx * sinR + ty * cosR;
      return [m[0] * wx + m[2] * wy, m[1] * wx + m[3] * wy];
    };

    let prev = evalPt(startAngle);
    out.push(hasCurrent ? { LineTo: prev } : { MoveTo: prev });
    for (let s = 0, theta = startAngle; s < segments; s++, theta += step) {
      const next = evalPt(theta + step);
      const t1 = evalTan(theta);
      const t2 = evalTan(theta + step);
      out.push({
        CubicTo: [
          prev[0] + k * t1[0], prev[1] + k * t1[1],
          next[0] - k * t2[0], next[1] - k * t2[1],
          next[0], next[1],
        ],
      });
      prev = next;
    }
  }

  function transformPathOps(ops, m) {
    if (m[0] === 1 && m[1] === 0 && m[2] === 0 && m[3] === 1 && m[4] === 0 && m[5] === 0) {
      return ops.slice();
    }
    const out = [];
    let hasCurrent = false;
    const KAPPA = 0.5522847498307936;

    for (const op of ops) {
      if (op === "ClosePath") {
        out.push("ClosePath");
      } else if (op.MoveTo) {
        out.push({ MoveTo: applyAffinePt(m, op.MoveTo[0], op.MoveTo[1]) });
        hasCurrent = true;
      } else if (op.LineTo) {
        out.push({ LineTo: applyAffinePt(m, op.LineTo[0], op.LineTo[1]) });
        hasCurrent = true;
      } else if (op.QuadTo) {
        const c = applyAffinePt(m, op.QuadTo[0], op.QuadTo[1]);
        const p = applyAffinePt(m, op.QuadTo[2], op.QuadTo[3]);
        out.push({ QuadTo: [c[0], c[1], p[0], p[1]] });
        hasCurrent = true;
      } else if (op.CubicTo) {
        const c1 = applyAffinePt(m, op.CubicTo[0], op.CubicTo[1]);
        const c2 = applyAffinePt(m, op.CubicTo[2], op.CubicTo[3]);
        const p = applyAffinePt(m, op.CubicTo[4], op.CubicTo[5]);
        out.push({ CubicTo: [c1[0], c1[1], c2[0], c2[1], p[0], p[1]] });
        hasCurrent = true;
      } else if (op.Rect) {
        const [x, y, w, h] = op.Rect;
        out.push(
          { MoveTo: applyAffinePt(m, x, y) },
          { LineTo: applyAffinePt(m, x + w, y) },
          { LineTo: applyAffinePt(m, x + w, y + h) },
          { LineTo: applyAffinePt(m, x, y + h) },
          "ClosePath"
        );
        hasCurrent = true;
      } else if (op.RoundRect) {
        let { x, y, w, h, radii } = op.RoundRect;
        if (w < 0) { x += w; w = -w; }
        if (h < 0) { y += h; h = -h; }
        const [tl, tr, br, bl] = radii.map(([rx, ry]) => [
          Math.min(rx, w / 2),
          Math.min(ry, h / 2),
        ]);
        const cubic = (x1, y1, x2, y2, x3, y3) => {
          const p1 = applyAffinePt(m, x1, y1);
          const p2 = applyAffinePt(m, x2, y2);
          const p3 = applyAffinePt(m, x3, y3);
          out.push({ CubicTo: [p1[0], p1[1], p2[0], p2[1], p3[0], p3[1]] });
        };
        out.push(
          { MoveTo: applyAffinePt(m, x + tl[0], y) },
          { LineTo: applyAffinePt(m, x + w - tr[0], y) }
        );
        if (tr[0] > 0 || tr[1] > 0) {
          cubic(x + w - tr[0] * (1 - KAPPA), y, x + w, y + tr[1] * (1 - KAPPA), x + w, y + tr[1]);
        }
        out.push({ LineTo: applyAffinePt(m, x + w, y + h - br[1]) });
        if (br[0] > 0 || br[1] > 0) {
          cubic(
            x + w, y + h - br[1] * (1 - KAPPA),
            x + w - br[0] * (1 - KAPPA), y + h,
            x + w - br[0], y + h
          );
        }
        out.push({ LineTo: applyAffinePt(m, x + bl[0], y + h) });
        if (bl[0] > 0 || bl[1] > 0) {
          cubic(
            x + bl[0] * (1 - KAPPA), y + h,
            x, y + h - bl[1] * (1 - KAPPA),
            x, y + h - bl[1]
          );
        }
        out.push({ LineTo: applyAffinePt(m, x, y + tl[1]) });
        if (tl[0] > 0 || tl[1] > 0) {
          cubic(x, y + tl[1] * (1 - KAPPA), x + tl[0] * (1 - KAPPA), y, x + tl[0], y);
        }
        out.push("ClosePath");
        hasCurrent = true;
      } else if (op.Arc) {
        const a = op.Arc;
        appendTransformedEllipse(
          out, m, a.x, a.y, a.radius, a.radius, 0,
          a.start_angle, a.end_angle, a.counterclockwise, hasCurrent
        );
        hasCurrent = true;
      } else if (op.Ellipse) {
        const e = op.Ellipse;
        appendTransformedEllipse(
          out, m, e.x, e.y, e.radius_x, e.radius_y, e.rotation,
          e.start_angle, e.end_angle, e.counterclockwise, hasCurrent
        );
        hasCurrent = true;
      } else if (op.ArcTo) {
        const a = op.ArcTo;
        const p1 = applyAffinePt(m, a.x1, a.y1);
        const p2 = applyAffinePt(m, a.x2, a.y2);
        const scale = Math.hypot(m[0], m[1]);
        out.push({ ArcTo: { x1: p1[0], y1: p1[1], x2: p2[0], y2: p2[1], radius: a.radius * scale } });
        hasCurrent = true;
      } else {
        out.push(op);
      }
    }
    return out;
  }

  const allFinite = (...vals) => vals.every(Number.isFinite);

  const pathBuilders = {
    closePath() {
      this._emitPath("ClosePath");
    },
    moveTo(x, y) {
      const nx = Number(x), ny = Number(y);
      if (allFinite(nx, ny)) this._emitPath({ MoveTo: [nx, ny] });
    },
    lineTo(x, y) {
      const nx = Number(x), ny = Number(y);
      if (allFinite(nx, ny)) this._emitPath({ LineTo: [nx, ny] });
    },
    quadraticCurveTo(cpx, cpy, x, y) {
      const a = Number(cpx), b = Number(cpy), c = Number(x), d = Number(y);
      if (allFinite(a, b, c, d)) this._emitPath({ QuadTo: [a, b, c, d] });
    },
    bezierCurveTo(cp1x, cp1y, cp2x, cp2y, x, y) {
      const a = Number(cp1x), b = Number(cp1y), c = Number(cp2x);
      const d = Number(cp2y), e = Number(x), f = Number(y);
      if (allFinite(a, b, c, d, e, f)) this._emitPath({ CubicTo: [a, b, c, d, e, f] });
    },
    arc(x, y, radius, startAngle, endAngle, counterclockwise = false) {
      const nx = Number(x), ny = Number(y), r = Number(radius);
      const sa = Number(startAngle), ea = Number(endAngle);
      if (!allFinite(nx, ny, r, sa, ea)) return;
      if (r < 0) throw new RangeError("arc radius must not be negative");
      this._emitPath({
        Arc: {
          x: nx, y: ny, radius: r,
          start_angle: sa, end_angle: ea,
          counterclockwise: Boolean(counterclockwise),
        },
      });
    },
    arcTo(x1, y1, x2, y2, radius) {
      const a = Number(x1), b = Number(y1), c = Number(x2), d = Number(y2), r = Number(radius);
      if (!allFinite(a, b, c, d, r)) return;
      if (r < 0) throw new RangeError("arcTo radius must not be negative");
      this._emitPath({ ArcTo: { x1: a, y1: b, x2: c, y2: d, radius: r } });
    },
    ellipse(x, y, radiusX, radiusY, rotation, startAngle, endAngle, counterclockwise = false) {
      const nx = Number(x), ny = Number(y), rx = Number(radiusX), ry = Number(radiusY);
      const rot = Number(rotation), sa = Number(startAngle), ea = Number(endAngle);
      if (!allFinite(nx, ny, rx, ry, rot, sa, ea)) return;
      if (rx < 0 || ry < 0) throw new RangeError("ellipse radii must not be negative");
      this._emitPath({
        Ellipse: {
          x: nx, y: ny, radius_x: rx, radius_y: ry,
          rotation: rot, start_angle: sa, end_angle: ea,
          counterclockwise: Boolean(counterclockwise),
        },
      });
    },
    rect(x, y, w, h) {
      const nx = Number(x), ny = Number(y), nw = Number(w), nh = Number(h);
      if (allFinite(nx, ny, nw, nh)) this._emitPath({ Rect: [nx, ny, nw, nh] });
    },
    roundRect(x, y, w, h, radii = 0) {
      const nx = Number(x), ny = Number(y), nw = Number(w), nh = Number(h);
      if (!allFinite(nx, ny, nw, nh)) return;
      const parsed = normalizeRoundRectRadii(radii);
      if (!parsed) return;
      this._emitPath({ RoundRect: { x: nx, y: ny, w: nw, h: nh, radii: parsed } });
    },
  };

  class Path2D {
    constructor(init) {
      this._ops = [];
      if (init instanceof Path2D) {
        this._ops = init._ops.slice();
      } else if (typeof init === "string" && init.trim().length > 0) {
        this._ops.push({ Svg: init });
      }
    }
    _emitPath(el) {
      this._ops.push(el);
    }
    addPath(path, transform) {
      if (!(path instanceof Path2D)) throw new TypeError("addPath requires a Path2D");
      const m = transform ? extract2dMatrix(transform) : IDENTITY();
      for (const op of transformPathOps(path._ops, m)) this._ops.push(op);
    }
  }
  Object.assign(Path2D.prototype, pathBuilders);

  // ---- CanvasGradient & CanvasPattern --------------------------------------

  class CanvasGradient {
    constructor(kind) {
      this._kind = kind;
      this._stops = [];
      this._version = 0;
    }
    addColorStop(offset, color) {
      const o = Number(offset);
      if (!Number.isFinite(o) || o < 0 || o > 1) {
        throw new RangeError("addColorStop offset must be between 0 and 1");
      }
      const rgba = parseColor(String(color));
      if (!rgba) throw new SyntaxError("Invalid color string: " + color);
      this._stops.push({ offset: o, color: rgba });
      this._version++;
    }
    _toPaint() {
      return { Gradient: { kind: this._kind, stops: this._stops } };
    }
  }

  class CanvasPattern {
    constructor(source, repetition) {
      this._source = source;
      this._repetition = repetition;
      this._transform = IDENTITY();
      this._version = 0;
    }
    setTransform(matrix) {
      if (matrix == null) {
        this._transform = IDENTITY();
      } else {
        const m = extract2dMatrix(matrix);
        if (m.every(Number.isFinite)) this._transform = m;
      }
      this._version++;
    }
    _toPaint() {
      return {
        Pattern: {
          source: this._source,
          repetition: this._repetition,
          transform: this._transform,
        },
      };
    }
  }

  // ---- Image upload cache --------------------------------------------------

  const uploadedPixels = new WeakMap();

  function resolveDrawableSource(source) {
    if (!source || typeof source !== "object") return null;
    if (source._beeCanvasId > 0) {
      const w = source._width ?? source.width ?? 0;
      const h = source._height ?? source.height ?? 0;
      return w > 0 && h > 0 ? { kind: "canvas", id: source._beeCanvasId, width: w, height: h } : null;
    }
    if (typeof source._ensurePixels === "function") source._ensurePixels();
    const pixels = source._pixels;
    const w = source.naturalWidth || source._width || source.width || 0;
    const h = source.naturalHeight || source._height || source.height || 0;
    if (
      !(pixels instanceof Uint8ClampedArray || pixels instanceof Uint8Array) ||
      w <= 0 || h <= 0 || pixels.length < w * h * 4
    ) {
      return null;
    }
    let cached = uploadedPixels.get(pixels);
    if (!cached || cached.width !== w || cached.height !== h) {
      cached = { id: host.canvasImage(w, h, (pixels instanceof Uint8Array ? pixels : new Uint8Array(pixels.buffer, pixels.byteOffset, pixels.byteLength))), width: w, height: h };
      uploadedPixels.set(pixels, cached);
    }
    return { kind: "image", id: cached.id, width: w, height: h };
  }

  // ---- CanvasRenderingContext2D --------------------------------------------

  const VALID_COMPOSITES = new Set([
    "source-over", "source-in", "source-out", "source-atop",
    "destination-over", "destination-in", "destination-out", "destination-atop",
    "lighter", "copy", "xor", "multiply", "screen", "overlay",
    "darken", "lighten", "color-dodge", "color-burn", "hard-light", "soft-light",
    "difference", "exclusion", "hue", "saturation", "color", "luminosity",
  ]);
  const VALID_LINE_CAPS = new Set(["butt", "round", "square"]);
  const VALID_LINE_JOINS = new Set(["miter", "round", "bevel"]);
  const VALID_TEXT_ALIGNS = new Set(["start", "end", "left", "right", "center"]);
  const VALID_TEXT_BASELINES = new Set([
    "top", "hanging", "middle", "alphabetic", "ideographic", "bottom",
  ]);
  const VALID_DIRECTIONS = new Set(["ltr", "rtl", "inherit"]);
  const VALID_SMOOTHING_QUALITIES = new Set(["low", "medium", "high"]);
  const VALID_REPETITIONS = new Set(["repeat", "repeat-x", "repeat-y", "no-repeat"]);

  const defaultState = () => ({
    transform: IDENTITY(),
    fillStyle: "#000000",
    strokeStyle: "#000000",
    lineWidth: 1,
    lineCap: "butt",
    lineJoin: "miter",
    miterLimit: 10,
    lineDash: [],
    lineDashOffset: 0,
    globalAlpha: 1,
    globalCompositeOperation: "source-over",
    shadowColor: "rgba(0, 0, 0, 0)",
    shadowRgba: [0, 0, 0, 0],
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
    filter: "none",
    imageSmoothingEnabled: true,
    imageSmoothingQuality: "low",
    font: "10px sans-serif",
    fontSizePx: 10,
    textAlign: "start",
    textBaseline: "alphabetic",
    direction: "inherit",
    letterSpacing: "0px",
    letterSpacingPx: 0,
    wordSpacing: "0px",
    wordSpacingPx: 0,
    textRendering: "auto",
    fontKerning: "auto",
    fontStretch: "normal",
    fontVariantCaps: "normal",
  });

  const cloneState = (s) => ({
    ...s,
    transform: s.transform.slice(),
    lineDash: s.lineDash.slice(),
    shadowRgba: s.shadowRgba.slice(),
  });

  function parsePathAndRule(pathOrRule, maybeRule) {
    if (pathOrRule instanceof Path2D) {
      return { path: pathOrRule._ops, rule: maybeRule === "evenodd" ? "evenodd" : "nonzero" };
    }
    return { path: null, rule: pathOrRule === "evenodd" ? "evenodd" : "nonzero" };
  }

  class CanvasRenderingContext2D {
    constructor(canvas, canvasId, attributes) {
      this._canvas = canvas;
      this._id = canvasId;
      this._attributes = {
        alpha: attributes?.alpha !== false,
        colorSpace: attributes?.colorSpace ?? "srgb",
        desynchronized: Boolean(attributes?.desynchronized),
        willReadFrequently: Boolean(attributes?.willReadFrequently),
      };
      this._state = defaultState();
      this._stack = [];
      this._resetSentPaints();
    }

    get canvas() { return this._canvas; }
    getContextAttributes() { return { ...this._attributes }; }
    isContextLost() { return false; }

    _emitPath(el) {
      pushOp(this._id, { Path: el });
    }

    _resetSentPaints() {
      this._sentFillObj = null;
      this._sentFillVer = -1;
      this._sentStrokeObj = null;
      this._sentStrokeVer = -1;
    }

    _markDirty() {
      this._canvas._pixelsDirty = true;
      this._canvas._canvasVersion = (this._canvas._canvasVersion || 0) + 1;
    }

    _onResize(width, height) {
      this._state = defaultState();
      this._stack.length = 0;
      this._resetSentPaints();
      this._canvas._pixelsCache = null;
      this._markDirty();
      pushOp(this._id, { Resize: { width, height } });
    }

    _syncPaint(prop, objKey, verKey, opKey) {
      const paint = this._state[prop];
      if (
        (paint instanceof CanvasGradient || paint instanceof CanvasPattern) &&
        (paint !== this[objKey] || paint._version !== this[verKey])
      ) {
        pushOp(this._id, { [opKey]: paint._toPaint() });
        this[objKey] = paint;
        this[verKey] = paint._version;
      }
    }

    _syncLivePaints() {
      this._syncPaint("fillStyle", "_sentFillObj", "_sentFillVer", "SetFill");
      this._syncPaint("strokeStyle", "_sentStrokeObj", "_sentStrokeVer", "SetStroke");
    }

    _setPaint(prop, objKey, verKey, opKey, value) {
      if (value instanceof CanvasGradient || value instanceof CanvasPattern) {
        this._state[prop] = value;
        this[objKey] = value;
        this[verKey] = value._version;
        pushOp(this._id, { [opKey]: value._toPaint() });
        return;
      }
      const rgba = parseColor(String(value));
      if (!rgba) return;
      this._state[prop] = formatColor(rgba);
      this[objKey] = null;
      this[verKey] = -1;
      pushOp(this._id, { [opKey]: { Solid: rgba } });
    }

    _emitShadow() {
      const s = this._state;
      pushOp(this._id, {
        SetShadow: {
          color: s.shadowRgba,
          blur: s.shadowBlur,
          offset_x: s.shadowOffsetX,
          offset_y: s.shadowOffsetY,
        },
      });
    }

    _emitSmoothing() {
      const s = this._state;
      pushOp(this._id, {
        SetSmoothing: s.imageSmoothingEnabled ? s.imageSmoothingQuality : "disabled",
      });
    }

    _drawText(opKey, text, x, y, maxWidth) {
      const nx = Number(x), ny = Number(y);
      if (!allFinite(nx, ny)) return;
      let mw = null;
      if (maxWidth !== undefined) {
        mw = Number(maxWidth);
        if (!Number.isFinite(mw) || mw <= 0) return;
      }
      this._syncLivePaints();
      this._markDirty();
      pushOp(this._id, { [opKey]: { text: String(text), x: nx, y: ny, max_width: mw } });
    }

    // State stack
    save() {
      this._syncLivePaints();
      this._stack.push(cloneState(this._state));
      pushOp(this._id, "Save");
    }
    restore() {
      if (this._stack.length === 0) return;
      this._state = this._stack.pop();
      this._resetSentPaints();
      pushOp(this._id, "Restore");
    }
    reset() {
      this._state = defaultState();
      this._stack.length = 0;
      this._resetSentPaints();
      this._markDirty();
      pushOp(this._id, "Reset");
    }

    // Transforms
    scale(x, y) {
      const sx = Number(x), sy = Number(y);
      if (!allFinite(sx, sy)) return;
      this._state.transform = mul2d(this._state.transform, [sx, 0, 0, sy, 0, 0]);
      pushOp(this._id, { SetTransform: this._state.transform.slice() });
    }
    rotate(angle) {
      const rad = Number(angle);
      if (!Number.isFinite(rad)) return;
      const c = Math.cos(rad), s = Math.sin(rad);
      this._state.transform = mul2d(this._state.transform, [c, s, -s, c, 0, 0]);
      pushOp(this._id, { SetTransform: this._state.transform.slice() });
    }
    translate(x, y) {
      const tx = Number(x), ty = Number(y);
      if (!allFinite(tx, ty)) return;
      this._state.transform = mul2d(this._state.transform, [1, 0, 0, 1, tx, ty]);
      pushOp(this._id, { SetTransform: this._state.transform.slice() });
    }
    transform(a, b, c, d, e, f) {
      const m = [Number(a), Number(b), Number(c), Number(d), Number(e), Number(f)];
      if (!m.every(Number.isFinite)) return;
      this._state.transform = mul2d(this._state.transform, m);
      pushOp(this._id, { SetTransform: this._state.transform.slice() });
    }
    setTransform(a, b, c, d, e, f) {
      let m;
      if (arguments.length === 0) m = IDENTITY();
      else if (arguments.length === 1 && typeof a === "object") m = extract2dMatrix(a);
      else m = [Number(a), Number(b), Number(c), Number(d), Number(e), Number(f)];
      if (!m.every(Number.isFinite)) return;
      this._state.transform = m;
      pushOp(this._id, { SetTransform: m.slice() });
    }
    resetTransform() {
      this._state.transform = IDENTITY();
      pushOp(this._id, { SetTransform: IDENTITY() });
    }
    getTransform() {
      return new DOMMatrix(this._state.transform);
    }

    // Compositing, shadows, filters, smoothing
    get globalAlpha() { return this._state.globalAlpha; }
    set globalAlpha(value) {
      const a = Number(value);
      if (!Number.isFinite(a) || a < 0 || a > 1) return;
      this._state.globalAlpha = a;
      pushOp(this._id, { SetGlobalAlpha: a });
    }
    get globalCompositeOperation() { return this._state.globalCompositeOperation; }
    set globalCompositeOperation(value) {
      const op = String(value);
      if (!VALID_COMPOSITES.has(op)) return;
      this._state.globalCompositeOperation = op;
      pushOp(this._id, { SetComposite: op });
    }
    get shadowColor() { return this._state.shadowColor; }
    set shadowColor(value) {
      const rgba = parseColor(String(value));
      if (!rgba) return;
      this._state.shadowRgba = rgba;
      this._state.shadowColor = formatColor(rgba);
      this._emitShadow();
    }
    get shadowBlur() { return this._state.shadowBlur; }
    set shadowBlur(value) {
      const n = Number(value);
      if (!Number.isFinite(n) || n < 0) return;
      this._state.shadowBlur = n;
      this._emitShadow();
    }
    get shadowOffsetX() { return this._state.shadowOffsetX; }
    set shadowOffsetX(value) {
      const n = Number(value);
      if (!Number.isFinite(n)) return;
      this._state.shadowOffsetX = n;
      this._emitShadow();
    }
    get shadowOffsetY() { return this._state.shadowOffsetY; }
    set shadowOffsetY(value) {
      const n = Number(value);
      if (!Number.isFinite(n)) return;
      this._state.shadowOffsetY = n;
      this._emitShadow();
    }
    get filter() { return this._state.filter; }
    set filter(value) {
      const raw = String(value).trim();
      const parsed = parseFilterList(raw, this._state.fontSizePx);
      if (parsed === null) return;
      this._state.filter = parsed.length === 0 ? "none" : raw;
      pushOp(this._id, { SetFilter: parsed });
    }
    get imageSmoothingEnabled() { return this._state.imageSmoothingEnabled; }
    set imageSmoothingEnabled(value) {
      this._state.imageSmoothingEnabled = Boolean(value);
      this._emitSmoothing();
    }
    get imageSmoothingQuality() { return this._state.imageSmoothingQuality; }
    set imageSmoothingQuality(value) {
      const q = String(value);
      if (!VALID_SMOOTHING_QUALITIES.has(q)) return;
      this._state.imageSmoothingQuality = q;
      this._emitSmoothing();
    }

    // Fill & stroke styles
    get fillStyle() { return this._state.fillStyle; }
    set fillStyle(value) {
      this._setPaint("fillStyle", "_sentFillObj", "_sentFillVer", "SetFill", value);
    }
    get strokeStyle() { return this._state.strokeStyle; }
    set strokeStyle(value) {
      this._setPaint("strokeStyle", "_sentStrokeObj", "_sentStrokeVer", "SetStroke", value);
    }

    createLinearGradient(x0, y0, x1, y1) {
      const a = Number(x0), b = Number(y0), c = Number(x1), d = Number(y1);
      if (!allFinite(a, b, c, d)) {
        throw new TypeError("createLinearGradient coordinates must be finite");
      }
      return new CanvasGradient({ Linear: { x0: a, y0: b, x1: c, y1: d } });
    }
    createRadialGradient(x0, y0, r0, x1, y1, r1) {
      const a = Number(x0), b = Number(y0), ra = Number(r0);
      const c = Number(x1), d = Number(y1), rb = Number(r1);
      if (!allFinite(a, b, ra, c, d, rb)) {
        throw new TypeError("createRadialGradient coordinates must be finite");
      }
      if (ra < 0 || rb < 0) throw new RangeError("createRadialGradient radii must not be negative");
      return new CanvasGradient({ Radial: { x0: a, y0: b, r0: ra, x1: c, y1: d, r1: rb } });
    }
    createConicGradient(startAngle, x, y) {
      const sa = Number(startAngle), nx = Number(x), ny = Number(y);
      if (!allFinite(sa, nx, ny)) {
        throw new TypeError("createConicGradient arguments must be finite");
      }
      return new CanvasGradient({ Conic: { start_angle: sa, x: nx, y: ny } });
    }
    createPattern(image, repetition) {
      const rep =
        repetition === null || repetition === undefined || repetition === ""
          ? "repeat"
          : String(repetition);
      if (!VALID_REPETITIONS.has(rep)) throw new SyntaxError("Invalid pattern repetition: " + rep);
      const resolved = resolveDrawableSource(image);
      if (!resolved) return null;
      const src = resolved.kind === "canvas" ? { Canvas: resolved.id } : { Image: resolved.id };
      return new CanvasPattern(src, rep);
    }

    // Line styles
    get lineWidth() { return this._state.lineWidth; }
    set lineWidth(value) {
      const n = Number(value);
      if (!Number.isFinite(n) || n <= 0) return;
      this._state.lineWidth = n;
      pushOp(this._id, { SetLineWidth: n });
    }
    get lineCap() { return this._state.lineCap; }
    set lineCap(value) {
      const s = String(value);
      if (!VALID_LINE_CAPS.has(s)) return;
      this._state.lineCap = s;
      pushOp(this._id, { SetLineCap: s });
    }
    get lineJoin() { return this._state.lineJoin; }
    set lineJoin(value) {
      const s = String(value);
      if (!VALID_LINE_JOINS.has(s)) return;
      this._state.lineJoin = s;
      pushOp(this._id, { SetLineJoin: s });
    }
    get miterLimit() { return this._state.miterLimit; }
    set miterLimit(value) {
      const n = Number(value);
      if (!Number.isFinite(n) || n <= 0) return;
      this._state.miterLimit = n;
      pushOp(this._id, { SetMiterLimit: n });
    }
    setLineDash(segments) {
      const list = [];
      for (const raw of segments) {
        const n = Number(raw);
        if (!Number.isFinite(n) || n < 0) return;
        list.push(n);
      }
      const normalized = list.length % 2 === 1 ? list.concat(list) : list;
      this._state.lineDash = normalized;
      pushOp(this._id, { SetLineDash: normalized });
    }
    getLineDash() { return this._state.lineDash.slice(); }
    get lineDashOffset() { return this._state.lineDashOffset; }
    set lineDashOffset(value) {
      const n = Number(value);
      if (!Number.isFinite(n)) return;
      this._state.lineDashOffset = n;
      pushOp(this._id, { SetLineDashOffset: n });
    }

    // Text styles & drawing
    get font() { return this._state.font; }
    set font(value) {
      const parsed = parseFontShorthand(String(value));
      if (!parsed) return;
      this._state.font = parsed.font;
      this._state.fontSizePx = parsed.sizePx;
      pushOp(this._id, { SetFont: parsed.font });
    }
    get textAlign() { return this._state.textAlign; }
    set textAlign(value) {
      const s = String(value);
      if (!VALID_TEXT_ALIGNS.has(s)) return;
      this._state.textAlign = s;
      pushOp(this._id, { SetTextAlign: s });
    }
    get textBaseline() { return this._state.textBaseline; }
    set textBaseline(value) {
      const s = String(value);
      if (!VALID_TEXT_BASELINES.has(s)) return;
      this._state.textBaseline = s;
      pushOp(this._id, { SetTextBaseline: s });
    }
    get direction() { return this._state.direction; }
    set direction(value) {
      const s = String(value);
      if (!VALID_DIRECTIONS.has(s)) return;
      this._state.direction = s;
      pushOp(this._id, { SetDirection: s === "rtl" ? "rtl" : "ltr" });
    }
    get letterSpacing() { return this._state.letterSpacing; }
    set letterSpacing(value) {
      const px = parseCssLength(value, this._state.fontSizePx);
      if (px === null) return;
      this._state.letterSpacingPx = px;
      this._state.letterSpacing = typeof value === "number" ? px + "px" : String(value).trim();
      pushOp(this._id, { SetLetterSpacing: px });
    }
    get wordSpacing() { return this._state.wordSpacing; }
    set wordSpacing(value) {
      const px = parseCssLength(value, this._state.fontSizePx);
      if (px === null) return;
      this._state.wordSpacingPx = px;
      this._state.wordSpacing = typeof value === "number" ? px + "px" : String(value).trim();
      pushOp(this._id, { SetWordSpacing: px });
    }
    get textRendering() { return this._state.textRendering; }
    set textRendering(v) { this._state.textRendering = String(v); }
    get fontKerning() { return this._state.fontKerning; }
    set fontKerning(v) { this._state.fontKerning = String(v); }
    get fontStretch() { return this._state.fontStretch; }
    set fontStretch(v) { this._state.fontStretch = String(v); }
    get fontVariantCaps() { return this._state.fontVariantCaps; }
    set fontVariantCaps(v) { this._state.fontVariantCaps = String(v); }

    fillText(text, x, y, maxWidth) {
      this._drawText("FillText", text, x, y, maxWidth);
    }
    strokeText(text, x, y, maxWidth) {
      this._drawText("StrokeText", text, x, y, maxWidth);
    }
    measureText(text) {
      const s = this._state;
      const dir = s.direction === "rtl" ? "rtl" : "ltr";
      return JSON.parse(
        host.canvasMeasureText(
          String(text), s.font, s.textAlign, s.textBaseline, dir,
          s.letterSpacingPx, s.wordSpacingPx
        )
      );
    }

    // Rectangles
    fillRect(x, y, w, h) {
      const nx = Number(x), ny = Number(y), nw = Number(w), nh = Number(h);
      if (!allFinite(nx, ny, nw, nh)) return;
      this._syncLivePaints();
      this._markDirty();
      pushOp(this._id, { FillRect: [nx, ny, nw, nh] });
    }
    strokeRect(x, y, w, h) {
      const nx = Number(x), ny = Number(y), nw = Number(w), nh = Number(h);
      if (!allFinite(nx, ny, nw, nh)) return;
      this._syncLivePaints();
      this._markDirty();
      pushOp(this._id, { StrokeRect: [nx, ny, nw, nh] });
    }
    clearRect(x, y, w, h) {
      const nx = Number(x), ny = Number(y), nw = Number(w), nh = Number(h);
      if (!allFinite(nx, ny, nw, nh)) return;
      this._markDirty();
      pushOp(this._id, { ClearRect: [nx, ny, nw, nh] });
    }

    // Paths & hit testing
    beginPath() {
      pushOp(this._id, "BeginPath");
    }
    fill(pathOrRule, maybeRule) {
      this._syncLivePaints();
      this._markDirty();
      pushOp(this._id, { Fill: parsePathAndRule(pathOrRule, maybeRule) });
    }
    stroke(path) {
      this._syncLivePaints();
      this._markDirty();
      pushOp(this._id, { Stroke: { path: path instanceof Path2D ? path._ops : null } });
    }
    clip(pathOrRule, maybeRule) {
      pushOp(this._id, { Clip: parsePathAndRule(pathOrRule, maybeRule) });
    }
    isPointInPath(a, b, c, d) {
      const hasPath = a instanceof Path2D;
      const pathJson = hasPath ? JSON.stringify(a._ops) : null;
      const x = Number(hasPath ? b : a);
      const y = Number(hasPath ? c : b);
      const rule = (hasPath ? d : c) === "evenodd" ? "evenodd" : "nonzero";
      if (!allFinite(x, y)) return false;
      flushOps();
      return Boolean(host.canvasIsPointInPath(this._id, x, y, rule, pathJson));
    }
    isPointInStroke(a, b, c) {
      const hasPath = a instanceof Path2D;
      const pathJson = hasPath ? JSON.stringify(a._ops) : null;
      const x = Number(hasPath ? b : a);
      const y = Number(hasPath ? c : b);
      if (!allFinite(x, y)) return false;
      flushOps();
      return Boolean(host.canvasIsPointInStroke(this._id, x, y, pathJson));
    }

    // Images & pixel data
    drawImage(image) {
      const resolved = resolveDrawableSource(image);
      if (!resolved) return;
      let sx = 0, sy = 0, sw = resolved.width, sh = resolved.height;
      let dx, dy, dw, dh;
      if (arguments.length === 3) {
        dx = Number(arguments[1]); dy = Number(arguments[2]);
        dw = sw; dh = sh;
      } else if (arguments.length === 5) {
        dx = Number(arguments[1]); dy = Number(arguments[2]);
        dw = Number(arguments[3]); dh = Number(arguments[4]);
      } else if (arguments.length >= 9) {
        sx = Number(arguments[1]); sy = Number(arguments[2]);
        sw = Number(arguments[3]); sh = Number(arguments[4]);
        dx = Number(arguments[5]); dy = Number(arguments[6]);
        dw = Number(arguments[7]); dh = Number(arguments[8]);
      } else {
        throw new TypeError("drawImage requires 3, 5, or 9 arguments");
      }
      if (!allFinite(sx, sy, sw, sh, dx, dy, dw, dh)) return;
      this._markDirty();
      const src = [sx, sy, sw, sh];
      const dst = [dx, dy, dw, dh];
      pushOp(
        this._id,
        resolved.kind === "canvas"
          ? { DrawCanvas: { source_id: resolved.id, src, dst } }
          : { DrawImage: { image_id: resolved.id, src, dst } }
      );
    }

    createImageData(a, b) {
      if (a && typeof a === "object" && typeof a.width === "number" && typeof a.height === "number") {
        return new ImageData(a.width, a.height);
      }
      return new ImageData(Math.abs(Math.trunc(Number(a))), Math.abs(Math.trunc(Number(b))));
    }

    getImageData(sx, sy, sw, sh) {
      let x = Math.trunc(Number(sx)), y = Math.trunc(Number(sy));
      let w = Math.trunc(Number(sw)), h = Math.trunc(Number(sh));
      if (!allFinite(x, y, w, h)) throw new TypeError("getImageData coordinates must be finite");
      if (w === 0 || h === 0) throw new RangeError("getImageData width and height must be non-zero");
      if (w < 0) { x += w; w = -w; }
      if (h < 0) { y += h; h = -h; }
      flushOps();
      const bytes = host.canvasGetImageData(this._id, x, y, w, h);
      const data =
        bytes instanceof Uint8Array
          ? new Uint8ClampedArray(bytes.buffer, bytes.byteOffset, bytes.byteLength)
          : new Uint8ClampedArray(w * h * 4);
      return new ImageData(data, w, h);
    }

    putImageData(imageData, dx, dy, dirtyX, dirtyY, dirtyWidth, dirtyHeight) {
      if (!imageData || !(imageData.data instanceof Uint8ClampedArray)) {
        throw new TypeError("putImageData requires an ImageData");
      }
      const ox = Math.trunc(Number(dx)), oy = Math.trunc(Number(dy));
      if (!allFinite(ox, oy)) return;
      const imgW = imageData.width, imgH = imageData.height;
      let sx = 0, sy = 0, sw = imgW, sh = imgH;
      if (arguments.length >= 7) {
        sx = Math.trunc(Number(dirtyX)); sy = Math.trunc(Number(dirtyY));
        sw = Math.trunc(Number(dirtyWidth)); sh = Math.trunc(Number(dirtyHeight));
        if (!allFinite(sx, sy, sw, sh)) return;
        if (sw < 0) { sx += sw; sw = -sw; }
        if (sh < 0) { sy += sh; sh = -sh; }
        const x0 = Math.max(0, sx), y0 = Math.max(0, sy);
        sw = Math.min(imgW, sx + sw) - x0;
        sh = Math.min(imgH, sy + sh) - y0;
        sx = x0;
        sy = y0;
      }
      if (sw <= 0 || sh <= 0) return;

      let slice;
      if (sx === 0 && sy === 0 && sw === imgW && sh === imgH) {
        slice = imageData.data;
      } else {
        slice = new Uint8ClampedArray(sw * sh * 4);
        const rowBytes = sw * 4;
        for (let row = 0; row < sh; row++) {
          const srcOff = ((sy + row) * imgW + sx) * 4;
          slice.set(imageData.data.subarray(srcOff, srcOff + rowBytes), row * rowBytes);
        }
      }

      flushOps();
      host.canvasPutImageData(this._id, ox + sx, oy + sy, sw, sh, (slice instanceof Uint8Array ? slice : new Uint8Array(slice.buffer, slice.byteOffset, slice.byteLength)));
      lastTargetId = this._id;
      this._markDirty();
    }

    drawFocusIfNeeded() {}
  }
  Object.assign(CanvasRenderingContext2D.prototype, pathBuilders);

  // ---- Canvas readback, encoding & HTMLCanvasElement hooks -----------------

  function readBackPixels(canvas, needed) {
    if (
      !canvas._pixelsDirty &&
      canvas._pixelsCache instanceof Uint8ClampedArray &&
      canvas._pixelsCache.length === needed
    ) {
      return canvas._pixelsCache;
    }
    flushOps();
    const bytes = host.canvasReadPixels(canvas._beeCanvasId);
    canvas._pixelsCache =
      bytes instanceof Uint8Array && bytes.length === needed
        ? new Uint8ClampedArray(bytes.buffer, bytes.byteOffset, bytes.byteLength)
        : new Uint8ClampedArray(needed);
    canvas._pixelsDirty = false;
    return canvas._pixelsCache;
  }

  function normalizeEncodeMime(type) {
    const raw = typeof type === "string" ? type.trim().toLowerCase() : "image/png";
    if (raw === "image/jpeg" || raw === "image/jpg") return "image/jpeg";
    if (raw === "image/webp") return "image/webp";
    return "image/png";
  }

  function encodeCanvas(canvas, type, quality) {
    const w = canvas._width ?? canvas.width ?? 0;
    const h = canvas._height ?? canvas.height ?? 0;
    if (w <= 0 || h <= 0 || !canvas._beeCanvasId) return null;
    const mime = normalizeEncodeMime(type);
    const q =
      typeof quality === "number" && Number.isFinite(quality) && quality >= 0 && quality <= 1
        ? quality
        : 0.92;
    flushOps();
    const bytes = host.canvasEncodeImage(canvas._beeCanvasId, mime, q);
    if (!(bytes instanceof Uint8Array) || bytes.length === 0) return null;
    return { mime, bytes };
  }

  function installCanvasDimension(proto, prop, field, origDesc) {
    Object.defineProperty(proto, prop, {
      configurable: true,
      enumerable: true,
      get() {
        return origDesc ? origDesc.get.call(this) : this[field];
      },
      set(value) {
        const n = Math.max(0, Math.trunc(Number(value) || 0));
        if (this._beeCanvasId) {
          this._suppressPixelRead = true;
          try {
            if (origDesc) origDesc.set.call(this, n);
            else this[field] = n;
          } finally {
            this._suppressPixelRead = false;
          }
          this._beeCtx2d?._onResize(this._width, this._height);
        } else if (origDesc) {
          origDesc.set.call(this, n);
        } else {
          this[field] = n;
        }
      },
    });
  }

  const CanvasCtor = globalThis.HTMLCanvasElement;
  if (CanvasCtor?.prototype) {
    const proto = CanvasCtor.prototype;
    const origSetAttr = proto.setAttribute;
    const origGetAttr = proto.getAttribute;

    installCanvasDimension(proto, "width", "_width", Object.getOwnPropertyDescriptor(proto, "width"));
    installCanvasDimension(
      proto, "height", "_height", Object.getOwnPropertyDescriptor(proto, "height")
    );

    proto.setAttribute = function setAttribute(name, value) {
      const lower = String(name).toLowerCase();
      if (lower === "width") this.width = value;
      else if (lower === "height") this.height = value;
      if (origSetAttr) return origSetAttr.call(this, name, value);
    };

    proto.getAttribute = function getAttribute(name) {
      const lower = String(name).toLowerCase();
      if (lower === "width") return String(this._width);
      if (lower === "height") return String(this._height);
      return origGetAttr ? origGetAttr.call(this, name) : null;
    };

    proto._ensurePixels = function _ensurePixels() {
      const needed = this._width * this._height * 4;
      if (!this._beeCanvasId) {
        if (this._pixels === null || this._pixels.length !== needed) {
          this._pixels = new Uint8ClampedArray(needed);
        }
        return this._pixels;
      }
      return readBackPixels(this, needed);
    };

    const origGetContext = proto.getContext;
    proto.getContext = function getContext(type, attributes) {
      if (String(type).toLowerCase() !== "2d") return origGetContext ? origGetContext.call(this, type, attributes) : null;
      if (this._beeCtx2d) return this._beeCtx2d;

      const id = host.canvasAlloc();
      this._beeCanvasId = id;
      this._pixelsCache = null;
      this._pixelsDirty = true;
      this._suppressPixelRead = false;

      // Replace BevyCanvas's own _pixels field with a lazy getter so
      // THREE.CanvasTexture triggers readback without slowing 2D-only scripts.
      Object.defineProperty(this, "_pixels", {
        configurable: true,
        enumerable: false,
        get() {
          return this._suppressPixelRead ? null : this._ensurePixels();
        },
        set(v) {
          this._pixelsCache = v;
          this._pixelsDirty = false;
        },
      });

      pushOp(id, { Resize: { width: this._width, height: this._height } });
      const ctx = new CanvasRenderingContext2D(this, id, attributes);
      this._beeCtx2d = ctx;
      this._ctx2d = ctx;
      return ctx;
    };

    proto.toDataURL = function toDataURL(type, quality) {
      const encoded = encodeCanvas(this, type, quality);
      return encoded ? `data:${encoded.mime};base64,${bytesToBase64(encoded.bytes)}` : "data:,";
    };

    proto.toBlob = function toBlob(callback, type, quality) {
      if (typeof callback !== "function") return;
      const encoded = encodeCanvas(this, type, quality);
      queueMicrotask(() => {
        callback(
          encoded ? new globalThis.Blob([encoded.bytes], { type: encoded.mime }) : null
        );
      });
    };
  }

  // ---- OffscreenCanvas -----------------------------------------------------

  class OffscreenCanvas {
    constructor(width, height) {
      this._width = Math.max(0, Math.trunc(Number(width) || 0));
      this._height = Math.max(0, Math.trunc(Number(height) || 0));
      this._beeCanvasId = 0;
      this._beeCtx2d = null;
      this._pixelsCache = null;
      this._pixelsDirty = true;
      this._canvasVersion = 0;
    }
    get width() { return this._width; }
    set width(value) {
      this._width = Math.max(0, Math.trunc(Number(value) || 0));
      this._beeCtx2d?._onResize(this._width, this._height);
    }
    get height() { return this._height; }
    set height(value) {
      this._height = Math.max(0, Math.trunc(Number(value) || 0));
      this._beeCtx2d?._onResize(this._width, this._height);
    }
    getContext(type, attributes) {
      if (String(type).toLowerCase() !== "2d") return null;
      if (this._beeCtx2d) return this._beeCtx2d;
      const id = host.canvasAlloc();
      this._beeCanvasId = id;
      pushOp(id, { Resize: { width: this._width, height: this._height } });
      this._beeCtx2d = new CanvasRenderingContext2D(this, id, attributes);
      return this._beeCtx2d;
    }
    _ensurePixels() {
      const needed = this._width * this._height * 4;
      return this._beeCanvasId ? readBackPixels(this, needed) : new Uint8ClampedArray(needed);
    }
    transferToImageBitmap() {
      return {
        _isImageBitmap: true,
        width: this._width,
        height: this._height,
        _pixels: new Uint8ClampedArray(this._ensurePixels()),
        close() { this._pixels = null; },
      };
    }
    convertToBlob(options = {}) {
      const encoded = encodeCanvas(this, options.type, options.quality);
      if (!encoded) return Promise.reject(new Error("OffscreenCanvas is empty"));
      return Promise.resolve(new globalThis.Blob([encoded.bytes], { type: encoded.mime }));
    }
  }

  // ---- Element.prototype.isConnected & ResizeObserver ----------------------

  const ElemProto = globalThis.Element?.prototype;
  if (ElemProto && !("isConnected" in ElemProto)) {
    Object.defineProperty(ElemProto, "isConnected", {
      configurable: true,
      get() {
        for (let cur = this; cur; cur = cur.parentNode) {
          if (cur === globalThis.document) return true;
        }
        return false;
      },
    });
  }

  const activeResizeObservers = new Set();

  class ResizeObserver {
    constructor(callback) {
      if (typeof callback !== "function") {
        throw new TypeError("ResizeObserver callback must be a function");
      }
      this._callback = callback;
      this._targets = new Map();
    }
    observe(target) {
      if (!target || typeof target !== "object" || this._targets.has(target)) return;
      this._targets.set(target, null);
      activeResizeObservers.add(this);
      queueMicrotask(() => this._poll());
    }
    unobserve(target) {
      this._targets.delete(target);
      if (this._targets.size === 0) activeResizeObservers.delete(this);
    }
    disconnect() {
      this._targets.clear();
      activeResizeObservers.delete(this);
    }
    _poll() {
      if (this._targets.size === 0) return;
      const entries = [];
      const dpr = globalThis.devicePixelRatio || 1;
      for (const [target, prev] of this._targets) {
        const rect =
          typeof target.getBoundingClientRect === "function"
            ? target.getBoundingClientRect()
            : { x: 0, y: 0, left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 };
        if (prev && prev.width === rect.width && prev.height === rect.height) continue;
        this._targets.set(target, { width: rect.width, height: rect.height });
        entries.push({
          target,
          contentRect: {
            x: 0, y: 0, left: 0, top: 0,
            right: rect.width, bottom: rect.height,
            width: rect.width, height: rect.height,
          },
          borderBoxSize: [{ inlineSize: rect.width, blockSize: rect.height }],
          contentBoxSize: [{ inlineSize: rect.width, blockSize: rect.height }],
          devicePixelContentBoxSize: [
            { inlineSize: Math.round(rect.width * dpr), blockSize: Math.round(rect.height * dpr) },
          ],
        });
      }
      if (entries.length > 0) this._callback(entries, this);
    }
  }

  // ---- Frame-end flush & DOM layout discovery ------------------------------

  let hadPublishedLayout = false;
  let lastLayoutJson = "";

  function resolvePageBackground() {
    const getStyle = globalThis.getComputedStyle;
    const doc = globalThis.document;
    if (!doc || typeof getStyle !== "function") return null;
    for (const el of [doc.body, doc.documentElement]) {
      if (!el) continue;
      const bg = getStyle(el)?.backgroundColor;
      if (typeof bg === "string" && bg.trim() && bg !== "transparent") {
        const rgba = parseColor(bg);
        if (rgba && rgba[3] > 0) return rgba;
      }
    }
    return null;
  }

  function collectVisibleCanvases(node, layers, canvases) {
    if (!node || node.nodeType !== 1) return;
    const style = globalThis.getComputedStyle?.(node);
    if (style?.display === "none") return;

    if (node._beeCanvasId > 0) {
      const vis = style?.visibility;
      const opacityRaw = style?.opacity;
      const opacity =
        opacityRaw === "" || opacityRaw === undefined
          ? 1
          : Math.max(0, Math.min(1, Number(opacityRaw)));
      if (vis !== "hidden" && vis !== "collapse" && Number.isFinite(opacity) && opacity > 0) {
        const rect = node.getBoundingClientRect();
        if (node._width > 0 && node._height > 0 && rect.width > 0 && rect.height > 0) {
          const zRaw = style?.zIndex;
          const z = zRaw && zRaw !== "auto" ? parseInt(zRaw, 10) : 0;
          layers.push({
            id: node._beeCanvasId,
            pixel_width: node._width,
            pixel_height: node._height,
            left: rect.left,
            top: rect.top,
            width: rect.width,
            height: rect.height,
            z_index: Number.isFinite(z) ? z : 0,
            opacity,
          });
          canvases.push(node);
        }
      }
    }

    const children = node.childNodes;
    if (children) {
      for (let i = 0; i < children.length; i++) {
        collectVisibleCanvases(children[i], layers, canvases);
      }
    }
  }

  function flushCanvasFrame() {
    for (const obs of activeResizeObservers) obs._poll();
    flushOps();

    const body = globalThis.document?.body;
    const layers = [];
    const canvases = [];
    if (body) collectVisibleCanvases(body, layers, canvases);

    if (layers.length > 0) {
      const json = JSON.stringify({ background: resolvePageBackground(), layers });
      if (json !== lastLayoutJson) {
        host.canvasLayout(json);
        lastLayoutJson = json;
      }
      hadPublishedLayout = true;
      host.setPointerTarget?.(canvases[canvases.length - 1]);
    } else if (hadPublishedLayout) {
      host.canvasLayout(JSON.stringify({ background: null, layers: [] }));
      lastLayoutJson = "";
      hadPublishedLayout = false;
    }
  }

  host.addFrameEndCallback?.(flushCanvasFrame);
  globalThis.__bee_canvas_flush = flushCanvasFrame;

  // ---- Minimal Intl.NumberFormat fallback (for charting libraries) ---------

  if (typeof globalThis.Intl?.NumberFormat !== "function") {
    const CURRENCY_SYMBOLS = {
      USD: "$", EUR: "€", GBP: "£", JPY: "¥", CNY: "¥", KRW: "₩", INR: "₹",
    };

    class NumberFormat {
      constructor(locales, options = {}) {
        this._locale = Array.isArray(locales) ? (locales[0] || "en-US") : (locales || "en-US");
        this._style = options.style ?? "decimal";
        this._currency = options.currency ? String(options.currency).toUpperCase() : undefined;
        this._notation = options.notation ?? "standard";
        this._useGrouping = options.useGrouping !== false;
        this._minInt = Math.max(1, Math.trunc(options.minimumIntegerDigits ?? 1));
        const defaultMinFrac = this._style === "currency" ? 2 : 0;
        const defaultMaxFrac = this._style === "percent" ? 0 : this._style === "currency" ? 2 : 3;
        this._minFrac = Math.max(
          0, Math.min(20, Math.trunc(options.minimumFractionDigits ?? defaultMinFrac))
        );
        this._maxFrac = Math.max(
          this._minFrac,
          Math.min(20, Math.trunc(options.maximumFractionDigits ?? Math.max(defaultMaxFrac, this._minFrac)))
        );
      }
      format(value) {
        let num = Number(value);
        if (Number.isNaN(num)) return "NaN";
        if (!Number.isFinite(num)) return num < 0 ? "-∞" : "∞";
        const neg = num < 0 || Object.is(num, -0);
        num = Math.abs(num);

        let suffix = "";
        if (this._style === "percent") {
          num *= 100;
          suffix = "%";
        } else if (this._notation === "compact") {
          if (num >= 1e12) { num /= 1e12; suffix = "T"; }
          else if (num >= 1e9) { num /= 1e9; suffix = "B"; }
          else if (num >= 1e6) { num /= 1e6; suffix = "M"; }
          else if (num >= 1e3) { num /= 1e3; suffix = "K"; }
        }

        let [intPart, fracPart = ""] = num.toFixed(this._maxFrac).split(".");
        if (intPart.length < this._minInt) intPart = intPart.padStart(this._minInt, "0");
        while (fracPart.length > this._minFrac && fracPart.endsWith("0")) {
          fracPart = fracPart.slice(0, -1);
        }
        if (this._useGrouping && intPart.length > 3) {
          intPart = intPart.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
        }

        let body = fracPart ? intPart + "." + fracPart : intPart;
        if (this._style === "currency" && this._currency) {
          body = (CURRENCY_SYMBOLS[this._currency] ?? this._currency + " ") + body;
        }
        return (neg ? "-" : "") + body + suffix;
      }
      resolvedOptions() {
        return {
          locale: this._locale,
          style: this._style,
          currency: this._currency,
          notation: this._notation,
          useGrouping: this._useGrouping,
          minimumIntegerDigits: this._minInt,
          minimumFractionDigits: this._minFrac,
          maximumFractionDigits: this._maxFrac,
        };
      }
    }

    globalThis.Intl = globalThis.Intl ?? {};
    globalThis.Intl.NumberFormat = NumberFormat;
    Number.prototype.toLocaleString = function toLocaleString(locales, options) {
      return new NumberFormat(locales, options).format(this);
    };
  }

  // ---- Install globals -----------------------------------------------------

  Object.assign(globalThis, {
    CanvasRenderingContext2D,
    CanvasGradient,
    CanvasPattern,
    Path2D,
    ImageData,
    DOMMatrixReadOnly,
    DOMMatrix,
    WebKitCSSMatrix: DOMMatrix,
    OffscreenCanvas,
    ResizeObserver,
  });
})();
