// Native WebGPU (`navigator.gpu`) JS layer over `wgpu 30` (`bevy_webgpu_js`).
// Evaluated as `(N) => { ... }` so native bridge functions never leak onto `globalThis`.
(function (N) {
  const g = globalThis;
  const Event = g.Event;
  const EventTarget = g.EventTarget;

  // --- WebGPU Bitflag Constants ---
  const GPUBufferUsage = Object.freeze({
    MAP_READ: 1, MAP_WRITE: 2, COPY_SRC: 4, COPY_DST: 8, INDEX: 16,
    VERTEX: 32, UNIFORM: 64, STORAGE: 128, INDIRECT: 256, QUERY_RESOLVE: 512,
  });
  const GPUTextureUsage = Object.freeze({
    COPY_SRC: 1, COPY_DST: 2, TEXTURE_BINDING: 4, STORAGE_BINDING: 8, RENDER_ATTACHMENT: 16,
  });
  const GPUMapMode = Object.freeze({ READ: 1, WRITE: 2 });
  const GPUShaderStage = Object.freeze({ VERTEX: 1, FRAGMENT: 2, COMPUTE: 4 });
  const GPUColorWrite = Object.freeze({ RED: 1, GREEN: 2, BLUE: 4, ALPHA: 8, ALL: 15 });

  g.GPUBufferUsage = GPUBufferUsage;
  g.GPUTextureUsage = GPUTextureUsage;
  g.GPUMapMode = GPUMapMode;
  g.GPUShaderStage = GPUShaderStage;
  g.GPUColorWrite = GPUColorWrite;

  // Command stream opcodes (mirrors src/cmd.rs)
  const OP = {
    BEGIN_RENDER_PASS: 1, BEGIN_COMPUTE_PASS: 2, END_PASS: 3,
    COPY_B2B: 4, COPY_B2T: 5, COPY_T2B: 6, COPY_T2T: 7,
    CLEAR_BUFFER: 8, RESOLVE_QUERY_SET: 9,
    SET_PIPELINE: 16, SET_BIND_GROUP: 17, SET_VERTEX_BUFFER: 18, SET_INDEX_BUFFER: 19,
    DRAW: 20, DRAW_INDEXED: 21, DRAW_INDIRECT: 22, DRAW_INDEXED_INDIRECT: 23,
    SET_VIEWPORT: 24, SET_SCISSOR: 25, SET_BLEND_CONSTANT: 26, SET_STENCIL_REF: 27,
    BEGIN_OCCLUSION: 28, END_OCCLUSION: 29, DISPATCH: 30, DISPATCH_INDIRECT: 31,
  };
  const NONE = 0xffffffff;

  // --- Errors ---
  class GPUError { constructor(m) { this.message = String(m ?? ""); } }
  class GPUValidationError extends GPUError {}
  class GPUOutOfMemoryError extends GPUError {}
  class GPUInternalError extends GPUError {}
  class GPUPipelineError extends Error {
    constructor(m = "", opts = {}) { super(m); this.name = "GPUPipelineError"; this.reason = opts.reason ?? "validation"; }
  }
  class GPUUncapturedErrorEvent extends Event {
    constructor(type, init) { super(type); this.error = init.error; }
  }
  class GPUCompilationMessage {
    constructor(m) {
      this.message = m.message || "";
      this.type = m.type || "error";
      this.lineNum = m.lineNum || 0;
      this.linePos = m.linePos || 0;
      this.offset = m.offset || 0;
      this.length = m.length || 0;
    }
  }
  class GPUCompilationInfo {
    constructor(messages = []) { this.messages = messages; }
  }

  g.GPUError = GPUError;
  g.GPUValidationError = GPUValidationError;
  g.GPUOutOfMemoryError = GPUOutOfMemoryError;
  g.GPUInternalError = GPUInternalError;
  g.GPUPipelineError = GPUPipelineError;
  g.GPUUncapturedErrorEvent = GPUUncapturedErrorEvent;
  g.GPUCompilationMessage = GPUCompilationMessage;
  g.GPUCompilationInfo = GPUCompilationInfo;

  // --- Base Object & JSON Lowering ---
  class GPUObjectBase {
    constructor(id, label = "") {
      this._id = id;
      this.label = label ?? "";
    }
  }
  const lower = (_k, v) => (v instanceof GPUObjectBase ? v._id : v);
  const toJSON = (d) => JSON.stringify(d ?? {}, lower);

  // --- Typed-Array Command Stream Writer ---
  class Stream {
    constructor(cap = 1024) {
      this.buf = new ArrayBuffer(cap * 4);
      this.u32 = new Uint32Array(this.buf);
      this.f32 = new Float32Array(this.buf);
      this.len = 0;
    }
    ensure(n) {
      if (this.len + n <= this.u32.length) return;
      let cap = this.u32.length;
      while (cap < this.len + n) cap *= 2;
      const nb = new ArrayBuffer(cap * 4);
      const nu = new Uint32Array(nb);
      nu.set(this.u32.subarray(0, this.len));
      this.buf = nb;
      this.u32 = nu;
      this.f32 = new Float32Array(nb);
    }
    u(v) { this.ensure(1); this.u32[this.len++] = v >>> 0; }
    i(v) { this.ensure(1); this.u32[this.len++] = v | 0; }
    f(v) { this.ensure(1); this.f32[this.len++] = +v; }
    opt(v) { this.u(v === undefined || v === null ? NONE : v >>> 0); }
    slice() { return this.u32.subarray(0, this.len); }
  }

  function asBytes(data, dataOffset = 0, size = undefined) {
    let ab, byteOffset, byteLength, bpe = 1;
    if (ArrayBuffer.isView(data)) {
      ab = data.buffer;
      bpe = data.BYTES_PER_ELEMENT || 1;
      byteOffset = data.byteOffset + dataOffset * bpe;
      byteLength = size !== undefined ? size * bpe : data.byteLength - dataOffset * bpe;
    } else if (data instanceof ArrayBuffer) {
      ab = data;
      byteOffset = dataOffset;
      byteLength = size !== undefined ? size : data.byteLength - dataOffset;
    } else {
      throw new TypeError("expected ArrayBuffer or ArrayBufferView");
    }
    return new Uint8Array(ab, byteOffset, Math.max(0, byteLength));
  }

  function aspectCode(a) {
    if (a === "stencil-only") return 1;
    if (a === "depth-only") return 2;
    return 0;
  }

  function parseOrigin(o) {
    if (!o) return [0, 0, 0];
    if (Array.isArray(o)) return [o[0] || 0, o[1] || 0, o[2] || 0];
    return [o.x || 0, o.y || 0, o.z || 0];
  }

  function parseExtent(e) {
    if (Array.isArray(e)) return [e[0] || 1, e[1] || 1, e[2] || 1];
    return [e.width || 1, e.height || 1, e.depthOrArrayLayers || 1];
  }

  function parseColor(c) {
    if (!c) return [0, 0, 0, 0];
    if (Array.isArray(c)) return [c[0] || 0, c[1] || 0, c[2] || 0, c[3] || 0];
    return [c.r || 0, c.g || 0, c.b || 0, c.a || 0];
  }

  // --- Resource Classes ---
  class GPUBuffer extends GPUObjectBase {
    constructor(id, desc) {
      super(id, desc.label);
      this.size = desc.size;
      this.usage = desc.usage;
      this.mapState = desc.mappedAtCreation ? "mapped" : "unmapped";
      this._mapped = desc.mappedAtCreation ? new ArrayBuffer(desc.size) : null;
      this._mappedOffset = 0;
      this._mappedWrite = !!desc.mappedAtCreation;
    }
    mapAsync(mode, offset = 0, size = undefined) {
      const sz = size ?? (this.size - offset);
      this.mapState = "mapped";
      this._mappedOffset = offset;
      this._mappedWrite = !!(mode & GPUMapMode.WRITE);
      if (mode & GPUMapMode.READ) {
        const bytes = N.bufferRead(this._id, offset, sz);
        this._mapped = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
      } else {
        this._mapped = new ArrayBuffer(sz);
      }
      return Promise.resolve();
    }
    getMappedRange(offset = 0, size = undefined) {
      if (!this._mapped) throw new g.DOMException("Buffer is not mapped", "OperationError");
      const rel = offset - this._mappedOffset;
      const sz = size ?? (this._mapped.byteLength - rel);
      if (rel === 0 && sz === this._mapped.byteLength) return this._mapped;
      const sub = this._mapped.slice(rel, rel + sz);
      if (!this._mappedSubs) this._mappedSubs = [];
      this._mappedSubs.push({ rel, buf: sub });
      return sub;
    }
    unmap() {
      if (this._mapped && this._mappedWrite) {
        if (this._mappedSubs) {
          const dst = new Uint8Array(this._mapped);
          for (const sub of this._mappedSubs) dst.set(new Uint8Array(sub.buf), sub.rel);
          this._mappedSubs = null;
        }
        N.bufferUnmapWrite(this._id, this._mappedOffset, new Uint8Array(this._mapped));
      }
      this._mapped = null;
      this._mappedSubs = null;
      this.mapState = "unmapped";
    }
    destroy() {
      this._mapped = null;
      this.mapState = "unmapped";
      if (this._id) { N.destroy(this._id); this._id = 0; }
    }
  }

  class GPUTextureView extends GPUObjectBase {}

  class GPUTexture extends GPUObjectBase {
    constructor(id, desc, isCanvas = false) {
      super(id, desc.label);
      const [w, h, d] = parseExtent(desc.size || [1, 1, 1]);
      this.width = w;
      this.height = h;
      this.depthOrArrayLayers = d;
      this.mipLevelCount = desc.mipLevelCount ?? 1;
      this.sampleCount = desc.sampleCount ?? 1;
      this.dimension = desc.dimension ?? "2d";
      this.format = desc.format;
      this.usage = desc.usage ?? 0;
      this._isCanvas = isCanvas;
    }
    createView(desc = {}) {
      const vid = N.createView(this._id, toJSON(desc));
      return new GPUTextureView(vid, desc.label);
    }
    destroy() {
      if (!this._isCanvas && this._id) { N.destroy(this._id); this._id = 0; }
    }
  }

  class GPUSampler extends GPUObjectBase {}
  class GPUBindGroupLayout extends GPUObjectBase {}
  class GPUPipelineLayout extends GPUObjectBase {}
  class GPUBindGroup extends GPUObjectBase {}
  class GPUShaderModule extends GPUObjectBase {
    getCompilationInfo() {
      return Promise.resolve(new GPUCompilationInfo([]));
    }
  }
  class GPURenderPipeline extends GPUObjectBase {
    getBindGroupLayout(index) {
      return new GPUBindGroupLayout(N.renderPipelineGetBGL(this._id, index));
    }
  }
  class GPUComputePipeline extends GPUObjectBase {
    getBindGroupLayout(index) {
      return new GPUBindGroupLayout(N.computePipelineGetBGL(this._id, index));
    }
  }
  class GPUQuerySet extends GPUObjectBase {
    constructor(id, desc) {
      super(id, desc.label);
      this.type = desc.type;
      this.count = desc.count;
    }
    destroy() { if (this._id) { N.destroy(this._id); this._id = 0; } }
  }
  class GPUCommandBuffer extends GPUObjectBase {}

  class GPURenderBundle extends GPUObjectBase {
    constructor(words, label) { super(0, label); this._words = words; }
  }

  // --- Pass & Command Encoders ---
  class GPURenderPassEncoder {
    constructor(stream, label = "") { this._s = stream; this.label = label; }
    setPipeline(p) { this._s.u(OP.SET_PIPELINE); this._s.u(p._id); }
    setBindGroup(index, bg, dynOffs, dynStart, dynLen) {
      this._s.u(OP.SET_BIND_GROUP);
      this._s.u(index);
      this._s.u(bg ? bg._id : 0);
      if (dynOffs && dynOffs.length) {
        const start = dynStart || 0;
        const len = dynLen !== undefined ? dynLen : dynOffs.length;
        this._s.u(len);
        for (let i = 0; i < len; i++) this._s.u(dynOffs[start + i]);
      } else {
        this._s.u(0);
      }
    }
    setVertexBuffer(slot, buf, offset = 0, size = undefined) {
      this._s.u(OP.SET_VERTEX_BUFFER);
      this._s.u(slot);
      this._s.u(buf ? buf._id : 0);
      this._s.u(offset);
      this._s.opt(size);
    }
    setIndexBuffer(buf, format, offset = 0, size = undefined) {
      this._s.u(OP.SET_INDEX_BUFFER);
      this._s.u(buf._id);
      this._s.u(format === "uint32" ? 1 : 0);
      this._s.u(offset);
      this._s.opt(size);
    }
    draw(vc, ic = 1, fv = 0, fi = 0) {
      this._s.u(OP.DRAW); this._s.u(vc); this._s.u(ic); this._s.u(fv); this._s.u(fi);
    }
    drawIndexed(ic, inst = 1, fi = 0, base = 0, finst = 0) {
      this._s.u(OP.DRAW_INDEXED); this._s.u(ic); this._s.u(inst); this._s.u(fi); this._s.i(base); this._s.u(finst);
    }
    drawIndirect(buf, off) { this._s.u(OP.DRAW_INDIRECT); this._s.u(buf._id); this._s.u(off); }
    drawIndexedIndirect(buf, off) { this._s.u(OP.DRAW_INDEXED_INDIRECT); this._s.u(buf._id); this._s.u(off); }
    setViewport(x, y, w, h, minD, maxD) {
      this._s.u(OP.SET_VIEWPORT); this._s.f(x); this._s.f(y); this._s.f(w); this._s.f(h); this._s.f(minD); this._s.f(maxD);
    }
    setScissorRect(x, y, w, h) {
      this._s.u(OP.SET_SCISSOR); this._s.u(x); this._s.u(y); this._s.u(w); this._s.u(h);
    }
    setBlendConstant(c) {
      const [r, gr, b, a] = parseColor(c);
      this._s.u(OP.SET_BLEND_CONSTANT); this._s.f(r); this._s.f(gr); this._s.f(b); this._s.f(a);
    }
    setStencilReference(r) { this._s.u(OP.SET_STENCIL_REF); this._s.u(r); }
    beginOcclusionQuery(idx) { this._s.u(OP.BEGIN_OCCLUSION); this._s.u(idx); }
    endOcclusionQuery() { this._s.u(OP.END_OCCLUSION); }
    executeBundles(bundles) {
      for (const b of bundles) {
        if (b && b._words) {
          this._s.ensure(b._words.length);
          this._s.u32.set(b._words, this._s.len);
          this._s.len += b._words.length;
        }
      }
    }
    pushDebugGroup() {}
    popDebugGroup() {}
    insertDebugMarker() {}
    end() { this._s.u(OP.END_PASS); }
  }

  class GPURenderBundleEncoder extends GPURenderPassEncoder {
    constructor(desc = {}) { super(new Stream(256), desc.label); }
    finish(desc = {}) { return new GPURenderBundle(this._s.slice().slice(), desc.label); }
  }

  class GPUComputePassEncoder {
    constructor(stream, label = "") { this._s = stream; this.label = label; }
    setPipeline(p) { this._s.u(OP.SET_PIPELINE); this._s.u(p._id); }
    setBindGroup(index, bg, dynOffs, dynStart, dynLen) {
      this._s.u(OP.SET_BIND_GROUP);
      this._s.u(index);
      this._s.u(bg ? bg._id : 0);
      if (dynOffs && dynOffs.length) {
        const start = dynStart || 0;
        const len = dynLen !== undefined ? dynLen : dynOffs.length;
        this._s.u(len);
        for (let i = 0; i < len; i++) this._s.u(dynOffs[start + i]);
      } else {
        this._s.u(0);
      }
    }
    dispatchWorkgroups(x, y = 1, z = 1) { this._s.u(OP.DISPATCH); this._s.u(x); this._s.u(y); this._s.u(z); }
    dispatchWorkgroupsIndirect(buf, off) { this._s.u(OP.DISPATCH_INDIRECT); this._s.u(buf._id); this._s.u(off); }
    pushDebugGroup() {}
    popDebugGroup() {}
    insertDebugMarker() {}
    end() { this._s.u(OP.END_PASS); }
  }

  class GPUCommandEncoder {
    constructor(label = "") { this._s = new Stream(1024); this.label = label; }
    beginRenderPass(desc) {
      const s = this._s;
      s.u(OP.BEGIN_RENDER_PASS);
      const colors = desc.colorAttachments || [];
      s.u(colors.length);
      for (const a of colors) {
        if (!a) {
          s.u(0); s.u(0); s.u(NONE); s.u(0); s.u(0); s.f(0); s.f(0); s.f(0); s.f(0);
        } else {
          s.u(a.view ? a.view._id : 0);
          s.u(a.resolveTarget ? a.resolveTarget._id : 0);
          s.opt(a.depthSlice);
          s.u(a.loadOp === "clear" ? 1 : 0);
          s.u(a.storeOp === "discard" ? 1 : 0);
          const [r, gr, b, al] = parseColor(a.clearValue);
          s.f(r); s.f(gr); s.f(b); s.f(al);
        }
      }
      const ds = desc.depthStencilAttachment;
      if (ds) {
        s.u(1);
        s.u(ds.view._id);
        s.u(ds.depthLoadOp === "clear" ? 2 : ds.depthLoadOp === "load" ? 1 : 0);
        s.u(ds.depthStoreOp === "discard" ? 2 : ds.depthStoreOp === "store" ? 1 : 0);
        s.f(ds.depthClearValue ?? 1.0);
        s.u(ds.depthReadOnly ? 1 : 0);
        s.u(ds.stencilLoadOp === "clear" ? 2 : ds.stencilLoadOp === "load" ? 1 : 0);
        s.u(ds.stencilStoreOp === "discard" ? 2 : ds.stencilStoreOp === "store" ? 1 : 0);
        s.u(ds.stencilClearValue ?? 0);
        s.u(ds.stencilReadOnly ? 1 : 0);
      } else {
        s.u(0);
      }
      s.u(desc.occlusionQuerySet ? desc.occlusionQuerySet._id : 0);
      const ts = desc.timestampWrites;
      if (ts && ts.querySet) {
        s.u(ts.querySet._id);
        s.opt(ts.beginningOfPassWriteIndex);
        s.opt(ts.endOfPassWriteIndex);
      } else {
        s.u(0); s.u(NONE); s.u(NONE);
      }
      return new GPURenderPassEncoder(s, desc.label);
    }
    beginComputePass(desc = {}) {
      const s = this._s;
      s.u(OP.BEGIN_COMPUTE_PASS);
      const ts = desc.timestampWrites;
      if (ts && ts.querySet) {
        s.u(ts.querySet._id);
        s.opt(ts.beginningOfPassWriteIndex);
        s.opt(ts.endOfPassWriteIndex);
      } else {
        s.u(0); s.u(NONE); s.u(NONE);
      }
      return new GPUComputePassEncoder(s, desc.label);
    }
    copyBufferToBuffer(src, srcOff, dst, dstOff, size) {
      const s = this._s;
      s.u(OP.COPY_B2B); s.u(src._id); s.u(srcOff); s.u(dst._id); s.u(dstOff); s.u(size);
    }
    copyBufferToTexture(src, dst, copySize) {
      const s = this._s;
      const [ox, oy, oz] = parseOrigin(dst.origin);
      const [w, h, d] = parseExtent(copySize);
      s.u(OP.COPY_B2T);
      s.u(src.buffer._id); s.u(src.offset || 0); s.opt(src.bytesPerRow); s.opt(src.rowsPerImage);
      s.u(dst.texture._id); s.u(dst.mipLevel || 0); s.u(ox); s.u(oy); s.u(oz); s.u(aspectCode(dst.aspect));
      s.u(w); s.u(h); s.u(d);
    }
    copyTextureToBuffer(src, dst, copySize) {
      const s = this._s;
      const [ox, oy, oz] = parseOrigin(src.origin);
      const [w, h, d] = parseExtent(copySize);
      s.u(OP.COPY_T2B);
      s.u(src.texture._id); s.u(src.mipLevel || 0); s.u(ox); s.u(oy); s.u(oz); s.u(aspectCode(src.aspect));
      s.u(dst.buffer._id); s.u(dst.offset || 0); s.opt(dst.bytesPerRow); s.opt(dst.rowsPerImage);
      s.u(w); s.u(h); s.u(d);
    }
    copyTextureToTexture(src, dst, copySize) {
      const s = this._s;
      const [sx, sy, sz] = parseOrigin(src.origin);
      const [dx, dy, dz] = parseOrigin(dst.origin);
      const [w, h, d] = parseExtent(copySize);
      s.u(OP.COPY_T2T);
      s.u(src.texture._id); s.u(src.mipLevel || 0); s.u(sx); s.u(sy); s.u(sz); s.u(aspectCode(src.aspect));
      s.u(dst.texture._id); s.u(dst.mipLevel || 0); s.u(dx); s.u(dy); s.u(dz); s.u(aspectCode(dst.aspect));
      s.u(w); s.u(h); s.u(d);
    }
    clearBuffer(buf, offset = 0, size = undefined) {
      this._s.u(OP.CLEAR_BUFFER); this._s.u(buf._id); this._s.u(offset); this._s.opt(size);
    }
    resolveQuerySet(qs, first, count, dst, off) {
      this._s.u(OP.RESOLVE_QUERY_SET); this._s.u(qs._id); this._s.u(first); this._s.u(count); this._s.u(dst._id); this._s.u(off);
    }
    pushDebugGroup() {}
    popDebugGroup() {}
    insertDebugMarker() {}
    finish(desc = {}) {
      const id = N.finishEncoder(this._s.slice());
      return new GPUCommandBuffer(id, desc.label);
    }
  }

  // --- Queue, Device, Adapter, GPU, CanvasContext ---
  class GPUQueue {
    constructor() { this.label = ""; }
    submit(commandBuffers) {
      const ids = commandBuffers.map((c) => c._id);
      N.submit(ids);
    }
    writeBuffer(buf, bufferOffset, data, dataOffset = 0, size = undefined) {
      const bytes = asBytes(data, dataOffset, size);
      if (bytes.byteLength === 0) return;
      N.writeBuffer(buf._id, bufferOffset, bytes);
    }
    writeTexture(dst, data, dataLayout, size) {
      const off = dataLayout.offset || 0;
      const bytes = ArrayBuffer.isView(data)
        ? new Uint8Array(data.buffer, data.byteOffset + off, Math.max(0, data.byteLength - off))
        : new Uint8Array(data, off, Math.max(0, data.byteLength - off));
      const [ox, oy, oz] = parseOrigin(dst.origin);
      const [w, h, d] = parseExtent(size);
      N.writeTexture(
        [
          dst.texture._id,
          dst.mipLevel || 0,
          ox, oy, oz,
          aspectCode(dst.aspect),
          dataLayout.bytesPerRow ?? 0,
          dataLayout.rowsPerImage ?? 0,
          w, h, d,
        ],
        bytes
      );
    }
    copyExternalImageToTexture(src, dst, copySize) {
      const img = src.source;
      if (!img) return;
      let raw = img._data;
      if (!raw && typeof img._readRgba8 === "function") {
        raw = img._readRgba8();
      }
      if (!raw && img.data instanceof Uint8ClampedArray) {
        raw = new Uint8Array(img.data.buffer, img.data.byteOffset, img.data.byteLength);
      }
      if (!raw) return;
      const srcW = img.width || 0;
      const srcH = img.height || 0;
      const [cw, ch] = parseExtent(copySize);
      const [ox, oy] = parseOrigin(src.origin);
      const flipY = !!src.flipY;
      let out;
      if (!flipY && ox === 0 && oy === 0 && cw === srcW && ch === srcH) {
        out = raw;
      } else {
        out = new Uint8Array(cw * ch * 4);
        for (let y = 0; y < ch; y++) {
          const sy = flipY ? (oy + ch - 1 - y) : (oy + y);
          if (sy < 0 || sy >= srcH) continue;
          const sOff = (sy * srcW + ox) * 4;
          const dOff = y * cw * 4;
          out.set(raw.subarray(sOff, sOff + cw * 4), dOff);
        }
      }
      this.writeTexture(dst, out, { bytesPerRow: cw * 4, rowsPerImage: ch }, [cw, ch, 1]);
    }
    onSubmittedWorkDone() {
      return Promise.resolve();
    }
  }

  class GPUDevice extends EventTarget {
    constructor(info) {
      super();
      this.label = "";
      this.features = new Set(info.features);
      this.limits = Object.freeze({ ...info.limits });
      this.queue = new GPUQueue();
      this.lost = new Promise(() => {});
      this.adapterInfo = Object.freeze({ ...info.adapterInfo });
    }
    createBuffer(desc) {
      const id = N.createBuffer(desc.size, desc.usage, !!desc.mappedAtCreation, desc.label || "");
      return new GPUBuffer(id, desc);
    }
    createTexture(desc) {
      const id = N.createTexture(toJSON(desc));
      return new GPUTexture(id, desc, false);
    }
    createSampler(desc = {}) {
      return new GPUSampler(N.createSampler(toJSON(desc)), desc.label);
    }
    createBindGroupLayout(desc) {
      return new GPUBindGroupLayout(N.createBindGroupLayout(toJSON(desc)), desc.label);
    }
    createPipelineLayout(desc) {
      return new GPUPipelineLayout(N.createPipelineLayout(toJSON(desc)), desc.label);
    }
    createBindGroup(desc) {
      return new GPUBindGroup(N.createBindGroup(toJSON(desc)), desc.label);
    }
    createShaderModule(desc) {
      return new GPUShaderModule(N.createShaderModule(desc.code, desc.label || ""), desc.label);
    }
    createRenderPipeline(desc) {
      return new GPURenderPipeline(N.createRenderPipeline(toJSON(desc)), desc.label);
    }
    createRenderPipelineAsync(desc) {
      try {
        return Promise.resolve(this.createRenderPipeline(desc));
      } catch (e) {
        return Promise.reject(new GPUPipelineError(String(e)));
      }
    }
    createComputePipeline(desc) {
      return new GPUComputePipeline(N.createComputePipeline(toJSON(desc)), desc.label);
    }
    createComputePipelineAsync(desc) {
      try {
        return Promise.resolve(this.createComputePipeline(desc));
      } catch (e) {
        return Promise.reject(new GPUPipelineError(String(e)));
      }
    }
    createQuerySet(desc) {
      return new GPUQuerySet(N.createQuerySet(desc.type, desc.count), desc);
    }
    createCommandEncoder(desc = {}) {
      return new GPUCommandEncoder(desc.label);
    }
    createRenderBundleEncoder(desc = {}) {
      return new GPURenderBundleEncoder(desc);
    }
    pushErrorScope() {}
    popErrorScope() { return Promise.resolve(null); }
    destroy() {}
  }

  class GPUAdapter {
    constructor(info) {
      this._info = info;
      this.features = new Set(info.features);
      this.limits = Object.freeze({ ...info.limits });
      this.info = Object.freeze({ ...info.adapterInfo });
      this.isFallbackAdapter = false;
    }
    requestDevice() {
      return Promise.resolve(new GPUDevice(this._info));
    }
    requestAdapterInfo() {
      return Promise.resolve(this.info);
    }
  }

  class GPUCanvasContext {
    constructor(canvas) {
      this.canvas = canvas;
      this._format = N.preferredFormat();
      this._usage = GPUTextureUsage.RENDER_ATTACHMENT;
      this._opaque = true;
    }
    configure(cfg) {
      this._format = cfg.format || N.preferredFormat();
      this._usage = cfg.usage ?? GPUTextureUsage.RENDER_ATTACHMENT;
      this._opaque = (cfg.alphaMode ?? "opaque") === "opaque";
      N.canvasConfigure(this._format, this._usage, this._opaque);
    }
    unconfigure() {}
    getCurrentTexture() {
      const id = N.canvasCurrentTexture();
      return new GPUTexture(
        id,
        {
          size: [this.canvas.width, this.canvas.height, 1],
          format: this._format,
          usage: this._usage,
        },
        true
      );
    }
  }
  g.GPUCanvasContext = GPUCanvasContext;

  class GPU {
    requestAdapter() {
      const info = JSON.parse(N.adapterInfo());
      return Promise.resolve(new GPUAdapter(info));
    }
    getPreferredCanvasFormat() {
      return N.preferredFormat();
    }
  }

  g.GPU = GPU;
  g.GPUAdapter = GPUAdapter;
  g.GPUDevice = GPUDevice;
  g.GPUQueue = GPUQueue;
  g.GPUBuffer = GPUBuffer;
  g.GPUTexture = GPUTexture;
  g.GPUTextureView = GPUTextureView;
  g.GPUSampler = GPUSampler;
  g.GPUBindGroupLayout = GPUBindGroupLayout;
  g.GPUPipelineLayout = GPUPipelineLayout;
  g.GPUBindGroup = GPUBindGroup;
  g.GPUShaderModule = GPUShaderModule;
  g.GPURenderPipeline = GPURenderPipeline;
  g.GPUComputePipeline = GPUComputePipeline;
  g.GPUCommandEncoder = GPUCommandEncoder;
  g.GPURenderPassEncoder = GPURenderPassEncoder;
  g.GPUComputePassEncoder = GPUComputePassEncoder;
  g.GPURenderBundleEncoder = GPURenderBundleEncoder;
  g.GPURenderBundle = GPURenderBundle;
  g.GPUCommandBuffer = GPUCommandBuffer;
  g.GPUQuerySet = GPUQuerySet;
  g.navigator.gpu = new GPU();

  // Register on `bevy_js`'s pluggable canvas context table.
  g.__bevyCanvasContexts = g.__bevyCanvasContexts || Object.create(null);
  g.__bevyCanvasContexts["webgpu"] = (canvas) => {
    if (!canvas._isPrimary && (!g.__bevyPrimaryCanvas || !g.__bevyPrimaryCanvas._contexts?.webgpu)) {
      canvas._isPrimary = true;
      g.__bevyPrimaryCanvas = canvas;
    }
    if (canvas._isPrimary) {
      N.canvasResize(canvas.width, canvas.height);
      if (Array.isArray(canvas._resizeHooks)) {
        canvas._resizeHooks.push((w, h) => {
          if (canvas._isPrimary) N.canvasResize(w, h);
        });
      }
    }
    return new GPUCanvasContext(canvas);
  };
})
