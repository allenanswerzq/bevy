//! Sandboxed `rquickjs` runtime with ES module loading, web-platform globals,
//! native `navigator.gpu` (`wgpu 30`), and optional ThreeRT `__engine` path tracing.

use alloc::{
    format,
    rc::Rc,
    string::{String, ToString},
    vec::Vec,
};
use core::cell::RefCell;
use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
    time::Instant,
};

use rquickjs::{
    CatchResultExt, Context, Ctx, Error as JsError, Exception, Function, Module, Object, Runtime,
    TypedArray,
    loader::{ImportAttributes, Loader, Resolver},
};
use tracing::{error, info, warn};

use crate::js_c2d::{self, Canvas2dBridge};
use crate::js_gpu::{self, GpuState};
#[cfg(feature = "threert")]
use crate::js_path::{self, PathState};

const RUNTIME_JS: &str = include_str!("js/runtime.js");
const WEBGPU_JS: &str = include_str!("js/webgpu.js");
const CANVAS2D_JS: &str = include_str!("js/canvas2d.js");
#[cfg(feature = "threert")]
const PATH_JS: &str = include_str!("js/path.js");

/// Module and asset registry for ES module imports (`"three/webgpu"`, `"three/tsl"`, local files)
/// and sandboxed local `fetch()` asset loading.
#[derive(Clone, Default)]
pub struct ModuleRegistry {
    /// Optional directory containing `three.webgpu.js`, `three.core.js`, `three.tsl.js`, `three.nodes.js`.
    pub three_build_dir: Option<PathBuf>,
    /// Optional root directory for sandboxed local `fetch()` calls (glTF, HDR, textures).
    pub assets_dir: Option<PathBuf>,
    /// In-memory module overrides keyed by specifier.
    pub modules: HashMap<String, String>,
}

impl ModuleRegistry {
    /// Configure a `three.js` `build/` directory (containing `three.webgpu.js`, `three.tsl.js`, etc.).
    pub fn with_three_build_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.three_build_dir = Some(dir.into());
        self
    }

    /// Configure the root directory for sandboxed local `fetch()` asset requests.
    pub fn with_assets_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.assets_dir = Some(dir.into());
        self
    }

    /// Insert an in-memory ES module source for `specifier`.
    pub fn with_module(mut self, specifier: impl Into<String>, source: impl Into<String>) -> Self {
        self.modules.insert(specifier.into(), source.into());
        self
    }

    fn resolve_specifier(&self, base: &str, name: &str) -> Option<String> {
        if self.modules.contains_key(name) {
            return Some(name.to_string());
        }
        if let Some(ref dir) = self.three_build_dir {
            let mapped = match name {
                "three" | "three/webgpu" => Some(dir.join("three.webgpu.js")),
                "three/tsl" => Some(dir.join("three.tsl.js")),
                "three/core" => Some(dir.join("three.core.js")),
                "three/nodes" => Some(dir.join("three.nodes.js")),
                _ if name.starts_with("three/addons/") => {
                    let rel = name.trim_start_matches("three/addons/");
                    dir.parent().map(|root| root.join("examples/jsm").join(rel))
                }
                _ if name.starts_with("three/examples/jsm/") => {
                    let rel = name.trim_start_matches("three/examples/jsm/");
                    dir.parent().map(|root| root.join("examples/jsm").join(rel))
                }
                _ if name.starts_with("./") || name.starts_with("../") => {
                    let base_dir = Path::new(base).parent().unwrap_or(dir.as_path());
                    Some(base_dir.join(name))
                }
                _ => None,
            };
            if let Some(p) = mapped
                && p.exists()
            {
                return Some(p.to_string_lossy().into_owned());
            }
        }
        if Path::new(name).exists() {
            return Some(name.to_string());
        }
        None
    }
}

fn safe_asset_path(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => out.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

struct ThreeJsResolver {
    reg: ModuleRegistry,
}

impl Resolver for ThreeJsResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attrs: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        self.reg
            .resolve_specifier(base, name)
            .ok_or_else(|| JsError::new_resolving_message(base, name, "module not found"))
    }
}

struct ThreeJsLoader {
    reg: ModuleRegistry,
}

impl Loader for ThreeJsLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attrs: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js>> {
        if let Some(src) = self.reg.modules.get(name) {
            return Module::declare(ctx.clone(), name, src.as_str());
        }
        let src = std::fs::read_to_string(name).map_err(|e| {
            JsError::new_loading_message(name, format!("failed to read {name}: {e}"))
        })?;
        Module::declare(ctx.clone(), name, src)
    }
}

/// Self-contained JS + WebGPU (+ optional ThreeRT path tracing) runtime executing vanilla `three.js r187`.
pub struct ThreeJsRuntime {
    rt: Runtime,
    ctx: Context,
    gpu: Rc<RefCell<GpuState>>,
    c2d: Rc<RefCell<Canvas2dBridge>>,
    #[cfg(feature = "threert")]
    _path: Option<Rc<RefCell<PathState>>>,
    start: Instant,
    last_host_size: (u32, u32),
}

impl ThreeJsRuntime {
    /// Create a new `ThreeJsRuntime` sharing `adapter`, `device`, and `queue`.
    pub fn new(
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        width: u32,
        height: u32,
        modules: ModuleRegistry,
    ) -> Result<Self, String> {
        Self::new_inner(None, adapter, device, queue, width, height, modules)
    }

    /// Create a new `ThreeJsRuntime` with both `navigator.gpu` and ThreeRT's `__engine` path tracer.
    #[cfg(feature = "threert")]
    pub fn new_with_threert(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        width: u32,
        height: u32,
        modules: ModuleRegistry,
    ) -> Result<Self, String> {
        Self::new_inner(Some(instance), adapter, device, queue, width, height, modules)
    }

    fn new_inner(
        instance: Option<wgpu::Instance>,
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        width: u32,
        height: u32,
        modules: ModuleRegistry,
    ) -> Result<Self, String> {
        let assets_dir = modules
            .assets_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from("."));

        let rt = Runtime::new().map_err(|e| format!("failed to create QuickJS runtime: {e}"))?;
        rt.set_memory_limit(512 * 1024 * 1024);
        rt.set_max_stack_size(8 * 1024 * 1024);
        rt.set_host_promise_rejection_tracker(Some(Box::new(|ctx, _promise, reason, is_handled| {
            if !is_handled {
                let msg = reason
                    .as_exception()
                    .map(|e| format!("{e}"))
                    .or_else(|| reason.as_string().and_then(|s| s.to_string().ok()))
                    .unwrap_or_else(|| format!("{reason:?}"));
                let _ = ctx;
                error!(target: "bevy_threejs::js", "unhandled promise rejection: {msg}");
            }
        })));
        rt.set_loader(
            ThreeJsResolver {
                reg: modules.clone(),
            },
            ThreeJsLoader { reg: modules },
        );

        let ctx =
            Context::full(&rt).map_err(|e| format!("failed to create QuickJS context: {e}"))?;
        let c2d = Rc::new(RefCell::new(Canvas2dBridge::default()));
        let gpu = Rc::new(RefCell::new(GpuState::new(
            adapter.clone(),
            device.clone(),
            queue.clone(),
            width,
            height,
        )));

        #[cfg(feature = "threert")]
        let path_state = if let Some(inst) = instance {
            Some(Rc::new(RefCell::new(PathState::new(
                inst,
                adapter,
                device,
                queue,
                assets_dir.clone(),
            )?)))
        } else {
            None
        };
        #[cfg(not(feature = "threert"))]
        let _ = instance;

        let start = Instant::now();

        ctx.with(|ctx| -> Result<(), String> {
            let sys = Object::new(ctx.clone()).map_err(|e| e.to_string())?;
            sys.set(
                "log",
                Function::new(ctx.clone(), |level: i32, msg: String| match level {
                    2 => error!(target: "bevy_threejs::js", "{msg}"),
                    1 => warn!(target: "bevy_threejs::js", "{msg}"),
                    _ => info!(target: "bevy_threejs::js", "{msg}"),
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;

            let t0 = start;
            sys.set(
                "nowMs",
                Function::new(ctx.clone(), move || -> f64 {
                    t0.elapsed().as_secs_f64() * 1000.0
                })
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;

            install_sys_io(&ctx, &sys, assets_dir.clone()).map_err(|e| e.to_string())?;

            ctx.globals()
                .set("__native_sys", sys)
                .map_err(|e| e.to_string())?;

            // Install __native_gpu and __bevy.canvas* (bevy_canvas2d)
            js_gpu::install(&ctx, gpu.clone()).map_err(|e| e.to_string())?;
            js_c2d::install(&ctx, c2d.clone()).map_err(|e| e.to_string())?;

            // Install __native_path when `threert` feature is enabled
            #[cfg(feature = "threert")]
            if let Some(ref ps) = path_state {
                js_path::install(&ctx, ps.clone(), gpu.clone()).map_err(|e| e.to_string())?;
            }

            // Evaluate web globals + navigator.gpu (+ __engine)
            ctx.eval::<(), _>(RUNTIME_JS)
                .catch(&ctx)
                .map_err(|e| format!("runtime.js init failed: {e}"))?;
            ctx.eval::<(), _>(WEBGPU_JS)
                .catch(&ctx)
                .map_err(|e| format!("webgpu.js init failed: {e}"))?;
            ctx.eval::<(), _>(CANVAS2D_JS)
                .catch(&ctx)
                .map_err(|e| format!("canvas2d.js init failed: {e}"))?;
            #[cfg(feature = "threert")]
            if path_state.is_some() {
                ctx.eval::<(), _>(PATH_JS)
                    .catch(&ctx)
                    .map_err(|e| format!("path.js init failed: {e}"))?;
            }
            ctx.eval::<(), _>(format!(
                "window.innerWidth = globalThis.innerWidth = {width}; \
                 window.innerHeight = globalThis.innerHeight = {height}; \
                 globalThis.__bevyGpuCanvas._width = {width}; \
                 globalThis.__bevyGpuCanvas._height = {height};"
            ))
            .catch(&ctx)
            .map_err(|e| format!("initial size sync failed: {e}"))?;
            Ok(())
        })?;

        Ok(Self {
            rt,
            ctx,
            gpu,
            c2d,
            #[cfg(feature = "threert")]
            _path: path_state,
            start,
            last_host_size: (width, height),
        })
    }

    /// Evaluate the entry ES module source and drain initial Promise microtasks.
    pub fn load_module(&mut self, name: &str, source: &str) -> Result<(), String> {
        self.ctx.with(|ctx| -> Result<(), String> {
            let module = Module::declare(ctx.clone(), name, source)
                .catch(&ctx)
                .map_err(|e| format!("failed to parse module {name}: {e}"))?;
            let (_mod, promise) = module
                .eval()
                .catch(&ctx)
                .map_err(|e| format!("failed to evaluate module {name}: {e}"))?;
            let _ = promise;
            Ok(())
        })?;
        self.drain_jobs()
    }

    /// Forward a DOM input event (`pointerdown`, `pointermove`, `pointerup`, `wheel`, `keydown`, `keyup`) into JS.
    pub fn dispatch_event(&mut self, event_type: &str, payload_json: &str) -> Result<(), String> {
        self.ctx.with(|ctx| -> Result<(), String> {
            let f: Function<'_> = ctx
                .globals()
                .get("__bevyThreeJsDispatchEvent")
                .map_err(|e| e.to_string())?;
            f.call::<_, ()>((event_type, payload_json))
                .catch(&ctx)
                .map_err(|e| format!("dispatch_event({event_type}) failed: {e}"))
        })?;
        self.drain_jobs()
    }

    /// Run one frame tick (resize check, due timers, `requestAnimationFrame` callbacks, microtasks).
    pub fn step(&mut self, width: u32, height: u32, dpr: f32) -> Result<bool, String> {
        {
            let mut g = self.gpu.borrow_mut();
            let GpuState { canvas, slab, .. } = &mut *g;
            if self.last_host_size != (width, height) {
                self.last_host_size = (width, height);
                canvas.resize(width, height, slab);
            }
            canvas.begin_frame();
        }
        let now_ms = self.start.elapsed().as_secs_f64() * 1000.0;
        self.ctx.with(|ctx| -> Result<(), String> {
            let tick: Function<'_> = ctx
                .globals()
                .get("__bevyThreeJsTick")
                .map_err(|e| e.to_string())?;
            tick.call::<_, ()>((width, height, dpr as f64, now_ms))
                .catch(&ctx)
                .map_err(|e| format!("three.js frame error: {e}"))?;
            Ok(())
        })?;
        self.drain_jobs()?;
        Ok(self.gpu.borrow().canvas.drawn_this_frame)
    }

    fn drain_jobs(&mut self) -> Result<(), String> {
        for _ in 0..10_000 {
            match self.rt.execute_pending_job() {
                Ok(true) => continue,
                Ok(false) => return Ok(()),
                Err(_) => {
                    let msg = self.ctx.with(|ctx| {
                        let exc = ctx.catch();
                        format!("{exc:?}")
                    });
                    return Err(format!("unhandled JS microtask exception: {msg}"));
                }
            }
        }
        Ok(())
    }

    /// Evaluate a small JS expression returning a `u32`.
    pub fn eval_u32(&mut self, expr: &str) -> Result<u32, String> {
        self.ctx.with(|ctx| {
            ctx.eval::<u32, _>(expr)
                .catch(&ctx)
                .map_err(|e| format!("eval_u32 failed: {e}"))
        })
    }

    /// Flush queued Canvas 2D commands and read back straight RGBA8 pixels for `canvas_id` (1-based).
    pub fn readback_canvas2d_rgba8(&mut self, canvas_id: u32) -> Result<(u32, u32, Vec<u8>), String> {
        self.ctx.with(|ctx| -> Result<(), String> {
            if let Ok(Some(flush)) = ctx.globals().get::<_, Option<Function<'_>>>("__bee_canvas_flush") {
                flush.call::<_, ()>(()).catch(&ctx).map_err(|e| format!("canvas2d flush: {e}"))?;
            }
            Ok(())
        })?;
        self.c2d
            .borrow_mut()
            .registry
            .read_rgba(canvas_id)
            .ok_or_else(|| format!("canvas2d id {canvas_id} not found"))
    }

    /// Returns true if the script has created/drawn to the WebGPU canvas texture.
    pub fn has_canvas_texture(&self) -> bool {
        let g = self.gpu.borrow();
        g.canvas.texture_id != 0
    }

    /// Borrow the underlying canvas texture to blit into Bevy's `ViewTarget`.
    pub fn with_canvas_texture<R>(
        &self,
        f: impl FnOnce(&wgpu::Texture, wgpu::TextureFormat, bool) -> R,
    ) -> Option<R> {
        let g = self.gpu.borrow();
        let tex_id = g.canvas.texture_id;
        if tex_id == 0 {
            return None;
        }
        let tex = g.slab.texture(tex_id).ok()?;
        Some(f(&tex.tex, tex.format, g.canvas.opaque))
    }

    /// Read back the current canvas texture as RGBA8 pixels (for headless tests / verification).
    pub fn readback_rgba8(&self) -> Result<(u32, u32, Vec<u8>), String> {
        let g = self.gpu.borrow();
        let tex_id = g.canvas.texture_id;
        let tex = g
            .slab
            .texture(tex_id)
            .map_err(|_| "canvas texture not yet created".to_string())?;
        let w = tex.size.width;
        let h = tex.size.height;
        let is_f16 = matches!(tex.format, wgpu::TextureFormat::Rgba16Float);
        let bpp = if is_f16 { 8 } else { 4 };
        let bpr = (w * bpp).next_multiple_of(256);
        let buf_size = (bpr * h) as u64;
        let readback = g.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bevy_threejs_readback"),
            size: buf_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = g
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bevy_threejs_readback_enc"),
            });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex.tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        g.queue.submit(core::iter::once(enc.finish()));
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|_| "readback channel closed".to_string())?
            .map_err(|e| format!("readback map failed: {e}"))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| format!("get_mapped_range failed: {e}"))?;
        let is_bgra = matches!(
            tex.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let row = &mapped[(y * bpr) as usize..(y * bpr + w * bpp) as usize];
            if is_f16 {
                for px in row.chunks_exact(8) {
                    let f = |lo: u8, hi: u8| -> u8 {
                        let bits = u16::from_le_bytes([lo, hi]);
                        let v = f16_to_f32(bits).clamp(0.0, 1.0);
                        let srgb = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
                        (srgb.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                    };
                    let a = (f16_to_f32(u16::from_le_bytes([px[6], px[7]])).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    out.extend_from_slice(&[f(px[0], px[1]), f(px[2], px[3]), f(px[4], px[5]), a]);
                }
            } else if is_bgra {
                for px in row.chunks_exact(4) {
                    out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
            } else {
                out.extend_from_slice(row);
            }
        }
        drop(mapped);
        readback.unmap();
        Ok((w, h, out))
    }
}

fn install_sys_io<'js>(
    ctx: &Ctx<'js>,
    sys: &Object<'js>,
    adir: PathBuf,
) -> rquickjs::Result<()> {
    sys.set(
        "readAsset",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, rel: String| -> rquickjs::Result<Option<TypedArray<'js, u8>>> {
                let Some(path) = safe_asset_path(&adir, &rel) else {
                    return Ok(None);
                };
                match std::fs::read(&path) {
                    Ok(bytes) => Ok(Some(TypedArray::new(ctx, bytes)?)),
                    Err(_) => Ok(None),
                }
            },
        )?,
    )?;

    sys.set(
        "decodeImage",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, data: TypedArray<'js, u8>| -> rquickjs::Result<Object<'js>> {
                #[expect(
                    unsafe_code,
                    reason = "rquickjs TypedArray::as_bytes is unsafe; we decode without re-entering JS"
                )]
                // SAFETY: We do not re-enter JS while borrowing the TypedArray bytes.
                let bytes = unsafe { data.as_bytes() }
                    .ok_or_else(|| Exception::throw_message(&ctx, "detached image buffer"))?;
                let img = image::load_from_memory(bytes)
                    .map_err(|e| {
                        Exception::throw_message(&ctx, &format!("image decode failed: {e}"))
                    })?
                    .to_rgba8();
                let out = Object::new(ctx.clone())?;
                out.set("width", img.width())?;
                out.set("height", img.height())?;
                out.set("data", TypedArray::new(ctx, img.into_raw())?)?;
                Ok(out)
            },
        )?,
    )?;
    Ok(())
}

fn f16_to_f32(h: u16) -> f32 {
    let s = ((h >> 15) as u32) << 31;
    let e = ((h >> 10) & 0x1f) as u32;
    let m = (h & 0x3ff) as u32;
    let bits = if e == 0 {
        if m == 0 {
            s
        } else {
            let mut mm = m;
            let mut ee = 127 - 14;
            while (mm & 0x400) == 0 {
                mm <<= 1;
                ee -= 1;
            }
            s | (ee << 23) | ((mm & 0x3ff) << 13)
        }
    } else if e == 31 {
        s | (0xff << 23) | (m << 13)
    } else {
        s | ((e + (127 - 15)) << 23) | (m << 13)
    };
    f32::from_bits(bits)
}
