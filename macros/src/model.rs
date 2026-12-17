use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Ident, Token, parse::Parser, punctuated::Punctuated};

/// The derives `#[model]` adds itself, which the type must not derive again
const ADDED: [&str; 3] = ["Serialize", "Deserialize", "TsType"];

/// Whether the type derives one of the traits `#[model]` adds, which would implement it twice
fn derived_again(input: &DeriveInput) -> syn::Result<Option<syn::Path>> {
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("derive")) {
        let paths = attr.parse_args_with(Punctuated::<syn::Path, Token![,]>::parse_terminated)?;
        if let Some(path) = paths.into_iter().find(|p| {
            p.segments
                .last()
                .is_some_and(|s| ADDED.iter().any(|added| s.ident == added))
        }) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

pub fn expand(args: TokenStream, mut input: DeriveInput) -> syn::Result<TokenStream> {
    let ways = Punctuated::<Ident, Token![,]>::parse_terminated.parse2(args)?;
    let (mut serialize, mut deserialize) = (ways.is_empty(), ways.is_empty());
    for way in &ways {
        match way.to_string().as_str() {
            "serialize" => serialize = true,
            "deserialize" => deserialize = true,
            _ => {
                return Err(syn::Error::new(
                    way.span(),
                    "expected `serialize` or `deserialize`",
                ));
            }
        }
    }
    if let Some(path) = derived_again(&input)? {
        return Err(syn::Error::new_spanned(
            path,
            "`#[tauri_rs_ts_ipc::model]` already derives `Serialize`, `Deserialize` and `TsType`: remove this one",
        ));
    }

    let mut derives = Vec::new();
    if serialize {
        derives.push(quote!(::serde::Serialize));
    }
    if deserialize {
        derives.push(quote!(::serde::Deserialize));
    }
    derives.push(quote!(::tauri_rs_ts_ipc::TsType));
    // Before every other attribute: the `#[serde(...)]` helpers must follow the derive
    input
        .attrs
        .insert(0, syn::parse_quote!(#[derive(#(#derives),*)]));
    Ok(quote!(#input))
}
