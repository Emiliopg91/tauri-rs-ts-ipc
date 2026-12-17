use std::collections::HashMap;

use crate::decl::{Direction, TypeDecl};

/// The declared types the frontend uses, and whether it sends or receives each
#[derive(Debug, Default)]
pub struct Registry {
    entries: Vec<Entry>,
    /// Index in `entries` by the full path of the type
    by_id: HashMap<&'static str, usize>,
}

#[derive(Debug)]
pub(crate) struct Entry {
    pub decl: TypeDecl,
    pub sent: bool,
    pub received: bool,
}

impl Registry {
    /// Marks the type `id` used in a direction, declaring it on its first use. Returns whether it
    /// wasn't yet, so the types it uses must be registered too: each type is visited once a way,
    /// which ends the recursion of a type that contains itself.
    pub fn visit(
        &mut self,
        id: &'static str,
        dir: Direction,
        declare: impl FnOnce() -> TypeDecl,
    ) -> bool {
        let idx = *self.by_id.entry(id).or_insert_with(|| {
            self.entries.push(Entry {
                decl: declare(),
                sent: false,
                received: false,
            });
            self.entries.len() - 1
        });
        let entry = &mut self.entries[idx];
        let (sent, received) = (entry.sent, entry.received);
        match dir {
            Direction::In => entry.sent = true,
            Direction::Out => entry.received = true,
            Direction::Both => {
                entry.sent = true;
                entry.received = true;
            }
        }
        (entry.sent, entry.received) != (sent, received)
    }

    pub(crate) fn into_entries(self) -> Vec<Entry> {
        self.entries
    }
}
