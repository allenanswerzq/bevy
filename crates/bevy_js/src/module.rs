//! [`JsModule`] — ES module name + source representation and ECS component.

use alloc::string::String;
use std::{fs, io, path::Path};

use bevy_ecs::component::Component;

/// An ES module (name/specifier plus JS or TS source text).
///
/// Used both as a Bevy [`Component`] executed per entity by [`crate::JsPlugin`]
/// and as the input to [`crate::JsRuntime::load_module`] and
/// [`crate::JsImportMap::with_module`].
///
/// Works for both self-contained single-file modules and multi-file apps using
/// `import`/`export`. When attached to an entity, top-level code runs on load,
/// mutating `JsModule` hot-reloads the runtime, optional `export function
/// update(dt)` runs every `Update`, and optional `export function unload()`
/// runs before reload or removal.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct JsModule {
    /// Module specifier or filename (e.g., `"scene.js"`, `"app.ts"`), used for
    /// diagnostics, stack traces, TypeScript detection, and relative imports.
    pub name: String,
    /// JavaScript or TypeScript ES module source text.
    pub source: String,
}

impl JsModule {
    /// Creates a [`JsModule`] with `name` and `source`.
    #[must_use]
    pub fn new(name: impl Into<String>, source: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            source: source.into(),
        }
    }

    /// Starts building a [`JsModule`] with `name`; chain [`.source(...)`](Self::source).
    #[must_use]
    pub fn name(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            source: String::new(),
        }
    }

    /// Sets the JavaScript or TypeScript source text on this [`JsModule`].
    #[must_use]
    pub fn source(mut self, source: impl Into<String>) -> Self {
        self.source = source.into();
        self
    }

    /// Reads an ES module from `path`, using `path` as its module name.
    pub fn from_file(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let source = fs::read_to_string(path)?;
        Ok(Self {
            name: path.to_string_lossy().into_owned(),
            source,
        })
    }
}
