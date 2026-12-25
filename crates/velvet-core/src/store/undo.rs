//! Undo. The store remembers its last commands, so that the newest can be
//! undone after it has synced too: by writing its reverse as ordinary changes.

use super::lists::norm;
use super::{STAMP_ONE_BY_ONE, Store};
use crate::error::Result;
use crate::index::Index;
use crate::keys::{KIND, KIND_LIST, LIST_NAME, MODIFIED, PROJECT, STATUS};
use crate::model::{ListKey, TaskId, TaskStatus};
use crate::record::{Record, parse_record, write_list_fields, write_task_fields};
use std::collections::{BTreeMap, HashMap, VecDeque};
use taskchampion::storage::Storage;
use taskchampion::{Operation, Operations, TaskData};
use uuid::Uuid;

/// How many commands can be undone.
pub(super) const UNDO_STEPS: usize = 20;

/// What `undo` can revert, newest last.
pub(super) struct History {
    steps: VecDeque<Step>,
    /// With no steps left, TaskChampion's log says what to undo: the commands
    /// from before this store was opened. False once the log may hold a
    /// command that was dropped from the steps or undone by its reverse.
    from_log: bool,
}

#[derive(Clone)]
pub(super) enum Step {
    Command {
        /// As committed, undo point and `modified` included.
        ops: Operations,
        /// A sync has started since, so the server may have it.
        maybe_sent: bool,
        /// The list records it created for lists without tasks.
        empty_lists: Vec<Uuid>,
        /// The deleted tasks it brought back.
        revived: Vec<Revived>,
    },
    /// Only enough to find it in the log: an import can hold thousands of
    /// records, so it can't be undone once it has synced.
    Import {
        first: Option<Operation>,
        count: usize,
    },
    /// A command that changed nothing, though the apps offer Undo after it:
    /// that Undo must not revert the command before. It isn't in the log.
    Nothing,
}

/// A deleted task the step brought back (the next one of a repeat). `ops` hold
/// only the fields that differed, so the rest is kept here.
#[derive(Clone)]
pub(super) struct Revived {
    uuid: Uuid,
    /// The whole record after the step, without `modified`.
    props: BTreeMap<String, String>,
    /// Its subtasks then, deleted ones aside.
    subtasks: Vec<TaskId>,
}

impl Step {
    pub(super) fn import(ops: &Operations) -> Step {
        Step::Import {
            first: first_change(ops).cloned(),
            count: ops.len(),
        }
    }
}

impl History {
    pub(super) fn new() -> History {
        History {
            steps: VecDeque::new(),
            from_log: true,
        }
    }

    pub(super) fn add(&mut self, step: Step) {
        self.steps.push_back(step);
        if self.steps.len() > UNDO_STEPS {
            self.steps.pop_front();
            self.from_log = false;
        }
    }

    /// A sync is about to start. Even if it fails, what it sent may have
    /// arrived.
    pub(super) fn sync_starts(&mut self) {
        for step in &mut self.steps {
            if let Step::Command { maybe_sent, .. } = step {
                *maybe_sent = true;
            }
        }
    }

    fn forget(&mut self) {
        self.steps.clear();
        self.from_log = false;
    }
}

/// What a step did to one record, `modified` aside.
#[derive(Default)]
struct Change<'a> {
    created: bool,
    /// Each property it set: the value before the step, and after it.
    props: BTreeMap<&'a str, (Option<&'a str>, Option<&'a str>)>,
}

/// What `ops` did to each record. `None` if they removed one.
fn changes(ops: &Operations) -> Option<BTreeMap<Uuid, Change<'_>>> {
    let mut changes: BTreeMap<Uuid, Change> = BTreeMap::new();
    for op in ops {
        match op {
            Operation::Create { uuid } => changes.entry(*uuid).or_default().created = true,
            Operation::Update {
                uuid,
                property,
                old_value,
                value,
                ..
            } if property != MODIFIED => {
                let props = &mut changes.entry(*uuid).or_default().props;
                props
                    .entry(property)
                    .or_insert((old_value.as_deref(), None))
                    .1 = value.as_deref();
            }
            Operation::Delete { .. } => return None,
            Operation::Update { .. } | Operation::UndoPoint => {}
        }
    }
    Some(changes)
}

pub(super) fn first_change(ops: &Operations) -> Option<&Operation> {
    ops.iter().find(|o| !o.is_undo_point())
}

/// The properties of a stored record, without `modified`.
fn props_of(data: &TaskData) -> BTreeMap<String, String> {
    data.iter()
        .filter(|(key, _)| *key != MODIFIED)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Whether the list `name` has a task that isn't deleted.
fn has_tasks(index: &Index, name: &str) -> bool {
    let want = norm(name);
    index.tasks.values().any(|t| {
        t.status != TaskStatus::Deleted && matches!(&t.list, ListKey::Named(n) if norm(n) == want)
    })
}

/// The list records `ops` create for lists that have no tasks in `index` and
/// get none from `ops` (renaming a list without a record moves its tasks).
fn empty_lists(ops: &Operations, index: &Index) -> Vec<Uuid> {
    let Some(changes) = changes(ops) else {
        return Vec::new();
    };
    let set = |c: &Change, key: &str| c.props.get(key).and_then(|(_, v)| v.map(String::from));
    let gets_tasks = |name: &str| {
        changes
            .values()
            .filter_map(|c| set(c, PROJECT))
            .any(|p| norm(&p) == norm(name))
    };
    changes
        .iter()
        .filter(|(_, c)| c.created && set(c, KIND).as_deref() == Some(KIND_LIST))
        .filter(|(_, c)| {
            let name = set(c, LIST_NAME).unwrap_or_default();
            !has_tasks(index, &name) && !gets_tasks(&name)
        })
        .map(|(uuid, _)| *uuid)
        .collect()
}

impl<S: Storage> Store<S> {
    /// The step for the command `ops`, which is about to be committed.
    pub(super) async fn command_step(&mut self, ops: &Operations) -> Result<Step> {
        Ok(Step::Command {
            ops: ops.clone(),
            maybe_sent: false,
            empty_lists: empty_lists(ops, &self.index),
            revived: self.revived_by(ops).await?,
        })
    }

    /// The deleted tasks `ops` bring back, as they will be after the commit.
    async fn revived_by(&mut self, ops: &Operations) -> Result<Vec<Revived>> {
        let mut revived = Vec::new();
        for (uuid, change) in changes(ops).unwrap_or_default() {
            let status = change.props.get(STATUS);
            if !status.is_some_and(|(before, after)| {
                *before == Some("deleted") && *after != Some("deleted")
            }) {
                continue;
            }
            let Some(data) = self.load_data(uuid).await? else {
                continue;
            };
            let mut props = props_of(&data);
            for (key, (_, after)) in change.props {
                match after {
                    Some(value) => props.insert(key.to_string(), value.to_string()),
                    None => props.remove(key),
                };
            }
            let subtasks = self.subtasks_of(TaskId(uuid));
            revived.push(Revived {
                uuid,
                props,
                subtasks: subtasks.into_iter().map(|t| t.id).collect(),
            });
        }
        Ok(revived)
    }

    /// Reverts the most recent command, whether or not it has synced; repeated,
    /// up to the last 20. An import reverts only until it syncs.
    /// After a restart, only commands that haven't synced are left to undo.
    ///
    /// Returns `false` when nothing was reverted: there is nothing to undo, or
    /// the command changed nothing, or something it wrote has changed since.
    /// The last also forgets every earlier command, so that trying again
    /// doesn't revert an older one.
    pub async fn undo(&mut self) -> Result<bool> {
        self.ensure_writable()?;
        // It stays in the history until it is reverted, in case that fails.
        let undone = match self.history.steps.back().cloned() {
            Some(Step::Nothing) => {
                self.history.steps.pop_back();
                false
            }
            Some(step) => {
                let undone = self.revert(step).await?;
                if undone {
                    self.history.steps.pop_back();
                } else {
                    self.history.forget();
                }
                undone
            }
            None if self.history.from_log => {
                let ops = self.replica.get_undo_operations().await?;
                self.remove_from_log(ops).await?
            }
            None => false,
        };
        if undone && let Err(e) = self.refresh().await {
            // The caller sees a failure: trying again must not revert an
            // older command.
            self.history.forget();
            return Err(e);
        }
        Ok(undone)
    }

    /// Reverts `step`. Returns `false`, with nothing written, if it can't.
    async fn revert(&mut self, step: Step) -> Result<bool> {
        match step {
            Step::Nothing => Ok(false),
            Step::Import { first, count } => {
                let logged = self.replica.get_undo_operations().await?;
                if logged.len() != count || first_change(&logged) != first.as_ref() {
                    return Ok(false);
                }
                self.remove_from_log(logged).await
            }
            Step::Command {
                ops,
                maybe_sent,
                empty_lists,
                revived,
            } => {
                if !maybe_sent {
                    let logged = self.replica.get_undo_operations().await?;
                    if ops == logged {
                        return self.remove_from_log(logged).await;
                    }
                }
                self.write_reverse(&ops, &empty_lists, &revived).await
            }
        }
    }

    /// Takes `ops`, the newest in the log, back out of it, so that they are
    /// never sent.
    async fn remove_from_log(&mut self, ops: Operations) -> Result<bool> {
        // Without an undo point the operations are merely "everything since the
        // last sync", which includes setup such as creating the meta record.
        // Only undo points (such as the one after blanking old deleted tasks)
        // means nothing of the user's is left to undo.
        if !ops.iter().any(Operation::is_undo_point) || first_change(&ops).is_none() {
            return Ok(false);
        }
        Ok(self.replica.commit_reversed_operations(ops).await?)
    }

    /// Commits the reverse of `step` as new changes. Returns `false`, with
    /// nothing written, if what the step wrote isn't all there any more.
    async fn write_reverse(
        &mut self,
        step: &Operations,
        empty_lists: &[Uuid],
        revived: &[Revived],
    ) -> Result<bool> {
        let Some(changes) = changes(step) else {
            return Ok(false);
        };
        // A sync may have stored changes and stopped before the index had them.
        self.refresh().await?;
        self.ensure_writable()?;
        let mut stored = self.load_changed(&changes).await?;
        if !self.unchanged_since(&changes, empty_lists, revived, &stored) {
            return Ok(false);
        }
        let now = self.now();
        let mut ops = Operations::new();
        for (uuid, change) in &changes {
            let Some(data) = stored.get_mut(uuid) else {
                return Ok(false);
            };
            if !change.created {
                for (key, (before, _)) in &change.props {
                    data.update(*key, before.map(String::from), &mut ops);
                }
                continue;
            }
            let map: HashMap<String, String> =
                data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            match parse_record(*uuid, &map, self.tz) {
                Record::Task(prev) => {
                    let mut rec = prev.clone();
                    rec.status = TaskStatus::Deleted;
                    // Taskwarrior stamps `end` on delete when it is missing.
                    rec.completed_at.get_or_insert(now);
                    write_task_fields(data, &rec, Some(&prev), self.tz, &mut ops);
                }
                Record::List(prev) => {
                    let mut rec = prev.clone();
                    rec.deleted = true;
                    write_list_fields(data, &rec, Some(&prev), &mut ops);
                }
                Record::Meta(_) | Record::Ignored => return Ok(false),
            }
        }
        self.stamp_modified(&mut ops).await?;
        // After a restart `undo` goes by the log, back to its last undo point.
        // Without one here it would take out this reverse together with the
        // command before it, and so bring back what was undone.
        ops.push(Operation::UndoPoint);
        self.replica.commit_operations(ops).await?;
        // The newest command in the log is now one that was undone.
        self.history.from_log = false;
        Ok(true)
    }

    /// The stored data of the records in `changes`.
    async fn load_changed(
        &mut self,
        changes: &BTreeMap<Uuid, Change<'_>>,
    ) -> Result<HashMap<Uuid, TaskData>> {
        // One read per record is a transaction each; a big step reads all.
        if changes.len() > STAMP_ONE_BY_ONE {
            return self.all_data().await;
        }
        let mut stored = HashMap::new();
        for uuid in changes.keys() {
            if let Some(data) = self.load_data(*uuid).await? {
                stored.insert(*uuid, data);
            }
        }
        Ok(stored)
    }

    /// Whether everything a step wrote is still as it left it, and nothing
    /// was added to the tasks and lists it created or brought back.
    fn unchanged_since(
        &self,
        changes: &BTreeMap<Uuid, Change<'_>>,
        empty_lists: &[Uuid],
        revived: &[Revived],
        stored: &HashMap<Uuid, TaskData>,
    ) -> bool {
        let as_left = changes.iter().all(|(uuid, change)| {
            let Some(data) = stored.get(uuid) else {
                return false;
            };
            let mut props = change.props.iter();
            if !props.all(|(key, (_, after))| data.get(key) == *after) {
                return false;
            }
            !change.created
                || data
                    .properties()
                    .all(|key| key == MODIFIED || change.props.contains_key(key.as_str()))
        });
        let created = |id: TaskId| changes.get(&id.0).is_some_and(|c| c.created);
        let new_subtask = self.index.tasks.values().any(|t| {
            t.status != TaskStatus::Deleted && !created(t.id) && t.parent.is_some_and(created)
        });
        let revived_as_left = revived.iter().all(|r| {
            stored.get(&r.uuid).map(props_of).as_ref() == Some(&r.props)
                && self
                    .subtasks_of(TaskId(r.uuid))
                    .iter()
                    .all(|t| r.subtasks.contains(&t.id))
        });
        let list_in_use = empty_lists.iter().any(|uuid| {
            let name = stored.get(uuid).and_then(|data| data.get(LIST_NAME));
            name.is_some_and(|name| has_tasks(&self.index, name))
        });
        as_left && revived_as_left && !new_subtask && !list_in_use
    }
}

#[cfg(test)]
mod tests {
    use super::super::STAMP_ONE_BY_ONE;
    use super::super::tests::{FakeServer, Shared};
    use crate::error::VelvetError;
    use crate::keys::*;
    use crate::model::*;
    use crate::store::Store;
    use crate::successor::successor_id;
    use crate::test_support::{mem_store, now, today};
    use crate::views;
    use chrono::NaiveDate;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;
    use taskchampion::server::Server;
    use taskchampion::storage::Storage;
    use taskchampion::storage::inmemory::InMemoryStorage;
    use taskchampion::{Operation, Operations, TaskData};
    use uuid::Uuid;

    const TZ: chrono_tz::Tz = chrono_tz::UTC;

    type Mem = Store<InMemoryStorage>;
    type Props = BTreeMap<Uuid, BTreeMap<String, String>>;

    /// Every stored record, without `modified`.
    async fn props<S: Storage>(s: &mut Store<S>) -> Props {
        s.all_data()
            .await
            .unwrap()
            .into_iter()
            .map(|(uuid, d)| {
                let fields = d.iter().filter(|(k, _)| *k != MODIFIED);
                (uuid, fields.map(|(k, v)| (k.clone(), v.clone())).collect())
            })
            .collect()
    }

    /// A server of its own, and the syncs with it.
    struct Remote {
        shared: Rc<RefCell<Shared>>,
        server: Box<dyn Server>,
    }

    impl Remote {
        fn new() -> Remote {
            let shared = Rc::new(RefCell::new(Shared::default()));
            Remote {
                server: Box::new(FakeServer(shared.clone())),
                shared,
            }
        }

        async fn sync<S: Storage>(&mut self, s: &mut Store<S>) {
            s.sync_with(&mut self.server, false).await.unwrap();
            assert!(s.unsynced_operations().await.unwrap().is_empty());
        }

        /// What a new device gets from the server.
        async fn pulled(&mut self) -> Props {
            let mut other = Store::open_bare(InMemoryStorage::new(), TZ).await.unwrap();
            self.sync(&mut other).await;
            props(&mut other).await
        }
    }

    /// Sets fields without a command, as a change that came from another
    /// device does; creates the record if it isn't there.
    async fn set<S: Storage>(s: &mut Store<S>, uuid: Uuid, fields: &[(&str, Option<&str>)]) {
        let mut ops = Operations::new();
        let mut data = match s.load_data(uuid).await.unwrap() {
            Some(data) => data,
            None => TaskData::create(uuid, &mut ops),
        };
        for (k, v) in fields {
            data.update(*k, v.map(String::from), &mut ops);
        }
        s.commit(ops).await.unwrap();
    }

    /// A task that no command made, so that it takes no undo step.
    async fn plain_task<S: Storage>(s: &mut Store<S>, title: &str) -> TaskId {
        let id = Uuid::new_v4();
        let fields = [(DESCRIPTION, Some(title)), (STATUS, Some("pending"))];
        set(s, id, &fields).await;
        TaskId(id)
    }

    async fn field(s: &mut Mem, id: TaskId, key: &str) -> Option<String> {
        let data = s.load_data(id.0).await.unwrap().unwrap();
        data.get(key).map(String::from)
    }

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
            nag: None,
            priority: None,
            tags: vec![],
        }
    }

    fn sub(parent: TaskId, title: &str) -> NewTask {
        NewTask {
            parent: Some(parent),
            ..new(title)
        }
    }

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 1, d).unwrap()
    }

    fn rule() -> RepeatRule {
        RepeatRule {
            freq: Freq::Daily,
            interval: 1,
            weekdays: vec![],
            monthly: None,
            end: RepeatEnd::Never,
        }
    }

    fn daily(title: &str) -> NewTask {
        NewTask {
            when: Some(When::AllDay(day(5))),
            repeat: Some(rule()),
            ..new(title)
        }
    }

    fn titled(title: &str) -> TaskPatch {
        TaskPatch {
            title: Some(title.into()),
            ..Default::default()
        }
    }

    fn named(name: &str) -> ListKey {
        ListKey::Named(name.into())
    }

    fn to(list: ListKey, parent: Option<TaskId>, after: Option<TaskId>) -> MoveTo {
        MoveTo {
            list,
            parent,
            after,
        }
    }

    fn list<S: Storage>(s: &Store<S>, name: &str) -> Option<ListSummary> {
        views::lists(s.index(), today(), now())
            .into_iter()
            .find(|l| l.name == name)
    }

    struct Fixture {
        s: Mem,
        remote: Remote,
        a: TaskId,
        b: TaskId,
        parent: TaskId,
        done: TaskId,
        done_parent: TaskId,
        daily: TaskId,
    }

    /// Synced data with something for each command in [`COMMANDS`].
    async fn fixture() -> Fixture {
        let mut s = mem_store(TZ).await;
        let mut remote = Remote::new();
        let work = s.create_list("Work").await.unwrap();
        s.create_list("Home").await.unwrap();
        for title in ["w1", "w2"] {
            let list = work.clone();
            s.add_task(NewTask { list, ..new(title) }).await.unwrap();
        }
        // A Taskwarrior template follows its list.
        let template = [(STATUS, Some("recurring")), (PROJECT, Some("Work"))];
        set(&mut s, Uuid::new_v4(), &template).await;
        // A list that is only a project.
        let loose = plain_task(&mut s, "loose").await;
        set(&mut s, loose.0, &[(PROJECT, Some("Loose"))]).await;
        let a = s.add_task(new("a")).await.unwrap();
        let b = s.add_task(new("b")).await.unwrap();
        // Without a position, so a move next to them gives them one.
        plain_task(&mut s, "x").await;
        plain_task(&mut s, "y").await;
        let parent = s.add_task(new("parent")).await.unwrap();
        s.add_task(sub(parent, "p1")).await.unwrap();
        s.add_task(sub(parent, "p2")).await.unwrap();
        let done = s.add_task(new("done")).await.unwrap();
        s.complete(done).await.unwrap();
        let done_parent = s.add_task(new("done parent")).await.unwrap();
        s.add_task(sub(done_parent, "d1")).await.unwrap();
        s.complete(done_parent).await.unwrap();
        let daily = s.add_task(daily("daily")).await.unwrap();
        // One tag on an open, a completed and a repeating task, and on a template.
        let home = [("tag_home", Some("x"))];
        for id in [a, done, daily] {
            set(&mut s, id.0, &home).await;
        }
        set(&mut s, a.0, &[("tag_errand", Some(""))]).await;
        set(
            &mut s,
            Uuid::new_v4(),
            &[(STATUS, Some("recurring")), home[0]],
        )
        .await;
        remote.sync(&mut s).await;
        Fixture {
            s,
            remote,
            a,
            b,
            parent,
            done,
            done_parent,
            daily,
        }
    }

    const COMMANDS: [&str; 31] = [
        "title",
        "details",
        "when",
        "deadline",
        "starred",
        "repeat",
        "stop repeating",
        "move in the list",
        "move to a list",
        "move a parent to a list",
        "move under a parent",
        "complete",
        "complete with subtasks",
        "complete a repeat",
        "uncomplete",
        "uncomplete with subtasks",
        "delete",
        "delete with subtasks",
        "delete completed",
        "rename list",
        "rename a list without a record",
        "delete list",
        "move list",
        "sort My Tasks",
        "sort a list",
        "sort Starred",
        "add a subtask",
        "create a list",
        "rename a tag",
        "merge a tag",
        "delete a tag",
    ];

    async fn run(f: &mut Fixture, command: &str) {
        let (s, a) = (&mut f.s, f.a);
        let patch = TaskPatch::default();
        let when = Some(Some(When::AllDay(day(3))));
        match command {
            "title" => s.update_task(a, titled("new")).await.unwrap(),
            "details" => {
                let details = Some("new".into());
                s.update_task(a, TaskPatch { details, ..patch })
                    .await
                    .unwrap()
            }
            "when" => s.update_task(a, TaskPatch { when, ..patch }).await.unwrap(),
            "deadline" => {
                let deadline = Some(Some(day(4)));
                s.update_task(a, TaskPatch { deadline, ..patch })
                    .await
                    .unwrap()
            }
            "starred" => {
                let starred = Some(true);
                s.update_task(a, TaskPatch { starred, ..patch })
                    .await
                    .unwrap()
            }
            "repeat" => {
                let repeat = Some(Some(rule()));
                let patch = TaskPatch {
                    when,
                    repeat,
                    ..patch
                };
                s.update_task(a, patch).await.unwrap()
            }
            "stop repeating" => {
                let repeat = Some(None);
                s.update_task(f.daily, TaskPatch { repeat, ..patch })
                    .await
                    .unwrap()
            }
            "move in the list" => s
                .move_task(f.b, to(ListKey::MyTasks, None, Some(a)))
                .await
                .unwrap(),
            "move to a list" => s.move_task(a, to(named("Work"), None, None)).await.unwrap(),
            "move a parent to a list" => s
                .move_task(f.parent, to(named("Work"), None, None))
                .await
                .unwrap(),
            "move under a parent" => s
                .move_task(a, to(ListKey::MyTasks, Some(f.parent), None))
                .await
                .unwrap(),
            "complete" => assert_eq!(s.complete(a).await.unwrap(), None),
            "complete with subtasks" => assert_eq!(s.complete(f.parent).await.unwrap(), None),
            "complete a repeat" => assert!(s.complete(f.daily).await.unwrap().is_some()),
            "uncomplete" => s.uncomplete(f.done).await.unwrap(),
            "uncomplete with subtasks" => s.uncomplete(f.done_parent).await.unwrap(),
            "delete" => s.delete_task(a).await.unwrap(),
            "delete with subtasks" => s.delete_task(f.parent).await.unwrap(),
            "delete completed" => {
                assert_eq!(s.delete_completed(&ListKey::MyTasks).await.unwrap(), 3)
            }
            "rename list" => drop(s.rename_list(&named("Work"), "Job").await.unwrap()),
            "rename a list without a record" => {
                drop(s.rename_list(&named("Loose"), "Tight").await.unwrap())
            }
            "delete list" => s.delete_list(&named("Work")).await.unwrap(),
            "move list" => s.move_list(&named("Home"), 0).await.unwrap(),
            "sort My Tasks" => s
                .set_list_sort(&ListKey::MyTasks, SortMode::Date)
                .await
                .unwrap(),
            "sort a list" => s
                .set_list_sort(&named("Work"), SortMode::Title)
                .await
                .unwrap(),
            "sort Starred" => s.set_starred_sort(SortMode::Deadline).await.unwrap(),
            "add a subtask" => drop(s.add_task(sub(f.parent, "p3")).await.unwrap()),
            "create a list" => drop(s.create_list("Shop").await.unwrap()),
            "rename a tag" => assert_eq!(s.rename_tag("home", "house", false).await, Ok(3)),
            "merge a tag" => assert_eq!(s.rename_tag("home", "errand", true).await, Ok(3)),
            "delete a tag" => assert_eq!(s.delete_tag("home").await, Ok(3)),
            _ => panic!("no command {command}"),
        }
    }

    #[tokio::test]
    async fn every_undoable_command_undoes_after_a_sync() {
        for command in COMMANDS {
            let mut f = fixture().await;
            let before = props(&mut f.s).await;
            run(&mut f, command).await;
            assert_ne!(props(&mut f.s).await, before, "{command} did nothing");
            f.remote.sync(&mut f.s).await;
            assert!(f.s.undo().await.unwrap(), "{command}");

            let mut after = props(&mut f.s).await;
            // The index was refreshed, and another device gets the same.
            let index = f.s.index().clone();
            f.s.refresh().await.unwrap();
            assert_eq!(*f.s.index(), index, "{command}");
            f.remote.sync(&mut f.s).await;
            assert_eq!(f.remote.pulled().await, after, "{command}");

            after.retain(|uuid, fields| {
                let created = !before.contains_key(uuid);
                if created {
                    assert_eq!(fields[STATUS], "deleted", "{command}");
                }
                !created
            });
            assert_eq!(after, before, "{command}");
        }
    }

    #[tokio::test]
    async fn no_command_removes_a_record() {
        for command in COMMANDS {
            let mut f = fixture().await;
            run(&mut f, command).await;
            let ops = f.s.unsynced_operations().await.unwrap();
            assert_eq!(ops.first(), Some(&Operation::UndoPoint), "{command}");
            assert!(
                !ops.iter().any(|o| matches!(o, Operation::Delete { .. })),
                "{command}: {ops:?}"
            );
        }
    }

    #[tokio::test]
    async fn adding_a_task_undoes_to_deleted() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(new("a")).await.unwrap();
        Remote::new().sync(&mut s).await;
        assert!(s.undo().await.unwrap());
        assert_eq!(field(&mut s, id, STATUS).await.as_deref(), Some("deleted"));
        assert!(field(&mut s, id, END).await.is_some());
        let view = views::list_view(s.index(), &ListKey::MyTasks, today(), now()).unwrap();
        assert!(view.open.is_empty() && view.completed.is_empty());
    }

    #[tokio::test]
    async fn creating_a_list_undoes_unless_it_has_tasks() {
        let mut s = mem_store(TZ).await;
        let mut remote = Remote::new();
        s.create_list("Work").await.unwrap();
        remote.sync(&mut s).await;
        assert!(s.undo().await.unwrap());
        assert!(list(&s, "Work").is_none());

        s.create_list("Work").await.unwrap();
        remote.sync(&mut s).await;
        let id = plain_task(&mut s, "t").await;
        set(&mut s, id.0, &[(PROJECT, Some("work"))]).await;
        let before = props(&mut s).await;
        assert!(!s.undo().await.unwrap());
        assert_eq!(props(&mut s).await, before);
        assert_eq!(list(&s, "Work").unwrap().open_count, 1);
    }

    #[tokio::test]
    async fn a_list_without_a_record_undoes_its_sort() {
        let mut s = mem_store(TZ).await;
        let id = plain_task(&mut s, "t").await;
        set(&mut s, id.0, &[(PROJECT, Some("Loose"))]).await;
        s.set_list_sort(&named("Loose"), SortMode::Title)
            .await
            .unwrap();
        Remote::new().sync(&mut s).await;
        assert!(s.undo().await.unwrap());
        let found = list(&s, "Loose").unwrap();
        assert_eq!((found.sort, found.open_count), (SortMode::MyOrder, 1));
    }

    #[tokio::test]
    async fn unsynced_commands_leave_the_log() {
        let mut s = mem_store(TZ).await;
        let before = s.unsynced_operations().await.unwrap();
        s.add_task(new("a")).await.unwrap();
        assert!(s.undo().await.unwrap());
        assert_eq!(s.unsynced_operations().await.unwrap(), before);
    }

    #[tokio::test]
    async fn undo_goes_back_across_syncs() {
        let mut s = mem_store(TZ).await;
        let mut remote = Remote::new();
        let id = plain_task(&mut s, "0").await;
        let first = props(&mut s).await;
        s.update_task(id, titled("1")).await.unwrap();
        remote.sync(&mut s).await;
        s.update_task(id, titled("2")).await.unwrap();
        remote.sync(&mut s).await;
        s.update_task(id, titled("3")).await.unwrap();
        for title in ["2", "1", "0"] {
            assert!(s.undo().await.unwrap(), "{title}");
            assert_eq!(s.index().task(id).unwrap().title, title);
        }
        assert_eq!(props(&mut s).await, first);
        assert!(!s.undo().await.unwrap());
        assert_eq!(props(&mut s).await, first);
        remote.sync(&mut s).await;
        assert_eq!(remote.pulled().await, first);
    }

    /// Each step has to find what it wrote exactly as the undo of the next
    /// one put it back.
    #[tokio::test]
    async fn commands_on_new_records_undo_one_by_one() {
        let mut s = mem_store(TZ).await;
        let mut remote = Remote::new();
        let list = s.create_list("Work").await.unwrap();
        let task = NewTask {
            list: list.clone(),
            ..new("a")
        };
        let id = s.add_task(task).await.unwrap();
        s.update_task(id, titled("b")).await.unwrap();
        let child = s.add_task(sub(id, "child")).await.unwrap();
        s.complete(id).await.unwrap();
        s.delete_list(&list).await.unwrap();
        remote.sync(&mut s).await;
        let status = |s: &Mem, id| s.index().task(id).unwrap().status;

        assert!(s.undo().await.unwrap());
        assert_eq!(status(&s, child), TaskStatus::Completed);
        assert!(s.undo().await.unwrap());
        assert_eq!(status(&s, child), TaskStatus::Open);
        remote.sync(&mut s).await;
        assert!(s.undo().await.unwrap());
        assert_eq!(status(&s, child), TaskStatus::Deleted);
        assert!(s.undo().await.unwrap());
        assert_eq!(s.index().task(id).unwrap().title, "a");
        assert!(s.undo().await.unwrap());
        assert_eq!(status(&s, id), TaskStatus::Deleted);
        assert!(s.undo().await.unwrap());
        assert_eq!(s.index().lists.len(), 1);
        assert!(s.index().lists.values().all(|l| l.deleted));
        assert!(!s.undo().await.unwrap());
    }

    /// Many records are read all at once.
    #[tokio::test]
    async fn a_command_on_many_records_undoes_or_refuses_as_a_whole() {
        let mut s = mem_store(TZ).await;
        let mut remote = Remote::new();
        let mut last = None;
        for i in 0..=STAMP_ONE_BY_ONE {
            let id = plain_task(&mut s, &i.to_string()).await;
            set(&mut s, id.0, &[(STATUS, Some("completed"))]).await;
            last = Some(id);
        }
        let before = props(&mut s).await;
        s.delete_completed(&ListKey::MyTasks).await.unwrap();
        remote.sync(&mut s).await;
        assert!(s.undo().await.unwrap());
        assert_eq!(props(&mut s).await, before);

        s.delete_completed(&ListKey::MyTasks).await.unwrap();
        remote.sync(&mut s).await;
        set(&mut s, last.unwrap().0, &[(STATUS, Some("pending"))]).await;
        let changed = props(&mut s).await;
        assert!(!s.undo().await.unwrap());
        assert_eq!(props(&mut s).await, changed);
    }

    #[tokio::test]
    async fn a_changed_field_refuses_and_forgets() {
        let mut s = mem_store(TZ).await;
        let mut remote = Remote::new();
        let id = plain_task(&mut s, "0").await;
        s.update_task(id, titled("1")).await.unwrap();
        s.update_task(id, titled("2")).await.unwrap();
        remote.sync(&mut s).await;
        set(&mut s, id.0, &[(DESCRIPTION, Some("other"))]).await;
        let ops = s.unsynced_operations().await.unwrap();
        for _ in 0..2 {
            assert!(!s.undo().await.unwrap());
            assert_eq!(s.unsynced_operations().await.unwrap(), ops);
            assert_eq!(s.index().task(id).unwrap().title, "other");
        }
        // The title the older step wrote doesn't bring it back.
        set(&mut s, id.0, &[(DESCRIPTION, Some("1"))]).await;
        assert!(!s.undo().await.unwrap());
    }

    #[tokio::test]
    async fn a_removed_record_refuses() {
        let mut s = mem_store(TZ).await;
        let id = plain_task(&mut s, "0").await;
        s.update_task(id, titled("1")).await.unwrap();
        Remote::new().sync(&mut s).await;
        let mut ops = Operations::new();
        let mut data = s.load_data(id.0).await.unwrap().unwrap();
        data.delete(&mut ops);
        s.commit(ops).await.unwrap();
        assert!(!s.undo().await.unwrap());
        assert!(s.load_data(id.0).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_change_to_another_field_is_kept() {
        let mut s = mem_store(TZ).await;
        let id = plain_task(&mut s, "a").await;
        s.complete(id).await.unwrap();
        Remote::new().sync(&mut s).await;
        set(&mut s, id.0, &[(DETAILS, Some("new"))]).await;
        assert!(s.undo().await.unwrap());
        let t = s.index().task(id).unwrap();
        assert_eq!((t.status, t.details.as_str()), (TaskStatus::Open, "new"));
        assert_eq!(t.completed_at, None);
    }

    #[tokio::test]
    async fn a_created_task_with_a_new_subtask_refuses() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(new("a")).await.unwrap();
        Remote::new().sync(&mut s).await;
        let child = plain_task(&mut s, "child").await;
        set(&mut s, child.0, &[(PARENT, Some(&id.to_string()))]).await;
        assert!(!s.undo().await.unwrap());
        for id in [id, child] {
            assert_eq!(s.index().task(id).unwrap().status, TaskStatus::Open);
        }
    }

    /// A sync that was abandoned, or whose refresh failed, leaves changes that
    /// the index doesn't show.
    #[tokio::test]
    async fn undo_sees_changes_the_index_missed() {
        async fn store_only(s: &mut Mem, uuid: Uuid, fields: &[(&str, &str)]) {
            let mut ops = Operations::new();
            let mut data = match s.load_data(uuid).await.unwrap() {
                Some(data) => data,
                None => TaskData::create(uuid, &mut ops),
            };
            for (k, v) in fields {
                data.update(*k, Some(v.to_string()), &mut ops);
            }
            s.replica.commit_operations(ops).await.unwrap();
        }

        let mut s = mem_store(TZ).await;
        let id = s.add_task(new("a")).await.unwrap();
        Remote::new().sync(&mut s).await;
        let parent = id.to_string();
        let child = [(STATUS, "pending"), (PARENT, parent.as_str())];
        store_only(&mut s, Uuid::new_v4(), &child).await;
        assert!(!s.undo().await.unwrap());
        assert_eq!(s.index().task(id).unwrap().status, TaskStatus::Open);

        let mut s = mem_store(TZ).await;
        s.create_list("Work").await.unwrap();
        Remote::new().sync(&mut s).await;
        let task = [(STATUS, "pending"), (PROJECT, "Work")];
        store_only(&mut s, Uuid::new_v4(), &task).await;
        assert!(!s.undo().await.unwrap());
        assert!(list(&s, "Work").is_some());

        // Data from a newer Velvet.
        let mut s = mem_store(TZ).await;
        s.add_task(new("a")).await.unwrap();
        Remote::new().sync(&mut s).await;
        store_only(&mut s, META_UUID, &[(SCHEMA, "4")]).await;
        let before = props(&mut s).await;
        assert_eq!(s.undo().await.unwrap_err(), VelvetError::UpdateRequired);
        assert_eq!(props(&mut s).await, before);
    }

    #[tokio::test]
    async fn a_created_task_with_a_new_field_refuses() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(new("a")).await.unwrap();
        Remote::new().sync(&mut s).await;
        set(&mut s, id.0, &[(DETAILS, Some("new"))]).await;
        assert!(!s.undo().await.unwrap());
        assert_eq!(s.index().task(id).unwrap().status, TaskStatus::Open);
    }

    #[tokio::test]
    async fn a_repeat_undoes_with_its_next_task() {
        let mut s = mem_store(TZ).await;
        let mut remote = Remote::new();
        let id = s.add_task(daily("d")).await.unwrap();
        let next = s.complete(id).await.unwrap().unwrap();
        assert_eq!(next.0, successor_id(id.0));
        remote.sync(&mut s).await;
        assert!(s.undo().await.unwrap());
        let t = s.index().task(id).unwrap();
        assert_eq!((t.status, &t.repeat), (TaskStatus::Open, &Some(rule())));
        assert_eq!(s.index().task(next).unwrap().status, TaskStatus::Deleted);

        remote.sync(&mut s).await;
        let before = props(&mut s).await;
        assert_eq!(s.complete(id).await.unwrap(), Some(next));
        assert_eq!(s.index().task(next).unwrap().status, TaskStatus::Open);
        // The next task was there this time: it goes back to deleted.
        remote.sync(&mut s).await;
        assert!(s.undo().await.unwrap());
        assert_eq!(props(&mut s).await, before);
    }

    #[tokio::test]
    async fn a_repeat_refuses_when_the_next_task_changed() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(daily("d")).await.unwrap();
        let next = s.complete(id).await.unwrap().unwrap();
        Remote::new().sync(&mut s).await;
        set(&mut s, next.0, &[(DESCRIPTION, Some("other"))]).await;
        assert!(!s.undo().await.unwrap());
        assert_eq!(s.index().task(id).unwrap().status, TaskStatus::Completed);
        assert_eq!(s.index().task(next).unwrap().status, TaskStatus::Open);
    }

    /// A repeat completed, undone and completed again, so that the second time
    /// brought its next task back; synced.
    async fn revived() -> (Mem, Remote, TaskId, TaskId) {
        let mut s = mem_store(TZ).await;
        let mut remote = Remote::new();
        let id = s.add_task(daily("d")).await.unwrap();
        let next = s.complete(id).await.unwrap().unwrap();
        remote.sync(&mut s).await;
        assert!(s.undo().await.unwrap());
        assert_eq!(s.complete(id).await.unwrap(), Some(next));
        remote.sync(&mut s).await;
        (s, remote, id, next)
    }

    #[tokio::test]
    async fn a_revived_next_task_undoes_to_deleted() {
        let (mut s, _, id, next) = revived().await;
        assert!(s.undo().await.unwrap());
        assert_eq!(s.index().task(id).unwrap().status, TaskStatus::Open);
        assert_eq!(s.index().task(next).unwrap().status, TaskStatus::Deleted);
    }

    #[tokio::test]
    async fn a_revived_next_task_that_changed_refuses() {
        for key in [DESCRIPTION, DETAILS] {
            let (mut s, _, _, next) = revived().await;
            set(&mut s, next.0, &[(key, Some("other"))]).await;
            let before = props(&mut s).await;
            let ops = s.unsynced_operations().await.unwrap();
            assert!(!s.undo().await.unwrap(), "{key}");
            assert_eq!(props(&mut s).await, before, "{key}");
            assert_eq!(s.unsynced_operations().await.unwrap(), ops, "{key}");
        }
    }

    #[tokio::test]
    async fn a_revived_next_task_with_a_new_subtask_refuses() {
        let (mut s, mut remote, id, next) = revived().await;
        let child = plain_task(&mut s, "child").await;
        set(&mut s, child.0, &[(PARENT, Some(&next.to_string()))]).await;
        let before = props(&mut s).await;
        assert!(!s.undo().await.unwrap());
        assert_eq!(props(&mut s).await, before);

        // One that was there when the command brought it back doesn't count.
        s.uncomplete(id).await.unwrap();
        s.complete(id).await.unwrap();
        remote.sync(&mut s).await;
        assert!(s.undo().await.unwrap());
        assert_eq!(s.index().task(next).unwrap().status, TaskStatus::Deleted);
        assert_eq!(s.index().task(child).unwrap().status, TaskStatus::Open);
    }

    #[tokio::test]
    async fn only_the_last_twenty_are_kept() {
        for synced in [false, true] {
            let mut s = mem_store(TZ).await;
            let id = plain_task(&mut s, "0").await;
            for i in 1..=21 {
                s.update_task(id, titled(&i.to_string())).await.unwrap();
            }
            if synced {
                Remote::new().sync(&mut s).await;
            }
            for i in (1..=20).rev() {
                assert!(s.undo().await.unwrap(), "{i}, synced: {synced}");
                assert_eq!(s.index().task(id).unwrap().title, i.to_string());
            }
            assert!(!s.undo().await.unwrap(), "synced: {synced}");
            assert_eq!(s.index().task(id).unwrap().title, "1");
        }
    }

    /// The apps offer Undo after these even when they changed nothing (another
    /// device was first), and it must not reach the command before.
    #[tokio::test]
    async fn undoing_a_command_that_did_nothing_keeps_the_earlier_ones() {
        for command in ["complete", "uncomplete", "delete completed", "move"] {
            let mut s = mem_store(TZ).await;
            let mut remote = Remote::new();
            let work = s.create_list("Work").await.unwrap();
            let task = NewTask {
                list: work.clone(),
                ..new("t")
            };
            let id = s.add_task(task).await.unwrap();
            let old = plain_task(&mut s, "0").await;
            s.update_task(old, titled("1")).await.unwrap();
            if command == "complete" {
                set(&mut s, id.0, &[(STATUS, Some("completed"))]).await;
            }
            remote.sync(&mut s).await;
            let before = props(&mut s).await;

            // One that fails adds nothing to undo.
            let gone = TaskId(Uuid::new_v4());
            assert!(s.complete(gone).await.is_err());
            assert!(s.uncomplete(gone).await.is_err());
            assert!(s.delete_completed(&named("None")).await.is_err());
            let nowhere = to(work.clone(), None, Some(gone));
            assert!(s.move_task(id, nowhere).await.is_err());

            match command {
                "complete" => assert_eq!(s.complete(id).await.unwrap(), None),
                "uncomplete" => s.uncomplete(id).await.unwrap(),
                "delete completed" => assert_eq!(s.delete_completed(&work).await.unwrap(), 0),
                _ => s.move_task(id, to(work, None, None)).await.unwrap(),
            }
            assert!(!s.undo().await.unwrap(), "{command}");
            assert_eq!(props(&mut s).await, before, "{command}");
            assert!(s.unsynced_operations().await.unwrap().is_empty());
            assert!(s.undo().await.unwrap(), "{command}");
            assert_eq!(s.index().task(old).unwrap().title, "0", "{command}");
        }
    }

    #[tokio::test]
    async fn a_command_that_did_nothing_counts_toward_the_twenty() {
        let mut s = mem_store(TZ).await;
        let open = plain_task(&mut s, "open").await;
        let id = plain_task(&mut s, "0").await;
        for i in 1..=20 {
            s.update_task(id, titled(&i.to_string())).await.unwrap();
        }
        s.uncomplete(open).await.unwrap();
        assert!(!s.undo().await.unwrap());
        for i in (1..=19).rev() {
            assert!(s.undo().await.unwrap(), "{i}");
            assert_eq!(s.index().task(id).unwrap().title, i.to_string());
        }
        assert!(!s.undo().await.unwrap());
        assert_eq!(s.index().task(id).unwrap().title, "1");
    }

    const GOOGLE: &str = r#"{"kind":"tasks#taskLists","items":[{"kind":"tasks#tasks","id":"l1",
        "title":"My Tasks","items":[{"id":"g1","title":"imported","status":"needsAction"}]}]}"#;
    const TASKWARRIOR: &str = r#"[{"uuid":"00000000-0000-0000-0000-000000000005",
        "description":"imported","status":"pending"}]"#;

    async fn import(s: &mut Mem, google: bool) {
        if google {
            assert_eq!(s.import_google(GOOGLE).await.unwrap().tasks_created, 1);
        } else {
            let preview = s.import_taskwarrior(TASKWARRIOR, true).await.unwrap();
            assert_eq!(preview.new_tasks, 1);
        }
    }

    #[tokio::test]
    async fn an_import_undoes_until_it_syncs() {
        for google in [false, true] {
            let mut s = mem_store(TZ).await;
            let mut remote = Remote::new();
            let id = plain_task(&mut s, "0").await;
            s.update_task(id, titled("1")).await.unwrap();
            let before = s.unsynced_operations().await.unwrap();
            import(&mut s, google).await;
            assert!(s.undo().await.unwrap());
            assert_eq!(s.unsynced_operations().await.unwrap(), before);

            // A sync that failed doesn't end it.
            import(&mut s, google).await;
            remote.shared.borrow_mut().fail_add = true;
            assert!(s.sync_with(&mut remote.server, false).await.is_err());
            remote.shared.borrow_mut().fail_add = false;
            assert!(s.undo().await.unwrap());
            assert_eq!(s.unsynced_operations().await.unwrap(), before);

            import(&mut s, google).await;
            remote.sync(&mut s).await;
            let synced = props(&mut s).await;
            for _ in 0..2 {
                assert!(!s.undo().await.unwrap());
                assert_eq!(props(&mut s).await, synced);
            }
        }
    }

    /// The upload may have arrived although the sync failed. Taking the
    /// command out of the log then would let the next sync bring it back.
    #[tokio::test]
    async fn a_failed_sync_that_arrived_still_undoes() {
        let mut s = mem_store(TZ).await;
        let mut remote = Remote::new();
        let id = plain_task(&mut s, "a").await;
        remote.sync(&mut s).await;
        let before = props(&mut s).await;
        s.complete(id).await.unwrap();
        remote.shared.borrow_mut().lose_answer = true;
        assert!(s.sync_with(&mut remote.server, false).await.is_err());
        remote.shared.borrow_mut().lose_answer = false;
        assert!(s.undo().await.unwrap());
        remote.sync(&mut s).await;
        assert_eq!(props(&mut s).await, before);
        assert_eq!(remote.pulled().await, before);
    }

    #[tokio::test]
    async fn modified_moves_forward() {
        let mut s = mem_store(TZ).await;
        let id = plain_task(&mut s, "0").await;
        set(&mut s, id.0, &[(MODIFIED, Some("1000"))]).await;
        s.update_task(id, titled("1")).await.unwrap();
        let stamp = |v: Option<String>| v.unwrap().parse::<i64>().unwrap();
        let edited = stamp(field(&mut s, id, MODIFIED).await);
        assert!(edited > 1000);
        Remote::new().sync(&mut s).await;
        assert!(s.undo().await.unwrap());
        assert_eq!(s.index().task(id).unwrap().title, "0");
        assert!(stamp(field(&mut s, id, MODIFIED).await) >= edited);
    }

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn a_restart_undoes_from_the_log() {
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        let id = plain_task(&mut s, "0").await;
        let before = s.unsynced_operations().await.unwrap();
        s.update_task(id, titled("1")).await.unwrap();
        drop(s);

        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        // First the command of this run, then the one from before it.
        s.update_task(id, titled("2")).await.unwrap();
        for title in ["1", "0"] {
            assert!(s.undo().await.unwrap());
            assert_eq!(s.index().task(id).unwrap().title, title);
        }
        assert_eq!(s.unsynced_operations().await.unwrap(), before);
        assert!(!s.undo().await.unwrap());
    }

    /// Undone by its reverse, a command stays in the log until it syncs. A
    /// restart must not undo the two together.
    #[tokio::test]
    #[cfg(feature = "native")]
    async fn a_restart_keeps_what_was_undone() {
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        for arrives in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
            let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
            let mut remote = Remote::new();
            let a = plain_task(&mut s, "a0").await;
            let x = plain_task(&mut s, "x0").await;
            let before = props(&mut s).await;
            s.update_task(a, titled("a1")).await.unwrap();
            remote.sync(&mut s).await;
            s.update_task(x, titled("x1")).await.unwrap();
            remote.shared.borrow_mut().fail_add = !arrives;
            remote.shared.borrow_mut().lose_answer = arrives;
            assert!(s.sync_with(&mut remote.server, false).await.is_err());
            remote.shared.borrow_mut().fail_add = false;
            remote.shared.borrow_mut().lose_answer = false;
            assert!(s.undo().await.unwrap());
            assert!(s.undo().await.unwrap());
            assert_eq!(props(&mut s).await, before);
            drop(s);

            let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
            for _ in 0..2 {
                assert!(!s.undo().await.unwrap(), "arrives: {arrives}");
                assert_eq!(props(&mut s).await, before, "arrives: {arrives}");
            }
            remote.sync(&mut s).await;
            assert_eq!(props(&mut s).await, before, "arrives: {arrives}");
            assert_eq!(remote.pulled().await, before, "arrives: {arrives}");
            // Nothing is left to send.
            let out = s.sync_with(&mut remote.server, false).await.unwrap();
            assert!(!out.sent && !out.changed);
        }
    }

    /// With no steps left but one that did nothing, the log comes next.
    #[tokio::test]
    #[cfg(feature = "native")]
    async fn a_command_that_did_nothing_keeps_the_log() {
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        let id = plain_task(&mut s, "0").await;
        s.update_task(id, titled("1")).await.unwrap();
        drop(s);

        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        s.uncomplete(id).await.unwrap();
        assert!(!s.undo().await.unwrap());
        assert_eq!(s.index().task(id).unwrap().title, "1");
        assert!(s.undo().await.unwrap());
        assert_eq!(s.index().task(id).unwrap().title, "0");
    }

    /// The same with only the upload that lost its answer to undo.
    #[tokio::test]
    #[cfg(feature = "native")]
    async fn a_restart_keeps_an_undo_after_a_lost_answer() {
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        let mut remote = Remote::new();
        let x = plain_task(&mut s, "x0").await;
        remote.sync(&mut s).await;
        let before = props(&mut s).await;
        s.update_task(x, titled("x1")).await.unwrap();
        remote.shared.borrow_mut().lose_answer = true;
        assert!(s.sync_with(&mut remote.server, false).await.is_err());
        remote.shared.borrow_mut().lose_answer = false;
        assert!(s.undo().await.unwrap());
        drop(s);

        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        assert!(!s.undo().await.unwrap());
        remote.sync(&mut s).await;
        assert_eq!(props(&mut s).await, before);
        assert_eq!(remote.pulled().await, before);
    }
}
