use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Fields, LitStr, spanned::Spanned};

use crate::{attrs::RenameRule, util::unraw};

/// The name of `#[ts(rename = "...")]`, if any
fn renamed(attrs: &[syn::Attribute]) -> syn::Result<Option<String>> {
    let mut name = None;
    for attr in attrs.iter().filter(|a| a.path().is_ident("ts")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("rename") {
                name = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            } else {
                Err(meta.error("expected `rename = \"...\"`"))
            }
        })?;
    }
    Ok(name)
}

pub fn expand(input: DeriveInput) -> syn::Result<TokenStream> {
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "TsEvent can only be derived for a struct: each event is its own type",
        ));
    };
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            input.generics.span(),
            "TsEvent can't be derived for a generic struct",
        ));
    }

    let ident = &input.ident;
    let name =
        renamed(&input.attrs)?.unwrap_or_else(|| RenameRule::Snake.apply_to_variant(&unraw(ident)));
    let source = unraw(ident);
    let serde = quote!(::tauri_rs_ts_ipc::__private::serde);
    // The payload, written as serde would: `null` for a unit struct, its field for a newtype
    let (payload_ty, serialize): (Option<syn::Type>, _) = match &data.fields {
        Fields::Unit => (None, quote!(serializer.serialize_unit_struct(#source))),
        Fields::Unnamed(fields) if fields.unnamed.len() == 1 => (
            Some(fields.unnamed[0].ty.clone()),
            quote!(serializer.serialize_newtype_struct(#source, &self.0)),
        ),
        _ => {
            return Err(syn::Error::new(
                data.fields.span(),
                "an event is a unit struct, or a newtype struct whose field is the payload: wrap a \
                 `#[model]` type to send one with fields",
            ));
        }
    };
    let (payload, names, register) = match &payload_ty {
        None => (
            quote!(::std::string::String::from("void")),
            quote!(),
            quote!(let _ = registry;),
        ),
        Some(ty) => (
            quote!(<#ty as ::tauri_rs_ts_ipc::TsType>::ts_ref()),
            quote!(<#ty as ::tauri_rs_ts_ipc::TsType>::ts_names(&mut names);),
            quote! {
                <#ty as ::tauri_rs_ts_ipc::TsType>::ts_register(
                    registry,
                    ::tauri_rs_ts_ipc::Direction::Out,
                );
            },
        ),
    };

    Ok(quote! {
        impl #serde::Serialize for #ident {
            fn serialize<S: #serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::std::result::Result<S::Ok, S::Error> {
                #serialize
            }
        }

        impl ::tauri_rs_ts_ipc::TsEvent for #ident {
            const NAME: &'static str = #name;

            fn ts_event() -> ::tauri_rs_ts_ipc::EventDef {
                #[allow(unused_mut)]
                let mut names = ::std::collections::BTreeSet::new();
                #names
                ::tauri_rs_ts_ipc::EventDef {
                    name: #name,
                    source: #source,
                    payload: #payload,
                    names,
                    register: |registry: &mut ::tauri_rs_ts_ipc::Registry| { #register },
                }
            }
        }
    })
}
