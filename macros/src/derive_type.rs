use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Fields, Type, spanned::Spanned};

use crate::{
    attrs::{ContainerAttrs, FieldAttrs, Pair, RenameRule, VariantAttrs, json_name},
    util::{by_dir, is_phantom, location, presence_tokens, unraw},
};

pub fn expand(input: DeriveInput) -> syn::Result<TokenStream> {
    if let Some(param) = input
        .generics
        .params
        .iter()
        .find(|p| !matches!(p, syn::GenericParam::Lifetime(_)))
    {
        return Err(syn::Error::new(
            param.span(),
            "TsType can't be derived for a type with type or const parameters",
        ));
    }

    let ident = &input.ident;
    let name = unraw(ident);
    let container = ContainerAttrs::parse(&input.attrs);
    // Types of the fields in the JSON, whose declarations the frontend needs too
    let mut deps = Vec::new();
    let kind = match &input.data {
        Data::Struct(data) => struct_kind(&data.fields, &container, &mut deps),
        Data::Enum(data) => enum_kind(data, &container, &mut deps),
        Data::Union(_) => {
            return Err(syn::Error::new(
                input.span(),
                "TsType can't be derived for a union",
            ));
        }
    };
    let location = location();
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    Ok(quote! {
        impl #impl_generics ::tauri_rs_ts_ipc::TsType for #ident #ty_generics #where_clause {
            fn ts_ref() -> ::std::string::String {
                ::std::string::String::from(#name)
            }

            fn ts_names(names: &mut ::std::collections::BTreeSet<&'static str>) {
                names.insert(#name);
            }

            fn ts_register(
                registry: &mut ::tauri_rs_ts_ipc::Registry,
                dir: ::tauri_rs_ts_ipc::Direction,
            ) {
                let id = ::std::concat!(::std::module_path!(), "::", #name);
                let declare = || ::tauri_rs_ts_ipc::TypeDecl {
                    name: #name,
                    location: #location,
                    kind: #kind,
                };
                if registry.visit(id, dir, declare) {
                    #( <#deps as ::tauri_rs_ts_ipc::TsType>::ts_register(registry, dir); )*
                }
            }
        }
    })
}

fn ts_ref(ty: &Type) -> TokenStream {
    quote!(<#ty as ::tauri_rs_ts_ipc::TsType>::ts_ref())
}

/// The types of unnamed fields in the JSON
fn unnamed_types<'a>(fields: impl IntoIterator<Item = &'a syn::Field>) -> Vec<&'a Type> {
    fields
        .into_iter()
        .filter(|f| !is_phantom(&f.ty))
        .filter(|f| {
            let attrs = FieldAttrs::parse(&f.attrs);
            !(attrs.skip_serializing && attrs.skip_deserializing)
        })
        .map(|f| &f.ty)
        .collect()
}

/// The `Field`s of named fields in the JSON
fn named_fields(
    fields: &Fields,
    rule: &Pair<RenameRule>,
    container_default: bool,
    deps: &mut Vec<Type>,
) -> Vec<TokenStream> {
    let mut res = Vec::new();
    for field in fields {
        let Some(ident) = &field.ident else {
            continue;
        };
        let attrs = FieldAttrs::parse(&field.attrs);
        if is_phantom(&field.ty) || (attrs.skip_serializing && attrs.skip_deserializing) {
            continue;
        }
        let ident = unraw(ident);
        let ty = &field.ty;
        deps.push(ty.clone());

        let name = by_dir(
            |dir| json_name(&ident, &attrs.rename, rule, dir, false),
            |name| quote!(#name),
        );
        let presence = by_dir(
            |dir| attrs.presence(dir, container_default),
            presence_tokens,
        );
        let ts = ts_ref(ty);
        let flatten = if attrs.flatten {
            quote!(::std::option::Option::Some(
                <#ty as ::tauri_rs_ts_ipc::TsType>::ts_flatten()
            ))
        } else {
            quote!(::std::option::Option::None)
        };
        res.push(quote! {
            ::tauri_rs_ts_ipc::Field {
                name: #name,
                presence: #presence,
                ty: #ts,
                flatten: #flatten,
            }
        });
    }
    res
}

fn struct_kind(fields: &Fields, container: &ContainerAttrs, deps: &mut Vec<Type>) -> TokenStream {
    match fields {
        Fields::Unit => quote!(::tauri_rs_ts_ipc::DeclKind::Unit),
        Fields::Unnamed(fields) => {
            let types = unnamed_types(&fields.unnamed);
            deps.extend(types.iter().map(|ty| (*ty).clone()));
            let ts = types.iter().map(|ty| ts_ref(ty));
            quote!(::tauri_rs_ts_ipc::DeclKind::Tuple(::std::vec![#(#ts),*]))
        }
        Fields::Named(named) if container.transparent => {
            match unnamed_types(&named.named).first() {
                Some(ty) => {
                    deps.push((*ty).clone());
                    let ts = ts_ref(ty);
                    quote!(::tauri_rs_ts_ipc::DeclKind::Tuple(::std::vec![#ts]))
                }
                None => quote!(::tauri_rs_ts_ipc::DeclKind::Unit),
            }
        }
        Fields::Named(_) => {
            let fields = named_fields(fields, &container.rename_all, container.default, deps);
            quote!(::tauri_rs_ts_ipc::DeclKind::Interface(
                ::std::vec![#(#fields),*]
            ))
        }
    }
}

fn enum_kind(
    data: &syn::DataEnum,
    container: &ContainerAttrs,
    deps: &mut Vec<Type>,
) -> TokenStream {
    let tagging = match (container.untagged, &container.tag, &container.content) {
        (true, _, _) => quote!(::tauri_rs_ts_ipc::Tagging::Untagged),
        (false, Some(tag), Some(content)) => {
            quote!(::tauri_rs_ts_ipc::Tagging::Adjacent { tag: #tag, content: #content })
        }
        (false, Some(tag), None) => quote!(::tauri_rs_ts_ipc::Tagging::Internal { tag: #tag }),
        (false, None, _) => quote!(::tauri_rs_ts_ipc::Tagging::External),
    };

    let variants = data
        .variants
        .iter()
        .map(|variant| {
            let ident = unraw(&variant.ident);
            let attrs = VariantAttrs::parse(&variant.attrs);
            let name = by_dir(
                |dir| json_name(&ident, &attrs.rename, &container.rename_all, dir, true),
                |name| quote!(#name),
            );
            let present = by_dir(|dir| attrs.present(dir), |present| quote!(#present));
            let untagged = attrs.untagged;
            let data = match &variant.fields {
                Fields::Unit => quote!(::tauri_rs_ts_ipc::VariantData::Unit),
                Fields::Unnamed(fields) => {
                    let types = unnamed_types(&fields.unnamed);
                    deps.extend(types.iter().map(|ty| (*ty).clone()));
                    let ts = types.iter().map(|ty| ts_ref(ty)).collect::<Vec<_>>();
                    if ts.len() == 1 {
                        let ts = &ts[0];
                        quote!(::tauri_rs_ts_ipc::VariantData::Newtype(#ts))
                    } else {
                        quote!(::tauri_rs_ts_ipc::VariantData::Tuple(::std::vec![#(#ts),*]))
                    }
                }
                Fields::Named(_) => {
                    let fields = named_fields(&variant.fields, &attrs.rename_all, false, deps);
                    quote!(::tauri_rs_ts_ipc::VariantData::Struct(
                        ::std::vec![#(#fields),*]
                    ))
                }
            };
            quote! {
                ::tauri_rs_ts_ipc::Variant {
                    ident: #ident,
                    name: #name,
                    present: #present,
                    untagged: #untagged,
                    data: #data,
                }
            }
        })
        .collect::<Vec<_>>();

    quote! {
        ::tauri_rs_ts_ipc::DeclKind::Enum {
            tagging: #tagging,
            variants: ::std::vec![#(#variants),*],
        }
    }
}
