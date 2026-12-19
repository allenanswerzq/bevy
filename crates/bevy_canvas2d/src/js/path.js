// Path2D and HTML5 path geometry builders (roundRect, arcTo, ellipse, SVG paths).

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

