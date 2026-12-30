//! Sandboxed ES module resolution, file mounting, and `oxc` TypeScript
//! transpilation for [`crate::JsRuntime`].
//!
//! By default, [`JsImportMap`] is empty and `import` statements cannot read any
//! host files. Callers explicitly register in-memory sources
//! ([`JsImportMap::with_module`] / [`JsImportMap::add_module`]), exact file
//! aliases ([`JsImportMap::with_file`] / [`JsImportMap::add_file`]), or
//! read-only directory mounts ([`JsImportMap::with_dir`] /
//! [`JsImportMap::add_dir`]). Relative `./` and `../` imports (and symlinks)
//! are canonicalized and confined to the mounted directory roots.

use alloc::{
    borrow::Cow,
    format,
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::module::JsModule;
use bevy_ecs::resource::Resource;
use bevy_platform::collections::HashMap;
use rquickjs::{
    loader::{ImportAttributes, Loader, Resolver},
    Ctx, Module,
};

/// Registry of importable ES modules and sandboxed read-only directory mounts.
///
/// Inserted as a Bevy [`Resource`] by [`crate::JsPlugin`] so every
/// [`crate::JsModule`] entity resolves `import` statements against the same
/// controlled set of modules.
#[derive(Resource, Clone, Debug, Default)]
pub struct JsImportMap {
    sources: HashMap<String, String>,
    files: HashMap<String, PathBuf>,
    dirs: HashMap<String, PathBuf>,
    allowed_roots: Vec<PathBuf>,
}

impl JsImportMap {
    /// Registers an in-memory [`JsModule`] under its `module.name` specifier.
    pub fn add_module(&mut self, module: JsModule) {
        self.sources.insert(module.name, module.source);
    }

    /// Builder variant of [`Self::add_module`].
    #[must_use]
    pub fn with_module(mut self, module: JsModule) -> Self {
        self.add_module(module);
        self
    }

    /// Returns the in-memory [`JsModule`] registered under `name`.
    #[must_use]
    pub fn get_module(&self, name: &str) -> Option<JsModule> {
        let source = self.sources.get(name)?;
        Some(JsModule::name(name).from_source(source))
    }

    /// Maps an exact `specifier` (e.g., `"three/webgpu"`) to a host file path.
    ///
    /// Relative imports inside that file are confined to its parent directory.
    pub fn add_file(&mut self, specifier: impl Into<String>, path: impl Into<PathBuf>) {
        let path = path.into();
        let parent = match path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        self.allow_root(parent);
        self.files.insert(specifier.into(), path);
    }

    /// Builder variant of [`Self::add_file`].
    #[must_use]
    pub fn with_file(mut self, specifier: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        self.add_file(specifier, path);
        self
    }

    /// Mounts a specifier `prefix` (e.g., `"@app/"` or `"three/addons/"`) onto
    /// a sandboxed read-only host directory.
    ///
    /// When multiple prefixes match, the longest prefix wins deterministically.
    pub fn add_dir(&mut self, prefix: impl Into<String>, dir: impl Into<PathBuf>) {
        let dir = dir.into();
        self.allow_root(&dir);
        self.dirs.insert(prefix.into(), dir);
    }

    /// Builder variant of [`Self::add_dir`].
    #[must_use]
    pub fn with_dir(mut self, prefix: impl Into<String>, dir: impl Into<PathBuf>) -> Self {
        self.add_dir(prefix, dir);
        self
    }

    /// Resolves `specifier` imported from `importer` against registered sources
    /// and mounted paths. Returns `None` if not found or outside mounted roots.
    #[must_use]
    pub fn resolve(&self, importer: &str, specifier: &str) -> Option<String> {
        if self.sources.contains_key(specifier) {
            return Some(specifier.to_string());
        }
        if let Some(path) = self.files.get(specifier)
            && let Some(canonical) = self.resolve_confined_file(path)
        {
            return Some(canonical.to_string_lossy().into_owned());
        }
        if let Some(canonical) = self.resolve_mounted_dir(specifier) {
            return Some(canonical.to_string_lossy().into_owned());
        }
        if specifier.starts_with("./") || specifier.starts_with("../") {
            if let Some(virtual_key) = resolve_virtual_relative(importer, specifier)
                && self.sources.contains_key(&virtual_key)
            {
                return Some(virtual_key);
            }
            if let Some(base_dir) = Path::new(importer).parent()
                && let Some(joined) = join_relative_specifier(base_dir, specifier)
                && let Some(canonical) = self.resolve_confined_file(&joined)
            {
                return Some(canonical.to_string_lossy().into_owned());
            }
        }
        None
    }

    fn resolve_mounted_dir(&self, specifier: &str) -> Option<PathBuf> {
        // Match the longest registered prefix so nested mounts are deterministic.
        let mut best: Option<(&str, &PathBuf)> = None;
        for (prefix, dir) in &self.dirs {
            if specifier.starts_with(prefix.as_str())
                && best.is_none_or(|(prev, _)| prefix.len() > prev.len())
            {
                best = Some((prefix.as_str(), dir));
            }
        }
        let (prefix, dir) = best?;
        let relative = specifier.strip_prefix(prefix)?;
        let joined = join_within_root(dir, relative)?;
        self.resolve_confined_file(&joined)
    }

    fn allow_root(&mut self, dir: &Path) {
        let canonical = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if !self.allowed_roots.contains(&canonical) {
            self.allowed_roots.push(canonical);
        }
    }

    /// Canonicalizes `candidate` (following symlinks) and confirms it is a file
    /// inside one of `allowed_roots`.
    fn resolve_confined_file(&self, candidate: &Path) -> Option<PathBuf> {
        let canonical = fs::canonicalize(candidate).ok()?;
        if !canonical.is_file() {
            return None;
        }
        self.allowed_roots
            .iter()
            .any(|root| canonical.starts_with(root))
            .then_some(canonical)
    }
}

/// Validates and applies ESM `/`-separated path segments onto `segments`.
///
/// Rejects backslashes, NUL bytes, Windows drive-letter prefixes (e.g., `C:`),
/// and `..` segments that would underflow past the start of `segments`.
fn apply_specifier_segments<'a>(segments: &mut Vec<&'a str>, path: &'a str) -> Option<()> {
    if path.contains(['\\', '\0']) {
        return None;
    }
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            other if has_drive_prefix(other) => return None,
            other => segments.push(other),
        }
    }
    Some(())
}

fn has_drive_prefix(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Joins an ESM relative specifier under `root` using OS-native path separators,
/// rejecting leading `/`, backslashes, drive prefixes, and escapes above `root`.
pub(crate) fn join_within_root(root: &Path, relative: &str) -> Option<PathBuf> {
    if relative.starts_with('/') {
        return None;
    }
    let mut segments = Vec::new();
    apply_specifier_segments(&mut segments, relative)?;
    if segments.is_empty() {
        return None;
    }
    let mut joined = root.to_path_buf();
    for segment in segments {
        joined.push(segment);
    }
    Some(joined)
}

/// Joins a relative `./` or `../` ESM specifier onto a host directory using
/// OS-native path operations. Callers must still check confinement via
/// [`JsImportMap::resolve_confined_file`].
fn join_relative_specifier(base_dir: &Path, specifier: &str) -> Option<PathBuf> {
    if specifier.contains(['\\', '\0']) {
        return None;
    }
    let mut path = base_dir.to_path_buf();
    let mut pushed_file = false;
    for segment in specifier.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if !path.pop() {
                    return None;
                }
                pushed_file = false;
            }
            other if has_drive_prefix(other) => return None,
            other => {
                path.push(other);
                pushed_file = true;
            }
        }
    }
    pushed_file.then_some(path)
}

/// Resolves a `./` or `../` ESM specifier relative to an in-memory key.
fn resolve_virtual_relative(importer: &str, specifier: &str) -> Option<String> {
    let mut segments = Vec::new();
    apply_specifier_segments(&mut segments, importer)?;
    segments.pop(); // Drop the importer's own filename segment.
    apply_specifier_segments(&mut segments, specifier)?;
    (!segments.is_empty()).then(|| segments.join("/"))
}

/// Strips TypeScript syntax from `.ts` / `.tsx` modules via `oxc`.
///
/// Plain `.js` / `.mjs` modules pass through without copying.
pub(crate) fn transpile_if_typescript<'a>(
    name: &str,
    source: &'a str,
) -> Result<Cow<'a, str>, String> {
    let is_tsx = name.ends_with(".tsx");
    let is_jsx = name.ends_with(".jsx");
    let is_ts = name.ends_with(".ts");
    if !is_ts && !is_tsx && !is_jsx {
        return Ok(Cow::Borrowed(source));
    }

    use oxc::{
        allocator::Allocator,
        codegen::Codegen,
        parser::Parser,
        semantic::SemanticBuilder,
        span::SourceType,
        transformer::{JsxRuntime, TransformOptions, Transformer},
    };

    let allocator = Allocator::default();
    let source_type = if is_tsx {
        SourceType::tsx().with_module(true)
    } else if is_jsx {
        SourceType::jsx().with_module(true)
    } else {
        SourceType::ts().with_module(true)
    };
    let parsed = Parser::new(&allocator, source, source_type).parse();
    if let Some(diagnostic) = parsed.diagnostics.first() {
        return Err(format!(
            "TypeScript/JSX parse error in `{name}`: {diagnostic}"
        ));
    }
    let mut program = parsed.program;
    let scoping = SemanticBuilder::new()
        .build(&program)
        .semantic
        .into_scoping();
    let mut options = TransformOptions::default();
    if is_tsx || is_jsx {
        options.jsx.jsx_plugin = true;
        options.jsx.runtime = JsxRuntime::Automatic;
        options.jsx.import_source = Some(String::from("bevy/ui"));
    }
    let transformed = Transformer::new(&allocator, Path::new(name), &options)
        .build_with_scoping(scoping, &mut program);
    if let Some(diagnostic) = transformed.diagnostics.first() {
        return Err(format!(
            "TypeScript transform error in `{name}`: {diagnostic}"
        ));
    }
    Ok(Cow::Owned(Codegen::new().build(&program).code))
}

impl JsImportMap {
    /// Installs this import map as the ES module resolver and loader on `rt`.
    pub(crate) fn install_on(self, rt: &rquickjs::Runtime) {
        let shared = Arc::new(self);
        rt.set_loader(
            JsModuleResolver(Arc::clone(&shared)),
            JsModuleLoader(shared),
        );
    }
}

/// Resolves ES module import specifiers via [`JsImportMap`].
struct JsModuleResolver(Arc<JsImportMap>);

impl Resolver for JsModuleResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attrs: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        self.0
            .resolve(base, name)
            .ok_or_else(|| rquickjs::Error::new_resolving_message(base, name, "module not found"))
    }
}

/// Loads and transpiles resolved ES modules via [`JsImportMap`].
struct JsModuleLoader(Arc<JsImportMap>);

impl Loader for JsModuleLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attrs: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js>> {
        let source = if let Some(in_memory) = self.0.sources.get(name) {
            Cow::Borrowed(in_memory.as_str())
        } else {
            let text = fs::read_to_string(name).map_err(|err| {
                rquickjs::Error::new_loading_message(
                    name,
                    format!("failed to read `{name}`: {err}"),
                )
            })?;
            Cow::Owned(text)
        };
        let js = transpile_if_typescript(name, &source)
            .map_err(|err| rquickjs::Error::new_loading_message(name, err))?;
        Module::declare(ctx.clone(), name, js.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_within_root_validates_and_normalizes() {
        let root = Path::new("mounted");
        assert_eq!(
            join_within_root(root, "sub/../a.js"),
            Some(root.join("a.js"))
        );
        assert_eq!(
            join_within_root(root, "./a/./b.js"),
            Some(root.join("a").join("b.js"))
        );
        // Rejects escapes, leading slashes, backslashes, NUL bytes, drive prefixes, and empty paths.
        assert!(join_within_root(root, "../secret.js").is_none());
        assert!(join_within_root(root, "sub/../../secret.js").is_none());
        assert!(join_within_root(root, "/etc/passwd").is_none());
        assert!(join_within_root(root, r"sub\..\secret.js").is_none());
        assert!(join_within_root(root, "a\0b.js").is_none());
        assert!(join_within_root(root, "C:secret.js").is_none());
        assert!(join_within_root(root, "").is_none());
        assert!(join_within_root(root, "./").is_none());
    }

    #[test]
    fn virtual_relative_normalizes_and_blocks_underflow() {
        assert_eq!(
            resolve_virtual_relative("main.js", "./math.js").as_deref(),
            Some("math.js")
        );
        assert_eq!(
            resolve_virtual_relative("./app/main.js", "./util.js").as_deref(),
            Some("app/util.js")
        );
        assert_eq!(
            resolve_virtual_relative("a/b/main.js", "../c.js").as_deref(),
            Some("a/c.js")
        );
        assert!(resolve_virtual_relative("main.js", "../escape.js").is_none());
        assert!(resolve_virtual_relative("main.js", "./").is_none());
        assert!(resolve_virtual_relative("app/main.js", r".\win.js").is_none());
    }
}
