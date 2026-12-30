//! Scrolling from one view with the class `snap-start` to another.

use bevy_ecs::{
    component::Component,
    entity::Entity,
    hierarchy::Children,
    query::With,
    system::{In, Query},
};
use bevy_ui::{ComputedNode, ScrollPosition, UiGlobalTransform};

/// Marks a node that [`scroll_to_snap`] can put at the top of the `Scroll` node around it.
#[derive(Component)]
pub(crate) struct SnapStart;

/// Scrolls a `Scroll` node to the closest [`SnapStart`] after the top of what is visible, or before
/// it unless `is_next`. If there is none, that is the end or the start of the content.
pub(crate) fn scroll_to_snap(
    In((scroll, is_next)): In<(Entity, bool)>,
    children: Query<&Children>,
    snaps: Query<(&ComputedNode, &UiGlobalTransform), With<SnapStart>>,
    mut views: Query<(&ComputedNode, &UiGlobalTransform, &mut ScrollPosition)>,
) {
    let Ok((view, transform, mut position)) = views.get_mut(scroll) else {
        return;
    };
    let top = transform.translation.y + view.padding_box().min.y;
    let current = view.scroll_position.y;
    let end = view.max_scroll_position().y;
    let places = children
        .iter_descendants(scroll)
        .filter_map(|child| snaps.get(child).ok())
        .map(|(node, transform)| {
            let distance = transform.translation.y - node.size().y / 2.0 - top;
            (current + distance).clamp(0.0, end)
        });
    // A place less than a pixel away is the current one.
    let target = if is_next {
        places
            .filter(|place| *place > current + 1.0)
            .fold(end, f32::min)
    } else {
        places
            .filter(|place| *place < current - 1.0)
            .fold(0.0, f32::max)
    };
    position.y = target * view.inverse_scale_factor();
}
