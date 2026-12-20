//! Builds an interactive Bevy UI from declarative `.tsx`, fine-grained signals,
//! and Tailwind utility classes via [`JsUiPlugin`].
//!
//! Run with:
//! `cargo run --example tsx_ui --features bevy_ui_js`

use bevy::{js::prelude::*, prelude::*, ui_js::prelude::*};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, JsPlugin::default(), JsUiPlugin))
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands) {
    commands.spawn(Camera2d);
    commands.spawn((
        Node {
            width: percent(100),
            height: percent(100),
            ..default()
        },
        UiJsRoot,
        JsModule::name("app.tsx").from_source(APP_TSX),
    ));
}

const APP_TSX: &str = r#"
import {
  mount, signal, memo,
  View, Text, Button, Checkbox, Slider, SliderThumb, Show, For,
} from "bevy/ui";

function App() {
  const count = signal(1);
  const speed = signal(40);
  const showLog = signal(true);
  const initialItems = [
    { id: 1, label: "Signals (glitch-free)" },
    { id: 2, label: "Tailwind utility classes" },
    { id: 3, label: "Native bevy_ui_widgets" },
  ];
  const items = signal(initialItems);
  const doubled = memo(() => count() * 2);
  let nextId = 4;

  const addItem = () => {
    const next = count() + 1;
    count.set(next);
    items.update((list) => [...list, { id: nextId++, label: `Event #${next}` }]);
  };

  const reset = () => {
    count.set(0);
    items.set(initialItems);
  };

  return (
    <View className="w-full h-full flex items-center justify-center bg-slate-950 p-6">
      <View className="w-[420px] flex flex-col gap-4 p-6 bg-slate-900 border border-slate-800 rounded-2xl">
        <Text className="text-2xl font-bold text-white">Bevy TSX UI</Text>
        <Text className="text-sm text-slate-400">
          Count: {count} (2x = {doubled}) · Speed: {() => Math.round(speed())}%
        </Text>

        <View className="flex flex-row gap-3">
          <Button
            className="px-4 py-2 bg-sky-500 rounded-lg"
            onPress={addItem}
          >
            <Text className="text-sm font-semibold text-slate-950">Add Entry</Text>
          </Button>
          <Button
            className="px-4 py-2 bg-slate-800 border border-slate-700 rounded-lg"
            onPress={reset}
          >
            <Text className="text-sm text-slate-200">Reset</Text>
          </Button>
        </View>

        <View className="flex flex-row items-center gap-3">
          <Checkbox
            checked={showLog}
            onChange={(checked) => showLog.set(checked)}
            className={() =>
              showLog()
                ? "w-5 h-5 rounded bg-emerald-500 border border-emerald-400"
                : "w-5 h-5 rounded bg-slate-800 border border-slate-600"
            }
          />
          <Text className="text-sm text-slate-200">Show entries</Text>
        </View>

        <Slider
          min={0}
          max={100}
          step={1}
          value={speed}
          onChange={(v) => speed.set(v)}
          className="relative w-full h-6 flex items-center"
        >
          <View className="w-full h-2 bg-slate-800 rounded-full" />
          <SliderThumb
            className="absolute w-4 h-4 -ml-2 bg-sky-400 rounded-full"
            style={() => ({ left: `${speed()}%` })}
          />
        </Slider>

        <Show when={showLog} fallback={<Text className="text-sm text-slate-500">Entries hidden.</Text>}>
          <View className="flex flex-col gap-2 pt-2 border-t border-slate-800">
            <For each={items} key="id">
              {(item) => (
                <View className="px-3 py-2 bg-slate-800/70 rounded-lg">
                  <Text className="text-sm text-slate-200">{item.label}</Text>
                </View>
              )}
            </For>
          </View>
        </Show>
      </View>
    </View>
  );
}

mount(App);
"#;
