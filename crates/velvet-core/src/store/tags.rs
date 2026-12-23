//! Tag commands: renaming and deleting a tag wherever it is.

use super::Store;
use super::undo::Step;
use crate::error::{Result, VelvetError};
use crate::keys::STATUS;
use crate::model::{TaskId, TaskStatus};
use crate::tags::{check_tag, tag_key, tag_name};
use crate::views;
use taskchampion::TaskData;
use taskchampion::storage::Storage;

impl<S: Storage> Store<S> {
    /// Renames `tag` to `name` on every open and completed task (hidden ones
    /// too), and returns how many. If `name` is a tag already, this refuses
    /// with `DuplicateTagName`, unless `merge` is set.
    pub async fn rename_tag(&mut self, tag: &str, name: &str, merge: bool) -> Result<usize> {
        let name = check_tag(name)?;
        let found = self.tagged(tag).await?;
        if name == tag {
            self.history.add(Step::Nothing);
            return Ok(0);
        }
        if !merge && views::tags(&self.index).iter().any(|t| t.name == name) {
            return Err(VelvetError::DuplicateTagName(name));
        }
        self.replace_tag(found, tag, Some(&name)).await
    }

    /// Removes `tag` from every open and completed task (hidden ones too), and
    /// returns how many.
    pub async fn delete_tag(&mut self, tag: &str) -> Result<usize> {
        let found = self.tagged(tag).await?;
        self.replace_tag(found, tag, None).await
    }

    /// The stored open and completed tasks with `tag`, and Taskwarrior's
    /// recurring templates with it: those would bring it back with their next
    /// task (see also `recurring_templates`). `NotFound` if there are none.
    async fn tagged(&mut self, tag: &str) -> Result<Vec<TaskData>> {
        let key = tag_key(tag);
        if tag_name(&key).is_none() {
            return Err(VelvetError::InvalidInput(format!("{tag:?} is not a tag")));
        }
        // One read of everything: a tag can be on hundreds of tasks.
        let mut found: Vec<TaskData> = self.all_data().await?.into_values().collect();
        found.retain(|d| {
            let task = self.index.task(TaskId(d.get_uuid()));
            d.has(&key)
                && (d.get(STATUS) == Some("recurring")
                    || task.is_some_and(|t| t.status != TaskStatus::Deleted))
        });
        if found.is_empty() {
            return Err(VelvetError::NotFound(format!("tag {tag:?}")));
        }
        found.sort_by_key(|d| d.get_uuid());
        Ok(found)
    }

    /// Takes `tag` off the `found` records, puts `name` in its place where it
    /// isn't there yet, and returns how many of them are tasks.
    async fn replace_tag(
        &mut self,
        found: Vec<TaskData>,
        tag: &str,
        name: Option<&str>,
    ) -> Result<usize> {
        let new_key = name.map(tag_key);
        let mut ops = self.begin();
        let mut tasks = 0;
        for mut data in found {
            tasks += usize::from(self.index.task(TaskId(data.get_uuid())).is_some());
            data.update(tag_key(tag), None, &mut ops);
            if let Some(key) = &new_key
                && !data.has(key)
            {
                data.update(key, Some(String::new()), &mut ops);
            }
        }
        self.commit(ops).await?;
        Ok(tasks)
    }
}

#[cfg(test)]
mod tests {
    use crate::error::VelvetError;
    use crate::model::*;
    use crate::store::Store;
    use crate::test_support::{mem_store, today};
    use crate::views;
    use taskchampion::storage::inmemory::InMemoryStorage;
    use taskchampion::{Operations, TaskData};
    use uuid::Uuid;

    type Mem = Store<InMemoryStorage>;

    /// Adds raw records, as Taskwarrior writes them.
    async fn add(s: &mut Mem, status: &str, tags: &[&str]) -> TaskId {
        let uuid = Uuid::new_v4();
        let mut ops = Operations::new();
        let mut data = TaskData::create(uuid, &mut ops);
        data.update("status", Some(status.into()), &mut ops);
        data.update("description", Some(status.into()), &mut ops);
        for tag in tags {
            data.update(format!("tag_{tag}"), Some("x".into()), &mut ops);
        }
        if !tags.is_empty() {
            data.update("tags", Some(tags.join(",")), &mut ops);
        }
        s.commit(ops).await.unwrap();
        TaskId(uuid)
    }

    /// The tags stored on a record, whatever it is, with their values.
    async fn stored(s: &mut Mem, id: TaskId) -> Vec<(String, String)> {
        let data = s.load_data(id.0).await.unwrap().unwrap();
        let mut tags: Vec<_> = data
            .iter()
            .filter(|(k, _)| k.starts_with("tag_"))
            .map(|(k, v)| (k["tag_".len()..].to_string(), v.clone()))
            .collect();
        tags.sort();
        tags
    }

    fn pairs(tags: &[(&str, &str)]) -> Vec<(String, String)> {
        let pair = |(k, v): &(&str, &str)| (k.to_string(), v.to_string());
        tags.iter().map(pair).collect()
    }

    /// Every tag with its open and total counts.
    fn counts(s: &Mem) -> Vec<(String, usize, usize)> {
        views::tags(s.index())
            .into_iter()
            .map(|t| (t.name, t.open_count, t.total_count))
            .collect()
    }

    fn count(name: &str, open: usize, total: usize) -> (String, usize, usize) {
        (name.into(), open, total)
    }

    struct Fixture {
        s: Mem,
        open: TaskId,
        waiting: TaskId,
        both: TaskId,
        done: TaskId,
        deleted: TaskId,
        template: TaskId,
    }

    async fn fixture() -> Fixture {
        let mut s = mem_store(chrono_tz::UTC).await;
        let open = add(&mut s, "pending", &["home", "starred"]).await;
        let waiting = add(&mut s, "pending", &["home"]).await;
        let mut ops = Operations::new();
        let mut data = s.load_data(waiting.0).await.unwrap().unwrap();
        let later = chrono::Utc::now() + chrono::Duration::days(9);
        data.update("wait", Some(crate::keys::encode_ts(later)), &mut ops);
        s.commit(ops).await.unwrap();
        Fixture {
            open,
            waiting,
            both: add(&mut s, "pending", &["errand", "home"]).await,
            done: add(&mut s, "completed", &["home", "old"]).await,
            deleted: add(&mut s, "deleted", &["gone", "home"]).await,
            template: add(&mut s, "recurring", &["home"]).await,
            s,
        }
    }

    #[tokio::test]
    async fn every_tag_is_listed_with_its_counts() {
        let f = fixture().await;
        // The waiting task counts though no list shows it; deleted ones don't.
        let view =
            views::list_view(f.s.index(), &ListKey::MyTasks, today(), chrono::Utc::now()).unwrap();
        assert_eq!(view.list.open_count, 2);
        assert_eq!(
            counts(&f.s),
            [
                count("errand", 1, 1),
                count("home", 3, 4),
                count("old", 0, 1)
            ]
        );
    }

    #[tokio::test]
    async fn renaming_a_tag_changes_every_task_and_template_in_one_step() {
        let mut f = fixture().await;
        let s = &mut f.s;
        assert_eq!(s.rename_tag("home", " #House", false).await, Ok(4));
        assert_eq!(
            stored(s, f.open).await,
            pairs(&[("House", ""), ("starred", "x")])
        );
        assert_eq!(stored(s, f.waiting).await, pairs(&[("House", "")]));
        assert_eq!(
            stored(s, f.both).await,
            pairs(&[("House", ""), ("errand", "x")])
        );
        assert_eq!(
            stored(s, f.done).await,
            pairs(&[("House", ""), ("old", "x")])
        );
        assert_eq!(stored(s, f.template).await, pairs(&[("House", "")]));
        // Deleted tasks and Taskwarrior's own list of tags are left alone.
        assert_eq!(
            stored(s, f.deleted).await,
            pairs(&[("gone", "x"), ("home", "x")])
        );
        let data = s.load_data(f.open.0).await.unwrap().unwrap();
        assert_eq!(data.get("tags"), Some("home,starred"));

        assert!(s.undo().await.unwrap());
        for id in [f.waiting, f.template] {
            assert_eq!(stored(s, id).await, pairs(&[("home", "x")]));
        }
        assert_eq!(
            stored(s, f.done).await,
            pairs(&[("home", "x"), ("old", "x")])
        );
    }

    #[tokio::test]
    async fn renaming_to_an_existing_tag_needs_merge() {
        let mut f = fixture().await;
        let s = &mut f.s;
        let before = s.unsynced_operations().await.unwrap().len();
        // One that is only on a completed task exists too.
        for name in ["errand", "#old"] {
            let err = s.rename_tag("home", name, false).await.unwrap_err();
            assert_eq!(err.kind(), "duplicate_tag_name");
        }
        assert_eq!(s.unsynced_operations().await.unwrap().len(), before);

        assert_eq!(s.rename_tag("home", "errand", true).await, Ok(4));
        assert_eq!(counts(s), [count("errand", 3, 4), count("old", 0, 1)]);
        // The one that had both keeps its own value.
        assert_eq!(stored(s, f.both).await, pairs(&[("errand", "x")]));
        assert!(s.undo().await.unwrap());
        assert_eq!(
            stored(s, f.both).await,
            pairs(&[("errand", "x"), ("home", "x")])
        );
        assert_eq!(stored(s, f.waiting).await, pairs(&[("home", "x")]));

        // Only capitals: another tag, so nothing to merge with.
        assert_eq!(s.rename_tag("home", "Home", false).await, Ok(4));
        // One that only a deleted task has doesn't count.
        assert_eq!(s.rename_tag("Home", "gone", false).await, Ok(4));
    }

    #[tokio::test]
    async fn deleting_a_tag_leaves_the_tasks() {
        let mut f = fixture().await;
        let s = &mut f.s;
        assert_eq!(s.delete_tag("home").await, Ok(4));
        assert_eq!(counts(s), [count("errand", 1, 1), count("old", 0, 1)]);
        assert_eq!(stored(s, f.open).await, pairs(&[("starred", "x")]));
        assert_eq!(stored(s, f.template).await, []);
        assert_eq!(
            stored(s, f.deleted).await,
            pairs(&[("gone", "x"), ("home", "x")])
        );
        assert_eq!(
            s.index().task(f.done).unwrap().status,
            TaskStatus::Completed
        );
        assert!(s.undo().await.unwrap());
        assert_eq!(stored(s, f.template).await, pairs(&[("home", "x")]));
        assert_eq!(counts(s)[1], count("home", 3, 4));
    }

    #[tokio::test]
    async fn tags_that_cant_be_renamed_or_deleted() {
        let mut f = fixture().await;
        let s = &mut f.s;
        // The star is neither the tag nor the new name, merged or not.
        for merge in [false, true] {
            for (tag, name) in [
                ("starred", "x"),
                ("home", "starred"),
                ("home", "two words"),
                ("home", "OVERDUE"),
                ("home", ""),
                ("", "x"),
            ] {
                let r = s.rename_tag(tag, name, merge).await;
                assert!(
                    matches!(r, Err(VelvetError::InvalidInput(_))),
                    "{tag:?} to {name:?}: {r:?}"
                );
            }
        }
        for tag in ["starred", ""] {
            let r = s.delete_tag(tag).await;
            assert!(matches!(r, Err(VelvetError::InvalidInput(_))), "{r:?}");
        }
        // Only on a deleted task, or on none.
        for tag in ["gone", "never"] {
            let r = s.rename_tag(tag, "x", false).await;
            assert!(matches!(r, Err(VelvetError::NotFound(_))), "{r:?}");
            let r = s.delete_tag(tag).await;
            assert!(matches!(r, Err(VelvetError::NotFound(_))), "{r:?}");
        }
        assert!(s.index().task(f.open).unwrap().starred_at.is_some());

        // A name from Taskwarrior that breaks Velvet's rules can be both.
        add(s, "pending", &["#a,b"]).await;
        assert_eq!(s.rename_tag("#a,b", "ab", false).await, Ok(1));
        add(s, "pending", &["OLD"]).await;
        assert_eq!(s.delete_tag("OLD").await, Ok(1));
    }

    #[tokio::test]
    async fn renaming_a_tag_to_itself_changes_nothing_and_undoes_nothing() {
        let mut f = fixture().await;
        let s = &mut f.s;
        s.delete_tag("errand").await.unwrap();
        assert_eq!(s.rename_tag("home", "home", false).await, Ok(0));
        // The apps offer Undo after it, which must not bring errand back.
        assert!(!s.undo().await.unwrap());
        assert_eq!(counts(s).len(), 2);
    }
}
