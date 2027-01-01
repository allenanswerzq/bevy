// Minimal Web-platform globals for `bevy_js` (`WebPlatformExtension`).
//
// Evaluated as `(readAsset, decodeImage) => ({ tick, hasTimers, dispatchEvent })` so no
// native bridge functions or host callbacks leak onto `globalThis`.
// Rendering extensions (Canvas 2D, WebGPU) register context factories on
// `globalThis.__bevyCanvasContexts[type] = (canvas, options) => ctx`.
(function (readAsset, decodeImage) {
  const g = globalThis;

  // Workaround QuickJS-NG rope-string Map/Set hashing bug: flatten long string keys.
  const flattenKey = (key) => {
    if (typeof key === "string" && key.length > 16) key.charCodeAt(key.length - 1);
    return key;
  };
  for (const Collection of [Map, Set]) {
    for (const method of ["get", "has", "delete"]) {
      const orig = Collection.prototype[method];
      if (orig) Collection.prototype[method] = function (k) { return orig.call(this, flattenKey(k)); };
    }
    if (Collection.prototype.set) {
      const orig = Collection.prototype.set;
      Collection.prototype.set = function (k, v) { return orig.call(this, flattenKey(k), v); };
    }
    if (Collection.prototype.add) {
      const orig = Collection.prototype.add;
      Collection.prototype.add = function (k) { return orig.call(this, flattenKey(k)); };
    }
  }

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
    preventDefault() { this.defaultPrevented = true; }
    stopPropagation() {}
    stopImmediatePropagation() {}
  }
  class CustomEvent extends Event {
    constructor(type, init = {}) { super(type, init); this.detail = init.detail ?? null; }
  }
  class UIEvent extends Event {
    constructor(type, init = {}) { super(type, init); this.view = init.view ?? null; this.detail = init.detail ?? 0; }
  }
  class MouseEvent extends UIEvent {
    constructor(type, init = {}) {
      super(type, init);
      this.clientX = init.clientX ?? 0; this.clientY = init.clientY ?? 0;
      this.pageX = init.pageX ?? this.clientX; this.pageY = init.pageY ?? this.clientY;
      this.offsetX = init.offsetX ?? this.clientX; this.offsetY = init.offsetY ?? this.clientY;
      this.movementX = init.movementX ?? 0; this.movementY = init.movementY ?? 0;
      this.button = init.button ?? 0; this.buttons = init.buttons ?? 0;
      this.altKey = !!init.altKey; this.ctrlKey = !!init.ctrlKey;
      this.metaKey = !!init.metaKey; this.shiftKey = !!init.shiftKey;
    }
  }
  class PointerEvent extends MouseEvent {
    constructor(type, init = {}) {
      super(type, init);
      this.pointerId = init.pointerId ?? 1;
      this.pointerType = init.pointerType ?? "mouse";
      this.isPrimary = init.isPrimary ?? true;
      this.pressure = init.pressure ?? (this.buttons ? 0.5 : 0);
      this.width = init.width ?? 1; this.height = init.height ?? 1;
    }
  }
  class WheelEvent extends MouseEvent {
    constructor(type, init = {}) {
      super(type, init);
      this.deltaX = init.deltaX ?? 0; this.deltaY = init.deltaY ?? 0;
      this.deltaZ = init.deltaZ ?? 0; this.deltaMode = init.deltaMode ?? 0;
    }
  }
  class KeyboardEvent extends UIEvent {
    constructor(type, init = {}) {
      super(type, init);
      this.key = init.key ?? ""; this.code = init.code ?? "";
      this.repeat = !!init.repeat;
      this.altKey = !!init.altKey; this.ctrlKey = !!init.ctrlKey;
      this.metaKey = !!init.metaKey; this.shiftKey = !!init.shiftKey;
    }
  }
  class EventTarget {
    constructor() { this._listeners = new Map(); }
    addEventListener(type, fn, opts) {
      if (typeof fn !== "function") return;
      let list = this._listeners.get(type);
      if (!list) { list = []; this._listeners.set(type, list); }
      if (!list.some((entry) => entry.fn === fn)) {
        list.push({ fn, once: !!(opts && typeof opts === "object" && opts.once) });
      }
    }
    removeEventListener(type, fn) {
      const list = this._listeners.get(type);
      if (!list) return;
      const idx = list.findIndex((entry) => entry.fn === fn);
      if (idx >= 0) list.splice(idx, 1);
    }
    dispatchEvent(event) {
      event.target = event.target ?? this;
      event.currentTarget = this;
      const list = this._listeners.get(event.type);
      if (list) {
        for (const entry of list.slice()) {
          if (entry.once) this.removeEventListener(event.type, entry.fn);
          entry.fn.call(this, event);
        }
      }
      const handler = this["on" + event.type];
      if (typeof handler === "function") handler.call(this, event);
      return !event.defaultPrevented;
    }
  }
  class DOMException extends Error {
    constructor(message = "", name = "Error") { super(String(message)); this.name = String(name); }
  }
  class AbortSignal extends EventTarget {
    constructor() { super(); this.aborted = false; this.reason = undefined; }
    throwIfAborted() { if (this.aborted) throw this.reason ?? new DOMException("Aborted", "AbortError"); }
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
  Object.assign(g, {
    Event, CustomEvent, UIEvent, MouseEvent, PointerEvent, WheelEvent, KeyboardEvent,
    EventTarget, DOMException, AbortSignal, AbortController,
  });

  // --- Timers, Microtasks & rAF ---
  let nextTimerId = 1;
  const timers = new Map();
  let nextRafId = 1;
  const rafQueue = new Map();

  g.queueMicrotask = (cb) => { Promise.resolve().then(cb); };
  g.requestAnimationFrame = (cb) => { const id = nextRafId++; rafQueue.set(id, cb); return id; };
  g.cancelAnimationFrame = (id) => { rafQueue.delete(id); };
  g.setTimeout = (cb, ms = 0, ...args) => {
    const id = nextTimerId++;
    timers.set(id, { cb, args, due: g.performance.now() + Math.max(0, Number(ms) || 0), interval: 0 });
    return id;
  };
  g.clearTimeout = (id) => { timers.delete(id); };
  g.setInterval = (cb, ms = 0, ...args) => {
    const id = nextTimerId++;
    const step = Math.max(1, Number(ms) || 0);
    timers.set(id, { cb, args, due: g.performance.now() + step, interval: step });
    return id;
  };
  g.clearInterval = (id) => { timers.delete(id); };

  // --- Base64 & UTF-8 ---
  const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  g.btoa = (str) => {
    const s = String(str);
    let out = "";
    for (let i = 0; i < s.length; i += 3) {
      const a = s.charCodeAt(i);
      const b = i + 1 < s.length ? s.charCodeAt(i + 1) : 0;
      const c = i + 2 < s.length ? s.charCodeAt(i + 2) : 0;
      const n = (a << 16) | (b << 8) | c;
      out += B64[(n >> 18) & 63] + B64[(n >> 12) & 63]
        + (i + 1 < s.length ? B64[(n >> 6) & 63] : "=")
        + (i + 2 < s.length ? B64[n & 63] : "=");
    }
    return out;
  };
  g.atob = (str) => {
    const s = String(str).replace(/[\s=]+/g, "");
    let out = "";
    for (let i = 0; i < s.length; i += 4) {
      const n = (B64.indexOf(s[i]) << 18) | (B64.indexOf(s[i + 1]) << 12)
        | ((i + 2 < s.length ? B64.indexOf(s[i + 2]) : 0) << 6)
        | (i + 3 < s.length ? B64.indexOf(s[i + 3]) : 0);
      out += String.fromCharCode((n >> 16) & 255);
      if (i + 2 < s.length) out += String.fromCharCode((n >> 8) & 255);
      if (i + 3 < s.length) out += String.fromCharCode(n & 255);
    }
    return out;
  };
  class TextEncoder {
    constructor() { this.encoding = "utf-8"; }
    encode(str = "") {
      const s = String(str);
      const out = [];
      for (let i = 0; i < s.length; i++) {
        let cp = s.charCodeAt(i);
        if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < s.length) {
          const lo = s.charCodeAt(++i);
          cp = 0x10000 + ((cp - 0xd800) << 10) + (lo - 0xdc00);
        }
        if (cp < 0x80) out.push(cp);
        else if (cp < 0x800) out.push(0xc0 | (cp >> 6), 0x80 | (cp & 63));
        else if (cp < 0x10000) out.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 63), 0x80 | (cp & 63));
        else out.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 63), 0x80 | ((cp >> 6) & 63), 0x80 | (cp & 63));
      }
      return new Uint8Array(out);
    }
  }
  class TextDecoder {
    constructor(enc = "utf-8") { this.encoding = String(enc).toLowerCase(); }
    decode(buf) {
      if (!buf) return "";
      const b = buf instanceof Uint8Array ? buf : ArrayBuffer.isView(buf)
        ? new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength)
        : new Uint8Array(buf);
      let out = "";
      for (let i = 0; i < b.length; ) {
        const c = b[i++];
        if (c < 0x80) out += String.fromCharCode(c);
        else if ((c & 0xe0) === 0xc0) out += String.fromCharCode(((c & 31) << 6) | (b[i++] & 63));
        else if ((c & 0xf0) === 0xe0) out += String.fromCharCode(((c & 15) << 12) | ((b[i++] & 63) << 6) | (b[i++] & 63));
        else {
          const cp = (((c & 7) << 18) | ((b[i++] & 63) << 12) | ((b[i++] & 63) << 6) | (b[i++] & 63)) - 0x10000;
          out += String.fromCharCode(0xd800 + (cp >> 10), 0xdc00 + (cp & 0x3ff));
        }
      }
      return out;
    }
  }
  Object.assign(g, { TextEncoder, TextDecoder });

  // --- Blob, URL, Headers, Response, fetch ---
  class Blob {
    constructor(parts = [], opts = {}) {
      this.type = String(opts.type ?? "");
      const enc = new TextEncoder();
      const chunks = [];
      let total = 0;
      for (const p of parts) {
        const u8 = p instanceof Blob ? p._bytes
          : p instanceof Uint8Array ? p
          : ArrayBuffer.isView(p) ? new Uint8Array(p.buffer, p.byteOffset, p.byteLength)
          : p instanceof ArrayBuffer ? new Uint8Array(p)
          : enc.encode(String(p));
        chunks.push(u8);
        total += u8.byteLength;
      }
      this._bytes = new Uint8Array(total);
      let off = 0;
      for (const c of chunks) { this._bytes.set(c, off); off += c.byteLength; }
      this.size = total;
    }
    arrayBuffer() { return Promise.resolve(this._bytes.buffer.slice(0)); }
    bytes() { return Promise.resolve(this._bytes.slice()); }
    text() { return Promise.resolve(new TextDecoder().decode(this._bytes)); }
    slice(start = 0, end = this.size, type = "") {
      return new Blob([this._bytes.slice(start, end)], { type });
    }
  }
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
      const id = `blob:bevy-js/${nextBlobId++}`;
      blobStore.set(id, blob);
      return id;
    }
    static revokeObjectURL(url) { blobStore.delete(String(url)); }
  }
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
  class Response {
    constructor(bytes, init = {}) {
      this._bytes = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes || 0);
      this.status = init.status ?? 200;
      this.ok = this.status >= 200 && this.status < 300;
      this.statusText = init.statusText ?? (this.ok ? "OK" : "Not Found");
      this.url = init.url ?? "";
      this.headers = new Headers(init.headers || {});
      if (!this.headers.has("content-length")) this.headers.set("content-length", String(this._bytes.byteLength));
      this.bodyUsed = false;
      const ref = this._bytes;
      this.body = {
        getReader: () => {
          let sent = false;
          return {
            read: () => {
              if (!sent) { sent = true; return Promise.resolve({ value: ref, done: false }); }
              return Promise.resolve({ value: undefined, done: true });
            },
            cancel: () => Promise.resolve(),
            releaseLock() {},
          };
        },
      };
    }
    arrayBuffer() {
      return Promise.resolve(this._bytes.buffer.slice(this._bytes.byteOffset, this._bytes.byteOffset + this._bytes.byteLength));
    }
    text() { return Promise.resolve(new TextDecoder().decode(this._bytes)); }
    json() { return this.text().then(JSON.parse); }
    blob() { return Promise.resolve(new Blob([this._bytes], { type: this.headers.get("content-type") || "" })); }
    clone() { return new Response(this._bytes.slice(), { status: this.status, url: this.url }); }
  }
  class Request {
    constructor(url, init = {}) {
      this.url = String(url);
      this.method = init.method || "GET";
      this.headers = new Headers(init.headers || {});
    }
  }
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
      return blob
        ? new Response(blob._bytes, { status: 200, url, headers: { "content-type": blob.type } })
        : new Response(new Uint8Array(0), { status: 404, url });
    }
    if (url.startsWith("data:")) {
      const { bytes, mime } = decodeDataUrl(url);
      return new Response(bytes, { status: 200, url, headers: { "content-type": mime } });
    }
    const clean = url.replace(/^file:\/\//, "").replace(/^\/+/, "");
    const bytes = readAsset(clean);
    return bytes
      ? new Response(bytes, { status: 200, url })
      : new Response(new Uint8Array(0), { status: 404, statusText: "Not Found", url });
  };
  Object.assign(g, { Blob, URL, Headers, Response, Request });

  // --- Images & ImageBitmap (backed by `bevy_image`) ---
  class ImageData {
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
  }
  function flipRgbaY(data, w, h) {
    const row = w * 4;
    const out = new Uint8Array(data.length);
    for (let y = 0; y < h; y++) out.set(data.subarray((h - 1 - y) * row, (h - y) * row), y * row);
    return out;
  }
  class ImageBitmap {
    constructor(width, height, data) {
      this.width = width; this.height = height;
      this._data = data instanceof Uint8Array ? data : new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    }
    close() { this._data = null; }
  }
  g.createImageBitmap = async (source, options = {}) => {
    let w = 0, h = 0, rgba = null;
    if (source instanceof ImageBitmap) {
      w = source.width; h = source.height; rgba = source._data.slice();
    } else if (source instanceof ImageData) {
      w = source.width; h = source.height;
      rgba = new Uint8Array(source.data.buffer, source.data.byteOffset, source.data.byteLength).slice();
    } else if (source && typeof source._readRgba8 === "function") {
      w = source.width; h = source.height; rgba = source._readRgba8();
    } else if (source instanceof HTMLImageElement && source._data) {
      w = source.width; h = source.height; rgba = source._data.slice();
    } else if (source instanceof Blob) {
      const dec = decodeImage(source._bytes);
      w = dec.width; h = dec.height; rgba = dec.data;
    } else if (ArrayBuffer.isView(source)) {
      const dec = decodeImage(new Uint8Array(source.buffer, source.byteOffset, source.byteLength));
      w = dec.width; h = dec.height; rgba = dec.data;
    } else {
      throw new TypeError("Unsupported createImageBitmap source");
    }
    if (options && options.imageOrientation === "flipY") rgba = flipRgbaY(rgba, w, h);
    return new ImageBitmap(w, h, rgba);
  };
  class HTMLImageElement extends EventTarget {
    constructor() {
      super();
      this.width = this.height = this.naturalWidth = this.naturalHeight = 0;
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
          const dec = decodeImage(new Uint8Array(await resp.arrayBuffer()));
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
  Object.assign(g, {
    ImageData, ImageBitmap, HTMLImageElement, Image: HTMLImageElement,
    HTMLVideoElement: class HTMLVideoElement extends EventTarget {},
  });

  // --- Pluggable Canvas & Minimal DOM ---
  g.__bevyCanvasContexts = Object.create(null);

  class HTMLCanvasElement extends EventTarget {
    constructor(width = 800, height = 600, isPrimary = false) {
      super();
      this._width = width;
      this._height = height;
      this._isPrimary = isPrimary;
      this._contexts = Object.create(null);
      this._resizeHooks = [];
      this.tagName = "CANVAS";
      this.nodeName = "CANVAS";
      this.style = { width: `${width}px`, height: `${height}px`, setProperty(k, v) { this[k] = v; } };
      this.classList = { add() {}, remove() {}, toggle() {}, contains() { return false; } };
      this.dataset = {};
    }
    get width() { return this._width; }
    set width(v) {
      this._width = Math.max(0, Math.trunc(Number(v) || 0));
      for (const fn of this._resizeHooks) fn(this._width, this._height);
    }
    get height() { return this._height; }
    set height(v) {
      this._height = Math.max(0, Math.trunc(Number(v) || 0));
      for (const fn of this._resizeHooks) fn(this._width, this._height);
    }
    get clientWidth() { return this._width; }
    get clientHeight() { return this._height; }
    get offsetWidth() { return this._width; }
    get offsetHeight() { return this._height; }
    getContext(type, options) {
      const key = String(type).toLowerCase();
      if (this._contexts[key]) return this._contexts[key];
      const factory = g.__bevyCanvasContexts[key];
      if (typeof factory !== "function") return null;
      const ctx = factory(this, options);
      if (ctx) this._contexts[key] = ctx;
      return ctx;
    }
    getBoundingClientRect() {
      return { x: 0, y: 0, left: 0, top: 0, right: this._width, bottom: this._height, width: this._width, height: this._height };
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

  class DOMElement extends EventTarget {
    constructor(tag = "div") {
      super();
      this.tagName = String(tag).toUpperCase();
      this.nodeName = this.tagName;
      this.style = { setProperty(k, v) { this[k] = v; } };
      this.children = [];
      this.childNodes = this.children;
      this.classList = { add() {}, remove() {}, toggle() {}, contains() { return false; } };
      this.dataset = {};
      this.innerHTML = "";
      this.textContent = "";
    }
    appendChild(child) {
      if (child && !this.children.includes(child)) {
        this.children.push(child);
        child.parentNode = this;
      }
      return child;
    }
    removeChild(child) {
      const idx = this.children.indexOf(child);
      if (idx >= 0) { this.children.splice(idx, 1); child.parentNode = null; }
      return child;
    }
    insertBefore(child) { return this.appendChild(child); }
    setAttribute(k, v) { this[k] = v; }
    getAttribute(k) { return this[k] ?? null; }
    removeAttribute() {}
    getBoundingClientRect() {
      return { x: 0, y: 0, left: 0, top: 0, right: win.innerWidth, bottom: win.innerHeight, width: win.innerWidth, height: win.innerHeight };
    }
    get clientWidth() { return win.innerWidth; }
    get clientHeight() { return win.innerHeight; }
    get offsetWidth() { return win.innerWidth; }
    get offsetHeight() { return win.innerHeight; }
    querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
    querySelectorAll(sel) {
      const tag = String(sel).trim().toUpperCase();
      const out = [];
      const walk = (el) => {
        for (const child of el.children || []) {
          if (child.tagName === tag) out.push(child);
          walk(child);
        }
      };
      walk(this);
      return out;
    }
    getElementsByTagName(t) { return this.querySelectorAll(t); }
    getElementsByClassName() { return []; }
    contains(c) { return c === this || this.children.includes(c); }
    getRootNode() { return g.document; }
  }
  g.HTMLElement = DOMElement;

  const win = new EventTarget();
  Object.assign(win, {
    innerWidth: 800, innerHeight: 600, devicePixelRatio: 1,
    performance: g.performance, console: g.console,
    requestAnimationFrame: g.requestAnimationFrame, cancelAnimationFrame: g.cancelAnimationFrame,
    setTimeout: g.setTimeout, clearTimeout: g.clearTimeout,
    setInterval: g.setInterval, clearInterval: g.clearInterval,
    location: { href: "https://bevy.local/", origin: "https://bevy.local", pathname: "/", search: "", hash: "" },
    navigator: { userAgent: "BevyJs/0.20 (wgpu)", language: "en-US", languages: ["en-US"], hardwareConcurrency: 4 },
    getComputedStyle: () => ({ getPropertyValue() { return ""; } }),
    matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }),
  });

  const doc = new EventTarget();
  doc.body = new DOMElement("body");
  doc.head = new DOMElement("head");
  doc.documentElement = new DOMElement("html");
  doc.createElement = (tag) => {
    const lower = String(tag).toLowerCase();
    if (lower === "canvas") {
      const canvas = new HTMLCanvasElement(win.innerWidth || 800, win.innerHeight || 600, false);
      canvas.ownerDocument = doc;
      return canvas;
    }
    if (lower === "img") return new HTMLImageElement();
    return new DOMElement(lower);
  };
  doc.createElementNS = (_ns, tag) => doc.createElement(tag);
  doc.createTextNode = (t) => ({ nodeType: 3, textContent: String(t ?? "") });
  doc.createDocumentFragment = () => new DOMElement("fragment");
  doc.getElementById = () => new DOMElement("div");
  doc.querySelector = (sel) => doc.body.querySelector(sel) ?? new DOMElement("div");
  doc.querySelectorAll = (sel) => doc.body.querySelectorAll(sel);
  doc.hidden = false;
  doc.visibilityState = "visible";
  doc.pointerLockElement = null;
  win.document = doc;

  g.localStorage = win.localStorage = {
    _m: new Map(),
    getItem(k) { return this._m.get(k) ?? null; },
    setItem(k, v) { this._m.set(k, String(v)); },
    removeItem(k) { this._m.delete(k); },
    clear() { this._m.clear(); },
  };
  g.ResizeObserver = class ResizeObserver { observe() {} unobserve() {} disconnect() {} };
  g.MutationObserver = class MutationObserver { observe() {} disconnect() {} takeRecords() { return []; } };
  g.DOMParser = class DOMParser {
    parseFromString(str) { return { documentElement: new DOMElement("svg"), body: new DOMElement("body"), source: String(str) }; }
  };

  Object.assign(g, {
    window: win, self: g, document: doc, navigator: win.navigator,
    devicePixelRatio: 1, innerWidth: 800, innerHeight: 600,
  });

  const primaryCanvas = new HTMLCanvasElement(800, 600, true);
  primaryCanvas.ownerDocument = doc;
  g.__bevyPrimaryCanvas = primaryCanvas;

  function dispatchEvent(type, payloadJson) {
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
      g.__bevyPrimaryCanvas.dispatchEvent(ev);
      if (type === "pointermove" || type === "pointerup") {
        doc.dispatchEvent(ev);
        win.dispatchEvent(ev);
      }
    }
  }

  function tick(width, height, dpr, nowMs) {
    if (width !== win.innerWidth || height !== win.innerHeight || dpr !== win.devicePixelRatio) {
      win.innerWidth = g.innerWidth = width;
      win.innerHeight = g.innerHeight = height;
      win.devicePixelRatio = g.devicePixelRatio = dpr;
      g.__bevyPrimaryCanvas.width = width;
      g.__bevyPrimaryCanvas.height = height;
      win.dispatchEvent(new Event("resize"));
    }
    const now = g.performance.now();
    for (const [id, timer] of Array.from(timers.entries())) {
      if (timer.due <= now) {
        if (timer.interval > 0) timer.due = now + timer.interval;
        else timers.delete(id);
        timer.cb(...timer.args);
      }
    }
    const callbacks = Array.from(rafQueue.values());
    rafQueue.clear();
    for (const cb of callbacks) cb(nowMs);
  }

  // --- Minimal Intl.NumberFormat fallback (QuickJS ships without ICU) ---
  if (typeof g.Intl?.NumberFormat !== "function") {
    const CURRENCY = { USD: "$", EUR: "€", GBP: "£", JPY: "¥", CNY: "¥", KRW: "₩", INR: "₹" };
    class NumberFormat {
      constructor(locales, opts = {}) {
        this._locale = Array.isArray(locales) ? (locales[0] || "en-US") : (locales || "en-US");
        this._style = opts.style ?? "decimal";
        this._currency = opts.currency ? String(opts.currency).toUpperCase() : undefined;
        this._notation = opts.notation ?? "standard";
        this._grouping = opts.useGrouping !== false;
        this._minInt = Math.max(1, Math.trunc(opts.minimumIntegerDigits ?? 1));
        const defMin = this._style === "currency" ? 2 : 0;
        const defMax = this._style === "percent" ? 0 : this._style === "currency" ? 2 : 3;
        this._minFrac = Math.max(0, Math.min(20, Math.trunc(opts.minimumFractionDigits ?? defMin)));
        this._maxFrac = Math.max(
          this._minFrac,
          Math.min(20, Math.trunc(opts.maximumFractionDigits ?? Math.max(defMax, this._minFrac)))
        );
      }
      format(value) {
        let num = Number(value);
        if (Number.isNaN(num)) return "NaN";
        if (!Number.isFinite(num)) return num < 0 ? "-∞" : "∞";
        const neg = num < 0 || Object.is(num, -0);
        num = Math.abs(num);
        let suffix = "";
        if (this._style === "percent") { num *= 100; suffix = "%"; }
        else if (this._notation === "compact") {
          if (num >= 1e12) { num /= 1e12; suffix = "T"; }
          else if (num >= 1e9) { num /= 1e9; suffix = "B"; }
          else if (num >= 1e6) { num /= 1e6; suffix = "M"; }
          else if (num >= 1e3) { num /= 1e3; suffix = "K"; }
        }
        let [intPart, fracPart = ""] = num.toFixed(this._maxFrac).split(".");
        if (intPart.length < this._minInt) intPart = intPart.padStart(this._minInt, "0");
        while (fracPart.length > this._minFrac && fracPart.endsWith("0")) fracPart = fracPart.slice(0, -1);
        if (this._grouping && intPart.length > 3) intPart = intPart.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
        let body = fracPart ? intPart + "." + fracPart : intPart;
        if (this._style === "currency" && this._currency) {
          body = (CURRENCY[this._currency] ?? this._currency + " ") + body;
        }
        return (neg ? "-" : "") + body + suffix;
      }
      resolvedOptions() {
        return {
          locale: this._locale, style: this._style, currency: this._currency,
          notation: this._notation, useGrouping: this._grouping,
          minimumIntegerDigits: this._minInt, minimumFractionDigits: this._minFrac,
          maximumFractionDigits: this._maxFrac,
        };
      }
    }
    g.Intl = g.Intl ?? {};
    g.Intl.NumberFormat = NumberFormat;
    Number.prototype.toLocaleString = function (locales, opts) {
      return new NumberFormat(locales, opts).format(this);
    };
  }

  return { tick, hasTimers: () => timers.size + rafQueue.size > 0, dispatchEvent };
})
