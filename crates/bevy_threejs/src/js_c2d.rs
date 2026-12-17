//! `rquickjs` native HTML5 Canvas 2D bridge (`globalThis.__bevy.canvas*`) backed by `bevy_canvas2d`.

use alloc::{format, rc::Rc, string::String, vec::Vec};
use core::cell::RefCell;

use bevy_canvas2d::{BitmapRegistry, CanvasOp, CanvasPathEl, parse_css_color};
use rquickjs::{Ctx, Exception, Function, Object, Result as JsResult, TypedArray};
use serde::de::DeserializeOwned;

/// Per-runtime Canvas 2D state backed by `bevy_canvas2d::BitmapRegistry`.
pub struct Canvas2dBridge {
    pub registry: BitmapRegistry,
    next_image_id: u32,
}

impl Default for Canvas2dBridge {
    fn default() -> Self {
        Self {
            registry: BitmapRegistry::new(),
            next_image_id: 100_000,
        }
    }
}

fn parse_json<T: DeserializeOwned>(ctx: &Ctx<'_>, json: &str) -> JsResult<T> {
    serde_json::from_str(json)
        .map_err(|e| Exception::throw_type(ctx, &format!("invalid canvas JSON: {e}")))
}

fn encode_rgba(rgba: &[u8], width: u32, height: u32, mime: &str) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(Vec::new());
    let fmt = match mime {
        "image/jpeg" | "image/jpg" => image::ImageFormat::Jpeg,
        "image/webp" => image::ImageFormat::WebP,
        _ => image::ImageFormat::Png,
    };
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| "invalid RGBA buffer dimensions".to_string())?;
    img.write_to(&mut out, fmt).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// Install `globalThis.__bevy.canvas*` native bindings on `ctx`.
pub fn install<'js>(ctx: &Ctx<'js>, state: Rc<RefCell<Canvas2dBridge>>) -> JsResult<()> {
    let globals = ctx.globals();
    let bevy: Object<'js> = match globals.get::<_, Option<Object<'js>>>("__bevy")? {
        Some(obj) => obj,
        None => {
            let obj = Object::new(ctx.clone())?;
            globals.set("__bevy", obj.clone())?;
            obj
        }
    };

    // canvasAlloc() -> u32
    {
        let st = state.clone();
        bevy.set(
            "canvasAlloc",
            Function::new(ctx.clone(), move || -> u32 {
                st.borrow_mut().registry.create_canvas(300, 150)
            })?,
        )?;
    }

    // canvasOps(json)
    {
        let st = state.clone();
        bevy.set(
            "canvasOps",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, json: String| -> JsResult<()> {
                let parsed: Vec<CanvasOp> = parse_json(&ctx, &json)?;
                if !parsed.is_empty() {
                    let mut guard = st.borrow_mut();
                    let engine = guard.registry.engine_mut();
                    for op in &parsed {
                        engine.apply_op(op);
                    }
                }
                Ok(())
            })?,
        )?;
    }

    // canvasPutImageData(id, dx, dy, w, h, Uint8Array)
    {
        let st = state.clone();
        bevy.set(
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
                      -> JsResult<()> {
                    let expected = (width as usize)
                        .checked_mul(height as usize)
                        .and_then(|n| n.checked_mul(4))
                        .ok_or_else(|| Exception::throw_range(&ctx, "putImageData size overflow"))?;
                    #[expect(
                        unsafe_code,
                        reason = "rquickjs TypedArray::as_bytes is unsafe; we copy without re-entering JS"
                    )]
                    // SAFETY: We do not re-enter JS while borrowing the TypedArray bytes.
                    let raw = unsafe { pixels.as_bytes() }
                        .ok_or_else(|| Exception::throw_type(&ctx, "detached pixel buffer"))?;
                    if raw.len() < expected {
                        return Err(Exception::throw_range(&ctx, "putImageData buffer too short"));
                    }
                    let mut guard = st.borrow_mut();
                    let engine = guard.registry.engine_mut();
                    engine.apply_op(&CanvasOp::Target(canvas_id));
                    engine.apply_op(&CanvasOp::PutImageData {
                        dx,
                        dy,
                        width,
                        height,
                        rgba: raw[..expected].to_vec(),
                    });
                    Ok(())
                },
            )?,
        )?;
    }

    // canvasImage(w, h, Uint8Array) -> u32
    {
        let st = state.clone();
        bevy.set(
            "canvasImage",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      width: u32,
                      height: u32,
                      pixels: TypedArray<'js, u8>|
                      -> JsResult<u32> {
                    let expected = (width as usize)
                        .checked_mul(height as usize)
                        .and_then(|n| n.checked_mul(4))
                        .ok_or_else(|| Exception::throw_range(&ctx, "canvasImage size overflow"))?;
                    #[expect(
                        unsafe_code,
                        reason = "rquickjs TypedArray::as_bytes is unsafe; we copy without re-entering JS"
                    )]
                    // SAFETY: We do not re-enter JS while borrowing the TypedArray bytes.
                    let raw = unsafe { pixels.as_bytes() }
                        .ok_or_else(|| Exception::throw_type(&ctx, "detached image buffer"))?;
                    if width == 0 || height == 0 || raw.len() < expected {
                        return Err(Exception::throw_type(&ctx, "invalid canvasImage dimensions"));
                    }
                    let mut guard = st.borrow_mut();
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

    // canvasRemoveImage(id)
    {
        let st = state.clone();
        bevy.set(
            "canvasRemoveImage",
            Function::new(ctx.clone(), move |id: u32| {
                st.borrow_mut().registry.engine_mut().remove_image(id);
            })?,
        )?;
    }

    // canvasLayout(json) - no-op in headless/ThreeJS mode
    bevy.set(
        "canvasLayout",
        Function::new(ctx.clone(), |_json: String| {})?,
    )?;

    // canvasReadPixels(id) -> Option<Uint8Array>
    {
        let st = state.clone();
        bevy.set(
            "canvasReadPixels",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>, canvas_id: u32| -> JsResult<Option<TypedArray<'js, u8>>> {
                    let Some((_, _, rgba)) = st.borrow_mut().registry.read_rgba(canvas_id) else {
                        return Ok(None);
                    };
                    Ok(Some(TypedArray::new(ctx, rgba)?))
                },
            )?,
        )?;
    }

    // canvasGetImageData(id, sx, sy, sw, sh) -> Option<Uint8Array>
    {
        let st = state.clone();
        bevy.set(
            "canvasGetImageData",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      canvas_id: u32,
                      sx: i32,
                      sy: i32,
                      sw: u32,
                      sh: u32|
                      -> JsResult<Option<TypedArray<'js, u8>>> {
                    let Some(rgba) = st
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

    // canvasEncodeImage(id, mime, quality) -> Option<Uint8Array>
    {
        let st = state.clone();
        bevy.set(
            "canvasEncodeImage",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      canvas_id: u32,
                      mime: String,
                      _quality: f32|
                      -> JsResult<Option<TypedArray<'js, u8>>> {
                    let Some((w, h, rgba)) = st.borrow_mut().registry.read_rgba(canvas_id) else {
                        return Ok(None);
                    };
                    if w == 0 || h == 0 {
                        return Ok(None);
                    }
                    let encoded = encode_rgba(&rgba, w, h, &mime)
                        .map_err(|e| Exception::throw_internal(&ctx, &e))?;
                    Ok(Some(TypedArray::new(ctx, encoded)?))
                },
            )?,
        )?;
    }

    // canvasMeasureText(...) -> JSON string
    {
        let st = state.clone();
        bevy.set(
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
                    let metrics = st.borrow_mut().registry.measure_text(
                        &text,
                        &font,
                        align.parse().unwrap_or_default(),
                        baseline.parse().unwrap_or_default(),
                        direction.parse().unwrap_or_default(),
                        letter_spacing,
                        word_spacing,
                    );
                    serde_json::to_string(&metrics).unwrap_or_else(|_| "{}".into())
                },
            )?,
        )?;
    }

    // canvasIsPointInPath(id, x, y, rule, pathJson) -> bool
    {
        let st = state.clone();
        bevy.set(
            "canvasIsPointInPath",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      canvas_id: u32,
                      x: f64,
                      y: f64,
                      rule: String,
                      path_json: Option<String>|
                      -> JsResult<bool> {
                    let path: Option<Vec<CanvasPathEl>> = match path_json {
                        Some(j) => Some(parse_json(&ctx, &j)?),
                        None => None,
                    };
                    Ok(st.borrow_mut().registry.engine_mut().is_point_in_path(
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

    // canvasIsPointInStroke(id, x, y, pathJson) -> bool
    {
        let st = state;
        bevy.set(
            "canvasIsPointInStroke",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>,
                      canvas_id: u32,
                      x: f64,
                      y: f64,
                      path_json: Option<String>|
                      -> JsResult<bool> {
                    let path: Option<Vec<CanvasPathEl>> = match path_json {
                        Some(j) => Some(parse_json(&ctx, &j)?),
                        None => None,
                    };
                    Ok(st.borrow_mut().registry.engine_mut().is_point_in_stroke(
                        canvas_id,
                        x,
                        y,
                        path.as_deref(),
                    ))
                },
            )?,
        )?;
    }

    // canvasParseColor(css) -> Option<Vec<u8>>
    bevy.set(
        "canvasParseColor",
        Function::new(ctx.clone(), |input: String| {
            parse_css_color(&input).map(|c| c.to_vec())
        })?,
    )?;

    Ok(())
}
