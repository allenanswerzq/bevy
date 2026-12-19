// CanvasGradient, CanvasPattern, image upload cache, and CanvasRenderingContext2D.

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
    if (source._bevyCanvasId > 0) {
      const w = source._width ?? source.width ?? 0;
      const h = source._height ?? source.height ?? 0;
      return w > 0 && h > 0 ? { kind: "canvas", id: source._bevyCanvasId, width: w, height: h } : null;
    }
    if (typeof source._ensurePixels === "function") source._ensurePixels();
    const pixels = source._data || source._pixels;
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

