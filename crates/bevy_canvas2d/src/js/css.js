// Canvas 2D command queue, CSS color/length/font parsers, and `ctx.filter` parser.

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

