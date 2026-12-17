// Mounts globalThis.__engine backed by __native_path (threert-render World + LiveCore),
// matching ThreeRT's path/js/index.ts so @threert/three (ThreeRTRenderer) and @threert/scene
// run natively on Bevy's shared wgpu device.
(function () {
  const g = globalThis;
  const N = g.__native_path;
  if (!N) return;

  function toU8(data) {
    if (!data) return null;
    if (data instanceof Uint8Array) return data;
    if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    if (data instanceof ArrayBuffer) return new Uint8Array(data);
    return null;
  }

  function toF32(data) {
    if (!data) return null;
    if (data instanceof Float32Array) return data;
    if (ArrayBuffer.isView(data)) return new Float32Array(data.buffer, data.byteOffset, data.byteLength / 4);
    if (Array.isArray(data)) return new Float32Array(data);
    return null;
  }

  function toU32(data) {
    if (!data) return null;
    if (data instanceof Uint32Array) return data;
    if (ArrayBuffer.isView(data)) return new Uint32Array(data.buffer, data.byteOffset, data.byteLength / 4);
    if (Array.isArray(data)) return new Uint32Array(data);
    return null;
  }

  g.__engine = {
    info: () => JSON.parse(N.info()),
    geometry: (id, p, n, uv, idx, groups = null, colors = null) =>
      N.geometry(id, [toF32(p), toF32(n), toF32(uv), toU32(idx), toU32(groups), toF32(colors)]),
    texture: (id, desc, data = null) => N.texture(id, JSON.stringify(desc), toU8(data)),
    shader: (name, code, helpers = "") => N.shader(String(name), String(code), String(helpers || "")),
    volumeFunction: (name, code, helpers = "") => N.volumeFunction(String(name), String(code), String(helpers || "")),
    particleFunction: (name, code, helpers = "") => N.particleFunction(String(name), String(code), String(helpers || "")),
    particleData: (id, rows, data) => N.particleData(id, rows | 0, toF32(data)),
    material: (id, desc) => N.material(id, JSON.stringify(desc)),
    object: (id, desc) => N.object(id, JSON.stringify(desc)),
    transform: (id, trs) => N.transform(id, toF32(trs)),
    matrix: (id, m) => N.matrix(id, toF32(m)),
    instances: (id, count, matrices, colors = null, customData = null) =>
      N.instances(id, count | 0, toF32(matrices), toF32(colors), toF32(customData)),
    visible: (id, v) => N.visible(id, !!v),
    power: (id, p) => N.power(id, +p),
    customData: (id, v0, v1, v2, v3) => N.customData(id, +v0, +v1, +v2, +v3),
    light: (id, desc) => N.light(id, JSON.stringify(desc)),
    camera: (id, desc) => N.camera(id, JSON.stringify(desc)),
    remove: (id) => N.remove(id),
    environment: (desc) => N.environment(JSON.stringify(desc)),
    settings: (desc) => N.settings(JSON.stringify(desc)),
    setRendering: (req) => N.setRendering(JSON.stringify(req)),
    renderingStatus: () => JSON.parse(N.renderingStatus()),
    renderFrame: (width, height, dt = 1 / 60) => JSON.parse(N.renderFrame(width | 0, height | 0, +dt)),
    pick: (u, v) => {
      const s = N.pick(+u, +v);
      return s ? JSON.parse(s) : null;
    },
  };
})();
