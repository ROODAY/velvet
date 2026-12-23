//! List commands (spec §7.1).

use super::Store;
use crate::error::{Result, VelvetError};
use crate::keys::{END, META_UUID, PROJECT, STATUS, encode_ts};
use crate::model::*;
use crate::order::key_between;
use crate::record::{write_list_fields, write_meta_fields, write_task_fields};
use crate::views;
use taskchampion::storage::Storage;
use taskchampion::{Operations, TaskData};
use uuid::Uuid;

const MAX_NAME_CHARS: usize = 200;

/// Case-insensitive identity of a list name.
pub(super) fn norm(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Trims and validates a list name; returns the name to store.
fn validate_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(VelvetError::InvalidInput("list name is empty".into()));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(VelvetError::InvalidInput(format!(
            "list name is longer than {MAX_NAME_CHARS} characters"
        )));
    }
    Ok(name.to_string())
}

/// The record that backs the named list, if any (lowest uuid wins, as in `views`).
fn find_record<'a>(index: &'a crate::index::Index, name: &str) -> Option<&'a ListRecord> {
    let n = norm(name);
    index
        .lists
        .values()
        .filter(|l| !l.deleted && norm(&l.name) == n)
        .min_by_key(|l| l.uuid)
}

/// Gives every `None` order a key that keeps the sequence sorted, and, when
/// `insert_at` is set, also returns a key for a new entry at that position.
pub(super) fn assign_orders(
    current: &[Option<String>],
    insert_at: Option<usize>,
) -> (Vec<String>, Option<String>) {
    let mut keys: Vec<String> = Vec::with_capacity(current.len());
    for (i, cur) in current.iter().enumerate() {
        let key = match cur {
            Some(k) => k.clone(),
            None => {
                let next = current[i + 1..].iter().flatten().next();
                key_between(keys.last().map(String::as_str), next.map(String::as_str))
            }
        };
        keys.push(key);
    }
    let inserted = insert_at.map(|at| {
        let before = at.checked_sub(1).map(|i| keys[i].as_str());
        let after = keys.get(at).map(String::as_str);
        key_between(before, after)
    });
    (keys, inserted)
}

impl<S: Storage> Store<S> {
    /// The list summary `list` refers to (names match case-insensitively).
    pub(super) fn resolve_list(&self, list: &ListKey) -> Result<ListSummary> {
        // Same identity rule as `views::list_view`: a name equal to the
        // current My Tasks name is My Tasks.
        let mt = views::my_tasks_norm(&self.index);
        let want = views::norm_with(&mt, list);
        let found = views::lists(&self.index, self.today(), chrono::Utc::now())
            .into_iter()
            .find(|l| views::norm_with(&mt, &l.key) == want);
        found.ok_or_else(|| VelvetError::NotFound(format!("list {list:?}")))
    }

    /// Errors if another list already uses `name` (`except` is the list being renamed).
    fn check_name_free(&self, name: &str, except: Option<&ListKey>) -> Result<()> {
        let taken = views::lists(&self.index, self.today(), chrono::Utc::now())
            .iter()
            .any(|l| Some(&l.key) != except && norm(&l.name) == norm(name));
        if taken {
            Err(VelvetError::DuplicateListName(name.to_string()))
        } else {
            Ok(())
        }
    }

    /// Edits the record behind the named list, creating one if the list only
    /// exists as a task project.
    async fn update_named_list(
        &mut self,
        ops: &mut Operations,
        name: &str,
        edit: impl FnOnce(&mut ListRecord),
    ) -> Result<()> {
        if let Some(prev) = find_record(&self.index, name).cloned() {
            let mut data = self.load_data(prev.uuid).await?.ok_or_else(|| {
                VelvetError::Corrupt(format!("list record {} vanished", prev.uuid))
            })?;
            let mut rec = prev.clone();
            edit(&mut rec);
            write_list_fields(&mut data, &rec, Some(&prev), ops);
        } else {
            let uuid = Uuid::new_v4();
            let mut data = TaskData::create(uuid, ops);
            let mut rec = ListRecord {
                uuid,
                name: name.to_string(),
                order: None,
                sort: SortMode::MyOrder,
                deleted: false,
            };
            edit(&mut rec);
            write_list_fields(&mut data, &rec, None, ops);
        }
        Ok(())
    }

    /// Taskwarrior's legacy recurring templates (`status=recurring`) of the
    /// list `name`: the index ignores them, so they come from the raw records.
    /// Velvet never touches them except to follow a list rename or delete, as
    /// Taskwarrior's `modify` and `delete` on a project do.
    async fn recurring_templates(&mut self, name: &str) -> Result<Vec<(Uuid, TaskData)>> {
        let want = norm(name);
        let mut found: Vec<(Uuid, TaskData)> = self
            .all_data()
            .await?
            .into_iter()
            .filter(|(_, d)| {
                d.get(STATUS) == Some("recurring")
                    && d.get(PROJECT).is_some_and(|p| norm(p) == want)
            })
            .collect();
        found.sort_by_key(|(uuid, _)| *uuid);
        Ok(found)
    }

    /// Edits the meta record (My Tasks' name, order and sort, and Starred's sort).
    pub(crate) async fn update_meta(
        &mut self,
        ops: &mut Operations,
        edit: impl FnOnce(&mut MetaRecord),
    ) -> Result<()> {
        let prev = self.index.meta.clone();
        let mut meta = prev.clone();
        edit(&mut meta);
        match self.load_data(META_UUID).await? {
            Some(mut data) => write_meta_fields(&mut data, &meta, Some(&prev), ops),
            None => {
                let mut data = TaskData::create(META_UUID, ops);
                write_meta_fields(&mut data, &meta, None, ops);
            }
        }
        Ok(())
    }

    /// Sets the display order key of one list.
    async fn set_order(
        &mut self,
        ops: &mut Operations,
        list: &ListSummary,
        order: String,
    ) -> Result<()> {
        match &list.key {
            ListKey::MyTasks => {
                self.update_meta(ops, |m| m.my_tasks_order = Some(order))
                    .await
            }
            ListKey::Named(n) => {
                self.update_named_list(ops, n, |r| r.order = Some(order))
                    .await
            }
        }
    }

    fn current_order(&self, list: &ListSummary) -> Option<String> {
        match &list.key {
            ListKey::MyTasks => self.index.meta.my_tasks_order.clone(),
            ListKey::Named(n) => find_record(&self.index, n).and_then(|r| r.order.clone()),
        }
    }

    /// Writes order keys for every unordered list in `others` (in the given
    /// order), and returns the final keys, plus one for position `insert_at`.
    async fn assign_list_orders(
        &mut self,
        ops: &mut Operations,
        others: &[ListSummary],
        insert_at: usize,
    ) -> Result<String> {
        let current: Vec<Option<String>> = others.iter().map(|l| self.current_order(l)).collect();
        let (keys, inserted) = assign_orders(&current, Some(insert_at));
        for ((list, cur), key) in others.iter().zip(&current).zip(keys) {
            if cur.is_none() {
                self.set_order(ops, list, key).await?;
            }
        }
        Ok(inserted.expect("insert_at was given"))
    }

    pub async fn create_list(&mut self, name: &str) -> Result<ListKey> {
        let name = validate_name(name)?;
        self.check_name_free(&name, None)?;
        let mut ops = self.begin();
        let others = views::lists(&self.index, self.today(), chrono::Utc::now());
        let order = self
            .assign_list_orders(&mut ops, &others, others.len())
            .await?;
        let uuid = Uuid::new_v4();
        let mut data = TaskData::create(uuid, &mut ops);
        let rec = ListRecord {
            uuid,
            name: name.clone(),
            order: Some(order),
            sort: SortMode::MyOrder,
            deleted: false,
        };
        write_list_fields(&mut data, &rec, None, &mut ops);
        self.commit(ops).await?;
        Ok(ListKey::Named(name))
    }

    pub async fn rename_list(&mut self, list: &ListKey, name: &str) -> Result<ListKey> {
        let name = validate_name(name)?;
        let current = self.resolve_list(list)?;
        self.check_name_free(&name, Some(&current.key))?;
        let mut ops = self.begin();
        let ListKey::Named(old) = &current.key else {
            self.update_meta(&mut ops, |m| m.my_tasks_name = Some(name.clone()))
                .await?;
            self.commit(ops).await?;
            return Ok(ListKey::MyTasks);
        };
        self.update_named_list(&mut ops, old, |r| r.name = name.clone())
            .await?;
        let old_norm = norm(old);
        let affected: Vec<TaskRecord> = self
            .index
            .tasks
            .values()
            .filter(|t| {
                t.status != TaskStatus::Deleted
                    && matches!(&t.list, ListKey::Named(n) if norm(n) == old_norm)
            })
            .cloned()
            .collect();
        for prev in affected {
            let mut data = self
                .load_data(prev.id.0)
                .await?
                .ok_or_else(|| VelvetError::Corrupt(format!("task {} vanished", prev.id)))?;
            let mut rec = prev.clone();
            rec.list = ListKey::Named(name.clone());
            write_task_fields(&mut data, &rec, Some(&prev), self.tz, &mut ops);
        }
        for (_, mut data) in self.recurring_templates(old).await? {
            data.update(PROJECT, Some(name.clone()), &mut ops);
        }
        self.commit(ops).await?;
        Ok(ListKey::Named(name))
    }

    pub async fn delete_list(&mut self, list: &ListKey) -> Result<()> {
        let current = self.resolve_list(list)?;
        let ListKey::Named(name) = &current.key else {
            return Err(VelvetError::InvalidInput(
                "My Tasks cannot be deleted".into(),
            ));
        };
        let mut ops = self.begin();
        if find_record(&self.index, name).is_some() {
            self.update_named_list(&mut ops, name, |r| r.deleted = true)
                .await?;
        }
        let now_dt = chrono::Utc::now();
        let n = norm(name);
        let affected: Vec<TaskRecord> = self
            .index
            .tasks
            .values()
            .filter(|t| {
                t.status != TaskStatus::Deleted
                    && matches!(&t.list, ListKey::Named(k) if norm(k) == n)
            })
            .cloned()
            .collect();
        for prev in affected {
            let mut data = self
                .load_data(prev.id.0)
                .await?
                .ok_or_else(|| VelvetError::Corrupt(format!("task {} vanished", prev.id)))?;
            let mut rec = prev.clone();
            rec.status = TaskStatus::Deleted;
            // Taskwarrior stamps `end` on delete when it is missing.
            rec.completed_at.get_or_insert(now_dt);
            if views::repeats(&prev) {
                rec.series_end = Some(now_dt);
            }
            write_task_fields(&mut data, &rec, Some(&prev), self.tz, &mut ops);
        }
        let now = encode_ts(now_dt);
        for (_, mut data) in self.recurring_templates(name).await? {
            data.update(STATUS, Some("deleted".to_string()), &mut ops);
            // Taskwarrior stamps `end` on delete when it is missing.
            if !data.has(END) {
                data.update(END, Some(now.clone()), &mut ops);
            }
        }
        self.commit(ops).await
    }

    /// Moves `list` to position `to_index` of the current list order (clamped).
    /// Lists without an order key get one in the same commit.
    pub async fn move_list(&mut self, list: &ListKey, to_index: usize) -> Result<()> {
        let current = self.resolve_list(list)?;
        let mut others = views::lists(&self.index, self.today(), chrono::Utc::now());
        others.retain(|l| l.key != current.key);
        let at = to_index.min(others.len());
        let mut ops = self.begin();
        let order = self.assign_list_orders(&mut ops, &others, at).await?;
        self.set_order(&mut ops, &current, order).await?;
        self.commit(ops).await
    }

    pub async fn set_list_sort(&mut self, list: &ListKey, sort: SortMode) -> Result<()> {
        let current = self.resolve_list(list)?;
        let mut ops = self.begin();
        match &current.key {
            ListKey::MyTasks => {
                self.update_meta(&mut ops, |m| m.my_tasks_sort = sort)
                    .await?
            }
            ListKey::Named(n) => {
                self.update_named_list(&mut ops, n, |r| r.sort = sort)
                    .await?
            }
        }
        self.commit(ops).await
    }

    /// Sets Starred's sort. Not `MyOrder`: there is no order across lists.
    pub async fn set_starred_sort(&mut self, sort: SortMode) -> Result<()> {
        if sort == SortMode::MyOrder {
            return Err(VelvetError::InvalidInput(
                "Starred can't be sorted in my order".into(),
            ));
        }
        let mut ops = self.begin();
        self.update_meta(&mut ops, |m| m.starred_sort = sort)
            .await?;
        self.commit(ops).await
    }
}

#[cfg(test)]
mod tests {
    use crate::error::VelvetError;
    use crate::keys::{LIST_NAME, META_UUID, MY_TASKS_NAME, PROJECT, SORT, STARRED_SORT};
    use crate::model::*;
    use crate::record::write_task_fields;
    use crate::store::Store;
    use crate::test_support::mem_store;
    use crate::views;
    use chrono_tz::Tz;
    use taskchampion::TaskData;
    use taskchampion::storage::inmemory::InMemoryStorage;
    use uuid::Uuid;

    const TZ: Tz = chrono_tz::UTC;

    #[tokio::test]
    async fn resolve_list_named_my_tasks_name_is_my_tasks() {
        let mut s = mem_store(TZ).await;
        s.rename_list(&ListKey::MyTasks, "Inbox").await.unwrap();
        let r = s.resolve_list(&ListKey::Named(" inbox ".into())).unwrap();
        assert_eq!(r.key, ListKey::MyTasks);
        assert_eq!(r.name, "Inbox");
    }

    fn names(store: &Store<InMemoryStorage>) -> Vec<String> {
        views::lists(
            store.index(),
            crate::test_support::today(),
            crate::test_support::now(),
        )
        .into_iter()
        .map(|l| l.name)
        .collect()
    }

    /// Adds a bare open task through the shared helpers (the real add command lives in the engine).
    async fn add_task(store: &mut Store<InMemoryStorage>, title: &str, project: &str) -> TaskId {
        let id = TaskId(Uuid::new_v4());
        let mut ops = store.begin();
        let mut data = TaskData::create(id.0, &mut ops);
        let rec = TaskRecord {
            id,
            title: title.into(),
            details: String::new(),
            list: ListKey::Named(project.into()),
            parent: None,
            order: None,
            when: None,
            deadline: None,
            starred_at: None,
            status: TaskStatus::Open,
            repeat: None,
            iter: None,
            iter_type: None,
            iter_count: 1,
            wait: None,
            entry: None,
            completed_at: None,
            completed_with: None,
            series_end: None,
            google_id: None,
            nag: None,
            priority: None,
            tags: vec![],
        };
        write_task_fields(&mut data, &rec, None, TZ, &mut ops);
        store.commit(ops).await.unwrap();
        id
    }

    fn named(n: &str) -> ListKey {
        ListKey::Named(n.into())
    }

    #[tokio::test]
    async fn create_rename_delete_list() {
        let mut s = mem_store(TZ).await;
        assert_eq!(names(&s), ["My Tasks"]);
        let k = s.create_list("  Work ").await.unwrap();
        assert_eq!(k, named("Work"));
        assert_eq!(names(&s), ["My Tasks", "Work"]);

        // Case-only rename of the same list is allowed.
        let k = s.rename_list(&k, "WORK").await.unwrap();
        assert_eq!(k, named("WORK"));
        assert_eq!(names(&s), ["My Tasks", "WORK"]);
        // Renaming to its own current name is allowed.
        s.rename_list(&k, "WORK").await.unwrap();

        let k = s.rename_list(&k, "Job").await.unwrap();
        assert_eq!(names(&s), ["My Tasks", "Job"]);
        s.delete_list(&k).await.unwrap();
        assert_eq!(names(&s), ["My Tasks"]);

        // My Tasks' display name counts for uniqueness, and can be renamed.
        assert_eq!(
            s.create_list("my tasks").await,
            Err(VelvetError::DuplicateListName("my tasks".into()))
        );
        s.rename_list(&ListKey::MyTasks, "Inbox").await.unwrap();
        assert_eq!(names(&s), ["Inbox"]);
        s.create_list("My Tasks").await.unwrap();
        assert_eq!(
            s.rename_list(&named("My Tasks"), "inbox").await,
            Err(VelvetError::DuplicateListName("inbox".into()))
        );
        assert!(matches!(
            s.rename_list(&named("Nope"), "X").await,
            Err(VelvetError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn rename_moves_tasks_in_one_commit() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("Work").await.unwrap();
        let a = add_task(&mut s, "a", "Work").await;
        let b = add_task(&mut s, "b", "work").await;
        let other = add_task(&mut s, "c", "Home").await;

        s.rename_list(&k, "Job").await.unwrap();
        assert_eq!(s.index().task(a).unwrap().list, named("Job"));
        assert_eq!(s.index().task(b).unwrap().list, named("Job"));
        assert_eq!(s.index().task(other).unwrap().list, named("Home"));
        assert_eq!(names(&s), ["My Tasks", "Job", "Home"]);

        assert!(s.undo().await.unwrap());
        assert_eq!(s.index().task(a).unwrap().list, named("Work"));
        assert_eq!(s.index().task(b).unwrap().list, named("work"));
        assert_eq!(names(&s), ["My Tasks", "Work", "Home"]);
        let rec = s.index().lists.values().next().unwrap();
        assert_eq!(rec.name, "Work");
    }

    #[tokio::test]
    async fn rename_project_only_list_creates_record() {
        let mut s = mem_store(TZ).await;
        let a = add_task(&mut s, "a", "Home").await;
        assert!(s.index().lists.is_empty());
        let k = s.rename_list(&named("home"), "House").await.unwrap();
        assert_eq!(k, named("House"));
        assert_eq!(s.index().lists.len(), 1);
        assert_eq!(s.index().task(a).unwrap().list, named("House"));
        assert_eq!(names(&s), ["My Tasks", "House"]);
        // The stored project key is the new name.
        let d = s.load_data(a.0).await.unwrap().unwrap();
        assert_eq!(d.get(PROJECT), Some("House"));
    }

    /// What this version does with a sort from a later one, as 0.12.0 does with
    /// `priority`: it shows My order, and only a sort chosen here replaces it.
    #[tokio::test]
    async fn an_unknown_sort_survives_a_rename_and_a_move() {
        let mut s = mem_store(TZ).await;
        let work = s.create_list("Work").await.unwrap();
        s.create_list("Home").await.unwrap();
        let uuid = s
            .index()
            .lists
            .values()
            .find(|l| l.name == "Work")
            .unwrap()
            .uuid;
        for id in [uuid, META_UUID] {
            let mut ops = s.begin();
            let mut data = s.load_data(id).await.unwrap().unwrap();
            data.update(SORT, Some("by_mood".into()), &mut ops);
            if id == META_UUID {
                data.update(STARRED_SORT, Some("by_mood".into()), &mut ops);
            }
            s.commit(ops).await.unwrap();
        }
        assert_eq!(s.resolve_list(&work).unwrap().sort, SortMode::MyOrder);

        let job = s.rename_list(&work, "Job").await.unwrap();
        s.move_list(&job, 2).await.unwrap();
        s.rename_list(&ListKey::MyTasks, "Inbox").await.unwrap();
        s.move_list(&ListKey::MyTasks, 1).await.unwrap();
        let list = s.load_data(uuid).await.unwrap().unwrap();
        assert_eq!(list.get(LIST_NAME), Some("Job"));
        assert_eq!(list.get(SORT), Some("by_mood"));
        let meta = s.load_data(META_UUID).await.unwrap().unwrap();
        assert_eq!(meta.get(MY_TASKS_NAME), Some("Inbox"));
        assert_eq!(meta.get(SORT), Some("by_mood"));
        assert_eq!(meta.get(STARRED_SORT), Some("by_mood"));

        // Signing in rewrites the settings from what this version understood,
        // so there the sorts go back to the default. Lists keep theirs.
        let understood = s.index().meta.clone();
        s.write_meta(&understood).await.unwrap();
        let meta = s.load_data(META_UUID).await.unwrap().unwrap();
        assert_eq!(meta.get(SORT), Some("my_order"));
        assert_eq!(meta.get(STARRED_SORT), None);
        let list = s.load_data(uuid).await.unwrap().unwrap();
        assert_eq!(list.get(SORT), Some("by_mood"));
    }

    #[tokio::test]
    async fn list_names_unicode_and_validation() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("📚 Lesen").await.unwrap();
        assert_eq!(k, named("📚 Lesen"));
        assert_eq!(names(&s), ["My Tasks", "📚 Lesen"]);

        assert!(matches!(
            s.create_list("   ").await,
            Err(VelvetError::InvalidInput(_))
        ));
        s.create_list("work").await.unwrap();
        assert_eq!(
            s.create_list("WORK").await,
            Err(VelvetError::DuplicateListName("WORK".into()))
        );
        assert!(matches!(
            s.create_list(&"x".repeat(201)).await,
            Err(VelvetError::InvalidInput(_))
        ));
        // 200 scalar values (multi-byte) is fine.
        s.create_list(&"é".repeat(200)).await.unwrap();
        assert!(matches!(
            s.rename_list(&k, "").await,
            Err(VelvetError::InvalidInput(_))
        ));
    }

    #[tokio::test]
    async fn cannot_delete_my_tasks() {
        let mut s = mem_store(TZ).await;
        assert!(matches!(
            s.delete_list(&ListKey::MyTasks).await,
            Err(VelvetError::InvalidInput(_))
        ));
    }

    #[tokio::test]
    async fn delete_list_deletes_its_tasks() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("Work").await.unwrap();
        let a = add_task(&mut s, "a", "Work").await;
        s.delete_list(&k).await.unwrap();
        assert_eq!(s.index().task(a).unwrap().status, TaskStatus::Deleted);
        assert_eq!(names(&s), ["My Tasks"]);
        assert!(s.undo().await.unwrap());
        assert_eq!(s.index().task(a).unwrap().status, TaskStatus::Open);
        assert_eq!(names(&s), ["My Tasks", "Work"]);
    }

    /// Writes a raw record as another Taskwarrior client would.
    async fn add_raw(store: &mut Store<InMemoryStorage>, pairs: &[(&str, &str)]) -> Uuid {
        let uuid = Uuid::new_v4();
        let mut ops = store.begin();
        let mut data = TaskData::create(uuid, &mut ops);
        for (k, v) in pairs {
            data.update(*k, Some((*v).to_string()), &mut ops);
        }
        store.commit(ops).await.unwrap();
        uuid
    }

    async fn raw(store: &mut Store<InMemoryStorage>, uuid: Uuid) -> Vec<(String, String)> {
        let mut v: Vec<_> = store
            .load_data(uuid)
            .await
            .unwrap()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        v.sort();
        v
    }

    fn template(project: &str) -> Vec<(&str, &str)> {
        vec![
            ("status", "recurring"),
            ("description", "water plants"),
            ("project", project),
            ("recur", "weekly"),
            ("due", "1700000000"),
            ("entry", "1690000000"),
            ("mask", "-"),
        ]
    }

    /// `after` is `before` with `changes` applied (`None` removes a key).
    fn with(
        before: &[(String, String)],
        changes: &[(&str, Option<&str>)],
    ) -> Vec<(String, String)> {
        let mut m: std::collections::BTreeMap<String, String> = before.iter().cloned().collect();
        for (k, v) in changes {
            match v {
                Some(v) => m.insert(k.to_string(), v.to_string()),
                None => m.remove(*k),
            };
        }
        m.into_iter().collect()
    }

    #[tokio::test]
    async fn rename_list_renames_recurring_template() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("Old").await.unwrap();
        let t = add_raw(&mut s, &template("old")).await;
        let before = raw(&mut s, t).await;
        s.rename_list(&k, "New").await.unwrap();
        let after = raw(&mut s, t).await;
        assert_eq!(
            after
                .iter()
                .filter(|(k, _)| k != "modified")
                .cloned()
                .collect::<Vec<_>>(),
            with(&before, &[("project", Some("New"))])
                .into_iter()
                .filter(|(k, _)| k != "modified")
                .collect::<Vec<_>>()
        );
        // One undo restores the list, its tasks and the template.
        assert!(s.undo().await.unwrap());
        assert_eq!(raw(&mut s, t).await, before);
    }

    #[tokio::test]
    async fn delete_list_deletes_recurring_template() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("Old").await.unwrap();
        let t = add_raw(&mut s, &template("Old")).await;
        let ended = add_raw(
            &mut s,
            &[
                ("status", "recurring"),
                ("project", "Old"),
                ("recur", "daily"),
                ("end", "1600000000"),
            ],
        )
        .await;
        let before = raw(&mut s, t).await;
        s.delete_list(&k).await.unwrap();
        let after = raw(&mut s, t).await;
        let end = after.iter().find(|(k, _)| k == "end").unwrap().1.clone();
        assert!(end.parse::<i64>().unwrap() > 1_700_000_000);
        let strip = |v: Vec<(String, String)>| -> Vec<(String, String)> {
            v.into_iter().filter(|(k, _)| k != "modified").collect()
        };
        assert_eq!(
            strip(after),
            strip(with(
                &before,
                &[("status", Some("deleted")), ("end", Some(&end))]
            ))
        );
        // An existing `end` is kept.
        let m = raw(&mut s, ended).await;
        assert!(m.contains(&("status".into(), "deleted".into())));
        assert!(m.contains(&("end".into(), "1600000000".into())));
        assert!(s.undo().await.unwrap());
        assert_eq!(raw(&mut s, t).await, before);
    }

    #[tokio::test]
    async fn templates_of_other_lists_untouched() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("Old").await.unwrap();
        let other = add_raw(&mut s, &template("Other")).await;
        let none = add_raw(
            &mut s,
            &[("status", "recurring"), ("recur", "daily"), ("mask", "-")],
        )
        .await;
        let sub = add_raw(&mut s, &template("Old.sub")).await;
        let snap = (
            raw(&mut s, other).await,
            raw(&mut s, none).await,
            raw(&mut s, sub).await,
        );
        let k = s.rename_list(&k, "New").await.unwrap();
        s.delete_list(&k).await.unwrap();
        assert_eq!(
            snap,
            (
                raw(&mut s, other).await,
                raw(&mut s, none).await,
                raw(&mut s, sub).await
            )
        );
    }

    #[tokio::test]
    async fn recurring_instance_follows_list_and_keeps_its_keys() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("Old").await.unwrap();
        let tpl = add_raw(&mut s, &template("Old")).await;
        let tpl_id = tpl.to_string();
        let inst = add_raw(
            &mut s,
            &[
                ("status", "pending"),
                ("description", "water plants"),
                ("project", "Old"),
                ("parent", tpl_id.as_str()),
                ("imask", "0"),
                ("recur", "weekly"),
                ("due", "1700000000"),
                ("entry", "1690000000"),
            ],
        )
        .await;
        let before = raw(&mut s, inst).await;
        let strip = |v: Vec<(String, String)>| -> Vec<(String, String)> {
            v.into_iter().filter(|(k, _)| k != "modified").collect()
        };
        let k = s.rename_list(&k, "New").await.unwrap();
        assert_eq!(
            strip(raw(&mut s, inst).await),
            strip(with(&before, &[("project", Some("New"))]))
        );
        s.delete_list(&k).await.unwrap();
        let after = raw(&mut s, inst).await;
        for key in ["parent", "imask", "recur", "due"] {
            assert_eq!(
                after.iter().find(|(k, _)| k == key),
                before.iter().find(|(k, _)| k == key),
                "{key}"
            );
        }
        assert!(after.contains(&("status".into(), "deleted".into())));
    }

    #[tokio::test]
    async fn delete_list_sets_end_on_its_tasks() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("Old").await.unwrap();
        let open = add_task(&mut s, "a", "Old").await;
        let ended = add_raw(
            &mut s,
            &[
                ("status", "pending"),
                ("project", "Old"),
                ("description", "b"),
                ("end", "1600000000"),
            ],
        )
        .await;
        s.delete_list(&k).await.unwrap();
        let m = raw(&mut s, open.0).await;
        assert!(m.contains(&("status".into(), "deleted".into())));
        let end = m
            .iter()
            .find(|(k, _)| k == "end")
            .expect("end set")
            .1
            .clone();
        assert!(end.parse::<i64>().unwrap() > 1_700_000_000);
        let m = raw(&mut s, ended).await;
        assert!(m.contains(&("status".into(), "deleted".into())));
        assert!(m.contains(&("end".into(), "1600000000".into())));
    }

    #[tokio::test]
    async fn move_list_orders() {
        let mut s = mem_store(TZ).await;
        let a = s.create_list("A").await.unwrap();
        s.create_list("B").await.unwrap();
        let c = s.create_list("C").await.unwrap();
        assert_eq!(names(&s), ["My Tasks", "A", "B", "C"]);

        s.move_list(&c, 1).await.unwrap();
        assert_eq!(names(&s), ["My Tasks", "C", "A", "B"]);
        s.move_list(&ListKey::MyTasks, 3).await.unwrap();
        assert_eq!(names(&s), ["C", "A", "B", "My Tasks"]);
        s.move_list(&a, 0).await.unwrap();
        assert_eq!(names(&s), ["A", "C", "B", "My Tasks"]);
        // Out of range clamps to the end.
        s.move_list(&a, 99).await.unwrap();
        assert_eq!(names(&s), ["C", "B", "My Tasks", "A"]);
        // One undo reverts one move.
        assert!(s.undo().await.unwrap());
        assert_eq!(names(&s), ["A", "C", "B", "My Tasks"]);
    }

    #[tokio::test]
    async fn move_list_handles_project_only_lists() {
        let mut s = mem_store(TZ).await;
        add_task(&mut s, "x", "Zed").await;
        add_task(&mut s, "y", "Alpha").await;
        let b = s.create_list("B").await.unwrap();
        // A new list goes at the end, after the project-only lists.
        assert_eq!(names(&s), ["My Tasks", "Alpha", "Zed", "B"]);
        s.move_list(&b, 0).await.unwrap();
        assert_eq!(names(&s), ["B", "My Tasks", "Alpha", "Zed"]);
        s.move_list(&named("Zed"), 2).await.unwrap();
        assert_eq!(names(&s), ["B", "My Tasks", "Zed", "Alpha"]);
    }

    #[tokio::test]
    async fn set_list_sort_updates_record_and_my_tasks() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("A").await.unwrap();
        s.set_list_sort(&k, SortMode::Date).await.unwrap();
        s.set_list_sort(&ListKey::MyTasks, SortMode::StarredRecently)
            .await
            .unwrap();
        let sorts: Vec<_> = views::lists(
            s.index(),
            crate::test_support::today(),
            crate::test_support::now(),
        )
        .into_iter()
        .map(|l| l.sort)
        .collect();
        assert_eq!(sorts, [SortMode::StarredRecently, SortMode::Date]);
        // Project-only list gets a record.
        add_task(&mut s, "x", "Zed").await;
        s.set_list_sort(&named("Zed"), SortMode::Date)
            .await
            .unwrap();
        assert_eq!(
            views::lists(
                s.index(),
                crate::test_support::today(),
                crate::test_support::now()
            )[2]
            .sort,
            SortMode::Date
        );
    }

    #[tokio::test]
    async fn set_starred_sort_writes_the_settings_record() {
        let mut s = mem_store(TZ).await;
        s.set_list_sort(&ListKey::MyTasks, SortMode::Title)
            .await
            .unwrap();
        for sort in [
            SortMode::Date,
            SortMode::Deadline,
            SortMode::Title,
            SortMode::StarredRecently,
        ] {
            s.set_starred_sort(sort).await.unwrap();
            assert_eq!(s.index().meta.starred_sort, sort);
            let v = views::starred(
                s.index(),
                crate::test_support::today(),
                crate::test_support::now(),
            );
            assert_eq!(v.sort, sort);
        }
        // My Tasks' sort is its own.
        assert_eq!(s.index().meta.my_tasks_sort, SortMode::Title);
        // Starred has no order across lists.
        let err = s.set_starred_sort(SortMode::MyOrder).await.unwrap_err();
        assert!(matches!(err, VelvetError::InvalidInput(_)), "{err:?}");
        assert_eq!(s.index().meta.starred_sort, SortMode::StarredRecently);
    }
}
