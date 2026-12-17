//! Bevy ECS components and resources for `bevy_threejs`.

use alloc::string::String;
use std::path::PathBuf;

use bevy_ecs::{component::Component, resource::Resource};

use crate::runtime::ModuleRegistry;

/// Attach to a Bevy `Camera3d` entity to render a vanilla `three.js r187` `WebGPURenderer`
/// scene directly into that camera's `ViewTarget`.
#[derive(Component, Clone)]
pub struct ThreeJsCamera {
    /// ES module entry source (may `import * as THREE from "three/webgpu"` and `"three/tsl"`).
    pub script: String,
    /// Optional per-camera override for the `three.js/build` directory.
    pub three_build_dir: Option<PathBuf>,
    /// Whether this camera currently renders via `three.js`.
    pub enabled: bool,
    /// Monotonic revision bumped whenever `script` changes to trigger reload.
    pub revision: u64,
}

impl ThreeJsCamera {
    /// Create a new [`ThreeJsCamera`] from an ES module script string.
    pub fn new(script: impl Into<String>) -> Self {
        Self {
            script: script.into(),
            three_build_dir: None,
            enabled: true,
            revision: 1,
        }
    }

    /// Override the `three.js/build` directory for this camera.
    pub fn with_three_build_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.three_build_dir = Some(dir.into());
        self
    }
}

/// Global ES module registry resource shared by all [`ThreeJsCamera`] entities.
#[derive(Resource, Clone, Default)]
pub struct ThreeJsModules {
    /// Underlying module registry (`three.js/build` directory + in-memory modules).
    pub registry: ModuleRegistry,
}

impl ThreeJsModules {
    /// Create a [`ThreeJsModules`] pointing at a `three.js` `build/` directory.
    pub fn from_three_build_dir(dir: impl Into<PathBuf>) -> Self {
        Self {
            registry: ModuleRegistry::default().with_three_build_dir(dir),
        }
    }
}
