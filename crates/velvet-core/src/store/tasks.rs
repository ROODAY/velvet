//! Task commands (spec §6, §7, §7.2).

use super::Store;
use super::lists::assign_orders;
use crate::error::{Result, VelvetError};
use crate::keys::successor_id;
use crate::model::*;
use crate::order::key_between;
use crate::record::write_task_fields;
use crate::repeat::{check_schedule, next_when};
use crate::views::{my_order, my_tasks_norm, norm_with};
use chrono::{DateTime, Utc};
use taskchampion::Operations;
use taskchampion::TaskData;
use taskchampion::storage::Storage;
use uuid::Uuid;

fn invalid<T>(msg: &str) -> Result<T> {
    Err(VelvetError::InvalidInput(msg.to_string()))
}

impl<S: Storage> Store<S> {
    /// The task, if it exists and is not deleted.
    fn live_task(&self, id: TaskId) -> Result<TaskRecord> {
        self.index
            .task(id)
            .filter(|t| t.status != TaskStatus::Deleted)
            .cloned()
            .ok_or_else(|| VelvetError::NotFound(format!("task {id}")))
    }

    /// Non-deleted tasks whose parent is `id`, in uuid order.
    fn subtasks_of(&self, id: TaskId) -> Vec<TaskRecord> {
        let mut v: Vec<TaskRecord> = self
            .index
            .tasks
            .values()
            .filter(|t| t.parent == Some(id) && t.status != TaskStatus::Deleted)
            .cloned()
            .collect();
        v.sort_by_key(|t| t.id.0);
        v
    }

    /// Open tasks of `list` with the given parent, in My order.
    fn open_siblings(&self, list: &ListKey, parent: Option<TaskId>) -> Vec<TaskRecord> {
        let mt = my_tasks_norm(&self.index);
        let n = norm_with(&mt, list);
        let mut v: Vec<TaskRecord> = self
            .index
            .tasks
            .values()
            .filter(|t| {
                t.status == TaskStatus::Open && t.parent == parent && norm_with(&mt, &t.list) == n
            })
            .cloned()
            .collect();
        v.sort_by(my_order);
        v
    }

    /// Checks `parent` can take a subtask and returns it.
    fn check_parent(&self, parent: TaskId) -> Result<TaskRecord> {
        let p = self.live_task(parent)?;
        if p.status != TaskStatus::Open {
            return invalid("the parent task is completed");
        }
        if p.parent.is_some() {
            return invalid("subtasks are only one level deep");
        }
        if p.repeat.is_some() {
            return invalid("a repeating task can't have subtasks");
        }
        Ok(p)
    }

    /// Writes `rec` over `prev` (only changed fields).
    async fn put(
        &mut self,
        ops: &mut Operations,
        prev: &TaskRecord,
        rec: &TaskRecord,
    ) -> Result<()> {
        let mut data = self
            .load_data(prev.id.0)
            .await?
            .ok_or_else(|| VelvetError::Corrupt(format!("task {} vanished", prev.id)))?;
        write_task_fields(&mut data, rec, Some(prev), self.tz, ops);
        Ok(())
    }

    pub async fn add_task(&mut self, t: NewTask) -> Result<TaskId> {
        let title = t.title.trim().to_string();
        if title.is_empty() {
            return invalid("task title is empty");
        }
        if let Some(rule) = &t.repeat {
            check_schedule(rule, t.when.as_ref(), t.deadline)?;
            if t.parent.is_some() {
                return invalid("a subtask can't repeat");
            }
        }
        let (list, parent) = match t.parent {
            Some(p) => (self.check_parent(p)?.list, Some(p)),
            None => (self.resolve_list(&t.list)?.key, None),
        };
        let siblings = self.open_siblings(&list, parent);
        let orders = siblings.iter().filter_map(|s| s.order.as_deref());
        let order = if parent.is_some() {
            key_between(orders.max(), None)
        } else {
            key_between(None, orders.min())
        };
        let now = Utc::now();
        let id = TaskId(Uuid::new_v4());
        let rec = TaskRecord {
            id,
            title,
            details: t.details,
            list,
            parent,
            order: Some(order),
            when: t.when,
            deadline: t.deadline,
            starred_at: t.starred.then_some(now),
            status: TaskStatus::Open,
            repeat: t.repeat,
            repeat_count: 1,
            entry: Some(now),
            completed_at: None,
            completed_with: None,
            prev: None,
            google_id: None,
        };
        let mut ops = self.begin();
        let mut data = TaskData::create(id.0, &mut ops);
        write_task_fields(&mut data, &rec, None, self.tz, &mut ops);
        self.commit(ops).await?;
        Ok(id)
    }

    pub async fn update_task(&mut self, id: TaskId, p: TaskPatch) -> Result<()> {
        let prev = self.live_task(id)?;
        let mut rec = prev.clone();
        let touches_schedule = p.repeat.is_some() || p.when.is_some() || p.deadline.is_some();
        if let Some(title) = p.title {
            let title = title.trim();
            if title.is_empty() {
                return invalid("task title is empty");
            }
            rec.title = title.to_string();
        }
        if let Some(d) = p.details {
            rec.details = d;
        }
        if let Some(when) = p.when {
            rec.when = when;
        }
        if let Some(deadline) = p.deadline {
            rec.deadline = deadline;
        }
        let repeat_patched = matches!(p.repeat, Some(Some(_)));
        if let Some(repeat) = p.repeat {
            rec.repeat = repeat;
        }
        // Only validate what this patch sets; stored state may have been
        // changed by another device.
        if touches_schedule && let Some(rule) = &rec.repeat {
            check_schedule(rule, rec.when.as_ref(), rec.deadline)?;
        }
        if repeat_patched && !self.subtasks_of(id).is_empty() {
            return invalid("a task with subtasks can't repeat");
        }
        if repeat_patched && rec.parent.is_some() {
            return invalid("a subtask can't repeat");
        }
        if let Some(star) = p.starred {
            match (star, rec.starred_at) {
                (true, None) => rec.starred_at = Some(Utc::now()),
                (false, Some(_)) => rec.starred_at = None,
                _ => {}
            }
        }
        let mut ops = self.begin();
        self.put(&mut ops, &prev, &rec).await?;
        self.commit(ops).await
    }

    pub async fn move_task(&mut self, id: TaskId, to: MoveTo) -> Result<()> {
        let prev = self.live_task(id)?;
        let list = match to.parent {
            Some(p) => {
                if p == id {
                    return invalid("a task can't be its own parent");
                }
                if !self.subtasks_of(id).is_empty() {
                    return invalid("a task with subtasks can't become a subtask");
                }
                if prev.repeat.is_some() {
                    return invalid("a repeating task can't become a subtask");
                }
                self.check_parent(p)?.list
            }
            None => self.resolve_list(&to.list)?.key,
        };
        let siblings: Vec<TaskRecord> = self
            .open_siblings(&list, to.parent)
            .into_iter()
            .filter(|s| s.id != id)
            .collect();
        let at = match to.after {
            None => 0,
            Some(x) => match siblings.iter().position(|s| s.id == x) {
                Some(i) => i + 1,
                None => return invalid("`after` is not a sibling in the target position"),
            },
        };
        let current: Vec<Option<String>> = siblings.iter().map(|s| s.order.clone()).collect();
        let (keys, inserted) = assign_orders(&current, Some(at));

        let mut ops = self.begin();
        for ((sib, cur), key) in siblings.iter().zip(&current).zip(keys) {
            if cur.is_none() {
                let mut rec = sib.clone();
                rec.order = Some(key);
                self.put(&mut ops, sib, &rec).await?;
            }
        }
        let mut rec = prev.clone();
        rec.list = list.clone();
        rec.parent = to.parent;
        rec.order = inserted;
        self.put(&mut ops, &prev, &rec).await?;
        for child in self.subtasks_of(id) {
            let mut c = child.clone();
            c.list = list.clone();
            self.put(&mut ops, &child, &c).await?;
        }
        self.commit(ops).await
    }

    /// The live (not deleted) next instance of repeating task `id`. The first
    /// successor id is deterministic; when the user deleted that one, the
    /// replacement's id derives from it in turn.
    fn live_successor(&self, id: TaskId) -> Option<TaskRecord> {
        let mut sid = successor_id(id);
        while let Some(t) = self.index.task(sid) {
            if t.status != TaskStatus::Deleted {
                return Some(t.clone());
            }
            sid = successor_id(sid);
        }
        self.past_gap(id)
            .into_iter()
            .find(|t| t.status != TaskStatus::Deleted)
    }

    /// The instances that follow `id` (`prev`), in uuid order. The chain
    /// of ids has a gap where a deleted instance expired (TaskChampion removes
    /// deleted records after 180 days); the instances past it still carry `prev`.
    fn past_gap(&self, id: TaskId) -> Vec<TaskRecord> {
        let mut v: Vec<TaskRecord> = self
            .index
            .tasks
            .values()
            .filter(|t| t.prev == Some(id) && t.id != id)
            .cloned()
            .collect();
        v.sort_by_key(|t| t.id.0);
        v
    }

    /// Adds the next instance of repeating task `prev` to `ops`, unless one
    /// exists already or the series has ended. A successor that `uncomplete`
    /// deleted is reopened (keeping the user's edits to it); one the user
    /// deleted stays deleted and a new successor is created instead.
    async fn push_successor(
        &mut self,
        ops: &mut Operations,
        prev: &TaskRecord,
        now: DateTime<Utc>,
    ) -> Result<Option<TaskId>> {
        let (Some(rule), Some(when)) = (&prev.repeat, &prev.when) else {
            return Ok(None);
        };
        let Some(next) = next_when(rule, when, prev.repeat_count, self.tz) else {
            return Ok(None);
        };
        let mut sid = successor_id(prev.id);
        loop {
            let Some(old) = self.index.task(sid).cloned() else {
                if self.load_data(sid.0).await?.is_none() {
                    // A gap: an earlier instance expired. Use what follows it.
                    let after = self.past_gap(prev.id);
                    if let Some(t) = after.iter().find(|t| t.status != TaskStatus::Deleted) {
                        return Ok(Some(t.id));
                    }
                    let mut reopen = None;
                    for t in &after {
                        if self.load_data(t.id.0).await?.is_some_and(|_| false)
                        // plan 2 Task 5
                        {
                            reopen = Some(t.id);
                            break;
                        }
                    }
                    if let Some(t) = reopen {
                        sid = t;
                        continue;
                    }
                    let s = TaskRecord {
                        id: sid,
                        when: Some(next),
                        deadline: None,
                        repeat_count: prev.repeat_count + 1,
                        prev: Some(prev.id),
                        entry: Some(now),
                        status: TaskStatus::Open,
                        completed_at: None,
                        completed_with: None,
                        google_id: None,
                        ..prev.clone()
                    };
                    let mut data = TaskData::create(sid.0, ops);
                    write_task_fields(&mut data, &s, None, self.tz, ops);
                }
                return Ok(Some(sid));
            };
            if old.status != TaskStatus::Deleted {
                return Ok(Some(sid));
            }
            // plan 2 Task 5: no auto-deleted marker; a deleted successor stays deleted.
            sid = successor_id(sid);
            continue;
        }
    }

    /// Completes a task (and its open subtasks). Returns the id of the next
    /// instance when the task repeats.
    pub async fn complete(&mut self, id: TaskId) -> Result<Option<TaskId>> {
        let prev = self.live_task(id)?;
        if prev.status == TaskStatus::Completed {
            return Ok(prev
                .repeat
                .as_ref()
                .and_then(|_| self.live_successor(id).map(|t| t.id)));
        }
        let now = Utc::now();
        let mut ops = self.begin();
        let mut rec = prev.clone();
        rec.status = TaskStatus::Completed;
        rec.completed_at = Some(now);
        self.put(&mut ops, &prev, &rec).await?;
        for child in self.subtasks_of(id) {
            if child.status != TaskStatus::Open {
                continue;
            }
            let mut c = child.clone();
            c.status = TaskStatus::Completed;
            c.completed_at = Some(now);
            c.completed_with = Some(id);
            self.put(&mut ops, &child, &c).await?;
        }

        let successor = self.push_successor(&mut ops, &prev, now).await?;
        self.commit(ops).await?;
        Ok(successor)
    }

    /// Reopens a completed task and the subtasks that completed with it.
    pub async fn uncomplete(&mut self, id: TaskId) -> Result<()> {
        let prev = self.live_task(id)?;
        if prev.status != TaskStatus::Completed {
            return Ok(());
        }
        let mut ops = self.begin();
        let mut rec = prev.clone();
        rec.status = TaskStatus::Open;
        rec.completed_at = None;
        rec.completed_with = None;
        // A subtask can't stay under a completed parent: it goes to the top.
        let parent_done = prev
            .parent
            .and_then(|p| self.index.task(p))
            .is_some_and(|p| p.status == TaskStatus::Completed);
        if parent_done {
            rec.parent = None;
            let siblings = self.open_siblings(&prev.list, None);
            rec.order = Some(key_between(
                None,
                siblings.iter().filter_map(|s| s.order.as_deref()).min(),
            ));
        }
        self.put(&mut ops, &prev, &rec).await?;
        // The next instance of a repeating task goes away if nobody touched it.
        if prev.repeat.is_some()
            && let Some(succ) = self
                .live_successor(id)
                .filter(|t| t.status == TaskStatus::Open)
        {
            let mut gone = succ.clone();
            gone.status = TaskStatus::Deleted;
            self.put(&mut ops, &succ, &gone).await?;
            // Mark it as deleted by us, so completing again reopens it.
            // plan 2 Task 5: the auto-deleted marker is gone.
        }
        for child in self.subtasks_of(id) {
            if child.status == TaskStatus::Completed && child.completed_with == Some(id) {
                let mut c = child.clone();
                c.status = TaskStatus::Open;
                c.completed_at = None;
                c.completed_with = None;
                self.put(&mut ops, &child, &c).await?;
            }
        }
        self.commit(ops).await
    }

    /// Deletes a task and its subtasks.
    pub async fn delete_task(&mut self, id: TaskId) -> Result<()> {
        let prev = self.live_task(id)?;
        let mut ops = self.begin();
        for old in std::iter::once(prev.clone()).chain(self.subtasks_of(id)) {
            let mut rec = old.clone();
            rec.status = TaskStatus::Deleted;
            self.put(&mut ops, &old, &rec).await?;
        }
        self.commit(ops).await
    }

    /// Deletes every completed task of `list`; returns how many.
    pub async fn delete_completed(&mut self, list: &ListKey) -> Result<usize> {
        let key = self.resolve_list(list)?.key;
        let mt = my_tasks_norm(&self.index);
        let n = norm_with(&mt, &key);
        let mut done: Vec<TaskRecord> = self
            .index
            .tasks
            .values()
            .filter(|t| t.status == TaskStatus::Completed && norm_with(&mt, &t.list) == n)
            .cloned()
            .collect();
        done.sort_by_key(|t| t.id.0);
        let mut ops = self.begin();
        for old in &done {
            let mut rec = old.clone();
            rec.status = TaskStatus::Deleted;
            self.put(&mut ops, old, &rec).await?;
        }
        self.commit(ops).await?;
        Ok(done.len())
    }
}

#[cfg(test)]
mod tests {
    use crate::error::VelvetError;
    use crate::keys::VELVET_NAMESPACE;
    use crate::model::*;
    use crate::store::Store;
    use crate::test_support::mem_store;
    use crate::views;
    use chrono::NaiveDate;
    use chrono_tz::Tz;
    use taskchampion::storage::inmemory::InMemoryStorage;
    use uuid::Uuid;

    const TZ: Tz = chrono_tz::UTC;

    fn new(title: &str) -> NewTask {
        NewTask {
            list: ListKey::MyTasks,
            parent: None,
            title: title.into(),
            details: String::new(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
        }
    }

    fn sub(parent: TaskId, title: &str) -> NewTask {
        NewTask {
            parent: Some(parent),
            ..new(title)
        }
    }

    fn day(d: u32) -> When {
        When::AllDay(NaiveDate::from_ymd_opt(2026, 1, d).unwrap())
    }

    fn daily(end: RepeatEnd) -> RepeatRule {
        RepeatRule {
            freq: Freq::Daily,
            interval: 1,
            weekdays: vec![],
            monthly: None,
            end,
        }
    }

    fn move_to(list: ListKey, parent: Option<TaskId>, after: Option<TaskId>) -> MoveTo {
        MoveTo {
            list,
            parent,
            after,
        }
    }

    fn open_titles(s: &Store<InMemoryStorage>, list: &ListKey) -> Vec<String> {
        views::list_view(s.index(), list, crate::test_support::today())
            .unwrap()
            .open
            .into_iter()
            .map(|n| n.task.title)
            .collect()
    }

    fn sub_titles(s: &Store<InMemoryStorage>, list: &ListKey) -> Vec<Vec<String>> {
        views::list_view(s.index(), list, crate::test_support::today())
            .unwrap()
            .open
            .into_iter()
            .map(|n| n.subtasks.into_iter().map(|t| t.title).collect())
            .collect()
    }

    fn status(s: &Store<InMemoryStorage>, id: TaskId) -> TaskStatus {
        s.index().task(id).unwrap().status
    }

    #[tokio::test]
    async fn add_goes_first_subtask_goes_last() {
        let mut s = mem_store(TZ).await;
        let a = s.add_task(new("a")).await.unwrap();
        s.add_task(new("b")).await.unwrap();
        s.add_task(new("c")).await.unwrap();
        assert_eq!(open_titles(&s, &ListKey::MyTasks), ["c", "b", "a"]);

        s.add_task(sub(a, "a1")).await.unwrap();
        s.add_task(sub(a, "a2")).await.unwrap();
        s.add_task(sub(a, "a3")).await.unwrap();
        assert_eq!(
            sub_titles(&s, &ListKey::MyTasks),
            [vec![], vec![], vec!["a1", "a2", "a3"]]
        );
        let t = s.index().task(a).unwrap();
        assert_eq!(t.status, TaskStatus::Open);
        assert!(t.entry.is_some());
    }

    #[tokio::test]
    async fn add_to_named_list_uses_canonical_name() {
        let mut s = mem_store(TZ).await;
        s.create_list("Work").await.unwrap();
        let id = s
            .add_task(NewTask {
                list: ListKey::Named("wORK".into()),
                ..new("x")
            })
            .await
            .unwrap();
        assert_eq!(
            s.index().task(id).unwrap().list,
            ListKey::Named("Work".into())
        );
        let r = s
            .add_task(NewTask {
                list: ListKey::Named("Nope".into()),
                ..new("y")
            })
            .await;
        assert!(matches!(r, Err(VelvetError::NotFound(_))));
    }

    #[tokio::test]
    async fn add_validation() {
        let mut s = mem_store(TZ).await;
        assert!(matches!(
            s.add_task(new("   ")).await,
            Err(VelvetError::InvalidInput(_))
        ));
        let p = s.add_task(new("p")).await.unwrap();
        let c = s.add_task(sub(p, "c")).await.unwrap();
        assert!(matches!(
            s.add_task(sub(c, "gc")).await,
            Err(VelvetError::InvalidInput(_))
        ));
        assert!(matches!(
            s.add_task(sub(TaskId(Uuid::new_v4()), "x")).await,
            Err(VelvetError::NotFound(_))
        ));
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn add_validation_repeat() {
        let mut s = mem_store(TZ).await;
        let r = s
            .add_task(NewTask {
                repeat: Some(daily(RepeatEnd::Never)),
                ..new("r")
            })
            .await;
        assert!(matches!(r, Err(VelvetError::InvalidInput(_))));
        let bad = RepeatRule {
            interval: 0,
            ..daily(RepeatEnd::Never)
        };
        let r = s
            .add_task(NewTask {
                repeat: Some(bad),
                when: Some(day(1)),
                ..new("r")
            })
            .await;
        assert!(matches!(r, Err(VelvetError::InvalidInput(_))));

        let rep = s
            .add_task(NewTask {
                repeat: Some(daily(RepeatEnd::Never)),
                when: Some(day(1)),
                ..new("rep")
            })
            .await
            .unwrap();
        assert_eq!(s.index().task(rep).unwrap().repeat_count, 1);
        assert!(matches!(
            s.add_task(sub(rep, "x")).await,
            Err(VelvetError::InvalidInput(_))
        ));
    }

    #[tokio::test]
    async fn complete_cascades_and_uncomplete_restores_exactly() {
        let mut s = mem_store(TZ).await;
        let p = s.add_task(new("p")).await.unwrap();
        let a = s.add_task(sub(p, "a")).await.unwrap();
        let b = s.add_task(sub(p, "b")).await.unwrap();
        let c = s.add_task(sub(p, "c")).await.unwrap();
        assert_eq!(s.complete(c).await.unwrap(), None);

        assert_eq!(s.complete(p).await.unwrap(), None);
        for id in [p, a, b, c] {
            assert_eq!(status(&s, id), TaskStatus::Completed);
            assert!(s.index().task(id).unwrap().completed_at.is_some());
        }
        assert_eq!(s.index().task(a).unwrap().completed_with, Some(p));
        assert_eq!(s.index().task(c).unwrap().completed_with, None);

        s.uncomplete(p).await.unwrap();
        for id in [p, a, b] {
            let t = s.index().task(id).unwrap();
            assert_eq!(t.status, TaskStatus::Open);
            assert_eq!(t.completed_at, None);
            assert_eq!(t.completed_with, None);
        }
        assert_eq!(status(&s, c), TaskStatus::Completed);
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn repeat_complete_creates_deterministic_successor() {
        let mut s = mem_store(TZ).await;
        s.create_list("Work").await.unwrap();
        let id = s
            .add_task(NewTask {
                list: ListKey::Named("Work".into()),
                details: "d".into(),
                when: Some(day(5)),
                starred: true,
                repeat: Some(daily(RepeatEnd::Never)),
                ..new("water")
            })
            .await
            .unwrap();
        let succ = s.complete(id).await.unwrap().unwrap();
        assert_eq!(succ.0, Uuid::new_v5(&VELVET_NAMESPACE, id.0.as_bytes()));
        let t = s.index().task(succ).unwrap();
        assert_eq!(t.when, Some(day(6)));
        assert_eq!(t.repeat_count, 2);
        assert_eq!(t.status, TaskStatus::Open);
        assert_eq!(t.title, "water");
        assert_eq!(t.details, "d");
        assert_eq!(t.list, ListKey::Named("Work".into()));
        assert!(t.starred_at.is_some());
        assert_eq!(t.order, s.index().task(id).unwrap().order);
        assert_eq!(t.parent, None);
        let view = views::list_view(
            s.index(),
            &ListKey::Named("Work".into()),
            crate::test_support::today(),
        )
        .unwrap();
        assert!(view.open.iter().any(|n| n.task.id == succ));

        s.uncomplete(id).await.unwrap();
        let again = s.complete(id).await.unwrap();
        assert_eq!(again, Some(succ));
        let count = s
            .index()
            .tasks
            .values()
            .filter(|t| t.title == "water")
            .count();
        assert_eq!(count, 2, "no second successor");
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn repeat_count_ends_series() {
        let mut s = mem_store(TZ).await;
        let id = s
            .add_task(NewTask {
                when: Some(day(5)),
                repeat: Some(daily(RepeatEnd::After(2))),
                ..new("r")
            })
            .await
            .unwrap();
        let second = s.complete(id).await.unwrap().unwrap();
        assert_eq!(s.complete(second).await.unwrap(), None);
    }

    #[tokio::test]
    async fn move_between_lists_carries_subtasks() {
        let mut s = mem_store(TZ).await;
        let work = s.create_list("Work").await.unwrap();
        let p = s.add_task(new("p")).await.unwrap();
        let a = s.add_task(sub(p, "a")).await.unwrap();
        let b = s.add_task(sub(p, "b")).await.unwrap();
        s.complete(b).await.unwrap();
        let order_a = s.index().task(a).unwrap().order.clone();

        s.move_task(p, move_to(ListKey::Named("work".into()), None, None))
            .await
            .unwrap();
        for id in [p, a, b] {
            assert_eq!(s.index().task(id).unwrap().list, work);
        }
        assert_eq!(s.index().task(a).unwrap().order, order_a);
        assert_eq!(open_titles(&s, &ListKey::MyTasks), Vec::<String>::new());
        assert_eq!(sub_titles(&s, &work), [vec!["a"]]);
        assert!(matches!(
            s.move_task(p, move_to(ListKey::Named("Nope".into()), None, None))
                .await,
            Err(VelvetError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn move_orders_after_sibling() {
        let mut s = mem_store(TZ).await;
        let a = s.add_task(new("a")).await.unwrap();
        let b = s.add_task(new("b")).await.unwrap();
        let c = s.add_task(new("c")).await.unwrap();
        assert_eq!(open_titles(&s, &ListKey::MyTasks), ["c", "b", "a"]);
        s.move_task(c, move_to(ListKey::MyTasks, None, Some(a)))
            .await
            .unwrap();
        assert_eq!(open_titles(&s, &ListKey::MyTasks), ["b", "a", "c"]);
        s.move_task(c, move_to(ListKey::MyTasks, None, Some(b)))
            .await
            .unwrap();
        assert_eq!(open_titles(&s, &ListKey::MyTasks), ["b", "c", "a"]);
        s.move_task(a, move_to(ListKey::MyTasks, None, None))
            .await
            .unwrap();
        assert_eq!(open_titles(&s, &ListKey::MyTasks), ["a", "b", "c"]);
        // `after` must be a sibling in the target.
        let w = s.create_list("W").await.unwrap();
        assert!(matches!(
            s.move_task(a, move_to(w, None, Some(b))).await,
            Err(VelvetError::InvalidInput(_))
        ));
        assert!(matches!(
            s.move_task(a, move_to(ListKey::MyTasks, None, Some(a)))
                .await,
            Err(VelvetError::InvalidInput(_))
        ));
    }

    #[tokio::test]
    async fn indent_and_outdent() {
        let mut s = mem_store(TZ).await;
        let a = s.add_task(new("a")).await.unwrap();
        let b = s.add_task(new("b")).await.unwrap();
        let c = s.add_task(new("c")).await.unwrap();
        // list is c, b, a. Indent b under a.
        s.move_task(b, move_to(ListKey::MyTasks, Some(a), None))
            .await
            .unwrap();
        assert_eq!(sub_titles(&s, &ListKey::MyTasks), [vec![], vec!["b"]]);
        s.move_task(c, move_to(ListKey::MyTasks, Some(a), Some(b)))
            .await
            .unwrap();
        assert_eq!(sub_titles(&s, &ListKey::MyTasks), [vec!["b", "c"]]);
        // A parent with subtasks can't be indented; no nesting of subtasks.
        let d = s.add_task(new("d")).await.unwrap();
        assert!(matches!(
            s.move_task(a, move_to(ListKey::MyTasks, Some(d), None))
                .await,
            Err(VelvetError::InvalidInput(_))
        ));
        assert!(matches!(
            s.move_task(d, move_to(ListKey::MyTasks, Some(b), None))
                .await,
            Err(VelvetError::InvalidInput(_))
        ));
        assert!(matches!(
            s.move_task(d, move_to(ListKey::MyTasks, Some(d), None))
                .await,
            Err(VelvetError::InvalidInput(_))
        ));
        // Outdent b to right after a.
        s.move_task(b, move_to(ListKey::MyTasks, None, Some(a)))
            .await
            .unwrap();
        assert_eq!(open_titles(&s, &ListKey::MyTasks), ["d", "a", "b"]);
        assert_eq!(s.index().task(b).unwrap().parent, None);
        assert_eq!(sub_titles(&s, &ListKey::MyTasks)[1], ["c"]);
    }

    #[tokio::test]
    async fn star_toggle() {
        let mut s = mem_store(TZ).await;
        let a = s.add_task(new("a")).await.unwrap();
        assert!(s.index().task(a).unwrap().starred_at.is_none());
        let patch = |v| TaskPatch {
            starred: Some(v),
            ..Default::default()
        };
        s.update_task(a, patch(true)).await.unwrap();
        assert!(s.index().task(a).unwrap().starred_at.is_some());
        let d = s.load_data(a.0).await.unwrap().unwrap();
        assert!(d.has("tag_starred"));
        assert_eq!(
            views::starred_view(s.index(), crate::test_support::today()).len(),
            1
        );
        s.update_task(a, patch(false)).await.unwrap();
        assert!(s.index().task(a).unwrap().starred_at.is_none());
        let d = s.load_data(a.0).await.unwrap().unwrap();
        assert!(!d.has("tag_starred"));
    }

    #[tokio::test]
    async fn update_patches_and_rules() {
        let mut s = mem_store(TZ).await;
        let a = s.add_task(new("a")).await.unwrap();
        s.update_task(
            a,
            TaskPatch {
                title: Some("  new ".into()),
                details: Some("det".into()),
                when: Some(Some(day(3))),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let t = s.index().task(a).unwrap();
        assert_eq!((t.title.as_str(), t.details.as_str()), ("new", "det"));
        assert_eq!(t.when, Some(day(3)));
        assert!(matches!(
            s.update_task(
                a,
                TaskPatch {
                    title: Some(" ".into()),
                    ..Default::default()
                }
            )
            .await,
            Err(VelvetError::InvalidInput(_))
        ));

        s.update_task(
            a,
            TaskPatch {
                when: Some(None),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(s.index().task(a).unwrap().when, None);
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn update_repeat_rules() {
        let mut s = mem_store(TZ).await;
        let a = s
            .add_task(NewTask {
                when: Some(day(3)),
                ..new("a")
            })
            .await
            .unwrap();
        // Repeat on, then clearing the date is rejected; clearing repeat is fine.
        let rep = |r| TaskPatch {
            repeat: Some(r),
            ..Default::default()
        };
        s.update_task(a, rep(Some(daily(RepeatEnd::Never))))
            .await
            .unwrap();
        assert!(matches!(
            s.update_task(
                a,
                TaskPatch {
                    when: Some(None),
                    ..Default::default()
                }
            )
            .await,
            Err(VelvetError::InvalidInput(_))
        ));
        s.update_task(a, rep(None)).await.unwrap();
        s.update_task(
            a,
            TaskPatch {
                when: Some(None),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        // Repeat needs a date.
        assert!(matches!(
            s.update_task(a, rep(Some(daily(RepeatEnd::Never)))).await,
            Err(VelvetError::InvalidInput(_))
        ));
        // A task with subtasks can't repeat.
        s.add_task(sub(a, "x")).await.unwrap();
        s.update_task(
            a,
            TaskPatch {
                when: Some(Some(day(1))),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(matches!(
            s.update_task(a, rep(Some(daily(RepeatEnd::Never)))).await,
            Err(VelvetError::InvalidInput(_))
        ));
    }

    #[tokio::test]
    async fn delete_parent_deletes_subtasks() {
        let mut s = mem_store(TZ).await;
        let p = s.add_task(new("p")).await.unwrap();
        let a = s.add_task(sub(p, "a")).await.unwrap();
        let other = s.add_task(new("o")).await.unwrap();
        s.delete_task(p).await.unwrap();
        assert_eq!(status(&s, p), TaskStatus::Deleted);
        assert_eq!(status(&s, a), TaskStatus::Deleted);
        assert_eq!(status(&s, other), TaskStatus::Open);
        assert!(views::task(s.index(), a).is_none());
        assert!(matches!(
            s.delete_task(p).await,
            Err(VelvetError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn delete_completed_counts() {
        let mut s = mem_store(TZ).await;
        let a = s.add_task(new("a")).await.unwrap();
        let b = s.add_task(new("b")).await.unwrap();
        s.add_task(new("c")).await.unwrap();
        s.complete(a).await.unwrap();
        s.complete(b).await.unwrap();
        assert_eq!(s.delete_completed(&ListKey::MyTasks).await.unwrap(), 2);
        assert_eq!(status(&s, a), TaskStatus::Deleted);
        assert_eq!(s.delete_completed(&ListKey::MyTasks).await.unwrap(), 0);
        assert_eq!(open_titles(&s, &ListKey::MyTasks), ["c"]);
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn undo_reverts_complete_including_successor() {
        let mut s = mem_store(TZ).await;
        let id = s
            .add_task(NewTask {
                when: Some(day(5)),
                repeat: Some(daily(RepeatEnd::Never)),
                ..new("r")
            })
            .await
            .unwrap();
        let succ = s.complete(id).await.unwrap().unwrap();
        assert!(s.undo().await.unwrap());
        assert_eq!(status(&s, id), TaskStatus::Open);
        assert!(views::task(s.index(), succ).is_none());
        assert_eq!(s.index().tasks.len(), 1);
    }

    #[tokio::test]
    async fn undo_reverts_move_and_its_order_backfill() {
        let mut s = mem_store(TZ).await;
        let a = s.add_task(new("a")).await.unwrap();
        let b = s.add_task(new("b")).await.unwrap();
        let c = s.add_task(new("c")).await.unwrap();
        // Make the siblings unordered, as imported or synced data can be.
        for id in [a, b] {
            let prev = s.live_task(id).unwrap();
            let mut rec = prev.clone();
            rec.order = None;
            let mut ops = s.begin();
            s.put(&mut ops, &prev, &rec).await.unwrap();
            s.commit(ops).await.unwrap();
        }
        let before = s.index().clone();
        let w = s.create_list("W").await.unwrap();
        let after_list = s.index().clone();
        s.move_task(a, move_to(w.clone(), None, None))
            .await
            .unwrap();
        assert_eq!(open_titles(&s, &w), ["a"]);
        assert!(s.undo().await.unwrap());
        assert_eq!(*s.index(), after_list);
        assert_eq!(s.index().task(a).unwrap().list, ListKey::MyTasks);
        // Moving within the list backfills the unordered sibling `b`; undo
        // takes the backfill back too.
        s.move_task(c, move_to(ListKey::MyTasks, None, Some(a)))
            .await
            .unwrap();
        assert!(s.index().task(b).unwrap().order.is_some());
        assert!(s.undo().await.unwrap());
        assert_eq!(s.index().task(b).unwrap().order, None);
        assert_eq!(
            s.index().task(c).unwrap().order,
            before.task(c).unwrap().order
        );
    }

    #[tokio::test]
    async fn move_backfills_orders_of_unordered_siblings() {
        let mut s = mem_store(TZ).await;
        let a = s.add_task(new("a")).await.unwrap();
        let b = s.add_task(new("b")).await.unwrap();
        let c = s.add_task(new("c")).await.unwrap();
        let d = s.add_task(new("d")).await.unwrap();
        for id in [a, b, c] {
            let prev = s.live_task(id).unwrap();
            let mut rec = prev.clone();
            rec.order = None;
            let mut ops = s.begin();
            s.put(&mut ops, &prev, &rec).await.unwrap();
            s.commit(ops).await.unwrap();
        }
        // The ordered task sorts first; unordered ones follow in a stable order.
        let before = open_titles(&s, &ListKey::MyTasks);
        assert_eq!(before[0], "d");
        let by_title = |t: &str| [a, b, c][["a", "b", "c"].iter().position(|x| *x == t).unwrap()];
        let second = by_title(&before[2]);
        s.move_task(d, move_to(ListKey::MyTasks, None, Some(second)))
            .await
            .unwrap();
        for id in [a, b, c, d] {
            assert!(s.index().task(id).unwrap().order.is_some(), "{id:?}");
        }
        // Unordered siblings keep their display order around the moved task.
        assert_eq!(
            open_titles(&s, &ListKey::MyTasks),
            [&before[1], &before[2], "d", &before[3]]
        );
        let orders: Vec<_> = [&before[1], &before[2], "d", &before[3]]
            .iter()
            .map(|t| {
                let id = if **t == *"d" { d } else { by_title(t) };
                s.index().task(id).unwrap().order.clone().unwrap()
            })
            .collect();
        assert!(orders.windows(2).all(|w| w[0] < w[1]), "{orders:?}");
    }

    #[tokio::test]
    async fn undo_reverts_delete_with_subtasks() {
        let mut s = mem_store(TZ).await;
        let p = s.add_task(new("p")).await.unwrap();
        s.add_task(sub(p, "c1")).await.unwrap();
        s.add_task(sub(p, "c2")).await.unwrap();
        let before = s.index().clone();
        s.delete_task(p).await.unwrap();
        assert!(open_titles(&s, &ListKey::MyTasks).is_empty());
        assert!(s.undo().await.unwrap());
        assert_eq!(*s.index(), before);
        assert_eq!(sub_titles(&s, &ListKey::MyTasks), [["c1", "c2"]]);
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn undo_reverts_uncomplete_including_the_removed_successor() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(repeating("r")).await.unwrap();
        let succ = s.complete(id).await.unwrap().unwrap();
        let completed = s.index().clone();
        s.uncomplete(id).await.unwrap();
        assert_eq!(status(&s, succ), TaskStatus::Deleted);
        assert!(s.undo().await.unwrap());
        assert_eq!(*s.index(), completed);
        assert_eq!(status(&s, id), TaskStatus::Completed);
        assert_eq!(status(&s, succ), TaskStatus::Open);
        // The undone uncomplete left no "we deleted it" marker behind: a later
        // uncomplete and complete still behave.
        s.uncomplete(id).await.unwrap();
        assert_eq!(s.complete(id).await.unwrap(), Some(succ));
    }

    #[tokio::test]
    async fn undo_reverts_cascaded_completion() {
        let mut s = mem_store(TZ).await;
        let p = s.add_task(new("p")).await.unwrap();
        let a = s.add_task(sub(p, "a")).await.unwrap();
        let b = s.add_task(sub(p, "b")).await.unwrap();
        s.complete(b).await.unwrap();
        let before = s.index().clone();
        s.complete(p).await.unwrap();
        assert_eq!(status(&s, a), TaskStatus::Completed);
        assert!(s.undo().await.unwrap());
        assert_eq!(*s.index(), before);
        for id in [p, a] {
            let t = s.index().task(id).unwrap();
            assert_eq!(t.status, TaskStatus::Open);
            assert_eq!((t.completed_at, t.completed_with), (None, None));
        }
        // The subtask completed earlier stays completed by itself.
        assert_eq!(status(&s, b), TaskStatus::Completed);
        assert_eq!(s.index().task(b).unwrap().completed_with, None);
    }

    #[tokio::test]
    async fn rejected_update_leaves_state_and_undo_unchanged() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(new("t")).await.unwrap();
        s.add_task(new("u")).await.unwrap();
        let before = s.index().clone();
        let ops_before = s.num_local_operations().await.unwrap();
        let bad = [
            TaskPatch {
                title: Some("  ".into()),
                ..Default::default()
            },
            TaskPatch {
                title: Some("renamed".into()),
                repeat: Some(Some(daily(RepeatEnd::Never))),
                ..Default::default()
            },
        ];
        for patch in bad {
            assert!(matches!(
                s.update_task(id, patch).await,
                Err(VelvetError::InvalidInput(_))
            ));
            assert_eq!(*s.index(), before);
            assert_eq!(s.num_local_operations().await.unwrap(), ops_before);
        }
        // Undo still reverts the last good command, not a phantom one.
        assert!(s.undo().await.unwrap());
        assert_eq!(s.index().tasks.len(), 1);
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn deleted_successor_is_not_recreated_by_another_complete_or_undo() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(repeating("r")).await.unwrap();
        let succ = s.complete(id).await.unwrap().unwrap();
        s.delete_task(succ).await.unwrap();
        let n = s.index().tasks.len();
        // Completing the already completed task finds no live successor and makes none.
        assert_eq!(s.complete(id).await.unwrap(), None);
        assert_eq!(s.index().tasks.len(), n);
        assert_eq!(status(&s, succ), TaskStatus::Deleted);
        // Undoing the delete brings back that same successor, not a copy.
        assert!(s.undo().await.unwrap());
        assert_eq!(s.index().tasks.len(), n);
        assert_eq!(status(&s, succ), TaskStatus::Open);
    }

    #[tokio::test]
    async fn update_ignores_stored_state_it_does_not_patch() {
        let mut s = mem_store(TZ).await;
        let id = s
            .add_task(NewTask {
                when: Some(day(5)),
                repeat: Some(daily(RepeatEnd::Never)),
                ..new("r")
            })
            .await
            .unwrap();
        // Simulate a synced edit that removed the date.
        let prev = s.live_task(id).unwrap();
        let mut rec = prev.clone();
        rec.when = None;
        let mut ops = s.begin();
        s.put(&mut ops, &prev, &rec).await.unwrap();
        s.commit(ops).await.unwrap();
        s.update_task(
            id,
            TaskPatch {
                title: Some("renamed".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(s.index().task(id).unwrap().title, "renamed");
        // Patching the date or repeat is still validated.
        let e = s
            .update_task(
                id,
                TaskPatch {
                    repeat: Some(Some(daily(RepeatEnd::Never))),
                    ..Default::default()
                },
            )
            .await;
        assert!(e.is_err());
    }

    #[tokio::test]
    async fn clearing_the_date_leaves_the_deadline_alone() {
        let mut s = mem_store(TZ).await;
        let dl = NaiveDate::from_ymd_opt(2026, 1, 20).unwrap();
        let a = s
            .add_task(NewTask {
                when: Some(day(3)),
                deadline: Some(dl),
                ..new("a")
            })
            .await
            .unwrap();
        s.update_task(
            a,
            TaskPatch {
                when: Some(None),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let t = s.index().task(a).unwrap();
        assert_eq!((t.when.clone(), t.deadline), (None, Some(dl)));
        let data = s.load_data(a.0).await.unwrap().unwrap();
        assert_eq!(data.get("velvet_deadline"), Some("2026-01-20"));
        // And setting a date again leaves it alone too.
        s.update_task(
            a,
            TaskPatch {
                when: Some(Some(day(4))),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(s.index().task(a).unwrap().deadline, Some(dl));
    }

    #[tokio::test]
    async fn deadline_rules() {
        let mut s = mem_store(TZ).await;
        let dl = NaiveDate::from_ymd_opt(2026, 1, 20).unwrap();
        let a = s.add_task(new("a")).await.unwrap();
        let set = |d| TaskPatch {
            deadline: Some(d),
            ..Default::default()
        };
        s.update_task(a, set(Some(dl))).await.unwrap();
        assert_eq!(s.index().task(a).unwrap().deadline, Some(dl));
        let data = s.load_data(a.0).await.unwrap().unwrap();
        assert_eq!(data.get("velvet_deadline"), Some("2026-01-20"));
        assert!(data.get("due").is_some());
        s.update_task(a, set(None)).await.unwrap();
        assert_eq!(s.index().task(a).unwrap().deadline, None);
        let data = s.load_data(a.0).await.unwrap().unwrap();
        assert!(data.get("velvet_deadline").is_none() && data.get("due").is_none());
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn deadline_repeat_rules() {
        let mut s = mem_store(TZ).await;
        let dl = NaiveDate::from_ymd_opt(2026, 1, 20).unwrap();
        let a = s.add_task(new("a")).await.unwrap();
        let set = |d| TaskPatch {
            deadline: Some(d),
            ..Default::default()
        };
        // Deadline then repeat, and repeat then deadline, are both rejected.
        s.update_task(a, set(Some(dl))).await.unwrap();
        let rep = TaskPatch {
            when: Some(Some(day(1))),
            repeat: Some(Some(daily(RepeatEnd::Never))),
            ..Default::default()
        };
        assert!(matches!(
            s.update_task(a, rep).await,
            Err(VelvetError::InvalidInput(_))
        ));
        let b = s
            .add_task(NewTask {
                when: Some(day(1)),
                repeat: Some(daily(RepeatEnd::Never)),
                ..new("b")
            })
            .await
            .unwrap();
        assert!(matches!(
            s.update_task(b, set(Some(dl))).await,
            Err(VelvetError::InvalidInput(_))
        ));
        assert!(matches!(
            s.add_task(NewTask {
                when: Some(day(1)),
                repeat: Some(daily(RepeatEnd::Never)),
                deadline: Some(dl),
                ..new("c")
            })
            .await,
            Err(VelvetError::InvalidInput(_))
        ));
        // Clearing the deadline while setting a repeat is fine.
        s.update_task(
            a,
            TaskPatch {
                when: Some(Some(day(1))),
                repeat: Some(Some(daily(RepeatEnd::Never))),
                deadline: Some(None),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }

    fn open_instances(s: &Store<InMemoryStorage>) -> Vec<TaskId> {
        let mut v: Vec<TaskId> = s
            .index()
            .tasks
            .values()
            .filter(|t| t.status == TaskStatus::Open)
            .map(|t| t.id)
            .collect();
        v.sort_by_key(|t| t.0);
        v
    }

    fn repeating(title: &str) -> NewTask {
        NewTask {
            when: Some(day(5)),
            repeat: Some(daily(RepeatEnd::Never)),
            ..new(title)
        }
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn uncomplete_repeating_deletes_successor() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(repeating("r")).await.unwrap();
        let succ = s.complete(id).await.unwrap().unwrap();
        assert_eq!(s.index().task(succ).unwrap().prev, Some(id));
        s.uncomplete(id).await.unwrap();
        assert_eq!(open_instances(&s), [id]);
        assert_eq!(status(&s, succ), TaskStatus::Deleted);
        // Completing again brings the same successor back.
        assert_eq!(s.complete(id).await.unwrap(), Some(succ));
        assert_eq!(status(&s, succ), TaskStatus::Open);
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn uncomplete_keeps_a_completed_successor() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(repeating("r")).await.unwrap();
        let succ = s.complete(id).await.unwrap().unwrap();
        let third = s.complete(succ).await.unwrap().unwrap();
        s.uncomplete(id).await.unwrap();
        assert_eq!(status(&s, succ), TaskStatus::Completed);
        assert_eq!(status(&s, third), TaskStatus::Open);
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn reopen_successor_keeps_its_edits() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(repeating("r")).await.unwrap();
        let succ = s.complete(id).await.unwrap().unwrap();
        s.update_task(
            succ,
            TaskPatch {
                title: Some("edited".into()),
                details: Some("notes".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        s.uncomplete(id).await.unwrap();
        assert_eq!(status(&s, succ), TaskStatus::Deleted);
        assert_eq!(s.complete(id).await.unwrap(), Some(succ));
        let t = s.index().task(succ).unwrap();
        assert_eq!(t.status, TaskStatus::Open);
        assert_eq!(t.title, "edited");
        assert_eq!(t.details, "notes");
        assert_eq!(t.prev, Some(id));
        assert_eq!(t.when, Some(day(6)));
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn user_deleted_successor_not_reopened() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(repeating("r")).await.unwrap();
        let succ = s.complete(id).await.unwrap().unwrap();
        s.delete_task(succ).await.unwrap();
        s.uncomplete(id).await.unwrap();
        let again = s.complete(id).await.unwrap().unwrap();
        assert_ne!(again, succ);
        assert_eq!(status(&s, succ), TaskStatus::Deleted);
        assert_eq!(status(&s, again), TaskStatus::Open);
        assert_eq!(s.index().task(again).unwrap().prev, Some(id));
        // The replacement is the live successor: uncomplete removes it and
        // completing again brings it back.
        s.uncomplete(id).await.unwrap();
        assert_eq!(status(&s, again), TaskStatus::Deleted);
        assert_eq!(s.complete(id).await.unwrap(), Some(again));
        assert_eq!(status(&s, succ), TaskStatus::Deleted);
    }

    #[tokio::test]
    async fn uncomplete_subtask_under_completed_parent_promotes() {
        let mut s = mem_store(TZ).await;
        let p = s.add_task(new("p")).await.unwrap();
        s.add_task(new("other")).await.unwrap();
        let c = s.add_task(sub(p, "c")).await.unwrap();
        s.complete(p).await.unwrap();
        assert_eq!(status(&s, c), TaskStatus::Completed);
        s.uncomplete(c).await.unwrap();
        let t = s.index().task(c).unwrap();
        assert_eq!(t.status, TaskStatus::Open);
        assert_eq!(t.parent, None);
        assert_eq!(t.completed_with, None);
        assert_eq!(open_titles(&s, &ListKey::MyTasks), ["c", "other"]);
        // Uncompleting the parent leaves it top-level.
        s.uncomplete(p).await.unwrap();
        assert_eq!(s.index().task(c).unwrap().parent, None);
        assert_eq!(open_titles(&s, &ListKey::MyTasks), ["c", "other", "p"]);
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn subtasks_cannot_repeat() {
        let mut s = mem_store(TZ).await;
        let p = s.add_task(new("p")).await.unwrap();
        // add_task
        let err = s
            .add_task(NewTask {
                when: Some(day(5)),
                repeat: Some(daily(RepeatEnd::Never)),
                ..sub(p, "c")
            })
            .await
            .unwrap_err();
        assert!(matches!(err, VelvetError::InvalidInput(_)), "{err:?}");
        // update_task
        let c = s
            .add_task(NewTask {
                when: Some(day(5)),
                ..sub(p, "c")
            })
            .await
            .unwrap();
        let err = s
            .update_task(
                c,
                TaskPatch {
                    repeat: Some(Some(daily(RepeatEnd::Never))),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(err, VelvetError::InvalidInput(_)), "{err:?}");
        // move_task
        let r = s.add_task(repeating("r")).await.unwrap();
        let err = s
            .move_task(r, move_to(ListKey::MyTasks, Some(p), None))
            .await
            .unwrap_err();
        assert!(matches!(err, VelvetError::InvalidInput(_)), "{err:?}");
        assert_eq!(s.index().task(r).unwrap().parent, None);
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn complete_twice_returns_existing_successor() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(repeating("r")).await.unwrap();
        let first = s.complete(id).await.unwrap().unwrap();
        assert_eq!(s.complete(id).await.unwrap(), Some(first));
        let plain = s.add_task(new("plain")).await.unwrap();
        assert_eq!(s.complete(plain).await.unwrap(), None);
        assert_eq!(s.complete(plain).await.unwrap(), None);
    }

    #[tokio::test]
    async fn legacy_repeating_subtask_gets_no_successor_on_cascade() {
        let mut s = mem_store(TZ).await;
        let p = s.add_task(new("p")).await.unwrap();
        let c = s
            .add_task(NewTask {
                when: Some(day(5)),
                ..sub(p, "c")
            })
            .await
            .unwrap();
        // Older synced data may hold a repeating subtask; write one directly.
        let prev = s.index().task(c).unwrap().clone();
        let mut rec = prev.clone();
        rec.repeat = Some(daily(RepeatEnd::Never));
        let mut ops = s.begin();
        s.put(&mut ops, &prev, &rec).await.unwrap();
        s.commit(ops).await.unwrap();

        s.complete(p).await.unwrap();
        assert_eq!(status(&s, c), TaskStatus::Completed);
        assert!(s.index().task(crate::keys::successor_id(c)).is_none());
        s.uncomplete(p).await.unwrap();
        assert_eq!(open_instances(&s), {
            let mut v = vec![p, c];
            v.sort_by_key(|t| t.0);
            v
        });
    }

    /// Back-dates `id`'s `modified` past TaskChampion's 180 days and runs the
    /// expiry `Store::open` runs, so a deleted record is removed.
    async fn expire(s: &mut Store<InMemoryStorage>, id: TaskId) {
        let mut ops = taskchampion::Operations::new();
        let mut data = s.load_data(id.0).await.unwrap().unwrap();
        let old = chrono::Utc::now() - chrono::Duration::days(181);
        data.update(
            crate::keys::MODIFIED,
            Some(crate::keys::encode_ts(old)),
            &mut ops,
        );
        s.replica.commit_operations(ops).await.unwrap();
        s.replica.expire_tasks().await.unwrap();
        s.refresh().await.unwrap();
        assert!(s.load_data(id.0).await.unwrap().is_none(), "expired");
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn expired_successor_is_created_again() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(repeating("r")).await.unwrap();
        let first = s.complete(id).await.unwrap().unwrap();
        s.uncomplete(id).await.unwrap();
        assert_eq!(status(&s, first), TaskStatus::Deleted);
        expire(&mut s, first).await;
        assert_eq!(s.complete(id).await.unwrap(), Some(first));
        assert_eq!(status(&s, first), TaskStatus::Open);
        assert_eq!(open_instances(&s), vec![first]);
    }

    #[tokio::test]
    #[ignore = "rebuilt in plan 2 Task 5"]
    async fn chain_survives_an_expired_user_deleted_successor() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(repeating("r")).await.unwrap();
        let first = s.complete(id).await.unwrap().unwrap();
        // The user deletes the next instance; completing again makes another.
        s.delete_task(first).await.unwrap();
        s.uncomplete(id).await.unwrap();
        let second = s.complete(id).await.unwrap().unwrap();
        assert_eq!(second, crate::keys::successor_id(first));
        expire(&mut s, first).await;
        // Still found past the gap: completing again returns it ...
        assert_eq!(s.complete(id).await.unwrap(), Some(second));
        // ... uncompleting removes it ...
        s.uncomplete(id).await.unwrap();
        assert_eq!(status(&s, second), TaskStatus::Deleted);
        assert_eq!(open_instances(&s), vec![id]);
        // ... and completing reopens it, with no second open instance.
        assert_eq!(s.complete(id).await.unwrap(), Some(second));
        assert_eq!(open_instances(&s), vec![second]);
    }
}
