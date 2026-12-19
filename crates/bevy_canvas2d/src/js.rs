//! `bevy_js::JsExtension` ([`Canvas2dJsExtension`]) and ECS image sync
//! exposing HTML5 Canvas 2D (`canvas.getContext("2d")`) to sandboxed
//! JavaScript and TypeScript modules.

use alloc::{format, rc::Rc, string::String, vec::Vec};
use core::cell::RefCell;

use bevy_app::{App, PostUpdate};
use bevy_asset::Assets;
use bevy_ecs::{
    entity::Entity,
    system::{Commands, Local, NonSendMut, Query, ResMut},
};
use bevy_image::Image;
use bevy_js::{
    rquickjs::{self, Ctx, Exception, Function, Object, Persistent, TypedArray},
    JsAppExt, JsExtension, JsExtensionData, JsRuntime, JsRuntimes,
};
use bevy_platform::collections::HashMap;
use bevy_text::FontCx;
use serde::de::DeserializeOwned;

use crate::{
    color::parse_css_color,
    ops::{CanvasOp, CanvasPathEl},
    plugin::{upload_rgba_to_image, with_shared_fonts, Canvas2dImage},
    registry::Canvas2dRegistry,
};

/// Modular Canvas 2D JS implementation evaluated as `(host) => ({ flush })`
/// so no internal helpers or native bridge objects leak onto `globalThis`.
const CANVAS2D_JS: &str = concat!(
    "(function (host) {\n",
    include_str!("js/css.js"),
    "\n",
    include_str!("js/matrix.js"),
    "\n",
    include_str!("js/path.js"),
    "\n",
    include_str!("js/context.js"),
    "\n",
    include_str!("js/install.js"),
    "\n})",
);

/// Per-runtime Canvas 2D backing store installed into [`JsExtensionData`].
///
/// Holds no JS `Persistent` handles so Rust `Rc` clones captured by JS closures
/// never form a Rust <-> JS GC cycle.
struct Canvas2dJsState {
    registry: Canvas2dRegistry,
    next_image_id: u32,
}

impl Default for Canvas2dJsState {
    fn default() -> Self {
        Self {
            registry: Canvas2dRegistry::new(),
            next_image_id: 100_000,
        }
    }
}

/// Owned `Persistent` handle to `flushOps`, stored directly in [`JsExtensionData`]
/// so `JsRuntime::drop` releases it before `QuickJS` tears down the context.
struct Canvas2dJsFlush(Persistent<Function<'static>>);

type SharedCanvas2dState = Rc<RefCell<Canvas2dJsState>>;

/// [`JsExtension`] installing HTML5 Canvas 2D (`canvas.getContext("2d")`,
/// `Path2D`, `DOMMatrix`, `CanvasGradient`, `CanvasPattern`, `toDataURL`) into
/// any [`JsRuntime`] that has [`bevy_js::JsWebExtension`] installed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Canvas2dJsExtension;

impl Canvas2dJsExtension {
    /// Flushes any queued JS Canvas 2D ops on `runtime` and reads straight
    /// `RGBA8` pixels for `canvas_id` (1-based).
    pub fn read_rgba(runtime: &JsRuntime, canvas_id: u32) -> Option<(u32, u32, Vec<u8>)> {
        flush_js_canvas(runtime);
        let state = runtime.with_extension_data::<SharedCanvas2dState, _>(Rc::clone)?;
        let mut guard = state.borrow_mut();
        guard.registry.read_rgba(canvas_id)
    }
}

impl JsExtension for Canvas2dJsExtension {
    fn name(&self) -> &str {
        "bevy_canvas2d::js"
    }

    fn install<'js>(&self, ctx: &Ctx<'js>, data: &mut JsExtensionData) -> rquickjs::Result<()> {
        let state = Rc::new(RefCell::new(Canvas2dJsState::default()));
        let host = build_host_object(ctx, Rc::clone(&state))?;
        let init: Function<'js> = ctx.eval(CANVAS2D_JS)?;
        let hooks: Object<'js> = init.call((host,))?;
        let flush: Function<'js> = hooks.get("flush")?;
        data.insert(Canvas2dJsFlush(Persistent::save(ctx, flush)));
        data.insert(state);
        Ok(())
    }
}

/// Registers [`Canvas2dJsExtension`] and its `PostUpdate` image sync system on `app`.
pub(crate) fn register_js_canvas2d(app: &mut App) {
    app.add_js_extension(Canvas2dJsExtension);
    app.add_systems(PostUpdate, sync_js_canvas2d_images);
}

fn flush_js_canvas(runtime: &JsRuntime) {
    let flush = runtime.with_extension_data::<Canvas2dJsFlush, _>(|hook| hook.0.clone());
    if let Some(flush) = flush {
        let _ = runtime.with_ctx(runtime.settings().step_time_limit, |ctx| {
            flush.restore(ctx)?.call::<_, ()>(())
        });
    }
}

fn sync_js_canvas2d_images(
    mut commands: Commands,
    runtimes: NonSendMut<JsRuntimes>,
    mut images: ResMut<Assets<Image>>,
    mut font_cx: Option<ResMut<FontCx>>,
    existing: Query<&Canvas2dImage>,
    // Track `(state_ptr, version)` so hot-reloaded runtimes always re-upload.
    mut uploaded: Local<HashMap<Entity, (usize, u64)>>,
) {
    let stale: Vec<Entity> = uploaded
        .keys()
        .copied()
        .filter(|entity| runtimes.get(*entity).is_none())
        .collect();
    for entity in stale {
        uploaded.remove(&entity);
        if let Ok(mut ec) = commands.get_entity(entity) {
            ec.remove::<Canvas2dImage>();
        }
    }

    for (entity, runtime) in runtimes.iter() {
        let Some(state) = runtime.with_extension_data::<SharedCanvas2dState, _>(Rc::clone) else {
            continue;
        };
        flush_js_canvas(runtime);
        let state_key = Rc::as_ptr(&state) as usize;
        let mut guard = state.borrow_mut();
        let Some(version) = guard.registry.version(1) else {
            continue;
        };
        if uploaded.get(&entity).copied() == Some((state_key, version)) {
            continue;
        }
        let rendered = with_shared_fonts(
            guard.registry.engine_mut(),
            font_cx.as_deref_mut(),
            |engine| engine.read_rgba(1),
        );
        if let Some((width, height, rgba)) = rendered {
            upload_rgba_to_image(
                &mut commands,
                &mut images,
                entity,
                existing.get(entity).ok(),
                width,
                height,
                rgba,
            );
            uploaded.insert(entity, (state_key, version));
        }
    }
}

fn parse_json<T: DeserializeOwned>(ctx: &Ctx<'_>, json: &str) -> rquickjs::Result<T> {
    serde_json::from_str(json)
        .map_err(|err| Exception::throw_type(ctx, &format!("invalid canvas JSON: {err}")))
}

fn encode_rgba(rgba: &[u8], width: u32, height: u32, mime: &str) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(Vec::new());
    let format = match mime {
        "image/jpeg" | "image/jpg" => image::ImageFormat::Jpeg,
        "image/webp" => image::ImageFormat::WebP,
        _ => image::ImageFormat::Png,
    };
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| String::from("invalid RGBA buffer dimensions"))?;
    img.write_to(&mut out, format)
        .map_err(|err| err.to_string())?;
    Ok(out.into_inner())
}

fn build_host_object<'js>(
    ctx: &Ctx<'js>,
    state: SharedCanvas2dState,
) -> rquickjs::Result<Object<'js>> {
    let host = Object::new(ctx.clone())?;

    {
        let state = Rc::clone(&state);
        host.set(
            "canvasAlloc",
            Function::new(ctx.clone(), move || -> u32 {
                state.borrow_mut().registry.create_canvas(300, 150)
            })?,
        )?;
    }

    {
        let state = Rc::clone(&state);
        host.set(
            "canvasOps",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>, json: String| -> rquickjs::Result<()> {
                    let ops: Vec<CanvasOp> = parse_json(&ctx, &json)?;
                    if !ops.is_empty() {
                        let mut guard = state.borrow_mut();
                        let engine = guard.registry.engine_mut();
                        for op in &ops {
                            engine.apply_op(op);
                        }
                        guard.registry.bump_dirty();
                    }
                    Ok(())
                },
            )?,
        )?;
    }

    {
        let state = Rc::clone(&state);
        host.set(
            "canvasPutImageData",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      canvas_id: u32,
                      dx: i32,
                      dy: i32,
                      width: u32,
                      height: u32,
                      pixels: TypedArray<'js, u8>|
                      -> rquickjs::Result<()> {
                    let expected = (width as usize)
                        .checked_mul(height as usize)
                        .and_then(|n| n.checked_mul(4))
                        .ok_or_else(|| Exception::throw_range(&ctx, "putImageData size overflow"))?;
                    #[expect(
                        unsafe_code,
                        reason = "rquickjs TypedArray::as_bytes is unsafe; JS is not re-entered while copying"
                    )]
                    // SAFETY: JS is not re-entered while `raw` is borrowed.
                    let raw = unsafe { pixels.as_bytes() }
                        .ok_or_else(|| Exception::throw_type(&ctx, "detached pixel buffer"))?;
                    if raw.len() < expected {
                        return Err(Exception::throw_range(&ctx, "putImageData buffer too short"));
                    }
                    let mut guard = state.borrow_mut();
                    let engine = guard.registry.engine_mut();
                    engine.apply_op(&CanvasOp::Target(canvas_id));
                    engine.apply_op(&CanvasOp::PutImageData {
                        dx,
                        dy,
                        width,
                        height,
                        rgba: raw[..expected].to_vec(),
                    });
                    guard.registry.bump_dirty();
                    Ok(())
                },
            )?,
        )?;
    }

    {
        let state = Rc::clone(&state);
        host.set(
            "canvasImage",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      width: u32,
                      height: u32,
                      pixels: TypedArray<'js, u8>|
                      -> rquickjs::Result<u32> {
                    let expected = (width as usize)
                        .checked_mul(height as usize)
                        .and_then(|n| n.checked_mul(4))
                        .ok_or_else(|| Exception::throw_range(&ctx, "canvasImage size overflow"))?;
                    #[expect(
                        unsafe_code,
                        reason = "rquickjs TypedArray::as_bytes is unsafe; JS is not re-entered while copying"
                    )]
                    // SAFETY: JS is not re-entered while `raw` is borrowed.
                    let raw = unsafe { pixels.as_bytes() }
                        .ok_or_else(|| Exception::throw_type(&ctx, "detached image buffer"))?;
                    if width == 0 || height == 0 || raw.len() < expected {
                        return Err(Exception::throw_type(&ctx, "invalid canvasImage dimensions"));
                    }
                    let mut guard = state.borrow_mut();
                    let id = guard.next_image_id;
                    guard.next_image_id = guard.next_image_id.wrapping_add(1).max(100_000);
                    guard
                        .registry
                        .set_image(id, width, height, raw[..expected].to_vec());
                    Ok(id)
                },
            )?,
        )?;
    }

    {
        let state = Rc::clone(&state);
        host.set(
            "canvasRemoveImage",
            Function::new(ctx.clone(), move |id: u32| {
                state.borrow_mut().registry.engine_mut().remove_image(id);
            })?,
        )?;
    }

    {
        let state = Rc::clone(&state);
        host.set(
            "canvasReadPixels",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      canvas_id: u32|
                      -> rquickjs::Result<Option<TypedArray<'js, u8>>> {
                    let Some((_, _, rgba)) = state.borrow_mut().registry.read_rgba(canvas_id)
                    else {
                        return Ok(None);
                    };
                    Ok(Some(TypedArray::new(ctx, rgba)?))
                },
            )?,
        )?;
    }

    {
        let state = Rc::clone(&state);
        host.set(
            "canvasGetImageData",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      canvas_id: u32,
                      sx: i32,
                      sy: i32,
                      sw: u32,
                      sh: u32|
                      -> rquickjs::Result<Option<TypedArray<'js, u8>>> {
                    let Some(rgba) = state
                        .borrow_mut()
                        .registry
                        .read_image_data(canvas_id, sx, sy, sw, sh)
                    else {
                        return Ok(None);
                    };
                    Ok(Some(TypedArray::new(ctx, rgba)?))
                },
            )?,
        )?;
    }

    {
        let state = Rc::clone(&state);
        host.set(
            "canvasEncodeImage",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      canvas_id: u32,
                      mime: String,
                      _quality: f32|
                      -> rquickjs::Result<Option<TypedArray<'js, u8>>> {
                    let Some((width, height, rgba)) =
                        state.borrow_mut().registry.read_rgba(canvas_id)
                    else {
                        return Ok(None);
                    };
                    if width == 0 || height == 0 {
                        return Ok(None);
                    }
                    let encoded = encode_rgba(&rgba, width, height, &mime)
                        .map_err(|err| Exception::throw_internal(&ctx, &err))?;
                    Ok(Some(TypedArray::new(ctx, encoded)?))
                },
            )?,
        )?;
    }

    {
        let state = Rc::clone(&state);
        host.set(
            "canvasMeasureText",
            Function::new(
                ctx.clone(),
                move |text: String,
                      font: String,
                      align: String,
                      baseline: String,
                      direction: String,
                      letter_spacing: f32,
                      word_spacing: f32|
                      -> String {
                    let metrics = state.borrow_mut().registry.measure_text(
                        &text,
                        &font,
                        align.parse().unwrap_or_default(),
                        baseline.parse().unwrap_or_default(),
                        direction.parse().unwrap_or_default(),
                        letter_spacing,
                        word_spacing,
                    );
                    serde_json::to_string(&metrics).unwrap_or_else(|_| String::from("{}"))
                },
            )?,
        )?;
    }

    {
        let state = Rc::clone(&state);
        host.set(
            "canvasIsPointInPath",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      canvas_id: u32,
                      x: f64,
                      y: f64,
                      rule: String,
                      path_json: Option<String>|
                      -> rquickjs::Result<bool> {
                    let path: Option<Vec<CanvasPathEl>> = match path_json {
                        Some(json) => Some(parse_json(&ctx, &json)?),
                        None => None,
                    };
                    Ok(state.borrow_mut().registry.engine_mut().is_point_in_path(
                        canvas_id,
                        x,
                        y,
                        rule.parse().unwrap_or_default(),
                        path.as_deref(),
                    ))
                },
            )?,
        )?;
    }

    {
        let state = state;
        host.set(
            "canvasIsPointInStroke",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      canvas_id: u32,
                      x: f64,
                      y: f64,
                      path_json: Option<String>|
                      -> rquickjs::Result<bool> {
                    let path: Option<Vec<CanvasPathEl>> = match path_json {
                        Some(json) => Some(parse_json(&ctx, &json)?),
                        None => None,
                    };
                    Ok(state.borrow_mut().registry.engine_mut().is_point_in_stroke(
                        canvas_id,
                        x,
                        y,
                        path.as_deref(),
                    ))
                },
            )?,
        )?;
    }

    host.set(
        "canvasParseColor",
        Function::new(ctx.clone(), |input: String| {
            parse_css_color(&input).map(|rgba| rgba.to_vec())
        })?,
    )?;

    Ok(host)
}
