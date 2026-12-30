//! What decides the colors of views: [`ColorScheme`] and [`Theme`].

use alloc::{collections::BTreeMap, string::String};

use bevy_ecs::{reflect::ReflectResource, resource::Resource};
use bevy_platform::collections::HashMap;
use bevy_reflect::{prelude::ReflectDefault, Reflect, ReflectDeserialize, ReflectSerialize};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::tailwind::parse_tailwind_color;

/// Whether views are on a light or a dark screen. Text without a color of its own fits it, and
/// classes such as `dark:text-white` only count on a dark one.
///
/// The app sets this, because only it knows what the user prefers. All views follow when it
/// changes.
#[derive(Resource, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[reflect(Resource, Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ColorScheme {
    /// Dark text on a light background.
    Light,
    /// Light text on a dark background, as in the default colors of Bevy.
    #[default]
    Dark,
}

/// Names for colors. Views use them in classes such as `text-primary` or `bg-popup/50` to say what
/// a color is for, and this says what it looks like.
///
/// All views follow when the app inserts, changes, or removes it. A color with a name that Tailwind
/// has too, such as `white`, replaces the one of Tailwind.
#[derive(Resource, Reflect, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[reflect(Resource, Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    /// The colors by their names.
    pub colors: BTreeMap<String, ThemeColor>,
}

/// What a color of a [`Theme`] looks like in each [`ColorScheme`], written as in a class of
/// Tailwind, such as `zinc-900` or `[#e3e5ef]`.
#[derive(Reflect, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[reflect(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemeColor {
    /// The color for [`ColorScheme::Light`].
    pub light: String,
    /// The color for [`ColorScheme::Dark`].
    pub dark: String,
}

/// The colors of a [`Theme`] in one [`ColorScheme`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResolvedTheme {
    color_scheme: ColorScheme,
    /// Straight sRGB `[r, g, b, a]` floats in `0.0..=1.0`, by name.
    colors: HashMap<String, [f32; 4]>,
}

impl ResolvedTheme {
    /// Finds out what the colors of `theme` look like. Leaves out values that Tailwind does not
    /// know.
    #[must_use]
    pub fn new(theme: Option<&Theme>, color_scheme: ColorScheme) -> Self {
        let mut colors = HashMap::default();
        for (name, color) in theme.into_iter().flat_map(|theme| &theme.colors) {
            let value = match color_scheme {
                ColorScheme::Light => &color.light,
                ColorScheme::Dark => &color.dark,
            };
            if let Some(rgba) = parse_tailwind_color(value) {
                colors.insert(name.clone(), rgba);
            } else {
                warn!(target: "bevy_ui_js", name, value, "the theme has an unknown color");
            }
        }
        Self {
            color_scheme,
            colors,
        }
    }

    /// Returns the color scheme that the colors are for.
    #[must_use]
    pub fn color_scheme(&self) -> ColorScheme {
        self.color_scheme
    }

    /// Returns the color called `name`, if the theme has it.
    #[must_use]
    pub fn color(&self, name: &str) -> Option<[f32; 4]> {
        self.colors.get(name).copied()
    }
}
