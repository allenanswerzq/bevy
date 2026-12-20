//! End-to-end tests for TSX, fine-grained signals, Tailwind, and Bevy ECS reconciliation.

use bevy_app::App;
use bevy_ecs::{entity::Entity, hierarchy::Children, query::With, world::World};
use bevy_js::{JsImportMap, JsModule, JsPlugin, JsRuntime, JsRuntimeSettings};
use bevy_text::{Justify, TextLayout};
use bevy_ui::{
    widget::Text, BackgroundColor, BorderColor, Checked, Display, GhostNode, InteractionDisabled,
    Node, Overflow, PositionType, Val, ZIndex,
};
use bevy_ui_js::{JsUiPlugin, UiJsEvent, UiJsExtension, UiJsOp, UiJsRoot, UiJsTag};
use bevy_ui_widgets::{
    Activate, Button, Checkbox, Slider, SliderRange, SliderThumb, SliderValue, ValueChange,
};

/// Collects visible leaf `Text` values in exact layout order, flattening
/// `GhostNode` slots identically to Bevy's UI layout tree.
fn collect_leaf_texts(world: &World, entity: Entity, out: &mut Vec<(Entity, String)>) {
    if world.get::<GhostNode>(entity).is_none()
        && let Some(text) = world.get::<Text>(entity)
    {
        out.push((entity, text.0.clone()));
    }
    if let Some(children) = world.get::<Children>(entity) {
        for child in children.iter() {
            collect_leaf_texts(world, *child, out);
        }
    }
}

#[test]
fn tsx_signals_emit_minimal_fine_grained_ops() {
    let mut import_map = JsImportMap::default();
    UiJsExtension::register_imports(&mut import_map);

    let rt = JsRuntime::with_import_map("counter.tsx", JsRuntimeSettings::default(), import_map)
        .unwrap();
    rt.install_extension(&UiJsExtension).unwrap();
    rt.load_module(JsModule::name("counter.tsx").from_source(
        r#"
        import { mount, signal, View, Text, Button } from "bevy/ui";

        function App() {
          const count = signal(0);
          return (
            <View className="flex flex-col gap-4 p-6 bg-slate-900">
              <Text className="text-xl font-bold text-white">Count: {count}</Text>
              <Button className="px-4 py-2 bg-sky-500 rounded-lg" onPress={() => count.update((n) => n + 1)}>
                <Text>+1</Text>
              </Button>
            </View>
          );
        }
        mount(App);
        "#,
    ))
    .unwrap();

    let initial_ops = UiJsExtension::drain_ops(&rt);
    let button_id = initial_ops
        .iter()
        .find_map(|op| match op {
            UiJsOp::CreateNode {
                id,
                tag: UiJsTag::Button,
            } => Some(*id),
            _ => None,
        })
        .expect("button node created");

    // Clicking the button should emit ONLY one SetText op—no recreated nodes!
    UiJsExtension::dispatch_event(&rt, &UiJsEvent::Press { id: button_id }).unwrap();
    let update_ops = UiJsExtension::drain_ops(&rt);
    assert_eq!(
        update_ops.len(),
        1,
        "expected 1 fine-grained op, got {update_ops:?}"
    );
    assert!(matches!(
        &update_ops[0],
        UiJsOp::SetText { text, .. } if text == "Count: 1"
    ));
}

#[test]
fn ecs_plugin_mounts_tsx_and_updates_bevy_ui_entities_on_button_and_slider_events() {
    let mut app = App::new();
    app.add_plugins((JsPlugin::default(), JsUiPlugin));

    app.world_mut().spawn((
        Node::default(),
        UiJsRoot,
        JsModule::name("dashboard.tsx").from_source(
            r#"
            import { mount, signal, View, Text, Button, Slider } from "bevy/ui";

            function App() {
              const count = signal(0);
              const speed = signal(2.0);
              return (
                <View className="flex flex-col gap-4 p-6 bg-slate-900 rounded-xl">
                  <Text className="text-2xl font-bold text-white">Count: {count} / Speed: {speed}</Text>
                  <Button className="px-4 py-2 bg-emerald-500 rounded-lg" onPress={() => count.set(count() + 1)}>
                    <Text>Inc</Text>
                  </Button>
                  <Slider min={0} max={10} step={0.5} value={speed} onChange={(v) => speed.set(v)} />
                </View>
              );
            }
            mount(App);
            "#,
        ),
    ));

    // Frame 1: JsModule loads and PostUpdate spawns real Bevy UI entities.
    app.update();

    let mut text_query = app.world_mut().query::<&Text>();
    let texts: Vec<String> = text_query.iter(app.world()).map(|t| t.0.clone()).collect();
    assert!(
        texts.iter().any(|t| t == "Count: 0 / Speed: 2"),
        "unexpected texts: {texts:?}"
    );

    // BackgroundColor from Tailwind `bg-slate-900` was applied to the root View.
    let bg_count = app
        .world_mut()
        .query::<&BackgroundColor>()
        .iter(app.world())
        .count();
    assert!(bg_count >= 2);

    // Trigger Bevy's native `Activate` event on the spawned `Button` entity.
    let button_entity = app
        .world_mut()
        .query_filtered::<Entity, With<Button>>()
        .single(app.world())
        .unwrap();
    app.world_mut().trigger(Activate {
        entity: button_entity,
    });

    // Trigger Bevy's native `ValueChange<f32>` event on the spawned `Slider` entity.
    let slider_entity = app
        .world_mut()
        .query_filtered::<Entity, With<Slider>>()
        .single(app.world())
        .unwrap();
    app.world_mut().trigger(ValueChange {
        source: slider_entity,
        value: 7.5f32,
        is_final: true,
    });

    // Frame 2: Update dispatches events into JS signals -> PostUpdate patches Bevy Text & SliderValue!
    app.update();

    let updated_texts: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|t| t.0.clone())
        .collect();
    assert!(
        updated_texts.iter().any(|t| t == "Count: 1 / Speed: 7.5"),
        "expected updated reactive text, got {updated_texts:?}"
    );
    assert_eq!(
        app.world().get::<SliderValue>(slider_entity),
        Some(&SliderValue(7.5))
    );
}

#[test]
fn glitch_free_memo_batch_untrack_and_peek_avoid_redundant_runs() {
    let mut import_map = JsImportMap::default();
    UiJsExtension::register_imports(&mut import_map);

    let rt = JsRuntime::with_import_map("signals.tsx", JsRuntimeSettings::default(), import_map)
        .unwrap();
    rt.install_extension(&UiJsExtension).unwrap();
    rt.load_module(JsModule::name("signals.tsx").from_source(
        r#"
        import { signal, memo, effect, batch, untrack } from "bevy/ui";

        const a = signal(1);
        const b = signal(10);
        const doubled = memo(() => a() * 2);
        const isPositive = memo(() => a() > 0);

        const diamondLog: string[] = [];
        let posRuns = 0;
        let batchRuns = 0;
        let untrackRuns = 0;

        // Diamond dependency: reads both `a` and `doubled` (which depends on `a`).
        effect(() => {
          diamondLog.push(`${a()}:${doubled()}`);
        });

        // Memo whose boolean result stays `true` when `a` changes from 1 -> 2 -> 5.
        effect(() => {
          isPositive();
          posRuns += 1;
        });

        // Batched multi-signal update should flush once.
        effect(() => {
          void a();
          void b();
          batchRuns += 1;
        });

        // `untrack` & `peek` must not register subscriptions.
        effect(() => {
          untrack(() => a());
          b.peek();
          untrackRuns += 1;
        });

        a.set(2);
        batch(() => {
          a.set(5);
          b.set(50);
        });
        a.set(-3);

        export const logJson = JSON.stringify(diamondLog);
        export const positiveRuns = posRuns;
        export const batchedRuns = batchRuns;
        export const untrackedRuns = untrackRuns;
        export const peekedDoubled = doubled.peek();
        "#,
    ))
    .unwrap();

    assert_eq!(
        rt.export::<String>("logJson").unwrap().as_deref(),
        Some(r#"["1:2","2:4","5:10","-3:-6"]"#)
    );
    // Initial run + single flip from true -> false when a = -3 (NOT on 1->2 or 2->5).
    assert_eq!(rt.export::<i32>("positiveRuns").unwrap(), Some(2));
    // Initial + a.set(2) + single batched (a=5,b=50) + a.set(-3) = 4 runs.
    assert_eq!(rt.export::<i32>("batchedRuns").unwrap(), Some(4));
    // Initial run only.
    assert_eq!(rt.export::<i32>("untrackedRuns").unwrap(), Some(1));
    assert_eq!(rt.export::<i32>("peekedDoubled").unwrap(), Some(-6));
}

#[test]
fn show_preserves_exact_sibling_order_and_skips_redundant_remounts() {
    let mut app = App::new();
    app.add_plugins((JsPlugin::default(), JsUiPlugin));

    let root = app
        .world_mut()
        .spawn((
            Node::default(),
            UiJsRoot,
            JsModule::name("show.tsx").from_source(
                r#"
                import { mount, signal, View, Text, Button, Show } from "bevy/ui";

                function App() {
                  const count = signal(0);
                  return (
                    <View>
                      <Text>Header</Text>
                      <Show when={() => count() > 0} fallback={<Text>Empty</Text>}>
                        <Text>Active: {count}</Text>
                      </Show>
                      <Text>Footer</Text>
                      <Button onPress={() => count.update((n) => n + 1)} />
                    </View>
                  );
                }
                mount(App);
                "#,
            ),
        ))
        .id();

    app.update();
    let mut leaves = Vec::new();
    collect_leaf_texts(app.world(), root, &mut leaves);
    let labels: Vec<&str> = leaves.iter().map(|(_, s)| s.as_str()).collect();
    assert_eq!(labels, vec!["Header", "Empty", "Footer"]);

    // Toggle 0 -> 1: Show mounts "Active: 1" strictly between Header and Footer.
    let btn = app
        .world_mut()
        .query_filtered::<Entity, With<Button>>()
        .single(app.world())
        .unwrap();
    app.world_mut().trigger(Activate { entity: btn });
    app.update();

    leaves.clear();
    collect_leaf_texts(app.world(), root, &mut leaves);
    let labels: Vec<&str> = leaves.iter().map(|(_, s)| s.as_str()).collect();
    assert_eq!(labels, vec!["Header", "Active: 1", "Footer"]);
    let active_entity_at_1 = leaves[1].0;

    // Toggle 1 -> 2: Show stays truthy, so the Text entity is reused in place!
    app.world_mut().trigger(Activate { entity: btn });
    app.update();

    leaves.clear();
    collect_leaf_texts(app.world(), root, &mut leaves);
    let labels: Vec<&str> = leaves.iter().map(|(_, s)| s.as_str()).collect();
    assert_eq!(labels, vec!["Header", "Active: 2", "Footer"]);
    assert_eq!(
        leaves[1].0, active_entity_at_1,
        "Show should not remount children when truthiness stays true"
    );
}

#[test]
fn keyed_for_reuses_entities_and_reorders_bevy_children_in_place() {
    let mut app = App::new();
    app.add_plugins((JsPlugin::default(), JsUiPlugin));

    let root = app
        .world_mut()
        .spawn((
            Node::default(),
            UiJsRoot,
            JsModule::name("for.tsx").from_source(
                r#"
                import { mount, signal, View, Text, Button, For } from "bevy/ui";

                function App() {
                  const step = signal(0);
                  const items = signal([
                    { id: 1, label: "A" },
                    { id: 2, label: "B" },
                    { id: 3, label: "C" },
                  ]);
                  const advance = () => {
                    const next = step() + 1;
                    step.set(next);
                    if (next === 1) {
                      items.set([
                        { id: 3, label: "C" },
                        { id: 1, label: "A" },
                        { id: 2, label: "B" },
                      ]);
                    } else {
                      items.set([
                        { id: 3, label: "C" },
                        { id: 2, label: "B" },
                        { id: 4, label: "D" },
                      ]);
                    }
                  };
                  return (
                    <View>
                      <Text>Top</Text>
                      <For each={items} key="id">
                        {(item) => <Text>{item.label}</Text>}
                      </For>
                      <Text>Bottom</Text>
                      <Button onPress={advance} />
                    </View>
                  );
                }
                mount(App);
                "#,
            ),
        ))
        .id();

    app.update();
    let mut leaves = Vec::new();
    collect_leaf_texts(app.world(), root, &mut leaves);
    assert_eq!(
        leaves.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
        vec!["Top", "A", "B", "C", "Bottom"]
    );
    let entity_a = leaves[1].0;
    let entity_b = leaves[2].0;
    let entity_c = leaves[3].0;

    let btn = app
        .world_mut()
        .query_filtered::<Entity, With<Button>>()
        .single(app.world())
        .unwrap();

    // Step 1: reorder [A, B, C] -> [C, A, B] without recreating any entity!
    app.world_mut().trigger(Activate { entity: btn });
    app.update();

    leaves.clear();
    collect_leaf_texts(app.world(), root, &mut leaves);
    assert_eq!(
        leaves.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
        vec!["Top", "C", "A", "B", "Bottom"]
    );
    assert_eq!(leaves[1].0, entity_c);
    assert_eq!(leaves[2].0, entity_a);
    assert_eq!(leaves[3].0, entity_b);

    // Step 2: remove A and append D -> [C, B, D], reusing C and B and despawning A.
    app.world_mut().trigger(Activate { entity: btn });
    app.update();

    leaves.clear();
    collect_leaf_texts(app.world(), root, &mut leaves);
    assert_eq!(
        leaves.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
        vec!["Top", "C", "B", "D", "Bottom"]
    );
    assert_eq!(leaves[1].0, entity_c);
    assert_eq!(leaves[2].0, entity_b);
    assert!(
        app.world().get_entity(entity_a).is_err(),
        "removed keyed item entity should be despawned"
    );
}

#[test]
fn scroll_preserves_overflow_and_reactive_style_cleanup_removes_dropped_components() {
    let mut app = App::new();
    app.add_plugins((JsPlugin::default(), JsUiPlugin));

    let root = app
        .world_mut()
        .spawn((
            Node::default(),
            UiJsRoot,
            JsModule::name("styles.tsx").from_source(
                r##"
                import { mount, signal, View, Scroll, Text, Button } from "bevy/ui";

                function App() {
                  const highlighted = signal(true);
                  return (
                    <View>
                      <Scroll
                        className={() =>
                          highlighted()
                            ? "p-4 bg-red-500 border border-white z-10"
                            : "p-2"
                        }
                      >
                        <Text
                          style={{
                            position: "absolute",
                            left: "50%",
                            paddingTop: 6,
                            textAlign: "center",
                            backgroundColor: "#0f0",
                          }}
                        >
                          Inside
                        </Text>
                      </Scroll>
                      <Button onPress={() => highlighted.set(false)} />
                    </View>
                  );
                }
                mount(App);
                "##,
            ),
        ))
        .id();

    app.update();

    let scroll_entity = app
        .world_mut()
        .query::<(Entity, &Node)>()
        .iter(app.world())
        .find_map(|(e, node)| (node.overflow == Overflow::scroll_y()).then_some(e))
        .expect("Scroll must preserve Overflow::scroll_y() after SetClass");
    assert!(app.world().get::<BackgroundColor>(scroll_entity).is_some());
    assert!(app.world().get::<BorderColor>(scroll_entity).is_some());
    assert_eq!(app.world().get::<ZIndex>(scroll_entity), Some(&ZIndex(10)));

    // Verify inline style properties on the Text child.
    let mut leaves = Vec::new();
    collect_leaf_texts(app.world(), root, &mut leaves);
    let text_entity = leaves[0].0;
    let text_node = app.world().get::<Node>(text_entity).unwrap();
    assert_eq!(text_node.position_type, PositionType::Absolute);
    assert_eq!(text_node.left, Val::Percent(50.0));
    assert_eq!(text_node.padding.top, Val::Px(6.0));
    assert_eq!(
        app.world()
            .get::<TextLayout>(text_entity)
            .map(|l| l.justify),
        Some(Justify::Center)
    );
    assert!(app.world().get::<BackgroundColor>(text_entity).is_some());

    // Drop bg/border/z classes reactively: components must be removed while scroll stays intact.
    let btn = app
        .world_mut()
        .query_filtered::<Entity, With<Button>>()
        .single(app.world())
        .unwrap();
    app.world_mut().trigger(Activate { entity: btn });
    app.update();

    assert_eq!(
        app.world().get::<Node>(scroll_entity).unwrap().overflow,
        Overflow::scroll_y()
    );
    assert!(app.world().get::<BackgroundColor>(scroll_entity).is_none());
    assert!(app.world().get::<BorderColor>(scroll_entity).is_none());
    assert!(app.world().get::<ZIndex>(scroll_entity).is_none());
}

#[test]
fn checkbox_slider_thumb_dynamic_children_and_hot_reload_work_end_to_end() {
    let mut app = App::new();
    app.add_plugins((JsPlugin::default(), JsUiPlugin));

    let root = app
        .world_mut()
        .spawn((
            Node::default(),
            UiJsRoot,
            JsModule::name("widgets.tsx").from_source(
                r#"
                import { mount, signal, View, Text, Checkbox, Slider, SliderThumb } from "bevy/ui";

                function App() {
                  const enabled = signal(false);
                  const limit = signal(10);
                  const level = signal(3);
                  return (
                    <View className="grid grid-cols-2 gap-4">
                      <Checkbox
                        checked={enabled}
                        onChange={(v) => {
                          enabled.set(v);
                          limit.set(v ? 20 : 10);
                        }}
                      />
                      <Slider
                        min={0}
                        max={limit}
                        value={level}
                        disabled={() => !enabled()}
                        onChange={(v) => level.set(v)}
                      >
                        <SliderThumb className="w-4 h-4 rounded-full bg-white" />
                      </Slider>
                      <View>
                        {() => (enabled() ? <Text>ON</Text> : <Text>OFF</Text>)}
                      </View>
                    </View>
                  );
                }
                mount(App);
                "#,
            ),
        ))
        .id();

    app.update();

    // Grid display applied.
    let has_grid = app
        .world_mut()
        .query::<&Node>()
        .iter(app.world())
        .any(|n| n.display == Display::Grid && n.grid_template_columns.len() == 1);
    assert!(has_grid);

    let checkbox = app
        .world_mut()
        .query_filtered::<Entity, With<Checkbox>>()
        .single(app.world())
        .unwrap();
    let slider = app
        .world_mut()
        .query_filtered::<Entity, With<Slider>>()
        .single(app.world())
        .unwrap();
    let thumb_count = app
        .world_mut()
        .query_filtered::<Entity, With<SliderThumb>>()
        .iter(app.world())
        .count();
    assert_eq!(thumb_count, 1);
    assert!(app.world().get::<Checked>(checkbox).is_none());
    assert!(app.world().get::<InteractionDisabled>(slider).is_some());
    assert_eq!(app.world().get::<SliderRange>(slider).unwrap().end(), 10.0);

    let mut leaves = Vec::new();
    collect_leaf_texts(app.world(), root, &mut leaves);
    assert_eq!(
        leaves.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
        vec!["OFF"]
    );

    // Toggle Checkbox via Bevy ValueChange<bool>: updates Checked, SliderRange, InteractionDisabled, and dynamic element child!
    app.world_mut().trigger(ValueChange {
        source: checkbox,
        value: true,
        is_final: true,
    });
    app.update();

    assert!(app.world().get::<Checked>(checkbox).is_some());
    assert!(app.world().get::<InteractionDisabled>(slider).is_none());
    assert_eq!(app.world().get::<SliderRange>(slider).unwrap().end(), 20.0);

    leaves.clear();
    collect_leaf_texts(app.world(), root, &mut leaves);
    assert_eq!(
        leaves.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
        vec!["ON"]
    );

    // Hot-reload JsModule: old widgets despawn cleanly and new UI mounts.
    app.world_mut()
        .entity_mut(root)
        .insert(JsModule::name("widgets.tsx").from_source(
            r#"
            import { mount, Text } from "bevy/ui";
            mount(() => <Text>Reloaded</Text>);
            "#,
        ));
    app.update();

    assert!(app.world().get_entity(checkbox).is_err());
    assert!(app.world().get_entity(slider).is_err());
    leaves.clear();
    collect_leaf_texts(app.world(), root, &mut leaves);
    assert_eq!(
        leaves.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
        vec!["Reloaded"]
    );
}
