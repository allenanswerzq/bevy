//! `<List>`, which only has views for the items near the visible part of the `Scroll` around it.
//!
//! The nodes of a list are a spacer, a node with the items that have views, and another spacer. The
//! spacers are as high as the items without views.
//!
//! In each frame, [`request_items`] finds out which items should have views, and asks the script for
//! them. After the layout, [`measure_items`] finds out how high they are, and keeps what the user
//! looks at in its place.

use alloc::vec::Vec;
use core::{iter, ops::Range};

use bevy_ecs::{
    change_detection::DetectChangesMut,
    component::Component,
    entity::{Entity, EntityHashMap},
    hierarchy::{ChildOf, Children},
    query::{With, Without},
    system::{In, Query, SystemParam},
};
use bevy_text::{ComputedTextBlock, DEFAULT_REM_SIZE_PX};
use bevy_ui::{
    layout_tree::ComputedLayout, ComputedNode, ComputedUiRenderTargetInfo, Display, GhostNode,
    Node, ScrollPosition, StickToEnd, Val,
};
use bevy_ui_widgets::ScrollArea;

use crate::ops::{UiJsEvent, UiJsNodeId};

/// Positions that are less than this apart count as the same, because the layout rounds them.
const TOLERANCE: f32 = 1.0;

/// What a [`UiJsTag::List`](crate::UiJsTag::List) node knows about its items. All sizes are in
/// logical pixels.
#[derive(Component)]
pub(crate) struct List {
    /// Entity of the script that builds the views.
    script: Entity,
    id: UiJsNodeId,
    items: Vec<Item>,
    /// The items that have views, or `None` if the items changed since the script built them.
    shown: Option<Range<usize>>,
    /// Stands in for the height of items that never had a view. Until any item had one, this is the
    /// default size of text.
    usual_height: f32,
    /// The least height of all items that had a view, which starts the same way.
    least_height: f32,
    /// Where the visible part of the `Scroll` starts.
    view_start: Place,
    /// The [`ScrollPosition`] that belongs to `view_start`, or `None` until the layout knows where
    /// the list is.
    scroll_position: Option<f32>,
    /// What the user was looking for above the visible part, if it can still come. Once it is added
    /// at the start of the list, the list shows it.
    goal: Option<Goal>,
}

/// Where the user wants to get by scrolling up.
#[derive(Clone, Copy)]
enum Goal {
    /// To the start of the list.
    Start,
    /// To the closest stop, for which [`scroll_to_stop`] found none yet.
    Stop,
}

struct Item {
    /// Distance to the top of what comes next, or `None` if it never had a view.
    height: Option<f32>,
    /// Whether [`scroll_to_stop`] can put it at the top.
    is_stop: bool,
}

/// A place in a list, which stays the same when items get higher.
#[derive(Clone, Copy)]
struct Place {
    /// An item, or the number of items for what comes after them.
    index: usize,
    /// How far below the top of the item it is. It is only negative above the list.
    distance: f32,
    /// What is there, once the layout knows it. It is more exact than `distance`, because the item
    /// itself can get higher too.
    anchor: Option<Anchor>,
}

/// A line of text that the user looks at, or something else that has no text.
#[derive(Clone, Copy)]
struct Anchor {
    node: Entity,
    /// Where the line starts in the text of the node. When the text wraps in another way, the line
    /// with the same character takes its place.
    text_index: usize,
    /// How far below the top of the line the place is, in physical pixels. It is negative in a gap
    /// above the node.
    distance: f32,
}

impl Place {
    const fn new(index: usize, distance: f32) -> Self {
        Self {
            index,
            distance,
            anchor: None,
        }
    }
}

impl List {
    pub(crate) fn new(script: Entity, id: UiJsNodeId) -> Self {
        Self {
            script,
            id,
            items: Vec::new(),
            shown: None,
            usual_height: DEFAULT_REM_SIZE_PX,
            least_height: DEFAULT_REM_SIZE_PX,
            view_start: Place::new(0, 0.0),
            scroll_position: None,
            goal: Some(Goal::Start),
        }
    }

    /// Replaces `removed` items from `start` on with one for each of `stops`, which says whether
    /// [`scroll_to_stop`] can put it at the top.
    pub(crate) fn splice(&mut self, start: usize, removed: usize, stops: Vec<bool>) {
        let added = stops.len();
        let view_start = &mut self.view_start;
        // New items at the end take the place of what came after the list until now.
        let is_before = view_start.index < start || start == self.items.len();
        let is_at_start = start == 0 && self.scroll_position.is_none_or(|position| position <= 0.0);
        if is_at_start && let Some(goal) = self.goal {
            let last_stop = stops.iter().rposition(|is_stop| *is_stop);
            *view_start = match (goal, last_stop) {
                (Goal::Stop, Some(last_stop)) => {
                    self.goal = None;
                    Place::new(last_stop, 0.0)
                }
                _ => Place::new(0, view_start.distance.min(0.0)),
            };
        } else if !is_before && view_start.distance >= 0.0 {
            if view_start.index < start + removed {
                *view_start = Place::new(start, 0.0);
            } else {
                view_start.index = view_start.index + added - removed;
            }
        }
        let new_items = stops.into_iter().map(|is_stop| Item {
            height: None,
            is_stop,
        });
        self.items.splice(start..start + removed, new_items);
        self.shown = None;
    }

    fn height(&self, index: usize) -> f32 {
        self.items[index].height.unwrap_or(self.usual_height)
    }

    /// Returns how high an item is at least, as far as the list can tell.
    fn least_height(&self, index: usize) -> f32 {
        self.items[index].height.unwrap_or(self.least_height)
    }

    fn total_height(&self, items: Range<usize>) -> f32 {
        items.map(|index| self.height(index)).sum()
    }

    /// Returns how far `place` is below the top of the list.
    fn position(&self, place: Place) -> f32 {
        self.total_height(0..place.index) + place.distance
    }

    /// Returns the place that is `position` below the top of the list.
    fn place(&self, position: f32) -> Place {
        let mut distance = position;
        let mut index = 0;
        while index < self.items.len() && distance >= self.height(index) - TOLERANCE {
            distance = (distance - self.height(index)).max(0.0);
            index += 1;
        }
        Place::new(index, distance)
    }

    /// Takes over a [`ScrollPosition`] that something else changed.
    fn follow(&mut self, scroll_position: f32) {
        // A new list starts with its first items, wherever it is.
        let Some(old_position) = self.scroll_position else {
            return;
        };
        let moved = scroll_position - old_position;
        if moved != 0.0 {
            self.view_start = self.place(self.position(self.view_start) + moved);
            self.goal = Some(Goal::Start);
        }
        self.scroll_position = Some(scroll_position);
    }

    /// Puts the end of the list at the end of the visible part.
    fn show_end(&mut self, view_height: f32) {
        let items = (0..self.items.len()).rev();
        let shown = self.count_until_full(items, view_height, Self::least_height);
        self.view_start = Place::new(self.items.len() - shown, 0.0);
    }

    /// Returns the items in the visible part, and as many above and below it as fit into its height.
    /// These are ready before the user scrolls to them.
    fn items_near_view(&self, view_height: f32) -> Range<usize> {
        let Place {
            index, distance, ..
        } = self.view_start;
        let items_above = (0..index).rev();
        let above = self.count_until_full(items_above, view_height - distance, Self::height);
        // The visible part must not have an empty space, even if all of its items are low.
        let items = index..self.items.len();
        let shown = self.count_until_full(items, distance + view_height, Self::least_height);
        let items_below = index + shown..self.items.len();
        let below = self.count_until_full(items_below, view_height, Self::height);
        index - above..index + shown + below
    }

    /// Returns how many of `items` it takes to fill `space`.
    fn count_until_full(
        &self,
        items: impl Iterator<Item = usize>,
        mut space: f32,
        height: fn(&Self, usize) -> f32,
    ) -> usize {
        items
            .take_while(|&index| {
                let is_full = space <= 0.0;
                space -= height(self, index);
                !is_full
            })
            .count()
    }

    /// Remembers how high the items from `start` on are.
    fn set_heights(&mut self, start: usize, heights: impl Iterator<Item = f32>) {
        let mut has_changed = false;
        for (item, height) in self.items[start..].iter_mut().zip(heights) {
            has_changed |= item.height.replace(height) != Some(height);
        }
        if !has_changed {
            return;
        }
        let heights = self.items.iter().filter_map(|item| item.height);
        let seen: Vec<f32> = heights.filter(|height| *height > 0.0).collect();
        let average = seen.iter().sum::<f32>() / seen.len() as f32;
        let distance = |height: &f32| (height - average).abs();
        // With a height that an item really has, views that fit into a grid stay in it, such as those
        // in a terminal.
        let usual = seen
            .iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)));
        let least = seen.iter().min_by(|a, b| a.total_cmp(b));
        if let (Some(&usual), Some(&least)) = (usual, least) {
            self.usual_height = usual;
            self.least_height = least;
        }
    }

    /// Returns the scroll positions that put a stop at the top of the visible part.
    fn stops(&self) -> impl Iterator<Item = f32> {
        let mut top = self.scroll_position.unwrap_or_default() - self.position(self.view_start);
        (0..self.items.len()).filter_map(move |index| {
            let position = top;
            top += self.height(index);
            self.items[index].is_stop.then_some(position)
        })
    }
}

/// Returns the events that ask scripts for the views of the items near the visible part of each list.
/// Makes the spacers as high as the items without views.
pub(crate) fn request_items(
    mut lists: Query<(Entity, &mut List, &Children)>,
    parents: Query<&ChildOf>,
    scrolls: Query<(&ComputedNode, &ScrollPosition, Option<&StickToEnd>), With<ScrollArea>>,
    computed_nodes: Query<&ComputedNode>,
    mut nodes: Query<&mut Node>,
) -> Vec<(Entity, UiJsEvent)> {
    let mut events = Vec::new();
    for (entity, mut list, parts) in &mut lists {
        let count = list.items.len();
        let mut around = parents.iter_ancestors(entity);
        let near = if let Some((scroll, (scroll_node, position, stick_to_end))) =
            around.find_map(|parent| Some((parent, scrolls.get(parent).ok()?)))
        {
            if scroll_node.is_empty() && list.shown.is_some() {
                // Nobody can see it, and it should look the same afterwards.
                continue;
            }
            // A new `Scroll` has no size yet, but it has to fit into what is around it.
            let view_height = iter::once(scroll)
                .chain(around)
                .filter_map(|parent| computed_nodes.get(parent).ok())
                .find(|node| !node.is_empty())
                .map_or(0.0, |node| node.size().y * node.inverse_scale_factor());
            list.follow(position.y);
            if stick_to_end.is_some_and(|stick_to_end| stick_to_end.is_at_end) {
                // What comes after the list may just have become shorter, so this expects nothing.
                list.show_end(view_height);
            }
            list.items_near_view(view_height)
        } else {
            0..count
        };

        if let &[before, _, after] = &parts[..] {
            set_height(&mut nodes, before, list.total_height(0..near.start));
            set_height(&mut nodes, after, list.total_height(near.end..count));
        }
        if list.shown.as_ref() != Some(&near) {
            let event = UiJsEvent::ShowItems {
                id: list.id,
                start: near.start,
                end: near.end,
            };
            events.push((list.script, event));
            list.shown = Some(near);
        }
    }
    events
}

/// Changes how high a spacer is. Without a height, it is not there at all, because there could be a
/// gap next to it.
fn set_height(nodes: &mut Query<&mut Node>, spacer: Entity, height: f32) {
    let Ok(mut node) = nodes.get_mut(spacer) else {
        return;
    };
    let new_node = Node {
        display: if height > 0.0 {
            Display::Flex
        } else {
            Display::None
        },
        height: Val::Px(height),
        flex_shrink: 0.0,
        ..Node::default()
    };
    node.set_if_neq(new_node);
}

/// The results of the layout.
#[derive(SystemParam)]
pub(crate) struct Layouts<'w, 's> {
    nodes: Query<'w, 's, (&'static Node, &'static ComputedLayout), Without<GhostNode>>,
    ghosts: Query<'w, 's, &'static Children, With<GhostNode>>,
    children: Query<'w, 's, &'static Children>,
    parents: Query<'w, 's, &'static ChildOf>,
    texts: Query<'w, 's, &'static ComputedTextBlock>,
    lists: Query<'w, 's, (), With<List>>,
}

impl Layouts<'_, '_> {
    /// Returns the top and the bottom of a node, or `None` if it takes no space. A [`GhostNode`]
    /// has those of its children.
    fn edges(&self, entity: Entity) -> Option<Range<f32>> {
        if let Ok(children) = self.ghosts.get(entity) {
            return children
                .iter()
                .filter_map(|&child| self.edges(child))
                .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end));
        }
        let (node, layout) = self.nodes.get(entity).ok()?;
        if node.display == Display::None {
            return None;
        }
        let (layout, _) = layout.get_layout(true)?;
        Some(layout.location.y..layout.location.y + layout.size.height)
    }

    /// Returns the top of `entity`, or of the next node below it if it takes no space.
    fn next_top(&self, entity: Entity) -> Option<f32> {
        let mut around = self.parents.iter_ancestors(entity);
        let (_, parent) = around.find_map(|parent| self.nodes.get(parent).ok())?;
        parent
            .child_entities()
            .skip_while(|&child| child != entity)
            .find_map(|child| self.edges(child))
            .map(|edges| edges.start)
    }

    /// Returns how far it is from the top of each child of `items` to what comes next, and the top
    /// of the first child. `after` is the node below `items`.
    fn heights(&self, items: Entity, after: Entity) -> (Vec<f32>, Option<f32>) {
        let mut next_top = self.next_top(after);
        let mut heights = Vec::new();
        // The top of what comes next has to be known, so this goes from the last to the first.
        for &item in self.ghosts.get(items).into_iter().flatten().rev() {
            let height = self.edges(item).map_or(0.0, |edges| {
                let bottom = next_top.replace(edges.start).unwrap_or(edges.end);
                bottom - edges.start
            });
            heights.push(height);
        }
        heights.reverse();
        (heights, next_top)
    }

    /// Returns how far the node around `entity` is below the top of `ancestor`.
    fn parent_top(&self, entity: Entity, ancestor: Entity) -> f32 {
        self.parents
            .iter_ancestors(entity)
            .take_while(|&parent| parent != ancestor)
            .filter(|&parent| self.nodes.contains(parent))
            .filter_map(|parent| Some(self.edges(parent)?.start))
            .sum()
    }

    /// Returns what is `position` below the top of `ancestor`, or next below that. It is `None` in
    /// a spacer, which only stands in for views.
    fn anchor(&self, ancestor: Entity, position: f32) -> Option<Anchor> {
        let (node, top) = self.innermost_node(ancestor, position)?;
        // The items themselves are in the node between the spacers.
        if self.lists.contains(self.parents.get(node).ok()?.parent()) {
            return None;
        }
        let text = self.texts.get(node).ok();
        let line = text.and_then(|text| {
            let mut lines = text.buffer().lines();
            lines.find(|line| top + line.metrics().block_max_coord - TOLERANCE > position)
        });
        let (text_index, line_top) = line.map_or((0, 0.0), |line| {
            (line.text_range().start, line.metrics().block_min_coord)
        });
        Some(Anchor {
            node,
            text_index,
            distance: position - top - line_top,
        })
    }

    /// Returns the innermost node of the first ones that end below `position`, and its top. Both are
    /// measured from the top of `parent`.
    fn innermost_node(&self, parent: Entity, position: f32) -> Option<(Entity, f32)> {
        let mut children = self.children.get(parent).ok()?.iter();
        children.find_map(|&child| {
            let edges = self.edges(child)?;
            if edges.end - TOLERANCE <= position {
                return None;
            }
            if self.ghosts.contains(child) {
                // Its children are measured from the same parent.
                return self.innermost_node(child, position);
            }
            let inner = self.innermost_node(child, position - edges.start);
            Some(inner.map_or((child, edges.start), |(node, top)| {
                (node, edges.start + top)
            }))
        })
    }

    /// Returns how far the place of `anchor` is below the top of `ancestor` now, or `None` if its
    /// node is gone.
    fn anchor_position(&self, anchor: Anchor, ancestor: Entity) -> Option<f32> {
        let top = self.parent_top(anchor.node, ancestor) + self.edges(anchor.node)?.start;
        let text = self.texts.get(anchor.node).ok();
        let line = text.and_then(|text| {
            let lines = text.buffer().lines();
            lines
                .take_while(|line| line.text_range().start <= anchor.text_index)
                .last()
        });
        let line_top = line.map_or(0.0, |line| line.metrics().block_min_coord);
        Some(top + line_top + anchor.distance)
    }
}

/// Where the layout put a list. All positions are in logical pixels below the top of its `Scroll`.
struct ListLayout {
    list: Entity,
    scroll: Entity,
    /// Where the first item would be if the items above those with views had their usual height.
    start: f32,
    /// Where the list ends.
    end: f32,
}

/// Remembers how high the items with views are, and scrolls so that the visible part still starts at
/// the same place.
///
/// Runs after the layout, and before anything depends on the scroll position.
pub(crate) fn measure_items(
    mut lists: Query<(Entity, &mut List, &Children)>,
    layouts: Layouts,
    mut scrolls: Query<
        (
            &ComputedLayout,
            &ComputedUiRenderTargetInfo,
            &mut ScrollPosition,
            Option<&StickToEnd>,
        ),
        With<ScrollArea>,
    >,
) {
    let mut list_layouts = Vec::new();
    // Where the visible part of each `Scroll` has to start now. If several lists are in it, the
    // most exact one decides: one with an anchor, or else the one with the closest item above it.
    let mut new_positions = EntityHashMap::<((bool, f32), f32)>::default();
    for (entity, mut list, parts) in &mut lists {
        let (Some(shown), &[before, items, after]) = (list.shown.clone(), &parts[..]) else {
            continue;
        };
        let mut around = layouts.parents.iter_ancestors(entity);
        let Some(scroll) = around.find(|&parent| scrolls.contains(parent)) else {
            continue;
        };
        let Ok((scroll_layout, target, position, _)) = scrolls.get(scroll) else {
            continue;
        };
        let Some((scroll_layout, _)) = scroll_layout.get_layout(true) else {
            continue;
        };
        if scroll_layout.size.height <= 0.0 {
            continue;
        }

        // The script may have scrolled since it was asked for views.
        list.follow(position.y);

        let scale = target.scale_factor();
        let (heights, shown_top) = layouts.heights(items, after);
        list.set_heights(shown.start, heights.iter().map(|height| height / scale));

        // Without any view, the first item starts where the spacer in front of it ends.
        let Some(shown_top) = shown_top.or_else(|| Some(layouts.edges(before)?.end)) else {
            continue;
        };
        // The layout measures from the top of this border, and scroll positions from its bottom.
        let border = scroll_layout.border.top;
        let shown_start = (layouts.parent_top(entity, scroll) + shown_top - border) / scale;
        let after_height = layouts
            .edges(after)
            .map_or(0.0, |edges| edges.end - edges.start);
        let start = shown_start - list.total_height(0..shown.start);
        list_layouts.push(ListLayout {
            list: entity,
            scroll,
            start,
            end: shown_start + list.total_height(shown) + after_height / scale,
        });

        let place = list.view_start;
        let anchor_position = place
            .anchor
            .and_then(|anchor| layouts.anchor_position(anchor, scroll));
        let new_position = if let Some(anchor_position) = anchor_position {
            ((false, 0.0), (anchor_position - border) / scale)
        } else {
            list.view_start.anchor = None;
            // What is above the list stays in its place by itself. So does everything around a new
            // list.
            if place.distance < 0.0 || list.scroll_position.is_none() {
                continue;
            }
            ((true, place.distance), start + list.position(place))
        };
        let best = new_positions.entry(scroll).or_insert(new_position);
        if new_position.0 < best.0 {
            *best = new_position;
        }
    }

    for layout in list_layouts {
        let (Ok((_, mut list, _)), Ok((scroll_layout, target, mut position, stick_to_end))) =
            (lists.get_mut(layout.list), scrolls.get_mut(layout.scroll))
        else {
            continue;
        };
        let Some((scroll_layout, _)) = scroll_layout.get_layout(true) else {
            continue;
        };
        let scale = target.scale_factor();
        let scroll_end = scroll_layout.scroll_height() / scale;
        let (scroll_position, anchor) =
            if stick_to_end.is_some_and(|stick_to_end| stick_to_end.is_at_end) {
                // The layout is about to scroll there.
                (scroll_end, None)
            } else {
                if let Some((_, new_position)) = new_positions.get(&layout.scroll) {
                    let new_position = new_position.clamp(0.0, scroll_end);
                    if (new_position - position.y).abs() >= TOLERANCE {
                        position.y = new_position;
                    }
                }
                // It stays the same until somebody scrolls. If it was a new one each time, a text
                // that wraps in one way and back again would end up in another place.
                let anchor = list.view_start.anchor.or_else(|| {
                    let top = position.y * scale + scroll_layout.border.top;
                    layouts.anchor(layout.scroll, top)
                });
                (position.y, anchor)
            };
        list.scroll_position = Some(scroll_position);
        let place = if scroll_position >= layout.end - TOLERANCE {
            Place::new(list.items.len(), (scroll_position - layout.end).max(0.0))
        } else {
            list.place(scroll_position - layout.start)
        };
        list.view_start = Place { anchor, ..place };
    }
}

/// Scrolls a `Scroll` node to the closest stop after the top of what is visible, or before it unless
/// `is_next`. If there is none, that is the end, or the start until a stop is added there.
pub(crate) fn scroll_to_stop(
    In((scroll, is_next)): In<(Entity, bool)>,
    children: Query<&Children>,
    mut lists: Query<&mut List>,
    mut scrolls: Query<(&ComputedNode, &mut ScrollPosition, Option<&mut StickToEnd>)>,
) {
    let Ok((node, mut position, stick_to_end)) = scrolls.get_mut(scroll) else {
        return;
    };
    let end = node.max_scroll_position().y * node.inverse_scale_factor();
    let stops = children
        .iter_descendants(scroll)
        .filter_map(|child| lists.get(child).ok())
        .flat_map(List::stops)
        .map(|stop| stop.clamp(0.0, end));
    let stop = if is_next {
        let after = stops.filter(|stop| *stop >= position.y + TOLERANCE);
        Some(after.fold(end, f32::min))
    } else {
        let before = stops.filter(|stop| *stop <= position.y - TOLERANCE);
        before.reduce(f32::max)
    };
    position.y = stop.unwrap_or(0.0);
    if let Some(mut stick_to_end) = stick_to_end {
        stick_to_end.is_at_end = position.y >= end;
    }
    for child in children.iter_descendants(scroll) {
        if let Ok(mut list) = lists.get_mut(child) {
            list.follow(position.y);
            list.goal = stop.is_none().then_some(Goal::Stop);
        }
    }
}
