//! `bevy_feathers`-backed `OpenUI` 1.0 component library ([`feathers_library`]).
//!
//! Renders all 20 built-in `OpenUI` components with native `bevy_feathers`
//! controls (`FeathersButton`, `FeathersCheckbox`, `FeathersSlider`,
//! `FeathersSelect`, `FeathersTextInput`), embedded `Firava` / `FiraMono`
//! typography, and contextual `UiTheme` / `SurfaceLevel` tokens, while sharing
//! component schemas directly with [`super::default_library`] to prevent drift.

use alloc::{string::String, vec, vec::Vec};

use bevy_app::{Propagate, PropagateOver};
use bevy_color::Color;
use bevy_ecs::{
    component::Component,
    entity::Entity,
    event::EntityEvent,
    hierarchy::Children,
    observer::On,
    system::{Commands, Query, Res},
    world::{EntityWorldMut, World},
};
use bevy_feathers::{
    constants::{font, fonts, radius, space},
    controls::{
        list_rows_from_strings, ButtonVariant, FeathersButton, FeathersCheckbox, FeathersSelect,
        FeathersSlider, FeathersTextInput, FeathersTextInputContainer, OptionIndex,
    },
    display::caption,
    theme::{
        SurfaceLevel, ThemeBackgroundColor, ThemeBorderColor, ThemeContext, ThemeTextColor,
        ThemeToken, ThemedText,
    },
    tokens,
};
use bevy_input::{
    keyboard::{Key as BevyKey, KeyCode, KeyboardInput},
    ButtonInput,
};
use bevy_input_focus::FocusedInput;
use bevy_scene::prelude::*;
use bevy_text::{
    EditableText, FontSize, FontSourceTemplate, FontWeight, Placeholder, TextColor, TextEdit,
    TextEditChange, TextFont,
};
use bevy_ui::{
    percent, px, widget::Text, AlignItems, BackgroundColor, BorderColor, BorderRadius, Checked,
    Display, FlexDirection, InteractionDisabled, Node, Selected, UiRect,
};
use bevy_ui_widgets::{
    Activate, SetSelected, SliderPrecision, SliderRange, SliderStep, SliderValue, ValueChange,
};

use crate::{
    ecs::{
        OpenUiChildSlot, OpenUiInteraction, OpenUiInteractionQueue, OpenUiLibrary,
        OpenUiSpawnedWidget, OpenUiWidget, OpenUiWidgetContext, DEFAULT_LIBRARY,
    },
    lang::{OpenUiActionPlan, OpenUiComponentSpec, OpenUiElement, OpenUiValue},
};

// Semantic status accents for tones not covered by neutral Feathers tokens.
const TONE_SUCCESS: Color = Color::srgb(0.24, 0.78, 0.54);
const TONE_WARN: Color = Color::srgb(0.95, 0.68, 0.18);
const TONE_DANGER: Color = Color::srgb(0.93, 0.36, 0.36);

/// Builds the `bevy_feathers`-styled `OpenUI` component library.
#[must_use]
pub fn feathers_library() -> OpenUiLibrary {
    OpenUiLibrary::new(DEFAULT_LIBRARY, "1.0.0", Some(String::from("Stack")))
        .with_widget(super::StackWidget)
        .with_widget(CardWidget)
        .with_widget(super::GridWidget)
        .with_widget(DividerWidget)
        .with_widget(HeaderWidget)
        .with_widget(TextWidget)
        .with_widget(TagWidget)
        .with_widget(MetricWidget)
        .with_widget(ProgressWidget)
        .with_widget(ButtonWidget)
        .with_widget(super::ButtonsWidget)
        .with_widget(CheckboxWidget)
        .with_widget(SliderWidget)
        .with_widget(SelectWidget)
        .with_widget(super::SelectItemWidget)
        .with_widget(InputWidget)
        .with_widget(super::FormWidget)
        .with_widget(FormControlWidget)
        .with_widget(TableWidget)
        .with_widget(ColWidget)
}

#[derive(Clone)]
enum TextPaint {
    Token(ThemeToken),
    Fixed(Color),
}

fn tone_paint(tone: Option<&str>) -> TextPaint {
    match tone {
        Some("muted" | "dim" | "gray") => TextPaint::Token(tokens::TEXT_DIM),
        Some("accent" | "sky" | "blue") => TextPaint::Token(tokens::TEXT_ACCENT),
        Some("success" | "green" | "emerald") => TextPaint::Fixed(TONE_SUCCESS),
        Some("warn" | "amber" | "yellow") => TextPaint::Fixed(TONE_WARN),
        Some("error" | "danger" | "red") => TextPaint::Fixed(TONE_DANGER),
        _ => TextPaint::Token(tokens::TEXT_MAIN),
    }
}

fn sans_text_scene(
    text: String,
    font_size: FontSize,
    weight: FontWeight,
    token: ThemeToken,
) -> impl Scene {
    bsn! {
        Text(text)
        TextFont {
            font: FontSourceTemplate::Families(fonts::SANS),
            font_size: {font_size},
            weight: {weight},
        }
        PropagateOver<TextFont>
        ThemeTextColor(token)
    }
}

fn spawn_painted_text(
    commands: &mut Commands,
    text: String,
    font_size: FontSize,
    weight: FontWeight,
    mono: bool,
    paint: TextPaint,
) -> Entity {
    let mut ec = if mono {
        commands.spawn_scene(bsn! {
            Text(text)
            TextFont {
                font: FontSourceTemplate::Handle(fonts::MONO),
                font_size: {font_size},
                weight: FontWeight::NORMAL,
            }
            PropagateOver<TextFont>
        })
    } else {
        commands.spawn_scene(bsn! {
            Text(text)
            TextFont {
                font: FontSourceTemplate::Families(fonts::SANS),
                font_size: {font_size},
                weight: {weight},
            }
            PropagateOver<TextFont>
        })
    };
    match paint {
        TextPaint::Token(token) => {
            ec.insert(ThemeTextColor(token));
        }
        TextPaint::Fixed(color) => {
            ec.insert(TextColor(color));
        }
    }
    ec.id()
}

fn apply_paint(entity: &mut EntityWorldMut, paint: TextPaint) {
    match paint {
        TextPaint::Token(token) => {
            entity.insert(ThemeTextColor(token));
        }
        TextPaint::Fixed(color) => {
            entity.remove::<ThemeTextColor>().insert(TextColor(color));
        }
    }
}

fn set_display(entity: &mut EntityWorldMut, visible: bool) {
    if let Some(mut node) = entity.get_mut::<Node>() {
        node.display = if visible {
            Display::Flex
        } else {
            Display::None
        };
    }
}

fn find_descendant<C: Component>(world: &World, root: Entity) -> Option<Entity> {
    let mut stack = vec![root];
    while let Some(cur) = stack.pop() {
        if cur != root && world.get::<C>(cur).is_some() {
            return Some(cur);
        }
        if let Some(children) = world.get::<Children>(cur) {
            stack.extend(children.iter());
        }
    }
    None
}

#[derive(Component)]
struct SingleChildText(Entity);

// ── Surface & display widgets ───────────────────────────────────────────────

#[derive(Component)]
struct CardHandles {
    header: Entity,
    title: Entity,
    subtitle: Entity,
}

struct CardWidget;

impl OpenUiWidget for CardWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::CardWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let title_str = el.prop_str("title").unwrap_or("");
        let sub_str = el.prop_str("subtitle").unwrap_or("");
        let has_header = !title_str.is_empty() || !sub_str.is_empty();

        let title_entity = ctx
            .commands
            .spawn_scene(sans_text_scene(
                String::from(title_str),
                font::M,
                FontWeight::SEMIBOLD,
                tokens::GROUP_HEADER_TEXT,
            ))
            .insert(Node {
                display: if title_str.is_empty() {
                    Display::None
                } else {
                    Display::Flex
                },
                ..Default::default()
            })
            .id();

        let sub_entity = ctx
            .commands
            .spawn_scene(sans_text_scene(
                String::from(sub_str),
                font::S,
                FontWeight::NORMAL,
                tokens::TEXT_DIM,
            ))
            .insert(Node {
                display: if sub_str.is_empty() {
                    Display::None
                } else {
                    Display::Flex
                },
                ..Default::default()
            })
            .id();

        let header = ctx
            .commands
            .spawn(Node {
                display: if has_header {
                    Display::Flex
                } else {
                    Display::None
                },
                flex_direction: FlexDirection::Column,
                row_gap: space::XS,
                padding: UiRect::new(px(10), px(10), px(8), px(4)),
                ..Default::default()
            })
            .add_children(&[title_entity, sub_entity])
            .id();

        let content = ctx
            .commands
            .spawn(Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                row_gap: space::M,
                padding: UiRect::new(px(10), px(10), px(6), px(10)),
                width: percent(100),
                min_width: px(0),
                ..Default::default()
            })
            .id();

        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Stretch,
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(radius::M),
                    width: percent(100),
                    min_width: px(0),
                    ..Default::default()
                },
                ThemeBackgroundColor(tokens::GROUP_BG),
                ThemeBorderColor(tokens::GROUP_BORDER),
                Propagate::<ThemeContext>(ThemeContext(SurfaceLevel::Highest)),
                CardHandles {
                    header,
                    title: title_entity,
                    subtitle: sub_entity,
                },
            ))
            .add_children(&[header, content])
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
                let Some((header, t_ent, s_ent)) = e
                    .get::<CardHandles>()
                    .map(|h| (h.header, h.title, h.subtitle))
                else {
                    return;
                };
                let has_header = !title.is_empty() || !subtitle.is_empty();
                e.world_scope(|world| {
                    if let Ok(mut he) = world.get_entity_mut(header) {
                        set_display(&mut he, has_header);
                    }
                    if let Ok(mut te) = world.get_entity_mut(t_ent) {
                        let show = !title.is_empty();
                        te.insert(Text::new(title));
                        set_display(&mut te, show);
                    }
                    if let Ok(mut se) = world.get_entity_mut(s_ent) {
                        let show = !subtitle.is_empty();
                        se.insert(Text::new(subtitle));
                        set_display(&mut se, show);
                    }
                });
            });
    }
}

struct DividerWidget;

impl OpenUiWidget for DividerWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::DividerWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, _el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let id = ctx
            .commands
            .spawn((
                Node {
                    width: percent(100),
                    height: px(1),
                    margin: UiRect::vertical(space::S),
                    ..Default::default()
                },
                ThemeBackgroundColor(tokens::PANE_HEADER_DIVIDER),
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

#[derive(Component)]
struct HeaderHandles {
    title: Entity,
    subtitle: Entity,
}

struct HeaderWidget;

impl OpenUiWidget for HeaderWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::HeaderWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let title = el.prop_str("title").unwrap_or("");
        let subtitle = el.prop_str("subtitle").unwrap_or("");
        let t = ctx
            .commands
            .spawn_scene(sans_text_scene(
                String::from(title),
                font::L,
                FontWeight::SEMIBOLD,
                tokens::TEXT_MAIN,
            ))
            .id();
        let s = ctx
            .commands
            .spawn_scene(sans_text_scene(
                String::from(subtitle),
                font::S,
                FontWeight::NORMAL,
                tokens::TEXT_DIM,
            ))
            .insert(Node {
                display: if subtitle.is_empty() {
                    Display::None
                } else {
                    Display::Flex
                },
                ..Default::default()
            })
            .id();
        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    row_gap: space::XS,
                    width: percent(100),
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
                        let show = !subtitle.is_empty();
                        se.insert(Text::new(subtitle));
                        set_display(&mut se, show);
                    }
                });
            });
    }
}

struct TextWidget;

impl OpenUiWidget for TextWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::TextWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let (text, size, weight, mono, paint) = text_params(el);
        OpenUiSpawnedWidget::new(spawn_painted_text(
            ctx.commands,
            text,
            size,
            weight,
            mono,
            paint,
        ))
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let prev_mono = prev.prop_str("variant") == Some("code");
        let (text, size, weight, mono, paint) = text_params(next);
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                if prev_mono != mono {
                    let _ = if mono {
                        e.apply_scene(bsn! {
                            Text(text)
                            TextFont {
                                font: FontSourceTemplate::Handle(fonts::MONO),
                                font_size: {size},
                                weight: FontWeight::NORMAL,
                            }
                            PropagateOver<TextFont>
                        })
                    } else {
                        e.apply_scene(bsn! {
                            Text(text)
                            TextFont {
                                font: FontSourceTemplate::Families(fonts::SANS),
                                font_size: {size},
                                weight: {weight},
                            }
                            PropagateOver<TextFont>
                        })
                    };
                } else {
                    e.insert(Text::new(text));
                    if let Some(mut font) = e.get_mut::<TextFont>() {
                        font.font_size = size;
                        font.weight = weight;
                    }
                }
                apply_paint(&mut e, paint);
            });
    }
}

fn text_params(el: &OpenUiElement) -> (String, FontSize, FontWeight, bool, TextPaint) {
    let text = el
        .prop("text")
        .map(OpenUiValue::to_display_string)
        .unwrap_or_default();
    let variant = el.prop_str("variant");
    let (size, weight, mono) = match variant {
        Some("heading") => (font::L, FontWeight::SEMIBOLD, false),
        Some("caption") => (font::S, FontWeight::NORMAL, false),
        Some("code") => (font::S, FontWeight::NORMAL, true),
        _ => (font::M, FontWeight::NORMAL, false),
    };
    let paint = match el.prop_str("tone") {
        Some(t) => tone_paint(Some(t)),
        None if variant == Some("caption") => TextPaint::Token(tokens::TEXT_DIM),
        None => TextPaint::Token(tokens::TEXT_MAIN),
    };
    (text, size, weight, mono, paint)
}

struct TagWidget;

impl OpenUiWidget for TagWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::TagWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let label = el
            .prop("text")
            .map(OpenUiValue::to_display_string)
            .unwrap_or_default();
        let paint = tone_paint(el.prop_str("color"));
        let text_ent = spawn_painted_text(
            ctx.commands,
            label,
            font::XS,
            FontWeight::SEMIBOLD,
            false,
            paint.clone(),
        );

        let mut ec = ctx.commands.spawn((
            Node {
                display: Display::Flex,
                align_items: AlignItems::Center,
                padding: UiRect::axes(px(7), px(2)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(radius::M),
                flex_shrink: 0.0,
                ..Default::default()
            },
            SingleChildText(text_ent),
        ));
        match paint {
            TextPaint::Fixed(c) => {
                ec.insert((
                    BackgroundColor(c.with_alpha(0.14)),
                    BorderColor::all(c.with_alpha(0.40)),
                ));
            }
            TextPaint::Token(_) => {
                ec.insert((
                    ThemeBackgroundColor(tokens::SUBPANE_HEADER_BG),
                    ThemeBorderColor(tokens::SUBPANE_HEADER_BORDER),
                ));
            }
        }
        OpenUiSpawnedWidget::new(ec.add_child(text_ent).id())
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
        let paint = tone_paint(next.prop_str("color"));
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                match &paint {
                    TextPaint::Fixed(c) => {
                        e.remove::<(ThemeBackgroundColor, ThemeBorderColor)>()
                            .insert((
                                BackgroundColor(c.with_alpha(0.14)),
                                BorderColor::all(c.with_alpha(0.40)),
                            ));
                    }
                    TextPaint::Token(_) => {
                        e.insert((
                            ThemeBackgroundColor(tokens::SUBPANE_HEADER_BG),
                            ThemeBorderColor(tokens::SUBPANE_HEADER_BORDER),
                        ));
                    }
                }
                let Some(t_ent) = e.get::<SingleChildText>().map(|h| h.0) else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut te) = world.get_entity_mut(t_ent) {
                        te.insert(Text::new(label));
                        apply_paint(&mut te, paint);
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
        super::MetricWidget.spec()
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
            .spawn_scene(sans_text_scene(
                String::from(label),
                font::XS,
                FontWeight::MEDIUM,
                tokens::TEXT_DIM,
            ))
            .id();
        let v_ent = ctx
            .commands
            .spawn_scene(sans_text_scene(
                value,
                font::XL,
                FontWeight::BOLD,
                tokens::TEXT_MAIN,
            ))
            .id();
        let d_ent = spawn_painted_text(
            ctx.commands,
            String::from(delta),
            font::XS,
            FontWeight::SEMIBOLD,
            false,
            delta_paint(delta),
        );
        if delta.is_empty() {
            ctx.commands.entity(d_ent).insert(Node {
                display: Display::None,
                ..Default::default()
            });
        }

        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    row_gap: space::S,
                    padding: UiRect::all(px(10)),
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(radius::M),
                    width: percent(100),
                    min_width: px(0),
                    ..Default::default()
                },
                ThemeBackgroundColor(tokens::SUBPANE_BODY_BG),
                ThemeBorderColor(tokens::SUBPANE_BODY_BORDER),
                Propagate::<ThemeContext>(ThemeContext(SurfaceLevel::Higher)),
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
        let d_paint = delta_paint(&delta);

        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some((l_ent, v_ent, d_ent)) = e
                    .get::<MetricHandles>()
                    .map(|h| (h.label, h.value, h.delta))
                else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut le) = world.get_entity_mut(l_ent) {
                        le.insert(Text::new(label));
                    }
                    if let Ok(mut ve) = world.get_entity_mut(v_ent) {
                        ve.insert(Text::new(value));
                    }
                    if let Ok(mut de) = world.get_entity_mut(d_ent) {
                        let show = !delta.is_empty();
                        de.insert(Text::new(delta));
                        apply_paint(&mut de, d_paint);
                        set_display(&mut de, show);
                    }
                });
            });
    }
}

fn delta_paint(delta: &str) -> TextPaint {
    if delta.starts_with('-') {
        TextPaint::Fixed(TONE_DANGER)
    } else if delta.starts_with('+') {
        TextPaint::Fixed(TONE_SUCCESS)
    } else {
        TextPaint::Token(tokens::TEXT_ACCENT)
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
        super::ProgressWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let pct = super::progress_pct(el);
        let label = el.prop_str("label").unwrap_or("");
        let l_ent = ctx
            .commands
            .spawn_scene(sans_text_scene(
                String::from(label),
                font::S,
                FontWeight::NORMAL,
                tokens::TEXT_DIM,
            ))
            .insert(Node {
                display: if label.is_empty() {
                    Display::None
                } else {
                    Display::Flex
                },
                ..Default::default()
            })
            .id();

        let fill = ctx
            .commands
            .spawn((
                Node {
                    width: percent(pct),
                    height: percent(100),
                    border_radius: BorderRadius::all(radius::M),
                    ..Default::default()
                },
                ThemeBackgroundColor(tokens::SLIDER_BAR),
            ))
            .id();

        let track = ctx
            .commands
            .spawn((
                Node {
                    width: percent(100),
                    height: px(8),
                    border_radius: BorderRadius::all(radius::M),
                    ..Default::default()
                },
                ThemeBackgroundColor(tokens::SLIDER_BG),
            ))
            .add_child(fill)
            .id();

        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    row_gap: space::S,
                    width: percent(100),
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
        let pct = super::progress_pct(next);
        let label = String::from(next.prop_str("label").unwrap_or(""));
        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some((l_ent, f_ent)) = e.get::<ProgressHandles>().map(|h| (h.label, h.fill))
                else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut le) = world.get_entity_mut(l_ent) {
                        let show = !label.is_empty();
                        le.insert(Text::new(label));
                        set_display(&mut le, show);
                    }
                    if let Ok(mut fe) = world.get_entity_mut(f_ent)
                        && let Some(mut node) = fe.get_mut::<Node>()
                    {
                        node.width = percent(pct);
                    }
                });
            });
    }
}

// ── Interactive controls (Feathers native) ──────────────────────────────────

#[derive(Component, Clone, Copy, Default)]
struct OpenUiButtonCaption;

#[derive(Component)]
struct ButtonActionState {
    surface: Entity,
    plan: OpenUiActionPlan,
    form_name: Option<String>,
    queue: OpenUiInteractionQueue,
}

fn on_button_activate(activate: On<Activate>, q: Query<&ButtonActionState>) {
    if let Ok(state) = q.get(activate.event_target()) {
        state.queue.push(OpenUiInteraction::TriggerAction {
            surface: state.surface,
            plan: state.plan.clone(),
            form_name: state.form_name.clone(),
        });
    }
}

struct ButtonWidget;

impl OpenUiWidget for ButtonWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::ButtonWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let label = String::from(el.prop_str("label").unwrap_or("Button"));
        let raw_variant = el.prop_str("variant");
        let variant = match raw_variant {
            Some("primary") => ButtonVariant::Primary,
            _ => ButtonVariant::Normal,
        };
        let danger = raw_variant == Some("danger");
        let plan = super::button_action_plan(el, &label);
        let disabled = el.prop_bool("disabled").unwrap_or(false);
        let form_name = ctx.form_name.map(String::from);

        let mut ec = ctx.commands.spawn_scene(bsn! {
            @FeathersButton {
                @variant: variant,
                @caption: bsn! {
                    @caption(label)
                    OpenUiButtonCaption
                },
            }
        });
        ec.insert(ButtonActionState {
            surface: ctx.surface,
            plan,
            form_name,
            queue: ctx.interactions.clone(),
        })
        .observe(on_button_activate);
        if disabled {
            ec.insert(InteractionDisabled);
        }
        if danger {
            ec.queue(|mut e: EntityWorldMut| {
                let root = e.id();
                e.world_scope(|world| {
                    if let Some(cap) = find_descendant::<OpenUiButtonCaption>(world, root)
                        && let Ok(mut ce) = world.get_entity_mut(cap)
                    {
                        ce.remove::<ThemedText>().insert(TextColor(TONE_DANGER));
                    }
                });
            });
        }
        OpenUiSpawnedWidget::new(ec.id())
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let label = String::from(next.prop_str("label").unwrap_or("Button"));
        let raw_variant = next.prop_str("variant");
        let variant = match raw_variant {
            Some("primary") => ButtonVariant::Primary,
            _ => ButtonVariant::Normal,
        };
        let prev_danger = prev.prop_str("variant") == Some("danger");
        let danger = raw_variant == Some("danger");
        let plan = super::button_action_plan(next, &label);
        let disabled = next.prop_bool("disabled").unwrap_or(false);
        let form_name = ctx.form_name.map(String::from);
        let surface = ctx.surface;
        let queue = ctx.interactions.clone();

        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                e.insert((
                    variant,
                    ButtonActionState {
                        surface,
                        plan,
                        form_name,
                        queue,
                    },
                ));
                if disabled {
                    e.insert(InteractionDisabled);
                } else {
                    e.remove::<InteractionDisabled>();
                }
                let root = e.id();
                e.world_scope(|world| {
                    if let Some(cap) = find_descendant::<OpenUiButtonCaption>(world, root)
                        && let Ok(mut ce) = world.get_entity_mut(cap)
                    {
                        ce.insert(Text::new(label));
                        if danger {
                            ce.remove::<ThemedText>().insert(TextColor(TONE_DANGER));
                        } else if prev_danger {
                            ce.insert(ThemedText);
                        }
                    }
                });
            });
    }
}

#[derive(Component, Clone, Copy, Default)]
struct OpenUiCheckboxCaption;

#[derive(Component)]
struct BindingControlMeta {
    surface: Entity,
    state_var: Option<String>,
    form_name: Option<String>,
    field_name: Option<String>,
    queue: OpenUiInteractionQueue,
}

impl BindingControlMeta {
    fn from_element(ctx: &OpenUiWidgetContext, el: &OpenUiElement, prop: &str) -> Self {
        Self {
            surface: ctx.surface,
            state_var: el.bindings.get(prop).cloned(),
            form_name: ctx.form_name.map(String::from),
            field_name: el.prop_str("name").map(String::from),
            queue: ctx.interactions.clone(),
        }
    }

    fn emit(&self, component_type: &'static str, value: OpenUiValue) {
        self.queue.push(OpenUiInteraction::UpdateBinding {
            surface: self.surface,
            state_var: self.state_var.clone(),
            form_name: self.form_name.clone(),
            field_name: self.field_name.clone(),
            component_type,
            value,
        });
    }
}

fn on_checkbox_change(
    ev: On<ValueChange<bool>>,
    q: Query<&BindingControlMeta>,
    mut commands: Commands,
) {
    let Ok(meta) = q.get(ev.source) else {
        return;
    };
    if ev.value {
        commands.entity(ev.source).insert(Checked);
    } else {
        commands.entity(ev.source).remove::<Checked>();
    }
    meta.emit("checkbox", OpenUiValue::Bool(ev.value));
}

struct CheckboxWidget;

impl OpenUiWidget for CheckboxWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::CheckboxWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let checked = el.prop_bool("checked").unwrap_or(false);
        let label = String::from(
            el.prop_str("label")
                .or_else(|| el.prop_str("name"))
                .unwrap_or(""),
        );
        let disabled = el.prop_bool("disabled").unwrap_or(false);
        let meta = BindingControlMeta::from_element(ctx, el, "checked");

        let mut ec = ctx.commands.spawn_scene(bsn! {
            @FeathersCheckbox {
                @caption: bsn! {
                    @caption(label)
                    OpenUiCheckboxCaption
                },
            }
        });
        ec.insert(meta).observe(on_checkbox_change);
        if checked {
            ec.insert(Checked);
        }
        if disabled {
            ec.insert(InteractionDisabled);
        }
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
        let checked = next.prop_bool("checked").unwrap_or(false);
        let label = String::from(
            next.prop_str("label")
                .or_else(|| next.prop_str("name"))
                .unwrap_or(""),
        );
        let disabled = next.prop_bool("disabled").unwrap_or(false);
        let meta = BindingControlMeta::from_element(ctx, next, "checked");

        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                e.insert(meta);
                if checked {
                    e.insert(Checked);
                } else {
                    e.remove::<Checked>();
                }
                if disabled {
                    e.insert(InteractionDisabled);
                } else {
                    e.remove::<InteractionDisabled>();
                }
                let root = e.id();
                e.world_scope(|world| {
                    if let Some(cap) = find_descendant::<OpenUiCheckboxCaption>(world, root)
                        && let Ok(mut ce) = world.get_entity_mut(cap)
                    {
                        ce.insert(Text::new(label));
                    }
                });
            });
    }
}

#[derive(Component)]
struct SliderHandles {
    slider: Entity,
    label: Entity,
}

fn on_slider_change(
    ev: On<ValueChange<f32>>,
    q: Query<&BindingControlMeta>,
    mut commands: Commands,
) {
    let Ok(meta) = q.get(ev.source) else {
        return;
    };
    commands.entity(ev.source).insert(SliderValue(ev.value));
    meta.emit("slider", OpenUiValue::Number(f64::from(ev.value)));
}

struct SliderWidget;

impl OpenUiWidget for SliderWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::SliderWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let min = el.prop_f64("min").unwrap_or(0.0) as f32;
        let max = el.prop_f64("max").unwrap_or(100.0) as f32;
        let val = el.prop_f64("value").map_or(min, |v| v as f32);
        let step = el.prop_f64("step").map(|v| v as f32);
        let precision = slider_precision(step);
        let label_text = String::from(
            el.prop_str("label")
                .or_else(|| el.prop_str("name"))
                .unwrap_or(""),
        );

        let label_ent = ctx
            .commands
            .spawn_scene(sans_text_scene(
                label_text.clone(),
                font::S,
                FontWeight::NORMAL,
                tokens::TEXT_DIM,
            ))
            .insert(Node {
                display: if label_text.is_empty() {
                    Display::None
                } else {
                    Display::Flex
                },
                ..Default::default()
            })
            .id();

        let meta = BindingControlMeta::from_element(ctx, el, "value");
        let mut slider_ec = ctx.commands.spawn_scene(bsn! {
            @FeathersSlider {
                @min: min,
                @max: max,
            }
            Node {
                width: percent(100),
                flex_grow: 0.0,
            }
            SliderValue(val)
            SliderPrecision(precision)
        });
        if let Some(s) = step {
            slider_ec.insert(SliderStep(s));
        }
        let slider = slider_ec.insert(meta).observe(on_slider_change).id();

        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    row_gap: space::S,
                    width: percent(100),
                    ..Default::default()
                },
                SliderHandles {
                    slider,
                    label: label_ent,
                },
            ))
            .add_children(&[label_ent, slider])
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
        let precision = slider_precision(step);
        let label_text = String::from(
            next.prop_str("label")
                .or_else(|| next.prop_str("name"))
                .unwrap_or(""),
        );
        let meta = BindingControlMeta::from_element(ctx, next, "value");

        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some((s_ent, l_ent)) = e.get::<SliderHandles>().map(|h| (h.slider, h.label))
                else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut le) = world.get_entity_mut(l_ent) {
                        let show = !label_text.is_empty();
                        le.insert(Text::new(label_text));
                        set_display(&mut le, show);
                    }
                    if let Ok(mut se) = world.get_entity_mut(s_ent) {
                        se.insert((
                            SliderRange::new(min, max),
                            SliderValue(val),
                            SliderPrecision(precision),
                            meta,
                        ));
                        if let Some(s) = step {
                            se.insert(SliderStep(s));
                        } else {
                            se.remove::<SliderStep>();
                        }
                    }
                });
            });
    }
}

fn slider_precision(step: Option<f32>) -> i32 {
    match step {
        Some(s) if s.fract() == 0.0 => 0,
        Some(_) => 2,
        None => 1,
    }
}

#[derive(Component)]
struct SelectMeta {
    binding: BindingControlMeta,
    values: Vec<String>,
    labels: Vec<String>,
}

fn on_select_change(
    ev: On<ValueChange<Entity>>,
    q_select: Query<&SelectMeta>,
    q_opt: Query<&OptionIndex>,
) {
    let Ok(meta) = q_select.get(ev.source) else {
        return;
    };
    let Ok(opt) = q_opt.get(ev.value) else {
        return;
    };
    if let Some(val) = meta.values.get(opt.0) {
        meta.binding
            .emit("select", OpenUiValue::String(val.clone()));
    }
}

fn select_options(el: &OpenUiElement) -> (Vec<String>, Vec<String>, Option<usize>) {
    let mut values = Vec::new();
    let mut labels = Vec::new();
    if let Some(items) = el.prop_array("options") {
        for item in items {
            if let Some(opt) = item.as_element() {
                let value = String::from(opt.prop_str("value").unwrap_or(""));
                let label = String::from(opt.prop_str("label").unwrap_or(&value));
                values.push(value);
                labels.push(label);
            }
        }
    }
    let current = el.prop_str("value");
    let selected_idx = current.and_then(|cur| values.iter().position(|v| v == cur));
    (values, labels, selected_idx)
}

struct SelectWidget;

impl OpenUiWidget for SelectWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::SelectWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let (values, labels, selected_idx) = select_options(el);
        let meta = SelectMeta {
            binding: BindingControlMeta::from_element(ctx, el, "value"),
            values,
            labels: labels.clone(),
        };

        let root = ctx
            .commands
            .spawn_scene(bsn! {
                @FeathersSelect {
                    @options: list_rows_from_strings(labels, selected_idx),
                }
                Node {
                    width: percent(100),
                    min_width: px(0),
                }
            })
            .insert(meta)
            .observe(on_select_change)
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
        let (values, labels, selected_idx) = select_options(next);
        let meta = SelectMeta {
            binding: BindingControlMeta::from_element(ctx, next, "value"),
            values: values.clone(),
            labels: labels.clone(),
        };

        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let options_changed = e
                    .get::<SelectMeta>()
                    .is_none_or(|prev| prev.values != values || prev.labels != labels);
                if options_changed {
                    e.despawn_related::<Children>();
                    let _ = e.apply_scene(bsn! {
                        @FeathersSelect {
                            @options: list_rows_from_strings(labels, selected_idx),
                        }
                        Node {
                            width: percent(100),
                            min_width: px(0),
                        }
                    });
                    e.insert(meta);
                    return;
                }
                e.insert(meta);
                let Some(idx) = selected_idx else {
                    return;
                };
                let select_ent = e.id();
                e.world_scope(|world| {
                    let mut stack = vec![select_ent];
                    let mut target_row = None;
                    while let Some(cur) = stack.pop() {
                        if world.get::<OptionIndex>(cur).is_some_and(|o| o.0 == idx) {
                            target_row = Some(cur);
                            break;
                        }
                        if let Some(children) = world.get::<Children>(cur) {
                            stack.extend(children.iter());
                        }
                    }
                    if let Some(row) = target_row
                        && world.get::<Selected>(row).is_none()
                    {
                        world.trigger(SetSelected {
                            entity: select_ent,
                            row,
                        });
                    }
                });
            });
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

#[derive(Component)]
struct InputHandles {
    input: Entity,
}

#[derive(Component)]
struct InputMeta {
    binding: BindingControlMeta,
    on_submit: Option<OpenUiActionPlan>,
    last_emitted: String,
}

fn on_input_edit_change(ev: On<TextEditChange>, mut q: Query<(&EditableText, &mut InputMeta)>) {
    let Ok((editable, mut meta)) = q.get_mut(ev.event_target()) else {
        return;
    };
    let text = String::from(editable.value());
    if text == meta.last_emitted {
        return;
    }
    meta.last_emitted = text.clone();
    meta.binding.emit("input", OpenUiValue::String(text));
}

fn on_input_key_down(
    mut ev: On<FocusedInput<KeyboardInput>>,
    q: Query<&InputMeta>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
) {
    if !ev.input.state.is_pressed() || ev.input.logical_key != BevyKey::Enter {
        return;
    }
    let shift = keys.is_some_and(|k| k.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    if shift {
        return;
    }
    let Ok(meta) = q.get(ev.event_target()) else {
        return;
    };
    let Some(plan) = &meta.on_submit else {
        return;
    };
    ev.propagate(false);
    meta.binding.queue.push(OpenUiInteraction::TriggerAction {
        surface: meta.binding.surface,
        plan: plan.clone(),
        form_name: meta.binding.form_name.clone(),
    });
}

struct InputWidget;

impl OpenUiWidget for InputWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::InputWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let placeholder = String::from(el.prop_str("placeholder").unwrap_or(""));
        let initial_val = String::from(el.prop_str("value").unwrap_or(""));
        let on_submit = el
            .prop("onSubmit")
            .and_then(OpenUiValue::as_action)
            .cloned();
        let meta = InputMeta {
            binding: BindingControlMeta::from_element(ctx, el, "value"),
            on_submit,
            last_emitted: initial_val.clone(),
        };

        let mut input_ec = ctx.commands.spawn_scene(bsn! { @FeathersTextInput });
        input_ec
            .insert((Placeholder::new(placeholder), meta))
            .observe(on_input_edit_change)
            .observe(on_input_key_down);
        if !initial_val.is_empty() {
            input_ec.queue(move |mut e: EntityWorldMut| {
                if let Some(mut editable) = e.get_mut::<EditableText>() {
                    editable.queue_edit(TextEdit::Insert(initial_val.into()));
                }
            });
        }
        let input_ent = input_ec.id();

        let root = ctx
            .commands
            .spawn_scene(bsn! {
                @FeathersTextInputContainer
                Node {
                    width: percent(100),
                    min_width: px(0),
                    flex_grow: 0.0,
                    padding: UiRect::horizontal(px(8)),
                }
            })
            .insert(InputHandles { input: input_ent })
            .add_child(input_ent)
            .id();

        OpenUiSpawnedWidget::new(root)
    }

    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        _content: Entity,
        prev: &OpenUiElement,
        next: &OpenUiElement,
    ) {
        let placeholder = String::from(next.prop_str("placeholder").unwrap_or(""));
        let prev_val = String::from(prev.prop_str("value").unwrap_or(""));
        let next_val = String::from(next.prop_str("value").unwrap_or(""));
        let on_submit = next
            .prop("onSubmit")
            .and_then(OpenUiValue::as_action)
            .cloned();
        let binding = BindingControlMeta::from_element(ctx, next, "value");

        ctx.commands
            .entity(entity)
            .queue(move |mut e: EntityWorldMut| {
                let Some(input_ent) = e.get::<InputHandles>().map(|h| h.input) else {
                    return;
                };
                e.world_scope(|world| {
                    let Ok(mut ie) = world.get_entity_mut(input_ent) else {
                        return;
                    };
                    if let Some(mut ph) = ie.get_mut::<Placeholder>()
                        && ph.text != placeholder
                    {
                        ph.text = placeholder;
                    }
                    let should_sync = ie.get_mut::<InputMeta>().is_some_and(|mut meta| {
                        meta.binding = binding;
                        meta.on_submit = on_submit;
                        if prev_val != next_val && next_val != meta.last_emitted {
                            meta.last_emitted = next_val.clone();
                            true
                        } else {
                            false
                        }
                    });
                    if should_sync && let Some(mut editable) = ie.get_mut::<EditableText>() {
                        editable.queue_edit(TextEdit::SelectAll);
                        if next_val.is_empty() {
                            editable.queue_edit(TextEdit::Delete);
                        } else {
                            editable.queue_edit(TextEdit::Insert(next_val.into()));
                        }
                    }
                });
            });
    }
}

// ── Forms & Tables ──────────────────────────────────────────────────────────

struct FormControlWidget;

impl OpenUiWidget for FormControlWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::FormControlWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let label_ent = ctx
            .commands
            .spawn_scene(sans_text_scene(
                String::from(el.prop_str("label").unwrap_or("")),
                font::S,
                FontWeight::MEDIUM,
                tokens::TEXT_DIM,
            ))
            .id();
        let field_slot = ctx
            .commands
            .spawn(Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                width: percent(100),
                ..Default::default()
            })
            .id();
        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    row_gap: space::S,
                    width: percent(100),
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
                let Some(l_ent) = e.get::<SingleChildText>().map(|h| h.0) else {
                    return;
                };
                e.world_scope(|world| {
                    if let Ok(mut le) = world.get_entity_mut(l_ent) {
                        le.insert(Text::new(label));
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
        super::FormControlWidget.child_slots(_root, content, element)
    }
}

struct TableWidget;

impl OpenUiWidget for TableWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::TableWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, _el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let root = ctx
            .commands
            .spawn((
                Node {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    column_gap: space::L,
                    padding: UiRect::all(px(8)),
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(radius::M),
                    width: percent(100),
                    min_width: px(0),
                    ..Default::default()
                },
                ThemeBackgroundColor(tokens::SUBPANE_BODY_BG),
                ThemeBorderColor(tokens::SUBPANE_BODY_BORDER),
                Propagate::<ThemeContext>(ThemeContext(SurfaceLevel::Higher)),
            ))
            .id();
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
        root: Entity,
        content: Entity,
        element: &'a OpenUiElement,
    ) -> Vec<OpenUiChildSlot<'a>> {
        super::TableWidget.child_slots(root, content, element)
    }
}

struct ColWidget;

impl OpenUiWidget for ColWidget {
    fn spec(&self) -> OpenUiComponentSpec {
        super::ColWidget.spec()
    }

    fn spawn(&self, ctx: &mut OpenUiWidgetContext, el: &OpenUiElement) -> OpenUiSpawnedWidget {
        let root = ctx
            .commands
            .spawn(Node {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                row_gap: space::S,
                flex_grow: 1.0,
                min_width: px(0),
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
        ctx.commands.entity(entity).despawn_related::<Children>();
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
        .spawn_scene(sans_text_scene(
            String::from(el.prop_str("label").unwrap_or("")),
            font::XS,
            FontWeight::SEMIBOLD,
            tokens::TEXT_DIM,
        ))
        .id();
    let rule = ctx
        .commands
        .spawn((
            Node {
                width: percent(100),
                height: px(1),
                margin: UiRect::bottom(space::XS),
                ..Default::default()
            },
            ThemeBackgroundColor(tokens::PANE_HEADER_DIVIDER),
        ))
        .id();
    ctx.commands.entity(root).add_children(&[header, rule]);

    if let Some(items) = el.prop_array("data") {
        for item in items {
            let cell = ctx
                .commands
                .spawn_scene(sans_text_scene(
                    item.to_display_string(),
                    font::S,
                    FontWeight::NORMAL,
                    tokens::TEXT_MAIN,
                ))
                .id();
            ctx.commands.entity(root).add_child(cell);
        }
    }
}
