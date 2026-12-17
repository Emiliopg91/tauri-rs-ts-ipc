use proc_macro2::TokenStream;
use quote::quote;
use syn::{Lifetime, Path, PathSegment, Type, visit_mut::VisitMut};

use crate::attrs::{Direction, Presence};

/// `PhantomData`, which serializes to nothing
pub fn is_phantom(ty: &Type) -> bool {
    matches!(ty, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "PhantomData"))
}

/// An identifier as written in the JSON, without the `r#` of a raw identifier
pub fn unraw(ident: &syn::Ident) -> String {
    let ident = ident.to_string();
    ident.strip_prefix("r#").unwrap_or(&ident).to_string()
}

/// Where the macro is called, which the generated files name
pub fn location() -> TokenStream {
    quote! {
        ::tauri_rs_ts_ipc::Location {
            manifest_dir: ::std::env!("CARGO_MANIFEST_DIR"),
            file: ::std::file!(),
        }
    }
}

/// `ByDir::new(in, out, both)` with the value of each direction
pub fn by_dir<T>(
    value: impl Fn(Direction) -> T,
    to_tokens: impl Fn(T) -> TokenStream,
) -> TokenStream {
    let [input, output, both] = Direction::ALL.map(|dir| to_tokens(value(dir)));
    quote!(::tauri_rs_ts_ipc::ByDir::new(#input, #output, #both))
}

pub fn presence_tokens(presence: Presence) -> TokenStream {
    match presence {
        Presence::Required => quote!(::tauri_rs_ts_ipc::Presence::Required),
        Presence::Optional => quote!(::tauri_rs_ts_ipc::Presence::Optional),
        Presence::Omitted => quote!(::tauri_rs_ts_ipc::Presence::Omitted),
    }
}

/// A type of a function signature as written in a module nested in the function's one: with its
/// `self::` and `super::` paths one level up, and every lifetime `'static`
pub fn for_nested_module(ty: &Type) -> Type {
    struct Rebase;
    impl VisitMut for Rebase {
        fn visit_path_mut(&mut self, path: &mut Path) {
            if path.leading_colon.is_none() {
                match path
                    .segments
                    .first()
                    .map(|s| s.ident.to_string())
                    .as_deref()
                {
                    Some("self") => {
                        path.segments[0].ident =
                            syn::Ident::new("super", path.segments[0].ident.span());
                    }
                    Some("super") => {
                        let span = path.segments[0].ident.span();
                        path.segments
                            .insert(0, PathSegment::from(syn::Ident::new("super", span)));
                    }
                    _ => {}
                }
            }
            syn::visit_mut::visit_path_mut(self, path);
        }

        fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
            *lifetime = Lifetime::new("'static", lifetime.apostrophe);
        }
    }

    let mut ty = ty.clone();
    Rebase.visit_type_mut(&mut ty);
    ty
}
