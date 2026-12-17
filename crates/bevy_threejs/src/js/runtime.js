// Web-platform globals for running unmodified three.js r187 (WebGPURenderer, TSL,
// GLTFLoader, HDRLoader, TextureLoader, OrbitControls) and ThreeRT scripts inside Bevy.
(function () {
  const g = globalThis;
  const sys = g.__native_sys;

  // Workaround QuickJS-NG rope-string Map hashing bug: flatten long string keys before Map/Set hashes them.
  const _flatKey = (k) => {
    if (typeof k === "string" && k.length > 16) k.charCodeAt(k.length - 1);
    return k;
  };
  for (const M of [Map, Set]) {
    for (const m of ["get", "has", "delete"]) {
      const orig = M.prototype[m];
      if (orig) M.prototype[m] = function (k) { return orig.call(this, _flatKey(k)); };
    }
    const origSet = M.prototype.set;
    if (origSet) M.prototype.set = function (k, v) { return origSet.call(this, _flatKey(k), v); };
    const origAdd = M.prototype.add;
    if (origAdd) M.prototype.add = function (k) { return origAdd.call(this, _flatKey(k)); };
  }

  // --- Console ---
  function fmtArgs(args) {
    return args
      .map((a) => {
        if (typeof a === "string") return a;
        if (a instanceof Error) return a.stack || `${a.name}: ${a.message}`;
        try {
          return JSON.stringify(a);
        } catch {
          return String(a);
        }
      })
      .join(" ");
  }
  g.console = {
    log: (...a) => sys.log(0, fmtArgs(a)),
    info: (...a) => sys.log(0, fmtArgs(a)),
    debug: (...a) => sys.log(0, fmtArgs(a)),
    warn: (...a) => sys.log(1, fmtArgs(a)),
    error: (...a) => sys.log(2, fmtArgs(a)),
    assert: (cond, ...a) => {
      if (!cond) sys.log(2, "Assertion failed: " + fmtArgs(a));
    },
    time: () => {},
    timeEnd: () => {},
    group: () => {},
    groupEnd: () => {},
  };

  // --- Performance ---
  const t0 = sys.nowMs();
  g.performance = {
    now: () => sys.nowMs() - t0,
    timeOrigin: t0,
  };

  // --- Events ---
  class Event {
    constructor(type, init = {}) {
      this.type = String(type);
      this.bubbles = !!init.bubbles;
      this.cancelable = !!init.cancelable;
      this.defaultPrevented = false;
      this.target = null;
      this.currentTarget = null;
      this.timeStamp = g.performance.now();
    }
    preventDefault() {
      if (this.cancelable) this.defaultPrevented = true;
    }
    stopPropagation() {}
    stopImmediatePropagation() {}
  }
  class CustomEvent extends Event {
    constructor(type, init = {}) {
      super(type, init);
      this.detail = init.detail ?? null;
    }
  }
  class UIEvent extends Event {
    constructor(type, init = {}) {
      super(type, init);
      this.view = g.window || null;
      this.detail = init.detail ?? 0;
    }
  }
  class MouseEvent extends UIEvent {
    constructor(type, init = {}) {
      super(type, init);
      this.clientX = init.clientX ?? 0;
      this.clientY = init.clientY ?? 0;
      this.pageX = init.pageX ?? this.clientX;
      this.pageY = init.pageY ?? this.clientY;
      this.offsetX = init.offsetX ?? this.clientX;
      this.offsetY = init.offsetY ?? this.clientY;
      this.movementX = init.movementX ?? 0;
      this.movementY = init.movementY ?? 0;
      this.button = init.button ?? 0;
      this.buttons = init.buttons ?? 0;
      this.ctrlKey = !!init.ctrlKey;
      this.shiftKey = !!init.shiftKey;
      this.altKey = !!init.altKey;
      this.metaKey = !!init.metaKey;
    }
  }
  class PointerEvent extends MouseEvent {
    constructor(type, init = {}) {
      super(type, init);
      this.pointerId = init.pointerId ?? 1;
      this.pointerType = init.pointerType ?? "mouse";
      this.isPrimary = init.isPrimary ?? true;
      this.width = init.width ?? 1;
      this.height = init.height ?? 1;
      this.pressure = init.pressure ?? (this.buttons ? 0.5 : 0);
    }
  }
  class WheelEvent extends MouseEvent {
    constructor(type, init = {}) {
      super(type, init);
      this.deltaX = init.deltaX ?? 0;
      this.deltaY = init.deltaY ?? 0;
      this.deltaZ = init.deltaZ ?? 0;
      this.deltaMode = init.deltaMode ?? 0;
    }
  }
  class KeyboardEvent extends UIEvent {
    constructor(type, init = {}) {
      super(type, init);
      this.key = init.key ?? "";
      this.code = init.code ?? "";
      this.repeat = !!init.repeat;
      this.ctrlKey = !!init.ctrlKey;
      this.shiftKey = !!init.shiftKey;
      this.altKey = !!init.altKey;
      this.metaKey = !!init.metaKey;
    }
  }
  class EventTarget {
    constructor() {
      this._listeners = new Map();
    }
    addEventListener(type, fn) {
      if (typeof fn !== "function") return;
      let list = this._listeners.get(type);
      if (!list) {
        list = [];
        this._listeners.set(type, list);
      }
      if (!list.includes(fn)) list.push(fn);
    }
    removeEventListener(type, fn) {
      const list = this._listeners.get(type);
      if (!list) return;
      const idx = list.indexOf(fn);
      if (idx >= 0) list.splice(idx, 1);
    }
    dispatchEvent(ev) {
      if (!ev.target) ev.target = this;
      ev.currentTarget = this;
      const list = this._listeners.get(ev.type);
      if (list) {
        for (const fn of list.slice()) fn.call(this, ev);
      }
      const onFn = this["on" + ev.type];
      if (typeof onFn === "function") onFn.call(this, ev);
      return !ev.defaultPrevented;
    }
  }
  class DOMException extends Error {
    constructor(message = "", name = "Error") {
      super(message);
      this.name = name;
    }
  }
  g.Event = Event;
  g.CustomEvent = CustomEvent;
  g.UIEvent = UIEvent;
  g.MouseEvent = MouseEvent;
  g.PointerEvent = PointerEvent;
  g.WheelEvent = WheelEvent;
  g.KeyboardEvent = KeyboardEvent;
  g.EventTarget = EventTarget;
  g.DOMException = DOMException;

  class AbortSignal extends EventTarget {
    constructor() { super(); this.aborted = false; this.reason = undefined; }
    throwIfAborted() { if (this.aborted) throw this.reason ?? new DOMException("Aborted", "AbortError"); }
    static abort(reason) { const s = new AbortSignal(); s.aborted = true; s.reason = reason; return s; }
  }
  class AbortController {
    constructor() { this.signal = new AbortSignal(); }
    abort(reason) {
      if (this.signal.aborted) return;
      this.signal.aborted = true;
      this.signal.reason = reason ?? new DOMException("Aborted", "AbortError");
      this.signal.dispatchEvent(new Event("abort"));
    }
  }
  g.AbortSignal = AbortSignal;
  g.AbortController = AbortController;

  // --- Timers & rAF ---
  let nextId = 1;
  const rafQueue = new Map();
  const timers = new Map();

  g.requestAnimationFrame = (cb) => {
    const id = nextId++;
    rafQueue.set(id, cb);
    return id;
  };
  g.cancelAnimationFrame = (id) => {
    rafQueue.delete(id);
  };
  g.setTimeout = (cb, ms = 0, ...args) => {
    const id = nextId++;
    timers.set(id, { cb, args, due: g.performance.now() + Math.max(0, Number(ms) || 0) });
    return id;
  };
  g.clearTimeout = (id) => {
    timers.delete(id);
  };
  g.setInterval = g.setTimeout;
  g.clearInterval = g.clearTimeout;
  if (typeof g.queueMicrotask !== "function") {
    g.queueMicrotask = (fn) => Promise.resolve().then(fn);
  }

  // --- Base64 & TextEncoder/TextDecoder ---
  const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  g.btoa = (str) => {
    let out = "";
    for (let i = 0; i < str.length; i += 3) {
      const a = str.charCodeAt(i);
      const b = i + 1 < str.length ? str.charCodeAt(i + 1) : 0;
      const c = i + 2 < str.length ? str.charCodeAt(i + 2) : 0;
      const n = (a << 16) | (b << 8) | c;
      out += B64[(n >> 18) & 63] + B64[(n >> 12) & 63];
      out += i + 1 < str.length ? B64[(n >> 6) & 63] : "=";
      out += i + 2 < str.length ? B64[n & 63] : "=";
    }
    return out;
  };
  g.atob = (str) => {
    const s = String(str).replace(/[\s=]+/g, "");
    let out = "";
    for (let i = 0; i < s.length; i += 4) {
      const n =
        (B64.indexOf(s[i]) << 18) |
        (B64.indexOf(s[i + 1]) << 12) |
        ((i + 2 < s.length ? B64.indexOf(s[i + 2]) : 0) << 6) |
        (i + 3 < s.length ? B64.indexOf(s[i + 3]) : 0);
      out += String.fromCharCode((n >> 16) & 255);
      if (i + 2 < s.length) out += String.fromCharCode((n >> 8) & 255);
      if (i + 3 < s.length) out += String.fromCharCode(n & 255);
    }
    return out;
  };
  class TextEncoder {
    encode(str = "") {
      const bytes = [];
      for (let i = 0; i < str.length; i++) {
        let c = str.charCodeAt(i);
        if (c < 0x80) bytes.push(c);
        else if (c < 0x800) bytes.push(0xc0 | (c >> 6), 0x80 | (c & 0x3f));
        else if (c >= 0xd800 && c <= 0xdbff && i + 1 < str.length) {
          const c2 = str.charCodeAt(++i);
          const cp = 0x10000 + (((c & 0x3ff) << 10) | (c2 & 0x3ff));
          bytes.push(
            0xf0 | (cp >> 18),
            0x80 | ((cp >> 12) & 0x3f),
            0x80 | ((cp >> 6) & 0x3f),
            0x80 | (cp & 0x3f)
          );
        } else {
          bytes.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 0x3f), 0x80 | (c & 0x3f));
        }
      }
      return new Uint8Array(bytes);
    }
  }
  class TextDecoder {
    decode(buf) {
      if (!buf) return "";
      const u =
        buf instanceof Uint8Array
          ? buf
          : new Uint8Array(buf.buffer || buf, buf.byteOffset || 0, buf.byteLength || buf.length || 0);
      let out = "";
      for (let i = 0; i < u.length; ) {
        const b0 = u[i++];
        if (b0 < 0x80) out += String.fromCharCode(b0);
        else if ((b0 & 0xe0) === 0xc0) out += String.fromCharCode(((b0 & 0x1f) << 6) | (u[i++] & 0x3f));
        else if ((b0 & 0xf0) === 0xe0)
          out += String.fromCharCode(((b0 & 0x0f) << 12) | ((u[i++] & 0x3f) << 6) | (u[i++] & 0x3f));
        else {
          const cp =
            (((b0 & 0x07) << 18) | ((u[i++] & 0x3f) << 12) | ((u[i++] & 0x3f) << 6) | (u[i++] & 0x3f)) -
            0x10000;
          out += String.fromCharCode(0xd800 + (cp >> 10), 0xdc00 + (cp & 0x3ff));
        }
      }
      return out;
    }
  }
  g.TextEncoder = TextEncoder;
  g.TextDecoder = TextDecoder;

  // --- Blob, URL, Headers, Response, fetch ---
  class Blob {
    constructor(parts = [], options = {}) {
      this.type = String(options.type || "").toLowerCase();
      const chunks = [];
      let total = 0;
      const enc = new TextEncoder();
      for (const p of parts) {
        let u;
        if (p instanceof Blob) u = p._bytes;
        else if (p instanceof ArrayBuffer) u = new Uint8Array(p);
        else if (ArrayBuffer.isView(p)) u = new Uint8Array(p.buffer, p.byteOffset, p.byteLength);
        else u = enc.encode(String(p));
        chunks.push(u);
        total += u.byteLength;
      }
      const out = new Uint8Array(total);
      let off = 0;
      for (const c of chunks) {
        out.set(c, off);
        off += c.byteLength;
      }
      this._bytes = out;
      this.size = total;
    }
    arrayBuffer() {
      return Promise.resolve(this._bytes.buffer.slice(this._bytes.byteOffset, this._bytes.byteOffset + this._bytes.byteLength));
    }
    bytes() {
      return Promise.resolve(this._bytes.slice());
    }
    text() {
      return Promise.resolve(new TextDecoder().decode(this._bytes));
    }
    slice(start = 0, end = this.size, contentType = "") {
      return new Blob([this._bytes.slice(start, end)], { type: contentType });
    }
  }
  g.Blob = Blob;

  const blobStore = new Map();
  let nextBlobId = 1;

  class URL {
    constructor(url, base) {
      let s = String(url);
      if (base && !/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(s)) {
        const b = String(base);
        const idx = b.lastIndexOf("/");
        s = (idx >= 0 ? b.slice(0, idx + 1) : "") + s.replace(/^\.\//, "");
      }
      this.href = s;
      const m = /^([a-zA-Z][a-zA-Z0-9+.-]*:)(?:\/\/([^/?#]*))?([^?#]*)(\?[^#]*)?(#.*)?$/.exec(s);
      this.protocol = m ? m[1] : "";
      this.host = m && m[2] ? m[2] : "";
      this.hostname = this.host.split(":")[0];
      this.pathname = m && m[3] ? m[3] : s;
      this.search = m && m[4] ? m[4] : "";
      this.hash = m && m[5] ? m[5] : "";
      this.origin = this.protocol && this.host ? `${this.protocol}//${this.host}` : "null";
    }
    toString() { return this.href; }
    static createObjectURL(blob) {
      const id = `blob:bevy-threejs/${nextBlobId++}`;
      blobStore.set(id, blob);
      return id;
    }
    static revokeObjectURL(url) {
      blobStore.delete(String(url));
    }
  }
  g.URL = URL;

  class Headers {
    constructor(init = {}) {
      this._m = new Map();
      if (init && typeof init === "object") {
        for (const [k, v] of Object.entries(init)) this._m.set(k.toLowerCase(), String(v));
      }
    }
    get(k) { return this._m.get(String(k).toLowerCase()) ?? null; }
    set(k, v) { this._m.set(String(k).toLowerCase(), String(v)); }
    has(k) { return this._m.has(String(k).toLowerCase()); }
    forEach(cb) { this._m.forEach((v, k) => cb(v, k, this)); }
  }
  g.Headers = Headers;

  class Response {
    constructor(bytes, init = {}) {
      this._bytes = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes || 0);
      this.status = init.status ?? 200;
      this.ok = this.status >= 200 && this.status < 300;
      this.statusText = init.statusText ?? (this.ok ? "OK" : "Not Found");
      this.url = init.url ?? "";
      this.headers = new Headers(init.headers || {});
      if (!this.headers.has("content-length")) {
        this.headers.set("content-length", String(this._bytes.byteLength));
      }
      this.bodyUsed = false;
      const bytesRef = this._bytes;
      this.body = {
        getReader: () => {
          let sent = false;
          return {
            read: () => {
              if (!sent) {
                sent = true;
                return Promise.resolve({ value: bytesRef, done: false });
              }
              return Promise.resolve({ value: undefined, done: true });
            },
            cancel: () => Promise.resolve(),
            releaseLock: () => {},
          };
        },
      };
    }
    arrayBuffer() {
      return Promise.resolve(this._bytes.buffer.slice(this._bytes.byteOffset, this._bytes.byteOffset + this._bytes.byteLength));
    }
    text() {
      return Promise.resolve(new TextDecoder().decode(this._bytes));
    }
    json() {
      return this.text().then((t) => JSON.parse(t));
    }
    blob() {
      return Promise.resolve(new Blob([this._bytes], { type: this.headers.get("content-type") || "" }));
    }
    clone() {
      return new Response(this._bytes.slice(), { status: this.status, url: this.url });
    }
  }
  g.Response = Response;
  g.Request = class Request { constructor(url, init = {}) { this.url = String(url); this.method = init.method || 'GET'; this.headers = new Headers(init.headers || {}); } };

  function decodeDataUrl(url) {
    const idx = url.indexOf(",");
    if (idx < 0) throw new TypeError("Invalid data: URL");
    const meta = url.slice(5, idx);
    const body = url.slice(idx + 1);
    const mime = meta.split(";")[0] || "application/octet-stream";
    if (meta.includes(";base64")) {
      const bin = g.atob(body);
      const out = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
      return { bytes: out, mime };
    }
    return { bytes: new TextEncoder().encode(decodeURIComponent(body)), mime };
  }

  g.fetch = async (input) => {
    const url = typeof input === "string" ? input : input?.url || String(input);
    if (url.startsWith("blob:")) {
      const blob = blobStore.get(url);
      if (!blob) return new Response(new Uint8Array(0), { status: 404, url });
      return new Response(blob._bytes, { status: 200, url, headers: { "content-type": blob.type } });
    }
    if (url.startsWith("data:")) {
      const { bytes, mime } = decodeDataUrl(url);
      return new Response(bytes, { status: 200, url, headers: { "content-type": mime } });
    }
    const clean = url.replace(/^file:\/\//, "").replace(/^\/+/, "");
    const bytes = sys.readAsset(clean);
    if (!bytes) {
      return new Response(new Uint8Array(0), { status: 404, statusText: "Not Found", url });
    }
    return new Response(bytes, { status: 200, url });
  };

  // --- ImageData, ImageBitmap, createImageBitmap, HTMLImageElement ---
  g.ImageData = class ImageData {
    constructor(dataOrWidth, widthOrHeight, maybeHeight) {
      if (dataOrWidth instanceof Uint8ClampedArray) {
        this.data = dataOrWidth;
        this.width = widthOrHeight;
        this.height = maybeHeight ?? dataOrWidth.length / (4 * widthOrHeight);
      } else {
        this.width = dataOrWidth;
        this.height = widthOrHeight;
        this.data = new Uint8ClampedArray(this.width * this.height * 4);
      }
    }
  };

  function flipRgbaY(data, width, height) {
    const rowBytes = width * 4;
    const out = new Uint8Array(data.length);
    for (let y = 0; y < height; y++) {
      const src = (height - 1 - y) * rowBytes;
      const dst = y * rowBytes;
      out.set(data.subarray(src, src + rowBytes), dst);
    }
    return out;
  }

  class ImageBitmap {
    constructor(width, height, data) {
      this.width = width;
      this.height = height;
      this._data = data instanceof Uint8Array ? data : new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    }
    close() {
      this._data = null;
    }
  }
  g.ImageBitmap = ImageBitmap;

  g.createImageBitmap = async (source, options = {}) => {
    let w = 0, h = 0, rgba = null;
    if (source instanceof ImageBitmap) {
      w = source.width; h = source.height; rgba = source._data.slice();
    } else if (source instanceof g.ImageData) {
      w = source.width; h = source.height;
      rgba = new Uint8Array(source.data.buffer, source.data.byteOffset, source.data.byteLength).slice();
    } else if (source instanceof g.HTMLImageElement && source._data) {
      w = source.width; h = source.height; rgba = source._data.slice();
    } else if (source instanceof Blob) {
      const dec = sys.decodeImage(source._bytes);
      w = dec.width; h = dec.height; rgba = dec.data;
    } else if (ArrayBuffer.isView(source)) {
      const dec = sys.decodeImage(new Uint8Array(source.buffer, source.byteOffset, source.byteLength));
      w = dec.width; h = dec.height; rgba = dec.data;
    } else {
      throw new TypeError("Unsupported createImageBitmap source");
    }
    if (options && options.imageOrientation === "flipY") {
      rgba = flipRgbaY(rgba, w, h);
    }
    return new ImageBitmap(w, h, rgba);
  };

  class HTMLImageElement extends EventTarget {
    constructor() {
      super();
      this.width = 0;
      this.height = 0;
      this.naturalWidth = 0;
      this.naturalHeight = 0;
      this.complete = false;
      this.crossOrigin = null;
      this._src = "";
      this._data = null;
    }
    get src() { return this._src; }
    set src(url) {
      this._src = String(url);
      this.complete = false;
      Promise.resolve().then(async () => {
        try {
          const resp = await g.fetch(this._src);
          if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
          const buf = new Uint8Array(await resp.arrayBuffer());
          const dec = sys.decodeImage(buf);
          this.width = this.naturalWidth = dec.width;
          this.height = this.naturalHeight = dec.height;
          this._data = dec.data;
          this.complete = true;
          this.dispatchEvent(new Event("load"));
        } catch (err) {
          this.dispatchEvent(new CustomEvent("error", { detail: err }));
        }
      });
    }
  }
  g.HTMLImageElement = HTMLImageElement;
  g.Image = HTMLImageElement;
  g.HTMLVideoElement = class HTMLVideoElement extends EventTarget {};

  // --- Canvas & DOM ---
  class HTMLCanvasElement extends EventTarget {
    constructor(width = 800, height = 600, isPrimary = false) {
      super();
      this._width = width;
      this._height = height;
      this._isPrimary = isPrimary;
      this._gpuCtx = null;
      this.tagName = "CANVAS";
      this.classList = { add() {}, remove() {}, toggle() {}, contains() { return false; } };
      this.dataset = {};
      this.nodeName = "CANVAS";
      this.nodeType = 1;
      this.style = { width: `${width}px`, height: `${height}px`, display: "block", touchAction: "none", cursor: "default" };
      this.ownerDocument = g.document || null;
    }
    get width() { return this._width; }
    set width(v) {
      const n = Math.max(1, Number(v) | 0);
      if (n !== this._width) {
        this._width = n;
        if (this._isPrimary && g.__native_gpu) g.__native_gpu.canvasResize(this._width, this._height);
      }
    }
    get height() { return this._height; }
    set height(v) {
      const n = Math.max(1, Number(v) | 0);
      if (n !== this._height) {
        this._height = n;
        if (this._isPrimary && g.__native_gpu) g.__native_gpu.canvasResize(this._width, this._height);
      }
    }
    get clientWidth() { return this._width; }
    get clientHeight() { return this._height; }
    get offsetWidth() { return this._width; }
    get offsetHeight() { return this._height; }
    getContext(type) {
      if (type === "webgpu") {
        if (!this._isPrimary && (!g.__bevyGpuCanvas || !g.__bevyGpuCanvas._gpuCtx)) {
          this._isPrimary = true;
          g.__bevyGpuCanvas = this;
          g.__threertGpuCanvas = this;
          if (g.__native_gpu) g.__native_gpu.canvasResize(this._width, this._height);
        }
        if (!this._gpuCtx) this._gpuCtx = new g.GPUCanvasContext(this);
        return this._gpuCtx;
      }
      return null;
    }
    getBoundingClientRect() {
      return { left: 0, top: 0, right: this._width, bottom: this._height, width: this._width, height: this._height, x: 0, y: 0 };
    }
    setPointerCapture() {}
    releasePointerCapture() {}
    setAttribute(k, v) { this[k] = v; }
    getAttribute(k) { return this[k] ?? null; }
    removeAttribute() {}
    remove() {}
    contains(c) { return c === this; }
    getRootNode() { return this.ownerDocument || g.document; }
  }
  g.HTMLCanvasElement = HTMLCanvasElement;
  g.OffscreenCanvas = HTMLCanvasElement;

  // --- Window / Document / Navigator ---
  const win = new EventTarget();
  win.innerWidth = 800;
  win.innerHeight = 600;
  win.devicePixelRatio = 1;
  win.performance = g.performance;
  win.requestAnimationFrame = g.requestAnimationFrame;
  win.cancelAnimationFrame = g.cancelAnimationFrame;
  win.setTimeout = g.setTimeout;
  win.clearTimeout = g.clearTimeout;
  win.console = g.console;
  win.location = { href: "https://bevy.local/", origin: "https://bevy.local", pathname: "/", search: "", hash: "" };
  win.navigator = {
    userAgent: "BevyThreeJS/0.20 (WebGPU)",
    platform: "Linux",
    hardwareConcurrency: 4,
    gpu: null,
  };
  class DOMElement extends EventTarget {
    constructor(tag = "DIV") {
      super();
      this.tagName = String(tag).toUpperCase();
      this.nodeName = this.tagName;
      this.nodeType = 1;
      this.style = { setProperty() {}, removeProperty() {}, getPropertyValue() { return ""; } };
      this.dataset = {};
      this.children = [];
      this.childNodes = this.children;
      this.classList = { add() {}, remove() {}, toggle() {}, contains() { return false; } };
      this.innerHTML = "";
      this.textContent = "";
      this.value = "";
      this.checked = false;
      this.disabled = false;
      this.id = "";
      this.className = "";
      this.clientWidth = win.innerWidth || 800;
      this.clientHeight = win.innerHeight || 600;
      this.offsetWidth = this.clientWidth;
      this.offsetHeight = this.clientHeight;
    }
    get firstChild() { return this.children[0] || null; }
    get lastChild() { return this.children[this.children.length - 1] || null; }
    appendChild(c) { if (c) { this.children.push(c); c.parentNode = this; c.parentElement = this; } return c; }
    insertBefore(c) { return this.appendChild(c); }
    replaceChild(c) { return this.appendChild(c); }
    replaceWith() {}
    before() {}
    after() {}
    matches() { return false; }
    scrollIntoView() {}
    removeChild(c) { const i = this.children.indexOf(c); if (i >= 0) this.children.splice(i, 1); return c; }
    append(...cs) { for (const c of cs) if (c && typeof c === "object") this.appendChild(c); }
    prepend(...cs) { this.append(...cs); }
    remove() { if (this.parentNode && this.parentNode.removeChild) this.parentNode.removeChild(this); }
    contains(c) { return c === this || this.children.includes(c); }
    cloneNode() { return new DOMElement(this.tagName); }
    setAttribute(k, v) { this[k] = v; }
    getAttribute(k) { return this[k] ?? null; }
    removeAttribute() {}
    focus() {}
    blur() {}
    click() {}
    closest() { return new DOMElement("div"); }
    getBoundingClientRect() { return { left: 0, top: 0, right: win.innerWidth, bottom: win.innerHeight, width: win.innerWidth, height: win.innerHeight, x: 0, y: 0 }; }
    querySelector() { return new DOMElement("div"); }
    querySelectorAll() { return []; }
    getElementsByTagName() { return []; }
    getElementsByClassName() { return []; }
  }
  g.HTMLElement = DOMElement;

  const doc = new EventTarget();
  doc.createElement = (tag) => {
    const t = String(tag).toLowerCase();
    if (t === "canvas") {
      return new HTMLCanvasElement(win.innerWidth || 800, win.innerHeight || 600, false);
    }
    if (t === "img") return new HTMLImageElement();
    return new DOMElement(t);
  };
  doc.createElementNS = (_ns, tag) => doc.createElement(tag);
  doc.body = new DOMElement("body");
  doc.head = new DOMElement("head");
  doc.documentElement = new DOMElement("html");
  doc.createTextNode = (t) => ({ nodeType: 3, textContent: String(t ?? "") });
  doc.createDocumentFragment = () => new DOMElement("fragment");
  doc.getElementById = () => new DOMElement("div");
  win.getComputedStyle = () => ({ getPropertyValue() { return ""; } });
  win.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
  g.localStorage = win.localStorage = { _m: new Map(), getItem(k) { return this._m.get(k) ?? null; }, setItem(k, v) { this._m.set(k, String(v)); }, removeItem(k) { this._m.delete(k); }, clear() { this._m.clear(); } };
  doc.querySelector = () => new DOMElement("div");
  doc.querySelectorAll = () => [];
  doc.hidden = false;
  doc.visibilityState = "visible";
  doc.pointerLockElement = null;
  win.document = doc;
  g.DOMParser = class DOMParser {
    parseFromString(str = "") {
      const text = String(str);
      return {
        getElementsByTagName(tag) {
          const re = new RegExp(`<${tag}[^>]*>([\s\S]*?)<\/${tag}>`, "gi");
          const out = [];
          let m;
          while ((m = re.exec(text)) !== null) {
            const full = m[0];
            out.push({
              textContent: m[1],
              getAttribute(a) {
                const am = new RegExp(`${a}\s*=\s*["']([^"']*)["']`, "i").exec(full);
                return am ? am[1] : null;
              },
            });
          }
          return out;
        },
        querySelector() { return null; },
      };
    }
  };
  g.ResizeObserver = class ResizeObserver { observe() {} unobserve() {} disconnect() {} };

  g.window = win;
  g.self = g;
  g.document = doc;
  g.navigator = win.navigator;
  g.devicePixelRatio = 1;
  g.innerWidth = 800;
  g.innerHeight = 600;

  // Primary canvas bound to Bevy's ThreeJsCamera target (aliased for ThreeRT compatibility)
  g.__bevyGpuCanvas = new HTMLCanvasElement(800, 600, true);
  g.__bevyGpuCanvas.ownerDocument = doc;
  g.__threertGpuCanvas = g.__bevyGpuCanvas;

  // Input event dispatcher called from Bevy's render world (OrbitControls / pointer / wheel / keyboard)
  g.__bevyThreeJsDispatchEvent = (type, payloadJson) => {
    const init = payloadJson ? JSON.parse(payloadJson) : {};
    let ev;
    if (type.startsWith("pointer")) ev = new PointerEvent(type, init);
    else if (type === "wheel") ev = new WheelEvent(type, init);
    else if (type.startsWith("key")) ev = new KeyboardEvent(type, init);
    else if (type.startsWith("mouse") || type === "contextmenu") ev = new MouseEvent(type, init);
    else ev = new Event(type, init);

    if (type.startsWith("key")) {
      win.dispatchEvent(ev);
      doc.dispatchEvent(ev);
    } else {
      g.__bevyGpuCanvas.dispatchEvent(ev);
      if (type === "pointermove" || type === "pointerup") {
        doc.dispatchEvent(ev);
        win.dispatchEvent(ev);
      }
    }
  };

  // Host frame driver called by Rust each frame
  g.__bevyThreeJsTick = (width, height, dpr, nowMs) => {
    if (width !== win.innerWidth || height !== win.innerHeight || dpr !== win.devicePixelRatio) {
      win.innerWidth = g.innerWidth = width;
      win.innerHeight = g.innerHeight = height;
      win.devicePixelRatio = g.devicePixelRatio = dpr;
      g.__bevyGpuCanvas._width = width;
      g.__bevyGpuCanvas._height = height;
      win.dispatchEvent(new Event("resize"));
    }
    const now = g.performance.now();
    for (const [id, t] of Array.from(timers.entries())) {
      if (t.due <= now) {
        timers.delete(id);
        t.cb(...t.args);
      }
    }
    const cbs = Array.from(rafQueue.values());
    rafQueue.clear();
    for (const cb of cbs) {
      cb(nowMs);
    }
  };
})();
