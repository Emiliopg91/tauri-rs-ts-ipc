//! The debug logs of a command: its parameters on entry, its result and time on exit

use quote::quote;
use syn::{ItemFn, ReturnType, Type};

/// Whether a type's last path segment is `name`
fn last_segment_is(ty: &Type, name: &str) -> bool {
    matches!(ty, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == name))
}

/// Wraps the body of the command: with debug logs enabled, logs its parameters on entry and its
/// result with the time it took on exit, or only their sizes without `log_payload`
pub fn wrap(item: &mut ItemFn, params: &[syn::Ident], log_payload: bool) {
    let name = item.sig.ident.to_string();
    let keys = params.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    let block = &item.block;
    let output_ty = match &item.sig.output {
        ReturnType::Default => quote!(()),
        ReturnType::Type(_, ty) => quote!(#ty),
    };
    // The body runs in a closure, so its `return`s and `?`s still end it
    let call = if item.sig.asyncness.is_some() {
        quote!((async move || -> #output_ty #block)().await)
    } else {
        quote!((move || -> #output_ty #block)())
    };

    let private = quote!(::tauri_rs_ts_ipc::__private);
    let result_json = match &item.sig.output {
        ReturnType::Type(_, ty) if last_segment_is(ty, "Result") => quote! {
            match &__result {
                ::std::result::Result::Ok(v) => #private::serde_json::json!(v),
                ::std::result::Result::Err(e) => #private::serde_json::json!({ "error": e.to_string() }),
            }
        },
        ReturnType::Type(_, ty) if last_segment_is(ty, "Option") => quote! {
            match &__result {
                ::std::option::Option::Some(v) => #private::serde_json::json!(v),
                ::std::option::Option::None => #private::serde_json::Value::Null,
            }
        },
        _ => quote!(#private::serde_json::json!(&__result)),
    };

    let (invoke_log, finish_log) = if log_payload {
        (
            quote! {
                #private::log::debug!("Invoking command '{}' with params {}", #name, __params_json);
            },
            quote! {
                #private::log::debug!(
                    "Finished command '{}' after {:.3} with response {}",
                    #name,
                    __t0.elapsed().as_secs_f64(),
                    __result_json
                );
            },
        )
    } else {
        (
            quote! {
                #private::log::debug!(
                    "Invoking command '{}' with payload of {} bytes",
                    #name,
                    __params_json.to_string().len()
                );
            },
            quote! {
                #private::log::debug!(
                    "Finished command '{}' after {:.3} with response of {} bytes",
                    #name,
                    __t0.elapsed().as_secs_f64(),
                    __result_json.to_string().len()
                );
            },
        )
    };

    item.block = syn::parse_quote!({
        let __debug_enabled = #private::log::log_enabled!(#private::log::Level::Debug);
        let __t0 = ::std::time::Instant::now();
        if __debug_enabled {
            let __params_json = #private::serde_json::json!({ #( #keys: #params ),* });
            #invoke_log
        }

        let __result: #output_ty = #call;

        if __debug_enabled {
            let __result_json = #result_json;
            #finish_log
        }
        __result
    });
}
