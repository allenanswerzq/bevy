//! Minimal Web-platform globals ([`JsWebExtension`]) and Bevy frame/input
//! bridge ([`JsWebPlugin`]).
//!
//! Installs standard browser APIs (`EventTarget`, timers, `requestAnimationFrame`,
//! `TextEncoder`/`TextDecoder`, `Blob`, `URL`, sandboxed `fetch`, `Image`,
//! `createImageBitmap` backed by `bevy_image`, `window`, `document`, and a
//! pluggable `HTMLCanvasElement`) without leaking internal host functions onto
//! `globalThis`.

use alloc::{format, string::String, vec::Vec};
use std::{fs, path::PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::{
    entity::Entity,
    message::MessageReader,
    query::With,
    schedule::IntoScheduleConfigs,
    system::{Local, Query, SystemState},
    world::World,
};
use bevy_image::{CompressedImageFormats, Image, ImageFormat, ImageSampler, ImageType};
use bevy_input::{
    keyboard::KeyboardInput,
    mouse::{MouseButton, MouseButtonInput, MouseScrollUnit, MouseWheel},
    ButtonState,
};
use bevy_time::Time;
use bevy_window::{CursorMoved, PrimaryWindow, Window};
use rquickjs::{Ctx, Exception, Function, Object, Persistent, TypedArray};
use serde_json::json;
use wgpu_types::TextureFormat;

use crate::{
    import_map::join_within_root,
    plugin::{JsAppExt, JsRuntimes, JsSystems},
    runtime::{JsExtension, JsExtensionData, JsResult, JsRuntime},
};

const WEB_PLATFORM_JS: &str = include_str!("js/web_platform.js");

/// Private JS callbacks retained in [`JsExtensionData`] for driving the Web
/// event loop and input dispatch without exposing internal hooks on `globalThis`.
struct JsWebHooks {
    tick: Persistent<Function<'static>>,
    has_timers: Persistent<Function<'static>>,
    dispatch_event: Persistent<Function<'static>>,
}

/// [`JsExtension`] installing minimal Web-platform globals into a [`JsRuntime`].
///
/// Local `fetch()` requests are disabled unless [`Self::with_assets_dir`] grants
/// a sandboxed read-only root directory (`blob:` and `data:` URLs always work).
#[derive(Clone, Debug, Default)]
pub struct JsWebExtension {
    assets_dir: Option<PathBuf>,
}

impl JsWebExtension {
    /// Creates a [`JsWebExtension`] with no host asset directory mounted.
    #[must_use]
    pub const fn new() -> Self {
        Self { assets_dir: None }
    }

    /// Grants sandboxed read-only access to `dir` for relative `fetch()` calls.
    #[must_use]
    pub fn with_assets_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.assets_dir = Some(dir.into());
        self
    }

    /// Advances viewport size, due timers, and `requestAnimationFrame` callbacks
    /// on a [`JsRuntime`] that has [`JsWebExtension`] installed.
    pub fn tick(
        runtime: &JsRuntime,
        width: u32,
        height: u32,
        scale_factor: f32,
        now_ms: f64,
    ) -> JsResult<()> {
        let Some(tick_fn) =
            runtime.with_extension_data::<JsWebHooks, _>(|hooks| hooks.tick.clone())
        else {
            return Ok(());
        };
        runtime.with_ctx(runtime.settings().step_time_limit, |ctx| {
            tick_fn
                .restore(ctx)?
                .call::<_, ()>((width, height, f64::from(scale_factor), now_ms))
        })
    }

    /// Returns `true` while a timer or `requestAnimationFrame` callback has yet to run in a
    /// [`JsRuntime`].
    pub fn has_timers(runtime: &JsRuntime) -> JsResult<bool> {
        let Some(has_timers_fn) =
            runtime.with_extension_data::<JsWebHooks, _>(|hooks| hooks.has_timers.clone())
        else {
            return Ok(false);
        };
        runtime.with_ctx(runtime.settings().step_time_limit, |ctx| {
            has_timers_fn.restore(ctx)?.call(())
        })
    }

    /// Dispatches a DOM input event (`pointerdown`, `pointermove`, `pointerup`,
    /// `wheel`, `keydown`, `keyup`) into a [`JsRuntime`] with [`JsWebExtension`].
    pub fn dispatch_event(
        runtime: &JsRuntime,
        event_type: &str,
        payload_json: &str,
    ) -> JsResult<()> {
        let Some(dispatch_fn) =
            runtime.with_extension_data::<JsWebHooks, _>(|hooks| hooks.dispatch_event.clone())
        else {
            return Ok(());
        };
        runtime.with_ctx(runtime.settings().step_time_limit, |ctx| {
            dispatch_fn
                .restore(ctx)?
                .call::<_, ()>((event_type, payload_json))
        })
    }

    /// Decodes encoded image bytes (`PNG`, `JPEG`, `WebP`, `GIF`, `BMP`) into
    /// straight `RGBA8` pixels using `bevy_image`.
    pub fn decode_image_rgba8(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
        let format = detect_image_format(bytes)
            .ok_or_else(|| String::from("unsupported or unrecognized image format"))?;
        let image = Image::from_buffer(
            bytes,
            ImageType::Format(format),
            CompressedImageFormats::NONE,
            true,
            ImageSampler::Default,
            Default::default(),
        )
        .map_err(|err| format!("image decode failed: {err}"))?;
        let width = image.width();
        let height = image.height();
        let rgba = if matches!(
            image.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm
        ) {
            image
                .data
                .ok_or_else(|| String::from("decoded image has no pixel buffer"))?
        } else {
            image
                .convert(TextureFormat::Rgba8UnormSrgb)
                .and_then(|converted| converted.data)
                .ok_or_else(|| String::from("failed to convert image to RGBA8"))?
        };
        Ok((width, height, rgba))
    }
}

impl JsExtension for JsWebExtension {
    fn name(&self) -> &str {
        "bevy_js::web"
    }

    fn install<'js>(&self, ctx: &Ctx<'js>, data: &mut JsExtensionData) -> rquickjs::Result<()> {
        let canonical_root = self
            .assets_dir
            .as_ref()
            .map(|dir| fs::canonicalize(dir).unwrap_or_else(|_| dir.clone()));

        let read_asset = Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>,
                  relative: String|
                  -> rquickjs::Result<Option<TypedArray<'js, u8>>> {
                let Some(ref root) = canonical_root else {
                    return Ok(None);
                };
                let Some(joined) = join_within_root(root, &relative) else {
                    return Ok(None);
                };
                let Ok(canonical) = fs::canonicalize(&joined) else {
                    return Ok(None);
                };
                if !canonical.starts_with(root) || !canonical.is_file() {
                    return Ok(None);
                }
                match fs::read(&canonical) {
                    Ok(bytes) => Ok(Some(TypedArray::new(ctx, bytes)?)),
                    Err(_) => Ok(None),
                }
            },
        )?;

        let decode_image = Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, bytes: TypedArray<'js, u8>| -> rquickjs::Result<Object<'js>> {
                #[expect(
                    unsafe_code,
                    reason = "rquickjs TypedArray::as_bytes is unsafe; JS is not re-entered while decoding"
                )]
                // SAFETY: JS is not re-entered while `slice` is borrowed.
                let slice = unsafe { bytes.as_bytes() }
                    .ok_or_else(|| Exception::throw_message(&ctx, "detached image buffer"))?;
                let (width, height, rgba) = Self::decode_image_rgba8(slice)
                    .map_err(|err| Exception::throw_message(&ctx, &err))?;
                let out = Object::new(ctx.clone())?;
                out.set("width", width)?;
                out.set("height", height)?;
                out.set("data", TypedArray::new(ctx, rgba)?)?;
                Ok(out)
            },
        )?;

        let init: Function<'js> = ctx.eval(WEB_PLATFORM_JS)?;
        let hooks: Object<'js> = init.call((read_asset, decode_image))?;
        let tick: Function<'js> = hooks.get("tick")?;
        let has_timers: Function<'js> = hooks.get("hasTimers")?;
        let dispatch_event: Function<'js> = hooks.get("dispatchEvent")?;

        data.insert(JsWebHooks {
            tick: Persistent::save(ctx, tick),
            has_timers: Persistent::save(ctx, has_timers),
            dispatch_event: Persistent::save(ctx, dispatch_event),
        });
        Ok(())
    }
}

fn detect_image_format(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageFormat::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::WebP)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(ImageFormat::Gif)
    } else if bytes.starts_with(b"BM") {
        Some(ImageFormat::Bmp)
    } else {
        None
    }
}

/// Bevy plugin registering [`JsWebExtension`] and driving Web timers,
/// `requestAnimationFrame`, resize, and pointer/wheel/keyboard input each frame.
#[derive(Clone, Debug, Default)]
pub struct JsWebPlugin {
    assets_dir: Option<PathBuf>,
}

impl JsWebPlugin {
    /// Creates a [`JsWebPlugin`] with no host asset directory mounted.
    #[must_use]
    pub const fn new() -> Self {
        Self { assets_dir: None }
    }

    /// Grants sandboxed read-only access to `dir` for relative `fetch()` calls.
    #[must_use]
    pub fn with_assets_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.assets_dir = Some(dir.into());
        self
    }
}

impl Plugin for JsWebPlugin {
    fn build(&self, app: &mut App) {
        let mut ext = JsWebExtension::new();
        if let Some(ref dir) = self.assets_dir {
            ext = ext.with_assets_dir(dir);
        }
        app.add_js_extension(ext);
        app.add_systems(Update, step_web_runtimes.after(JsSystems));
    }
}

/// Tracks pointer position and button state to translate Bevy input messages
/// into Web `PointerEvent` / `WheelEvent` / `KeyboardEvent` JSON payloads.
#[derive(Clone, Debug, Default)]
pub struct JsPointerState {
    last_position: (f32, f32),
    buttons_mask: u32,
}

impl JsPointerState {
    /// Converts a Bevy [`CursorMoved`] message into a `"pointermove"` event payload.
    pub fn on_cursor_moved(&mut self, event: &CursorMoved) -> (&'static str, String) {
        let (x, y) = (event.position.x, event.position.y);
        let (dx, dy) = (x - self.last_position.0, y - self.last_position.1);
        self.last_position = (x, y);
        (
            "pointermove",
            json!({
                "clientX": x, "clientY": y, "movementX": dx, "movementY": dy,
                "buttons": self.buttons_mask, "pointerId": 1, "pointerType": "mouse",
            })
            .to_string(),
        )
    }

    /// Converts a Bevy [`MouseButtonInput`] message into a `"pointerdown"` or `"pointerup"` payload.
    pub fn on_mouse_button(&mut self, event: &MouseButtonInput) -> (&'static str, String) {
        let (button, mask) = match event.button {
            MouseButton::Middle => (1u32, 4u32),
            MouseButton::Right => (2, 2),
            _ => (0, 1),
        };
        let kind = match event.state {
            ButtonState::Pressed => {
                self.buttons_mask |= mask;
                "pointerdown"
            }
            ButtonState::Released => {
                self.buttons_mask &= !mask;
                "pointerup"
            }
        };
        let (x, y) = self.last_position;
        (
            kind,
            json!({
                "clientX": x, "clientY": y, "button": button,
                "buttons": self.buttons_mask, "pointerId": 1, "pointerType": "mouse",
            })
            .to_string(),
        )
    }

    /// Converts a Bevy [`MouseWheel`] message into a `"wheel"` event payload.
    pub fn on_mouse_wheel(&self, event: &MouseWheel) -> (&'static str, String) {
        let scale = match event.unit {
            MouseScrollUnit::Line => 40.0,
            MouseScrollUnit::Pixel => 1.0,
        };
        let (x, y) = self.last_position;
        (
            "wheel",
            json!({
                "clientX": x, "clientY": y,
                "deltaX": -event.x * scale, "deltaY": -event.y * scale, "deltaMode": 0,
            })
            .to_string(),
        )
    }

    /// Converts a Bevy [`KeyboardInput`] message into a `"keydown"` or `"keyup"` event payload.
    #[must_use]
    pub fn on_keyboard(event: &KeyboardInput) -> (&'static str, String) {
        let kind = if event.state == ButtonState::Pressed {
            "keydown"
        } else {
            "keyup"
        };
        let code = format!("{:?}", event.key_code);
        let key = event.text.as_deref().unwrap_or(&code);
        (
            kind,
            json!({ "key": key, "code": code, "repeat": event.repeat }).to_string(),
        )
    }
}

type WebStepState<'w, 's> = (
    Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    Local<'s, JsPointerState>,
    Option<MessageReader<'w, 's, CursorMoved>>,
    Option<MessageReader<'w, 's, MouseButtonInput>>,
    Option<MessageReader<'w, 's, MouseWheel>>,
    Option<MessageReader<'w, 's, KeyboardInput>>,
);

fn step_web_runtimes(world: &mut World, state: &mut SystemState<WebStepState<'_, '_>>) {
    let now_ms = world
        .get_resource::<Time>()
        .map_or(0.0, |clock| clock.elapsed_secs_f64() * 1000.0);
    let (events, width, height, scale) = {
        let Ok((windows, mut pointer, cursor_events, mouse_events, wheel_events, key_events)) =
            state.get_mut(world)
        else {
            return;
        };
        let events = collect_web_events(
            &mut pointer,
            cursor_events,
            mouse_events,
            wheel_events,
            key_events,
        );
        let (width, height, scale) = windows
            .single()
            .map(|window| {
                (
                    window.physical_width().max(1),
                    window.physical_height().max(1),
                    window.scale_factor(),
                )
            })
            .unwrap_or((800, 600, 1.0));
        (events, width, height, scale)
    };

    JsRuntimes::scope(world, |world, runtimes| {
        let entities: Vec<Entity> = runtimes.iter().map(|(entity, _)| entity).collect();
        for entity in entities {
            if runtimes.get(entity).is_none() {
                continue;
            }
            let failure = runtimes.run_in_world(world, entity, || {
                let Some(runtime) = runtimes.get(entity) else {
                    return None;
                };
                for (kind, payload) in &events {
                    if let Err(err) = JsWebExtension::dispatch_event(runtime, kind, payload) {
                        return Some(err);
                    }
                }
                JsWebExtension::tick(runtime, width, height, scale, now_ms).err()
            });
            if let Some(err) = failure {
                runtimes.fail_in_world(world, entity, err);
            }
        }
    });
}

fn collect_web_events(
    pointer: &mut JsPointerState,
    cursor_events: Option<MessageReader<CursorMoved>>,
    mouse_events: Option<MessageReader<MouseButtonInput>>,
    wheel_events: Option<MessageReader<MouseWheel>>,
    key_events: Option<MessageReader<KeyboardInput>>,
) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(mut reader) = cursor_events {
        out.extend(reader.read().map(|ev| pointer.on_cursor_moved(ev)));
    }
    if let Some(mut reader) = mouse_events {
        out.extend(reader.read().map(|ev| pointer.on_mouse_button(ev)));
    }
    if let Some(mut reader) = wheel_events {
        out.extend(reader.read().map(|ev| pointer.on_mouse_wheel(ev)));
    }
    if let Some(mut reader) = key_events {
        out.extend(reader.read().map(JsPointerState::on_keyboard));
    }
    out
}
