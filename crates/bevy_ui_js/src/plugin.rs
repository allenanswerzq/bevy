//! Bevy ECS plugin ([`JsUiPlugin`]) reconciling [`UiJsOp`] batches onto real
//! `bevy_ui` and `bevy_ui_widgets` entities under the entities that scripts mount
//! their views into.

use alloc::{string::String, sync::Arc, vec::Vec};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_color::Color;
use bevy_ecs::{
    change_detection::{DetectChanges, Tick},
    component::Component,
    entity::Entity,
    hierarchy::ChildOf,
    lifecycle::RemovedComponents,
    observer::On,
    query::{Changed, With},
    resource::Resource,
    schedule::{common_conditions::resource_exists, IntoScheduleConfigs, SystemSet},
    system::{Commands, In, IntoSystem, NonSend, NonSendMut, Query, Res, SystemParam},
    world::{EntityWorldMut, World},
};
use bevy_input_focus::AutoFocus;
use bevy_js::{JsAppExt, JsImportMap, JsModule, JsRuntimes, JsSystems};
use bevy_platform::{
    collections::{HashMap, HashSet},
    sync::Mutex,
};
use bevy_text::{
    EditableText, FontCx, FontSize, FontStyle, FontWeight, Justify, LineBreak, Placeholder,
    TextColor, TextEdit, TextFont, TextLayout, TextSpan,
};
use bevy_ui::{
    ui_layout_system, update_computed_nodes, update_stick_to_end,
    widget::{update_editable_text_content_size, Text},
    AlignItems, AlignSelf, BackgroundColor, BorderColor, BorderRadius, Checked, ComputedNode,
    Display, FlexDirection, FlexWrap, GhostNode, InteractionDisabled, JustifyContent, Node,
    Overflow, OverflowAxis, PositionType, RepeatedGridTrack, ScrollIntoView, ScrollPosition,
    StickToEnd, UiRect, UiSystems, Val, ZIndex,
};
use bevy_ui_widgets::{
    observe, Activate, Button, ButtonPlugin, Checkbox, CheckboxPlugin, ScrollArea,
    ScrollAreaPlugin, Slider, SliderPlugin, SliderRange, SliderStep, SliderThumb, SliderValue,
    ValueChange,
};
use tracing::{error, warn};

use crate::{
    extension::UiJsExtension,
    input::{fit_text_areas, script_input, ScriptTextArea},
    list::{measure_items, request_items, scroll_to_goals, List},
    ops::{UiJsEvent, UiJsNodeId, UiJsOp, UiJsTag},
    style::{
        UiJsAlign, UiJsDisplay, UiJsEdges, UiJsFlexDirection, UiJsFontStyle, UiJsJustify,
        UiJsLength, UiJsOverflow, UiJsPosition, UiJsStyle, UiJsTextAlign, UiJsWhiteSpace,
        UiJsWordBreak,
    },
    tailwind::parse_tailwind_classes,
    theme::{ColorScheme, ResolvedTheme, Theme},
};

/// Marks a Bevy UI entity carrying a [`JsModule`] that has mounted a
/// declarative TSX UI tree via [`JsUiPlugin`].
///
/// Optional on spawn: [`JsUiPlugin`] attaches `UiJsRoot` (and a default
/// `Node` if absent) automatically the first time a [`JsModule`] mounts a view
/// into its own entity.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiJsRoot;

/// System sets in [`PostUpdate`] where [`JsUiPlugin`] reconciles queued
/// [`UiJsOp`] batches onto Bevy UI entities, before they are laid out and put
/// in the order in which they are drawn. They run one after another.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiJsSystems {
    /// Applies what scripts did to their views so far.
    Apply,
    /// Lets scripts build views for the items of each `<List>` that can be seen now.
    ShowItems,
    /// Applies what scripts did since then.
    ApplyItems,
}

/// Thread-safe inbox of the [`UiJsEvent`]s that each script gets with the next
/// [`send_ui_js_events`].
#[derive(Resource, Clone, Default)]
pub(crate) struct UiJsEventInbox(Arc<Mutex<Vec<(Entity, UiJsEvent)>>>);

impl UiJsEventInbox {
    pub(crate) fn push(&self, root_entity: Entity, event: UiJsEvent) {
        if let Ok(mut events) = self.0.lock() {
            events.push((root_entity, event));
        }
    }
}

#[derive(Default)]
struct MountedTree {
    nodes: HashMap<UiJsNodeId, MountedNode>,
    /// Entities of [`UiJsOp::Mount`], which other code spawned and despawns.
    mount_points: HashMap<UiJsNodeId, Entity>,
    /// Entities of [`UiJsOp::Embed`], which other code spawned. They belong to the views now.
    embedded: HashMap<UiJsNodeId, Entity>,
    /// Ordered child node IDs per parent.
    children: HashMap<UiJsNodeId, Vec<UiJsNodeId>>,
    /// Current parent node ID for each attached child node.
    parents: HashMap<UiJsNodeId, UiJsNodeId>,
    /// Classes without a meaning, each of which was warned about.
    unknown_classes: HashSet<String>,
}

impl MountedTree {
    fn entity(&self, id: UiJsNodeId) -> Option<Entity> {
        let node = self.nodes.get(&id).map(|node| node.entity);
        node.or_else(|| self.embedded.get(&id).copied())
            .or_else(|| self.mount_points.get(&id).copied())
    }

    fn is_text_span(&self, id: UiJsNodeId) -> bool {
        let node = self.nodes.get(&id);
        node.is_some_and(|node| node.tag == UiJsTag::TextSpan)
    }

    fn detach(&mut self, child: UiJsNodeId) {
        if let Some(old_parent) = self.parents.remove(&child)
            && let Some(siblings) = self.children.get_mut(&old_parent)
        {
            siblings.retain(|&id| id != child);
        }
    }

    fn attach(
        &mut self,
        parent: UiJsNodeId,
        child: UiJsNodeId,
        before: Option<UiJsNodeId>,
    ) -> usize {
        self.detach(child);
        let siblings = self.children.entry(parent).or_default();
        let index = before
            .and_then(|target| siblings.iter().position(|&id| id == target))
            .unwrap_or(siblings.len());
        siblings.insert(index, child);
        self.parents.insert(child, parent);
        index
    }

    /// Removes `id` and any tracked descendants from the maps, returning the
    /// root entity for `id` (whose Bevy `try_despawn` recursively despawns its
    /// ECS children).
    fn remove_subtree(&mut self, id: UiJsNodeId) -> Option<Entity> {
        self.detach(id);
        self.mount_points.remove(&id);
        let node = self.nodes.remove(&id).map(|node| node.entity);
        let root = node.or_else(|| self.embedded.remove(&id));
        let mut stack = self.children.remove(&id).unwrap_or_default();
        while let Some(child_id) = stack.pop() {
            self.parents.remove(&child_id);
            self.nodes.remove(&child_id);
            self.embedded.remove(&child_id);
            if let Some(grandchildren) = self.children.remove(&child_id) {
                stack.extend(grandchildren);
            }
        }
        root
    }
}

#[derive(Default)]
struct AppliedStyleComponents {
    background_color: bool,
    border_color: bool,
    text_font: bool,
    text_layout: bool,
    z_index: bool,
}

struct MountedNode {
    entity: Entity,
    tag: UiJsTag,
    class_name: String,
    /// The style that `class_name` stands for with the current theme.
    class_style: UiJsStyle,
    inline_style: UiJsStyle,
    /// What its text looks like, including what it takes over from the text around it.
    text_look: TextLook,
    applied: AppliedStyleComponents,
}

impl MountedNode {
    fn style(&self) -> UiJsStyle {
        let mut style = self.class_style.clone();
        style.merge(&self.inline_style);
        style
    }
}

/// The part of a style that a [`UiJsTag::TextSpan`] takes over from the text around it.
#[derive(Clone, Copy, Default)]
struct TextLook {
    color: Option<[f32; 4]>,
    font_size: Option<f32>,
    font_weight: Option<u16>,
    font_style: Option<UiJsFontStyle>,
}

#[derive(Default)]
struct UiJsTrees {
    roots: HashMap<Entity, MountedTree>,
    /// The theme that all nodes have their style from.
    theme: ResolvedTheme,
    /// When the [`Theme`] behind it changed, or `None` if there is no [`Theme`].
    theme_change: Option<Tick>,
}

/// Bevy plugin mounting TSX [`JsModule`]s attached to [`UiJsRoot`] entities
/// directly onto `bevy_ui` and `bevy_ui_widgets` ECS entities.
///
/// `<Input>` and `<TextArea>` only work with `TextInputPlugin` of `bevy_ui_widgets`, which
/// `DefaultPlugins` include. This plugin does not add it, because it does not run without `UiPlugin`.
#[derive(Clone, Copy, Debug, Default)]
pub struct JsUiPlugin;

impl Plugin for JsUiPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<ButtonPlugin>() {
            app.add_plugins(ButtonPlugin);
        }
        if !app.is_plugin_added::<CheckboxPlugin>() {
            app.add_plugins(CheckboxPlugin);
        }
        if !app.is_plugin_added::<SliderPlugin>() {
            app.add_plugins(SliderPlugin);
        }
        if !app.is_plugin_added::<ScrollAreaPlugin>() {
            app.add_plugins(ScrollAreaPlugin);
        }

        app.init_resource::<JsImportMap>();
        UiJsExtension::register_imports(&mut app.world_mut().resource_mut::<JsImportMap>());
        app.add_js_extension(UiJsExtension);

        app.init_resource::<ColorScheme>();
        app.init_resource::<UiJsEventInbox>();
        app.world_mut().init_non_send::<UiJsTrees>();
        app.add_systems(Update, send_ui_js_events.after(JsSystems));
        app.configure_sets(
            PostUpdate,
            (
                UiJsSystems::Apply.before(UiSystems::Prepare),
                // By then, all that moves a `Scroll` has done so.
                UiJsSystems::ShowItems
                    .in_set(UiSystems::Prepare)
                    .after(update_stick_to_end),
                UiJsSystems::ApplyItems
                    .in_set(UiSystems::Prepare)
                    .before(UiSystems::Stack),
            )
                .chain(),
        );
        app.add_systems(
            PostUpdate,
            (
                reconcile_ui_js_trees.in_set(UiJsSystems::Apply),
                (scroll_to_goals, request_items.pipe(send_events))
                    .chain()
                    .in_set(UiJsSystems::ShowItems),
                apply_item_ops.in_set(UiJsSystems::ApplyItems),
                measure_items
                    .pipe(send_events)
                    .in_set(UiSystems::Layout)
                    .after(ui_layout_system)
                    .before(update_computed_nodes),
                fit_text_areas
                    .in_set(UiSystems::Content)
                    .before(update_editable_text_content_size)
                    // Scripts also run in apps without a UI, which have no fonts.
                    .run_if(resource_exists::<FontCx>),
                scroll_into_view.in_set(UiSystems::PostLayout),
            ),
        );
    }
}

/// Tells scripts what happened to their views since the last time, such as that a user pressed a
/// button, and ends the views whose entity is gone.
///
/// [`JsUiPlugin`] does this in each [`Update`]. Code that tells scripts about removed entities has
/// to call it first, so that nothing in a view reacts to the loss of its own entity.
pub fn send_ui_js_events(world: &mut World) {
    if let Err(err) = world.run_system_cached(take_events.pipe(send_events)) {
        error!(target: "bevy_ui_js", error = %err, "cannot send UI events");
    }
}

fn take_events(
    mut commands: Commands,
    inbox: Res<UiJsEventInbox>,
    mut trees: NonSendMut<UiJsTrees>,
) -> Vec<(Entity, UiJsEvent)> {
    let mut inbox = inbox
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut events = core::mem::take(&mut *inbox);
    events.extend(end_views(&mut commands, &mut trees.roots));
    events
}

/// Forgets the views whose entity is gone, and returns the events that end them in their scripts.
fn end_views(
    commands: &mut Commands,
    roots: &mut HashMap<Entity, MountedTree>,
) -> Vec<(Entity, UiJsEvent)> {
    let mut events = Vec::new();
    for (&root_entity, tree) in roots {
        for (id, entity) in despawned(commands, &tree.mount_points) {
            tree.remove_subtree(id);
            events.push((root_entity, UiJsEvent::Unmount { entity }));
        }
    }
    events
}

/// Runs what scripts do on each event. The entity next to it is the one of the script.
fn send_events(In(events): In<Vec<(Entity, UiJsEvent)>>, world: &mut World) {
    if events.is_empty() {
        return;
    }
    JsRuntimes::scope(world, |world, runtimes| {
        for (root_entity, event) in events {
            if runtimes.get(root_entity).is_none() {
                continue;
            }
            let result = runtimes.run_in_world(world, root_entity, || {
                let Some(runtime) = runtimes.get(root_entity) else {
                    return Ok(());
                };
                UiJsExtension::dispatch_event(runtime, &event)
            });
            if let Err(err) = result
                && let Some(runtime) = runtimes.get(root_entity)
            {
                error!(target: "bevy_ui_js", module = %runtime.name(), error = %err, "UI event handler failed");
            }
        }
    });
}

/// What it takes to change the views of scripts.
#[derive(SystemParam)]
struct UiJsTreeEditor<'w, 's> {
    commands: Commands<'w, 's>,
    runtimes: NonSend<'w, JsRuntimes>,
    trees: NonSendMut<'w, UiJsTrees>,
    inbox: Res<'w, UiJsEventInbox>,
    modules: Query<'w, 's, Entity, With<JsModule>>,
}

impl UiJsTreeEditor<'_, '_> {
    /// Applies all queued [`UiJsOp`]s, and then despawns what they and `removed` took out of the
    /// views. Until then, other scripts can still change their views in it.
    fn apply_ops(&mut self, mut removed: Vec<Entity>) {
        let UiJsTrees { roots, theme, .. } = &mut *self.trees;
        for root_entity in &self.modules {
            let Some(runtime) = self.runtimes.get(root_entity) else {
                continue;
            };
            let ops = UiJsExtension::drain_ops(runtime);
            if ops.is_empty() {
                continue;
            }
            let tree = roots.entry(root_entity).or_default();
            for op in ops {
                apply_ui_op(
                    &mut self.commands,
                    root_entity,
                    theme,
                    tree,
                    &mut removed,
                    &self.inbox,
                    op,
                );
            }
        }

        for entity in removed {
            if let Ok(mut ec) = self.commands.get_entity(entity) {
                ec.try_despawn();
            }
        }
    }
}

fn apply_item_ops(mut editor: UiJsTreeEditor) {
    editor.apply_ops(Vec::new());
}

fn reconcile_ui_js_trees(
    mut editor: UiJsTreeEditor,
    theme: Option<Res<Theme>>,
    color_scheme: Res<ColorScheme>,
    mut removed_modules: RemovedComponents<JsModule>,
    reloaded: Query<Entity, Changed<JsModule>>,
) {
    let UiJsTreeEditor {
        commands,
        runtimes,
        trees,
        inbox,
        ..
    } = &mut editor;
    let mut removed: Vec<Entity> = Vec::new();

    // Clean up despawned, removed, unloaded, or hot-reloaded TSX roots before applying fresh ops.
    let stale: Vec<Entity> = trees
        .roots
        .keys()
        .copied()
        .filter(|entity| runtimes.get(*entity).is_none())
        .collect();
    for entity in removed_modules.read().chain(reloaded.iter()).chain(stale) {
        if let Some(old_tree) = trees.roots.remove(&entity) {
            removed.extend(old_tree.nodes.into_values().map(|node| node.entity));
            removed.extend(old_tree.embedded.into_values());
            if runtimes.get(entity).is_none()
                && let Ok(mut ec) = commands.get_entity(entity)
            {
                ec.remove::<UiJsRoot>();
            }
        }
    }

    // What scripts did to the views of removed entities has no place anymore.
    for (root_entity, event) in end_views(commands, &mut trees.roots) {
        inbox.push(root_entity, event);
    }
    // Without this, the views after a removed one would end up in the wrong place.
    for tree in trees.roots.values_mut() {
        for (id, _) in despawned(commands, &tree.embedded) {
            tree.remove_subtree(id);
        }
    }

    let theme_change = theme.as_ref().map(DetectChanges::last_changed);
    if trees.theme_change != theme_change || trees.theme.color_scheme() != *color_scheme {
        trees.theme_change = theme_change;
        trees.theme = ResolvedTheme::new(theme.as_deref(), *color_scheme);
        let UiJsTrees { roots, theme, .. } = &mut **trees;
        for tree in roots.values_mut() {
            apply_theme(commands, theme, tree);
        }
    }

    editor.apply_ops(removed);
}

/// Lists those of `entities` that do not exist anymore.
fn despawned(
    commands: &mut Commands,
    entities: &HashMap<UiJsNodeId, Entity>,
) -> Vec<(UiJsNodeId, Entity)> {
    let entities = entities.iter().map(|(&id, &entity)| (id, entity));
    entities
        .filter(|(_, entity)| commands.get_spawned_entity(*entity).is_err())
        .collect()
}

fn apply_ui_op(
    commands: &mut Commands,
    root_entity: Entity,
    theme: &ResolvedTheme,
    tree: &mut MountedTree,
    removed: &mut Vec<Entity>,
    inbox: &UiJsEventInbox,
    op: UiJsOp,
) {
    match op {
        UiJsOp::Mount { id, entity } => {
            if entity.is_none() {
                commands.entity(root_entity).insert_if_new(UiJsRoot);
            }
            let entity = entity.unwrap_or(root_entity);
            match commands.get_spawned_entity(entity) {
                Ok(mut ec) => {
                    ec.insert_if_new(Node::default());
                    tree.mount_points.insert(id, entity);
                }
                Err(err) => {
                    error!(target: "bevy_ui_js", error = %err, "cannot mount a view");
                    inbox.push(root_entity, UiJsEvent::Unmount { entity });
                }
            }
        }
        UiJsOp::Embed { id, entity } => match commands.get_spawned_entity(entity) {
            Ok(_) => {
                tree.embedded.insert(id, entity);
            }
            Err(err) => error!(target: "bevy_ui_js", error = %err, "cannot embed an entity"),
        },
        UiJsOp::CreateNode { id, tag } => {
            let entity = spawn_node_entity(commands, root_entity, id, tag, inbox);
            tree.nodes.insert(
                id,
                MountedNode {
                    entity,
                    tag,
                    class_name: String::new(),
                    class_style: UiJsStyle::default(),
                    inline_style: UiJsStyle::default(),
                    text_look: TextLook::default(),
                    applied: AppliedStyleComponents::default(),
                },
            );
            apply_text_look(commands, theme, tree, id);
        }
        UiJsOp::RemoveNode { id } => {
            if let Some(entity) = tree.remove_subtree(id)
                && let Ok(mut ec) = commands.get_entity(entity)
            {
                ec.try_remove::<ChildOf>();
                removed.push(entity);
            }
        }
        UiJsOp::AppendChild { parent, child } => {
            attach_node(commands, theme, tree, removed, parent, child, None);
        }
        UiJsOp::InsertBefore {
            parent,
            child,
            before,
        } => {
            attach_node(commands, theme, tree, removed, parent, child, Some(before));
        }
        UiJsOp::SetText { id, text } => {
            if let Some(node) = tree.nodes.get(&id) {
                let mut ec = commands.entity(node.entity);
                if node.tag == UiJsTag::TextSpan {
                    ec.insert(TextSpan::new(text));
                } else {
                    ec.insert(Text::new(text));
                }
            }
        }
        UiJsOp::SetClass { id, class_name } => {
            if let Some(node) = tree.nodes.get_mut(&id) {
                node.class_name = class_name;
                apply_classes(theme, node, &mut tree.unknown_classes);
                apply_style(commands, theme, tree, id);
            }
        }
        UiJsOp::SetStyle { id, style } => {
            if let Some(node) = tree.nodes.get_mut(&id) {
                node.inline_style = *style;
                apply_style(commands, theme, tree, id);
            }
        }
        UiJsOp::SetDisabled { id, disabled } => {
            if let Some(node) = tree.nodes.get(&id) {
                let mut ec = commands.entity(node.entity);
                if disabled {
                    ec.insert(InteractionDisabled);
                } else {
                    ec.remove::<InteractionDisabled>();
                }
            }
        }
        UiJsOp::SetValue { id, value } => {
            if let Some(node) = tree.nodes.get(&id) {
                commands
                    .entity(node.entity)
                    .entry::<EditableText>()
                    .and_modify(move |mut field| {
                        field.editor.set_text(&value);
                        // Keys that were pressed in the meantime come after the new text.
                        field.pending_edits.insert(0, TextEdit::TextEnd(false));
                    });
            }
        }
        UiJsOp::SetPlaceholder { id, placeholder } => {
            if let Some(node) = tree.nodes.get(&id) {
                commands
                    .entity(node.entity)
                    .insert(Placeholder::new(placeholder));
            }
        }
        UiJsOp::SetMaxLines { id, max_lines } => {
            if let Some(node) = tree.nodes.get(&id) {
                commands
                    .entity(node.entity)
                    .insert(ScriptTextArea { max_lines });
            }
        }
        UiJsOp::AutoFocus { id } => {
            if let Some(node) = tree.nodes.get(&id) {
                commands.entity(node.entity).insert(AutoFocus);
            }
        }
        UiJsOp::StickToEnd { id } => {
            if let Some(node) = tree.nodes.get(&id) {
                commands.entity(node.entity).insert(StickToEnd::default());
            }
        }
        UiJsOp::ScrollIntoView { id } => {
            if let Some(node) = tree.nodes.get(&id) {
                commands.entity(node.entity).insert(PendingScrollIntoView);
            }
        }
        UiJsOp::ScrollToEnd { id } => {
            if let Some(node) = tree.nodes.get(&id) {
                commands.entity(node.entity).queue(scroll_to_end);
            }
        }
        UiJsOp::SetItemCount { id, count } => {
            if let Some(node) = tree.nodes.get(&id) {
                commands
                    .entity(node.entity)
                    .entry::<List>()
                    .and_modify(move |mut list| list.set_count(count));
            }
        }
        UiJsOp::ScrollToItem { id, index } => {
            if let Some(node) = tree.nodes.get(&id) {
                commands
                    .entity(node.entity)
                    .entry::<List>()
                    .and_modify(move |mut list| list.scroll_to(index));
            }
        }
        UiJsOp::SetChecked { id, checked } => {
            if let Some(node) = tree.nodes.get(&id) {
                let mut ec = commands.entity(node.entity);
                if checked {
                    ec.insert(Checked);
                } else {
                    ec.remove::<Checked>();
                }
            }
        }
        UiJsOp::SetSlider {
            id,
            min,
            max,
            step,
            value,
        } => {
            if let Some(node) = tree.nodes.get(&id) {
                let mut ec = commands.entity(node.entity);
                ec.insert((SliderRange::new(min, max), SliderValue(value)));
                if let Some(step) = step {
                    ec.insert(SliderStep(step));
                } else {
                    ec.insert(SliderStep::default());
                }
            }
        }
    }
}

/// Puts `child` into `parent`, in front of `before` or at the end.
///
/// If `parent` is gone, `child` is removed too, because a node without a parent would show up as a
/// view of its own.
fn attach_node(
    commands: &mut Commands,
    theme: &ResolvedTheme,
    tree: &mut MountedTree,
    removed: &mut Vec<Entity>,
    parent: UiJsNodeId,
    child: UiJsNodeId,
    before: Option<UiJsNodeId>,
) {
    let Some(child_entity) = tree.entity(child) else {
        return;
    };
    if let Some(parent_entity) = tree.entity(parent) {
        let index = tree.attach(parent, child, before);
        // Other views can be in the same entity, so its end can be further back.
        let index = before.map_or(usize::MAX, |_| index);
        commands
            .entity(parent_entity)
            .insert_child(index, child_entity);
        if tree.is_text_span(child) {
            apply_text_look(commands, theme, tree, child);
        }
    } else {
        tree.remove_subtree(child);
        removed.push(child_entity);
    }
}

fn spawn_node_entity(
    commands: &mut Commands,
    root_entity: Entity,
    id: UiJsNodeId,
    tag: UiJsTag,
    inbox: &UiJsEventInbox,
) -> Entity {
    match tag {
        UiJsTag::Fragment => commands.spawn(GhostNode).id(),
        UiJsTag::List => commands.spawn((GhostNode, List::new(root_entity, id))).id(),
        UiJsTag::View => commands.spawn(Node::default()).id(),
        UiJsTag::Text => commands
            .spawn((Node::default(), Text::new(String::new())))
            .id(),
        UiJsTag::TextSpan => commands.spawn(TextSpan::default()).id(),
        UiJsTag::Scroll => commands
            .spawn((
                Node {
                    overflow: Overflow::scroll_y(),
                    ..Default::default()
                },
                ScrollArea,
            ))
            .id(),
        UiJsTag::SliderThumb => commands.spawn((Node::default(), SliderThumb)).id(),
        UiJsTag::Button => {
            let inbox = inbox.clone();
            commands
                .spawn((
                    Node::default(),
                    Button,
                    observe(move |_activate: On<Activate>| {
                        inbox.push(root_entity, UiJsEvent::Press { id });
                    }),
                ))
                .id()
        }
        UiJsTag::Input | UiJsTag::TextArea => {
            let mut field = commands.spawn((
                Node::default(),
                TextLayout::linebreak(default_line_break(tag)),
                script_input(root_entity, id),
            ));
            if tag == UiJsTag::TextArea {
                field.insert(ScriptTextArea::default());
            }
            field.id()
        }
        UiJsTag::Checkbox => {
            let inbox = inbox.clone();
            commands
                .spawn((
                    Node::default(),
                    Checkbox,
                    observe(move |change: On<ValueChange<bool>>| {
                        let value = change.value;
                        inbox.push(root_entity, UiJsEvent::ChangeBool { id, value });
                    }),
                ))
                .id()
        }
        UiJsTag::Slider => {
            let inbox = inbox.clone();
            commands
                .spawn((
                    Node::default(),
                    Slider::default(),
                    SliderRange::new(0.0, 1.0),
                    SliderValue(0.0),
                    observe(move |change: On<ValueChange<f32>>| {
                        let value = change.value;
                        inbox.push(root_entity, UiJsEvent::ChangeNumber { id, value });
                    }),
                ))
                .id()
        }
    }
}

/// Marks a node that a script wants to be seen, until the next layout.
#[derive(Component)]
struct PendingScrollIntoView;

/// Runs after the layout, because only that knows where a new node is.
fn scroll_into_view(nodes: Query<Entity, With<PendingScrollIntoView>>, mut commands: Commands) {
    for node in &nodes {
        commands.entity(node).remove::<PendingScrollIntoView>();
        commands.trigger(ScrollIntoView::new(node));
    }
}

fn scroll_to_end(mut view: EntityWorldMut) {
    let Some(node) = view.get::<ComputedNode>() else {
        return;
    };
    let end = node.max_scroll_position().y * node.inverse_scale_factor();
    if let Some(mut position) = view.get_mut::<ScrollPosition>() {
        position.y = end;
    }
    if let Some(mut stick_to_end) = view.get_mut::<StickToEnd>() {
        stick_to_end.is_at_end = true;
    }
}

/// Gives all nodes of `tree` the style that they have with `theme`.
fn apply_theme(commands: &mut Commands, theme: &ResolvedTheme, tree: &mut MountedTree) {
    for node in tree.nodes.values_mut() {
        apply_classes(theme, node, &mut tree.unknown_classes);
    }
    let ids: Vec<UiJsNodeId> = tree.nodes.keys().copied().collect();
    for id in ids {
        apply_style(commands, theme, tree, id);
    }
}

/// Finds out what style the classes of `node` stand for. Warns once about each class without a
/// meaning, such as one with a typo.
fn apply_classes(
    theme: &ResolvedTheme,
    node: &mut MountedNode,
    unknown_classes: &mut HashSet<String>,
) {
    node.class_style = parse_tailwind_classes(&node.class_name, theme, |class| {
        if !unknown_classes.contains(class) {
            warn!(target: "bevy_ui_js", class, "a view has an unknown class");
            unknown_classes.insert(class.into());
        }
    });
}

fn apply_style(
    commands: &mut Commands,
    theme: &ResolvedTheme,
    tree: &mut MountedTree,
    id: UiJsNodeId,
) {
    let Some(node) = tree.nodes.get_mut(&id) else {
        return;
    };
    match node.tag {
        UiJsTag::Fragment | UiJsTag::List => return,
        UiJsTag::TextSpan => {}
        _ => apply_box_style(commands, node),
    }
    apply_text_look(commands, theme, tree, id);
}

/// Gives the node `id` the color and the font of its text, if it has any, and so do all parts inside
/// it that have none of their own.
fn apply_text_look(
    commands: &mut Commands,
    theme: &ResolvedTheme,
    tree: &mut MountedTree,
    id: UiJsNodeId,
) {
    let around = tree
        .parents
        .get(&id)
        .and_then(|parent| tree.nodes.get(parent))
        .map(|parent| parent.text_look);
    let Some(node) = tree.nodes.get_mut(&id).filter(|node| node.tag.has_text()) else {
        return;
    };
    let around = around
        .filter(|_| node.tag == UiJsTag::TextSpan)
        .unwrap_or_default();
    let style = node.style();
    let look = TextLook {
        color: style.color.or(around.color),
        font_size: style.font_size.or(around.font_size),
        font_weight: style.font_weight.or(around.font_weight),
        font_style: style.font_style.or(around.font_style),
    };
    node.text_look = look;

    let mut ec = commands.entity(node.entity);
    let default_color = match theme.color_scheme() {
        ColorScheme::Light => Color::BLACK,
        ColorScheme::Dark => Color::WHITE,
    };
    ec.insert(TextColor(look.color.map_or(default_color, to_color)));

    if look.font_size.is_some() || look.font_weight.is_some() || look.font_style.is_some() {
        let mut font = TextFont::default();
        if let Some(size) = look.font_size {
            font.font_size = FontSize::Px(size);
        }
        if let Some(weight) = look.font_weight {
            font.weight = FontWeight(weight);
        }
        if let Some(UiJsFontStyle::Italic) = look.font_style {
            font.style = FontStyle::Italic;
        }
        ec.insert(font);
        node.applied.text_font = true;
    } else if node.applied.text_font {
        ec.insert(TextFont::default());
        node.applied.text_font = false;
    }

    for child in tree.children.get(&id).cloned().unwrap_or_default() {
        if tree.is_text_span(child) {
            apply_text_look(commands, theme, tree, child);
        }
    }
}

/// Applies everything of a style except the color and the font of its text.
fn apply_box_style(commands: &mut Commands, node: &mut MountedNode) {
    let style = node.style();
    let mut ui_node = Node::default();
    if node.tag == UiJsTag::Scroll {
        ui_node.overflow = Overflow::scroll_y();
    }
    if style.hidden == Some(true) {
        ui_node.display = Display::None;
    } else if let Some(display) = style.display {
        ui_node.display = match display {
            UiJsDisplay::Flex => Display::Flex,
            UiJsDisplay::Grid => Display::Grid,
            UiJsDisplay::Block => Display::Block,
            UiJsDisplay::None => Display::None,
        };
    }
    if let Some(pos) = style.position {
        ui_node.position_type = match pos {
            UiJsPosition::Relative => PositionType::Relative,
            UiJsPosition::Absolute => PositionType::Absolute,
        };
    }
    if let Some(top) = style.inset.top {
        ui_node.top = to_val(top);
    }
    if let Some(right) = style.inset.right {
        ui_node.right = to_val(right);
    }
    if let Some(bottom) = style.inset.bottom {
        ui_node.bottom = to_val(bottom);
    }
    if let Some(left) = style.inset.left {
        ui_node.left = to_val(left);
    }
    if let Some(ox) = style.overflow_x {
        ui_node.overflow.x = to_overflow_axis(ox);
    }
    if let Some(oy) = style.overflow_y {
        ui_node.overflow.y = to_overflow_axis(oy);
    }
    if let Some(cols) = style.grid_columns
        && cols > 0
    {
        ui_node.grid_template_columns = RepeatedGridTrack::flex(cols, 1.0);
    }
    if let Some(dir) = style.flex_direction {
        ui_node.flex_direction = match dir {
            UiJsFlexDirection::Row => FlexDirection::Row,
            UiJsFlexDirection::Column => FlexDirection::Column,
            UiJsFlexDirection::RowReverse => FlexDirection::RowReverse,
            UiJsFlexDirection::ColumnReverse => FlexDirection::ColumnReverse,
        };
    }
    if let Some(wrap) = style.flex_wrap {
        ui_node.flex_wrap = if wrap {
            FlexWrap::Wrap
        } else {
            FlexWrap::NoWrap
        };
    }
    if let Some(grow) = style.flex_grow {
        ui_node.flex_grow = grow;
    }
    if let Some(shrink) = style.flex_shrink {
        ui_node.flex_shrink = shrink;
    }
    if let Some(align) = style.align_items {
        ui_node.align_items = match align {
            UiJsAlign::Start => AlignItems::FlexStart,
            UiJsAlign::Center => AlignItems::Center,
            UiJsAlign::End => AlignItems::FlexEnd,
            UiJsAlign::Stretch => AlignItems::Stretch,
            UiJsAlign::Baseline => AlignItems::Baseline,
        };
    }
    if let Some(align) = style.align_self {
        ui_node.align_self = match align {
            UiJsAlign::Start => AlignSelf::FlexStart,
            UiJsAlign::Center => AlignSelf::Center,
            UiJsAlign::End => AlignSelf::FlexEnd,
            UiJsAlign::Stretch => AlignSelf::Stretch,
            UiJsAlign::Baseline => AlignSelf::Baseline,
        };
    }
    if let Some(justify) = style.justify_content {
        ui_node.justify_content = match justify {
            UiJsJustify::Start => JustifyContent::FlexStart,
            UiJsJustify::Center => JustifyContent::Center,
            UiJsJustify::End => JustifyContent::FlexEnd,
            UiJsJustify::SpaceBetween => JustifyContent::SpaceBetween,
            UiJsJustify::SpaceAround => JustifyContent::SpaceAround,
            UiJsJustify::SpaceEvenly => JustifyContent::SpaceEvenly,
        };
    }
    if let Some(gap) = style.gap {
        let val = to_val(gap);
        ui_node.row_gap = val;
        ui_node.column_gap = val;
    }
    if let Some(row_gap) = style.row_gap {
        ui_node.row_gap = to_val(row_gap);
    }
    if let Some(col_gap) = style.column_gap {
        ui_node.column_gap = to_val(col_gap);
    }
    if let Some(w) = style.width {
        ui_node.width = to_val(w);
    }
    if let Some(h) = style.height {
        ui_node.height = to_val(h);
    }
    if let Some(w) = style.min_width {
        ui_node.min_width = to_val(w);
    }
    if let Some(h) = style.min_height {
        ui_node.min_height = to_val(h);
    }
    if let Some(w) = style.max_width {
        ui_node.max_width = to_val(w);
    }
    if let Some(h) = style.max_height {
        ui_node.max_height = to_val(h);
    }
    ui_node.padding = to_rect(&style.padding);
    ui_node.margin = to_rect(&style.margin);
    ui_node.border = to_rect(&style.border_width);
    if let Some(radius) = style.border_radius {
        ui_node.border_radius = BorderRadius::all(Val::Px(radius));
    }

    let mut ec = commands.entity(node.entity);
    ec.insert(ui_node);

    if let Some(z) = style.z_index {
        ec.insert(ZIndex(z));
        node.applied.z_index = true;
    } else if node.applied.z_index {
        ec.remove::<ZIndex>();
        node.applied.z_index = false;
    }

    if let Some(bg) = style.background_color {
        ec.insert(BackgroundColor(to_color(bg)));
        node.applied.background_color = true;
    } else if node.applied.background_color {
        ec.remove::<BackgroundColor>();
        node.applied.background_color = false;
    }

    if let Some(border) = style.border_color {
        ec.insert(BorderColor::all(to_color(border)));
        node.applied.border_color = true;
    } else if node.applied.border_color {
        ec.remove::<BorderColor>();
        node.applied.border_color = false;
    }

    let is_text_layout_set =
        style.text_align.is_some() || style.word_break.is_some() || style.white_space.is_some();
    if is_text_layout_set || node.applied.text_layout {
        let justify = match style.text_align {
            Some(UiJsTextAlign::Left) => Justify::Left,
            Some(UiJsTextAlign::Center) => Justify::Center,
            Some(UiJsTextAlign::Right) => Justify::Right,
            Some(UiJsTextAlign::Justify) => Justify::Justified,
            None => Justify::default(),
        };
        let linebreak = match (style.white_space, style.word_break) {
            (Some(UiJsWhiteSpace::Nowrap), _) => LineBreak::NoWrap,
            (_, Some(UiJsWordBreak::Normal)) => LineBreak::WordBoundary,
            (_, Some(UiJsWordBreak::BreakWord)) => LineBreak::WordOrCharacter,
            (_, Some(UiJsWordBreak::BreakAll)) => LineBreak::AnyCharacter,
            (_, None) => default_line_break(node.tag),
        };
        ec.insert(TextLayout { justify, linebreak });
        node.applied.text_layout = is_text_layout_set;
    }
}

/// Returns how the text of a node wraps if its style does not say it.
fn default_line_break(tag: UiJsTag) -> LineBreak {
    match tag {
        UiJsTag::Input => LineBreak::NoWrap,
        // The end of a long word must not be out of sight.
        UiJsTag::TextArea => LineBreak::WordOrCharacter,
        _ => LineBreak::default(),
    }
}

fn to_overflow_axis(ov: UiJsOverflow) -> OverflowAxis {
    match ov {
        UiJsOverflow::Visible => OverflowAxis::Visible,
        UiJsOverflow::Clip => OverflowAxis::Clip,
        UiJsOverflow::Hidden => OverflowAxis::Hidden,
        UiJsOverflow::Scroll => OverflowAxis::Scroll,
    }
}

fn to_val(len: UiJsLength) -> Val {
    match len {
        UiJsLength::Auto => Val::Auto,
        UiJsLength::Px(px) => Val::Px(px),
        UiJsLength::Percent(pct) => Val::Percent(pct),
    }
}

fn to_rect(edges: &UiJsEdges) -> UiRect {
    UiRect {
        top: edges.top.map_or(Val::Px(0.0), to_val),
        right: edges.right.map_or(Val::Px(0.0), to_val),
        bottom: edges.bottom.map_or(Val::Px(0.0), to_val),
        left: edges.left.map_or(Val::Px(0.0), to_val),
    }
}

fn to_color(rgba: [f32; 4]) -> Color {
    Color::srgba(rgba[0], rgba[1], rgba[2], rgba[3])
}
