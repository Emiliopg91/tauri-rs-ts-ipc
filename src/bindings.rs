use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use crate::{
    TsEvent,
    decl::{CommandDef, Direction, EventDef, TypeDecl},
    registry::Registry,
    render,
};

/// The commands and events of an app, from `ipc!`
#[derive(Debug, Clone)]
pub struct Bindings {
    manifest_dir: PathBuf,
    commands: Vec<CommandDef>,
    events: Vec<EventDef>,
}

/// The content of the generated files
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generated {
    pub models: String,
    pub client: String,
    pub listener: String,
}

impl Generated {
    /// Each file with its name
    pub fn files(&self) -> [(&'static str, &str); 3] {
        [
            ("models.ts", &self.models),
            ("client.ts", &self.client),
            ("listener.ts", &self.listener),
        ]
    }
}

impl Bindings {
    /// Bindings of the crate in `manifest_dir`, its `CARGO_MANIFEST_DIR`
    pub fn new(manifest_dir: impl Into<PathBuf>) -> Self {
        Bindings {
            manifest_dir: manifest_dir.into(),
            commands: Vec::new(),
            events: Vec::new(),
        }
    }

    pub fn command(&mut self, command: CommandDef) -> &mut Self {
        self.commands.push(command);
        self
    }

    pub fn event<E: TsEvent>(&mut self) -> &mut Self {
        self.events.push(E::ts_event());
        self
    }

    /// The project holding the crate, its parent folder
    pub fn project_dir(&self) -> &Path {
        self.manifest_dir.parent().unwrap_or(&self.manifest_dir)
    }

    /// Where `export` writes the files: `<project>/src/utils/backend`
    pub fn default_dir(&self) -> PathBuf {
        self.project_dir().join("src").join("utils").join("backend")
    }

    /// The generated files.
    ///
    /// # Panics
    /// If two different types with the same name reach the frontend, or an event is declared
    /// twice with different payloads.
    pub fn render(&self) -> Generated {
        self.render_counting().0
    }

    /// The generated files and the number of types declared
    fn render_counting(&self) -> (Generated, usize) {
        let mut commands = self.commands.clone();
        commands.sort_by_key(|c| c.name);
        let events = self.sorted_events();

        let mut registry = Registry::default();
        for command in &commands {
            (command.register)(&mut registry);
        }
        for event in &events {
            (event.register)(&mut registry);
        }
        let mut types = registry
            .into_entries()
            .into_iter()
            .map(|e| (e.decl, Direction::from_uses(e.sent, e.received)))
            .collect::<Vec<_>>();
        types.sort_by_cached_key(|(decl, _)| (decl.name, decl.location.describe()));
        check_unique_names(&types);

        let names_of = |names: &mut dyn Iterator<Item = &BTreeSet<&'static str>>| {
            names
                .flatten()
                .copied()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
        };
        let client_names = names_of(&mut commands.iter().map(|c| &c.names));
        let listener_names = names_of(&mut events.iter().map(|e| &e.names));

        let generated = Generated {
            models: render::models_file(&types),
            client: render::client_file(&commands, &client_names),
            listener: render::listener_file(&events, &listener_names),
        };
        (generated, types.len())
    }

    /// The events sorted by name, an event declared several times kept once
    fn sorted_events(&self) -> Vec<EventDef> {
        let mut events = self.events.clone();
        events.sort_by_key(|e| e.name);
        events.dedup_by(|dup, kept| {
            if dup.name != kept.name {
                return false;
            }
            if dup.payload != kept.payload {
                panic!(
                    "Event '{}' is declared with different payloads: '{}' in {} and '{}' in {}",
                    kept.name, kept.payload, kept.source, dup.payload, dup.source
                );
            }
            true
        });
        events
    }

    /// Writes the files into [`Bindings::default_dir`]
    pub fn export(&self) {
        self.export_to(&self.default_dir());
    }

    /// Writes the files into `dir`, each only when its content changes, so an unchanged file
    /// keeps its timestamp.
    ///
    /// # Panics
    /// As [`Bindings::render`], or if a file can't be written.
    pub fn export_to(&self, dir: &Path) {
        println!("------------- Rust <-> Typescript Generator -------------");
        let t0 = Instant::now();
        let (generated, types) = self.render_counting();
        println!(
            "  Found {} commands, {} events and {types} types",
            self.commands.len(),
            self.sorted_events().len(),
        );

        fs::create_dir_all(dir)
            .unwrap_or_else(|e| panic!("Failed to create '{}': {e}", dir.display()));
        for (file, content) in generated.files() {
            let path = dir.join(file);
            let shown = path
                .strip_prefix(self.project_dir())
                .unwrap_or(&path)
                .display();
            if write_if_changed(&path, content) {
                println!("  Generated '{shown}'");
            } else {
                println!("  '{shown}' is up to date");
            }
        }
        println!("  Finished after {:.3} seconds", t0.elapsed().as_secs_f64());
        println!("---------------------------------------------------------");
    }
}

fn check_unique_names(types: &[(TypeDecl, Direction)]) {
    if let Some(pair) = types.windows(2).find(|w| w[0].0.name == w[1].0.name) {
        panic!(
            "Two types named '{}' reach the frontend, from '{}' and '{}': rename one of them",
            pair[0].0.name,
            pair[0].0.location.describe(),
            pair[1].0.location.describe()
        );
    }
}

/// Writes `content` unless the file already holds it. Returns whether it was written.
fn write_if_changed(file: &Path, content: &str) -> bool {
    if fs::read_to_string(file).is_ok_and(|current| current == content) {
        return false;
    }
    fs::write(file, content)
        .unwrap_or_else(|e| panic!("Failed to write '{}': {e}", file.display()));
    true
}
