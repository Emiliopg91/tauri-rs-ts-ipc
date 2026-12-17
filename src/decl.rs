//! What the macros describe: types, commands and events. Built by the generated code.

use std::{collections::BTreeSet, path::Path};

use crate::registry::Registry;

/// Which way a type crosses the IPC boundary
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Only sent by the frontend: deserialized
    In,
    /// Only received by the frontend: serialized
    Out,
    Both,
}

impl Direction {
    pub fn from_uses(sent: bool, received: bool) -> Self {
        match (sent, received) {
            (true, false) => Direction::In,
            (false, true) => Direction::Out,
            _ => Direction::Both,
        }
    }
}

/// A value for each direction, when the serde attributes make them differ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByDir<T> {
    pub input: T,
    pub output: T,
    pub both: T,
}

impl<T: Copy> ByDir<T> {
    pub const fn new(input: T, output: T, both: T) -> Self {
        ByDir {
            input,
            output,
            both,
        }
    }

    pub fn get(&self, dir: Direction) -> T {
        match dir {
            Direction::In => self.input,
            Direction::Out => self.output,
            Direction::Both => self.both,
        }
    }
}

/// How a field appears in the JSON of a direction
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Required,
    Optional,
    Omitted,
}

/// Where a macro was called: `file!()` and the `CARGO_MANIFEST_DIR` of the crate
#[derive(Debug, Clone, Copy)]
pub struct Location {
    pub manifest_dir: &'static str,
    pub file: &'static str,
}

impl Location {
    /// `From src-tauri/src/x.rs`, relative to the project, the parent of the crate. No line, so
    /// the generated files don't change when code above the definition moves.
    pub fn describe(&self) -> String {
        let manifest = Path::new(self.manifest_dir);
        let project = manifest.parent().unwrap_or(manifest);
        let file = Path::new(self.file);
        // `file!()` is relative to the workspace, which may hold the crate
        let full = if file.is_absolute() {
            file.to_path_buf()
        } else {
            manifest
                .ancestors()
                .map(|dir| dir.join(file))
                .find(|path| path.exists())
                .unwrap_or_else(|| manifest.join(file))
        };
        let shown = full.strip_prefix(project).unwrap_or(&full);
        format!("From {}", shown.to_string_lossy().replace('\\', "/"))
    }
}

/// A named field of a struct or a struct variant
#[derive(Debug, Clone)]
pub struct Field {
    pub name: ByDir<&'static str>,
    pub presence: ByDir<Presence>,
    pub ty: String,
    /// What a `#[serde(flatten)]` field adds to the interface
    pub flatten: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Tagging {
    External,
    Internal {
        tag: &'static str,
    },
    Adjacent {
        tag: &'static str,
        content: &'static str,
    },
    Untagged,
}

#[derive(Debug, Clone)]
pub enum VariantData {
    Unit,
    Newtype(String),
    Tuple(Vec<String>),
    Struct(Vec<Field>),
}

#[derive(Debug, Clone)]
pub struct Variant {
    pub ident: &'static str,
    pub name: ByDir<&'static str>,
    pub present: ByDir<bool>,
    pub untagged: bool,
    pub data: VariantData,
}

#[derive(Debug, Clone)]
pub enum DeclKind {
    /// A unit struct, or a transparent one without fields
    Unit,
    /// A tuple struct, a newtype or a transparent struct
    Tuple(Vec<String>),
    Interface(Vec<Field>),
    Enum {
        tagging: Tagging,
        variants: Vec<Variant>,
    },
}

/// A type the models file declares
#[derive(Debug, Clone)]
pub struct TypeDecl {
    pub name: &'static str,
    pub location: Location,
    pub kind: DeclKind,
}

/// A parameter of a command that the frontend sends
#[derive(Debug, Clone)]
pub struct Param {
    /// Its name in the client method
    pub ts_name: &'static str,
    /// Its name in the arguments Tauri reads
    pub key: &'static str,
    pub ty: String,
}

#[derive(Debug, Clone)]
pub struct CommandDef {
    pub name: &'static str,
    pub location: Location,
    pub dont_log: bool,
    pub params: Vec<Param>,
    /// `None` when it returns nothing
    pub ret: Option<String>,
    /// The declared types its parameters and result use directly
    pub names: BTreeSet<&'static str>,
    /// Registers the types of its parameters, which the frontend sends, and of its result
    pub register: fn(&mut Registry),
}

#[derive(Debug, Clone)]
pub struct EventDef {
    pub name: &'static str,
    /// The enum declaring it
    pub source: &'static str,
    /// `void` for an event without payload
    pub payload: String,
    pub names: BTreeSet<&'static str>,
    pub register: fn(&mut Registry),
}
