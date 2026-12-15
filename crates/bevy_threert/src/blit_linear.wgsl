struct LinearBlitParams {
    width: u32,
    height: u32,
    use_auto_exposure: u32,
    encode_srgb: u32,
    manual_exposure: f32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

@group(0) @binding(0) var<uniform> params: LinearBlitParams;
@group(0) @binding(1) var<storage, read> linear_pixels: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> ae_state: array<vec4<f32>>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    var out: VsOut;
    out.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(x, y);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let x = min(u32(in.uv.x * f32(params.width)), params.width - 1u);
    let y = min(u32(in.uv.y * f32(params.height)), params.height - 1u);
    let raw = linear_pixels[y * params.width + x].rgb;
    let finite_mask = (raw == raw) & (abs(raw) < vec3<f32>(1e30));
    let sanitized = max(select(vec3<f32>(0.0), raw, finite_mask), vec3<f32>(0.0));
    var exposure = params.manual_exposure;
    if params.use_auto_exposure != 0u && ae_state[0].w > 0.5 {
        exposure = ae_state[0].x;
    }
    var rgb = sanitized * exposure;
    if params.encode_srgb != 0u {
        let clamped = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        rgb = select(
            1.055 * pow(clamped, vec3<f32>(1.0 / 2.4)) - 0.055,
            clamped * 12.92,
            clamped < vec3<f32>(0.0031308),
        );
    }
    return vec4<f32>(rgb, 1.0);
}
