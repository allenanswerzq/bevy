//! `bevy_js::JsExtension` ([`UiJsExtension`]) providing `"bevy/ui"` and
//! `"bevy/ui/jsx-runtime"` to `.tsx` / `.jsx` / `.ts` modules.

use alloc::{
    format,
    rc::Rc,
    string::{String, ToString},
    vec::Vec,
};
use core::cell::RefCell;

use bevy_js::{
    rquickjs::{self, Ctx, Exception, Function, Object, Persistent, Value},
    JsExtension, JsExtensionData, JsImportMap, JsModule, JsResult, JsRuntime,
};

use crate::ops::{UiJsEvent, UiJsOp};

/// Embedded TypeScript declarations for `"bevy/ui"` and `"bevy/ui/jsx-runtime"`.
///
/// Use for IDE support or inject directly into an AI coding agent's system prompt.
pub const UI_JS_TYPES_DTS: &str = include_str!("bevy_ui.d.ts");

const UI_RUNTIME_JS: &str = include_str!("js/runtime.js");

/// Virtual ES module `"bevy/ui"` reading the non-enumerable Symbol-keyed API installed by [`UiJsExtension`].
const MODULE_BEVY_UI: &str = r#"
const api = globalThis[Symbol.for("bevy.ui.api")];
export const {
  signal, memo, effect, batch, untrack, onCleanup, createRoot, mount,
  View, Text, Embed, Scroll, Button, Input, TextArea, Checkbox, Slider, SliderThumb, Show, For,
  List, Fragment,
} = api;
"#;

/// Virtual ES module `"bevy/ui/jsx-runtime"` imported automatically by `oxc` for `.tsx` / `.jsx`.
const MODULE_BEVY_UI_JSX: &str = r#"
const api = globalThis[Symbol.for("bevy.ui.api")];
export const { jsx, jsxs, Fragment } = api;
"#;

/// Per-runtime queued [`UiJsOp`] buffer (holds no JS handles, so zero GC cycles).
#[derive(Default)]
struct UiJsOpQueue(Vec<UiJsOp>);

type SharedUiJsOpQueue = Rc<RefCell<UiJsOpQueue>>;

/// Owned `Persistent` handle to `dispatchEvent` stored directly in [`JsExtensionData`].
struct UiJsEventDispatcher(Persistent<Function<'static>>);

/// [`JsExtension`] installing the fine-grained TSX UI runtime (`bevy/ui` and
/// `bevy/ui/jsx-runtime`) into a [`JsRuntime`].
#[derive(Clone, Copy, Debug, Default)]
pub struct UiJsExtension;

impl UiJsExtension {
    /// Registers the virtual `"bevy/ui"` and `"bevy/ui/jsx-runtime"` ES modules
    /// onto `import_map`.
    pub fn register_imports(import_map: &mut JsImportMap) {
        import_map.add_module(JsModule::name("bevy/ui").from_source(MODULE_BEVY_UI));
        import_map
            .add_module(JsModule::name("bevy/ui/jsx-runtime").from_source(MODULE_BEVY_UI_JSX));
    }

    /// Drains all [`UiJsOp`] mutations emitted by `runtime` since the last drain.
    #[must_use]
    pub fn drain_ops(runtime: &JsRuntime) -> Vec<UiJsOp> {
        runtime
            .with_extension_data::<SharedUiJsOpQueue, _>(|queue| {
                core::mem::take(&mut queue.borrow_mut().0)
            })
            .unwrap_or_default()
    }

    /// Dispatches a [`UiJsEvent`] back into JS handlers.
    pub fn dispatch_event(runtime: &JsRuntime, event: &UiJsEvent) -> JsResult<()> {
        let Some(dispatch) = runtime.with_extension_data::<UiJsEventDispatcher, _>(|d| d.0.clone())
        else {
            return Ok(());
        };
        runtime.with_ctx(runtime.settings().step_time_limit, |ctx| {
            let func = dispatch.restore(ctx)?;
            match event {
                UiJsEvent::Unmount { entity } => {
                    func.call::<_, ()>(("unmount", entity.to_string()))
                }
                UiJsEvent::Press { id } => func.call::<_, ()>(("press", *id, ())),
                UiJsEvent::ChangeBool { id, value } => func.call::<_, ()>(("change", *id, *value)),
                UiJsEvent::ChangeNumber { id, value } => {
                    func.call::<_, ()>(("change", *id, f64::from(*value)))
                }
                UiJsEvent::ChangeText { id, value } => {
                    func.call::<_, ()>(("change", *id, value.as_str()))
                }
                UiJsEvent::Submit { id } => func.call::<_, ()>(("submit", *id, ())),
                UiJsEvent::ShowItems { id, start, end } => {
                    func.call::<_, ()>(("show_items", *id, *start, *end))
                }
                UiJsEvent::ScrollItems { id, place } => func.call::<_, ()>((
                    "scroll_items",
                    *id,
                    place.index,
                    place.is_at_start,
                    place.is_at_end,
                )),
            }
        })
    }
}

impl JsExtension for UiJsExtension {
    fn name(&self) -> &str {
        "bevy_ui_js"
    }

    fn install<'js>(&self, ctx: &Ctx<'js>, data: &mut JsExtensionData) -> rquickjs::Result<()> {
        let queue: SharedUiJsOpQueue = Rc::new(RefCell::new(UiJsOpQueue::default()));
        let queue_for_js = Rc::clone(&queue);
        let emit_op = Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, json: String| -> rquickjs::Result<()> {
                let op: UiJsOp = serde_json::from_str(&json).map_err(|err| {
                    Exception::throw_type(&ctx, &format!("invalid UiJsOp JSON: {err}"))
                })?;
                queue_for_js.borrow_mut().0.push(op);
                Ok(())
            },
        )?;

        let init: Function<'js> = ctx.eval(UI_RUNTIME_JS)?;
        let result: Object<'js> = init.call((emit_op,))?;
        let api: Value<'js> = result.get("api")?;
        let dispatch_event: Function<'js> = result.get("dispatchEvent")?;

        // Attach API under a non-enumerable Symbol key so `Object.keys(globalThis)` stays spotless.
        let attach: Function<'js> =
            ctx.eval("(api) => { globalThis[Symbol.for('bevy.ui.api')] = api; }")?;
        attach.call::<_, ()>((api,))?;

        data.insert(UiJsEventDispatcher(Persistent::save(ctx, dispatch_event)));
        data.insert(queue);
        Ok(())
    }
}
