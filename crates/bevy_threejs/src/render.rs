//! Render-world extraction (cameras, modules, and Bevy pointer/wheel/keyboard input)
//! and `Core3d` execution/blitting for `bevy_threejs`.

use alloc::{format, string::String, vec::Vec};
use std::path::PathBuf;

use bevy_ecs::{
    component::Component,
    entity::Entity,
    message::MessageReader,
    query::With,
    resource::Resource,
    system::{Commands, NonSendMut, Query, Res, ResMut},
};
use bevy_input::{
    ButtonState,
    keyboard::KeyboardInput,
    mouse::{MouseButton, MouseButtonInput, MouseScrollUnit, MouseWheel},
};
use bevy_platform::collections::HashMap;
#[cfg(feature = "threert")]
use bevy_render::renderer::RenderInstance;
use bevy_render::{
    Extract,
    camera::ExtractedCamera,
    renderer::{RenderAdapter, RenderContext, RenderDevice, RenderQueue, ViewQuery},
    view::ViewTarget,
};
use bevy_window::CursorMoved;
use serde_json::json;
use tracing::error;

use crate::{
    canvas::CanvasBlitter,
    components::{ThreeJsCamera, ThreeJsModules},
    runtime::{ModuleRegistry, ThreeJsRuntime},
};

/// Render-world copy of [`ThreeJsCamera`].
#[derive(Component, Clone)]
pub(crate) struct ExtractedThreeJsCamera {
    pub script: String,
    pub three_build_dir: Option<PathBuf>,
    pub enabled: bool,
    pub revision: u64,
}

/// Render-world copy of [`ThreeJsModules`].
#[derive(Resource, Clone, Default)]
pub(crate) struct ExtractedThreeJsModules {
    pub registry: ModuleRegistry,
}

/// Queued DOM events extracted from Bevy input each frame (for `OrbitControls`, etc.).
#[derive(Resource, Default)]
pub(crate) struct ExtractedThreeJsInput {
    pub events: Vec<(&'static str, String)>,
    pub last_cursor: (f32, f32),
    pub buttons_mask: u32,
}

/// Cached fullscreen blit pipeline in the render world.
#[derive(Resource)]
pub(crate) struct ThreeJsBlitPipeline {
    pub blitter: CanvasBlitter,
}

pub(crate) fn init_threejs_blit_pipeline(mut commands: Commands, render_device: Res<RenderDevice>) {
    commands.insert_resource(ThreeJsBlitPipeline {
        blitter: CanvasBlitter::new(render_device.wgpu_device()),
    });
}

/// Per-camera `ThreeJsRuntime` table (stored as `NonSend` because QuickJS is single-threaded).
#[derive(Default)]
pub(crate) struct ThreeJsRenderStates {
    entries: HashMap<Entity, CameraRuntimeEntry>,
}

struct CameraRuntimeEntry {
    revision: u64,
    runtime: ThreeJsRuntime,
}

fn mouse_button_code(b: MouseButton) -> (u32, u32) {
    match b {
        MouseButton::Left => (0, 1),
        MouseButton::Middle => (1, 4),
        MouseButton::Right => (2, 2),
        _ => (0, 1),
    }
}

pub(crate) fn extract_threejs_cameras(
    mut commands: Commands,
    mut input_res: ResMut<ExtractedThreeJsInput>,
    modules: Extract<Option<Res<ThreeJsModules>>>,
    cameras: Extract<Query<(Entity, &ThreeJsCamera)>>,
    mut cursor_ev: Extract<MessageReader<CursorMoved>>,
    mut mouse_btn_ev: Extract<MessageReader<MouseButtonInput>>,
    mut wheel_ev: Extract<MessageReader<MouseWheel>>,
    mut key_ev: Extract<MessageReader<KeyboardInput>>,
) {
    if let Some(mods) = modules.as_ref() {
        commands.insert_resource(ExtractedThreeJsModules {
            registry: mods.registry.clone(),
        });
    }
    for (entity, cam) in &cameras {
        commands.entity(entity).insert(ExtractedThreeJsCamera {
            script: cam.script.clone(),
            three_build_dir: cam.three_build_dir.clone(),
            enabled: cam.enabled,
            revision: cam.revision,
        });
    }

    input_res.events.clear();
    for ev in cursor_ev.read() {
        let (px, py) = (ev.position.x, ev.position.y);
        let dx = px - input_res.last_cursor.0;
        let dy = py - input_res.last_cursor.1;
        input_res.last_cursor = (px, py);
        let payload = json!({
            "clientX": px,
            "clientY": py,
            "movementX": dx,
            "movementY": dy,
            "buttons": input_res.buttons_mask,
            "pointerId": 1,
            "pointerType": "mouse",
        })
        .to_string();
        input_res.events.push(("pointermove", payload));
    }
    for ev in mouse_btn_ev.read() {
        let (btn, mask) = mouse_button_code(ev.button);
        let kind = match ev.state {
            ButtonState::Pressed => {
                input_res.buttons_mask |= mask;
                "pointerdown"
            }
            ButtonState::Released => {
                input_res.buttons_mask &= !mask;
                "pointerup"
            }
        };
        let payload = json!({
            "clientX": input_res.last_cursor.0,
            "clientY": input_res.last_cursor.1,
            "button": btn,
            "buttons": input_res.buttons_mask,
            "pointerId": 1,
            "pointerType": "mouse",
        })
        .to_string();
        input_res.events.push((kind, payload));
    }
    for ev in wheel_ev.read() {
        let scale = match ev.unit {
            MouseScrollUnit::Line => 40.0,
            MouseScrollUnit::Pixel => 1.0,
        };
        let payload = json!({
            "clientX": input_res.last_cursor.0,
            "clientY": input_res.last_cursor.1,
            "deltaX": -ev.x * scale,
            "deltaY": -ev.y * scale,
            "deltaMode": 0,
        })
        .to_string();
        input_res.events.push(("wheel", payload));
    }
    for ev in key_ev.read() {
        let kind = match ev.state {
            ButtonState::Pressed => "keydown",
            ButtonState::Released => "keyup",
        };
        let payload = json!({
            "code": format!("{:?}", ev.key_code),
            "key": format!("{:?}", ev.logical_key),
            "repeat": ev.repeat,
        })
        .to_string();
        input_res.events.push((kind, payload));
    }
}

pub(crate) fn cleanup_threejs_render_states(
    mut states: NonSendMut<ThreeJsRenderStates>,
    cameras: Query<Entity, With<ExtractedThreeJsCamera>>,
) {
    states.entries.retain(|entity, _| cameras.contains(*entity));
}

pub(crate) fn threejs_render(
    view: ViewQuery<(&ExtractedCamera, &ViewTarget, &ExtractedThreeJsCamera)>,
    mut ctx: RenderContext,
    #[cfg(feature = "threert")] render_instance: Res<RenderInstance>,
    render_adapter: Res<RenderAdapter>,
    render_device: Res<RenderDevice>,
    render_queue: Res<RenderQueue>,
    modules: Option<Res<ExtractedThreeJsModules>>,
    input: Res<ExtractedThreeJsInput>,
    mut blitter: ResMut<ThreeJsBlitPipeline>,
    mut states: NonSendMut<ThreeJsRenderStates>,
) {
    let entity = view.entity();
    let (camera, target, tjs_cam) = view.into_inner();
    if !tjs_cam.enabled {
        return;
    }
    let Some(size) = camera.physical_target_size else {
        return;
    };
    let width = size.x.max(1);
    let height = size.y.max(1);

    let needs_init = match states.entries.get(&entity) {
        Some(entry) => entry.revision != tjs_cam.revision,
        None => true,
    };

    if needs_init {
        let mut reg = modules
            .as_ref()
            .map(|m| m.registry.clone())
            .unwrap_or_default();
        if let Some(ref dir) = tjs_cam.three_build_dir {
            reg.three_build_dir = Some(dir.clone());
        }
        let adapter: wgpu::Adapter = (**render_adapter).clone();
        let device: wgpu::Device = render_device.wgpu_device().clone();
        let queue: wgpu::Queue = (**render_queue).clone();

        #[cfg(feature = "threert")]
        let rt_res = ThreeJsRuntime::new_with_threert(
            (**render_instance).clone(),
            adapter,
            device,
            queue,
            width,
            height,
            reg,
        );
        #[cfg(not(feature = "threert"))]
        let rt_res = ThreeJsRuntime::new(adapter, device, queue, width, height, reg);

        match rt_res {
            Ok(mut rt) => {
                if let Err(e) = rt.load_module("scene.js", &tjs_cam.script) {
                    error!("bevy_threejs failed to load script: {e}");
                    return;
                }
                states.entries.insert(
                    entity,
                    CameraRuntimeEntry {
                        revision: tjs_cam.revision,
                        runtime: rt,
                    },
                );
            }
            Err(e) => {
                error!("bevy_threejs failed to initialize runtime: {e}");
                return;
            }
        }
    }

    let Some(entry) = states.entries.get_mut(&entity) else {
        return;
    };

    for (ev_type, payload) in &input.events {
        if let Err(e) = entry.runtime.dispatch_event(ev_type, payload) {
            error!("bevy_threejs input dispatch error: {e}");
        }
    }

    if let Err(e) = entry.runtime.step(width, height, 1.0) {
        error!("bevy_threejs frame error: {e}");
        return;
    }

    let dst_view = target.main_texture_view();
    let dst_format = target.main_texture_format();
    let device = render_device.wgpu_device();
    let encoder = ctx.command_encoder();

    entry.runtime.with_canvas_texture(|src, src_format, opaque| {
        blitter.blitter.blit(
            device,
            encoder,
            src,
            src_format,
            dst_view,
            dst_format,
            opaque,
        );
    });
}
