//! Streams an `OpenUI` Lang 1.0 dashboard chunk-by-chunk into native Bevy UI
//! widgets via [`OpenUiPlugin`] and [`OpenUiSurface`], with live `Query(...)`
//! tool calls, `$state` interactivity, and `@ToAssistant` action events.
//!
//! Run with:
//! `cargo run --example openui_stream --features bevy_openui`

use bevy::{openui::prelude::*, prelude::*};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, OpenUiPlugin))
        .init_resource::<SimulatedStream>()
        .add_systems(Startup, setup)
        .add_systems(Update, pump_stream)
        .add_observer(handle_tool_call)
        .add_observer(handle_action)
        .run();
}

#[derive(Resource)]
struct SimulatedStream {
    timer: Timer,
    cursor: usize,
    done: bool,
}

impl Default for SimulatedStream {
    fn default() -> Self {
        Self {
            timer: Timer::from_seconds(0.03, TimerMode::Repeating),
            cursor: 0,
            done: false,
        }
    }
}

fn setup(mut commands: Commands) {
    commands.spawn(Camera2d);
    commands.spawn((
        Node {
            width: percent(100),
            height: percent(100),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            padding: UiRect::all(px(24)),
            ..default()
        },
        BackgroundColor(Color::srgb(0.02, 0.03, 0.06)),
        children![(
            Node {
                width: px(560),
                ..default()
            },
            OpenUiSurface::streaming(),
        )],
    ));
}

/// Feeds small token-like slices into [`OpenUiSurface`] to demonstrate live
/// progressive rendering without recreating already-mounted Bevy UI entities.
fn pump_stream(
    time: Res<Time>,
    mut stream: ResMut<SimulatedStream>,
    mut surfaces: Query<&mut OpenUiSurface>,
) {
    if stream.done || !stream.timer.tick(time.delta()).just_finished() {
        return;
    }
    let Ok(mut surface) = surfaces.single_mut() else {
        return;
    };
    let bytes = DASHBOARD_OUI.as_bytes();
    if stream.cursor < bytes.len() {
        let mut next = (stream.cursor + 18).min(bytes.len());
        while next < bytes.len() && !DASHBOARD_OUI.is_char_boundary(next) {
            next += 1;
        }
        surface.push_chunk(&DASHBOARD_OUI[stream.cursor..next]);
        stream.cursor = next;
    } else {
        surface.finish_stream();
        stream.done = true;
    }
}

/// Answers `Query("analytics", { days: $days }, ...)` whenever streaming finishes
/// or the user switches the `$days` timeframe button.
fn handle_tool_call(call: On<OpenUiToolCall>, mut surfaces: Query<&mut OpenUiSurface>) {
    let Ok(mut surface) = surfaces.get_mut(call.entity) else {
        return;
    };
    let days = call
        .args
        .as_object()
        .and_then(|m| m.get("days"))
        .and_then(OpenUiValue::as_str)
        .unwrap_or("7");

    let payload = if days == "30" {
        serde_json::json!({
            "revenue": 148200,
            "delta": "+18.4%",
            "active": 4120,
            "goalPct": 86,
            "rows": [
                { "region": "North America", "sales": 64200 },
                { "region": "Europe", "sales": 51900 },
                { "region": "APAC", "sales": 32100 }
            ]
        })
    } else {
        serde_json::json!({
            "revenue": 36400,
            "delta": "+6.2%",
            "active": 1280,
            "goalPct": 62,
            "rows": [
                { "region": "North America", "sales": 16100 },
                { "region": "Europe", "sales": 12400 },
                { "region": "APAC", "sales": 7900 }
            ]
        })
    };
    surface.complete_tool_call(call.call_id, Ok(OpenUiValue::from_json(&payload)));
}

fn handle_action(action: On<OpenUiActionEvent>) {
    info!(
        action_type = %action.action_type,
        message = %action.message,
        state = ?action.form_state,
        "OpenUI action triggered"
    );
}

const DASHBOARD_OUI: &str = r#"
$days = "7"
$showDetails = true
$threshold = 10000
data = Query("analytics", { days: $days }, { revenue: 0, delta: "...", active: 0, goalPct: 0, rows: [] })

root = Card([header, controls, kpis, goal, details, footer], "OpenUI Live Dashboard")
header = Header("Revenue Overview", "Last " + $days + " days · streamed in pure Rust")
controls = Buttons([btn7, btn30])
btn7 = Button("7 Days", @Set($days, "7"), $days == "7" ? "primary" : "secondary")
btn30 = Button("30 Days", @Set($days, "30"), $days == "30" ? "primary" : "secondary")

kpis = Grid([revMetric, activeMetric], 2)
revMetric = Metric("Revenue ($)", data.revenue, data.delta)
activeMetric = Metric("Active Users", data.active)
goal = Progress(data.goalPct, 100, "Quarterly Target (" + data.goalPct + "%)")

details = Stack([toggle, filterSlider, regionTable])
toggle = Checkbox("showDetails", "Show regional breakdown", $showDetails)
filterSlider = Slider("threshold", 0, 60000, $threshold, 2500, "Min regional sales")
filteredRows = @Filter(data.rows, "sales", ">=", $threshold)
regionTable = $showDetails ? Table([Col("Region", filteredRows.region), Col("Sales ($)", filteredRows.sales)]) : Text("Breakdown hidden", "caption", "muted")

footer = Buttons([askBtn])
askBtn = Button("Explain Trends", @ToAssistant("Explain the " + $days + "-day revenue trend", { days: $days }))
"#;
