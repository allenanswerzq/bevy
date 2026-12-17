//! Optional `threert` path-tracing bridge (`globalThis.__native_path` -> `threert-render` `World` + `LiveCore`)
//! sharing Bevy's `wgpu` device and queue.

#![cfg(feature = "threert")]

use alloc::{format, rc::Rc, string::String, vec::Vec};
use core::cell::RefCell;
use std::path::PathBuf;

use rquickjs::{Array, Ctx, Exception, Function, Object, Result as JsResult, TypedArray};
use serde_json::{Value as J, json};
use threert_render::{
    api,
    gpu::{Gpu, GpuOptions},
    live::{Camera, LiveCore},
    world::World,
};

use crate::js_gpu::GpuState;

/// Per-runtime ThreeRT path-tracing state (`World` + `LiveCore`) sharing Bevy's `wgpu` device.
pub struct PathState {
    pub gpu: Option<Gpu>,
    pub hwrt: bool,
    pub adapter_name: String,
    pub backend_name: String,
    pub world: World,
    pub live: Option<LiveCore>,
    pub last_cam: Option<Camera>,
    pub spp: u32,
    pub bounces: u32,
    pub frames: u32,
    pub assets_dir: PathBuf,
    pub presets_dir: PathBuf,
}

impl PathState {
    pub fn new(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        assets_dir: PathBuf,
    ) -> Result<Self, String> {
        let info = adapter.get_info();
        let gpu = Gpu::from_device(instance, adapter, device, queue, GpuOptions::default())
            .map_err(|e| format!("threert Gpu::from_device failed: {e:#}"))?;
        let hwrt = gpu.hwrt;
        let presets_dir = assets_dir.join("presets");
        Ok(Self {
            gpu: Some(gpu),
            hwrt,
            adapter_name: info.name,
            backend_name: format!("{:?}", info.backend),
            world: World::default(),
            live: None,
            last_cam: None,
            spp: 1,
            bounces: 4,
            frames: 0,
            assets_dir,
            presets_dir,
        })
    }
}

fn js_err(ctx: &Ctx<'_>, msg: impl Into<String>) -> rquickjs::Error {
    Exception::throw_message(ctx, &msg.into())
}

fn map_api_err(ctx: &Ctx<'_>, e: api::Error) -> rquickjs::Error {
    js_err(ctx, format!("{e}"))
}

fn parse_json(ctx: &Ctx<'_>, s: &str) -> JsResult<J> {
    serde_json::from_str(s).map_err(|e| js_err(ctx, format!("invalid JSON: {e}")))
}

fn f32_vec(arr: Option<TypedArray<'_, f32>>) -> Option<Vec<f32>> {
    arr.map(|a| {
        #[expect(unsafe_code, reason = "rquickjs TypedArray::as_slice is unsafe; we copy immediately without re-entering JS")]
        // SAFETY: We copy the slice immediately without re-entering JS.
        unsafe { a.as_slice() }.to_vec()
    })
}

fn u32_vec(arr: Option<TypedArray<'_, u32>>) -> Option<Vec<u32>> {
    arr.map(|a| {
        #[expect(unsafe_code, reason = "rquickjs TypedArray::as_slice is unsafe; we copy immediately without re-entering JS")]
        // SAFETY: We copy the slice immediately without re-entering JS.
        unsafe { a.as_slice() }.to_vec()
    })
}

fn u8_vec(arr: Option<TypedArray<'_, u8>>) -> Option<Vec<u8>> {
    arr.and_then(|a| {
        #[expect(unsafe_code, reason = "rquickjs TypedArray::as_bytes is unsafe; we copy immediately without re-entering JS")]
        // SAFETY: We copy the bytes immediately without re-entering JS.
        unsafe { a.as_bytes() }.map(|b| b.to_vec())
    })
}

/// Install `globalThis.__native_path` on `ctx`, uploading rendered path-traced frames into `gpu_state`'s canvas texture.
pub fn install(
    ctx: &Ctx<'_>,
    path_state: Rc<RefCell<PathState>>,
    gpu_state: Rc<RefCell<GpuState>>,
) -> JsResult<()> {
    let obj = Object::new(ctx.clone())?;

    {
        let st = path_state.clone();
        obj.set(
            "info",
            Function::new(ctx.clone(), move || -> String {
                let s = st.borrow();
                json!({
                    "hwrt": s.hwrt,
                    "adapter": s.adapter_name,
                    "backend": s.backend_name,
                    "tier": if s.hwrt { "hwrt" } else { "swbvh" },
                })
                .to_string()
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "geometry",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, id: u32, bufs: Array<'_>| -> JsResult<()> {
                    let pv = f32_vec(bufs.get::<Option<TypedArray<'_, f32>>>(0)?).unwrap_or_default();
                    let nv = f32_vec(bufs.get::<Option<TypedArray<'_, f32>>>(1)?).unwrap_or_default();
                    let uvv = f32_vec(bufs.get::<Option<TypedArray<'_, f32>>>(2)?).unwrap_or_default();
                    let idxv = u32_vec(bufs.get::<Option<TypedArray<'_, u32>>>(3)?).unwrap_or_default();
                    let gv = u32_vec(bufs.get::<Option<TypedArray<'_, u32>>>(4)?);
                    let cv = f32_vec(bufs.get::<Option<TypedArray<'_, f32>>>(5)?);
                    let mut s = st.borrow_mut();
                    api::geometry(
                        &mut s.world,
                        id,
                        &pv,
                        &nv,
                        &uvv,
                        &idxv,
                        gv.as_deref(),
                        cv.as_deref(),
                    )
                    .map_err(|e| map_api_err(&ctx, e))
                },
            )?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "texture",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>,
                      id: u32,
                      desc_s: String,
                      data: Option<TypedArray<'_, u8>>|
                      -> JsResult<()> {
                    let desc = parse_json(&ctx, &desc_s)?;
                    let bytes = u8_vec(data);
                    api::texture(&mut st.borrow_mut().world, id, &desc, bytes.as_deref())
                        .map_err(|e| map_api_err(&ctx, e))
                },
            )?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "shader",
            Function::new(ctx.clone(), move |name: String, code: String, helpers: String| {
                st.borrow_mut().world.set_shader(&name, code, helpers);
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "volumeFunction",
            Function::new(ctx.clone(), move |name: String, code: String, helpers: String| {
                st.borrow_mut().world.set_volume_fn(&name, code, helpers);
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "particleFunction",
            Function::new(ctx.clone(), move |name: String, code: String, helpers: String| {
                st.borrow_mut().world.set_particle_fn(&name, code, helpers);
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "particleData",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, id: u32, rows: u32, data: TypedArray<'_, f32>| -> JsResult<()> {
                    let v = f32_vec(Some(data)).unwrap_or_default();
                    st.borrow_mut()
                        .world
                        .set_particle_data(id, rows, &v)
                        .map_err(|e| js_err(&ctx, format!("{e:#}")))
                },
            )?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "material",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, id: u32, desc_s: String| -> JsResult<()> {
                let desc = parse_json(&ctx, &desc_s)?;
                api::material(&mut st.borrow_mut().world, id, &desc)
                    .map_err(|e| map_api_err(&ctx, e))
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "object",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, id: u32, desc_s: String| -> JsResult<()> {
                let desc = parse_json(&ctx, &desc_s)?;
                api::object(&mut st.borrow_mut().world, id, &desc)
                    .map_err(|e| map_api_err(&ctx, e))
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "transform",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, id: u32, trs: TypedArray<'_, f32>| -> JsResult<()> {
                    let v = f32_vec(Some(trs)).unwrap_or_default();
                    api::transform(&mut st.borrow_mut().world, id, &v)
                        .map_err(|e| map_api_err(&ctx, e))
                },
            )?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "matrix",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, id: u32, m: TypedArray<'_, f32>| -> JsResult<()> {
                    let v = f32_vec(Some(m)).unwrap_or_default();
                    api::matrix(&mut st.borrow_mut().world, id, &v)
                        .map_err(|e| map_api_err(&ctx, e))
                },
            )?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "instances",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>,
                      id: u32,
                      count: u32,
                      matrices: Option<TypedArray<'_, f32>>,
                      colors: Option<TypedArray<'_, f32>>,
                      custom: Option<TypedArray<'_, f32>>|
                      -> JsResult<()> {
                    let mv = f32_vec(matrices);
                    let cv = f32_vec(colors);
                    let cdv = f32_vec(custom);
                    st.borrow_mut()
                        .world
                        .set_instances(id, count, mv, cv, cdv)
                        .map_err(|e| js_err(&ctx, format!("{e:#}")))
                },
            )?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "visible",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, id: u32, v: bool| -> JsResult<()> {
                st.borrow_mut()
                    .world
                    .set_visible(id, v)
                    .map_err(|e| js_err(&ctx, format!("{e:#}")))
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "power",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, id: u32, p: f32| -> JsResult<()> {
                st.borrow_mut()
                    .world
                    .set_power(id, p)
                    .map_err(|e| js_err(&ctx, format!("{e:#}")))
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "customData",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, id: u32, v0: f64, v1: f64, v2: f64, v3: f64| -> JsResult<()> {
                    api::custom_data(&mut st.borrow_mut().world, id, &[v0, v1, v2, v3])
                        .map_err(|e| map_api_err(&ctx, e))
                },
            )?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "light",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, id: u32, desc_s: String| -> JsResult<()> {
                let desc = parse_json(&ctx, &desc_s)?;
                api::light(&mut st.borrow_mut().world, id, &desc).map_err(|e| map_api_err(&ctx, e))
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "camera",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, id: u32, desc_s: String| -> JsResult<()> {
                let desc = parse_json(&ctx, &desc_s)?;
                api::camera(&mut st.borrow_mut().world, id, &desc)
                    .map_err(|e| map_api_err(&ctx, e))
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "remove",
            Function::new(ctx.clone(), move |id: u32| {
                let mut none = None;
                api::remove(&mut st.borrow_mut().world, &mut none, id);
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "environment",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, desc_s: String| -> JsResult<()> {
                let desc = parse_json(&ctx, &desc_s)?;
                api::environment(&mut st.borrow_mut().world, &desc)
                    .map_err(|e| map_api_err(&ctx, e))
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "settings",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, desc_s: String| -> JsResult<()> {
                let desc = parse_json(&ctx, &desc_s)?;
                api::settings(&mut st.borrow_mut().world, &desc);
                Ok(())
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "setRendering",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, req_s: String| -> JsResult<()> {
                let j = parse_json(&ctx, &req_s)?;
                let mut s = st.borrow_mut();
                if let Some(spp) = j.get("spp").and_then(J::as_u64) {
                    s.spp = (spp as u32).max(1);
                }
                if let Some(bounces) = j.get("bounces").and_then(J::as_u64) {
                    let b = (bounces as u32).max(1);
                    s.bounces = b;
                    if let Some(ref mut lc) = s.live {
                        lc.bounces = b;
                    }
                }
                Ok(())
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "renderingStatus",
            Function::new(ctx.clone(), move || -> String {
                let s = st.borrow();
                json!({
                    "spp": s.spp,
                    "bounces": s.bounces,
                    "frames": s.frames,
                    "hwrt": s.hwrt,
                })
                .to_string()
            })?,
        )?;
    }

    {
        let st = path_state.clone();
        obj.set(
            "pick",
            Function::new(ctx.clone(), move |u: f32, v: f32| -> Option<String> {
                let s = st.borrow();
                let lc = s.live.as_ref()?;
                let (name, pos, inst) = lc.pick(u, v)?;
                Some(
                    json!({
                        "target": name,
                        "point": [pos.x, pos.y, pos.z],
                        "instanceId": inst,
                    })
                    .to_string(),
                )
            })?,
        )?;
    }

    // renderFrame(width, height, dt) -> JSON stats, and uploads BGRA output to Bevy's shared canvas texture!
    {
        let st = path_state;
        let gs = gpu_state;
        obj.set(
            "renderFrame",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, width: u32, height: u32, dt: f32| -> JsResult<String> {
                    let w = width.max(1);
                    let h = height.max(1);
                    let mut s = st.borrow_mut();

                    let PathState {
                        gpu,
                        world,
                        live,
                        last_cam,
                        spp,
                        bounces,
                        frames,
                        assets_dir,
                        presets_dir,
                        ..
                    } = &mut *s;

                    if live.is_none() {
                        let g = gpu
                            .take()
                            .ok_or_else(|| js_err(&ctx, "ThreeRT GPU already consumed"))?;
                        world.take_changes();
                        let mut lc = LiveCore::new(g, world, assets_dir, presets_dir, w, h)
                            .map_err(|e| js_err(&ctx, format!("LiveCore::new: {e:#}")))?;
                        lc.bounces = *bounces;
                        let cam = lc.scene_camera();
                        lc.set_camera(cam);
                        *last_cam = Some(cam);
                        *live = Some(lc);
                    } else if let Some(lc) = live.as_mut() {
                        if lc.w != w || lc.h != h {
                            lc.resize(w, h)
                                .map_err(|e| js_err(&ctx, format!("LiveCore::resize: {e:#}")))?;
                        }
                        lc.advance_time(dt.clamp(0.0, 0.25));
                        lc.commit(world)
                            .map_err(|e| js_err(&ctx, format!("LiveCore::commit: {e:#}")))?;
                        let cam = lc.scene_camera();
                        if *last_cam != Some(cam) {
                            *last_cam = Some(cam);
                            lc.set_camera(cam);
                        }
                    }

                    let lc = live.as_mut().unwrap();
                    lc.render((*spp).max(1), |_, _| {});
                    *frames += 1;

                    let bgra = lc
                        .read_bgra()
                        .map_err(|e| js_err(&ctx, format!("LiveCore::read_bgra: {e:#}")))?;

                    {
                        let mut g = gs.borrow_mut();
                        let GpuState {
                            device,
                            queue,
                            canvas,
                            slab,
                            ..
                        } = &mut *g;
                        canvas.resize(w, h, slab);
                        let tex_id = canvas.ensure_texture(device, slab);
                        if let Ok(tex) = slab.texture(tex_id) {
                            queue.write_texture(
                                wgpu::TexelCopyTextureInfo {
                                    texture: &tex.tex,
                                    mip_level: 0,
                                    origin: wgpu::Origin3d::ZERO,
                                    aspect: wgpu::TextureAspect::All,
                                },
                                &bgra,
                                wgpu::TexelCopyBufferLayout {
                                    offset: 0,
                                    bytes_per_row: Some(w * 4),
                                    rows_per_image: Some(h),
                                },
                                wgpu::Extent3d {
                                    width: w,
                                    height: h,
                                    depth_or_array_layers: 1,
                                },
                            );
                            canvas.drawn_this_frame = true;
                        }
                    }

                    Ok(json!({ "frame": *frames, "width": w, "height": h }).to_string())
                },
            )?,
        )?;
    }

    ctx.globals().set("__native_path", obj)?;
    Ok(())
}
