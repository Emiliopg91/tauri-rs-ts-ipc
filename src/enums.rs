use std::path::Path;

use crate::commons::location;

#[derive(Debug, Clone)]
pub struct EnumDefinition {
    pub name: String,
    pub variants: Vec<String>,
    pub location: String,
    pub module: String,
}

impl EnumDefinition {
    pub fn full_name(&self) -> String {
        format!("{}::{}", self.module, self.name)
    }

    pub fn to_typescript(&self) -> String {
        let mut code = String::new();
        code.push_str(&format!("// {}\n", self.location));
        code.push_str(&format!("export enum {} {{\n", self.name));
        for variant in &self.variants {
            code.push_str(&format!("\t{} = \"{}\",\n", variant, variant));
        }
        code.push('}');
        code
    }

    pub fn from_item_enum(
        item_enum: &syn::ItemEnum,
        base_dir: &Path,
        file: &Path,
        module: &str,
    ) -> Self {
        EnumDefinition {
            name: item_enum.ident.to_string(),
            variants: item_enum
                .variants
                .iter()
                .map(|v| v.ident.to_string())
                .collect(),
            location: location(base_dir, file),
            module: module.to_string(),
        }
    }
}
