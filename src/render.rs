//! The TypeScript of the models, client and listener files

use crate::decl::{
    CommandDef, DeclKind, Direction, EventDef, Field, Presence, Tagging, TypeDecl, Variant,
    VariantData,
};

/// A property name as TypeScript accepts it: quoted unless it's an identifier
fn ts_key(name: &str) -> String {
    let mut chars = name.chars();
    let is_ident = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if is_ident {
        name.to_string()
    } else {
        format!("\"{}\"", escape(name))
    }
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn object(props: &[String]) -> String {
    if props.is_empty() {
        "Record<string, never>".to_string()
    } else {
        format!("{{ {} }}", props.join("; "))
    }
}

fn tuple(types: &[String]) -> String {
    format!("[{}]", types.join(", "))
}

/// The TypeScript properties of the fields that aren't flattened, sorted by name
fn properties(fields: &[Field], dir: Direction) -> Vec<String> {
    let mut props = fields
        .iter()
        .filter(|f| f.flatten.is_none())
        .filter_map(|f| {
            let name = f.name.get(dir);
            let optional = match f.presence.get(dir) {
                Presence::Omitted => return None,
                Presence::Optional => "?",
                Presence::Required => "",
            };
            Some((name, format!("{}{optional}: {}", ts_key(name), f.ty)))
        })
        .collect::<Vec<_>>();
    props.sort();
    props.into_iter().map(|(_, prop)| prop).collect()
}

impl TypeDecl {
    /// Its declaration, as the JSON of the way it crosses the IPC boundary
    pub fn to_typescript(&self, dir: Direction) -> String {
        let location = self.location.describe();
        let alias = |ts: String| format!("// {location}\nexport type {} = {ts};", self.name);
        match &self.kind {
            DeclKind::Unit => alias("null".to_string()),
            DeclKind::Tuple(types) if types.len() == 1 => alias(types[0].clone()),
            DeclKind::Tuple(types) => alias(tuple(types)),
            DeclKind::Interface(fields) => {
                let extends = fields
                    .iter()
                    .filter_map(|f| f.flatten.clone())
                    .collect::<Vec<_>>();
                let extends = if extends.is_empty() {
                    String::new()
                } else {
                    format!(" extends {}", extends.join(", "))
                };
                let mut code = format!(
                    "// {location}\nexport interface {}{extends} {{\n",
                    self.name
                );
                for prop in properties(fields, dir) {
                    code.push_str(&format!("  {prop};\n"));
                }
                code.push('}');
                code
            }
            DeclKind::Enum { tagging, variants } => {
                format!(
                    "// {location}\n{}",
                    self.enum_typescript(tagging, variants, dir)
                )
            }
        }
    }

    fn enum_typescript(&self, tagging: &Tagging, variants: &[Variant], dir: Direction) -> String {
        let variants = variants
            .iter()
            .filter(|v| v.present.get(dir))
            .collect::<Vec<_>>();

        let plain = matches!(tagging, Tagging::External)
            && variants
                .iter()
                .all(|v| matches!(v.data, VariantData::Unit) && !v.untagged);
        if plain {
            let mut code = format!("export enum {} {{\n", self.name);
            for variant in &variants {
                code.push_str(&format!(
                    "\t{} = \"{}\",\n",
                    variant.ident,
                    escape(variant.name.get(dir))
                ));
            }
            code.push('}');
            return code;
        }

        let mut code = format!("export type {} =", self.name);
        if variants.is_empty() {
            code.push_str(" never");
        }
        for variant in variants {
            code.push_str(&format!(
                "\n  | {}",
                variant_typescript(tagging, variant, dir)
            ));
        }
        code.push(';');
        code
    }
}

fn variant_typescript(tagging: &Tagging, variant: &Variant, dir: Direction) -> String {
    let name = variant.name.get(dir);
    let payload = match &variant.data {
        VariantData::Unit => None,
        VariantData::Newtype(ty) => Some(ty.clone()),
        VariantData::Tuple(types) => Some(tuple(types)),
        VariantData::Struct(fields) => Some(object(&properties(fields, dir))),
    };
    let tag_value = format!("\"{}\"", escape(name));

    if variant.untagged {
        return payload.unwrap_or_else(|| "null".to_string());
    }
    match tagging {
        Tagging::Untagged => payload.unwrap_or_else(|| "null".to_string()),
        Tagging::Adjacent { tag, content } => {
            let mut props = vec![format!("{}: {tag_value}", ts_key(tag))];
            if let Some(payload) = payload {
                props.push(format!("{}: {payload}", ts_key(content)));
            }
            object(&props)
        }
        // The tag goes with the fields of the payload
        Tagging::Internal { tag } => {
            let tag_prop = format!("{}: {tag_value}", ts_key(tag));
            match &variant.data {
                VariantData::Struct(fields) => {
                    let mut props = vec![tag_prop];
                    props.extend(properties(fields, dir));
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
        Tagging::External => match payload {
            None => tag_value,
            Some(payload) => format!("{{ {}: {payload} }}", ts_key(name)),
        },
    }
}

/// The models file: each type as the JSON of the way it crosses the IPC boundary
pub fn models_file(types: &[(TypeDecl, Direction)]) -> String {
    let mut content = String::new();
    content.push_str("//Auto generated file, do not edit manually\n\n");
    for (decl, dir) in types {
        content.push_str(&decl.to_typescript(*dir));
        content.push_str("\n\n");
    }
    content
}

/// `snake_case` to `camelCase`, or `PascalCase` if `upper`
fn camel_case(name: &str, mut upper: bool) -> String {
    let mut res = String::new();
    for c in name.chars() {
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

impl CommandDef {
    fn to_typescript(&self) -> String {
        let ret = self.ret.as_deref().unwrap_or("void");
        let pars = self
            .params
            .iter()
            .map(|p| format!("{}: {}", p.ts_name, p.ty))
            .collect::<Vec<_>>()
            .join(", ");
        let payload = if self.params.is_empty() {
            String::new()
        } else {
            let names = self
                .params
                .iter()
                .map(|p| {
                    if p.key == p.ts_name {
                        p.ts_name.to_string()
                    } else {
                        format!("{}: {}", ts_key(p.key), p.ts_name)
                    }
                })
                .collect::<Vec<_>>();
            format!(", {{ {} }}", names.join(", "))
        };

        let mut res = String::new();
        res.push_str(&format!("// {}\n", self.location.describe()));
        res.push_str(&format!(
            "public static {}({pars}): Promise<{ret}> {{\n",
            camel_case(self.name, false),
        ));
        res.push_str(&format!(
            "  return BackendClient.inner_invoke(\"{}\"{payload}); \n",
            self.name
        ));
        res.push_str("}\n");
        res
    }
}

pub fn client_file(commands: &[CommandDef], model_names: &[&str]) -> String {
    let mut content = String::new();
    content.push_str(
        "//Auto generated file, do not edit manually

import { invoke, InvokeArgs } from \"@tauri-apps/api/core\";\n\n",
    );
    content.push_str(&format!(
        "import {{ {} }} from \"./models\";\n\n",
        model_names.join(", ")
    ));
    content.push_str("export class BackendClient {\n\n");

    let dont_log = commands
        .iter()
        .filter(|cmd| cmd.dont_log)
        .map(|cmd| format!("\"{}\"", cmd.name))
        .collect::<Vec<String>>()
        .join(", ");
    content.push_str(&format!(
        "    private static DONT_LOG_COMMANDS: string[] = [{dont_log}];\n\n"
    ));

    for cmd in commands {
        content.push_str(&format!("\t{}", cmd.to_typescript().replace('\n', "\n\t")));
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

impl EventDef {
    fn to_typescript(&self) -> String {
        let name = camel_case(self.name, true);
        let mut res = String::new();
        if self.payload == "void" {
            res.push_str(&format!(
                "public static on{name}(callback: () => void): () => void {{\n"
            ));
            res.push_str(&format!(
                "  return BackendListener.inner_listen<undefined>(\"{}\", callback);\n",
                self.name
            ));
        } else {
            res.push_str(&format!(
                "public static on{name}(callback: (payload: {}) => void): () => void {{\n",
                self.payload
            ));
            res.push_str(&format!(
                "  return BackendListener.inner_listen<{}>(\"{}\", callback);\n",
                self.payload, self.name
            ));
        }
        res.push('}');
        res
    }
}

pub fn listener_file(events: &[EventDef], model_names: &[&str]) -> String {
    let mut content = String::new();
    content.push_str(
        "//Auto generated file, do not edit manually

import { listen } from \"@tauri-apps/api/event\";\n\n",
    );
    content.push_str(&format!(
        "import {{ {} }} from \"./models\";\n\n",
        model_names.join(", ")
    ));

    content.push_str("export class BackendListener {\n");
    for event in events {
        content.push_str(&format!(
            "\t{}",
            event.to_typescript().replace('\n', "\n\t")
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
