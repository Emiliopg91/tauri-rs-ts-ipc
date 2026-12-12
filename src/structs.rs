use std::path::Path;

use crate::{
    commons::{GenericWrapper, Imports, TypeRepr, location},
    serde_attrs::{
        ContainerAttrs, Direction, FieldAttrs, Pair, Presence, RenameRule, json_name, ts_key,
    },
};

/// A named field of a struct or a struct variant
#[derive(Debug, Clone)]
pub struct FieldDef {
    pub ident: String,
    pub ty: TypeRepr,
    pub attrs: FieldAttrs,
}

impl FieldDef {
    /// The named fields of a supported type, reporting the others in `unsupported`
    pub fn parse_all(
        fields: &syn::Fields,
        owner: &str,
        unsupported: &mut Vec<String>,
    ) -> Vec<Self> {
        let mut res = Vec::new();
        for field in fields {
            let Some(ident) = &field.ident else {
                continue;
            };
            if is_phantom(&field.ty) {
                continue;
            }
            let attrs = FieldAttrs::parse(&field.attrs);
            if attrs.skip_serializing && attrs.skip_deserializing {
                continue;
            }
            let ident = ident.to_string();
            let ident = ident.strip_prefix("r#").unwrap_or(&ident).to_string();
            match TypeRepr::for_frontend(&format!("Field `{owner}.{ident}`"), &field.ty) {
                Ok(ty) => res.push(FieldDef { ident, ty, attrs }),
                Err(msg) => unsupported.push(msg),
            }
        }
        res
    }

    /// The TypeScript properties of the fields that aren't flattened, sorted by name
    pub fn properties(
        fields: &[FieldDef],
        rule: &Pair<RenameRule>,
        dir: Direction,
        container_default: bool,
    ) -> Vec<String> {
        let mut props = fields
            .iter()
            .filter(|f| !f.attrs.flatten)
            .filter_map(|f| {
                let name = json_name(&f.ident, &f.attrs.rename, rule, dir, false);
                let optional = match f.attrs.presence(dir, container_default) {
                    Presence::Omitted => return None,
                    Presence::Optional => "?",
                    Presence::Required => "",
                };
                let prop = format!("{}{optional}: {}", ts_key(&name), f.ty.to_typescript());
                Some((name, prop))
            })
            .collect::<Vec<_>>();
        props.sort();
        props.into_iter().map(|(_, prop)| prop).collect()
    }
}

#[derive(Debug, Clone)]
pub enum StructShape {
    Named(Vec<FieldDef>),
    Tuple(Vec<TypeRepr>),
    Unit,
}

#[derive(Debug, Clone)]
pub struct StructDefinition {
    pub name: String,
    pub shape: StructShape,
    pub attrs: ContainerAttrs,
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

    pub fn types(&self) -> Vec<&TypeRepr> {
        match &self.shape {
            StructShape::Named(fields) => fields.iter().map(|f| &f.ty).collect(),
            StructShape::Tuple(types) => types.iter().collect(),
            StructShape::Unit => Vec::new(),
        }
    }

    pub fn unalias(&mut self, imports: &Imports) {
        match &mut self.shape {
            StructShape::Named(fields) => fields.iter_mut().for_each(|f| f.ty.unalias(imports)),
            StructShape::Tuple(types) => types.iter_mut().for_each(|t| t.unalias(imports)),
            StructShape::Unit => {}
        }
    }

    pub fn to_typescript(&self, dir: Direction) -> String {
        let alias = |ts: String| format!("// {}\nexport type {} = {ts};", self.location, self.name);
        match &self.shape {
            StructShape::Unit => alias("null".to_string()),
            StructShape::Tuple(types) if types.len() == 1 => alias(types[0].to_typescript()),
            StructShape::Tuple(types) => alias(format!(
                "[{}]",
                types
                    .iter()
                    .map(TypeRepr::to_typescript)
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            StructShape::Named(fields) if self.attrs.transparent => alias(
                fields
                    .first()
                    .map(|f| f.ty.to_typescript())
                    .unwrap_or_else(|| "null".to_string()),
            ),
            StructShape::Named(fields) => {
                let extends = fields
                    .iter()
                    .filter(|f| f.attrs.flatten)
                    .map(|f| match &f.ty {
                        TypeRepr::Generic {
                            wrapper: GenericWrapper::Option,
                            types,
                        } => format!(
                            "Partial<{}>",
                            types[0]
                                .as_ref()
                                .map(TypeRepr::to_typescript)
                                .unwrap_or_default()
                        ),
                        ty => ty.to_typescript(),
                    })
                    .collect::<Vec<_>>();
                let extends = if extends.is_empty() {
                    String::new()
                } else {
                    format!(" extends {}", extends.join(", "))
                };

                let mut code = format!(
                    "// {}\nexport interface {}{extends} {{\n",
                    self.location, self.name
                );
                for prop in
                    FieldDef::properties(fields, &self.attrs.rename_all, dir, self.attrs.default)
                {
                    code.push_str(&format!("  {prop};\n"));
                }
                code.push('}');
                code
            }
        }
    }

    pub fn from_item_struct(
        struct_def: &syn::ItemStruct,
        base_dir: &Path,
        file: &Path,
        module: &str,
    ) -> Self {
        let name = struct_def.ident.to_string();
        let mut unsupported = Vec::new();
        let shape = match &struct_def.fields {
            syn::Fields::Named(_) => StructShape::Named(FieldDef::parse_all(
                &struct_def.fields,
                &name,
                &mut unsupported,
            )),
            syn::Fields::Unnamed(fields) => {
                let mut types = Vec::new();
                for (i, f) in fields.unnamed.iter().enumerate() {
                    if is_phantom(&f.ty) {
                        continue;
                    }
                    match TypeRepr::for_frontend(&format!("Field `{name}.{i}`"), &f.ty) {
                        Ok(ty) => types.push(ty),
                        Err(msg) => unsupported.push(msg),
                    }
                }
                StructShape::Tuple(types)
            }
            syn::Fields::Unit => StructShape::Unit,
        };

        StructDefinition {
            name,
            shape,
            attrs: ContainerAttrs::parse(&struct_def.attrs),
            unsupported,
            location: location(base_dir, file),
            module: module.to_string(),
            deps: Vec::new(),
        }
    }
}

/// `PhantomData`, which serializes to nothing
pub fn is_phantom(ty: &syn::Type) -> bool {
    matches!(ty, syn::Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "PhantomData"))
}
