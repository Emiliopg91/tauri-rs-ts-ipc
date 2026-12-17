//! TypeScript bindings of a Tauri app: the models of the types the frontend uses, a client with a
//! method per command and a listener with a method per event.
//!
//! Everything is described by macros, at compile time, so the types are those the compiler sees:
//! - `#[model]` on the structs and enums crossing the IPC boundary, which derives serde's
//!   `Serialize` and `Deserialize` and `TsType` (`#[model(serialize)]` or `#[model(deserialize)]`
//!   for a single way). `TsType` follows their `#[serde(...)]` attributes.
//! - `#[tauri_rs_ts_ipc::command]` instead of `#[tauri::command]` on the commands.
//! - `#[derive(TsEvent)]` on each event the backend emits, a type of its own, which then has
//!   `emit(&app)` as with tauri-specta (with `TsEvent` in scope).
//! - `ipc! { commands: [...], events: [...] }`, which declares `invoke_handler()`, to give to
//!   `tauri::Builder::invoke_handler`, and `bindings()`, whose `export()` writes the files.

mod bindings;
mod decl;
mod impls;
mod registry;
mod render;

use std::collections::BTreeSet;

pub use bindings::{Bindings, Generated};
pub use decl::{
    ByDir, CommandDef, DeclKind, Direction, EventDef, Field, Location, Param, Presence, Tagging,
    TypeDecl, Variant, VariantData,
};
pub use registry::Registry;
pub use tauri_rs_ts_ipc_macros::{TsEvent, TsType, command, ipc, model};

/// `#[model]` already derives serde and `TsType`: deriving them again is an error.
///
/// ```compile_fail
/// #[tauri_rs_ts_ipc::model]
/// #[derive(serde::Serialize)]
/// pub struct Dto {
///     pub id: u16,
/// }
/// ```
///
/// An event is a unit or a newtype struct: one with fields is an error.
///
/// ```compile_fail
/// #[derive(tauri_rs_ts_ipc::TsEvent)]
/// pub struct Progress {
///     pub done: u16,
/// }
/// ```
///
/// `#[command]` already adds `#[tauri::command]`: adding it again is an error.
///
/// ```compile_fail
/// #[tauri_rs_ts_ipc::command]
/// #[tauri::command]
/// pub fn get() {}
/// ```
#[cfg(doctest)]
pub struct NoDuplicateAttributes;

/// What the generated code uses, not part of the API
#[doc(hidden)]
pub mod __private {
    pub use log;
    pub use serde;
    pub use serde_json;
}

/// A type the frontend sends or receives, as TypeScript sees it
pub trait TsType {
    /// The TypeScript type where it's used: `number`, `Activity[]`
    fn ts_ref() -> String;

    /// What a `#[serde(flatten)]` field of this type adds to the interface that holds it
    fn ts_flatten() -> String {
        Self::ts_ref()
    }

    /// Adds the names of the declared types it uses directly, which a file imports
    fn ts_names(_names: &mut BTreeSet<&'static str>) {}

    /// Adds the declaration of every type it uses, itself included, for one way
    fn ts_register(_registry: &mut Registry, _dir: Direction) {}
}

/// An event the backend emits to the frontend: a type of its own, serialized as its payload.
/// Derive it with `#[derive(TsEvent)]`, which also implements `Serialize` and names it after the
/// type in snake_case (or `#[ts(rename = "...")]`): a unit struct has no payload and a newtype
/// struct sends its field.
pub trait TsEvent: serde::Serialize {
    /// The name of the event the frontend listens to
    const NAME: &'static str;

    /// Its description, for the listener
    fn ts_event() -> EventDef;

    /// Emits it to every target of `handle`. A failure is also logged.
    fn emit<R: tauri::Runtime>(&self, handle: &impl tauri::Emitter<R>) -> tauri::Result<()>
    where
        Self: Sized,
    {
        logged(Self::NAME, handle.emit(Self::NAME, self))
    }

    /// Emits it to `target` only. A failure is also logged.
    fn emit_to<R: tauri::Runtime>(
        &self,
        handle: &impl tauri::Emitter<R>,
        target: impl Into<tauri::EventTarget>,
    ) -> tauri::Result<()>
    where
        Self: Sized,
    {
        logged(Self::NAME, handle.emit_to(target, Self::NAME, self))
    }
}

fn logged(event: &str, res: tauri::Result<()>) -> tauri::Result<()> {
    if let Err(e) = &res {
        log::error!("Error emitting event '{event}': {e}");
    }
    res
}
