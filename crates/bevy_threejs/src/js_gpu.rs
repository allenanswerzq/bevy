//! `rquickjs` native `__native_gpu` functions bridging `webgpu.js` to `wgpu 30`.

use alloc::{format, rc::Rc, string::String, vec::Vec};
use core::cell::RefCell;

use rquickjs::{Ctx, Exception, Function, Object, Result as JsResult, TypedArray};
use serde_json::json;

use crate::{
    canvas::CanvasState,
    cmd, desc, fmt,
    res::{BufferRes, MapState, QuerySetRes, Res, ShaderRes, Slab, TextureRes, ViewRes},
};

struct PendingWrite {
    dst_id: u32,
    dst_offset: u64,
    src_offset: u64,
    size: u64,
}

/// Per-runtime WebGPU state shared with `__native_gpu` JS callbacks.
pub struct GpuState {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub preferred_format: wgpu::TextureFormat,
    pub slab: Slab,
    pub canvas: CanvasState,
    pending_writes: Vec<PendingWrite>,
    staging_bytes: Vec<u8>,
    staging_buf: Option<wgpu::Buffer>,
    staging_cap: u64,
}

impl GpuState {
    pub fn new(
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        width: u32,
        height: u32,
    ) -> Self {
        let preferred_format = wgpu::TextureFormat::Bgra8Unorm;
        let mut canvas = CanvasState::default();
        canvas.width = width.max(1);
        canvas.height = height.max(1);
        canvas.format = preferred_format;
        Self {
            adapter,
            device,
            queue,
            preferred_format,
            slab: Slab::default(),
            canvas,
            pending_writes: Vec::new(),
            staging_bytes: Vec::new(),
            staging_buf: None,
            staging_cap: 0,
        }
    }

    fn flush_writes(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if self.pending_writes.is_empty() {
            return;
        }
        let needed = (self.staging_bytes.len() as u64).next_multiple_of(4).max(4);
        if self.staging_cap < needed {
            let cap = needed.next_power_of_two().max(64 * 1024);
            self.staging_buf = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("bevy_threejs_write_staging"),
                size: cap,
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.staging_cap = cap;
        }
        while self.staging_bytes.len() % 4 != 0 {
            self.staging_bytes.push(0);
        }
        let staging = self.staging_buf.as_ref().unwrap();
        self.queue.write_buffer(staging, 0, &self.staging_bytes);
        for w in self.pending_writes.drain(..) {
            if let Ok(dst) = self.slab.buffer(w.dst_id) {
                let copy_len = w.size.min(dst.size.saturating_sub(w.dst_offset));
                if copy_len > 0 {
                    encoder.copy_buffer_to_buffer(
                        staging,
                        w.src_offset,
                        &dst.buf,
                        w.dst_offset,
                        Some(copy_len),
                    );
                }
            }
        }
        self.staging_bytes.clear();
    }
}

struct CanvasHooks<'a> {
    canvas: &'a mut CanvasState,
}

impl cmd::Hooks for CanvasHooks<'_> {
    fn touch_canvas(&mut self, texture_id: u32, clearing: bool) -> bool {
        if texture_id != self.canvas.texture_id {
            return false;
        }
        self.canvas.drawn_this_frame = true;
        if clearing {
            self.canvas.cleared_this_frame = true;
            false
        } else if !self.canvas.cleared_this_frame {
            self.canvas.cleared_this_frame = true;
            true
        } else {
            false
        }
    }
}

fn js_err(ctx: &Ctx<'_>, msg: impl Into<String>) -> rquickjs::Error {
    Exception::throw_message(ctx, &msg.into())
}

/// Install `globalThis.__native_gpu` on `ctx`.
pub fn install<'js>(ctx: &Ctx<'js>, state: Rc<RefCell<GpuState>>) -> JsResult<()> {
    let obj = Object::new(ctx.clone())?;

    // preferredFormat() -> string
    {
        let st = state.clone();
        obj.set(
            "preferredFormat",
            Function::new(ctx.clone(), move || -> String {
                fmt::texture_format_name(st.borrow().preferred_format)
            })?,
        )?;
    }

    // adapterInfo() -> JSON string
    {
        let st = state.clone();
        obj.set(
            "adapterInfo",
            Function::new(ctx.clone(), move || -> String {
                let s = st.borrow();
                let info = s.adapter.get_info();
                let dev_features = s.device.features();
                let features: Vec<&str> = fmt::FEATURES
                    .iter()
                    .filter(|(_, f)| dev_features.contains(*f))
                    .map(|(n, _)| *n)
                    .collect();
                let lim = s.device.limits();
                json!({
                    "features": features,
                    "adapterInfo": {
                        "vendor": format!("{:?}", info.vendor),
                        "architecture": "",
                        "device": info.name,
                        "description": format!("{:?}", info.backend),
                    },
                    "limits": {
                        "maxTextureDimension1D": lim.max_texture_dimension_1d,
                        "maxTextureDimension2D": lim.max_texture_dimension_2d,
                        "maxTextureDimension3D": lim.max_texture_dimension_3d,
                        "maxTextureArrayLayers": lim.max_texture_array_layers,
                        "maxBindGroups": lim.max_bind_groups,
                        "maxBindGroupsPlusVertexBuffers": lim.max_bind_groups + lim.max_vertex_buffers,
                        "maxBindingsPerBindGroup": lim.max_bindings_per_bind_group,
                        "maxDynamicUniformBuffersPerPipelineLayout": lim.max_dynamic_uniform_buffers_per_pipeline_layout,
                        "maxDynamicStorageBuffersPerPipelineLayout": lim.max_dynamic_storage_buffers_per_pipeline_layout,
                        "maxSampledTexturesPerShaderStage": lim.max_sampled_textures_per_shader_stage,
                        "maxSamplersPerShaderStage": lim.max_samplers_per_shader_stage,
                        "maxStorageBuffersPerShaderStage": lim.max_storage_buffers_per_shader_stage,
                        "maxStorageTexturesPerShaderStage": lim.max_storage_textures_per_shader_stage,
                        "maxUniformBuffersPerShaderStage": lim.max_uniform_buffers_per_shader_stage,
                        "maxUniformBufferBindingSize": lim.max_uniform_buffer_binding_size,
                        "maxStorageBufferBindingSize": lim.max_storage_buffer_binding_size,
                        "minUniformBufferOffsetAlignment": lim.min_uniform_buffer_offset_alignment,
                        "minStorageBufferOffsetAlignment": lim.min_storage_buffer_offset_alignment,
                        "maxVertexBuffers": lim.max_vertex_buffers,
                        "maxBufferSize": lim.max_buffer_size,
                        "maxVertexAttributes": lim.max_vertex_attributes,
                        "maxVertexBufferArrayStride": lim.max_vertex_buffer_array_stride,
                        "maxInterStageShaderVariables": lim.max_inter_stage_shader_variables,
                        "maxColorAttachments": lim.max_color_attachments,
                        "maxColorAttachmentBytesPerSample": lim.max_color_attachment_bytes_per_sample,
                        "maxComputeWorkgroupStorageSize": lim.max_compute_workgroup_storage_size,
                        "maxComputeInvocationsPerWorkgroup": lim.max_compute_invocations_per_workgroup,
                        "maxComputeWorkgroupSizeX": lim.max_compute_workgroup_size_x,
                        "maxComputeWorkgroupSizeY": lim.max_compute_workgroup_size_y,
                        "maxComputeWorkgroupSizeZ": lim.max_compute_workgroup_size_z,
                        "maxComputeWorkgroupsPerDimension": lim.max_compute_workgroups_per_dimension,
                    }
                })
                .to_string()
            })?,
        )?;
    }

    // canvasConfigure(format, usage, opaque)
    {
        let st = state.clone();
        obj.set(
            "canvasConfigure",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, format_s: String, usage: u32, opaque: bool| -> JsResult<()> {
                    let format = fmt::texture_format(&format_s)
                        .ok_or_else(|| js_err(&ctx, format!("unknown canvas format {format_s}")))?;
                    let mut s = st.borrow_mut();
                    let GpuState { canvas, slab, .. } = &mut *s;
                    canvas.configure(format, desc::texture_usage(usage), opaque, slab);
                    Ok(())
                },
            )?,
        )?;
    }

    // canvasResize(width, height)
    {
        let st = state.clone();
        obj.set(
            "canvasResize",
            Function::new(ctx.clone(), move |w: u32, h: u32| {
                let mut s = st.borrow_mut();
                let GpuState { canvas, slab, .. } = &mut *s;
                canvas.resize(w, h, slab);
            })?,
        )?;
    }

    // canvasCurrentTexture() -> u32
    {
        let st = state.clone();
        obj.set(
            "canvasCurrentTexture",
            Function::new(ctx.clone(), move || -> u32 {
                let mut s = st.borrow_mut();
                let GpuState {
                    device,
                    canvas,
                    slab,
                    ..
                } = &mut *s;
                canvas.ensure_texture(device, slab)
            })?,
        )?;
    }

    // createBuffer(size, usage, mappedAtCreation, label) -> u32
    {
        let st = state.clone();
        obj.set(
            "createBuffer",
            Function::new(
                ctx.clone(),
                move |size: u64, usage: u32, mapped_at_creation: bool, label: String| -> u32 {
                    let mut s = st.borrow_mut();
                    let aligned_size = size.max(4).next_multiple_of(4);
                    // Ensure COPY_DST so unmap writes can upload via queue.write_buffer.
                    let wgpu_usage = desc::buffer_usage(usage) | wgpu::BufferUsages::COPY_DST;
                    let buf = s.device.create_buffer(&wgpu::BufferDescriptor {
                        label: if label.is_empty() { None } else { Some(&label) },
                        size: aligned_size,
                        usage: wgpu_usage,
                        mapped_at_creation: false,
                    });
                    s.slab.insert(Res::Buffer(BufferRes {
                        buf,
                        size: aligned_size,
                        usage: wgpu_usage,
                        map: if mapped_at_creation {
                            MapState::Mapped
                        } else {
                            MapState::Unmapped
                        },
                        map_range: 0..aligned_size,
                        map_write: mapped_at_creation,
                        map_token: 0.0,
                        destroyed: false,
                    }))
                },
            )?,
        )?;
    }

    // bufferUnmapWrite(id, offset, bytes)
    {
        let st = state.clone();
        obj.set(
            "bufferUnmapWrite",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, id: u32, offset: u64, data: TypedArray<'_, u8>| -> JsResult<()> {
                    #[expect(unsafe_code, reason = "rquickjs TypedArray::as_bytes is unsafe; we do not re-enter JS while borrowing")]
                    // SAFETY: We do not re-enter JS while borrowing the TypedArray bytes.
                    let bytes = unsafe { data.as_bytes() }.ok_or_else(|| js_err(&ctx, "detached buffer"))?;
                    let mut s = st.borrow_mut();
                    let GpuState { slab, queue, .. } = &mut *s;
                    let buf = slab.buffer_mut(id).map_err(|e| js_err(&ctx, e))?;
                    if !bytes.is_empty() {
                        let padded_len = bytes.len().next_multiple_of(4);
                        if padded_len == bytes.len() {
                            queue.write_buffer(&buf.buf, offset, bytes);
                        } else {
                            let mut tmp = Vec::with_capacity(padded_len);
                            tmp.extend_from_slice(bytes);
                            tmp.resize(padded_len, 0);
                            queue.write_buffer(&buf.buf, offset, &tmp);
                        }
                    }
                    buf.map = MapState::Unmapped;
                    Ok(())
                },
            )?,
        )?;
    }

    // bufferRead(id, offset, size) -> Uint8Array
    {
        let st = state.clone();
        obj.set(
            "bufferRead",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>, id: u32, offset: u64, size: u64| -> JsResult<TypedArray<'js, u8>> {
                    let s = st.borrow();
                    let buf = s.slab.buffer(id).map_err(|e| js_err(&ctx, e))?;
                    let slice = buf.buf.slice(offset..(offset + size).min(buf.size));
                    let (tx, rx) = std::sync::mpsc::channel();
                    slice.map_async(wgpu::MapMode::Read, move |r| {
                        let _ = tx.send(r);
                    });
                    let _ = s.device.poll(wgpu::PollType::wait_indefinitely());
                    rx.recv()
                        .map_err(|_| js_err(&ctx, "buffer map channel closed"))?
                        .map_err(|e| js_err(&ctx, format!("buffer map failed: {e}")))?;
                    let data = slice.get_mapped_range().map_err(|e| js_err(&ctx, format!("get_mapped_range: {e}")))?.to_vec();
                    buf.buf.unmap();
                    TypedArray::new(ctx, data)
                },
            )?,
        )?;
    }

    // createTexture(json) -> u32
    {
        let st = state.clone();
        obj.set(
            "createTexture",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, json_s: String| -> JsResult<u32> {
                let j: serde_json::Value =
                    serde_json::from_str(&json_s).map_err(|e| js_err(&ctx, e.to_string()))?;
                let spec = desc::texture(&j).map_err(|e| js_err(&ctx, e))?;
                let mut s = st.borrow_mut();
                let tex = s.device.create_texture(&wgpu::TextureDescriptor {
                    label: desc::label(&j),
                    size: spec.size,
                    mip_level_count: spec.mip_level_count,
                    sample_count: spec.sample_count,
                    dimension: spec.dimension,
                    format: spec.format,
                    usage: spec.usage,
                    view_formats: &spec.view_formats,
                });
                Ok(s.slab.insert(Res::Texture(TextureRes {
                    tex,
                    format: spec.format,
                    size: spec.size,
                    mips: spec.mip_level_count,
                    samples: spec.sample_count,
                    dimension: spec.dimension,
                    usage: spec.usage,
                    canvas: false,
                })))
            })?,
        )?;
    }

    // createView(texId, json) -> u32
    {
        let st = state.clone();
        obj.set(
            "createView",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, tex_id: u32, json_s: String| -> JsResult<u32> {
                    let j: serde_json::Value =
                        serde_json::from_str(&json_s).map_err(|e| js_err(&ctx, e.to_string()))?;
                    let vdesc = desc::view(&j).map_err(|e| js_err(&ctx, e))?;
                    let mut s = st.borrow_mut();
                    let view = {
                        let tex = s.slab.texture(tex_id).map_err(|e| js_err(&ctx, e))?;
                        tex.tex.create_view(&vdesc)
                    };
                    Ok(s.slab.insert(Res::View(ViewRes {
                        view,
                        texture: tex_id,
                    })))
                },
            )?,
        )?;
    }

    // createSampler(json) -> u32
    {
        let st = state.clone();
        obj.set(
            "createSampler",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, json_s: String| -> JsResult<u32> {
                let j: serde_json::Value =
                    serde_json::from_str(&json_s).map_err(|e| js_err(&ctx, e.to_string()))?;
                let sdesc = desc::sampler(&j).map_err(|e| js_err(&ctx, e))?;
                let mut s = st.borrow_mut();
                let samp = s.device.create_sampler(&sdesc);
                Ok(s.slab.insert(Res::Sampler(samp)))
            })?,
        )?;
    }

    // createBindGroupLayout(json) -> u32
    {
        let st = state.clone();
        obj.set(
            "createBindGroupLayout",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, json_s: String| -> JsResult<u32> {
                let j: serde_json::Value =
                    serde_json::from_str(&json_s).map_err(|e| js_err(&ctx, e.to_string()))?;
                let entries = desc::bind_group_layout(&j).map_err(|e| js_err(&ctx, e))?;
                let mut s = st.borrow_mut();
                let bgl = s.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: desc::label(&j),
                    entries: &entries,
                });
                Ok(s.slab.insert(Res::BindGroupLayout(bgl)))
            })?,
        )?;
    }

    // createPipelineLayout(json) -> u32
    {
        let st = state.clone();
        obj.set(
            "createPipelineLayout",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, json_s: String| -> JsResult<u32> {
                let j: serde_json::Value =
                    serde_json::from_str(&json_s).map_err(|e| js_err(&ctx, e.to_string()))?;
                let ids = desc::pipeline_layout(&j).map_err(|e| js_err(&ctx, e))?;
                let mut s = st.borrow_mut();
                let pl = {
                    let mut bgls: Vec<Option<&wgpu::BindGroupLayout>> = Vec::with_capacity(ids.len());
                    for id in &ids {
                        match id {
                            Some(id) => bgls.push(Some(
                                s.slab.bind_group_layout(*id).map_err(|e| js_err(&ctx, e))?,
                            )),
                            None => bgls.push(None),
                        }
                    }
                    s.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: desc::label(&j),
                        bind_group_layouts: &bgls,
                        immediate_size: 0,
                    })
                };
                Ok(s.slab.insert(Res::PipelineLayout(pl)))
            })?,
        )?;
    }

    // createBindGroup(json) -> u32
    {
        let st = state.clone();
        obj.set(
            "createBindGroup",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, json_s: String| -> JsResult<u32> {
                let j: serde_json::Value =
                    serde_json::from_str(&json_s).map_err(|e| js_err(&ctx, e.to_string()))?;
                let mut s = st.borrow_mut();
                let bg = {
                    let spec = desc::bind_group(&j, &s.slab).map_err(|e| js_err(&ctx, e))?;
                    let layout = s
                        .slab
                        .bind_group_layout(spec.layout)
                        .map_err(|e| js_err(&ctx, e))?;
                    let mut entries = Vec::with_capacity(spec.entries.len());
                    for e in &spec.entries {
                        match *e {
                            desc::BindEntrySpec::Buffer {
                                binding,
                                buffer,
                                offset,
                                size,
                            } => {
                                let b = s.slab.buffer(buffer).map_err(|e| js_err(&ctx, e))?;
                                entries.push(wgpu::BindGroupEntry {
                                    binding,
                                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                        buffer: &b.buf,
                                        offset,
                                        size,
                                    }),
                                });
                            }
                            desc::BindEntrySpec::Sampler { binding, sampler } => {
                                let samp = s.slab.sampler(sampler).map_err(|e| js_err(&ctx, e))?;
                                entries.push(wgpu::BindGroupEntry {
                                    binding,
                                    resource: wgpu::BindingResource::Sampler(samp),
                                });
                            }
                            desc::BindEntrySpec::TextureView { binding, view } => {
                                let v = s.slab.view(view).map_err(|e| js_err(&ctx, e))?;
                                entries.push(wgpu::BindGroupEntry {
                                    binding,
                                    resource: wgpu::BindingResource::TextureView(&v.view),
                                });
                            }
                        }
                    }
                    s.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: desc::label(&j),
                        layout,
                        entries: &entries,
                    })
                };
                Ok(s.slab.insert(Res::BindGroup(bg)))
            })?,
        )?;
    }

    // createShaderModule(code, label) -> u32
    {
        let st = state.clone();
        obj.set(
            "createShaderModule",
            Function::new(ctx.clone(), move |code: String, label: String| -> u32 {
                let mut s = st.borrow_mut();
                let module = s.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: if label.is_empty() { None } else { Some(&label) },
                    source: wgpu::ShaderSource::Wgsl(code.into()),
                });
                s.slab.insert(Res::Shader(ShaderRes { module }))
            })?,
        )?;
    }

    // createRenderPipeline(json) -> u32
    {
        let st = state.clone();
        obj.set(
            "createRenderPipeline",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, json_s: String| -> JsResult<u32> {
                let j: serde_json::Value =
                    serde_json::from_str(&json_s).map_err(|e| js_err(&ctx, e.to_string()))?;
                let spec = desc::render_pipeline(&j).map_err(|e| js_err(&ctx, e))?;
                let mut s = st.borrow_mut();
                let rp = {
                    let layout = match spec.layout {
                        Some(id) => Some(s.slab.pipeline_layout(id).map_err(|e| js_err(&ctx, e))?),
                        None => None,
                    };
                    let vmod = s
                        .slab
                        .shader(spec.vertex_module)
                        .map_err(|e| js_err(&ctx, e))?;
                    let v_consts: Vec<(&str, f64)> = spec
                        .vertex_constants
                        .iter()
                        .map(|(k, v)| (k.as_str(), *v))
                        .collect();
                    let vbufs: Vec<Option<wgpu::VertexBufferLayout<'_>>> = spec
                        .vertex_buffers
                        .iter()
                        .map(|vb| {
                            if vb.attributes.is_empty() && vb.array_stride == 0 {
                                None
                            } else {
                                Some(wgpu::VertexBufferLayout {
                                    array_stride: vb.array_stride,
                                    step_mode: vb.step_mode,
                                    attributes: &vb.attributes,
                                })
                            }
                        })
                        .collect();
                    let f_consts: Vec<(&str, f64)> = spec
                        .fragment
                        .as_ref()
                        .map(|f| f.constants.iter().map(|(k, v)| (k.as_str(), *v)).collect())
                        .unwrap_or_default();
                    let fragment = if let Some(ref fspec) = spec.fragment {
                        let fmod = s.slab.shader(fspec.module).map_err(|e| js_err(&ctx, e))?;
                        Some(wgpu::FragmentState {
                            module: &fmod.module,
                            entry_point: fspec.entry_point.as_deref(),
                            compilation_options: wgpu::PipelineCompilationOptions {
                                constants: &f_consts,
                                zero_initialize_workgroup_memory: true,
                            },
                            targets: &fspec.targets,
                        })
                    } else {
                        None
                    };
                    s.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: desc::label(&j),
                        layout,
                        vertex: wgpu::VertexState {
                            module: &vmod.module,
                            entry_point: spec.vertex_entry_point.as_deref(),
                            compilation_options: wgpu::PipelineCompilationOptions {
                                constants: &v_consts,
                                zero_initialize_workgroup_memory: true,
                            },
                            buffers: &vbufs,
                        },
                        primitive: spec.primitive,
                        depth_stencil: spec.depth_stencil,
                        multisample: spec.multisample,
                        fragment,
                        multiview_mask: None,
                        cache: None,
                    })
                };
                Ok(s.slab.insert(Res::RenderPipeline(rp)))
            })?,
        )?;
    }

    // createComputePipeline(json) -> u32
    {
        let st = state.clone();
        obj.set(
            "createComputePipeline",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, json_s: String| -> JsResult<u32> {
                let j: serde_json::Value =
                    serde_json::from_str(&json_s).map_err(|e| js_err(&ctx, e.to_string()))?;
                let spec = desc::compute_pipeline(&j).map_err(|e| js_err(&ctx, e))?;
                let mut s = st.borrow_mut();
                let cp = {
                    let layout = match spec.layout {
                        Some(id) => Some(s.slab.pipeline_layout(id).map_err(|e| js_err(&ctx, e))?),
                        None => None,
                    };
                    let cmod = s.slab.shader(spec.module).map_err(|e| js_err(&ctx, e))?;
                    let c_consts: Vec<(&str, f64)> = spec
                        .constants
                        .iter()
                        .map(|(k, v)| (k.as_str(), *v))
                        .collect();
                    s.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: desc::label(&j),
                        layout,
                        module: &cmod.module,
                        entry_point: spec.entry_point.as_deref(),
                        compilation_options: wgpu::PipelineCompilationOptions {
                            constants: &c_consts,
                            zero_initialize_workgroup_memory: true,
                        },
                        cache: None,
                    })
                };
                Ok(s.slab.insert(Res::ComputePipeline(cp)))
            })?,
        )?;
    }

    // renderPipelineGetBGL / computePipelineGetBGL
    {
        let st = state.clone();
        obj.set(
            "renderPipelineGetBGL",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, id: u32, idx: u32| -> JsResult<u32> {
                let mut s = st.borrow_mut();
                let bgl = s
                    .slab
                    .render_pipeline(id)
                    .map_err(|e| js_err(&ctx, e))?
                    .get_bind_group_layout(idx);
                Ok(s.slab.insert(Res::BindGroupLayout(bgl)))
            })?,
        )?;
    }
    {
        let st = state.clone();
        obj.set(
            "computePipelineGetBGL",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, id: u32, idx: u32| -> JsResult<u32> {
                let mut s = st.borrow_mut();
                let bgl = s
                    .slab
                    .compute_pipeline(id)
                    .map_err(|e| js_err(&ctx, e))?
                    .get_bind_group_layout(idx);
                Ok(s.slab.insert(Res::BindGroupLayout(bgl)))
            })?,
        )?;
    }

    // createQuerySet(type, count) -> u32
    {
        let st = state.clone();
        obj.set(
            "createQuerySet",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, ty_s: String, count: u32| -> JsResult<u32> {
                    let ty = match ty_s.as_str() {
                        "occlusion" => wgpu::QueryType::Occlusion,
                        "timestamp" => wgpu::QueryType::Timestamp,
                        _ => return Err(js_err(&ctx, format!("unknown querySet type {ty_s}"))),
                    };
                    let mut s = st.borrow_mut();
                    let set = s.device.create_query_set(&wgpu::QuerySetDescriptor {
                        label: None,
                        ty,
                        count,
                    });
                    Ok(s.slab.insert(Res::QuerySet(QuerySetRes { set, ty, count })))
                },
            )?,
        )?;
    }

    // finishEncoder(Uint32Array) -> u32
    {
        let st = state.clone();
        obj.set(
            "finishEncoder",
            Function::new(
                ctx.clone(),
                move |_ctx: Ctx<'_>, stream: TypedArray<'_, u32>| -> JsResult<u32> {
                    #[expect(unsafe_code, reason = "rquickjs TypedArray::as_slice is unsafe; we copy immediately without re-entering JS")]
                    // SAFETY: We copy the slice immediately without re-entering JS.
                    let slice = unsafe { stream.as_slice() };
                    let words = slice.to_vec();
                    let mut s = st.borrow_mut();
                    Ok(s.slab.insert(Res::CommandBuffer(Some(words))))
                },
            )?,
        )?;
    }

    // writeBuffer(id, offset, Uint8Array)
    {
        let st = state.clone();
        obj.set(
            "writeBuffer",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, id: u32, offset: u64, data: TypedArray<'_, u8>| -> JsResult<()> {
                    #[expect(unsafe_code, reason = "rquickjs TypedArray::as_bytes is unsafe; we do not re-enter JS while borrowing")]
                    // SAFETY: We do not re-enter JS while borrowing the TypedArray bytes.
                    let bytes = unsafe { data.as_bytes() }.ok_or_else(|| js_err(&ctx, "detached buffer"))?;
                    if bytes.is_empty() {
                        return Ok(());
                    }
                    let mut s = st.borrow_mut();
                    while s.staging_bytes.len() % 4 != 0 {
                        s.staging_bytes.push(0);
                    }
                    let src_offset = s.staging_bytes.len() as u64;
                    s.staging_bytes.extend_from_slice(bytes);
                    let padded = (bytes.len() as u64).next_multiple_of(4);
                    while (s.staging_bytes.len() as u64) < src_offset + padded {
                        s.staging_bytes.push(0);
                    }
                    s.pending_writes.push(PendingWrite {
                        dst_id: id,
                        dst_offset: offset,
                        src_offset,
                        size: padded,
                    });
                    Ok(())
                },
            )?,
        )?;
    }

    // writeTexture(meta: u32[11], data: Uint8Array)
    {
        let st = state.clone();
        obj.set(
            "writeTexture",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, meta: Vec<u32>, data: TypedArray<'_, u8>| -> JsResult<()> {
                    if meta.len() < 11 {
                        return Err(js_err(&ctx, "writeTexture meta length < 11"));
                    }
                    let (tex_id, mip, ox, oy, oz, aspect, bpr, rpi, w, h, d) = (
                        meta[0], meta[1], meta[2], meta[3], meta[4], meta[5], meta[6], meta[7],
                        meta[8], meta[9], meta[10],
                    );
                    #[expect(unsafe_code, reason = "rquickjs TypedArray::as_bytes is unsafe; we do not re-enter JS while borrowing")]
                    // SAFETY: We do not re-enter JS while borrowing the TypedArray bytes.
                    let bytes = unsafe { data.as_bytes() }.ok_or_else(|| js_err(&ctx, "detached texture data"))?;
                    let s = st.borrow();
                    let tex = s.slab.texture(tex_id).map_err(|e| js_err(&ctx, e))?;
                    s.queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &tex.tex,
                            mip_level: mip,
                            origin: wgpu::Origin3d { x: ox, y: oy, z: oz },
                            aspect: fmt::aspect_code(aspect),
                        },
                        bytes,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: if bpr == 0 { None } else { Some(bpr) },
                            rows_per_image: if rpi == 0 { None } else { Some(rpi) },
                        },
                        wgpu::Extent3d {
                            width: w,
                            height: h,
                            depth_or_array_layers: d,
                        },
                    );
                    Ok(())
                },
            )?,
        )?;
    }

    // submit(Array<u32>)
    {
        let st = state.clone();
        obj.set(
            "submit",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, ids: Vec<u32>| -> JsResult<()> {
                let mut s = st.borrow_mut();
                let mut streams = Vec::with_capacity(ids.len());
                for id in ids {
                    streams.push(s.slab.command_buffer_take(id).map_err(|e| js_err(&ctx, e))?);
                }
                let mut encoder = s
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("bevy_threejs_submit"),
                    });
                s.flush_writes(&mut encoder);
                {
                    let GpuState { slab, canvas, .. } = &mut *s;
                    let mut hooks = CanvasHooks { canvas };
                    for words in &streams {
                        cmd::encode(words, slab, &mut encoder, &mut hooks)
                            .map_err(|e| js_err(&ctx, e))?;
                    }
                }
                s.queue.submit(core::iter::once(encoder.finish()));
                Ok(())
            })?,
        )?;
    }

    // destroy(id)
    {
        let st = state;
        obj.set(
            "destroy",
            Function::new(ctx.clone(), move |id: u32| {
                st.borrow_mut().slab.remove(id);
            })?,
        )?;
    }

    ctx.globals().set("__native_gpu", obj)?;
    Ok(())
}
