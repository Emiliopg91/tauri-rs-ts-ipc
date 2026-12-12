use std::path::Path;

use crate::commons::{TypeRepr, location};
use crate::serde_attrs::{RenameRule, command_rename_rule, ts_key};

#[derive(Debug, Clone)]
pub struct CommandDefinition {
    pub name: String,
    pub ret_type: Option<TypeRepr>,
    /// Parameters in declaration order, those of a supported type
    pub params: Vec<(String, TypeRepr)>,
    pub location: String,
    pub module: String,
    pub dont_log: bool,
    /// Case of the argument names Tauri reads
    pub arg_rule: RenameRule,
    /// Why parameters or the result were left out
    pub unsupported: Vec<String>,
    /// Full paths of the types used by the parameters and the return type, set once the whole
    /// file has been read
    pub deps: Vec<String>,
    /// Those used by the parameters, which the frontend sends
    pub param_deps: Vec<String>,
    /// Those used by the result, which the frontend receives
    pub ret_deps: Vec<String>,
}

impl CommandDefinition {
    pub fn full_name(&self) -> String {
        format!("{}::{}", self.module, self.name)
    }

    pub fn types(&self) -> impl Iterator<Item = &TypeRepr> {
        self.params.iter().map(|(_, ty)| ty).chain(&self.ret_type)
    }

    pub fn to_typescript(&self) -> String {
        let ret_type_str = match &self.ret_type {
            Some(v) => v.to_typescript(),
            None => "void".to_string(),
        };

        let pars = self
            .params
            .iter()
            .map(|(name, ty)| format!("{}: {}", Self::ts_param(name), ty.to_typescript()))
            .collect::<Vec<String>>()
            .join(", ");

        let payload = if self.params.is_empty() {
            String::new()
        } else {
            let names = self
                .params
                .iter()
                .map(|(name, _)| {
                    let (key, param) = (self.arg_rule.apply_to_field(name), Self::ts_param(name));
                    if key == param {
                        param
                    } else {
                        format!("{}: {param}", ts_key(&key))
                    }
                })
                .collect::<Vec<_>>();
            format!(", {{ {} }}", names.join(", "))
        };

        let mut res = String::new();
        res.push_str(&format!("// {}\n", self.location));
        res.push_str(&format!(
            "public static {}({}): Promise<{}> {{\n",
            self.name_to_camelcase(),
            pars,
            ret_type_str
        ));
        res.push_str(&format!(
            "  return BackendClient.inner_invoke(\"{}\"{}); \n",
            self.name, payload
        ));
        res.push_str("}\n");

        res
    }

    /// The TypeScript name of a parameter: camelCase
    fn ts_param(name: &str) -> String {
        RenameRule::Camel.apply_to_field(name.strip_prefix("r#").unwrap_or(name))
    }

    fn name_to_camelcase(&self) -> String {
        let mut res = String::new();
        let mut upper = false;
        for c in self.name.chars() {
            if c == '_' {
                upper = true;
            } else {
                if upper {
                    res.extend(c.to_uppercase());
                } else {
                    res.push(c);
                }
                upper = false;
            }
        }
        res
    }

    pub fn file_content(commands: &[CommandDefinition], model_names: &[String]) -> String {
        let struct_names = model_names.join(", ");

        let mut content = String::new();
        content.push_str(
            "//Auto generated file, do not edit manually

import { invoke, InvokeArgs } from \"@tauri-apps/api/core\";\n\n",
        );
        content.push_str(&format!(
            "import {{ {} }} from \"./models\";\n\n",
            struct_names
        ));
        content.push_str("export class BackendClient {\n\n");

        let dont_log = commands
            .iter()
            .filter(|cmd| cmd.dont_log)
            .map(|cmd| format!("\"{}\"", cmd.name))
            .collect::<Vec<String>>()
            .join(", ");
        content.push_str(&format!(
            "    private static DONT_LOG_COMMANDS: string[] = [{}];\n\n",
            dont_log
        ));

        for cmd in commands {
            content.push_str(&format!("\t{}", cmd.to_typescript().replace("\n", "\n\t")));
            content.push_str("\n\n");
        }
        content.push_str(
            "
	private static inner_invoke<R>(method: string, payload?: InvokeArgs): Promise<R> {
		const do_log = !BackendClient.DONT_LOG_COMMANDS.includes(method);
		if(do_log) {
			console.debug(\"Invoking command '\"+method+\"', payload: \", payload);
		}
		return invoke<R>(method, payload).then(
			(response) => {
				if(do_log) {
					console.debug(\"Finished command '\"+method+\"', response: \", response);
				}
				return response;
			},
			(err: unknown) => {
				if(do_log) {
					console.debug(\"Failed command '\"+method+\"', reason: \", err);
				}
				throw err;
			},
		);
	}\n",
        );
        content.push('}');
        content
    }

    fn has_tauri_command_attr(attrs: &[syn::Attribute]) -> bool {
        attrs.iter().any(|attr| {
            let path = attr.path();
            path.segments.len() == 2
                && path.segments[0].ident == "tauri"
                && path.segments[1].ident == "command"
        })
    }

    fn has_dont_log_attr(attrs: &[syn::Attribute]) -> bool {
        attrs.iter().any(|attr| {
            if !attr.path().is_ident("doc") {
                return false;
            }
            if let syn::Meta::NameValue(syn::MetaNameValue {
                value:
                    syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(s),
                        ..
                    }),
                ..
            }) = &attr.meta
            {
                return s.value().contains("@dont_log");
            }
            false
        })
    }

    /// Parameters Tauri injects instead of taking them from the frontend
    fn is_type_excluded(ty: &syn::Type) -> bool {
        match ty {
            syn::Type::Reference(r) => Self::is_type_excluded(&r.elem),
            syn::Type::Path(type_path) => type_path.path.segments.last().is_some_and(|seg| {
                [
                    "WebviewWindow",
                    "Window",
                    "Webview",
                    "AppHandle",
                    "State",
                    "Channel",
                ]
                .iter()
                .any(|ity| seg.ident == ity)
            }),
            _ => false,
        }
    }

    pub fn from_item_fn(
        fn_def: &syn::ItemFn,
        base_dir: &Path,
        file: &Path,
        module: &str,
    ) -> Option<Self> {
        if !Self::has_tauri_command_attr(&fn_def.attrs) {
            return None;
        }

        let name = fn_def.sig.ident.to_string();
        let mut params = Vec::new();
        let mut unsupported = Vec::new();
        for input in &fn_def.sig.inputs {
            if let syn::FnArg::Typed(pat_type) = input
                && !Self::is_type_excluded(&pat_type.ty)
                && let syn::Pat::Ident(id) = pat_type.pat.as_ref()
            {
                let param = id.ident.to_string();
                match TypeRepr::for_frontend(
                    &format!("Parameter `{param}` of `{name}`"),
                    &pat_type.ty,
                ) {
                    Ok(ty) => params.push((param, ty)),
                    Err(msg) => unsupported.push(msg),
                }
            }
        }

        let ret_type = match &fn_def.sig.output {
            syn::ReturnType::Type(_, ty) => {
                match TypeRepr::for_frontend(&format!("The result of `{name}`"), ty) {
                    Ok(ty) => Some(ty),
                    Err(msg) => {
                        unsupported.push(msg);
                        None
                    }
                }
            }
            syn::ReturnType::Default => None,
        };

        Some(CommandDefinition {
            name,
            ret_type,
            params,
            unsupported,
            location: location(base_dir, file),
            module: module.to_string(),
            dont_log: Self::has_dont_log_attr(&fn_def.attrs),
            arg_rule: command_rename_rule(&fn_def.attrs),
            deps: Vec::new(),
            param_deps: Vec::new(),
            ret_deps: Vec::new(),
        })
    }
}
