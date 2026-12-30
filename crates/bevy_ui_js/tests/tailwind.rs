//! Unit tests for `UiJsStyle` merging and Tailwind utility parsing.

use bevy_ui_js::{
    parse_tailwind_classes, ResolvedTheme, UiJsAlign, UiJsDisplay, UiJsFlexDirection, UiJsJustify,
    UiJsLength, UiJsOverflow, UiJsPosition, UiJsStyle, UiJsTextAlign,
};

fn parse(classes: &str) -> UiJsStyle {
    parse_tailwind_classes(classes, &ResolvedTheme::default(), |class| {
        panic!("unknown class `{class}`")
    })
}

#[test]
fn parses_core_tailwind_layout_spacing_colors_and_typography() {
    let style = parse(
        "flex flex-col items-center justify-between gap-4 px-6 py-3 w-full max-w-[480px] bg-slate-900/80 border border-slate-700 rounded-xl text-2xl font-bold text-white",
    );

    assert_eq!(style.flex_direction, Some(UiJsFlexDirection::Column));
    assert_eq!(style.align_items, Some(UiJsAlign::Center));
    assert_eq!(style.justify_content, Some(UiJsJustify::SpaceBetween));
    assert_eq!(style.gap, Some(UiJsLength::Px(16.0)));
    assert_eq!(style.padding.left, Some(UiJsLength::Px(24.0)));
    assert_eq!(style.padding.top, Some(UiJsLength::Px(12.0)));
    assert_eq!(style.width, Some(UiJsLength::Percent(100.0)));
    assert_eq!(style.max_width, Some(UiJsLength::Px(480.0)));
    assert_eq!(style.border_radius, Some(12.0));
    assert_eq!(style.font_size, Some(24.0));
    assert_eq!(style.font_weight, Some(700));
    assert_eq!(style.color, Some([1.0, 1.0, 1.0, 1.0]));

    let bg = style.background_color.unwrap();
    assert!((bg[3] - 0.8).abs() < 1e-5);
}

#[test]
fn inline_style_overrides_tailwind_base_cleanly() {
    let mut base = parse("p-4 bg-slate-900 rounded-lg");
    let inline = UiJsStyle {
        border_radius: Some(20.0),
        background_color: Some([1.0, 0.0, 0.0, 1.0]),
        ..UiJsStyle::default()
    };
    base.merge(&inline);

    assert_eq!(base.padding.top, Some(UiJsLength::Px(16.0)));
    assert_eq!(base.border_radius, Some(20.0));
    assert_eq!(base.background_color, Some([1.0, 0.0, 0.0, 1.0]));
}

#[test]
fn parses_grid_positioning_overflow_per_side_borders_and_negative_spacing() {
    let style = parse(
        "grid grid-cols-3 gap-x-4 gap-y-2 relative -top-2 left-1/2 z-20 overflow-x-scroll overflow-y-hidden self-end size-8 -mx-3 border-t-2 border-b border-indigo-600 text-center font-extrabold",
    );

    assert_eq!(style.display, Some(UiJsDisplay::Grid));
    assert_eq!(style.grid_columns, Some(3));
    assert_eq!(style.column_gap, Some(UiJsLength::Px(16.0)));
    assert_eq!(style.row_gap, Some(UiJsLength::Px(8.0)));
    assert_eq!(style.position, Some(UiJsPosition::Relative));
    assert_eq!(style.inset.top, Some(UiJsLength::Px(-8.0)));
    assert_eq!(style.inset.left, Some(UiJsLength::Percent(50.0)));
    assert_eq!(style.z_index, Some(20));
    assert_eq!(style.overflow_x, Some(UiJsOverflow::Scroll));
    assert_eq!(style.overflow_y, Some(UiJsOverflow::Hidden));
    assert_eq!(style.align_self, Some(UiJsAlign::End));
    assert_eq!(style.width, Some(UiJsLength::Px(32.0)));
    assert_eq!(style.height, Some(UiJsLength::Px(32.0)));
    assert_eq!(style.margin.left, Some(UiJsLength::Px(-12.0)));
    assert_eq!(style.margin.right, Some(UiJsLength::Px(-12.0)));
    assert_eq!(style.border_width.top, Some(UiJsLength::Px(2.0)));
    assert_eq!(style.border_width.bottom, Some(UiJsLength::Px(1.0)));
    assert_eq!(style.border_width.left, None);
    assert!(style.border_color.is_some());
    assert_eq!(style.text_align, Some(UiJsTextAlign::Center));
    assert_eq!(style.font_weight, Some(800));
}

#[test]
fn parses_arbitrary_units_fractions_short_hex_and_full_palette() {
    let style = parse("w-2/5 p-[1.5rem] bg-[#f0a8] border-[#0f0] text-zinc-300 -z-10");

    assert_eq!(style.width, Some(UiJsLength::Percent(40.0)));
    assert_eq!(style.padding.top, Some(UiJsLength::Px(24.0)));
    let bg = style.background_color.unwrap();
    assert!((bg[0] - 1.0).abs() < 1e-5);
    assert!(bg[1].abs() < 1e-5);
    assert!((bg[2] - (0xaa as f32 / 255.0)).abs() < 1e-5);
    assert!((bg[3] - (0x88 as f32 / 255.0)).abs() < 1e-5);
    let border = style.border_color.unwrap();
    assert_eq!(border, [0.0, 1.0, 0.0, 1.0]);
    assert!(style.color.is_some());
    assert_eq!(style.z_index, Some(-10));

    // Spot-check shades across the expanded palette families.
    for cls in [
        "bg-neutral-950",
        "bg-stone-300",
        "bg-lime-400",
        "bg-fuchsia-600",
        "bg-rose-900/50",
        "bg-teal-200",
    ] {
        assert!(
            parse(cls).background_color.is_some(),
            "expected palette color for `{cls}`"
        );
    }
}

#[test]
fn display_and_hidden_follow_last_wins_override_semantics() {
    let visible = parse("hidden flex");
    assert_eq!(visible.hidden, Some(false));
    assert_eq!(visible.display, Some(UiJsDisplay::Flex));

    let mut hidden = parse("flex hidden");
    assert_eq!(hidden.hidden, Some(true));
    assert_eq!(hidden.display, Some(UiJsDisplay::None));

    let inline = UiJsStyle {
        display: Some(UiJsDisplay::Grid),
        ..UiJsStyle::default()
    };
    hidden.merge(&inline);
    assert_eq!(hidden.display, Some(UiJsDisplay::Grid));
    assert_eq!(hidden.hidden, Some(false));
}
