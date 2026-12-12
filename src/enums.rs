use std::path::Path;

use crate::{
    commons::{Imports, TypeRepr, location},
    serde_attrs::{ContainerAttrs, Direction, VariantAttrs, json_name, ts_key},
    structs::{FieldDef, is_phantom},
};

#[derive(Debug, Clone)]
pub enum VariantData {
    Unit,
    Newtype(TypeRepr),
    Tuple(Vec<TypeRepr>),
    Struct(Vec<FieldDef>),
}

#[derive(Debug, Clone)]
pub struct VariantDef {
    pub ident: String,
    pub attrs: VariantAttrs,
    pub data: VariantData,
}

#[derive(Debug, Clone)]
pub struct EnumDefinition {
    pub name: String,
    pub variants: Vec<VariantDef>,
    pub attrs: ContainerAttrs,
    pub location: String,
    pub module: String,
    /// Why variants were left out
    pub unsupported: Vec<String>,
    /// Full paths of the types used by the variants, set once the whole file has been read
    pub deps: Vec<String>,
}

impl EnumDefinition {
    pub fn full_name(&self) -> String {
        format!("{}::{}", self.module, self.name)
    }

    pub fn types(&self) -> Vec<&TypeRepr> {
        self.variants
            .iter()
            .flat_map(|v| -> Vec<&TypeRepr> {
                match &v.data {
                    VariantData::Unit => Vec::new(),
                    VariantData::Newtype(ty) => vec![ty],
                    VariantData::Tuple(types) => types.iter().collect(),
                    VariantData::Struct(fields) => fields.iter().map(|f| &f.ty).collect(),
                }
            })
            .collect()
    }

    pub fn unalias(&mut self, imports: &Imports) {
        for variant in &mut self.variants {
            match &mut variant.data {
                VariantData::Unit => {}
                VariantData::Newtype(ty) => ty.unalias(imports),
                VariantData::Tuple(types) => types.iter_mut().for_each(|t| t.unalias(imports)),
                VariantData::Struct(fields) => {
                    fields.iter_mut().for_each(|f| f.ty.unalias(imports))
                }
            }
        }
    }

    pub fn to_typescript(&self, dir: Direction) -> String {
        let variants = self
            .variants
            .iter()
            .filter(|v| v.attrs.present(dir))
            .map(|v| {
                let name = json_name(&v.ident, &v.attrs.rename, &self.attrs.rename_all, dir, true);
                (v, name)
            })
            .collect::<Vec<_>>();

        let plain = !self.attrs.untagged
            && self.attrs.tag.is_none()
            && variants
                .iter()
                .all(|(v, _)| matches!(v.data, VariantData::Unit) && !v.attrs.untagged);
        let mut code = format!("// {}\n", self.location);
        if plain {
            code.push_str(&format!("export enum {} {{\n", self.name));
            for (variant, name) in &variants {
                code.push_str(&format!("\t{} = \"{}\",\n", variant.ident, escape(name)));
            }
            code.push('}');
            return code;
        }

        let members = variants
            .iter()
            .map(|(variant, name)| self.variant_typescript(variant, name, dir))
            .collect::<Vec<_>>();
        code.push_str(&format!("export type {} =", self.name));
        if members.is_empty() {
            code.push_str(" never");
        }
        for member in members {
            code.push_str(&format!("\n  | {member}"));
        }
        code.push(';');
        code
    }

    fn variant_typescript(&self, variant: &VariantDef, name: &str, dir: Direction) -> String {
        let payload = match &variant.data {
            VariantData::Unit => None,
            VariantData::Newtype(ty) => Some(ty.to_typescript()),
            VariantData::Tuple(types) => Some(format!(
                "[{}]",
                types
                    .iter()
                    .map(TypeRepr::to_typescript)
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            VariantData::Struct(fields) => Some(object(&FieldDef::properties(
                fields,
                &variant.attrs.rename_all,
                dir,
                false,
            ))),
        };
        let tag_value = format!("\"{}\"", escape(name));

        if self.attrs.untagged || variant.attrs.untagged {
            return payload.unwrap_or_else(|| "null".to_string());
        }
        match (&self.attrs.tag, &self.attrs.content) {
            // Adjacently tagged
            (Some(tag), Some(content)) => {
                let mut props = vec![format!("{}: {tag_value}", ts_key(tag))];
                if let Some(payload) = payload {
                    props.push(format!("{}: {payload}", ts_key(content)));
                }
                object(&props)
            }
            // Internally tagged: the tag goes with the fields of the payload
            (Some(tag), None) => {
                let tag_prop = format!("{}: {tag_value}", ts_key(tag));
                match &variant.data {
                    VariantData::Struct(fields) => {
                        let mut props = vec![tag_prop];
                        props.extend(FieldDef::properties(
                            fields,
                            &variant.attrs.rename_all,
                            dir,
                            false,
                        ));
                        object(&props)
                    }
                    VariantData::Newtype(_) => {
                        format!(
                            "({} & {})",
                            object(&[tag_prop]),
                            payload.unwrap_or_default()
                        )
                    }
                    _ => object(&[tag_prop]),
                }
            }
            // Externally tagged
            _ => match payload {
                None => tag_value,
                Some(payload) => format!("{{ {}: {payload} }}", ts_key(name)),
            },
        }
    }

    pub fn from_item_enum(
        item_enum: &syn::ItemEnum,
        base_dir: &Path,
        file: &Path,
        module: &str,
    ) -> Self {
        let name = item_enum.ident.to_string();
        let mut unsupported = Vec::new();
        let mut variants = Vec::new();
        for variant in &item_enum.variants {
            let ident = variant.ident.to_string();
            let owner = format!("{name}::{ident}");
            let mut types = |fields: &syn::FieldsUnnamed| -> Option<Vec<TypeRepr>> {
                let mut res = Vec::new();
                for (i, f) in fields.unnamed.iter().enumerate() {
                    if is_phantom(&f.ty) {
                        continue;
                    }
                    match TypeRepr::for_frontend(&format!("Field `{owner}.{i}`"), &f.ty) {
                        Ok(ty) => res.push(ty),
                        Err(msg) => {
                            unsupported.push(msg);
                            return None;
                        }
                    }
                }
                Some(res)
            };
            let data = match &variant.fields {
                syn::Fields::Unit => VariantData::Unit,
                syn::Fields::Unnamed(fields) => match types(fields) {
                    None => continue,
                    Some(mut types) if types.len() == 1 => VariantData::Newtype(types.remove(0)),
                    Some(types) => VariantData::Tuple(types),
                },
                syn::Fields::Named(_) => VariantData::Struct(FieldDef::parse_all(
                    &variant.fields,
                    &owner,
                    &mut unsupported,
                )),
            };
            variants.push(VariantDef {
                ident,
                attrs: VariantAttrs::parse(&variant.attrs),
                data,
            });
        }

        EnumDefinition {
            name,
            variants,
            attrs: ContainerAttrs::parse(&item_enum.attrs),
            location: location(base_dir, file),
            module: module.to_string(),
            unsupported,
            deps: Vec::new(),
        }
    }
}

fn object(props: &[String]) -> String {
    if props.is_empty() {
        "Record<string, never>".to_string()
    } else {
        format!("{{ {} }}", props.join("; "))
    }
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}
