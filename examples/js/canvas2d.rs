//! Renders an animated HTML5 Canvas 2D scene written in TypeScript into a Bevy [`Sprite`].
//!
//! Run with:
//! `cargo run --example canvas2d --features bevy_canvas2d`

use bevy::{canvas2d::prelude::*, js::prelude::*, prelude::*};

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            JsPlugin::default(),
            JsWebPlugin::new(),
            Canvas2dPlugin,
        ))
        .add_systems(Startup, setup)
        .add_observer(attach_sprite)
        .run();
}

fn setup(mut commands: Commands) {
    commands.spawn(Camera2d);
    commands.spawn(JsModule::name("canvas2d.ts").from_source(SCRIPT));
}

fn attach_sprite(
    add: On<Add<Canvas2dImage>>,
    images: Query<&Canvas2dImage>,
    mut commands: Commands,
) {
    if let Ok(image) = images.get(add.entity) {
        commands
            .entity(add.entity)
            .insert(Sprite::from_image(image.0.clone()));
    }
}

const SCRIPT: &str = r##"
const canvas = document.createElement("canvas");
canvas.width = 512;
canvas.height = 512;
const ctx = canvas.getContext("2d")!;

function frame(timeMs: number) {
  const t = timeMs * 0.001;
  const bg = ctx.createLinearGradient(0, 0, 512, 512);
  bg.addColorStop(0, "#0f172a");
  bg.addColorStop(1, "#1e293b");
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, 512, 512);

  // Concentric orbit rings and animated satellites.
  for (let i = 1; i <= 4; i++) {
    const r = i * 48;
    ctx.beginPath();
    ctx.arc(256, 256, r, 0, Math.PI * 2);
    ctx.strokeStyle = "rgba(148, 163, 184, 0.25)";
    ctx.lineWidth = 2;
    ctx.stroke();

    const angle = t * (0.6 + i * 0.35) + i * 1.3;
    const x = 256 + Math.cos(angle) * r;
    const y = 256 + Math.sin(angle) * r;
    ctx.beginPath();
    ctx.arc(x, y, 8 + i * 1.5, 0, Math.PI * 2);
    ctx.fillStyle = i % 2 === 0 ? "#38bdf8" : "#34d399";
    ctx.fill();
  }

  ctx.fillStyle = "#f8fafc";
  ctx.font = "bold 20px sans-serif";
  ctx.textAlign = "center";
  ctx.fillText("HTML5 Canvas 2D in Bevy", 256, 44);

  requestAnimationFrame(frame);
}

requestAnimationFrame(frame);
"##;
