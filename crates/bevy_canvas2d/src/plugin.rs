//! Bevy ECS plugin ([`Canvas2dPlugin`]) rasterizing [`Canvas2d`] components
//! into Bevy [`Image`] assets ([`Canvas2dImage`]) while sharing
//! [`bevy_text::FontCx`] when available.

use alloc::vec::Vec;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_asset::{Assets, Handle};
use bevy_ecs::{
    component::Component,
    entity::Entity,
    lifecycle::RemovedComponents,
    query::Changed,
    system::{Commands, NonSendMut, Query, ResMut},
};
use bevy_image::Image;
use bevy_platform::collections::HashMap;
use bevy_text::FontCx;
use wgpu_types::{Extent3d, TextureDimension, TextureFormat};

use crate::{engine::CanvasEngine, ops::CanvasOp, registry::Canvas2dRegistry};

/// Attach to any Bevy entity to rasterize HTML5 Canvas 2D [`CanvasOp`]s into a
/// Bevy [`Image`] asset ([`Canvas2dImage`]).
#[derive(Component, Clone, Debug)]
pub struct Canvas2d {
    /// Canvas width in pixels.
    pub width: u32,
    /// Canvas height in pixels.
    pub height: u32,
    /// Ordered HTML5 Canvas 2D drawing commands to execute.
    pub ops: Vec<CanvasOp>,
}

impl Canvas2d {
    /// Creates a new [`Canvas2d`] component with dimensions and drawing ops.
    #[must_use]
    pub fn new(width: u32, height: u32, ops: Vec<CanvasOp>) -> Self {
        Self { width, height, ops }
    }
}

/// Handle to the Bevy [`Image`] maintained by [`Canvas2dPlugin`].
///
/// Drop into `bevy_ui::ImageNode`, `bevy_sprite::Sprite`, or `StandardMaterial`.
#[derive(Component, Clone, Debug)]
pub struct Canvas2dImage(pub Handle<Image>);

#[derive(Default)]
struct Canvas2dWorldState {
    registry: Canvas2dRegistry,
    entity_to_id: HashMap<Entity, u32>,
}

/// Bevy plugin rasterizing [`Canvas2d`] components into [`Canvas2dImage`] assets.
#[derive(Clone, Copy, Debug, Default)]
pub struct Canvas2dPlugin;

impl Plugin for Canvas2dPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut().init_non_send::<Canvas2dWorldState>();
        app.add_systems(PostUpdate, sync_canvas2d_images);
        crate::js::register_js_canvas2d(app);
    }
}

/// Temporarily swaps Bevy's [`FontCx`] into a [`CanvasEngine`] and restores it
/// automatically on drop so UI text and Canvas 2D share one Parley font database.
fn with_shared_fonts<R>(
    engine: &mut CanvasEngine,
    font_cx: Option<&mut FontCx>,
    f: impl FnOnce(&mut CanvasEngine) -> R,
) -> R {
    struct RestoreGuard<'a> {
        engine: &'a mut CanvasEngine,
        fonts: Option<&'a mut parley::FontContext>,
    }

    impl Drop for RestoreGuard<'_> {
        fn drop(&mut self) {
            if let Some(fonts) = self.fonts.as_deref_mut() {
                self.engine.swap_font_context(fonts);
            }
        }
    }

    let fonts = font_cx.map(|cx| {
        // Canvas text can use them even if the app started without them.
        cx.context.collection.load_system_fonts();
        engine.swap_font_context(&mut cx.context);
        &mut cx.context
    });
    let guard = RestoreGuard { engine, fonts };
    f(guard.engine)
}

/// Uploads straight `RGBA8` pixels into an existing or newly created [`Image`].
pub(crate) fn upload_rgba_to_image(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    entity: Entity,
    existing: Option<&Canvas2dImage>,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
) {
    let size = Extent3d {
        width: width.max(1),
        height: height.max(1),
        depth_or_array_layers: 1,
    };
    if let Some(image_component) = existing
        && let Some(mut image) = images.get_mut(&image_component.0)
    {
        image.texture_descriptor.size = size;
        image.data = Some(rgba);
    } else {
        let image = Image::new(
            size,
            TextureDimension::D2,
            rgba,
            TextureFormat::Rgba8UnormSrgb,
            Default::default(),
        );
        let handle = images.add(image);
        commands.entity(entity).insert(Canvas2dImage(handle));
    }
}

fn sync_canvas2d_images(
    mut commands: Commands,
    mut state: NonSendMut<Canvas2dWorldState>,
    mut images: ResMut<Assets<Image>>,
    mut font_cx: Option<ResMut<FontCx>>,
    mut removed: RemovedComponents<Canvas2d>,
    query: Query<(Entity, &Canvas2d, Option<&Canvas2dImage>), Changed<Canvas2d>>,
) {
    for entity in removed.read() {
        if let Some(id) = state.entity_to_id.remove(&entity) {
            state.registry.destroy_canvas(id);
        }
    }

    let Canvas2dWorldState {
        registry,
        entity_to_id,
    } = &mut *state;

    for (entity, canvas, existing_image) in &query {
        let id = *entity_to_id
            .entry(entity)
            .or_insert_with(|| registry.create_canvas(canvas.width, canvas.height));
        let rendered = with_shared_fonts(registry.engine_mut(), font_cx.as_deref_mut(), |engine| {
            engine.apply_op(&CanvasOp::Target(id));
            engine.apply_op(&CanvasOp::Resize {
                width: canvas.width.max(1),
                height: canvas.height.max(1),
            });
            for op in &canvas.ops {
                engine.apply_op(op);
            }
            engine.read_rgba(id)
        });
        if let Some((width, height, rgba)) = rendered {
            upload_rgba_to_image(
                &mut commands,
                &mut images,
                entity,
                existing_image,
                width,
                height,
                rgba,
            );
        }
    }
}
