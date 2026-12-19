// HTML5 DOMMatrixReadOnly and DOMMatrix (2D/3D affine transform math).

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

