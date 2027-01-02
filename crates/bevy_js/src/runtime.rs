//! Isolated, sandboxed `QuickJS` runtime for Bevy (`bevy_js`).
//!
//! # Mental model
//!
//! Each [`JsRuntime`] owns one independent `QuickJS` VM and context (`!Send`,
//! pinned to the thread that created it—typically Bevy's main thread):
//!
//! - **Sandboxed by default**: enforces heap, GC, call-stack, and wall-clock
//!   execution limits ([`JsRuntimeSettings`]) with no ambient filesystem or
//!   network access. A buggy or infinite-loop script fails with
//!   [`JsError::Timeout`] / [`JsError::OutOfMemory`] instead of
//!   freezing Bevy's frame loop or crashing the process.
//! - **Synchronous entry + microtask draining**: `QuickJS` has no background
//!   event loop. Every call into JavaScript runs through [`JsRuntime::with_ctx`],
//!   which arms an interrupt-based wall-clock [`TimeLimit`], executes the call,
//!   and drains all pending Promise microtasks (`.then` / `await` continuations)
//!   under that same time limit.
//! - **Single ES-module entry model**: user code loads via
//!   [`JsRuntime::load_module`] as a standard ECMAScript module (`import` /
//!   `export`, strict mode, private file scope). Top-level statements run
//!   immediately on load (serving as `main()`), and works identically for a
//!   self-contained single-file script or a multi-file library such as
//!   `three.js`. [`JsRuntime::eval`] is a small utility for evaluating one-off
//!   expressions from Rust (for example in tests or debugging).
//! - **One-way extensibility**: external crates (`bevy_canvas2d`,
//!   `bevy_webgpu_js`, or custom game APIs) implement [`JsExtension`] to inject
//!   native JS APIs and store per-runtime Rust state in [`JsExtensionData`]
//!   without `bevy_js` depending on them.

use alloc::{boxed::Box, format, string::String, sync::Arc};
use core::{
    any::{Any, TypeId},
    borrow::Borrow,
    cell::RefCell,
    fmt,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use std::time::Instant;

use bevy_platform::collections::HashMap;
use bevy_reflect::TypePath;
use rquickjs::{
    context::EvalOptions, function::IntoArgs, CatchResultExt, CaughtError, Coerced, Context, Ctx,
    FromJs, Function, Module, Object, Persistent, Runtime, Value,
};
use serde::{Deserialize, Serialize};
use tracing::{debug, error, info, warn};

use crate::{
    import_map::{transpile_if_typescript, JsImportMap},
    module::JsModule,
};

/// Sentinel deadline indicating no wall-clock time limit is currently armed.
const UNARMED_DEADLINE: u64 = u64::MAX;

/// Prelude evaluated as `(log, now) => { ... }` and invoked directly from Rust
/// so helper variables and native callbacks never leak onto `globalThis`.
const PRELUDE: &str = r#"
(function (log, now) {
  const fmt = (value) => {
    try { return String(value); } catch { return "[unprintable]"; }
  };
  globalThis.console = {
    debug: (...args) => log("debug", args.map(fmt).join(" ")),
    log:   (...args) => log("info",  args.map(fmt).join(" ")),
    info:  (...args) => log("info",  args.map(fmt).join(" ")),
    warn:  (...args) => log("warn",  args.map(fmt).join(" ")),
    error: (...args) => log("error", args.map(fmt).join(" ")),
  };
  globalThis.performance = { now };
})
"#;

/// Error returned by [`JsRuntime`] operations.
#[derive(TypePath, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JsError {
    /// Script exceeded its wall-clock time limit and was interrupted by `QuickJS`.
    Timeout(String),
    /// Script exceeded [`JsRuntimeSettings::memory_limit_bytes`].
    OutOfMemory(String),
    /// JavaScript runtime exception, syntax error, or module evaluation failure.
    Exception(String),
}

impl fmt::Display for JsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout(message) | Self::OutOfMemory(message) | Self::Exception(message) => {
                f.write_str(message)
            }
        }
    }
}

impl core::error::Error for JsError {}

/// Result alias for [`JsRuntime`] operations.
pub type JsResult<T> = Result<T, JsError>;

/// Memory, stack, and wall-clock time limits configured for a [`JsRuntime`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JsRuntimeSettings {
    /// Maximum JS heap size in bytes (`0` disables the heap cap).
    pub memory_limit_bytes: usize,
    /// Heap size threshold in bytes that triggers cycle garbage collection.
    pub gc_threshold_bytes: usize,
    /// Maximum JS call-stack size in bytes (guards against infinite recursion).
    pub stack_limit_bytes: usize,
    /// Wall-clock limit for initial runtime setup, [`JsExtension::install`],
    /// and [`JsRuntime::load_module`].
    pub start_time_limit: Duration,
    /// Wall-clock limit for each subsequent [`JsRuntime::eval`],
    /// [`JsRuntime::export`], or [`JsRuntime::call_export`].
    pub step_time_limit: Duration,
}

impl Default for JsRuntimeSettings {
    fn default() -> Self {
        Self {
            memory_limit_bytes: 64 << 20,
            gc_threshold_bytes: 16 << 20,
            stack_limit_bytes: 2 << 20,
            start_time_limit: Duration::from_secs(5),
            step_time_limit: Duration::from_millis(50),
        }
    }
}

/// Per-runtime typed storage bag shared between [`JsExtension`]s and Bevy systems.
///
/// Extensions insert their own backing Rust state during [`JsExtension::install`]
/// (for example, a Canvas 2D bitmap registry or WebGPU resource slab), and Bevy
/// systems later inspect or read it back via [`JsRuntime::with_extension_data`].
#[derive(Default)]
pub struct JsExtensionData(HashMap<TypeId, Box<dyn Any>>);

impl JsExtensionData {
    /// Inserts or replaces per-runtime extension data of type `T`.
    pub fn insert<T: 'static>(&mut self, value: T) {
        self.0.insert(TypeId::of::<T>(), Box::new(value));
    }

    /// Borrows extension data of type `T`, if installed.
    #[must_use]
    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.0.get(&TypeId::of::<T>())?.downcast_ref()
    }

    /// Mutably borrows extension data of type `T`, if installed.
    #[must_use]
    pub fn get_mut<T: 'static>(&mut self) -> Option<&mut T> {
        self.0.get_mut(&TypeId::of::<T>())?.downcast_mut()
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}

/// Extension point for attaching native Rust-backed APIs to a [`JsRuntime`].
///
/// Keeps crate dependencies strictly one-way: crates such as `bevy_canvas2d` or
/// `bevy_webgpu_js` implement `JsExtension` and register themselves with
/// [`crate::JsPlugin`] without `bevy_js` depending on any renderer.
pub trait JsExtension: Send + Sync + 'static {
    /// Stable diagnostic name for this extension (used in logs and errors).
    fn name(&self) -> &str;

    /// Installs JS globals/functions on `ctx` and stores any per-runtime Rust
    /// state in `data`. Runs once per runtime before user code is loaded.
    fn install<'js>(&self, ctx: &Ctx<'js>, data: &mut JsExtensionData) -> rquickjs::Result<()>;
}

/// Monotonic wall-clock deadline polled by `QuickJS`'s interrupt handler.
///
/// Stored in an `Arc` with an `AtomicU64` because `rquickjs`'s interrupt
/// callback must be `Send`, even though [`JsRuntime`] itself stays on one thread.
struct TimeLimit {
    epoch: Instant,
    deadline_us: AtomicU64,
}

impl TimeLimit {
    fn new() -> Self {
        Self {
            epoch: Instant::now(),
            deadline_us: AtomicU64::new(UNARMED_DEADLINE),
        }
    }

    fn elapsed_us(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_micros()).unwrap_or(u64::MAX)
    }

    fn expired(&self) -> bool {
        let deadline = self.deadline_us.load(Ordering::Relaxed);
        deadline != UNARMED_DEADLINE && self.elapsed_us() >= deadline
    }

    fn arm(&self, limit: Duration) -> TimeLimitGuard<'_> {
        let limit_us = u64::try_from(limit.as_micros()).unwrap_or(u64::MAX);
        let target = self
            .elapsed_us()
            .saturating_add(limit_us)
            .min(UNARMED_DEADLINE - 1);
        let previous = self.deadline_us.swap(target, Ordering::Relaxed);
        // Nested entries may only tighten an active deadline, never extend it.
        if previous < target {
            self.deadline_us.store(previous, Ordering::Relaxed);
        }
        TimeLimitGuard {
            limit: self,
            previous,
        }
    }
}

/// RAII guard restoring the previous deadline when a [`JsRuntime::with_ctx`]
/// call returns or unwinds.
struct TimeLimitGuard<'a> {
    limit: &'a TimeLimit,
    previous: u64,
}

impl Drop for TimeLimitGuard<'_> {
    fn drop(&mut self) {
        self.limit
            .deadline_us
            .store(self.previous, Ordering::Relaxed);
    }
}

/// Isolated, sandboxed `QuickJS` runtime and context (`!Send`).
///
/// Construct one per independent script (or let [`crate::JsPlugin`] manage one
/// automatically per [`crate::JsModule`] entity). Built-in globals include only
/// `console.{debug,log,info,warn,error}` (forwarded to `tracing`) and
/// `performance.now()`; additional APIs are added via [`Self::install_extension`].
pub struct JsRuntime {
    // Declared before `ctx` and `rt` (and cleared explicitly in `Drop`) so every
    // `Persistent` JS handle is released while the QuickJS context is still alive.
    exports: RefCell<Option<Persistent<Object<'static>>>>,
    extension_data: RefCell<JsExtensionData>,
    name: String,
    settings: JsRuntimeSettings,
    time_limit: Arc<TimeLimit>,
    ctx: Context,
    rt: Runtime,
}

impl fmt::Debug for JsRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JsRuntime")
            .field("name", &self.name)
            .field("settings", &self.settings)
            .field("has_module", &self.exports.borrow().is_some())
            .finish_non_exhaustive()
    }
}

impl Drop for JsRuntime {
    fn drop(&mut self) {
        self.rt.set_interrupt_handler(None);
        *self.exports.borrow_mut() = None;
        self.extension_data.borrow_mut().clear();
    }
}

impl JsRuntime {
    /// Creates a sandboxed runtime named `name` (used in logs and error messages)
    /// enforcing `settings`, with no importable modules registered.
    pub fn new(name: impl Into<String>, settings: JsRuntimeSettings) -> JsResult<Self> {
        Self::with_import_map(name, settings, JsImportMap::default())
    }

    /// Creates a sandboxed runtime with `import_map` available for ES `import` resolution.
    pub fn with_import_map(
        name: impl Into<String>,
        settings: JsRuntimeSettings,
        import_map: JsImportMap,
    ) -> JsResult<Self> {
        let name = name.into();
        let rt = Runtime::new().map_err(|err| init_error(&name, err))?;
        import_map.install_on(&rt);
        rt.set_memory_limit(settings.memory_limit_bytes);
        rt.set_gc_threshold(settings.gc_threshold_bytes);
        rt.set_max_stack_size(settings.stack_limit_bytes);

        let time_limit = Arc::new(TimeLimit::new());
        let check = Arc::clone(&time_limit);
        rt.set_interrupt_handler(Some(Box::new(move || check.expired())));

        let ctx = Context::full(&rt).map_err(|err| init_error(&name, err))?;
        let runtime = Self {
            exports: RefCell::new(None),
            extension_data: RefCell::new(JsExtensionData::default()),
            name,
            settings,
            time_limit,
            ctx,
            rt,
        };
        runtime.install_prelude()?;
        Ok(runtime)
    }

    /// Returns the [`JsRuntimeSettings`] active on this runtime.
    #[must_use]
    pub const fn settings(&self) -> JsRuntimeSettings {
        self.settings
    }

    /// Returns the diagnostic script name attached to logs and errors.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Installs a [`JsExtension`] into this runtime under
    /// [`JsRuntimeSettings::start_time_limit`].
    pub fn install_extension(&self, ext: &dyn JsExtension) -> JsResult<()> {
        self.with_ctx(self.settings.start_time_limit, |ctx| {
            ext.install(ctx, &mut self.extension_data.borrow_mut())
        })
    }

    /// Borrows per-runtime Rust data of type `T` stored by a [`JsExtension`].
    pub fn with_extension_data<T: 'static, R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.extension_data.borrow().get::<T>().map(f)
    }

    /// Mutably borrows per-runtime Rust data of type `T` stored by a [`JsExtension`].
    pub fn with_extension_data_mut<T: 'static, R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.extension_data.borrow_mut().get_mut::<T>().map(f)
    }

    /// Runs `f` inside this runtime's `QuickJS` context under `time_limit`, then
    /// drains all queued Promise microtasks under that same limit.
    ///
    /// Every other method on [`JsRuntime`] funnels through `with_ctx` so time
    /// limits, exception formatting, and microtask flushing stay consistent.
    pub fn with_ctx<T>(
        &self,
        time_limit: Duration,
        f: impl for<'js> FnOnce(&Ctx<'js>) -> rquickjs::Result<T>,
    ) -> JsResult<T> {
        let _guard = self.time_limit.arm(time_limit);
        let outcome = self.ctx.with(|ctx| {
            f(&ctx)
                .catch(&ctx)
                .map_err(|err| self.format_error(&ctx, err))
        });
        // Flush any microtasks enqueued before an exception so they do not leak
        // into the next call, unless we already timed out.
        let microtasks = if self.time_limit.expired() {
            Ok(())
        } else {
            self.drain_microtasks()
        };
        outcome.and_then(|value| microtasks.map(|()| value))
    }

    /// Evaluates a one-off strict-mode JavaScript expression or classic snippet
    /// under [`JsRuntimeSettings::step_time_limit`].
    ///
    /// Cannot use `import`/`export`; use [`Self::load_module`] for user scripts
    /// and libraries.
    pub fn eval<T: for<'js> FromJs<'js>>(&self, source: &str) -> JsResult<T> {
        self.with_ctx(self.settings.step_time_limit, |ctx| {
            let mut options = EvalOptions::default();
            options.filename = Some(self.name.clone());
            options.strict = true;
            ctx.eval_with_options(source, options)
        })
    }

    /// Parses and runs an ES module (`import`/`export`) under
    /// [`JsRuntimeSettings::start_time_limit`], retaining its exported namespace
    /// for [`Self::export`] and [`Self::call_export`].
    ///
    /// Works for both standalone single-file scripts (top-level code executes
    /// immediately on load) and multi-file JS libraries.
    pub fn load_module(&self, module: impl Borrow<JsModule>) -> JsResult<()> {
        let module = module.borrow();
        let prepared =
            transpile_if_typescript(&module.name, &module.source).map_err(JsError::Exception)?;
        self.with_ctx(self.settings.start_time_limit, |ctx| {
            let declared = Module::declare(ctx.clone(), module.name.as_str(), prepared.as_ref())?;
            let (evaluated, promise) = declared.eval()?;
            // Drive microtasks until top-level evaluation settles; if a top-level
            // `await` is waiting on a future frame/timer, stop and keep exports.
            loop {
                if let Some(result) = promise.result::<()>() {
                    result?;
                    break;
                }
                if self.time_limit.expired() {
                    return Err(rquickjs::Error::Exception);
                }
                if !ctx.execute_pending_job() {
                    break;
                }
            }
            let namespace = evaluated.namespace()?;
            *self.exports.borrow_mut() = Some(Persistent::save(ctx, namespace));
            Ok(())
        })
    }

    /// Reads a named `export` from the loaded ES module, returning `Ok(None)` if
    /// no module is loaded or `name` is not exported.
    pub fn export<T: for<'js> FromJs<'js>>(&self, name: &str) -> JsResult<Option<T>> {
        self.with_ctx(self.settings.step_time_limit, |ctx| {
            let Some(value) = self.get_export(ctx, name)? else {
                return Ok(None);
            };
            T::from_js(ctx, value).map(Some)
        })
    }

    /// Invokes a named exported function (such as `update` or `unload`) on the
    /// loaded ES module under [`JsRuntimeSettings::step_time_limit`], returning
    /// `Ok(None)` if `name` is not exported.
    pub fn call_export<A, R>(&self, name: &str, args: A) -> JsResult<Option<R>>
    where
        A: for<'js> IntoArgs<'js>,
        R: for<'js> FromJs<'js>,
    {
        self.with_ctx(self.settings.step_time_limit, |ctx| {
            let Some(value) = self.get_export(ctx, name)? else {
                return Ok(None);
            };
            Function::from_value(value)?.call(args).map(Some)
        })
    }

    /// Returns whether the loaded ES module exports a function named `name`.
    pub(crate) fn has_export_fn(&self, name: &str) -> bool {
        self.ctx.with(|ctx| {
            self.get_export(&ctx, name)
                .ok()
                .flatten()
                .is_some_and(|value| value.is_function())
        })
    }

    fn get_export<'js>(&self, ctx: &Ctx<'js>, name: &str) -> rquickjs::Result<Option<Value<'js>>> {
        let Some(exports) = self.exports.borrow().clone() else {
            return Ok(None);
        };
        let value: Value<'js> = exports.restore(ctx)?.get(name)?;
        Ok((!value.is_undefined()).then_some(value))
    }

    fn install_prelude(&self) -> JsResult<()> {
        let script = self.name.clone();
        let time_limit = Arc::clone(&self.time_limit);
        self.with_ctx(self.settings.start_time_limit, |ctx| {
            let log_fn =
                Function::new(
                    ctx.clone(),
                    move |level: String, message: String| match level.as_str() {
                        "debug" => debug!(target: "bevy_js", script = %script, "{message}"),
                        "warn" => warn!(target: "bevy_js", script = %script, "{message}"),
                        "error" => error!(target: "bevy_js", script = %script, "{message}"),
                        _ => info!(target: "bevy_js", script = %script, "{message}"),
                    },
                )?;
            let now_fn =
                Function::new(ctx.clone(), move || time_limit.elapsed_us() as f64 / 1000.0)?;
            let init: Function<'_> = ctx.eval(PRELUDE)?;
            init.call::<_, ()>((log_fn, now_fn))
        })
    }

    /// Runs every pending Promise microtask until the queue empties or the
    /// armed [`TimeLimit`] expires.
    fn drain_microtasks(&self) -> JsResult<()> {
        while self.rt.is_job_pending() {
            if self.time_limit.expired() {
                return Err(JsError::Timeout(format!(
                    "script `{}` exceeded time limit in microtasks",
                    self.name
                )));
            }
            if let Err(err) = self.rt.execute_pending_job() {
                return Err(err.0.with(|ctx| {
                    let caught = CaughtError::from_error(&ctx, rquickjs::Error::Exception);
                    self.format_error(&ctx, caught)
                }));
            }
        }
        Ok(())
    }

    fn out_of_memory(&self) -> JsError {
        JsError::OutOfMemory(format!("script `{}` exceeded memory limit", self.name))
    }

    /// Classifies a caught `QuickJS` error into [`JsError`].
    fn format_error<'js>(&self, ctx: &Ctx<'js>, caught: CaughtError<'js>) -> JsError {
        if self.time_limit.expired() {
            let mut message = format!("script `{}` exceeded time limit", self.name);
            // Shows where the script was at that moment.
            if let CaughtError::Exception(err) = &caught
                && let Some(stack) = err.stack()
            {
                message.push('\n');
                message.push_str(stack.trim_end());
            }
            return JsError::Timeout(message);
        }
        match caught {
            CaughtError::Error(rquickjs::Error::Allocation) => self.out_of_memory(),
            // `QuickJS` throws `null` if there is no memory left even for the error.
            CaughtError::Value(value) if value.is_null() => self.out_of_memory(),
            CaughtError::Error(err) => JsError::Exception(format!("{}: {err}", self.name)),
            CaughtError::Exception(err) => {
                let message = err.to_string();
                if message.contains("out of memory") {
                    JsError::OutOfMemory(format!("{}: {message}", self.name))
                } else {
                    JsError::Exception(format!("{}: {message}", self.name))
                }
            }
            CaughtError::Value(value) => {
                let message = value
                    .get::<Coerced<String>>()
                    .map(|Coerced(text)| text)
                    .unwrap_or_else(|_| {
                        // Coercing an unusual thrown value can itself raise; clear it.
                        let _ = ctx.catch();
                        format!("{value:?}")
                    });
                JsError::Exception(format!("{}: {message}", self.name))
            }
        }
    }
}

fn init_error(name: &str, err: rquickjs::Error) -> JsError {
    if matches!(err, rquickjs::Error::Allocation) {
        JsError::OutOfMemory(format!("{name}: {err}"))
    } else {
        JsError::Exception(format!("{name}: {err}"))
    }
}
