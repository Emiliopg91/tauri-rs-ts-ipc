use std::path::Path;

use crate::commons::{TypeRepr, location};

#[derive(Debug, Clone)]
pub struct StructDefinition {
    pub name: String,
    /// Named fields of a supported type, sorted by name
    pub fields: Vec<(String, TypeRepr)>,
    pub location: String,
    pub module: String,
    /// Why fields were left out
    pub unsupported: Vec<String>,
    /// Full paths of the types used by the fields, set once the whole file has been read
    pub deps: Vec<String>,
}

impl StructDefinition {
    pub fn full_name(&self) -> String {
        format!("{}::{}", self.module, self.name)
    }

    pub fn to_typescript(&self) -> String {
        let mut code = String::new();

        code.push_str(&format!("// {}\n", self.location));
        code.push_str(&format!("export interface {} {{\n", self.name));
        for (name, ty) in &self.fields {
            code.push_str(&format!("  {}: {};\n", name, ty.to_typescript()));
        }
        code.push('}');

        code
    }

    pub fn from_item_struct(
        struct_def: &syn::ItemStruct,
        base_dir: &Path,
        file: &Path,
        module: &str,
    ) -> Self {
        let name = struct_def.ident.to_string();
        let mut fields = Vec::new();
        let mut unsupported = Vec::new();
        for field in &struct_def.fields {
            let Some(ident) = &field.ident else {
                continue;
            };
            if is_phantom(&field.ty) {
                continue;
            }
            match TypeRepr::for_frontend(&format!("Field `{name}.{ident}`"), &field.ty) {
                Ok(ty) => fields.push((ident.to_string(), ty)),
                Err(msg) => unsupported.push(msg),
            }
        }
        fields.sort_by(|a, b| a.0.cmp(&b.0));

        StructDefinition {
            name,
            fields,
            unsupported,
            location: location(base_dir, file),
            module: module.to_string(),
            deps: Vec::new(),
        }
    }
}

/// `PhantomData`, which serializes to nothing
fn is_phantom(ty: &syn::Type) -> bool {
    matches!(ty, syn::Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "PhantomData"))
}
