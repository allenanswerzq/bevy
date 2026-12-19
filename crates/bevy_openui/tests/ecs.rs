//! End-to-end Bevy ECS tests for `OpenUiPlugin`, keyed streaming reconciliation,
//! two-way `$state` bindings, `Query` tool calls, and `OpenUiActionEvent`.

use bevy_app::App;
use bevy_ecs::{
    entity::Entity,
    observer::On,
    query::With,
    resource::Resource,
    system::{Query, ResMut},
};
use bevy_openui::{
    OpenUiActionEvent, OpenUiDiagnostics, OpenUiPlugin, OpenUiSurface, OpenUiToolCall, OpenUiValue,
};
use bevy_ui::{widget::Text, Checked, Node};
use bevy_ui_widgets::{Activate, Button, Checkbox, Slider, SliderValue, ValueChange};

#[derive(Resource, Default)]
struct RecordedEvents {
    actions: Vec<(String, String)>,
    tool_calls: Vec<(String, OpenUiValue)>,
}

#[test]
fn streaming_reconciler_reuses_entities_and_handles_actions_tools_and_bindings() {
    let mut app = App::new();
    app.init_resource::<RecordedEvents>()
        .add_plugins(OpenUiPlugin)
        .add_observer(
            |call: On<OpenUiToolCall>,
             mut recorded: ResMut<RecordedEvents>,
             mut surfaces: Query<&mut OpenUiSurface>| {
                recorded
                    .tool_calls
                    .push((call.tool.clone(), call.args.clone()));
                if let Ok(mut surface) = surfaces.get_mut(call.entity) {
                    let days = call
                        .args
                        .as_object()
                        .and_then(|o| o.get("days"))
                        .and_then(OpenUiValue::as_str)
                        .unwrap_or("7");
                    let revenue = if days == "30" { 95000 } else { 24000 };
                    surface.complete_tool_call(
                        call.call_id,
                        Ok(OpenUiValue::from_json(
                            &serde_json::json!({ "revenue": revenue }),
                        )),
                    );
                }
            },
        )
        .add_observer(
            |action: On<OpenUiActionEvent>, mut recorded: ResMut<RecordedEvents>| {
                recorded
                    .actions
                    .push((action.action_type.clone(), action.message.clone()));
            },
        );

    let surface_entity = app
        .world_mut()
        .spawn((Node::default(), OpenUiSurface::streaming()))
        .id();

    // Stream chunk 1: skeleton + partial header.
    app.world_mut()
        .get_mut::<OpenUiSurface>(surface_entity)
        .unwrap()
        .push_chunk(
            "$days = \"7\"\n\
             $live = false\n\
             $volume = 25\n\
             root = Stack([title, kpi, toggle, vol, btn])\n\
             title = Text(\"Rev",
        );
    app.update();

    let texts_chunk1: Vec<(Entity, String)> = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .map(|(e, t)| (e, t.0.clone()))
        .collect();
    let title_entity = texts_chunk1
        .iter()
        .find_map(|(e, s)| (s == "Rev").then_some(*e))
        .expect("partial streamed header text should render immediately");

    // Stream chunk 2 + finish: completes title, adds Metric, Checkbox, Slider, Button, Query!
    {
        let mut surface = app
            .world_mut()
            .get_mut::<OpenUiSurface>(surface_entity)
            .unwrap();
        surface.push_chunk(
            "enue\")\n\
             stats = Query(\"metrics\", { days: $days }, { revenue: 0 })\n\
             kpi = Metric(\"Revenue\", stats.revenue)\n\
             toggle = Checkbox(\"live\", \"Auto refresh\", $live)\n\
             vol = Slider(\"volume\", 0, 100, $volume, 5, \"Volume\")\n\
             btn = Button(\"30d\", Action([@Set($days, \"30\"), @ToAssistant(\"Switched to 30d\")]))\n",
        );
        surface.finish_stream();
    }
    // Frame 2: finishes stream -> triggers Query -> observer replies synchronously via complete_tool_call.
    app.update();
    // Frame 3: processes tool response and patches Metric entity.
    app.update();

    // Title entity MUST be the exact same Entity (patched in place without respawn!).
    assert_eq!(
        app.world().get::<Text>(title_entity).map(|t| t.0.as_str()),
        Some("Revenue")
    );
    assert!(app
        .world()
        .get::<OpenUiDiagnostics>(surface_entity)
        .unwrap()
        .errors
        .is_empty());
    let all_texts: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|t| t.0.clone())
        .collect();
    assert!(
        all_texts.iter().any(|t| t == "24000"),
        "expected query revenue 24000, got {all_texts:?}"
    );

    // Click Button -> @Set($days, "30") re-fetches Query(days="30") -> 95000, plus emits OpenUiActionEvent!
    let btn_entity = app
        .world_mut()
        .query_filtered::<Entity, With<Button>>()
        .single(app.world())
        .unwrap();
    app.world_mut().trigger(Activate { entity: btn_entity });
    app.update();
    app.update();

    let updated_texts: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|t| t.0.clone())
        .collect();
    assert!(
        updated_texts.iter().any(|t| t == "95000"),
        "expected refetched revenue 95000, got {updated_texts:?}"
    );
    let recorded = app.world().resource::<RecordedEvents>();
    assert_eq!(recorded.tool_calls.len(), 2);
    assert_eq!(
        recorded.actions,
        vec![(
            String::from("continue_conversation"),
            String::from("Switched to 30d")
        )]
    );

    // Toggle Checkbox & drag Slider -> two-way `$state` updates Checked & SliderValue!
    let cb = app
        .world_mut()
        .query_filtered::<Entity, With<Checkbox>>()
        .single(app.world())
        .unwrap();
    let slider = app
        .world_mut()
        .query_filtered::<Entity, With<Slider>>()
        .single(app.world())
        .unwrap();
    app.world_mut().trigger(ValueChange {
        source: cb,
        value: true,
        is_final: true,
    });
    app.world_mut().trigger(ValueChange {
        source: slider,
        value: 80.0f32,
        is_final: true,
    });
    app.update();

    assert!(app.world().get::<Checked>(cb).is_some());
    assert_eq!(
        app.world().get::<SliderValue>(slider),
        Some(&SliderValue(80.0))
    );

    // Incremental edit patch updates only `title` while reusing the same Entity!
    app.world_mut()
        .get_mut::<OpenUiSurface>(surface_entity)
        .unwrap()
        .apply_patch("title = Text(\"Monthly Revenue\")");
    app.update();
    assert_eq!(
        app.world().get::<Text>(title_entity).map(|t| t.0.as_str()),
        Some("Monthly Revenue")
    );
}
