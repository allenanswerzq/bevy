//! Bevy ECS plugin (`Canvas2dPlugin`) syncing [`Canvas2d`] entities into Bevy [`Image`] assets.

use alloc::vec::Vec;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_asset::{Assets, Handle};
use bevy_ecs::{
    component::Component,
    entity::Entity,
    query::Changed,
    system::{Commands, NonSendMut, Query, ResMut},
};
use bevy_image::Image;
use bevy_platform::collections::HashMap;
use wgpu::{Extent3d, TextureDimension, TextureFormat};

use crate::{ops::CanvasOp, registry::BitmapRegistry};

/// Attach to any Bevy entity to rasterize HTML5 Canvas 2D [`CanvasOp`]s into a Bevy [`Image`].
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
    /// Create a new [`Canvas2d`] component with the given dimensions and drawing ops.
    pub fn new(width: u32, height: u32, ops: Vec<CanvasOp>) -> Self {
        Self { width, height, ops }
    }
}

/// Handle to the Bevy [`Image`] asset automatically maintained by [`Canvas2dPlugin`].
#[derive(Component, Clone, Debug)]
pub struct Canvas2dImage(pub Handle<Image>);

#[derive(Default)]
struct Canvas2dState {
    registry: BitmapRegistry,
    entity_to_id: HashMap<Entity, u32>,
}

/// Bevy plugin that rasterizes [`Canvas2d`] components into [`Canvas2dImage`] (`Handle<Image>`) assets.
#[derive(Default)]
pub struct Canvas2dPlugin;

impl Plugin for Canvas2dPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut().init_non_send::<Canvas2dState>();
        app
            .add_systems(PostUpdate, sync_canvas2d_images);
    }
}

fn sync_canvas2d_images(
    mut commands: Commands,
    mut state: NonSendMut<Canvas2dState>,
    mut images: ResMut<Assets<Image>>,
    query: Query<(Entity, &Canvas2d, Option<&Canvas2dImage>), Changed<Canvas2d>>,
) {
    for (entity, canvas, existing_img) in &query {
        let Canvas2dState {
            registry,
            entity_to_id,
        } = &mut *state;
        let id = *entity_to_id
            .entry(entity)
            .or_insert_with(|| registry.create_canvas(canvas.width, canvas.height));
        registry.resize_canvas(id, canvas.width, canvas.height);
        registry.apply_ops(id, &canvas.ops);
        let Some((w, h, rgba)) = registry.read_rgba(id) else {
            continue;
        };

        if let Some(img_comp) = existing_img
            && let Some(mut img) = images.get_mut(&img_comp.0)
        {
            img.texture_descriptor.size = Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            };
            img.data = Some(rgba);
        } else {
            let img = Image::new(
                Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                rgba,
                TextureFormat::Rgba8UnormSrgb,
                Default::default(),
            );
            let handle = images.add(img);
            commands.entity(entity).insert(Canvas2dImage(handle));
        }
    }
}
