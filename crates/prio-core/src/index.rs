//! In-memory index of all records. Pure: no storage access.

use crate::model::*;
use crate::record::Record;
use chrono_tz::Tz;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub struct Index {
    pub tasks: HashMap<TaskId, TaskRecord>,
    pub lists: HashMap<Uuid, ListRecord>,
    pub meta: MetaRecord,
    pub tz: Tz,
}

impl Index {
    pub fn from_records(records: impl IntoIterator<Item = (Uuid, Record)>, tz: Tz) -> Index {
        let mut tasks = HashMap::new();
        let mut lists = HashMap::new();
        let mut meta = None;
        for (uuid, rec) in records {
            match rec {
                Record::Task(t) => {
                    tasks.insert(t.id, t);
                }
                Record::List(l) => {
                    lists.insert(uuid, l);
                }
                // The meta record is unique (`META_UUID`), so which one wins
                // does not matter.
                Record::Meta(m) => meta = Some(m),
                Record::Ignored => {}
            }
        }
        Index {
            tasks,
            lists,
            meta: meta.unwrap_or_default(),
            tz,
        }
    }

    pub fn task(&self, id: TaskId) -> Option<&TaskRecord> {
        self.tasks.get(&id)
    }
}
