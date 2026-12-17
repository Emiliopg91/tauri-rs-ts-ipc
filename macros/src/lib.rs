//! Procedural macros of `tauri-rs-ts-ipc`: use them through that crate, which re-exports them.

mod attrs;
mod command;
mod derive_event;
mod derive_type;
mod ipc;
mod model;
mod trace;
mod util;

use proc_macro::TokenStream;
use syn::{DeriveInput, ItemFn, parse_macro_input};

/// Describes a struct or an enum to TypeScript, as serde writes and reads it: follows its
/// `#[serde(...)]` attributes.
#[proc_macro_derive(TsType, attributes(serde))]
pub fn derive_ts_type(input: TokenStream) -> TokenStream {
    derive_type::expand(parse_macro_input!(input as DeriveInput))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Makes a struct an event the backend emits: implements `TsEvent` and `Serialize`, named after
/// the struct in snake_case (or `#[ts(rename = "...")]`). A unit struct has no payload; a newtype
/// struct sends its field, which must be `Serialize` and `TsType`.
#[proc_macro_derive(TsEvent, attributes(ts))]
pub fn derive_ts_event(input: TokenStream) -> TokenStream {
    derive_event::expand(parse_macro_input!(input as DeriveInput))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// `#[tauri::command]` that also describes the command to TypeScript. Takes the same arguments,
/// plus:
/// - `trace = false`: the command doesn't log its calls. Otherwise, with debug logs enabled, it
///   logs its parameters on entry and its result and the time it took on exit, through `log`.
///   Its parameters and result must then be `Serialize`, as the result must be for Tauri.
/// - `log_payload = false`: those logs only show the sizes of the parameters and the result.
///
/// A `@dont_log` line in its doc comment keeps the client from logging its calls.
#[proc_macro_attribute]
pub fn command(args: TokenStream, item: TokenStream) -> TokenStream {
    command::expand(args.into(), parse_macro_input!(item as ItemFn))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// A type crossing the IPC boundary: derives serde's `Serialize` and `Deserialize`, and `TsType`.
/// `#[model(serialize)]` or `#[model(deserialize)]` derives only that way of serde.
#[proc_macro_attribute]
pub fn model(args: TokenStream, item: TokenStream) -> TokenStream {
    model::expand(args.into(), parse_macro_input!(item as DeriveInput))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// `ipc! { commands: [a, b::c], events: [Events] }` declares, where it is called,
/// `invoke_handler()`, the `tauri::generate_handler!` of the commands, and `bindings()`, the
/// TypeScript bindings of the commands and events. The handler is for `tauri::Wry` unless a
/// `runtime: Type` is given.
#[proc_macro]
pub fn ipc(input: TokenStream) -> TokenStream {
    ipc::expand(parse_macro_input!(input as ipc::IpcInput)).into()
}
