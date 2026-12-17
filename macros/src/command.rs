use proc_macro2::TokenStream;
use quote::quote;
use syn::{FnArg, ItemFn, LitStr, Meta, Pat, Token, Type, parse::Parser, punctuated::Punctuated};

use crate::{
    attrs::RenameRule,
    util::{for_nested_module, location, unraw},
};

/// Name of the function the module next to a command declares, which `ipc!` calls
pub const DEF_FN: &str = "__ts_ipc_command";

/// Parameters Tauri injects instead of taking them from the frontend, by the last segment of
/// their type
const INJECTED: [&str; 6] = [
    "WebviewWindow",
    "Window",
    "Webview",
    "AppHandle",
    "State",
    "Channel",
];

fn is_injected(ty: &Type) -> bool {
    match ty {
        Type::Reference(r) => is_injected(&r.elem),
        Type::Path(p) => p
            .path
            .segments
            .last()
            .is_some_and(|s| INJECTED.iter().any(|i| s.ident == i)),
        _ => false,
    }
}

/// The arguments of `#[command(...)]`
struct Args {
    /// Case of the argument names Tauri reads: the `rename_all` given, camelCase by default
    rule: RenameRule,
    /// Whether the command logs its calls (`trace = false` to not)
    trace: bool,
    /// Whether those logs show the parameters and the result, or only their sizes
    log_payload: bool,
    /// The arguments of `#[tauri::command]`
    forwarded: Punctuated<Meta, Token![,]>,
}

fn bool_value(nv: &syn::MetaNameValue) -> syn::Result<bool> {
    match &nv.value {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Bool(b),
            ..
        }) => Ok(b.value),
        other => Err(syn::Error::new_spanned(other, "expected `true` or `false`")),
    }
}

fn parse_args(args: TokenStream) -> syn::Result<Args> {
    let mut res = Args {
        rule: RenameRule::Camel,
        trace: true,
        log_payload: true,
        forwarded: Punctuated::new(),
    };
    for meta in Punctuated::<Meta, Token![,]>::parse_terminated.parse2(args)? {
        match &meta {
            Meta::NameValue(nv) if nv.path.is_ident("trace") => res.trace = bool_value(nv)?,
            Meta::NameValue(nv) if nv.path.is_ident("log_payload") => {
                res.log_payload = bool_value(nv)?
            }
            Meta::NameValue(nv) if nv.path.is_ident("rename_all") => {
                let lit: &LitStr = match &nv.value {
                    syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(s),
                        ..
                    }) => s,
                    other => return Err(syn::Error::new_spanned(other, "expected a string")),
                };
                res.rule = RenameRule::parse(&lit.value())
                    .ok_or_else(|| syn::Error::new_spanned(lit, "unknown `rename_all` rule"))?;
                res.forwarded.push(meta);
            }
            _ => res.forwarded.push(meta),
        }
    }
    Ok(res)
}

fn dont_log(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("doc")
            && matches!(&attr.meta, Meta::NameValue(nv) if matches!(
                &nv.value,
                syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) if s.value().contains("@dont_log")
            ))
    })
}

pub fn expand(args: TokenStream, mut item: ItemFn) -> syn::Result<TokenStream> {
    if let Some(attr) = item.attrs.iter().find(|attr| {
        let segments = &attr.path().segments;
        segments.last().is_some_and(|s| s.ident == "command")
            && segments
                .iter()
                .rev()
                .nth(1)
                .is_some_and(|s| s.ident == "tauri")
    }) {
        return Err(syn::Error::new_spanned(
            attr,
            "`#[tauri_rs_ts_ipc::command]` already adds `#[tauri::command]`: remove this one",
        ));
    }
    let Args {
        rule,
        trace,
        log_payload,
        forwarded,
    } = parse_args(args)?;
    let fn_ident = item.sig.ident.clone();
    let name = unraw(&fn_ident);
    let vis = item.vis.clone();
    let dont_log = dont_log(&item.attrs);
    let location = location();
    let def_fn = syn::Ident::new(DEF_FN, proc_macro2::Span::call_site());

    let mut params = Vec::new();
    let mut param_types = Vec::new();
    let mut param_idents = Vec::new();
    for input in &item.sig.inputs {
        let FnArg::Typed(pat_type) = input else {
            continue;
        };
        if is_injected(&pat_type.ty) {
            continue;
        }
        let Pat::Ident(pat) = pat_type.pat.as_ref() else {
            return Err(syn::Error::new_spanned(
                &pat_type.pat,
                "a command parameter the frontend sends must be a plain identifier",
            ));
        };
        let ident = unraw(&pat.ident);
        let ts_name = RenameRule::Camel.apply_to_field(&ident);
        let key = rule.apply_to_field(&ident);
        let ty = for_nested_module(&pat_type.ty);
        params.push(quote! {
            ::tauri_rs_ts_ipc::Param {
                ts_name: #ts_name,
                key: #key,
                ty: <#ty as ::tauri_rs_ts_ipc::TsType>::ts_ref(),
            }
        });
        param_types.push(ty);
        param_idents.push(pat.ident.clone());
    }
    let ret_type = match &item.sig.output {
        syn::ReturnType::Type(_, ty) => Some(for_nested_module(ty)),
        syn::ReturnType::Default => None,
    };
    let ret = match &ret_type {
        Some(ty) => quote!(::std::option::Option::Some(
            <#ty as ::tauri_rs_ts_ipc::TsType>::ts_ref()
        )),
        None => quote!(::std::option::Option::None),
    };
    let ret_names = ret_type.iter();
    let ret_register = ret_type.iter();
    if trace {
        crate::trace::wrap(&mut item, &param_idents, log_payload);
    }

    Ok(quote! {
        #[::tauri::command(#forwarded)]
        #item

        /// TypeScript description of the command of the same name
        #[doc(hidden)]
        #[allow(non_snake_case, dead_code, unused_imports)]
        #vis mod #fn_ident {
            use super::*;

            pub fn #def_fn() -> ::tauri_rs_ts_ipc::CommandDef {
                #[allow(unused_mut)]
                let mut names = ::std::collections::BTreeSet::new();
                #( <#param_types as ::tauri_rs_ts_ipc::TsType>::ts_names(&mut names); )*
                #( <#ret_names as ::tauri_rs_ts_ipc::TsType>::ts_names(&mut names); )*
                ::tauri_rs_ts_ipc::CommandDef {
                    name: #name,
                    location: #location,
                    dont_log: #dont_log,
                    params: ::std::vec![#(#params),*],
                    ret: #ret,
                    names,
                    register: |registry: &mut ::tauri_rs_ts_ipc::Registry| {
                        let _ = &registry;
                        #(
                            <#param_types as ::tauri_rs_ts_ipc::TsType>::ts_register(
                                registry,
                                ::tauri_rs_ts_ipc::Direction::In,
                            );
                        )*
                        #(
                            <#ret_register as ::tauri_rs_ts_ipc::TsType>::ts_register(
                                registry,
                                ::tauri_rs_ts_ipc::Direction::Out,
                            );
                        )*
                    },
                }
            }
        }
    })
}
