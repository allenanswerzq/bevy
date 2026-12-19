#![expect(
    dead_code,
    reason = "WebGPU resource fields retained for spec completeness"
)]
//! Generational slab of native `wgpu` objects addressed from JS by integer ids.

use alloc::{format, string::String, vec::Vec};
use core::ops::Range;

/// Number of bits used for the slab slot index.
pub const INDEX_BITS: u32 = 22;
const INDEX_MASK: u32 = (1 << INDEX_BITS) - 1;
const GEN_MASK: u32 = (1 << (32 - INDEX_BITS)) - 1;

/// Mapping state of a `GPUBuffer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapState {
    Unmapped,
    Pending,
    Mapped,
}

/// Native `GPUBuffer` wrapper.
pub struct BufferRes {
    pub buf: wgpu::Buffer,
    pub size: u64,
    pub usage: wgpu::BufferUsages,
    pub map: MapState,
    pub map_range: Range<u64>,
    pub map_write: bool,
    pub map_token: f64,
    pub destroyed: bool,
}

/// Native `GPUTexture` wrapper.
pub struct TextureRes {
    pub tex: wgpu::Texture,
    pub format: wgpu::TextureFormat,
    pub size: wgpu::Extent3d,
    pub mips: u32,
    pub samples: u32,
    pub dimension: wgpu::TextureDimension,
    pub usage: wgpu::TextureUsages,
    /// True if this texture backs the canvas and should be cleared lazily on first use.
    pub canvas: bool,
}

/// Native `GPUTextureView` wrapper.
pub struct ViewRes {
    pub view: wgpu::TextureView,
    pub texture: u32,
}

/// Native `GPUShaderModule` wrapper.
pub struct ShaderRes {
    pub module: wgpu::ShaderModule,
}

/// Native `GPUQuerySet` wrapper.
pub struct QuerySetRes {
    pub set: wgpu::QuerySet,
    pub ty: wgpu::QueryType,
    pub count: u32,
}

/// Any GPU resource stored in a [`Slab`].
pub enum Res {
    Buffer(BufferRes),
    Texture(TextureRes),
    View(ViewRes),
    Sampler(wgpu::Sampler),
    BindGroupLayout(wgpu::BindGroupLayout),
    PipelineLayout(wgpu::PipelineLayout),
    BindGroup(wgpu::BindGroup),
    Shader(ShaderRes),
    RenderPipeline(wgpu::RenderPipeline),
    ComputePipeline(wgpu::ComputePipeline),
    QuerySet(QuerySetRes),
    CommandBuffer(Option<Vec<u32>>),
}

impl Res {
    /// Human-readable WebGPU type name.
    pub fn kind(&self) -> &'static str {
        match self {
            Res::Buffer(_) => "GPUBuffer",
            Res::Texture(_) => "GPUTexture",
            Res::View(_) => "GPUTextureView",
            Res::Sampler(_) => "GPUSampler",
            Res::BindGroupLayout(_) => "GPUBindGroupLayout",
            Res::PipelineLayout(_) => "GPUPipelineLayout",
            Res::BindGroup(_) => "GPUBindGroup",
            Res::Shader(_) => "GPUShaderModule",
            Res::RenderPipeline(_) => "GPURenderPipeline",
            Res::ComputePipeline(_) => "GPUComputePipeline",
            Res::QuerySet(_) => "GPUQuerySet",
            Res::CommandBuffer(_) => "GPUCommandBuffer",
        }
    }
}

struct Slot {
    generation: u32,
    res: Option<Res>,
}

/// Per-runtime generational table of `wgpu` objects.
#[derive(Default)]
pub struct Slab {
    slots: Vec<Slot>,
    free: Vec<u32>,
    pub live: usize,
}

macro_rules! getter {
    ($name:ident, $variant:ident, $ty:ty) => {
        pub fn $name(&self, id: u32) -> Result<&$ty, String> {
            match self.get(id) {
                Some(Res::$variant(x)) => Ok(x),
                Some(other) => Err(format!(
                    "object {id} is a {}, expected {}",
                    other.kind(),
                    stringify!($variant)
                )),
                None => Err(format!(
                    "invalid or destroyed object id {id} (expected {})",
                    stringify!($variant)
                )),
            }
        }
    };
}

impl Slab {
    pub fn insert(&mut self, res: Res) -> u32 {
        self.live += 1;
        if let Some(idx) = self.free.pop() {
            let slot = &mut self.slots[idx as usize];
            slot.res = Some(res);
            Self::pack(idx, slot.generation)
        } else {
            let idx = self.slots.len() as u32;
            let generation = 1;
            self.slots.push(Slot {
                generation,
                res: Some(res),
            });
            Self::pack(idx, generation)
        }
    }

    #[inline]
    fn pack(idx: u32, generation: u32) -> u32 {
        (idx & INDEX_MASK) | ((generation & GEN_MASK) << INDEX_BITS)
    }

    #[inline]
    fn unpack(id: u32) -> Option<(usize, u32)> {
        if id == 0 {
            return None;
        }
        let idx = (id & INDEX_MASK) as usize;
        let generation = (id >> INDEX_BITS) & GEN_MASK;
        if generation == 0 {
            return None;
        }
        Some((idx, generation))
    }

    pub fn get(&self, id: u32) -> Option<&Res> {
        let (idx, generation) = Self::unpack(id)?;
        let slot = self.slots.get(idx)?;
        if slot.generation == generation {
            slot.res.as_ref()
        } else {
            None
        }
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Res> {
        let (idx, generation) = Self::unpack(id)?;
        let slot = self.slots.get_mut(idx)?;
        if slot.generation == generation {
            slot.res.as_mut()
        } else {
            None
        }
    }

    pub fn remove(&mut self, id: u32) -> Option<Res> {
        let (idx, generation) = Self::unpack(id)?;
        let slot = self.slots.get_mut(idx)?;
        if slot.generation != generation {
            return None;
        }
        let res = slot.res.take()?;
        slot.generation = (slot.generation + 1) & GEN_MASK;
        if slot.generation == 0 {
            slot.generation = 1;
        }
        self.free.push(idx as u32);
        self.live = self.live.saturating_sub(1);
        Some(res)
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.free.clear();
        self.live = 0;
    }

    pub fn buffer_mut(&mut self, id: u32) -> Result<&mut BufferRes, String> {
        match self.get_mut(id) {
            Some(Res::Buffer(b)) => Ok(b),
            Some(other) => Err(format!(
                "object {id} is a {}, expected GPUBuffer",
                other.kind()
            )),
            None => Err(format!("invalid or destroyed GPUBuffer id {id}")),
        }
    }

    pub fn command_buffer_take(&mut self, id: u32) -> Result<Vec<u32>, String> {
        match self.get_mut(id) {
            Some(Res::CommandBuffer(slot)) => slot
                .take()
                .ok_or_else(|| format!("GPUCommandBuffer {id} was already submitted or invalid")),
            Some(other) => Err(format!(
                "object {id} is a {}, expected GPUCommandBuffer",
                other.kind()
            )),
            None => Err(format!("invalid or destroyed GPUCommandBuffer id {id}")),
        }
    }

    getter!(buffer, Buffer, BufferRes);
    getter!(texture, Texture, TextureRes);
    getter!(view, View, ViewRes);
    getter!(sampler, Sampler, wgpu::Sampler);
    getter!(bind_group_layout, BindGroupLayout, wgpu::BindGroupLayout);
    getter!(pipeline_layout, PipelineLayout, wgpu::PipelineLayout);
    getter!(bind_group, BindGroup, wgpu::BindGroup);
    getter!(shader, Shader, ShaderRes);
    getter!(render_pipeline, RenderPipeline, wgpu::RenderPipeline);
    getter!(compute_pipeline, ComputePipeline, wgpu::ComputePipeline);
    getter!(query_set, QuerySet, QuerySetRes);
}
