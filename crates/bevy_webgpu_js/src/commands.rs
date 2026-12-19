//! Binary `u32` command stream replayer for `GPUCommandEncoder` -> `wgpu::CommandEncoder`.

use alloc::{format, string::String, vec::Vec};

use crate::{formats as fmt, slab::Slab};

pub const NONE: u32 = u32::MAX;

pub mod op {
    pub const BEGIN_RENDER_PASS: u32 = 1;
    pub const BEGIN_COMPUTE_PASS: u32 = 2;
    pub const END_PASS: u32 = 3;
    pub const COPY_B2B: u32 = 4;
    pub const COPY_B2T: u32 = 5;
    pub const COPY_T2B: u32 = 6;
    pub const COPY_T2T: u32 = 7;
    pub const CLEAR_BUFFER: u32 = 8;
    pub const RESOLVE_QUERY_SET: u32 = 9;

    pub const SET_PIPELINE: u32 = 16;
    pub const SET_BIND_GROUP: u32 = 17;
    pub const SET_VERTEX_BUFFER: u32 = 18;
    pub const SET_INDEX_BUFFER: u32 = 19;
    pub const DRAW: u32 = 20;
    pub const DRAW_INDEXED: u32 = 21;
    pub const DRAW_INDIRECT: u32 = 22;
    pub const DRAW_INDEXED_INDIRECT: u32 = 23;
    pub const SET_VIEWPORT: u32 = 24;
    pub const SET_SCISSOR: u32 = 25;
    pub const SET_BLEND_CONSTANT: u32 = 26;
    pub const SET_STENCIL_REF: u32 = 27;
    pub const BEGIN_OCCLUSION: u32 = 28;
    pub const END_OCCLUSION: u32 = 29;
    pub const DISPATCH: u32 = 30;
    pub const DISPATCH_INDIRECT: u32 = 31;
}

struct Reader<'a> {
    w: &'a [u32],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(w: &'a [u32]) -> Self {
        Self { w, pos: 0 }
    }
    fn done(&self) -> bool {
        self.pos >= self.w.len()
    }
    #[inline]
    fn u(&mut self) -> Result<u32, String> {
        let v = *self.w.get(self.pos).ok_or("truncated command stream")?;
        self.pos += 1;
        Ok(v)
    }
    #[inline]
    fn f(&mut self) -> Result<f32, String> {
        self.u().map(f32::from_bits)
    }
    #[inline]
    fn i(&mut self) -> Result<i32, String> {
        self.u().map(|v| v as i32)
    }
    fn opt(&mut self) -> Result<Option<u32>, String> {
        self.u().map(|v| if v == NONE { None } else { Some(v) })
    }
    fn take(&mut self, n: usize) -> Result<&'a [u32], String> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|e| *e <= self.w.len())
            .ok_or("truncated command stream")?;
        let s = &self.w[self.pos..end];
        self.pos = end;
        Ok(s)
    }
}

/// Hooks called during command replay (e.g. tracking canvas draws and lazy clears).
pub trait Hooks {
    fn touch_canvas(&mut self, texture_id: u32, clearing: bool) -> bool;
}

/// Replay a recorded command stream into `encoder`.
pub fn encode(
    words: &[u32],
    slab: &Slab,
    encoder: &mut wgpu::CommandEncoder,
    hooks: &mut impl Hooks,
) -> Result<(), String> {
    let mut r = Reader::new(words);
    while !r.done() {
        match r.u()? {
            op::BEGIN_RENDER_PASS => replay_render_pass(&mut r, slab, encoder, hooks)?,
            op::BEGIN_COMPUTE_PASS => replay_compute_pass(&mut r, slab, encoder)?,
            op::COPY_B2B => {
                let src = slab.buffer(r.u()?)?;
                let src_off = r.u()? as u64;
                let dst = slab.buffer(r.u()?)?;
                let dst_off = r.u()? as u64;
                let size = r.u()? as u64;
                encoder.copy_buffer_to_buffer(&src.buf, src_off, &dst.buf, dst_off, Some(size));
            }
            op::COPY_B2T => {
                let buf = slab.buffer(r.u()?)?;
                let off = r.u()? as u64;
                let bpr = r.opt()?;
                let rpi = r.opt()?;
                let tex = slab.texture(r.u()?)?;
                let mip = r.u()?;
                let ox = r.u()?;
                let oy = r.u()?;
                let oz = r.u()?;
                let aspect = fmt::aspect_code(r.u()?);
                let w = r.u()?;
                let h = r.u()?;
                let d = r.u()?;
                encoder.copy_buffer_to_texture(
                    wgpu::TexelCopyBufferInfo {
                        buffer: &buf.buf,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: off,
                            bytes_per_row: bpr,
                            rows_per_image: rpi,
                        },
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex.tex,
                        mip_level: mip,
                        origin: wgpu::Origin3d {
                            x: ox,
                            y: oy,
                            z: oz,
                        },
                        aspect,
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: d,
                    },
                );
            }
            op::COPY_T2B => {
                let tex = slab.texture(r.u()?)?;
                let mip = r.u()?;
                let ox = r.u()?;
                let oy = r.u()?;
                let oz = r.u()?;
                let aspect = fmt::aspect_code(r.u()?);
                let buf = slab.buffer(r.u()?)?;
                let off = r.u()? as u64;
                let bpr = r.opt()?;
                let rpi = r.opt()?;
                let w = r.u()?;
                let h = r.u()?;
                let d = r.u()?;
                encoder.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex.tex,
                        mip_level: mip,
                        origin: wgpu::Origin3d {
                            x: ox,
                            y: oy,
                            z: oz,
                        },
                        aspect,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &buf.buf,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: off,
                            bytes_per_row: bpr,
                            rows_per_image: rpi,
                        },
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: d,
                    },
                );
            }
            op::COPY_T2T => {
                let src = slab.texture(r.u()?)?;
                let smip = r.u()?;
                let sx = r.u()?;
                let sy = r.u()?;
                let sz = r.u()?;
                let sasp = fmt::aspect_code(r.u()?);
                let dst = slab.texture(r.u()?)?;
                let dmip = r.u()?;
                let dx = r.u()?;
                let dy = r.u()?;
                let dz = r.u()?;
                let dasp = fmt::aspect_code(r.u()?);
                let w = r.u()?;
                let h = r.u()?;
                let d = r.u()?;
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &src.tex,
                        mip_level: smip,
                        origin: wgpu::Origin3d {
                            x: sx,
                            y: sy,
                            z: sz,
                        },
                        aspect: sasp,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &dst.tex,
                        mip_level: dmip,
                        origin: wgpu::Origin3d {
                            x: dx,
                            y: dy,
                            z: dz,
                        },
                        aspect: dasp,
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: d,
                    },
                );
            }
            op::CLEAR_BUFFER => {
                let buf = slab.buffer(r.u()?)?;
                let off = r.u()? as u64;
                let size = r.opt()?.map(|v| v as u64);
                encoder.clear_buffer(&buf.buf, off, size);
            }
            op::RESOLVE_QUERY_SET => {
                let qs = slab.query_set(r.u()?)?;
                let first = r.u()?;
                let count = r.u()?;
                let dst = slab.buffer(r.u()?)?;
                let off = r.u()? as u64;
                encoder.resolve_query_set(&qs.set, first..(first + count), &dst.buf, off);
            }
            other => return Err(format!("unknown encoder opcode {other}")),
        }
    }
    Ok(())
}

fn replay_render_pass(
    r: &mut Reader<'_>,
    slab: &Slab,
    encoder: &mut wgpu::CommandEncoder,
    hooks: &mut impl Hooks,
) -> Result<(), String> {
    let n_color = r.u()? as usize;
    let mut color_attachments: Vec<Option<wgpu::RenderPassColorAttachment<'_>>> =
        Vec::with_capacity(n_color);

    for _ in 0..n_color {
        let view_id = r.u()?;
        let resolve_id = r.u()?;
        let depth_slice = r.opt()?;
        let load = r.u()?;
        let store = r.u()?;
        let cr = r.f()? as f64;
        let cg = r.f()? as f64;
        let cb = r.f()? as f64;
        let ca = r.f()? as f64;
        if view_id == 0 {
            color_attachments.push(None);
            continue;
        }
        let view = slab.view(view_id)?;
        let resolve = if resolve_id != 0 {
            Some(slab.view(resolve_id)?)
        } else {
            None
        };
        let mut force_clear = false;
        if let Ok(tex) = slab.texture(view.texture)
            && tex.canvas
        {
            force_clear = hooks.touch_canvas(view.texture, load == 1);
        }
        if let Some(rv) = resolve
            && let Ok(tex) = slab.texture(rv.texture)
            && tex.canvas
        {
            hooks.touch_canvas(rv.texture, true);
        }
        let load_op = if load == 1 {
            wgpu::LoadOp::Clear(wgpu::Color {
                r: cr,
                g: cg,
                b: cb,
                a: ca,
            })
        } else if force_clear {
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
        } else {
            wgpu::LoadOp::Load
        };
        let store_op = if store == 1 {
            wgpu::StoreOp::Discard
        } else {
            wgpu::StoreOp::Store
        };
        color_attachments.push(Some(wgpu::RenderPassColorAttachment {
            view: &view.view,
            depth_slice,
            resolve_target: resolve.map(|v| &v.view),
            ops: wgpu::Operations {
                load: load_op,
                store: store_op,
            },
        }));
    }

    let has_ds = r.u()? != 0;
    let depth_stencil_attachment = if has_ds {
        let view = slab.view(r.u()?)?;
        let d_load = r.u()?;
        let d_store = r.u()?;
        let d_clear = r.f()?;
        let d_ro = r.u()? != 0;
        let s_load = r.u()?;
        let s_store = r.u()?;
        let s_clear = r.u()?;
        let s_ro = r.u()? != 0;

        let depth_ops = if d_ro || (d_load == 0 && d_store == 0) {
            None
        } else {
            Some(wgpu::Operations {
                load: if d_load == 2 {
                    wgpu::LoadOp::Clear(d_clear)
                } else {
                    wgpu::LoadOp::Load
                },
                store: if d_store == 2 {
                    wgpu::StoreOp::Discard
                } else {
                    wgpu::StoreOp::Store
                },
            })
        };
        let stencil_ops = if s_ro || (s_load == 0 && s_store == 0) {
            None
        } else {
            Some(wgpu::Operations {
                load: if s_load == 2 {
                    wgpu::LoadOp::Clear(s_clear)
                } else {
                    wgpu::LoadOp::Load
                },
                store: if s_store == 2 {
                    wgpu::StoreOp::Discard
                } else {
                    wgpu::StoreOp::Store
                },
            })
        };
        Some(wgpu::RenderPassDepthStencilAttachment {
            view: &view.view,
            depth_ops,
            stencil_ops,
        })
    } else {
        None
    };

    let occ_id = r.u()?;
    let ts_id = r.u()?;
    let ts_begin = r.opt()?;
    let ts_end = r.opt()?;

    let occlusion_query_set = if occ_id != 0 {
        Some(&slab.query_set(occ_id)?.set)
    } else {
        None
    };
    let timestamp_writes = if ts_id != 0 {
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &slab.query_set(ts_id)?.set,
            beginning_of_pass_write_index: ts_begin,
            end_of_pass_write_index: ts_end,
        })
    } else {
        None
    };

    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &color_attachments,
        depth_stencil_attachment,
        timestamp_writes,
        occlusion_query_set,
        multiview_mask: None,
    });

    loop {
        match r.u()? {
            op::END_PASS => break,
            op::SET_PIPELINE => {
                let p = slab.render_pipeline(r.u()?)?;
                pass.set_pipeline(p);
            }
            op::SET_BIND_GROUP => {
                let index = r.u()?;
                let bg_id = r.u()?;
                let n = r.u()? as usize;
                let offs = r.take(n)?;
                if bg_id == 0 {
                    pass.set_bind_group(index, None, offs);
                } else {
                    let bg = slab.bind_group(bg_id)?;
                    pass.set_bind_group(index, Some(bg), offs);
                }
            }
            op::SET_VERTEX_BUFFER => {
                let slot = r.u()?;
                let buf_id = r.u()?;
                let off = r.u()? as u64;
                let size = r.opt()?.map(|v| v as u64);
                if buf_id == 0 {
                    // Unbind not supported directly in wgpu pass; ignore.
                } else {
                    let buf = slab.buffer(buf_id)?;
                    let slice = match size {
                        Some(sz) => buf.buf.slice(off..(off + sz).min(buf.size)),
                        None => buf.buf.slice(off..),
                    };
                    pass.set_vertex_buffer(slot, slice);
                }
            }
            op::SET_INDEX_BUFFER => {
                let buf = slab.buffer(r.u()?)?;
                let fmt = if r.u()? == 1 {
                    wgpu::IndexFormat::Uint32
                } else {
                    wgpu::IndexFormat::Uint16
                };
                let off = r.u()? as u64;
                let size = r.opt()?.map(|v| v as u64);
                let slice = match size {
                    Some(sz) => buf.buf.slice(off..(off + sz).min(buf.size)),
                    None => buf.buf.slice(off..),
                };
                pass.set_index_buffer(slice, fmt);
            }
            op::DRAW => {
                let vc = r.u()?;
                let ic = r.u()?;
                let fv = r.u()?;
                let fi = r.u()?;
                pass.draw(fv..(fv + vc), fi..(fi + ic));
            }
            op::DRAW_INDEXED => {
                let ic = r.u()?;
                let inst = r.u()?;
                let fi = r.u()?;
                let base = r.i()?;
                let finst = r.u()?;
                pass.draw_indexed(fi..(fi + ic), base, finst..(finst + inst));
            }
            op::DRAW_INDIRECT => {
                let buf = slab.buffer(r.u()?)?;
                let off = r.u()? as u64;
                pass.draw_indirect(&buf.buf, off);
            }
            op::DRAW_INDEXED_INDIRECT => {
                let buf = slab.buffer(r.u()?)?;
                let off = r.u()? as u64;
                pass.draw_indexed_indirect(&buf.buf, off);
            }
            op::SET_VIEWPORT => {
                let x = r.f()?;
                let y = r.f()?;
                let w = r.f()?;
                let h = r.f()?;
                let min_d = r.f()?;
                let max_d = r.f()?;
                pass.set_viewport(x, y, w, h, min_d, max_d);
            }
            op::SET_SCISSOR => {
                let x = r.u()?;
                let y = r.u()?;
                let w = r.u()?;
                let h = r.u()?;
                pass.set_scissor_rect(x, y, w, h);
            }
            op::SET_BLEND_CONSTANT => {
                let cr = r.f()? as f64;
                let cg = r.f()? as f64;
                let cb = r.f()? as f64;
                let ca = r.f()? as f64;
                pass.set_blend_constant(wgpu::Color {
                    r: cr,
                    g: cg,
                    b: cb,
                    a: ca,
                });
            }
            op::SET_STENCIL_REF => {
                let sr = r.u()?;
                pass.set_stencil_reference(sr);
            }
            op::BEGIN_OCCLUSION => {
                let idx = r.u()?;
                pass.begin_occlusion_query(idx);
            }
            op::END_OCCLUSION => {
                pass.end_occlusion_query();
            }
            other => return Err(format!("unknown render pass opcode {other}")),
        }
    }
    Ok(())
}

fn replay_compute_pass(
    r: &mut Reader<'_>,
    slab: &Slab,
    encoder: &mut wgpu::CommandEncoder,
) -> Result<(), String> {
    let ts_id = r.u()?;
    let ts_begin = r.opt()?;
    let ts_end = r.opt()?;
    let timestamp_writes = if ts_id != 0 {
        Some(wgpu::ComputePassTimestampWrites {
            query_set: &slab.query_set(ts_id)?.set,
            beginning_of_pass_write_index: ts_begin,
            end_of_pass_write_index: ts_end,
        })
    } else {
        None
    };

    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: None,
        timestamp_writes,
    });

    loop {
        match r.u()? {
            op::END_PASS => break,
            op::SET_PIPELINE => {
                let p = slab.compute_pipeline(r.u()?)?;
                pass.set_pipeline(p);
            }
            op::SET_BIND_GROUP => {
                let index = r.u()?;
                let bg_id = r.u()?;
                let n = r.u()? as usize;
                let offs = r.take(n)?;
                if bg_id == 0 {
                    pass.set_bind_group(index, None, offs);
                } else {
                    let bg = slab.bind_group(bg_id)?;
                    pass.set_bind_group(index, Some(bg), offs);
                }
            }
            op::DISPATCH => {
                let x = r.u()?;
                let y = r.u()?;
                let z = r.u()?;
                pass.dispatch_workgroups(x, y, z);
            }
            op::DISPATCH_INDIRECT => {
                let buf = slab.buffer(r.u()?)?;
                let off = r.u()? as u64;
                pass.dispatch_workgroups_indirect(&buf.buf, off);
            }
            other => return Err(format!("unknown compute pass opcode {other}")),
        }
    }
    Ok(())
}
