use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use quote::ToTokens;
use syn::ExprMethodCall;

use crate::commons::{TypeRepr, line_of};

#[derive(Debug, Clone)]
pub struct EventDefinition {
    pub name: String,
    pub ty: TypeRepr,
    /// Where it is emitted, for error messages
    pub file: PathBuf,
    pub line: usize,
    /// Full paths of the types used by the payload, set once the whole file has been read
    pub deps: Vec<String>,
}

impl EventDefinition {
    fn to_typescript(&self) -> String {
        let mut res = String::new();
        match self.ty {
            TypeRepr::Void => {
                res.push_str(&format!(
                    "public static on{}(callback: () => void): () => void {{\n",
                    self.name_to_pascalcase(),
                ));

                res.push_str(&format!(
                    "  return BackendListener.inner_listen<undefined>(\"{}\", callback);\n",
                    self.name
                ));
            }
            _ => {
                res.push_str(&format!(
                    "public static on{}(callback: (payload: {}) => void): () => void {{\n",
                    self.name_to_pascalcase(),
                    self.ty.to_typescript()
                ));

                res.push_str(&format!(
                    "  return BackendListener.inner_listen<{}>(\"{}\", callback);\n",
                    self.ty.to_typescript(),
                    self.name
                ));
            }
        }

        res.push('}');

        res
    }

    fn name_to_pascalcase(&self) -> String {
        let mut res = String::new();
        let mut upper = true;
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

    pub fn file_content(events: &[EventDefinition], model_names: &[String]) -> String {
        let struct_names = model_names.join(", ");

        let mut content = String::new();
        content.push_str(
            "//Auto generated file, do not edit manually

import { listen } from \"@tauri-apps/api/event\";\n\n",
        );
        content.push_str(&format!(
            "import {{ {} }} from \"./models\";\n\n",
            struct_names
        ));

        content.push_str("export class BackendListener {\n");
        for event in events {
            content.push_str(&format!(
                "\t{}",
                event.to_typescript().replace("\n", "\n\t")
            ));
            content.push_str("\n\n");
        }
        content.push_str(
            "
  private static inner_listen<R>(
    event_name: string,
    callback: (payload: R) => void,
  ): () => void {
    console.debug(\"Listening to event '\" + event_name + \"'\");
    const unlisten = listen<R>(event_name, (event) => {
        console.debug(
            \"Received event for '\" + event_name + \"', payload: \",
            event.payload,
        );
        callback(event.payload);
    }).catch((err) => {
        console.error(\"Failed to listen to '\" + event_name + \"':\", err);
        return () => {
            //Do nothing
        };
    });

    return () => {
      console.debug(\"Stopping listening to event '\"+event_name+\"'\");
      unlisten.then((fn) => fn());
    };
  }\n",
        );
        content.push('}');
        content
    }

    /// An event emitted through an app handle: `emit(name, payload)`,
    /// `emit_to(target, name, payload)`, `emit_str(name, json)` or
    /// `emit_str_to(target, name, json)`. The payload must be `()` or a variable declared with its
    /// type, the only way to know it without type inference.
    pub fn from_expr_method_call(
        node: &ExprMethodCall,
        app_handle_vars: &HashSet<String>,
        vars: &HashMap<String, TypeRepr>,
        file: &Path,
    ) -> Option<Self> {
        let method = node.method.to_string();
        let (name_idx, payload_idx) = match method.as_str() {
            "emit" => (0, Some(1)),
            "emit_to" => (1, Some(2)),
            "emit_str" => (0, None),
            "emit_str_to" => (1, None),
            _ => return None,
        };
        if !app_handle_vars.contains(&node.receiver.to_token_stream().to_string()) {
            return None;
        }

        let line = line_of(node);
        let where_ = || format!("`{method}` at {}:{line}", file.display());
        let args = node.args.iter().collect::<Vec<_>>();
        let name = match args.get(name_idx) {
            Some(syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            })) => s.value(),
            _ => panic!("{}: the event name must be a string literal", where_()),
        };

        let ty = match payload_idx {
            None => TypeRepr::Simple("String".to_string()),
            Some(idx) => {
                let payload = args
                    .get(idx)
                    .unwrap_or_else(|| panic!("{}: missing payload", where_()))
                    .to_token_stream()
                    .to_string();
                if payload == "()" {
                    TypeRepr::Void
                } else {
                    vars.get(&payload).cloned().unwrap_or_else(|| {
                        panic!(
                            "{}: the payload of event '{name}' must be `()` or a variable \
                             declared with its type (`let {payload}: T = ...;`)",
                            where_()
                        )
                    })
                }
            }
        };

        Some(EventDefinition {
            name,
            ty,
            file: file.to_path_buf(),
            line,
            deps: Vec::new(),
        })
    }
}
