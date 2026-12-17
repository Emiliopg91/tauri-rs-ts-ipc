use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Ident, Path, Token, Type, bracketed,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

use crate::command::DEF_FN;

/// `commands: [paths], events: [types], runtime: Type`, each optional
pub struct IpcInput {
    commands: Vec<Path>,
    events: Vec<Type>,
    /// The Tauri runtime of the invoke handler, `tauri::Wry` by default
    runtime: Option<Type>,
}

impl Parse for IpcInput {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut res = IpcInput {
            commands: Vec::new(),
            events: Vec::new(),
            runtime: None,
        };
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            input.parse::<Token![:]>()?;
            if key == "runtime" {
                res.runtime = Some(input.parse()?);
                if !input.is_empty() {
                    input.parse::<Token![,]>()?;
                }
                continue;
            }
            let content;
            bracketed!(content in input);
            match key.to_string().as_str() {
                "commands" => res
                    .commands
                    .extend(Punctuated::<Path, Token![,]>::parse_terminated(&content)?),
                "events" => res
                    .events
                    .extend(Punctuated::<Type, Token![,]>::parse_terminated(&content)?),
                _ => {
                    return Err(syn::Error::new(
                        key.span(),
                        "expected `commands`, `events` or `runtime`",
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(res)
    }
}

pub fn expand(input: IpcInput) -> TokenStream {
    let commands = &input.commands;
    let events = &input.events;
    let def_fn = format_ident!("{DEF_FN}");
    let runtime = input
        .runtime
        .as_ref()
        .map(|ty| quote!(#ty))
        .unwrap_or_else(|| quote!(::tauri::Wry));

    quote! {
        /// The Tauri invoke handler of the commands of `ipc!`
        pub fn invoke_handler()
            -> impl Fn(::tauri::ipc::Invoke<#runtime>) -> bool + Send + Sync + 'static
        {
            ::tauri::generate_handler![#(#commands),*]
        }

        /// The TypeScript bindings of the commands and events of `ipc!`
        pub fn bindings() -> ::tauri_rs_ts_ipc::Bindings {
            let mut bindings = ::tauri_rs_ts_ipc::Bindings::new(::std::env!("CARGO_MANIFEST_DIR"));
            #( bindings.command(#commands::#def_fn()); )*
            #( bindings.event::<#events>(); )*
            bindings
        }
    }
}
