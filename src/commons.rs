use std::{
    collections::{HashMap, HashSet},
    fmt::Debug,
    fs,
    path::{Path, PathBuf},
};

use quote::ToTokens;
use syn::{
    ExprClosure, ExprMethodCall, FnArg, ImplItemFn, ItemFn, Local, Pat, PatType, Type,
    spanned::Spanned, visit::Visit,
};

use crate::{
    commands::CommandDefinition, enums::EnumDefinition, events::EventDefinition,
    serde_attrs::Direction, structs::StructDefinition,
};

/// Local name of each imported item to its full path (`use a::B as C` maps `C` to `a::B`)
pub type Imports = HashMap<String, String>;

pub fn standard_type_assoc(name: &str) -> Option<&'static str> {
    Some(match name {
        "bool" => "boolean",
        "i8" | "i16" | "i32" | "isize" => "number",
        "i64" => "string",
        "u8" | "u16" | "u32" | "u64" | "usize" => "number",
        "f32" | "f64" => "number",
        "str" | "String" => "string",
        "None" => "void",
        "()" => "void",
        _ => return None,
    })
}

/// Full path of a type used in `module`, by its bare name: the import that brings it in, or else
/// the module itself (a type declared there, or reached through a glob or a re-export, which
/// `resolve_type` then finds by name)
pub fn qualify(imports: &Imports, module: &str, name: &str) -> String {
    imports
        .get(name)
        .cloned()
        .unwrap_or_else(|| format!("{module}::{name}"))
}

/// Where a definition comes from, relative to the project: `From src-tauri/src/x.rs`. No line, so
/// the generated files don't change when code above the definition moves.
pub fn location(base_dir: &Path, file: &Path) -> String {
    let project_dir = base_dir.parent().and_then(Path::parent).unwrap_or(base_dir);
    format!(
        "From {}",
        file.strip_prefix(project_dir).unwrap_or(file).display()
    )
}

/// Module path of a source file under `base_dir`: `a/b.rs` and `a/b/mod.rs` are `crate::a::b`,
/// `lib.rs` and `main.rs` the crate root
pub fn module_path(base_dir: &Path, file: &Path) -> String {
    let rel = file
        .strip_prefix(base_dir)
        .unwrap_or(file)
        .with_extension("");
    let mut segments = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    if segments.last().is_some_and(|s| s == "mod")
        || (segments.len() == 1 && (segments[0] == "lib" || segments[0] == "main"))
    {
        segments.pop();
    }
    std::iter::once("crate".to_string())
        .chain(segments)
        .collect::<Vec<_>>()
        .join("::")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenericWrapper {
    Vec,
    Map,
    Option,
    Result,
    Tuple,
}

#[derive(Debug, Clone)]
pub enum TypeRepr {
    Simple(String),
    Generic {
        wrapper: GenericWrapper,
        /// `None` for an unsupported type argument
        types: Vec<Option<TypeRepr>>,
    },
    Void,
}

impl TypeRepr {
    /// The representation of a type, `None` if it isn't supported
    pub fn from_syn_type(ty: &syn::Type) -> Option<TypeRepr> {
        match ty {
            syn::Type::Reference(r) => TypeRepr::from_syn_type(&r.elem),
            syn::Type::Paren(p) => TypeRepr::from_syn_type(&p.elem),
            syn::Type::Group(g) => TypeRepr::from_syn_type(&g.elem),
            syn::Type::Tuple(t) if t.elems.is_empty() => Some(TypeRepr::Simple("()".to_string())),
            syn::Type::Tuple(t) => Some(TypeRepr::Generic {
                wrapper: GenericWrapper::Tuple,
                types: t.elems.iter().map(TypeRepr::from_syn_type).collect(),
            }),
            syn::Type::Path(type_path) => {
                let segment = type_path.path.segments.last()?;
                let ident = segment.ident.to_string();
                let syn::PathArguments::AngleBracketed(angle) = &segment.arguments else {
                    return Some(TypeRepr::Simple(ident));
                };

                // Serde writes sets as arrays
                let wrapper = if ident == "Vec" || ident == "VecDeque" || ident.ends_with("Set") {
                    GenericWrapper::Vec
                } else if ident.ends_with("Map") {
                    GenericWrapper::Map
                } else if ident == "Option" {
                    GenericWrapper::Option
                } else if ident == "Result" {
                    GenericWrapper::Result
                } else {
                    return None;
                };
                let types = angle
                    .args
                    .iter()
                    .filter_map(|arg| match arg {
                        syn::GenericArgument::Type(t) => Some(TypeRepr::from_syn_type(t)),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                (!types.is_empty()).then_some(TypeRepr::Generic { wrapper, types })
            }
            _ => None,
        }
    }

    /// Replaces the names of types imported under an alias (`use a::B as C`) by their real names,
    /// those the models file declares
    pub fn unalias(&mut self, imports: &Imports) {
        match self {
            TypeRepr::Simple(name) => {
                if let Some(real) = imports
                    .get(name.as_str())
                    .and_then(|p| p.rsplit("::").next())
                {
                    *name = real.to_string();
                }
            }
            TypeRepr::Generic { types, .. } => {
                types.iter_mut().flatten().for_each(|t| t.unalias(imports));
            }
            TypeRepr::Void => {}
        }
    }

    /// Whether every type it contains is supported
    pub fn is_complete(&self) -> bool {
        match self {
            TypeRepr::Generic { types, .. } => types
                .iter()
                .all(|t| t.as_ref().is_some_and(TypeRepr::is_complete)),
            _ => true,
        }
    }

    /// The representation of a type the frontend uses, or the message reporting it unsupported
    pub fn for_frontend(what: &str, ty: &syn::Type) -> Result<TypeRepr, String> {
        match TypeRepr::from_syn_type(ty) {
            Some(repr) if repr.is_complete() => Ok(repr),
            _ => Err(format!(
                "{what} has the unsupported type `{}`",
                ty.to_token_stream()
            )),
        }
    }

    pub fn to_typescript(&self) -> String {
        match self {
            TypeRepr::Simple(s) => standard_type_assoc(s)
                .map(|ts| ts.to_string())
                .unwrap_or_else(|| s.clone()),
            TypeRepr::Generic { wrapper, types } => {
                let types = types
                    .iter()
                    .flatten()
                    .map(TypeRepr::to_typescript)
                    .collect::<Vec<_>>();
                let first = types.first().cloned().unwrap_or_else(|| "unknown".into());
                match wrapper {
                    GenericWrapper::Vec => {
                        if first.contains('|') {
                            format!("({first})[]")
                        } else {
                            format!("{first}[]")
                        }
                    }
                    // Option<Option<T>> is still a single null in JSON
                    GenericWrapper::Option if first.ends_with(" | null") => first,
                    GenericWrapper::Option => format!("{first} | null"),
                    GenericWrapper::Map => {
                        let second = types.get(1).cloned().unwrap_or_else(|| "unknown".into());
                        format!("Record<{first}, {second}>")
                    }
                    GenericWrapper::Tuple => format!("[{}]", types.join(", ")),
                    GenericWrapper::Result => first,
                }
            }
            TypeRepr::Void => "void".to_string(),
        }
    }

    pub fn inner_leaf_types(&self) -> Vec<String> {
        match self {
            TypeRepr::Simple(s) => vec![s.clone()],
            TypeRepr::Generic { types, .. } => types
                .iter()
                .flatten()
                .flat_map(TypeRepr::inner_leaf_types)
                .collect(),
            TypeRepr::Void => vec![],
        }
    }
}

pub struct RsTsVisitor {
    /// Variables of the function being visited holding an `AppHandle`/`App`
    app_handle_vars: HashSet<String>,
    /// Variables of the function being visited with an explicit type
    vars: HashMap<String, TypeRepr>,

    pub module: String,

    file: PathBuf,
    base_dir: PathBuf,

    pub imports: Imports,
    use_prefix: Vec<String>,

    pub events: Vec<EventDefinition>,
    pub commands: Vec<CommandDefinition>,
    pub structs: Vec<StructDefinition>,
    pub enums: Vec<EnumDefinition>,
    /// Paths of the commands listed in `generate_handler!`, as written
    pub handlers: Vec<Vec<String>>,
    /// Whether the file calls `generate_handler!`
    pub registers_handlers: bool,
}

impl RsTsVisitor {
    pub fn new<F, B>(file: F, base_dir: B) -> Self
    where
        B: AsRef<Path>,
        F: AsRef<Path>,
    {
        Self {
            module: module_path(base_dir.as_ref(), file.as_ref()),
            app_handle_vars: HashSet::new(),
            vars: HashMap::new(),
            events: Vec::new(),
            base_dir: base_dir.as_ref().to_path_buf(),
            file: file.as_ref().to_path_buf(),
            commands: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            imports: Imports::new(),
            use_prefix: Vec::new(),
            handlers: Vec::new(),
            registers_handlers: false,
        }
    }

    fn extract_pat_ident(pat: &Pat) -> Option<String> {
        match pat {
            Pat::Ident(ident) => Some(ident.ident.to_string()),
            _ => None,
        }
    }

    /// `AppHandle`, `App` or a reference to them, by the last segment of the type path
    fn is_app_type(ty: &syn::Type) -> bool {
        match ty {
            Type::Reference(r) => Self::is_app_type(&r.elem),
            Type::Paren(p) => Self::is_app_type(&p.elem),
            Type::Group(g) => Self::is_app_type(&g.elem),
            Type::Path(p) => p
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident == "AppHandle" || s.ident == "App"),
            _ => false,
        }
    }

    /// An expression yielding an app handle already tracked: `app`, `&app`, `app.clone()`
    fn is_app_expr(&self, expr: &syn::Expr) -> bool {
        match expr {
            syn::Expr::Path(p) => p
                .path
                .get_ident()
                .is_some_and(|i| self.app_handle_vars.contains(&i.to_string())),
            syn::Expr::Reference(r) => self.is_app_expr(&r.expr),
            syn::Expr::Paren(p) => self.is_app_expr(&p.expr),
            syn::Expr::MethodCall(m) if m.method == "clone" => self.is_app_expr(&m.receiver),
            _ => false,
        }
    }

    fn track_typed_var(&mut self, pat: &Pat, ty: &Type) {
        if let Some(name) = Self::extract_pat_ident(pat) {
            if Self::is_app_type(ty) {
                self.app_handle_vars.insert(name);
            } else if let Some(ty) = Self::get_type_repr(ty) {
                self.vars.insert(name, ty);
            }
        }
    }

    fn get_type_repr(ty: &Type) -> Option<TypeRepr> {
        let Type::Path(type_path) = ty else {
            return None;
        };
        let last = type_path.path.segments.last()?.ident.to_string();
        match standard_type_assoc(&last) {
            Some(_) => Some(TypeRepr::Simple(last)),
            None => TypeRepr::from_syn_type(ty),
        }
    }

    /// Full path of a `use` leaf, with `self` and `super` replaced by the module they name
    fn absolute_use_path(&self, leaf: &str) -> String {
        let mut module = self.module.split("::").collect::<Vec<_>>();
        let mut rest = self.use_prefix.iter().map(String::as_str).peekable();
        match rest.peek() {
            Some(&"self") => {
                rest.next();
            }
            Some(&"super") => {
                while rest.next_if_eq(&"super").is_some() {
                    module.pop();
                }
            }
            _ => module.clear(),
        }
        module
            .into_iter()
            .chain(rest)
            .chain(std::iter::once(leaf))
            .collect::<Vec<_>>()
            .join("::")
    }

    /// Full path of a path written in this file, once all its imports are known: `crate::`,
    /// `self::` and `super::` paths, those starting with an imported name, or else an item or
    /// module of this module
    pub fn resolve_path(&self, segments: &[String]) -> String {
        let mut module = self
            .module
            .split("::")
            .map(str::to_string)
            .collect::<Vec<_>>();
        let mut rest = segments.iter().cloned().peekable();
        match rest.peek().map(String::as_str) {
            Some("crate") => module.clear(),
            Some("self") => {
                rest.next();
            }
            Some("super") => {
                while rest.next_if(|s| s == "super").is_some() {
                    module.pop();
                }
            }
            Some(first) => {
                if let Some(full) = self.imports.get(first) {
                    module = full.split("::").map(str::to_string).collect();
                    rest.next();
                }
            }
            None => {}
        }
        module
            .into_iter()
            .chain(rest)
            .collect::<Vec<_>>()
            .join("::")
    }

    /// Visits a function with its own variables: those of another function never leak into it
    fn in_fn_scope(&mut self, visit: impl FnOnce(&mut Self)) {
        let vars = std::mem::take(&mut self.vars);
        let app_handle_vars = std::mem::take(&mut self.app_handle_vars);
        visit(self);
        self.vars = vars;
        self.app_handle_vars = app_handle_vars;
    }
}

impl<'ast> Visit<'ast> for RsTsVisitor {
    fn visit_item_enum(&mut self, item_enum: &'ast syn::ItemEnum) {
        self.enums.push(EnumDefinition::from_item_enum(
            item_enum,
            &self.base_dir,
            &self.file,
            &self.module,
        ));
        syn::visit::visit_item_enum(self, item_enum);
    }

    fn visit_item_struct(&mut self, struct_def: &'ast syn::ItemStruct) {
        self.structs.push(StructDefinition::from_item_struct(
            struct_def,
            &self.base_dir,
            &self.file,
            &self.module,
        ));
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if mac
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident == "generate_handler")
        {
            self.registers_handlers = true;
            let paths = mac
                .parse_body_with(
                    syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated,
                )
                .unwrap_or_else(|e| {
                    panic!(
                        "Failed to read `generate_handler!` at {}:{}: {e}",
                        self.file.display(),
                        line_of(mac)
                    )
                });
            self.handlers.extend(paths.iter().map(|path| {
                path.segments
                    .iter()
                    .map(|s| s.ident.to_string())
                    .collect::<Vec<_>>()
            }));
        }
        syn::visit::visit_macro(self, mac);
    }

    fn visit_item_fn(&mut self, fn_def: &'ast ItemFn) {
        if let Some(cmd) =
            CommandDefinition::from_item_fn(fn_def, &self.base_dir, &self.file, &self.module)
        {
            self.commands.push(cmd);
        }
        self.in_fn_scope(|this| syn::visit::visit_item_fn(this, fn_def));
    }

    fn visit_impl_item_fn(&mut self, fn_def: &'ast ImplItemFn) {
        self.in_fn_scope(|this| syn::visit::visit_impl_item_fn(this, fn_def));
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        if let Some(event) = EventDefinition::from_expr_method_call(
            node,
            &self.app_handle_vars,
            &self.vars,
            &self.file,
        ) {
            self.events.push(event);
        }
        syn::visit::visit_expr_method_call(self, node);
    }

    fn visit_use_path(&mut self, path: &'ast syn::UsePath) {
        self.use_prefix.push(path.ident.to_string());
        syn::visit::visit_use_path(self, path);
        self.use_prefix.pop();
    }

    fn visit_use_name(&mut self, name: &'ast syn::UseName) {
        let local = name.ident.to_string();
        if local != "self" {
            let full = self.absolute_use_path(&local);
            self.imports.insert(local, full);
        }
    }

    fn visit_use_rename(&mut self, rename: &'ast syn::UseRename) {
        let full = self.absolute_use_path(&rename.ident.to_string());
        self.imports.insert(rename.rename.to_string(), full);
    }

    fn visit_fn_arg(&mut self, node: &'ast FnArg) {
        if let FnArg::Typed(pat_type) = node {
            self.track_typed_var(&pat_type.pat, &pat_type.ty);
        }
        syn::visit::visit_fn_arg(self, node);
    }

    fn visit_local(&mut self, node: &'ast Local) {
        match &node.pat {
            Pat::Type(PatType { ty, pat, .. }) => self.track_typed_var(pat, ty),
            Pat::Ident(pat_ident) => {
                if let Some(init) = &node.init
                    && self.is_app_expr(&init.expr)
                {
                    self.app_handle_vars.insert(pat_ident.ident.to_string());
                }
            }
            _ => {}
        }
        syn::visit::visit_local(self, node);
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        for input in &node.inputs {
            if let Pat::Type(PatType { ty, pat, .. }) = input
                && Self::is_app_type(ty)
                && let Some(name) = Self::extract_pat_ident(pat)
            {
                self.app_handle_vars.insert(name);
            }
        }
        syn::visit::visit_expr_closure(self, node);
    }
}

/// A type written to the models file
#[derive(Debug, Clone)]
pub enum TsItem {
    Struct(StructDefinition),
    Enum(EnumDefinition),
}

impl TsItem {
    pub fn name(&self) -> &str {
        match self {
            TsItem::Struct(s) => &s.name,
            TsItem::Enum(e) => &e.name,
        }
    }

    pub fn location(&self) -> &str {
        match self {
            TsItem::Struct(s) => &s.location,
            TsItem::Enum(e) => &e.location,
        }
    }

    pub fn full_name(&self) -> String {
        match self {
            TsItem::Struct(s) => s.full_name(),
            TsItem::Enum(e) => e.full_name(),
        }
    }

    pub fn deps(&self) -> &[String] {
        match self {
            TsItem::Struct(s) => &s.deps,
            TsItem::Enum(e) => &e.deps,
        }
    }

    pub fn unsupported(&self) -> &[String] {
        match self {
            TsItem::Struct(s) => &s.unsupported,
            TsItem::Enum(e) => &e.unsupported,
        }
    }

    pub fn to_typescript(&self, dir: Direction) -> String {
        match self {
            TsItem::Struct(s) => s.to_typescript(dir),
            TsItem::Enum(e) => e.to_typescript(dir),
        }
    }
}

/// The models file: each type as the JSON of the way it crosses the IPC boundary
pub fn models_content(items: &[(TsItem, Direction)]) -> String {
    let mut content = String::new();
    content.push_str("//Auto generated file, do not edit manually\n\n");
    for (item, dir) in items {
        content.push_str(&item.to_typescript(*dir));
        content.push_str("\n\n");
    }
    content
}

/// Writes `content` unless the file already holds it, so an unchanged file keeps its timestamp.
/// Returns whether it was written.
pub fn write_if_changed(file: &Path, content: &str) -> bool {
    if fs::read_to_string(file).is_ok_and(|current| current == content) {
        return false;
    }
    fs::write(file, content)
        .unwrap_or_else(|e| panic!("Failed to write '{}': {e}", file.display()));
    true
}

/// Line of a node, for error messages
pub fn line_of(node: &impl Spanned) -> usize {
    node.span().start().line
}
