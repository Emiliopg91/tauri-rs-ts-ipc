pub mod commands;
pub mod commons;
pub mod enums;
pub mod events;
pub mod serde_attrs;
pub mod structs;

use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use syn::visit::Visit;

use crate::{
    commands::CommandDefinition,
    commons::{RsTsVisitor, TsItem, TypeRepr, models_content, qualify, standard_type_assoc},
    events::EventDefinition,
    serde_attrs::Direction,
};

/// Generates the bindings of the crate being built into `<project>/src/utils/backend`
pub fn build() {
    let src_tauri_path =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is not set"));
    let project_dir = src_tauri_path
        .parent()
        .expect("the crate must live in a subfolder of the project");
    let backend_dir = project_dir.join("src").join("utils").join("backend");

    inner_build(
        project_dir,
        &backend_dir,
        &src_tauri_path.join("src"),
        &backend_dir.join("models.ts"),
        &backend_dir.join("client.ts"),
        &backend_dir.join("listener.ts"),
    );
}

/// Generates the models, client and listener files from the Rust sources under `src_tauri_path`.
/// A file is only written when its content changes.
///
/// # Panics
/// On a source file that can't be read or parsed, an event whose payload type can't be known,
/// two different types with the same name used by the frontend, or an output that can't be written.
pub fn inner_build(
    project_dir: &Path,
    backend_dir: &Path,
    src_tauri_path: &Path,
    models_path: &Path,
    client_path: &Path,
    listener_path: &Path,
) {
    println!("------------- Rust <-> Typescript Generator -------------");
    let t0 = Instant::now();
    println!("  Gathering source codes files...");
    let mut files = Vec::new();
    find_rs_files(src_tauri_path, &mut files);
    println!("    Found {} files", files.len());

    let Generated {
        commands,
        events,
        items,
        client_names,
        listener_names,
    } = inspect_code(src_tauri_path, &files);

    fs::create_dir_all(backend_dir)
        .unwrap_or_else(|e| panic!("Failed to create '{}': {e}", backend_dir.display()));
    let outputs = [
        ("models", models_path, models_content(&items)),
        (
            "client",
            client_path,
            CommandDefinition::file_content(&commands, &client_names),
        ),
        (
            "listener",
            listener_path,
            EventDefinition::file_content(&events, &listener_names),
        ),
    ];
    for (kind, path, content) in outputs {
        let shown = path.strip_prefix(project_dir).unwrap_or(path).display();
        if commons::write_if_changed(path, &content) {
            println!("  Generated {kind} file in '{shown}'");
        } else {
            println!("  The {kind} file in '{shown}' is up to date");
        }
    }

    println!("  Finished after {:.3} seconds", t0.elapsed().as_secs_f64());
    println!("---------------------------------------------------------");
}

/// Every `.rs` file under `path`, parsed, in a stable order
fn find_rs_files(path: &Path, out: &mut Vec<(PathBuf, syn::File)>) {
    let mut entries = fs::read_dir(path)
        .unwrap_or_else(|e| panic!("Failed to read the folder '{}': {e}", path.display()))
        .map(|entry| {
            entry
                .map(|e| e.path())
                .unwrap_or_else(|e| panic!("Failed to read the folder '{}': {e}", path.display()))
        })
        .collect::<Vec<_>>();
    entries.sort();

    for entry in entries {
        if entry.is_dir() {
            find_rs_files(&entry, out);
        } else if entry.extension().is_some_and(|ext| ext == "rs") {
            let content = fs::read_to_string(&entry)
                .unwrap_or_else(|e| panic!("Failed to read '{}': {e}", entry.display()));
            let syn_file = syn::parse_file(&content).unwrap_or_else(|e| {
                let start = e.span().start();
                panic!(
                    "Failed to parse '{}:{}:{}': {e}",
                    entry.display(),
                    start.line,
                    start.column + 1
                )
            });
            out.push((entry, syn_file));
        }
    }
}

struct Generated {
    commands: Vec<CommandDefinition>,
    events: Vec<EventDefinition>,
    /// Types the frontend uses, sorted by name, with the way they cross the IPC boundary
    items: Vec<(TsItem, Direction)>,
    /// Names of the types the client and the listener import from the models
    client_names: Vec<String>,
    listener_names: Vec<String>,
}

/// Full paths of the non primitive types in `types`, as seen from a file
fn deps<'a>(types: impl IntoIterator<Item = &'a TypeRepr>, visitor: &RsTsVisitor) -> Vec<String> {
    let mut deps = types
        .into_iter()
        .flat_map(TypeRepr::inner_leaf_types)
        .filter(|leaf| standard_type_assoc(leaf).is_none())
        .map(|leaf| qualify(&visitor.imports, &visitor.module, &leaf))
        .collect::<Vec<_>>();
    deps.sort();
    deps.dedup();
    deps
}

/// Index of the type a full path refers to: the one declared there or else, for a path in the
/// crate (a re-export, a glob import), the only type with that name
fn resolve_type(
    path: &str,
    items: &[TsItem],
    by_full_name: &HashMap<String, usize>,
) -> Option<usize> {
    if let Some(&idx) = by_full_name.get(path) {
        return Some(idx);
    }
    if !path.starts_with("crate::") {
        return None;
    }
    let name = path.rsplit("::").next()?;
    let mut candidates = items.iter().enumerate().filter(|(_, i)| i.name() == name);
    match (candidates.next(), candidates.next()) {
        (Some((idx, _)), None) => Some(idx),
        _ => None,
    }
}

/// The commands listed in `generate_handler!`: by their full path or else, for a path that
/// doesn't name a command (a re-export), by their name when only one command has it
fn registered_commands(
    commands: Vec<CommandDefinition>,
    handlers: &[String],
) -> Vec<CommandDefinition> {
    let mut registered = vec![false; commands.len()];
    for handler in handlers {
        let exact = commands
            .iter()
            .enumerate()
            .filter(|(_, c)| c.full_name() == *handler)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let matches = if exact.is_empty() {
            let name = handler.rsplit("::").next().unwrap_or(handler);
            commands
                .iter()
                .enumerate()
                .filter(|(_, c)| c.name == name)
                .map(|(i, _)| i)
                .collect()
        } else {
            exact
        };
        match matches.as_slice() {
            [idx] => registered[*idx] = true,
            [] => eprintln!(
                "    WARNING: `{handler}` is registered in `generate_handler!`, but no command was found for it"
            ),
            _ => eprintln!(
                "    WARNING: `{handler}` is registered in `generate_handler!`, but several commands match it, left out"
            ),
        }
    }

    commands
        .into_iter()
        .zip(registered)
        .filter_map(|(cmd, registered)| {
            if !registered {
                println!(
                    "    `{}` ({}) isn't registered in `generate_handler!`, left out",
                    cmd.name, cmd.location
                );
            }
            registered.then_some(cmd)
        })
        .collect()
}

fn inspect_code(src_tauri_path: &Path, files: &[(PathBuf, syn::File)]) -> Generated {
    let mut commands = Vec::new();
    let mut events = Vec::new();
    let mut items = Vec::new();
    let mut handlers = Vec::new();
    let mut registers_handlers = false;

    println!("  Inspecting source code...");
    for (path, syn_file) in files {
        let mut visitor = RsTsVisitor::new(path, src_tauri_path);
        visitor.visit_file(syn_file);

        for mut cmd in std::mem::take(&mut visitor.commands) {
            cmd.deps = deps(cmd.types(), &visitor);
            cmd.param_deps = deps(cmd.params.iter().map(|(_, ty)| ty), &visitor);
            cmd.ret_deps = deps(&cmd.ret_type, &visitor);
            cmd.params
                .iter_mut()
                .map(|(_, ty)| ty)
                .chain(&mut cmd.ret_type)
                .for_each(|ty| ty.unalias(&visitor.imports));
            commands.push(cmd);
        }
        for mut event in std::mem::take(&mut visitor.events) {
            event.deps = deps([&event.ty], &visitor);
            event.ty.unalias(&visitor.imports);
            events.push(event);
        }
        for mut struct_d in std::mem::take(&mut visitor.structs) {
            struct_d.deps = deps(struct_d.types(), &visitor);
            struct_d.unalias(&visitor.imports);
            items.push(TsItem::Struct(struct_d));
        }
        for mut enum_d in std::mem::take(&mut visitor.enums) {
            enum_d.deps = deps(enum_d.types(), &visitor);
            enum_d.unalias(&visitor.imports);
            items.push(TsItem::Enum(enum_d));
        }
        handlers.extend(visitor.handlers.iter().map(|p| visitor.resolve_path(p)));
        registers_handlers |= visitor.registers_handlers;
    }

    // Without `generate_handler!` in the sources, every command is kept
    if registers_handlers {
        commands = registered_commands(commands, &handlers);
    }

    let by_full_name = items
        .iter()
        .enumerate()
        .map(|(idx, item)| (item.full_name(), idx))
        .collect::<HashMap<_, _>>();
    let resolve_all = |paths: &[String]| -> Vec<usize> {
        paths
            .iter()
            .filter_map(|p| resolve_type(p, &items, &by_full_name))
            .collect()
    };

    let client_used = commands
        .iter()
        .flat_map(|c| resolve_all(&c.deps))
        .collect::<BTreeSet<_>>();
    let listener_used = events
        .iter()
        .flat_map(|e| resolve_all(&e.deps))
        .collect::<BTreeSet<_>>();
    let names_of = |used: &BTreeSet<usize>| {
        let mut names = used
            .iter()
            .map(|&i| items[i].name().to_string())
            .collect::<Vec<_>>();
        names.sort();
        names.dedup();
        names
    };
    let client_names = names_of(&client_used);
    let listener_names = names_of(&listener_used);

    // Transitive closure, for each way: the types used by the types the frontend sends (command
    // parameters) and those it receives (command results and events)
    let closure = |seeds: BTreeSet<usize>| {
        let mut used = seeds;
        let mut pending = used.iter().copied().collect::<Vec<_>>();
        while let Some(idx) = pending.pop() {
            for dep in resolve_all(items[idx].deps()) {
                if used.insert(dep) {
                    pending.push(dep);
                }
            }
        }
        used
    };
    let sent = closure(
        commands
            .iter()
            .flat_map(|c| resolve_all(&c.param_deps))
            .collect(),
    );
    let received = closure(
        commands
            .iter()
            .flat_map(|c| resolve_all(&c.ret_deps))
            .chain(listener_used.iter().copied())
            .collect(),
    );
    let used = sent.union(&received).copied().collect::<BTreeSet<_>>();

    for msg in commands
        .iter()
        .flat_map(|c| &c.unsupported)
        .chain(used.iter().flat_map(|&i| items[i].unsupported()))
    {
        eprintln!("    WARNING: {msg}, left out");
    }

    let mut used_items = used
        .into_iter()
        .map(|i| {
            let dir = Direction::from_uses(sent.contains(&i), received.contains(&i));
            (items[i].clone(), dir)
        })
        .collect::<Vec<_>>();
    used_items
        .sort_by(|(a, _), (b, _)| a.name().cmp(b.name()).then(a.location().cmp(b.location())));
    if let Some(pair) = used_items
        .windows(2)
        .find(|w| w[0].0.name() == w[1].0.name())
    {
        panic!(
            "Two types named '{}' reach the frontend, from '{}' and '{}': rename one of them",
            pair[0].0.name(),
            pair[0].0.location(),
            pair[1].0.location()
        );
    }

    commands.sort_by(|a, b| a.name.cmp(&b.name));
    events.sort_by(|a, b| a.name.cmp(&b.name));
    // An event emitted from several places must yield a single listener, with a single payload type
    events.dedup_by(|dup, kept| {
        if dup.name != kept.name {
            return false;
        }
        if dup.ty.to_typescript() != kept.ty.to_typescript() {
            panic!(
                "Event '{}' is emitted with different payloads: '{}' at {}:{} and '{}' at {}:{}",
                kept.name,
                kept.ty.to_typescript(),
                kept.file.display(),
                kept.line,
                dup.ty.to_typescript(),
                dup.file.display(),
                dup.line
            );
        }
        true
    });

    println!("    Found:");
    println!(
        "      {} commands, {} events and {} types",
        commands.len(),
        events.len(),
        used_items.len(),
    );

    Generated {
        commands,
        events,
        items: used_items,
        client_names,
        listener_names,
    }
}
