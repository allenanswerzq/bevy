//! Bevy ECS & `RenderApp` plugin ([`WebGpuJsPlugin`]) rendering both
//! [`WebGpuSurface`] (`Handle<Image>`) and fullscreen [`WebGpuCamera`]
//! (`ViewTarget`) entities on Bevy's shared `wgpu 30` device.

use alloc::{string::String, vec::Vec};
use core::time::Duration;
use std::path::PathBuf;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_asset::{AssetId, Assets, RenderAssetUsages};
use bevy_camera::Camera;
use bevy_canvas2d::Canvas2dJsExtension;
use bevy_core_pipeline::{
    schedule::{Core3d, Core3dSystems},
    tonemapping::{check_tonemapping_none, tonemapping},
};
use bevy_ecs::{
    change_detection::DetectChanges,
    component::Component,
    entity::Entity,
    message::MessageReader,
    query::{Added, Changed, Or},
    resource::Resource,
    schedule::IntoScheduleConfigs,
    system::{Commands, NonSendMut, Query, Res, ResMut},
};
use bevy_image::Image;
use bevy_input::{
    keyboard::KeyboardInput,
    mouse::{MouseButtonInput, MouseWheel},
};
use bevy_js::{
    JsImportMap, JsModule, JsPointerState, JsResult, JsRuntime, JsRuntimeSettings, JsWebExtension,
};
use bevy_platform::collections::HashMap;
use bevy_render::{
    camera::ExtractedCamera,
    render_asset::RenderAssets,
    renderer::{RenderAdapter, RenderContext, RenderDevice, RenderQueue, ViewQuery},
    sync_world::RenderEntity,
    texture::GpuImage,
    view::{DebandDither, Msaa, Tonemapping, ViewTarget},
    Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems,
};
use bevy_time::Time;
use bevy_window::CursorMoved;
use tracing::error;
use wgpu::{Extent3d, TextureDimension, TextureFormat, TextureUsages};

use crate::{
    canvas::WebGpuBlitter,
    components::{WebGpuCamera, WebGpuSurface, WebGpuSurfaceImage},
    extension::WebGpuJsExtension,
};

/// Bevy plugin rendering [`WebGpuSurface`] entities into [`WebGpuSurfaceImage`]
/// (`Handle<Image>`) assets and fullscreen [`WebGpuCamera`] views into
/// `ViewTarget` on Bevy's shared `RenderDevice` and `RenderQueue`.
#[derive(Clone, Copy, Debug)]
pub struct WebGpuJsPlugin {
    settings: JsRuntimeSettings,
}

impl Default for WebGpuJsPlugin {
    fn default() -> Self {
        Self {
            settings: Self::default_runtime_settings(),
        }
    }
}

impl WebGpuJsPlugin {
    /// Default [`JsRuntimeSettings`] tuned for WebGPU scenes and shader compilers.
    #[must_use]
    pub const fn default_runtime_settings() -> JsRuntimeSettings {
        JsRuntimeSettings {
            memory_limit_bytes: 512 << 20,
            gc_threshold_bytes: 64 << 20,
            stack_limit_bytes: 8 << 20,
            start_time_limit: Duration::from_secs(15),
            step_time_limit: Duration::from_secs(2),
        }
    }

    /// Overrides the [`JsRuntimeSettings`] used for every WebGPU JS runtime.
    #[must_use]
    pub const fn with_settings(mut self, settings: JsRuntimeSettings) -> Self {
        self.settings = settings;
        self
    }
}

impl Plugin for WebGpuJsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<JsImportMap>().add_systems(
            PostUpdate,
            (
                prepare_webgpu_surface_images,
                configure_webgpu_cameras.before(check_tonemapping_none),
            ),
        );
    }

    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app.world_mut().insert_non_send(WebGpuRuntimes {
            settings: self.settings,
            entries: HashMap::default(),
        });
        render_app
            .init_resource::<ExtractedWebGpuFrame>()
            .add_systems(RenderStartup, init_webgpu_blitter)
            .add_systems(ExtractSchedule, extract_webgpu_frame)
            .add_systems(
                Render,
                render_webgpu_surfaces.in_set(RenderSystems::Prepare),
            )
            .add_systems(
                Core3d,
                render_webgpu_cameras
                    .after(Core3dSystems::MainPass)
                    .before(tonemapping),
            );
    }
}

/// Disables Bevy's tonemapping, dithering, and MSAA on [`WebGpuCamera`]
/// entities so already-tonemapped WebGPU frames are not double-tonemapped.
fn configure_webgpu_cameras(
    mut commands: Commands,
    cameras: Query<
        (
            Entity,
            Option<&Tonemapping>,
            Option<&DebandDither>,
            Option<&Msaa>,
        ),
        Or<(Added<WebGpuCamera>, Changed<WebGpuCamera>)>,
    >,
) {
    for (entity, tonemapping, dither, msaa) in &cameras {
        if tonemapping != Some(&Tonemapping::None)
            || dither != Some(&DebandDither::Disabled)
            || msaa != Some(&Msaa::Off)
        {
            commands
                .entity(entity)
                .insert((Tonemapping::None, DebandDither::Disabled, Msaa::Off));
        }
    }
}

/// Allocates or resizes the GPU-only [`Image`] backing each [`WebGpuSurface`].
fn prepare_webgpu_surface_images(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    query: Query<(Entity, &WebGpuSurface, Option<&WebGpuSurfaceImage>), Changed<WebGpuSurface>>,
) {
    for (entity, surface, existing_image) in &query {
        let size = Extent3d {
            width: surface.width.max(1),
            height: surface.height.max(1),
            depth_or_array_layers: 1,
        };
        if let Some(existing_image) = existing_image
            && let Some(mut image) = images.get_mut(&existing_image.0)
        {
            if image.texture_descriptor.size != size {
                image.resize(size);
            }
            continue;
        }
        let mut image = Image::new_uninit(
            size,
            TextureDimension::D2,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.usage = TextureUsages::RENDER_ATTACHMENT
            | TextureUsages::TEXTURE_BINDING
            | TextureUsages::COPY_SRC;
        let handle = images.add(image);
        commands.entity(entity).insert(WebGpuSurfaceImage(handle));
    }
}

fn init_webgpu_blitter(mut commands: Commands, device: Res<RenderDevice>) {
    commands.insert_resource(WebGpuBlitter::new(device.wgpu_device()));
}

#[derive(Clone)]
struct ExtractedSurface {
    entity: Entity,
    module: JsModule,
    width: u32,
    height: u32,
    assets_dir: Option<PathBuf>,
    enabled: bool,
    image_id: AssetId<Image>,
}

#[derive(Component, Clone)]
struct ExtractedWebGpuCamera {
    module: JsModule,
    assets_dir: Option<PathBuf>,
    enabled: bool,
}

#[derive(Resource, Default)]
struct ExtractedWebGpuFrame {
    import_map: JsImportMap,
    now_ms: f64,
    pointer: JsPointerState,
    input_events: Vec<(&'static str, String)>,
    surfaces: Vec<ExtractedSurface>,
    camera_render_entities: Vec<Entity>,
}

fn extract_webgpu_frame(
    mut commands: Commands,
    mut frame: ResMut<ExtractedWebGpuFrame>,
    import_map: Extract<Option<Res<JsImportMap>>>,
    time: Extract<Option<Res<Time>>>,
    surfaces: Extract<Query<(Entity, &WebGpuSurface, &WebGpuSurfaceImage)>>,
    cameras: Extract<Query<(RenderEntity, &Camera, Option<&WebGpuCamera>)>>,
    mut cursor_events: Extract<Option<MessageReader<CursorMoved>>>,
    mut mouse_events: Extract<Option<MessageReader<MouseButtonInput>>>,
    mut wheel_events: Extract<Option<MessageReader<MouseWheel>>>,
    mut key_events: Extract<Option<MessageReader<KeyboardInput>>>,
) {
    if let Some(map) = import_map.as_ref()
        && map.is_changed()
    {
        frame.import_map = (**map).clone();
    }
    frame.now_ms = time
        .as_ref()
        .map_or(0.0, |clock| clock.elapsed_secs_f64() * 1000.0);

    frame.surfaces.clear();
    for (entity, surface, image) in &surfaces {
        frame.surfaces.push(ExtractedSurface {
            entity,
            module: surface.module.clone(),
            width: surface.width.max(1),
            height: surface.height.max(1),
            assets_dir: surface.assets_dir.clone(),
            enabled: surface.enabled,
            image_id: image.0.id(),
        });
    }

    frame.camera_render_entities.clear();
    for (render_entity, camera, webgpu_camera) in &cameras {
        let Ok(mut entity_commands) = commands.get_entity(render_entity) else {
            continue;
        };
        if let Some(webgpu_camera) = webgpu_camera
            && camera.is_active
        {
            frame.camera_render_entities.push(render_entity);
            entity_commands.insert(ExtractedWebGpuCamera {
                module: webgpu_camera.module.clone(),
                assets_dir: webgpu_camera.assets_dir.clone(),
                enabled: webgpu_camera.enabled,
            });
        } else {
            entity_commands.remove::<ExtractedWebGpuCamera>();
        }
    }

    let ExtractedWebGpuFrame {
        pointer,
        input_events,
        ..
    } = &mut *frame;
    input_events.clear();
    if let Some(ref mut reader) = *cursor_events {
        input_events.extend(reader.read().map(|ev| pointer.on_cursor_moved(ev)));
    }
    if let Some(ref mut reader) = *mouse_events {
        input_events.extend(reader.read().map(|ev| pointer.on_mouse_button(ev)));
    }
    if let Some(ref mut reader) = *wheel_events {
        input_events.extend(reader.read().map(|ev| pointer.on_mouse_wheel(ev)));
    }
    if let Some(ref mut reader) = *key_events {
        input_events.extend(reader.read().map(JsPointerState::on_keyboard));
    }
}

enum RuntimeSlot {
    Ready(JsRuntime),
    Failed,
}

struct LoadedWebGpuRuntime {
    module: JsModule,
    assets_dir: Option<PathBuf>,
    slot: RuntimeSlot,
}

impl Drop for LoadedWebGpuRuntime {
    fn drop(&mut self) {
        if let RuntimeSlot::Ready(runtime) = &self.slot
            && let Err(err) = runtime.call_export::<_, ()>("unload", ())
        {
            error!(
                target: "bevy_webgpu_js",
                module = %runtime.name(),
                error = %err,
                "unload failed"
            );
        }
    }
}

struct WebGpuRuntimes {
    settings: JsRuntimeSettings,
    entries: HashMap<Entity, LoadedWebGpuRuntime>,
}

impl WebGpuRuntimes {
    fn ensure_loaded(
        &mut self,
        entity: Entity,
        module: &JsModule,
        assets_dir: &Option<PathBuf>,
        width: u32,
        height: u32,
        import_map: &JsImportMap,
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<&JsRuntime> {
        let needs_load = self
            .entries
            .get(&entity)
            .is_none_or(|entry| entry.module != *module || entry.assets_dir != *assets_dir);
        if needs_load {
            self.entries.remove(&entity);
            let slot = match create_webgpu_runtime(
                module,
                assets_dir,
                width,
                height,
                self.settings,
                import_map.clone(),
                adapter.clone(),
                device.clone(),
                queue.clone(),
            ) {
                Ok(runtime) => RuntimeSlot::Ready(runtime),
                Err(err) => {
                    error!(target: "bevy_webgpu_js", module = %module.name, error = %err, "module load failed");
                    RuntimeSlot::Failed
                }
            };
            self.entries.insert(
                entity,
                LoadedWebGpuRuntime {
                    module: module.clone(),
                    assets_dir: assets_dir.clone(),
                    slot,
                },
            );
        }
        match &self.entries.get(&entity)?.slot {
            RuntimeSlot::Ready(runtime) => Some(runtime),
            RuntimeSlot::Failed => None,
        }
    }

    fn mark_failed(&mut self, entity: Entity) {
        if let Some(entry) = self.entries.get_mut(&entity) {
            entry.slot = RuntimeSlot::Failed;
        }
    }
}

fn render_webgpu_surfaces(
    frame: Res<ExtractedWebGpuFrame>,
    mut runtimes: NonSendMut<WebGpuRuntimes>,
    mut blitter: ResMut<WebGpuBlitter>,
    gpu_images: Res<RenderAssets<GpuImage>>,
    adapter: Res<RenderAdapter>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    // Drop runtimes for entities that are no longer active surfaces or cameras.
    runtimes.entries.retain(|entity, _| {
        frame.surfaces.iter().any(|s| s.entity == *entity)
            || frame.camera_render_entities.contains(entity)
    });

    let wgpu_adapter = &**adapter;
    let wgpu_device = device.wgpu_device();
    let wgpu_queue = &**queue;

    for surface in &frame.surfaces {
        if !surface.enabled {
            continue;
        }
        let Some(target_image) = gpu_images.get(surface.image_id) else {
            continue;
        };
        let Some(runtime) = runtimes.ensure_loaded(
            surface.entity,
            &surface.module,
            &surface.assets_dir,
            surface.width,
            surface.height,
            &frame.import_map,
            wgpu_adapter,
            wgpu_device,
            wgpu_queue,
        ) else {
            continue;
        };

        WebGpuJsExtension::begin_frame(runtime, surface.width, surface.height);
        if let Err(err) =
            JsWebExtension::tick(runtime, surface.width, surface.height, 1.0, frame.now_ms)
        {
            error!(target: "bevy_webgpu_js", module = %surface.module.name, error = %err, "surface tick failed");
            runtimes.mark_failed(surface.entity);
            continue;
        }

        let mut encoder = wgpu_device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bevy_webgpu_js_surface_blit"),
        });
        let blitted =
            WebGpuJsExtension::with_canvas_texture(runtime, |src_tex, src_format, opaque| {
                blitter.blit(
                    wgpu_device,
                    &mut encoder,
                    src_tex,
                    src_format,
                    &target_image.texture_view,
                    target_image.texture_descriptor.format,
                    opaque,
                );
            })
            .is_some();
        if blitted {
            wgpu_queue.submit(core::iter::once(encoder.finish()));
        }
    }
}

fn render_webgpu_cameras(
    view: ViewQuery<(
        Entity,
        &ExtractedWebGpuCamera,
        &ExtractedCamera,
        &ViewTarget,
    )>,
    frame: Res<ExtractedWebGpuFrame>,
    mut runtimes: NonSendMut<WebGpuRuntimes>,
    mut blitter: ResMut<WebGpuBlitter>,
    adapter: Res<RenderAdapter>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut ctx: RenderContext,
) {
    let (render_entity, camera, extracted_camera, view_target) = view.into_inner();
    if !camera.enabled {
        return;
    }
    let Some(viewport) = extracted_camera.physical_viewport_size else {
        return;
    };
    if viewport.x == 0 || viewport.y == 0 {
        return;
    }
    let (width, height) = (viewport.x, viewport.y);
    let wgpu_device = device.wgpu_device();

    let Some(runtime) = runtimes.ensure_loaded(
        render_entity,
        &camera.module,
        &camera.assets_dir,
        width,
        height,
        &frame.import_map,
        &adapter,
        wgpu_device,
        &queue,
    ) else {
        return;
    };

    for (kind, payload) in &frame.input_events {
        let _ = JsWebExtension::dispatch_event(runtime, kind, payload);
    }

    WebGpuJsExtension::begin_frame(runtime, width, height);
    if let Err(err) = JsWebExtension::tick(runtime, width, height, 1.0, frame.now_ms) {
        error!(target: "bevy_webgpu_js", module = %camera.module.name, error = %err, "camera tick failed");
        runtimes.mark_failed(render_entity);
        return;
    }

    let dst_view = view_target.main_texture_view();
    let dst_format = view_target.main_texture_format();
    WebGpuJsExtension::with_canvas_texture(runtime, |src_tex, src_format, opaque| {
        blitter.blit(
            wgpu_device,
            ctx.command_encoder(),
            src_tex,
            src_format,
            dst_view,
            dst_format,
            opaque,
        );
    });
}

fn create_webgpu_runtime(
    module: &JsModule,
    assets_dir: &Option<PathBuf>,
    width: u32,
    height: u32,
    settings: JsRuntimeSettings,
    import_map: JsImportMap,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
) -> JsResult<JsRuntime> {
    let runtime = JsRuntime::with_import_map(&module.name, settings, import_map)?;
    let mut web = JsWebExtension::new();
    if let Some(dir) = assets_dir {
        web = web.with_assets_dir(dir);
    }
    runtime.install_extension(&web)?;
    runtime.install_extension(&Canvas2dJsExtension)?;
    runtime.install_extension(&WebGpuJsExtension::new(
        adapter, device, queue, width, height,
    ))?;
    runtime.load_module(module)?;
    Ok(runtime)
}
