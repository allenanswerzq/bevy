// Registers the HTML5 `"2d"` context provider on `globalThis.__bevyCanvasContexts`
// and exposes `toDataURL`, `toBlob`, `convertToBlob`, `transferToImageBitmap`, and
// `_readRgba8` without leaking internal host globals.

  function readBackPixels(canvas, needed) {
    if (
      !canvas._pixelsDirty &&
      canvas._pixelsCache instanceof Uint8ClampedArray &&
      canvas._pixelsCache.length === needed
    ) {
      return canvas._pixelsCache;
    }
    flushOps();
    const bytes = host.canvasReadPixels(canvas._bevyCanvasId);
    canvas._pixelsCache =
      bytes instanceof Uint8Array && bytes.length === needed
        ? new Uint8ClampedArray(bytes.buffer, bytes.byteOffset, bytes.byteLength)
        : new Uint8ClampedArray(needed);
    canvas._pixelsDirty = false;
    return canvas._pixelsCache;
  }

  function bytesToBase64(bytes) {
    let bin = "";
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return globalThis.btoa(bin);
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
    if (w <= 0 || h <= 0 || !canvas._bevyCanvasId) return null;
    const mime = normalizeEncodeMime(type);
    const q =
      typeof quality === "number" && Number.isFinite(quality) && quality >= 0 && quality <= 1
        ? quality
        : 0.92;
    flushOps();
    const bytes = host.canvasEncodeImage(canvas._bevyCanvasId, mime, q);
    if (!(bytes instanceof Uint8Array) || bytes.length === 0) return null;
    return { mime, bytes };
  }

  function ensureCanvasPixels(canvas) {
    const needed = canvas._width * canvas._height * 4;
    if (!canvas._bevyCanvasId) {
      if (!(canvas._pixelsCache instanceof Uint8ClampedArray) || canvas._pixelsCache.length !== needed) {
        canvas._pixelsCache = new Uint8ClampedArray(needed);
      }
      return canvas._pixelsCache;
    }
    return readBackPixels(canvas, needed);
  }

  function create2dContext(canvas, attributes) {
    const id = host.canvasAlloc();
    canvas._bevyCanvasId = id;
    canvas._pixelsCache = null;
    canvas._pixelsDirty = true;

    pushOp(id, { Resize: { width: canvas._width, height: canvas._height } });
    const ctx = new CanvasRenderingContext2D(canvas, id, attributes);

    if (Array.isArray(canvas._resizeHooks)) {
      canvas._resizeHooks.push((w, h) => ctx._onResize(w, h));
    }
    return ctx;
  }

  // Register on `bevy_js`'s pluggable canvas context table.
  globalThis.__bevyCanvasContexts = globalThis.__bevyCanvasContexts || Object.create(null);
  globalThis.__bevyCanvasContexts["2d"] = create2dContext;

  const CanvasProto = globalThis.HTMLCanvasElement?.prototype;
  if (CanvasProto) {
    CanvasProto._ensurePixels = function _ensurePixels() {
      return ensureCanvasPixels(this);
    };
    CanvasProto._readRgba8 = function _readRgba8() {
      const pixels = ensureCanvasPixels(this);
      return new Uint8Array(pixels.buffer, pixels.byteOffset, pixels.byteLength);
    };
    CanvasProto.toDataURL = function toDataURL(type, quality) {
      const encoded = encodeCanvas(this, type, quality);
      return encoded ? `data:${encoded.mime};base64,${bytesToBase64(encoded.bytes)}` : "data:,";
    };
    CanvasProto.toBlob = function toBlob(callback, type, quality) {
      if (typeof callback !== "function") return;
      const encoded = encodeCanvas(this, type, quality);
      globalThis.queueMicrotask(() => {
        callback(encoded ? new globalThis.Blob([encoded.bytes], { type: encoded.mime }) : null);
      });
    };
    CanvasProto.convertToBlob = function convertToBlob(options = {}) {
      const encoded = encodeCanvas(this, options.type, options.quality);
      if (!encoded) return Promise.reject(new Error("Canvas is empty"));
      return Promise.resolve(new globalThis.Blob([encoded.bytes], { type: encoded.mime }));
    };
    CanvasProto.transferToImageBitmap = function transferToImageBitmap() {
      return new globalThis.ImageBitmap(this._width, this._height, this._readRgba8().slice());
    };
  }

  Object.assign(globalThis, {
    CanvasRenderingContext2D,
    CanvasGradient,
    CanvasPattern,
    Path2D,
    DOMMatrixReadOnly,
    DOMMatrix,
    WebKitCSSMatrix: DOMMatrix,
  });

  return { flush: flushOps };
