//! Built-in `OpenUI` 1.0 default component library rendered natively over
//! `bevy_ui` and `bevy_ui_widgets`.

use alloc::{format, string::String, vec::Vec};

use bevy_color::Color;
use bevy_ecs::{
    component::Component, entity::Entity, observer::On, system::Query, world::EntityWorldMut,
};
use bevy_text::{FontSize, FontWeight, TextColor, TextFont};
use bevy_ui::{
    widget::Text, AlignItems, BackgroundColor, BorderColor, BorderRadius, Checked, Display,
    FlexDirection, FlexWrap, InteractionDisabled, JustifyContent, Node, Overflow, PositionType,
    RepeatedGridTrack, UiRect, Val,
};
use bevy_ui_widgets::{
    observe, Activate, Button, Checkbox, Slider, SliderRange, SliderStep, SliderThumb, SliderValue,
    ValueChange,
};

use crate::{
    ecs::{
        OpenUiChildSlot, OpenUiInteraction, OpenUiLibrary, OpenUiSpawnedWidget, OpenUiWidget,
        OpenUiWidgetContext, DEFAULT_LIBRARY,
    },
    lang::{
        OpenUiActionPlan, OpenUiActionStep, OpenUiComponentSpec, OpenUiElement, OpenUiParamSpec,
        OpenUiPropType, OpenUiValue,
    },
};

#[cfg(feature = "bevy_feathers")]
mod feathers;

#[cfg(feature = "bevy_feathers")]
pub use feathers::feathers_library;

// Dark-slate palette tuned for legible Bevy UI dashboards and forms.
const SURFACE_CARD: Color = Color::srgb(0.067, 0.094, 0.153); // slate-900
const SURFACE_RAISED: Color = Color::srgb(0.118, 0.161, 0.231); // slate-800
const BORDER_SUBTLE: Color = Color::srgb(0.200, 0.255, 0.333); // slate-700
const TEXT_PRIMARY: Color = Color::srgb(0.973, 0.980, 0.988); // slate-50
const TEXT_MUTED: Color = Color::srgb(0.580, 0.639, 0.722); // slate-400
const ACCENT_SKY: Color = Color::srgb(0.055, 0.647, 0.914); // sky-500
const ACCENT_GREEN: Color = Color::srgb(0.063, 0.725, 0.506); // emerald-500
const ACCENT_AMBER: Color = Color::srgb(0.961, 0.620, 0.043); // amber-500
const ACCENT_RED: Color = Color::srgb(0.937, 0.267, 0.267); // red-500

/// Builds the default `OpenUI` component library backed by `bevy_ui` and `bevy_ui_widgets`.
#[must_use]
pub fn default_library() -> OpenUiLibrary {
    OpenUiLibrary::new(DEFAULT_LIBRARY, "1.0.0", Some(String::from("Stack")))
        .with_widget(StackWidget)
        .with_widget(CardWidget)
        .with_widget(GridWidget)
        .with_widget(DividerWidget)
        .with_widget(HeaderWidget)
        .with_widget(TextWidget)
        .with_widget(TagWidget)
        .with_widget(MetricWidget)
        .with_widget(ProgressWidget)
        .with_widget(ButtonWidget)
        .with_widget(ButtonsWidget)
        .with_widget(CheckboxWidget)
        .with_widget(SliderWidget)
        .with_widget(SelectWidget)
        .with_widget(SelectItemWidget)
        .with_widget(InputWidget)
        .with_widget(FormWidget)
        .with_widget(FormControlWidget)
        .with_widget(TableWidget)
        .with_widget(ColWidget)
}

fn gap_px(gap: Option<&str>) -> f32 {
    match gap {
        Some("none" | "0") => 0.0,
        Some("xs" | "s" | "sm") => 6.0,
        Some("l" | "lg") => 18.0,
        Some("xl") => 24.0,
        _ => 12.0,
    }
}

fn tone_color(tone: Option<&str>) -> Color {
    match tone {
        Some("muted" | "dim" | "gray") => TEXT_MUTED,
        Some("accent" | "sky" | "blue") => ACCENT_SKY,
        Some("success" | "green" | "emerald") => ACCENT_GREEN,
        Some("warn" | "amber" | "yellow") => ACCENT_AMBER,
        Some("error" | "danger" | "red") => ACCENT_RED,
        _ => TEXT_PRIMARY,
    }
}

fn any_components() -> OpenUiPropType {
    OpenUiPropType::Array(Box::new(OpenUiPropType::ComponentSlot(Vec::new())))
}

// ── Layout widgets ──────────────────────────────────────────────────────────

struct StackWidget;

impl OpenUiWidget for StackWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Stack",
            vec![
                OpenUiParamSpec::required("children", any_components()),
                OpenUiParamSpec::optional(
                    "direction",
                    OpenUiPropType::Enum(vec![String::from("column"), String::from("row")]),
                ),
                OpenUiParamSpec::optional("gap", OpenUiPropType::String),
            ],
        )
        .with_description("Vertical or horizontal flex container")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let node = stack_node(el);
        OpenUiSpawnedWidget::new(ctx.commands.spawn(node).id())
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        ctx.commands.entity(entity).insert(stack_node(next));
    }
}

fn stack_node(el: &OpenUiElement) -> Node {
    let row = el.prop_str("direction") == Some("row");
    let gap = Val::Px(gap_px(el.prop_str("gap")));
    Node {
        display: Display::Flex,
        flex_direction: if row {
            FlexDirection::Row
        } else {
            FlexDirection::Column
        },
        flex_wrap: if row {
            FlexWrap::Wrap
        } else {
            FlexWrap::NoWrap
        },
        align_items: if row {
            AlignItems::Center
        } else {
            AlignItems::Stretch
        },
        row_gap: gap,
        column_gap: gap,
        width: Val::Percent(100.0),
        ..Default::default()
    }
}

#[derive(Component)]
struct CardHandles {
    title: Entity,
    subtitle: Entity,
}

struct CardWidget;

impl OpenUiWidget for CardWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Card",
            vec![
                OpenUiParamSpec::required("children", any_components()),
                OpenUiParamSpec::optional("title", OpenUiPropType::String),
                OpenUiParamSpec::optional("subtitle", OpenUiPropType::String),
            ],
        )
        .with_description("Framed container with optional title and subtitle")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let title_str = el.prop_str("title").unwrap_or("");
        let sub_str = el.prop_str("subtitle").unwrap_or("");

        let title_entity = ctx
            .commands
            .spawn((
                Node {
                    display: if title_str.is_empty() {
                        Display::None
                    } else {
                        Display::Flex
                    },
                    ..Default::default()
                },
                Text::new(title_str),
                TextFont {
                    font_size: FontSize::Px(18.0),
                    weight: FontWeight(700),
                    ..Default::default()
                },
                TextColor(TEXT_PRIMARY),
            ))
            .id();

        let subtitle_entity = ctx
            .commands
            .spawn((
                Node {
                    display: if sub_str.is_empty() {
                        Display::None
                    } else {
                        Display::Flex
                    },
                    ..Default::default()
                },
                Text::new(sub_str),
                TextFont {
                    font_size: FontSize::Px(13.0),
                    ..Default::default()
                },
                TextColor(TEXT_MUTED),
            ))
            .id();

        let content = ctx
            .commands
            .spawn(Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(10.0),
                width: Val::Percent(100.0),
                ..Default::default()
            })
            .id();

        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(8.0),
                    padding: UiRect::all(Val::Px(16.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(12.0)),
                    width: Val::Percent(100.0),
                    ..Default::default()
                },
                BackgroundColor(SURFACE_CARD),
                BorderColor::all(BORDER_SUBTLE),
                CardHandles {
                    title: title_entity,
                    subtitle: subtitle_entity,
                },
            ))
            .add_children(&[title_entity, subtitle_entity, content])
            .id();

        OpenUiSpawnedWidget::with_content(root, content)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let title = String::from(next.prop_str("title").unwrap_or(""));
        let subtitle = String::from(next.prop_str("subtitle").unwrap_or(""));
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some((t_ent, s_ent)) = e.get::<CardHandles>().map(|h| (h.title, h.subtitle))
                else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut te) = world.get_entity_mut(t_ent) {
                        te.insert(Text::new(title.clone()));
                        if let Some(mut node) = te.get_mut::<Node>() {
                            node.display = if title.is_empty() {
                                Display::None
                            } else {
                                Display::Flex
                            };
                        }
                    }
                    if let Ok(mut se) = world.get_entity_mut(s_ent) {
                        se.insert(Text::new(subtitle.clone()));
                        if let Some(mut node) = se.get_mut::<Node>() {
                            node.display = if subtitle.is_empty() {
                                Display::None
                            } else {
                                Display::Flex
                            };
                        }
                    }
                });
            });
    }
}

struct GridWidget;

impl OpenUiWidget for GridWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Grid",
            vec![
                OpenUiParamSpec::required("children", any_components()),
                OpenUiParamSpec::optional("columns", OpenUiPropType::Number)
                    .with_default(OpenUiValue::Number(2.0)),
                OpenUiParamSpec::optional("gap", OpenUiPropType::String),
            ],
        )
        .with_description("Multi-column equal-width grid layout")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        OpenUiSpawnedWidget::new(ctx.commands.spawn(grid_node(el)).id())
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        ctx.commands.entity(entity).insert(grid_node(next));
    }
}

fn grid_node(el: &OpenUiElement) -> Node {
    let cols = el
        .prop_f64("columns")
        .map_or(2, |n| (n.round() as u16).max(1));
    let gap = Val::Px(gap_px(el.prop_str("gap")));
    Node {
        display: Display::Grid,
        grid_template_columns: RepeatedGridTrack::flex(cols, 1.0),
        row_gap: gap,
        column_gap: gap,
        width: Val::Percent(100.0),
        ..Default::default()
    }
}

struct DividerWidget;

impl OpenUiWidget for DividerWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new("Divider", Vec::new())
            .with_description("Horizontal separator rule")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, _el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let id = ctx
            .commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Px(1.0),
                    margin: UiRect::vertical(Val::Px(4.0)),
                    ..Default::default()
                },
                BackgroundColor(BORDER_SUBTLE),
            ))
            .id();
        OpenUiSpawnedWidget::new(id)
    }

    fn update(
        &self,
        _ctx: &mut OpenUiWidgetContext,
        _entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        _next: &OpenUiElement,
    ) {
    }
}

// ── Display widgets ─────────────────────────────────────────────────────────

#[derive(Component)]
struct HeaderHandles {
    title: Entity,
    subtitle: Entity,
}

struct HeaderWidget;

impl OpenUiWidget for HeaderWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Header",
            vec![
                OpenUiParamSpec::required("title", OpenUiPropType::String),
                OpenUiParamSpec::optional("subtitle", OpenUiPropType::String),
            ],
        )
        .with_description("Section heading with optional subtitle")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let title = el.prop_str("title").unwrap_or("");
        let subtitle = el.prop_str("subtitle").unwrap_or("");
        let t = ctx
            .commands
            .spawn((
                Node::default(),
                Text::new(title),
                TextFont {
                    font_size: FontSize::Px(22.0),
                    weight: FontWeight(700),
                    ..Default::default()
                },
                TextColor(TEXT_PRIMARY),
            ))
            .id();
        let s = ctx
            .commands
            .spawn((
                Node {
                    display: if subtitle.is_empty() {
                        Display::None
                    } else {
                        Display::Flex
                    },
                    ..Default::default()
                },
                Text::new(subtitle),
                TextFont {
                    font_size: FontSize::Px(13.0),
                    ..Default::default()
                },
                TextColor(TEXT_MUTED),
            ))
            .id();
        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(2.0),
                    ..Default::default()
                },
                HeaderHandles {
                    title: t,
                    subtitle: s,
                },
            ))
            .add_children(&[t, s])
            .id();
        OpenUiSpawnedWidget::new(root)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let title = String::from(next.prop_str("title").unwrap_or(""));
        let subtitle = String::from(next.prop_str("subtitle").unwrap_or(""));
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some((t_ent, s_ent)) = e.get::<HeaderHandles>().map(|h| (h.title, h.subtitle))
                else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut te) = world.get_entity_mut(t_ent) {
                        te.insert(Text::new(title));
                    }
                    if let Ok(mut se) = world.get_entity_mut(s_ent) {
                        se.insert(Text::new(subtitle.clone()));
                        if let Some(mut node) = se.get_mut::<Node>() {
                            node.display = if subtitle.is_empty() {
                                Display::None
                            } else {
                                Display::Flex
                            };
                        }
                    }
                });
            });
    }
}

struct TextWidget;

impl OpenUiWidget for TextWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Text",
            vec![
                OpenUiParamSpec::required("text", OpenUiPropType::Any),
                OpenUiParamSpec::optional(
                    "variant",
                    OpenUiPropType::Enum(vec![
                        String::from("body"),
                        String::from("heading"),
                        String::from("caption"),
                        String::from("code"),
                    ]),
                ),
                OpenUiParamSpec::optional("tone", OpenUiPropType::String),
            ],
        )
        .with_description("Styled text block")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let (text, font, color) = text_style(el);
        let id = ctx
            .commands
            .spawn((Node::default(), Text::new(text), font, color))
            .id();
        OpenUiSpawnedWidget::new(id)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let (text, font, color) = text_style(next);
        ctx.commands
            .entity(entity)
            .insert((Text::new(text), font, color));
    }
}

fn text_style(el: &OpenUiElement) -> (String, TextFont, TextColor) {
    let text = el
        .prop("text")
        .map(OpenUiValue::to_display_string)
        .unwrap_or_default();
    let (size, weight) = match el.prop_str("variant") {
        Some("heading") => (20.0, 700),
        Some("caption") => (12.0, 400),
        Some("code") => (13.0, 500),
        _ => (15.0, 400),
    };
    let color = tone_color(el.prop_str("tone"));
    (
        text,
        TextFont {
            font_size: FontSize::Px(size),
            weight: FontWeight(weight),
            ..Default::default()
        },
        TextColor(color),
    )
}

#[derive(Component)]
struct SingleChildText(Entity);

struct TagWidget;

impl OpenUiWidget for TagWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Tag",
            vec![
                OpenUiParamSpec::required("text", OpenUiPropType::Any),
                OpenUiParamSpec::optional("color", OpenUiPropType::String),
            ],
        )
        .with_description("Compact status badge pill")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let label = el
            .prop("text")
            .map(OpenUiValue::to_display_string)
            .unwrap_or_default();
        let tint = tone_color(el.prop_str("color"));
        let text_ent = ctx
            .commands
            .spawn((
                Node::default(),
                Text::new(label),
                TextFont {
                    font_size: FontSize::Px(12.0),
                    weight: FontWeight(600),
                    ..Default::default()
                },
                TextColor(tint),
            ))
            .id();
        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    padding: UiRect::axes(Val::Px(8.0), Val::Px(3.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(999.0)),
                    ..Default::default()
                },
                BackgroundColor(SURFACE_RAISED),
                BorderColor::all(tint),
                SingleChildText(text_ent),
            ))
            .add_child(text_ent)
            .id();
        OpenUiSpawnedWidget::new(root)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let label = next
            .prop("text")
            .map(OpenUiValue::to_display_string)
            .unwrap_or_default();
        let tint = tone_color(next.prop_str("color"));
        ctx.commands.entity(entity).insert(BorderColor::all(tint));
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some(t_ent) = e.get::<SingleChildText>().map(|h| h.0) else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut te) = world.get_entity_mut(t_ent) {
                        te.insert((Text::new(label), TextColor(tint)));
                    }
                });
            });
    }
}

#[derive(Component)]
struct MetricHandles {
    label: Entity,
    value: Entity,
    delta: Entity,
}

struct MetricWidget;

impl OpenUiWidget for MetricWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Metric",
            vec![
                OpenUiParamSpec::required("label", OpenUiPropType::String),
                OpenUiParamSpec::required("value", OpenUiPropType::Any),
                OpenUiParamSpec::optional("delta", OpenUiPropType::String),
            ],
        )
        .with_description("KPI metric tile with label, value, and optional delta")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let label = el.prop_str("label").unwrap_or("");
        let value = el
            .prop("value")
            .map(OpenUiValue::to_display_string)
            .unwrap_or_default();
        let delta = el.prop_str("delta").unwrap_or("");

        let l_ent = ctx
            .commands
            .spawn((
                Node::default(),
                Text::new(label),
                TextFont {
                    font_size: FontSize::Px(12.0),
                    ..Default::default()
                },
                TextColor(TEXT_MUTED),
            ))
            .id();
        let v_ent = ctx
            .commands
            .spawn((
                Node::default(),
                Text::new(value),
                TextFont {
                    font_size: FontSize::Px(24.0),
                    weight: FontWeight(700),
                    ..Default::default()
                },
                TextColor(TEXT_PRIMARY),
            ))
            .id();
        let d_ent = ctx
            .commands
            .spawn((
                Node {
                    display: if delta.is_empty() {
                        Display::None
                    } else {
                        Display::Flex
                    },
                    ..Default::default()
                },
                Text::new(delta),
                TextFont {
                    font_size: FontSize::Px(12.0),
                    weight: FontWeight(600),
                    ..Default::default()
                },
                TextColor(if delta.starts_with('-') {
                    ACCENT_RED
                } else {
                    ACCENT_GREEN
                }),
            ))
            .id();

        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(4.0),
                    padding: UiRect::all(Val::Px(12.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(10.0)),
                    flex_grow: 1.0,
                    ..Default::default()
                },
                BackgroundColor(SURFACE_RAISED),
                BorderColor::all(BORDER_SUBTLE),
                MetricHandles {
                    label: l_ent,
                    value: v_ent,
                    delta: d_ent,
                },
            ))
            .add_children(&[l_ent, v_ent, d_ent])
            .id();
        OpenUiSpawnedWidget::new(root)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let label = String::from(next.prop_str("label").unwrap_or(""));
        let value = next
            .prop("value")
            .map(OpenUiValue::to_display_string)
            .unwrap_or_default();
        let delta = String::from(next.prop_str("delta").unwrap_or(""));
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some((l, v, d)) = e
                    .get::<MetricHandles>()
                    .map(|h| (h.label, h.value, h.delta))
                else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut le) = world.get_entity_mut(l) {
                        le.insert(Text::new(label));
                    }
                    if let Ok(mut ve) = world.get_entity_mut(v) {
                        ve.insert(Text::new(value));
                    }
                    if let Ok(mut de) = world.get_entity_mut(d) {
                        let color = if delta.starts_with('-') {
                            ACCENT_RED
                        } else {
                            ACCENT_GREEN
                        };
                        de.insert((Text::new(delta.clone()), TextColor(color)));
                        if let Some(mut node) = de.get_mut::<Node>() {
                            node.display = if delta.is_empty() {
                                Display::None
                            } else {
                                Display::Flex
                            };
                        }
                    }
                });
            });
    }
}

#[derive(Component)]
struct ProgressHandles {
    label: Entity,
    fill: Entity,
}

struct ProgressWidget;

impl OpenUiWidget for ProgressWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Progress",
            vec![
                OpenUiParamSpec::required("value", OpenUiPropType::Number),
                OpenUiParamSpec::optional("max", OpenUiPropType::Number)
                    .with_default(OpenUiValue::Number(100.0)),
                OpenUiParamSpec::optional("label", OpenUiPropType::String),
            ],
        )
        .with_description("Horizontal progress bar")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let pct = progress_pct(el);
        let label = el.prop_str("label").unwrap_or("");
        let l_ent = ctx
            .commands
            .spawn((
                Node {
                    display: if label.is_empty() {
                        Display::None
                    } else {
                        Display::Flex
                    },
                    ..Default::default()
                },
                Text::new(label),
                TextFont {
                    font_size: FontSize::Px(13.0),
                    ..Default::default()
                },
                TextColor(TEXT_MUTED),
            ))
            .id();
        let fill = ctx
            .commands
            .spawn((
                Node {
                    width: Val::Percent(pct),
                    height: Val::Percent(100.0),
                    border_radius: BorderRadius::all(Val::Px(999.0)),
                    ..Default::default()
                },
                BackgroundColor(ACCENT_SKY),
            ))
            .id();
        let track = ctx
            .commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Px(8.0),
                    border_radius: BorderRadius::all(Val::Px(999.0)),
                    overflow: Overflow::clip(),
                    ..Default::default()
                },
                BackgroundColor(SURFACE_RAISED),
            ))
            .add_child(fill)
            .id();
        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(6.0),
                    width: Val::Percent(100.0),
                    ..Default::default()
                },
                ProgressHandles { label: l_ent, fill },
            ))
            .add_children(&[l_ent, track])
            .id();
        OpenUiSpawnedWidget::new(root)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let pct = progress_pct(next);
        let label = String::from(next.prop_str("label").unwrap_or(""));
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some((l, f)) = e.get::<ProgressHandles>().map(|h| (h.label, h.fill)) else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut le) = world.get_entity_mut(l) {
                        le.insert(Text::new(label.clone()));
                        if let Some(mut node) = le.get_mut::<Node>() {
                            node.display = if label.is_empty() {
                                Display::None
                            } else {
                                Display::Flex
                            };
                        }
                    }
                    if let Ok(mut fe) = world.get_entity_mut(f)
                        && let Some(mut node) = fe.get_mut::<Node>()
                    {
                        node.width = Val::Percent(pct);
                    }
                });
            });
    }
}

fn progress_pct(el: &OpenUiElement) -> f32 {
    let val = el.prop_f64("value").unwrap_or(0.0);
    let max = el.prop_f64("max").unwrap_or(100.0).max(1e-6);
    ((val / max) * 100.0).clamp(0.0, 100.0) as f32
}

// ── Interactive controls ────────────────────────────────────────────────────

#[derive(Component)]
struct ButtonActionState {
    plan: OpenUiActionPlan,
    form_name: Option<String>,
}

struct ButtonWidget;

impl OpenUiWidget for ButtonWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Button",
            vec![
                OpenUiParamSpec::required("label", OpenUiPropType::String),
                OpenUiParamSpec::optional("action", OpenUiPropType::Action),
                OpenUiParamSpec::optional(
                    "variant",
                    OpenUiPropType::Enum(vec![
                        String::from("primary"),
                        String::from("secondary"),
                        String::from("danger"),
                    ]),
                ),
                OpenUiParamSpec::optional("disabled", OpenUiPropType::Bool),
            ],
        )
        .with_description("Clickable button triggering an action plan")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let label = el.prop_str("label").unwrap_or("Button");
        let (bg, border, fg) = button_colors(el.prop_str("variant"));
        let plan = button_action_plan(el, label);
        let disabled = el.prop_bool("disabled").unwrap_or(false);
        let surface = ctx.surface;
        let queue = ctx.interactions.clone();
        let form_name = ctx.form_name.map(String::from);

        let text_ent = ctx
            .commands
            .spawn((
                Node::default(),
                Text::new(label),
                TextFont {
                    font_size: FontSize::Px(14.0),
                    weight: FontWeight(600),
                    ..Default::default()
                },
                TextColor(fg),
            ))
            .id();

        let mut ec = ctx.commands.spawn((
            Node {
                display: Display::Flex,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                padding: UiRect::axes(Val::Px(14.0), Val::Px(8.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..Default::default()
            },
            BackgroundColor(bg),
            BorderColor::all(border),
            Button,
            SingleChildText(text_ent),
            ButtonActionState { plan, form_name },
            observe(
                move |activate: On<Activate>, q: Query<&ButtonActionState>| {
                    if let Ok(state) = q.get(activate.entity) {
                        queue.push(OpenUiInteraction::TriggerAction {
                            surface,
                            plan: state.plan.clone(),
                            form_name: state.form_name.clone(),
                        });
                    }
                },
            ),
        ));
        if disabled {
            ec.insert(InteractionDisabled);
        }
        ec.add_child(text_ent);
        OpenUiSpawnedWidget::new(ec.id())
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let label = String::from(next.prop_str("label").unwrap_or("Button"));
        let (bg, border, fg) = button_colors(next.prop_str("variant"));
        let plan = button_action_plan(next, &label);
        let disabled = next.prop_bool("disabled").unwrap_or(false);
        let form_name = ctx.form_name.map(String::from);

        let mut ec = ctx.commands.entity(entity);
        ec.insert((
            BackgroundColor(bg),
            BorderColor::all(border),
            ButtonActionState { plan, form_name },
        ));
        if disabled {
            ec.insert(InteractionDisabled);
        } else {
            ec.remove::<InteractionDisabled>();
        }
        ec.queue(move |mut e: EntityWorldMut| {
            let Some(t_ent) = e.get::<SingleChildText>().map(|h| h.0) else {
                return;
            };
            e.world_scope(|world| {
                if let Ok(mut te) = world.get_entity_mut(t_ent) {
                    te.insert((Text::new(label), TextColor(fg)));
                }
            });
        });
    }
}

fn button_colors(variant: Option<&str>) -> (Color, Color, Color) {
    match variant {
        Some("secondary") => (SURFACE_RAISED, BORDER_SUBTLE, TEXT_PRIMARY),
        Some("danger") => (ACCENT_RED, ACCENT_RED, TEXT_PRIMARY),
        _ => (ACCENT_SKY, ACCENT_SKY, Color::srgb(0.01, 0.04, 0.09)),
    }
}

fn button_action_plan(el: &OpenUiElement, label: &str) -> OpenUiActionPlan {
    if let Some(plan) = el.prop("action").and_then(OpenUiValue::as_action) {
        return plan.clone();
    }
    // Reference library default: button with no action sends continue_conversation (§6.3).
    OpenUiActionPlan::single(OpenUiActionStep::ToAssistant {
        message: String::from(label),
        context: None,
    })
}

struct ButtonsWidget;

impl OpenUiWidget for ButtonsWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Buttons",
            vec![
                OpenUiParamSpec::required("children", any_components()),
                OpenUiParamSpec::optional(
                    "direction",
                    OpenUiPropType::Enum(vec![String::from("row"), String::from("column")]),
                ),
            ],
        )
        .with_description("Action button group")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let col = el.prop_str("direction") == Some("column");
        let id = ctx
            .commands
            .spawn(Node {
                display: Display::Flex,
                flex_direction: if col {
                    FlexDirection::Column
                } else {
                    FlexDirection::Row
                },
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(8.0),
                column_gap: Val::Px(8.0),
                ..Default::default()
            })
            .id();
        OpenUiSpawnedWidget::new(id)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let col = next.prop_str("direction") == Some("column");
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                if let Some(mut node) = e.get_mut::<Node>() {
                    node.flex_direction = if col {
                        FlexDirection::Column
                    } else {
                        FlexDirection::Row
                    };
                }
            });
    }
}

#[derive(Component)]
struct BindingMeta {
    state_var: Option<String>,
    form_name: Option<String>,
    field_name: Option<String>,
}

#[derive(Component)]
struct CheckboxHandles {
    box_ent: Entity,
    label_ent: Entity,
}

struct CheckboxWidget;

impl OpenUiWidget for CheckboxWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Checkbox",
            vec![
                OpenUiParamSpec::required("name", OpenUiPropType::String),
                OpenUiParamSpec::optional("label", OpenUiPropType::String),
                OpenUiParamSpec::optional(
                    "checked",
                    OpenUiPropType::Binding(Box::new(OpenUiPropType::Bool)),
                ),
                OpenUiParamSpec::optional("disabled", OpenUiPropType::Bool),
            ],
        )
        .with_description("Toggle checkbox with two-way $state binding")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let checked = el.prop_bool("checked").unwrap_or(false);
        let label = el
            .prop_str("label")
            .or_else(|| el.prop_str("name"))
            .unwrap_or("");
        let disabled = el.prop_bool("disabled").unwrap_or(false);
        let surface = ctx.surface;
        let queue = ctx.interactions.clone();

        let meta = BindingMeta {
            state_var: el.bindings.get("checked").cloned(),
            form_name: ctx.form_name.map(String::from),
            field_name: el.prop_str("name").map(String::from),
        };

        let mut box_ec = ctx.commands.spawn((
            Node {
                width: Val::Px(18.0),
                height: Val::Px(18.0),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..Default::default()
            },
            BackgroundColor(if checked {
                ACCENT_GREEN
            } else {
                SURFACE_RAISED
            }),
            BorderColor::all(if checked { ACCENT_GREEN } else { BORDER_SUBTLE }),
            Checkbox,
            meta,
            observe(
                move |change: On<ValueChange<bool>>, q: Query<&BindingMeta>| {
                    if let Ok(m) = q.get(change.source) {
                        queue.push(OpenUiInteraction::UpdateBinding {
                            surface,
                            state_var: m.state_var.clone(),
                            form_name: m.form_name.clone(),
                            field_name: m.field_name.clone(),
                            component_type: "checkbox",
                            value: OpenUiValue::Bool(change.value),
                        });
                    }
                },
            ),
        ));
        if checked {
            box_ec.insert(Checked);
        }
        if disabled {
            box_ec.insert(InteractionDisabled);
        }
        let box_ent = box_ec.id();

        let label_ent = ctx
            .commands
            .spawn((
                Node::default(),
                Text::new(label),
                TextFont {
                    font_size: FontSize::Px(14.0),
                    ..Default::default()
                },
                TextColor(TEXT_PRIMARY),
            ))
            .id();

        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(10.0),
                    ..Default::default()
                },
                CheckboxHandles { box_ent, label_ent },
            ))
            .add_children(&[box_ent, label_ent])
            .id();

        OpenUiSpawnedWidget::new(root)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let checked = next.prop_bool("checked").unwrap_or(false);
        let label = String::from(
            next.prop_str("label")
                .or_else(|| next.prop_str("name"))
                .unwrap_or(""),
        );
        let disabled = next.prop_bool("disabled").unwrap_or(false);
        let meta = BindingMeta {
            state_var: next.bindings.get("checked").cloned(),
            form_name: ctx.form_name.map(String::from),
            field_name: next.prop_str("name").map(String::from),
        };
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some((b_ent, l_ent)) =
                    e.get::<CheckboxHandles>().map(|h| (h.box_ent, h.label_ent))
                else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut be) = world.get_entity_mut(b_ent) {
                        be.insert((
                            BackgroundColor(if checked {
                                ACCENT_GREEN
                            } else {
                                SURFACE_RAISED
                            }),
                            BorderColor::all(if checked { ACCENT_GREEN } else { BORDER_SUBTLE }),
                            meta,
                        ));
                        if checked {
                            be.insert(Checked);
                        } else {
                            be.remove::<Checked>();
                        }
                        if disabled {
                            be.insert(InteractionDisabled);
                        } else {
                            be.remove::<InteractionDisabled>();
                        }
                    }
                    if let Ok(mut le) = world.get_entity_mut(l_ent) {
                        le.insert(Text::new(label));
                    }
                });
            });
    }
}

#[derive(Component)]
struct SliderHandles {
    label_ent: Entity,
    slider_ent: Entity,
    thumb_ent: Entity,
}

struct SliderWidget;

impl OpenUiWidget for SliderWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Slider",
            vec![
                OpenUiParamSpec::required("name", OpenUiPropType::String),
                OpenUiParamSpec::optional("min", OpenUiPropType::Number)
                    .with_default(OpenUiValue::Number(0.0)),
                OpenUiParamSpec::optional("max", OpenUiPropType::Number)
                    .with_default(OpenUiValue::Number(100.0)),
                OpenUiParamSpec::optional(
                    "value",
                    OpenUiPropType::Binding(Box::new(OpenUiPropType::Number)),
                ),
                OpenUiParamSpec::optional("step", OpenUiPropType::Number),
                OpenUiParamSpec::optional("label", OpenUiPropType::String),
            ],
        )
        .with_description("Numeric range slider with two-way $state binding")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let min = el.prop_f64("min").unwrap_or(0.0) as f32;
        let max = el.prop_f64("max").unwrap_or(100.0) as f32;
        let val = el.prop_f64("value").map_or(min, |v| v as f32);
        let step = el.prop_f64("step").map(|v| v as f32);
        let label_text = slider_label(el, val);
        let pct = slider_pct(min, max, val);
        let surface = ctx.surface;
        let queue = ctx.interactions.clone();

        let meta = BindingMeta {
            state_var: el.bindings.get("value").cloned(),
            form_name: ctx.form_name.map(String::from),
            field_name: el.prop_str("name").map(String::from),
        };

        let label_ent = ctx
            .commands
            .spawn((
                Node::default(),
                Text::new(label_text),
                TextFont {
                    font_size: FontSize::Px(13.0),
                    ..Default::default()
                },
                TextColor(TEXT_MUTED),
            ))
            .id();

        let track = ctx
            .commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Px(6.0),
                    border_radius: BorderRadius::all(Val::Px(999.0)),
                    ..Default::default()
                },
                BackgroundColor(SURFACE_RAISED),
            ))
            .id();

        let thumb_ent = ctx
            .commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(pct),
                    margin: UiRect::left(Val::Px(-8.0)),
                    width: Val::Px(16.0),
                    height: Val::Px(16.0),
                    border_radius: BorderRadius::all(Val::Px(999.0)),
                    ..Default::default()
                },
                BackgroundColor(ACCENT_SKY),
                SliderThumb,
            ))
            .id();

        let mut slider_ec = ctx.commands.spawn((
            Node {
                position_type: PositionType::Relative,
                display: Display::Flex,
                align_items: AlignItems::Center,
                width: Val::Percent(100.0),
                height: Val::Px(22.0),
                ..Default::default()
            },
            Slider::default(),
            SliderRange::new(min, max),
            SliderValue(val),
            meta,
            observe(
                move |change: On<ValueChange<f32>>, q: Query<&BindingMeta>| {
                    if let Ok(m) = q.get(change.source) {
                        queue.push(OpenUiInteraction::UpdateBinding {
                            surface,
                            state_var: m.state_var.clone(),
                            form_name: m.form_name.clone(),
                            field_name: m.field_name.clone(),
                            component_type: "slider",
                            value: OpenUiValue::Number(f64::from(change.value)),
                        });
                    }
                },
            ),
        ));
        if let Some(s) = step {
            slider_ec.insert(SliderStep(s));
        }
        let slider_ent = slider_ec.add_children(&[track, thumb_ent]).id();

        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(4.0),
                    width: Val::Percent(100.0),
                    ..Default::default()
                },
                SliderHandles {
                    label_ent,
                    slider_ent,
                    thumb_ent,
                },
            ))
            .add_children(&[label_ent, slider_ent])
            .id();
        OpenUiSpawnedWidget::new(root)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let min = next.prop_f64("min").unwrap_or(0.0) as f32;
        let max = next.prop_f64("max").unwrap_or(100.0) as f32;
        let val = next.prop_f64("value").map_or(min, |v| v as f32);
        let step = next.prop_f64("step").map(|v| v as f32);
        let label_text = slider_label(next, val);
        let pct = slider_pct(min, max, val);
        let meta = BindingMeta {
            state_var: next.bindings.get("value").cloned(),
            form_name: ctx.form_name.map(String::from),
            field_name: next.prop_str("name").map(String::from),
        };

        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some((l, s, t)) = e
                    .get::<SliderHandles>()
                    .map(|h| (h.label_ent, h.slider_ent, h.thumb_ent))
                else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut le) = world.get_entity_mut(l) {
                        le.insert(Text::new(label_text));
                    }
                    if let Ok(mut se) = world.get_entity_mut(s) {
                        se.insert((SliderRange::new(min, max), SliderValue(val), meta));
                        if let Some(st) = step {
                            se.insert(SliderStep(st));
                        } else {
                            se.insert(SliderStep::default());
                        }
                    }
                    if let Ok(mut te) = world.get_entity_mut(t)
                        && let Some(mut node) = te.get_mut::<Node>()
                    {
                        node.left = Val::Percent(pct);
                    }
                });
            });
    }
}

fn slider_pct(min: f32, max: f32, val: f32) -> f32 {
    let span = (max - min).max(1e-6);
    (((val - min) / span) * 100.0).clamp(0.0, 100.0)
}

fn slider_label(el: &OpenUiElement, val: f32) -> String {
    let base = el
        .prop_str("label")
        .or_else(|| el.prop_str("name"))
        .unwrap_or("Value");
    format!("{base}: {}", crate::lang::format_js_number(f64::from(val)))
}

#[derive(Component)]
struct SelectOptionAction {
    state_var: Option<String>,
    form_name: Option<String>,
    field_name: Option<String>,
    option_value: String,
}

struct SelectWidget;

impl OpenUiWidget for SelectWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Select",
            vec![
                OpenUiParamSpec::required("name", OpenUiPropType::String),
                OpenUiParamSpec::required(
                    "options",
                    OpenUiPropType::Array(Box::new(OpenUiPropType::ComponentSlot(vec![
                        String::from("SelectItem"),
                    ]))),
                ),
                OpenUiParamSpec::optional("placeholder", OpenUiPropType::String),
                OpenUiParamSpec::optional("rules", OpenUiPropType::Object),
                OpenUiParamSpec::optional(
                    "value",
                    OpenUiPropType::Binding(Box::new(OpenUiPropType::String)),
                ),
            ],
        )
        .with_description("Segmented option selector with two-way $state binding")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let root = ctx
            .commands
            .spawn(Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(6.0),
                ..Default::default()
            })
            .id();
        populate_select_options(ctx, root, el);
        OpenUiSpawnedWidget::new(root)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        ctx.commands.entity(entity).despawn_children();
        populate_select_options(ctx, entity, next);
    }

    fn child_slots<'a>(
        &self,
        _root: Entity,
        _content: Entity,
        _element: &'a OpenUiElement,
    ) -> Vec<OpenUiChildSlot<'a>> {
        Vec::new()
    }
}

fn populate_select_options(ctx: &mut OpenUiWidgetContext, root: Entity, el: &OpenUiElement) {
    let current_val = el.prop_str("value").unwrap_or("");
    let state_var = el.bindings.get("value").cloned();
    let form_name = ctx.form_name.map(String::from);
    let field_name = el.prop_str("name").map(String::from);
    let surface = ctx.surface;

    let Some(options) = el.prop_array("options") else {
        return;
    };
    let mut option_entities = Vec::with_capacity(options.len());
    for opt in options {
        let Some(item_el) = opt.as_element() else {
            continue;
        };
        let val = item_el.prop_str("value").unwrap_or("");
        let label = item_el.prop_str("label").unwrap_or(val);
        let active = val == current_val;
        let queue = ctx.interactions.clone();

        let text_ent = ctx
            .commands
            .spawn((
                Node::default(),
                Text::new(label),
                TextFont {
                    font_size: FontSize::Px(13.0),
                    weight: FontWeight(if active { 700 } else { 500 }),
                    ..Default::default()
                },
                TextColor(if active {
                    Color::srgb(0.01, 0.04, 0.09)
                } else {
                    TEXT_PRIMARY
                }),
            ))
            .id();

        let btn = ctx
            .commands
            .spawn((
                Node {
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..Default::default()
                },
                BackgroundColor(if active { ACCENT_SKY } else { SURFACE_RAISED }),
                BorderColor::all(if active { ACCENT_SKY } else { BORDER_SUBTLE }),
                Button,
                SelectOptionAction {
                    state_var: state_var.clone(),
                    form_name: form_name.clone(),
                    field_name: field_name.clone(),
                    option_value: String::from(val),
                },
                observe(
                    move |activate: On<Activate>, q: Query<&SelectOptionAction>| {
                        if let Ok(opt_act) = q.get(activate.entity) {
                            queue.push(OpenUiInteraction::UpdateBinding {
                                surface,
                                state_var: opt_act.state_var.clone(),
                                form_name: opt_act.form_name.clone(),
                                field_name: opt_act.field_name.clone(),
                                component_type: "select",
                                value: OpenUiValue::String(opt_act.option_value.clone()),
                            });
                        }
                    },
                ),
            ))
            .add_child(text_ent)
            .id();
        option_entities.push(btn);
    }
    ctx.commands.entity(root).add_children(&option_entities);
}

struct SelectItemWidget;

impl OpenUiWidget for SelectItemWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "SelectItem",
            vec![
                OpenUiParamSpec::required("value", OpenUiPropType::String),
                OpenUiParamSpec::required("label", OpenUiPropType::String),
            ],
        )
        .with_description("Option entry inside a Select")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, _el: &OpenUiElement) -> OpenUiSpawnedWidget {
        OpenUiSpawnedWidget::new(ctx.commands.spawn(Node::default()).id())
    }

    fn update(
        &self,
        _ctx: &mut OpenUiWidgetContext,
        _entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        _next: &OpenUiElement,
    ) {
    }
}

struct InputWidget;

impl OpenUiWidget for InputWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Input",
            vec![
                OpenUiParamSpec::required("name", OpenUiPropType::String),
                OpenUiParamSpec::optional("placeholder", OpenUiPropType::String),
                OpenUiParamSpec::optional("inputType", OpenUiPropType::String),
                OpenUiParamSpec::optional("rules", OpenUiPropType::Object),
                OpenUiParamSpec::optional(
                    "value",
                    OpenUiPropType::Binding(Box::new(OpenUiPropType::String)),
                ),
                OpenUiParamSpec::optional("onSubmit", OpenUiPropType::Action),
            ],
        )
        .with_description("Single-line text input field with $state binding and validation rules")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let (display, color) = input_display(el);
        let text_ent = ctx
            .commands
            .spawn((
                Node::default(),
                Text::new(display),
                TextFont {
                    font_size: FontSize::Px(14.0),
                    ..Default::default()
                },
                TextColor(color),
            ))
            .id();
        let root = ctx
            .commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(8.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..Default::default()
                },
                BackgroundColor(SURFACE_RAISED),
                BorderColor::all(BORDER_SUBTLE),
                SingleChildText(text_ent),
            ))
            .add_child(text_ent)
            .id();
        OpenUiSpawnedWidget::new(root)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let (display, color) = input_display(next);
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some(t_ent) = e.get::<SingleChildText>().map(|h| h.0) else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut te) = world.get_entity_mut(t_ent) {
                        te.insert((Text::new(display), TextColor(color)));
                    }
                });
            });
    }
}

fn input_display(el: &OpenUiElement) -> (String, Color) {
    if let Some(val) = el.prop_str("value")
        && !val.is_empty()
    {
        return (String::from(val), TEXT_PRIMARY);
    }
    (
        String::from(el.prop_str("placeholder").unwrap_or("")),
        TEXT_MUTED,
    )
}

// ── Forms & Tables ──────────────────────────────────────────────────────────

struct FormWidget;

impl OpenUiWidget for FormWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Form",
            vec![
                OpenUiParamSpec::required("name", OpenUiPropType::String),
                OpenUiParamSpec::required("children", any_components()),
                OpenUiParamSpec::optional("buttons", OpenUiPropType::ComponentSlot(Vec::new())),
            ],
        )
        .with_description("Scoped form container grouping child inputs")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, _el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let fields = ctx
            .commands
            .spawn(Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(10.0),
                width: Val::Percent(100.0),
                ..Default::default()
            })
            .id();
        let buttons = ctx
            .commands
            .spawn(Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(8.0),
                ..Default::default()
            })
            .id();
        let root = ctx
            .commands
            .spawn((Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(12.0),
                width: Val::Percent(100.0),
                ..Default::default()
            },))
            .add_children(&[fields, buttons])
            .id();
        OpenUiSpawnedWidget::with_content(root, fields)
    }

    fn update(
        &self,
        _ctx: &mut OpenUiWidgetContext,
        _entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        _next: &OpenUiElement,
    ) {
    }

    fn child_slots<'a>(
        &self,
        root: Entity,
        content: Entity,
        element: &'a OpenUiElement,
    ) -> Vec<OpenUiChildSlot<'a>> {
        let mut slots = Vec::new();
        let mut children = Vec::new();
        if let Some(items) = element.prop_array("children") {
            for item in items {
                if let Some(el) = item.as_element() {
                    children.push(el);
                }
            }
        }
        if !children.is_empty() {
            slots.push(OpenUiChildSlot {
                slot_name: "children",
                container: content,
                children,
            });
        }
        if let Some(btn_el) = element.prop("buttons").and_then(OpenUiValue::as_element) {
            slots.push(OpenUiChildSlot {
                slot_name: "buttons",
                container: root,
                children: vec![btn_el],
            });
        }
        slots
    }

    fn form_scope<'a>(&self, element: &'a OpenUiElement) -> Option<&'a str> {
        element.prop_str("name")
    }
}

struct FormControlWidget;

impl OpenUiWidget for FormControlWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "FormControl",
            vec![
                OpenUiParamSpec::required("label", OpenUiPropType::String),
                OpenUiParamSpec::required("field", OpenUiPropType::ComponentSlot(Vec::new())),
            ],
        )
        .with_description("Labeled field wrapper inside a Form")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let label_ent = ctx
            .commands
            .spawn((
                Node::default(),
                Text::new(el.prop_str("label").unwrap_or("")),
                TextFont {
                    font_size: FontSize::Px(13.0),
                    weight: FontWeight(600),
                    ..Default::default()
                },
                TextColor(TEXT_MUTED),
            ))
            .id();
        let field_slot = ctx
            .commands
            .spawn(Node {
                width: Val::Percent(100.0),
                ..Default::default()
            })
            .id();
        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(4.0),
                    width: Val::Percent(100.0),
                    ..Default::default()
                },
                SingleChildText(label_ent),
            ))
            .add_children(&[label_ent, field_slot])
            .id();
        OpenUiSpawnedWidget::with_content(root, field_slot)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let label = String::from(next.prop_str("label").unwrap_or(""));
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some(t_ent) = e.get::<SingleChildText>().map(|h| h.0) else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut te) = world.get_entity_mut(t_ent) {
                        te.insert(Text::new(label));
                    }
                });
            });
    }

    fn child_slots<'a>(
        &self,
        _root: Entity,
        content: Entity,
        element: &'a OpenUiElement,
    ) -> Vec<OpenUiChildSlot<'a>> {
        element
            .prop("field")
            .and_then(OpenUiValue::as_element)
            .map(|field| {
                vec![OpenUiChildSlot {
                    slot_name: "field",
                    container: content,
                    children: vec![field],
                }]
            })
            .unwrap_or_default()
    }
}

struct TableWidget;

impl OpenUiWidget for TableWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Table",
            vec![OpenUiParamSpec::required(
                "columns",
                OpenUiPropType::Array(Box::new(OpenUiPropType::ComponentSlot(vec![String::from(
                    "Col",
                )]))),
            )],
        )
        .with_description("Structured data table composed of Col(label, data) columns")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    column_gap: Val::Px(12.0),
                    padding: UiRect::all(Val::Px(10.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(8.0)),
                    width: Val::Percent(100.0),
                    ..Default::default()
                },
                BackgroundColor(SURFACE_RAISED),
                BorderColor::all(BORDER_SUBTLE),
            ))
            .id();
        let _ = el;
        OpenUiSpawnedWidget::new(root)
    }

    fn update(
        &self,
        _ctx: &mut OpenUiWidgetContext,
        _entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        _next: &OpenUiElement,
    ) {
    }

    fn child_slots<'a>(
        &self,
        _root: Entity,
        content: Entity,
        element: &'a OpenUiElement,
    ) -> Vec<OpenUiChildSlot<'a>> {
        let cols: Vec<&OpenUiElement> = element
            .prop_array("columns")
            .into_iter()
            .flatten()
            .filter_map(OpenUiValue::as_element)
            .collect();
        if cols.is_empty() {
            Vec::new()
        } else {
            vec![OpenUiChildSlot {
                slot_name: "columns",
                container: content,
                children: cols,
            }]
        }
    }
}

struct ColWidget;

impl OpenUiWidget for ColWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        OpenUiComponentSpec::new(
            "Col",
            vec![
                OpenUiParamSpec::required("label", OpenUiPropType::String),
                OpenUiParamSpec::required(
                    "data",
                    OpenUiPropType::Array(Box::new(OpenUiPropType::Any)),
                ),
            ],
        )
        .with_description("Column inside a Table")
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let root = ctx
            .commands
            .spawn(Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                flex_grow: 1.0,
                ..Default::default()
            })
            .id();
        populate_col_cells(ctx, root, el);
        OpenUiSpawnedWidget::new(root)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        _prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        ctx.commands.entity(entity).despawn_children();
        populate_col_cells(ctx, entity, next);
    }

    fn child_slots<'a>(
        &self,
        _root: Entity,
        _content: Entity,
        _element: &'a OpenUiElement,
    ) -> Vec<OpenUiChildSlot<'a>> {
        Vec::new()
    }
}

fn populate_col_cells(ctx: &mut OpenUiWidgetContext, root: Entity, el: &OpenUiElement) {
    let header = ctx
        .commands
        .spawn((
            Node::default(),
            Text::new(el.prop_str("label").unwrap_or("")),
            TextFont {
                font_size: FontSize::Px(12.0),
                weight: FontWeight(700),
                ..Default::default()
            },
            TextColor(TEXT_MUTED),
        ))
        .id();
    let mut children = vec![header];
    if let Some(rows) = el.prop_array("data") {
        for cell in rows {
            let cell_ent = ctx
                .commands
                .spawn((
                    Node::default(),
                    Text::new(cell.to_display_string()),
                    TextFont {
                        font_size: FontSize::Px(14.0),
                        ..Default::default()
                    },
                    TextColor(TEXT_PRIMARY),
                ))
                .id();
            children.push(cell_ent);
        }
    }
    ctx.commands.entity(root).add_children(&children);
}
