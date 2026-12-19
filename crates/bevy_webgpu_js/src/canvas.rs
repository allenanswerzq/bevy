//! Backing `wgpu::Texture` for a WebGPU canvas and fullscreen blit into Bevy
//! [`bevy_image::Image`] or camera `ViewTarget` textures.

use bevy_ecs::resource::Resource;
use bevy_platform::collections::HashMap;
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::slab::{Res, Slab, TextureRes};

const BLIT_WGSL: &str = include_str!("blit.wgsl");

/// State of a single WebGPU `GPUCanvasContext`.
pub(crate) struct WebGpuCanvasState {
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
    pub usage: wgpu::TextureUsages,
    pub opaque: bool,
    pub configured: bool,
    pub texture_id: u32,
    pub drawn_this_frame: bool,
    pub cleared_this_frame: bool,
}

impl Default for WebGpuCanvasState {
    fn default() -> Self {
        Self {
            width: 800,
            height: 600,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            opaque: true,
            configured: false,
            texture_id: 0,
            drawn_this_frame: false,
            cleared_this_frame: false,
        }
    }
}

impl WebGpuCanvasState {
    pub fn configure(
        &mut self,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
        opaque: bool,
        slab: &mut Slab,
    ) {
        self.format = format;
        self.usage = usage
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        self.opaque = opaque;
        self.configured = true;
        if self.texture_id != 0 {
            slab.remove(self.texture_id);
            self.texture_id = 0;
        }
    }

    pub fn resize(&mut self, width: u32, height: u32, slab: &mut Slab) {
        let w = width.max(1);
        let h = height.max(1);
        if self.width != w || self.height != h {
            self.width = w;
            self.height = h;
            if self.texture_id != 0 {
                slab.remove(self.texture_id);
                self.texture_id = 0;
            }
        }
    }

    pub fn begin_frame(&mut self) {
        self.drawn_this_frame = false;
        self.cleared_this_frame = false;
    }

    pub fn ensure_texture(&mut self, device: &wgpu::Device, slab: &mut Slab) -> u32 {
        if self.texture_id != 0 && slab.texture(self.texture_id).is_ok() {
            return self.texture_id;
        }
        let size = wgpu::Extent3d {
            width: self.width.max(1),
            height: self.height.max(1),
            depth_or_array_layers: 1,
        };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bevy_webgpu_js_canvas"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: self.usage,
            view_formats: &[],
        });
        let id = slab.insert(Res::Texture(TextureRes {
            tex,
            format: self.format,
            size,
            mips: 1,
            samples: 1,
            dimension: wgpu::TextureDimension::D2,
            usage: self.usage,
            canvas: true,
        }));
        self.texture_id = id;
        id
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlitParams {
    decode_srgb: u32,
    opaque: u32,
    _pad0: u32,
    _pad1: u32,
}

/// Cached fullscreen blit pipeline keyed by destination [`wgpu::TextureFormat`].
#[derive(Resource)]
pub struct WebGpuBlitter {
    shader: wgpu::ShaderModule,
    bind_group_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    /// Pre-allocated uniform buffers for all 4 `(decode_srgb, opaque)` pairs
    /// so [`Self::blit`] allocates zero GPU buffers per frame.
    params_buffers: [wgpu::Buffer; 4],
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

impl WebGpuBlitter {
    /// Creates a [`WebGpuBlitter`] on `device`.
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bevy_webgpu_js_blit_shader"),
            source: wgpu::ShaderSource::Wgsl(BLIT_WGSL.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bevy_webgpu_js_blit_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bevy_webgpu_js_blit_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bevy_webgpu_js_blit_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let make_params = |decode_srgb: u32, opaque: u32| {
            let params = BlitParams {
                decode_srgb,
                opaque,
                _pad0: 0,
                _pad1: 0,
            };
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bevy_webgpu_js_blit_params"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            })
        };
        let params_buffers = [
            make_params(0, 0),
            make_params(0, 1),
            make_params(1, 0),
            make_params(1, 1),
        ];
        Self {
            shader,
            bind_group_layout,
            pipeline_layout,
            sampler,
            params_buffers,
            pipelines: HashMap::default(),
        }
    }

    /// Blits `src` onto `dst_view`, decoding sRGB when targeting linear/sRGB Bevy textures.
    pub fn blit(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        src: &wgpu::Texture,
        src_format: wgpu::TextureFormat,
        dst_view: &wgpu::TextureView,
        dst_format: wgpu::TextureFormat,
        opaque: bool,
    ) {
        let pipeline = self.pipelines.entry(dst_format).or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("bevy_webgpu_js_blit_pipeline"),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: dst_format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        });

        // Non-sRGB 8-bit WebGPU canvases carry sRGB-encoded pixels; decode when
        // blitting into sRGB or linear HDR Bevy targets so colors match browsers.
        let decode_srgb = matches!(
            src_format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
        ) && (dst_format.is_srgb()
            || matches!(
                dst_format,
                wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba32Float
            ));

        let params_idx = (usize::from(decode_srgb) << 1) | usize::from(opaque);
        let src_view = src.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bevy_webgpu_js_blit_bg"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params_buffers[params_idx].as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bevy_webgpu_js_blit_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}
