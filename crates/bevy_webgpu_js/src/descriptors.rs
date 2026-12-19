//! JSON descriptor parsers for WebGPU creation calls targeting `wgpu 30`.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use serde_json::Value as J;

use crate::{formats as fmt, slab::Slab};

type R<T> = Result<T, String>;

fn ty_err(m: impl Into<String>) -> String {
    format!("TypeError: {}", m.into())
}

fn s<'a>(j: &'a J, k: &str) -> Option<&'a str> {
    j.get(k).and_then(J::as_str)
}

fn u(j: &J, k: &str) -> Option<u32> {
    j.get(k)
        .and_then(J::as_u64)
        .and_then(|v| u32::try_from(v).ok())
}

fn u64_opt(j: &J, k: &str) -> Option<u64> {
    j.get(k).and_then(J::as_u64)
}

fn i(j: &J, k: &str) -> Option<i32> {
    j.get(k)
        .and_then(J::as_i64)
        .and_then(|v| i32::try_from(v).ok())
}

fn f(j: &J, k: &str) -> Option<f32> {
    j.get(k).and_then(J::as_f64).map(|v| v as f32)
}

fn b(j: &J, k: &str) -> Option<bool> {
    j.get(k).and_then(J::as_bool)
}

pub fn label<'a>(j: &'a J) -> Option<&'a str> {
    s(j, "label").filter(|x| !x.is_empty())
}

pub fn buffer_usage(bits: u32) -> wgpu::BufferUsages {
    let mut out = wgpu::BufferUsages::empty();
    if bits & 1 != 0 {
        out |= wgpu::BufferUsages::MAP_READ;
    }
    if bits & 2 != 0 {
        out |= wgpu::BufferUsages::MAP_WRITE;
    }
    if bits & 4 != 0 {
        out |= wgpu::BufferUsages::COPY_SRC;
    }
    if bits & 8 != 0 {
        out |= wgpu::BufferUsages::COPY_DST;
    }
    if bits & 16 != 0 {
        out |= wgpu::BufferUsages::INDEX;
    }
    if bits & 32 != 0 {
        out |= wgpu::BufferUsages::VERTEX;
    }
    if bits & 64 != 0 {
        out |= wgpu::BufferUsages::UNIFORM;
    }
    if bits & 128 != 0 {
        out |= wgpu::BufferUsages::STORAGE;
    }
    if bits & 256 != 0 {
        out |= wgpu::BufferUsages::INDIRECT;
    }
    if bits & 512 != 0 {
        out |= wgpu::BufferUsages::QUERY_RESOLVE;
    }
    out
}

pub fn texture_usage(bits: u32) -> wgpu::TextureUsages {
    let mut out = wgpu::TextureUsages::empty();
    if bits & 1 != 0 {
        out |= wgpu::TextureUsages::COPY_SRC;
    }
    if bits & 2 != 0 {
        out |= wgpu::TextureUsages::COPY_DST;
    }
    if bits & 4 != 0 {
        out |= wgpu::TextureUsages::TEXTURE_BINDING;
    }
    if bits & 8 != 0 {
        out |= wgpu::TextureUsages::STORAGE_BINDING;
    }
    if bits & 16 != 0 {
        out |= wgpu::TextureUsages::RENDER_ATTACHMENT;
    }
    out
}

pub fn shader_stages(bits: u32) -> wgpu::ShaderStages {
    let mut out = wgpu::ShaderStages::empty();
    if bits & 1 != 0 {
        out |= wgpu::ShaderStages::VERTEX;
    }
    if bits & 2 != 0 {
        out |= wgpu::ShaderStages::FRAGMENT;
    }
    if bits & 4 != 0 {
        out |= wgpu::ShaderStages::COMPUTE;
    }
    out
}

pub fn extent(j: &J) -> R<wgpu::Extent3d> {
    if let Some(arr) = j.as_array() {
        let w = arr
            .first()
            .and_then(J::as_u64)
            .ok_or_else(|| ty_err("extent[0] missing"))? as u32;
        let h = arr.get(1).and_then(J::as_u64).unwrap_or(1) as u32;
        let d = arr.get(2).and_then(J::as_u64).unwrap_or(1) as u32;
        Ok(wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: d,
        })
    } else if j.is_object() {
        let w = u(j, "width").ok_or_else(|| ty_err("extent.width missing"))?;
        let h = u(j, "height").unwrap_or(1);
        let d = u(j, "depthOrArrayLayers").unwrap_or(1);
        Ok(wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: d,
        })
    } else {
        Err(ty_err("extent must be array or object"))
    }
}

#[expect(
    dead_code,
    reason = "WebGPU buffer binding metadata retained for spec completeness"
)]
pub fn origin(j: Option<&J>) -> R<wgpu::Origin3d> {
    let Some(j) = j else {
        return Ok(wgpu::Origin3d::ZERO);
    };
    if j.is_null() {
        return Ok(wgpu::Origin3d::ZERO);
    }
    if let Some(arr) = j.as_array() {
        Ok(wgpu::Origin3d {
            x: arr.first().and_then(J::as_u64).unwrap_or(0) as u32,
            y: arr.get(1).and_then(J::as_u64).unwrap_or(0) as u32,
            z: arr.get(2).and_then(J::as_u64).unwrap_or(0) as u32,
        })
    } else if j.is_object() {
        Ok(wgpu::Origin3d {
            x: u(j, "x").unwrap_or(0),
            y: u(j, "y").unwrap_or(0),
            z: u(j, "z").unwrap_or(0),
        })
    } else {
        Err(ty_err("origin must be array or object"))
    }
}

pub struct TextureSpec {
    pub size: wgpu::Extent3d,
    pub mip_level_count: u32,
    pub sample_count: u32,
    pub dimension: wgpu::TextureDimension,
    pub format: wgpu::TextureFormat,
    pub usage: wgpu::TextureUsages,
    pub view_formats: Vec<wgpu::TextureFormat>,
}

pub fn texture(j: &J) -> R<TextureSpec> {
    let size = extent(
        j.get("size")
            .ok_or_else(|| ty_err("texture.size missing"))?,
    )?;
    let format_str = s(j, "format").ok_or_else(|| ty_err("texture.format missing"))?;
    let format = fmt::texture_format(format_str)
        .ok_or_else(|| ty_err(format!("unknown texture format {format_str}")))?;
    let dimension = match s(j, "dimension") {
        Some(d) => fmt::texture_dimension(d)
            .ok_or_else(|| ty_err(format!("unknown texture dimension {d}")))?,
        None => wgpu::TextureDimension::D2,
    };
    let usage = texture_usage(u(j, "usage").unwrap_or(0));
    let mut view_formats = Vec::new();
    if let Some(arr) = j.get("viewFormats").and_then(J::as_array) {
        for v in arr {
            let fs = v
                .as_str()
                .ok_or_else(|| ty_err("viewFormats entry must be string"))?;
            view_formats.push(
                fmt::texture_format(fs)
                    .ok_or_else(|| ty_err(format!("unknown viewFormat {fs}")))?,
            );
        }
    }
    Ok(TextureSpec {
        size,
        mip_level_count: u(j, "mipLevelCount").unwrap_or(1),
        sample_count: u(j, "sampleCount").unwrap_or(1),
        dimension,
        format,
        usage,
        view_formats,
    })
}

pub fn view(j: &J) -> R<wgpu::TextureViewDescriptor<'static>> {
    let format = match s(j, "format") {
        Some(fs) => Some(
            fmt::texture_format(fs).ok_or_else(|| ty_err(format!("unknown view format {fs}")))?,
        ),
        None => None,
    };
    let dimension = match s(j, "dimension") {
        Some(ds) => Some(
            fmt::view_dimension(ds)
                .ok_or_else(|| ty_err(format!("unknown view dimension {ds}")))?,
        ),
        None => None,
    };
    let aspect = match s(j, "aspect") {
        Some(a) => fmt::aspect(a).ok_or_else(|| ty_err(format!("unknown aspect {a}")))?,
        None => wgpu::TextureAspect::All,
    };
    let usage = u(j, "usage").map(texture_usage);
    Ok(wgpu::TextureViewDescriptor {
        label: None,
        format,
        dimension,
        usage,
        aspect,
        base_mip_level: u(j, "baseMipLevel").unwrap_or(0),
        mip_level_count: u(j, "mipLevelCount"),
        base_array_layer: u(j, "baseArrayLayer").unwrap_or(0),
        array_layer_count: u(j, "arrayLayerCount"),
    })
}

pub fn sampler(j: &J) -> R<wgpu::SamplerDescriptor<'static>> {
    let addr = |k: &str| -> R<wgpu::AddressMode> {
        match s(j, k) {
            Some(v) => {
                fmt::address_mode(v).ok_or_else(|| ty_err(format!("unknown addressMode {v}")))
            }
            None => Ok(wgpu::AddressMode::ClampToEdge),
        }
    };
    let filt = |k: &str| -> R<wgpu::FilterMode> {
        match s(j, k) {
            Some(v) => fmt::filter(v).ok_or_else(|| ty_err(format!("unknown filter {v}"))),
            None => Ok(wgpu::FilterMode::Nearest),
        }
    };
    let mip_filt = match s(j, "mipmapFilter") {
        Some(v) => {
            fmt::mipmap_filter(v).ok_or_else(|| ty_err(format!("unknown mipmapFilter {v}")))?
        }
        None => wgpu::MipmapFilterMode::Nearest,
    };
    let compare = match s(j, "compare") {
        Some(v) => Some(fmt::compare(v).ok_or_else(|| ty_err(format!("unknown compare {v}")))?),
        None => None,
    };
    Ok(wgpu::SamplerDescriptor {
        label: None,
        address_mode_u: addr("addressModeU")?,
        address_mode_v: addr("addressModeV")?,
        address_mode_w: addr("addressModeW")?,
        mag_filter: filt("magFilter")?,
        min_filter: filt("minFilter")?,
        mipmap_filter: mip_filt,
        lod_min_clamp: f(j, "lodMinClamp").unwrap_or(0.0),
        lod_max_clamp: f(j, "lodMaxClamp").unwrap_or(32.0),
        compare,
        anisotropy_clamp: u(j, "maxAnisotropy").unwrap_or(1).clamp(1, 16) as u16,
        border_color: None,
    })
}

pub fn bind_group_layout(j: &J) -> R<Vec<wgpu::BindGroupLayoutEntry>> {
    let arr = j
        .get("entries")
        .and_then(J::as_array)
        .ok_or_else(|| ty_err("bindGroupLayout.entries missing"))?;
    let mut out = Vec::with_capacity(arr.len());
    for e in arr {
        let binding = u(e, "binding").ok_or_else(|| ty_err("entry.binding missing"))?;
        let visibility = shader_stages(u(e, "visibility").unwrap_or(0));
        let ty = if let Some(buf) = e.get("buffer").filter(|v| !v.is_null()) {
            let bty = match s(buf, "type").unwrap_or("uniform") {
                "uniform" => wgpu::BufferBindingType::Uniform,
                "storage" => wgpu::BufferBindingType::Storage { read_only: false },
                "read-only-storage" => wgpu::BufferBindingType::Storage { read_only: true },
                other => return Err(ty_err(format!("unknown buffer binding type {other}"))),
            };
            let min_binding_size =
                u64_opt(buf, "minBindingSize").and_then(core::num::NonZeroU64::new);
            wgpu::BindingType::Buffer {
                ty: bty,
                has_dynamic_offset: b(buf, "hasDynamicOffset").unwrap_or(false),
                min_binding_size,
            }
        } else if let Some(samp) = e.get("sampler").filter(|v| !v.is_null()) {
            let sty = match s(samp, "type").unwrap_or("filtering") {
                "filtering" => wgpu::SamplerBindingType::Filtering,
                "non-filtering" => wgpu::SamplerBindingType::NonFiltering,
                "comparison" => wgpu::SamplerBindingType::Comparison,
                other => return Err(ty_err(format!("unknown sampler binding type {other}"))),
            };
            wgpu::BindingType::Sampler(sty)
        } else if let Some(tex) = e.get("texture").filter(|v| !v.is_null()) {
            let sample_type = match s(tex, "sampleType").unwrap_or("float") {
                "float" => wgpu::TextureSampleType::Float { filterable: true },
                "unfilterable-float" => wgpu::TextureSampleType::Float { filterable: false },
                "depth" => wgpu::TextureSampleType::Depth,
                "sint" => wgpu::TextureSampleType::Sint,
                "uint" => wgpu::TextureSampleType::Uint,
                other => return Err(ty_err(format!("unknown texture sampleType {other}"))),
            };
            let view_dimension = match s(tex, "viewDimension") {
                Some(d) => fmt::view_dimension(d)
                    .ok_or_else(|| ty_err(format!("unknown viewDimension {d}")))?,
                None => wgpu::TextureViewDimension::D2,
            };
            wgpu::BindingType::Texture {
                sample_type,
                view_dimension,
                multisampled: b(tex, "multisampled").unwrap_or(false),
            }
        } else if let Some(stex) = e.get("storageTexture").filter(|v| !v.is_null()) {
            let access = match s(stex, "access").unwrap_or("write-only") {
                "write-only" => wgpu::StorageTextureAccess::WriteOnly,
                "read-only" => wgpu::StorageTextureAccess::ReadOnly,
                "read-write" => wgpu::StorageTextureAccess::ReadWrite,
                other => return Err(ty_err(format!("unknown storageTexture access {other}"))),
            };
            let fs = s(stex, "format").ok_or_else(|| ty_err("storageTexture.format missing"))?;
            let format = fmt::texture_format(fs)
                .ok_or_else(|| ty_err(format!("unknown storageTexture format {fs}")))?;
            let view_dimension = match s(stex, "viewDimension") {
                Some(d) => fmt::view_dimension(d)
                    .ok_or_else(|| ty_err(format!("unknown viewDimension {d}")))?,
                None => wgpu::TextureViewDimension::D2,
            };
            wgpu::BindingType::StorageTexture {
                access,
                format,
                view_dimension,
            }
        } else {
            return Err(ty_err("bindGroupLayout entry has no binding type"));
        };
        out.push(wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        });
    }
    Ok(out)
}

pub fn pipeline_layout(j: &J) -> R<Vec<Option<u32>>> {
    let arr = j
        .get("bindGroupLayouts")
        .and_then(J::as_array)
        .ok_or_else(|| ty_err("pipelineLayout.bindGroupLayouts missing"))?;
    let mut out = Vec::with_capacity(arr.len());
    for v in arr {
        if v.is_null() {
            out.push(None);
        } else {
            let id = v
                .as_u64()
                .ok_or_else(|| ty_err("bindGroupLayouts entry must be id or null"))?
                as u32;
            out.push(Some(id));
        }
    }
    Ok(out)
}

pub enum BindEntrySpec {
    Buffer {
        binding: u32,
        buffer: u32,
        offset: u64,
        size: Option<core::num::NonZeroU64>,
    },
    Sampler {
        binding: u32,
        sampler: u32,
    },
    TextureView {
        binding: u32,
        view: u32,
    },
}

pub struct BindGroupSpec {
    pub layout: u32,
    pub entries: Vec<BindEntrySpec>,
}

pub fn bind_group(j: &J, slab: &Slab) -> R<BindGroupSpec> {
    let layout = u(j, "layout").ok_or_else(|| ty_err("bindGroup.layout missing"))?;
    let arr = j
        .get("entries")
        .and_then(J::as_array)
        .ok_or_else(|| ty_err("bindGroup.entries missing"))?;
    let mut entries = Vec::with_capacity(arr.len());
    for e in arr {
        let binding = u(e, "binding").ok_or_else(|| ty_err("bindGroup entry.binding missing"))?;
        let res = e
            .get("resource")
            .ok_or_else(|| ty_err("bindGroup entry.resource missing"))?;
        if let Some(id) = res.as_u64() {
            let id = id as u32;
            match slab.get(id) {
                Some(crate::slab::Res::Sampler(_)) => entries.push(BindEntrySpec::Sampler {
                    binding,
                    sampler: id,
                }),
                Some(crate::slab::Res::View(_)) => {
                    entries.push(BindEntrySpec::TextureView { binding, view: id });
                }
                Some(other) => {
                    return Err(ty_err(format!(
                        "unexpected bindGroup resource {}",
                        other.kind()
                    )))
                }
                None => return Err(format!("invalid bindGroup resource id {id}")),
            }
        } else if res.is_object() {
            let buffer = u(res, "buffer").ok_or_else(|| ty_err("buffer binding missing buffer"))?;
            let offset = u64_opt(res, "offset").unwrap_or(0);
            let size = u64_opt(res, "size").and_then(core::num::NonZeroU64::new);
            entries.push(BindEntrySpec::Buffer {
                binding,
                buffer,
                offset,
                size,
            });
        } else {
            return Err(ty_err("bindGroup entry.resource must be id or object"));
        }
    }
    Ok(BindGroupSpec { layout, entries })
}

fn parse_constants(j: &J) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    if let Some(obj) = j.get("constants").and_then(J::as_object) {
        for (k, v) in obj {
            let val = if let Some(n) = v.as_f64() {
                n
            } else if let Some(bv) = v.as_bool() {
                if bv {
                    1.0
                } else {
                    0.0
                }
            } else {
                0.0
            };
            out.push((k.clone(), val));
        }
    }
    out
}

pub struct VertexBufferLayoutSpec {
    pub array_stride: u64,
    pub step_mode: wgpu::VertexStepMode,
    pub attributes: Vec<wgpu::VertexAttribute>,
}

pub struct FragmentSpec {
    pub module: u32,
    pub entry_point: Option<String>,
    pub constants: Vec<(String, f64)>,
    pub targets: Vec<Option<wgpu::ColorTargetState>>,
}

pub struct RenderPipelineSpec {
    pub layout: Option<u32>,
    pub vertex_module: u32,
    pub vertex_entry_point: Option<String>,
    pub vertex_constants: Vec<(String, f64)>,
    pub vertex_buffers: Vec<VertexBufferLayoutSpec>,
    pub primitive: wgpu::PrimitiveState,
    pub depth_stencil: Option<wgpu::DepthStencilState>,
    pub multisample: wgpu::MultisampleState,
    pub fragment: Option<FragmentSpec>,
}

fn parse_blend_component(j: Option<&J>) -> R<wgpu::BlendComponent> {
    let Some(j) = j else {
        return Ok(wgpu::BlendComponent::REPLACE);
    };
    let src_factor = match s(j, "srcFactor") {
        Some(v) => fmt::blend_factor(v).ok_or_else(|| ty_err(format!("unknown srcFactor {v}")))?,
        None => wgpu::BlendFactor::One,
    };
    let dst_factor = match s(j, "dstFactor") {
        Some(v) => fmt::blend_factor(v).ok_or_else(|| ty_err(format!("unknown dstFactor {v}")))?,
        None => wgpu::BlendFactor::Zero,
    };
    let operation = match s(j, "operation") {
        Some(v) => fmt::blend_op(v).ok_or_else(|| ty_err(format!("unknown blend op {v}")))?,
        None => wgpu::BlendOperation::Add,
    };
    Ok(wgpu::BlendComponent {
        src_factor,
        dst_factor,
        operation,
    })
}

fn parse_stencil_face(j: Option<&J>) -> R<wgpu::StencilFaceState> {
    let Some(j) = j else {
        return Ok(wgpu::StencilFaceState::IGNORE);
    };
    let compare = match s(j, "compare") {
        Some(v) => fmt::compare(v).ok_or_else(|| ty_err(format!("unknown stencil compare {v}")))?,
        None => wgpu::CompareFunction::Always,
    };
    let op = |k: &str| -> R<wgpu::StencilOperation> {
        match s(j, k) {
            Some(v) => fmt::stencil_op(v).ok_or_else(|| ty_err(format!("unknown stencil op {v}"))),
            None => Ok(wgpu::StencilOperation::Keep),
        }
    };
    Ok(wgpu::StencilFaceState {
        compare,
        fail_op: op("failOp")?,
        depth_fail_op: op("depthFailOp")?,
        pass_op: op("passOp")?,
    })
}

pub fn render_pipeline(j: &J) -> R<RenderPipelineSpec> {
    let layout = match j.get("layout") {
        Some(v) if v.as_str() == Some("auto") || v.is_null() => None,
        Some(v) => Some(
            v.as_u64()
                .ok_or_else(|| ty_err("pipeline.layout must be 'auto' or id"))? as u32,
        ),
        None => None,
    };

    let vert = j
        .get("vertex")
        .ok_or_else(|| ty_err("renderPipeline.vertex missing"))?;
    let vertex_module = u(vert, "module").ok_or_else(|| ty_err("vertex.module missing"))?;
    let vertex_entry_point = s(vert, "entryPoint").map(ToString::to_string);
    let vertex_constants = parse_constants(vert);

    let mut vertex_buffers = Vec::new();
    if let Some(arr) = vert.get("buffers").and_then(J::as_array) {
        for vb in arr {
            if vb.is_null() {
                vertex_buffers.push(VertexBufferLayoutSpec {
                    array_stride: 0,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: Vec::new(),
                });
                continue;
            }
            let array_stride = u64_opt(vb, "arrayStride").unwrap_or(0);
            let step_mode = match s(vb, "stepMode").unwrap_or("vertex") {
                "vertex" => wgpu::VertexStepMode::Vertex,
                "instance" => wgpu::VertexStepMode::Instance,
                other => return Err(ty_err(format!("unknown stepMode {other}"))),
            };
            let mut attributes = Vec::new();
            if let Some(attrs) = vb.get("attributes").and_then(J::as_array) {
                for a in attrs {
                    let fs = s(a, "format").ok_or_else(|| ty_err("attribute.format missing"))?;
                    let format = fmt::vertex_format(fs)
                        .ok_or_else(|| ty_err(format!("unknown vertex format {fs}")))?;
                    let offset = u64_opt(a, "offset").unwrap_or(0);
                    let shader_location = u(a, "shaderLocation")
                        .ok_or_else(|| ty_err("attribute.shaderLocation missing"))?;
                    attributes.push(wgpu::VertexAttribute {
                        format,
                        offset,
                        shader_location,
                    });
                }
            }
            vertex_buffers.push(VertexBufferLayoutSpec {
                array_stride,
                step_mode,
                attributes,
            });
        }
    }

    let prim = j.get("primitive");
    let topology = match prim.and_then(|p| s(p, "topology")) {
        Some(t) => fmt::topology(t).ok_or_else(|| ty_err(format!("unknown topology {t}")))?,
        None => wgpu::PrimitiveTopology::TriangleList,
    };
    let strip_index_format = match prim.and_then(|p| s(p, "stripIndexFormat")) {
        Some(t) => Some(
            fmt::index_format(t).ok_or_else(|| ty_err(format!("unknown stripIndexFormat {t}")))?,
        ),
        None => None,
    };
    let front_face = match prim.and_then(|p| s(p, "frontFace")).unwrap_or("ccw") {
        "ccw" => wgpu::FrontFace::Ccw,
        "cw" => wgpu::FrontFace::Cw,
        other => return Err(ty_err(format!("unknown frontFace {other}"))),
    };
    let cull_mode = match prim.and_then(|p| s(p, "cullMode")).unwrap_or("none") {
        "none" => None,
        "front" => Some(wgpu::Face::Front),
        "back" => Some(wgpu::Face::Back),
        other => return Err(ty_err(format!("unknown cullMode {other}"))),
    };
    let unclipped_depth = prim.and_then(|p| b(p, "unclippedDepth")).unwrap_or(false);
    let primitive = wgpu::PrimitiveState {
        topology,
        strip_index_format,
        front_face,
        cull_mode,
        unclipped_depth,
        polygon_mode: wgpu::PolygonMode::Fill,
        conservative: false,
    };

    let depth_stencil = if let Some(ds) = j.get("depthStencil").filter(|v| !v.is_null()) {
        let fs = s(ds, "format").ok_or_else(|| ty_err("depthStencil.format missing"))?;
        let format = fmt::texture_format(fs)
            .ok_or_else(|| ty_err(format!("unknown depthStencil format {fs}")))?;
        let depth_write_enabled = b(ds, "depthWriteEnabled");
        let depth_compare = match s(ds, "depthCompare") {
            Some(c) => {
                Some(fmt::compare(c).ok_or_else(|| ty_err(format!("unknown depthCompare {c}")))?)
            }
            None => None,
        };
        let stencil = wgpu::StencilState {
            front: parse_stencil_face(ds.get("stencilFront"))?,
            back: parse_stencil_face(ds.get("stencilBack"))?,
            read_mask: u(ds, "stencilReadMask").unwrap_or(0xffff_ffff),
            write_mask: u(ds, "stencilWriteMask").unwrap_or(0xffff_ffff),
        };
        let bias = wgpu::DepthBiasState {
            constant: i(ds, "depthBias").unwrap_or(0),
            slope_scale: f(ds, "depthBiasSlopeScale").unwrap_or(0.0),
            clamp: f(ds, "depthBiasClamp").unwrap_or(0.0),
        };
        Some(wgpu::DepthStencilState {
            format,
            depth_write_enabled,
            depth_compare,
            stencil,
            bias,
        })
    } else {
        None
    };

    let ms = j.get("multisample");
    let multisample = wgpu::MultisampleState {
        count: ms.and_then(|m| u(m, "count")).unwrap_or(1),
        mask: ms.and_then(|m| u64_opt(m, "mask")).unwrap_or(!0),
        alpha_to_coverage_enabled: ms
            .and_then(|m| b(m, "alphaToCoverageEnabled"))
            .unwrap_or(false),
    };

    let fragment = if let Some(frag) = j.get("fragment").filter(|v| !v.is_null()) {
        let module = u(frag, "module").ok_or_else(|| ty_err("fragment.module missing"))?;
        let entry_point = s(frag, "entryPoint").map(ToString::to_string);
        let constants = parse_constants(frag);
        let mut targets = Vec::new();
        if let Some(arr) = frag.get("targets").and_then(J::as_array) {
            for t in arr {
                if t.is_null() {
                    targets.push(None);
                    continue;
                }
                let fs = s(t, "format").ok_or_else(|| ty_err("target.format missing"))?;
                let format = fmt::texture_format(fs)
                    .ok_or_else(|| ty_err(format!("unknown target format {fs}")))?;
                let blend = if let Some(bl) = t.get("blend").filter(|v| !v.is_null()) {
                    Some(wgpu::BlendState {
                        color: parse_blend_component(bl.get("color"))?,
                        alpha: parse_blend_component(bl.get("alpha"))?,
                    })
                } else {
                    None
                };
                let wm = u(t, "writeMask").unwrap_or(15);
                let mut write_mask = wgpu::ColorWrites::empty();
                if wm & 1 != 0 {
                    write_mask |= wgpu::ColorWrites::RED;
                }
                if wm & 2 != 0 {
                    write_mask |= wgpu::ColorWrites::GREEN;
                }
                if wm & 4 != 0 {
                    write_mask |= wgpu::ColorWrites::BLUE;
                }
                if wm & 8 != 0 {
                    write_mask |= wgpu::ColorWrites::ALPHA;
                }
                targets.push(Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask,
                }));
            }
        }
        Some(FragmentSpec {
            module,
            entry_point,
            constants,
            targets,
        })
    } else {
        None
    };

    Ok(RenderPipelineSpec {
        layout,
        vertex_module,
        vertex_entry_point,
        vertex_constants,
        vertex_buffers,
        primitive,
        depth_stencil,
        multisample,
        fragment,
    })
}

pub struct ComputePipelineSpec {
    pub layout: Option<u32>,
    pub module: u32,
    pub entry_point: Option<String>,
    pub constants: Vec<(String, f64)>,
}

pub fn compute_pipeline(j: &J) -> R<ComputePipelineSpec> {
    let layout = match j.get("layout") {
        Some(v) if v.as_str() == Some("auto") || v.is_null() => None,
        Some(v) => Some(
            v.as_u64()
                .ok_or_else(|| ty_err("pipeline.layout must be 'auto' or id"))? as u32,
        ),
        None => None,
    };
    let comp = j
        .get("compute")
        .ok_or_else(|| ty_err("computePipeline.compute missing"))?;
    let module = u(comp, "module").ok_or_else(|| ty_err("compute.module missing"))?;
    let entry_point = s(comp, "entryPoint").map(ToString::to_string);
    let constants = parse_constants(comp);
    Ok(ComputePipelineSpec {
        layout,
        module,
        entry_point,
        constants,
    })
}
