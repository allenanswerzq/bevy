//! Flicker-free keyed ECS reconciler diffing an evaluated [`OpenUiElement`]
//! tree against mounted Bevy UI entities under an [`crate::OpenUiSurface`].

use alloc::{format, string::String, vec::Vec};

use bevy_ecs::{entity::Entity, system::Commands};
use bevy_platform::collections::{HashMap, HashSet};

use crate::{
    ecs::registry::{OpenUiInteractionQueue, OpenUiLibrary, OpenUiWidgetContext},
    lang::OpenUiElement,
};

/// Stable identity key for a mounted Bevy UI node inside one surface.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NodeKey(String);

struct ReconciledNode {
    root: Entity,
    content: Entity,
    component: String,
    last_element: OpenUiElement,
    /// Ordered child keys currently attached per slot container entity.
    slot_children: HashMap<&'static str, Vec<NodeKey>>,
}

/// Tracks all mounted Bevy UI entities owned by one [`crate::OpenUiSurface`].
#[derive(Default)]
pub(crate) struct ReconciledSurface {
    root_key: Option<NodeKey>,
    nodes: HashMap<NodeKey, ReconciledNode>,
}

impl ReconciledSurface {
    /// Reconciles `new_root` onto `surface_entity`, reusing existing entities
    /// whenever keys and component types match so focus, hover, and scroll stay intact.
    pub(crate) fn reconcile(
        &mut self,
        commands: &mut Commands,
        surface_entity: Entity,
        library: &OpenUiLibrary,
        interactions: &OpenUiInteractionQueue,
        new_root: Option<&OpenUiElement>,
    ) {
        let mut alive: HashSet<NodeKey> = HashSet::default();

        if let Some(root_el) = new_root {
            let key = NodeKey(format!(
                "root:{}:{}",
                root_el.statement_id.as_deref().unwrap_or("_"),
                root_el.component
            ));
            if let Some(entity) = self.reconcile_node(
                commands,
                surface_entity,
                library,
                interactions,
                &key,
                root_el,
                None,
                &mut alive,
            ) && self.root_key.as_ref() != Some(&key)
            {
                commands.entity(surface_entity).insert_child(0, entity);
                self.root_key = Some(key);
            }
        } else {
            self.root_key = None;
        }

        // Despawn every entity no longer present in the new tree.
        let stale_keys: Vec<NodeKey> = self
            .nodes
            .keys()
            .filter(|k| !alive.contains(*k))
            .cloned()
            .collect();
        for key in stale_keys {
            if let Some(node) = self.nodes.remove(&key)
                && let Ok(mut ec) = commands.get_entity(node.root)
            {
                ec.try_despawn();
            }
        }
    }

    /// Despawns all mounted entities when the owning surface is removed or despawned.
    pub(crate) fn despawn_all(&mut self, commands: &mut Commands) {
        for (_, node) in self.nodes.drain() {
            if let Ok(mut ec) = commands.get_entity(node.root) {
                ec.try_despawn();
            }
        }
        self.root_key = None;
    }

    fn reconcile_node(
        &mut self,
        commands: &mut Commands,
        surface_entity: Entity,
        library: &OpenUiLibrary,
        interactions: &OpenUiInteractionQueue,
        key: &NodeKey,
        element: &OpenUiElement,
        form_name: Option<&str>,
        alive: &mut HashSet<NodeKey>,
    ) -> Option<Entity> {
        let widget = library.widgets.get(&element.component)?;
        alive.insert(key.clone());

        let (root_entity, content_entity) = match self.nodes.get_mut(key) {
            Some(existing) if existing.component == element.component => {
                if existing.last_element.props != element.props
                    || existing.last_element.bindings != element.bindings
                {
                    let mut ctx = OpenUiWidgetContext {
                        commands,
                        surface: surface_entity,
                        form_name,
                        interactions,
                    };
                    widget.update(
                        &mut ctx,
                        existing.root,
                        existing.content,
                        &existing.last_element,
                        element,
                    );
                    existing.last_element = element.clone();
                }
                (existing.root, existing.content)
            }
            _ => {
                if let Some(old) = self.nodes.remove(key)
                    && let Ok(mut ec) = commands.get_entity(old.root)
                {
                    ec.try_despawn();
                }
                let mut ctx = OpenUiWidgetContext {
                    commands,
                    surface: surface_entity,
                    form_name,
                    interactions,
                };
                let spawned = widget.spawn(&mut ctx, element);
                let content = spawned.content.unwrap_or(spawned.root);
                self.nodes.insert(
                    key.clone(),
                    ReconciledNode {
                        root: spawned.root,
                        content,
                        component: element.component.clone(),
                        last_element: element.clone(),
                        slot_children: HashMap::default(),
                    },
                );
                (spawned.root, content)
            }
        };

        let next_form = widget.form_scope(element).or(form_name);
        let slots = widget.child_slots(root_entity, content_entity, element);

        for slot in slots {
            let mut seen_ids: HashMap<String, usize> = HashMap::default();
            let mut next_order: Vec<(NodeKey, Entity)> = Vec::with_capacity(slot.children.len());

            for (idx, child_el) in slot.children.iter().enumerate() {
                let base = child_el
                    .statement_id
                    .as_deref()
                    .map(|id| format!("s:{id}"))
                    .unwrap_or_else(|| format!("i:{idx}"));
                let occ = seen_ids.entry(base.clone()).or_insert(0);
                let child_key = NodeKey(format!(
                    "{}/{}/{}:{}:{}",
                    key.0, slot.slot_name, base, *occ, child_el.component
                ));
                *occ += 1;

                if let Some(child_entity) = self.reconcile_node(
                    commands,
                    surface_entity,
                    library,
                    interactions,
                    &child_key,
                    child_el,
                    next_form,
                    alive,
                ) {
                    next_order.push((child_key, child_entity));
                }
            }

            let prev_order = self
                .nodes
                .get(key)
                .and_then(|n| n.slot_children.get(slot.slot_name))
                .cloned()
                .unwrap_or_default();

            let next_keys: Vec<NodeKey> = next_order.iter().map(|(k, _)| k.clone()).collect();
            if prev_order != next_keys {
                for (idx, (_, child_entity)) in next_order.iter().enumerate() {
                    commands
                        .entity(slot.container)
                        .insert_child(idx, *child_entity);
                }
                if let Some(node) = self.nodes.get_mut(key) {
                    node.slot_children.insert(slot.slot_name, next_keys);
                }
            }
        }

        Some(root_entity)
    }
}
