//! Search over the tasks the index holds. Pure.

use crate::current;
use crate::index::Index;
use crate::model::*;
use crate::views;
use chrono::{DateTime, NaiveDate, Utc};
use icu_casemap::CaseMapperBorrowed;
use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;

/// Which tasks a search looks at, by status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum SearchStatus {
    #[default]
    Open,
    Completed,
    Both,
}

/// Which fields a search looks in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum SearchIn {
    #[default]
    Title,
    TitleAndDetails,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct SearchQuery {
    /// Every word must appear in the field, in any order, as part of a word.
    /// Case and accents are ignored. Blank text finds nothing, unless
    /// `priorities` or `tags` is set.
    pub text: String,
    pub status: SearchStatus,
    pub fields: SearchIn,
    /// The lists searched; `None` (`null`) is every list.
    pub lists: Option<Vec<ListKey>>,
    /// The priorities searched, as stored; a `None` (`null`) among them is no
    /// priority. `None`, or left out, is every task.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional = nullable))]
    pub priorities: Option<Vec<Option<String>>>,
    /// Finds the tasks with any of these tags, by their exact names. `None`,
    /// or left out, is every task.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional = nullable))]
    pub tags: Option<Vec<String>>,
}

/// A matching task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct SearchHit {
    pub task: TaskItem,
    /// The parent's title, on a subtask.
    pub parent_title: Option<String>,
    /// The task has subtasks (open or completed, in any list), so it can't
    /// repeat.
    pub has_subtasks: bool,
    /// Its open subtasks (waiting ones and those in other lists too):
    /// completing an open task completes these with it.
    pub open_subtasks: u32,
}

/// The matches in one list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct SearchGroup {
    pub list: ListSummary,
    /// How many tasks of the list match: `open` and `completed` together.
    pub count: usize,
    /// In the list's sort; a subtask follows its parent's place.
    pub open: Vec<SearchHit>,
    /// The newest completed first.
    pub completed: Vec<SearchHit>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct SearchResult {
    /// In the lists' order; lists without a match are left out.
    pub groups: Vec<SearchGroup>,
    /// Searching completed tasks too (status Both) would find more.
    pub more_in_completed: bool,
    /// Searching details too would find more.
    pub more_in_details: bool,
}

/// The combining diacritics (accents). Not every combining mark: vowel signs
/// (Devanagari, Thai) and the Japanese sound marks are part of the letter.
fn is_accent(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036F}'
        | '\u{1AB0}'..='\u{1AFF}'
        | '\u{1DC0}'..='\u{1DFF}'
        | '\u{20D0}'..='\u{20FF}'
        | '\u{FE20}'..='\u{FE2F}')
}

/// Lowercase and without accents. Full case folding first ("ß" is "ss", a
/// final sigma a sigma, "ﬁ" is "fi"), then NFD, the accents dropped, and NFC
/// again (so "か" doesn't match inside "が"). Folding first means accents it
/// adds ("İ" folds to "i" plus a dot) are dropped too, and the result is NFC.
pub(crate) fn fold(s: &str) -> Cow<'_, str> {
    if s.is_ascii() {
        // Full case folding of ASCII is ASCII lowercase; NFD and NFC change nothing.
        if s.bytes().any(|b| b.is_ascii_uppercase()) {
            Cow::Owned(s.to_ascii_lowercase())
        } else {
            Cow::Borrowed(s)
        }
    } else {
        const CASE: CaseMapperBorrowed<'static> = CaseMapperBorrowed::new();
        const NFD: DecomposingNormalizerBorrowed<'static> =
            DecomposingNormalizerBorrowed::new_nfd();
        const NFC: ComposingNormalizerBorrowed<'static> = ComposingNormalizerBorrowed::new_nfc();
        let folded = CASE.fold_string(s);
        Cow::Owned(
            NFC.normalize_iter(
                NFD.normalize_iter(folded.chars())
                    .filter(|c| !is_accent(*c)),
            )
            .collect(),
        )
    }
}

/// Every word is in `title`, or in `details` when given (each word in either).
fn matches(words: &[String], title: &str, details: Option<&str>) -> bool {
    words
        .iter()
        .all(|w| title.contains(w.as_str()) || details.is_some_and(|d| d.contains(w.as_str())))
}

/// The task has one of the priorities and one of the tags searched for.
fn filters_match(query: &SearchQuery, t: &TaskRecord) -> bool {
    let priority = query.priorities.as_ref();
    let tags = query.tags.as_ref();
    priority.is_none_or(|p| p.contains(&t.priority))
        && tags.is_none_or(|tags| t.tags.iter().any(|t| tags.contains(t)))
}

/// The open and completed tasks that match the query, grouped by list.
/// Waiting and deleted tasks are not searched; open tasks show as they do
/// today (a missed repeat at its current occurrence).
pub fn search(
    index: &Index,
    query: &SearchQuery,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> SearchResult {
    let words: Vec<String> = fold(&query.text)
        .split_whitespace()
        .map(String::from)
        .collect();
    if words.is_empty() && query.priorities.is_none() && query.tags.is_none() {
        return SearchResult::default();
    }
    let mt = views::my_tasks_norm(index);
    let wanted: Option<Vec<Option<String>>> = query
        .lists
        .as_ref()
        .map(|ls| ls.iter().map(|k| views::norm_with(&mt, k)).collect());
    let mut open_counts: HashMap<Option<String>, usize> = HashMap::new();
    type Found<'a> = (Vec<&'a TaskRecord>, Vec<&'a TaskRecord>);
    let mut found: HashMap<Option<String>, Found> = HashMap::new();
    let (mut more_in_completed, mut more_in_details) = (false, false);
    for t in index.tasks.values() {
        let open = match t.status {
            TaskStatus::Open => true,
            TaskStatus::Completed => false,
            TaskStatus::Deleted => continue,
        };
        if open && views::hidden(index, t, today, now) {
            continue;
        }
        let norm = views::norm_with(&mt, &t.list);
        if open {
            *open_counts.entry(norm.clone()).or_default() += 1;
        }
        if wanted.as_ref().is_some_and(|w| !w.contains(&norm)) {
            continue;
        }
        if !filters_match(query, t) {
            continue;
        }
        let searched = match query.status {
            SearchStatus::Open => open,
            SearchStatus::Completed => !open,
            SearchStatus::Both => true,
        };
        // The hints: would Both, or details, find more?
        let ask_completed = !open && query.status == SearchStatus::Open && !more_in_completed;
        let ask_details = searched && query.fields == SearchIn::Title && !more_in_details;
        if !(searched || ask_completed || ask_details) {
            continue;
        }
        let title = fold(&t.title);
        let in_title = matches(&words, &title, None);
        let in_either = || in_title || matches(&words, &title, Some(&fold(&t.details)));
        let hit = match query.fields {
            SearchIn::Title => in_title,
            SearchIn::TitleAndDetails => in_either(),
        };
        if searched && hit {
            let (o, c) = found.entry(norm).or_default();
            if open { o } else { c }.push(t);
        }
        more_in_completed |= ask_completed && hit;
        more_in_details |= ask_details && !in_title && in_either();
    }

    let tz = index.tz;
    let parent_title = |t: &TaskRecord| {
        t.parent
            .and_then(|p| index.task(p))
            .filter(|p| p.status != TaskStatus::Deleted)
            .map(|p| p.title.clone())
    };
    let subtasks = views::subtask_counts(index);
    let hit = |t: &TaskRecord| SearchHit {
        task: views::item(index, t, today, now),
        parent_title: parent_title(t),
        has_subtasks: subtasks.contains_key(&t.id),
        open_subtasks: subtasks.get(&t.id).copied().unwrap_or(0),
    };
    let groups = views::entries(index)
        .iter()
        .filter_map(|e| {
            let (open, mut done) = found.remove(&e.norm)?;
            // As in the list: a subtask sits under an open, top-level parent
            // of the same list, so it takes that parent's place, after it.
            let mut open: Vec<(Cow<TaskRecord>, Option<Cow<TaskRecord>>)> = open
                .into_iter()
                .map(|t| {
                    let parent = t
                        .parent
                        .and_then(|p| index.task(p))
                        .filter(|p| {
                            p.status == TaskStatus::Open
                                && p.parent.is_none()
                                && views::norm_with(&mt, &p.list) == e.norm
                        })
                        .map(|p| current::shown(p, today, tz));
                    (current::shown(t, today, tz), parent)
                })
                .collect();
            open.sort_by(|(a, pa), (b, pb)| {
                let at = pa.as_deref().unwrap_or(a);
                let bt = pb.as_deref().unwrap_or(b);
                if at.id == bt.id {
                    // The parent first, then its subtasks in their order.
                    pa.is_some()
                        .cmp(&pb.is_some())
                        .then_with(|| views::my_order(a, b))
                } else {
                    views::list_order(e.sort, tz, at, bt)
                }
            });
            done.sort_by(|a, b| {
                b.completed_at
                    .cmp(&a.completed_at)
                    .then_with(|| a.id.0.cmp(&b.id.0))
            });
            let open: Vec<SearchHit> = open.iter().map(|(t, _)| hit(t)).collect();
            let completed: Vec<SearchHit> = done.into_iter().map(hit).collect();
            Some(SearchGroup {
                list: views::summarize(e, open_counts.get(&e.norm).copied().unwrap_or(0)),
                count: open.len() + completed.len(),
                open,
                completed,
            })
        })
        .collect();
    SearchResult {
        groups,
        more_in_completed,
        more_in_details,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::Record;
    use chrono::TimeZone;
    use chrono_tz::Tz;
    use uuid::Uuid;

    fn td() -> NaiveDate {
        crate::test_support::today()
    }
    fn nn() -> DateTime<Utc> {
        crate::test_support::now()
    }
    fn u(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }
    fn ts(s: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(s, 0).unwrap()
    }
    fn named(s: &str) -> ListKey {
        ListKey::Named(s.into())
    }
    fn task(n: u128, title: &str, list: ListKey) -> TaskRecord {
        TaskRecord {
            id: TaskId(u(n)),
            title: title.into(),
            details: String::new(),
            list,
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
        }
    }
    fn ordered(n: u128, title: &str, list: ListKey, order: &str) -> TaskRecord {
        let mut t = task(n, title, list);
        t.order = Some(order.into());
        t
    }
    fn done(n: u128, title: &str, list: ListKey, at: i64) -> TaskRecord {
        let mut t = task(n, title, list);
        t.status = TaskStatus::Completed;
        t.completed_at = Some(ts(at));
        t
    }
    fn sub(n: u128, title: &str, list: ListKey, parent: u128) -> TaskRecord {
        let mut t = task(n, title, list);
        t.parent = Some(TaskId(u(parent)));
        t
    }
    fn list_rec(n: u128, name: &str, order: &str, sort: SortMode) -> ListRecord {
        ListRecord {
            uuid: u(n),
            name: name.into(),
            order: Some(order.into()),
            sort,
            deleted: false,
        }
    }
    fn build(tasks: Vec<TaskRecord>, lists: Vec<ListRecord>, meta: Option<MetaRecord>) -> Index {
        let mut recs: Vec<(Uuid, Record)> = tasks
            .into_iter()
            .map(|t| (t.id.0, Record::Task(t)))
            .collect();
        recs.extend(lists.into_iter().map(|l| (l.uuid, Record::List(l))));
        if let Some(m) = meta {
            recs.push((u(9999), Record::Meta(m)));
        }
        Index::from_records(recs, Tz::UTC)
    }
    fn q(text: &str) -> SearchQuery {
        SearchQuery {
            text: text.into(),
            ..SearchQuery::default()
        }
    }
    fn run(idx: &Index, query: &SearchQuery) -> SearchResult {
        search(idx, query, td(), nn())
    }
    /// Every hit's title, open then completed, group by group.
    fn found(r: &SearchResult) -> Vec<String> {
        r.groups
            .iter()
            .flat_map(|g| g.open.iter().chain(&g.completed))
            .map(|h| h.task.title.clone())
            .collect()
    }
    fn titles(idx: &Index, text: &str) -> Vec<String> {
        found(&run(idx, &q(text)))
    }

    #[test]
    fn matching_ignores_case_and_order_and_takes_parts_of_words() {
        let idx = build(
            vec![
                task(1, "Dentist: repeat X-ray", ListKey::MyTasks),
                task(2, "Buy MILK", ListKey::MyTasks),
                task(3, "milkshake", ListKey::MyTasks),
            ],
            vec![],
            None,
        );
        assert_eq!(titles(&idx, "rep dent"), ["Dentist: repeat X-ray"]);
        assert_eq!(titles(&idx, "DENTIST x-RAY"), ["Dentist: repeat X-ray"]);
        assert_eq!(titles(&idx, "milk buy"), ["Buy MILK"]);
        // Every word must match.
        assert!(titles(&idx, "milk dentist").is_empty());
        let mut milk = titles(&idx, "  milk ");
        milk.sort();
        assert_eq!(milk, ["Buy MILK", "milkshake"]);
    }

    #[test]
    fn vowel_signs_and_sound_marks_are_kept() {
        // Not accents: dropping them would make different words match.
        let idx = build(
            vec![
                task(1, "दान", ListKey::MyTasks),
                task(2, "が", ListKey::MyTasks),
            ],
            vec![],
            None,
        );
        assert!(titles(&idx, "दिन").is_empty());
        assert!(titles(&idx, "か").is_empty());
        assert_eq!(titles(&idx, "दान"), ["दान"]);
    }

    #[test]
    fn sharp_s_and_final_sigma_fold() {
        let idx = build(
            vec![
                task(1, "Straße", ListKey::MyTasks),
                task(2, "ΟΔΟΣ", ListKey::MyTasks),
            ],
            vec![],
            None,
        );
        assert_eq!(titles(&idx, "strasse"), ["Straße"]);
        assert_eq!(titles(&idx, "οδος"), ["ΟΔΟΣ"]);
    }

    #[test]
    fn ligatures_fold_to_their_letters() {
        let idx = build(
            vec![
                task(1, "Oﬃce ﬁling", ListKey::MyTasks),
                task(2, "office filing", ListKey::MyTasks),
            ],
            vec![],
            None,
        );
        let mut both = titles(&idx, "office fil");
        both.sort();
        assert_eq!(both, ["Oﬃce ﬁling", "office filing"]);
        let mut both = titles(&idx, "ﬁl");
        both.sort();
        assert_eq!(both, ["Oﬃce ﬁling", "office filing"]);
    }

    #[test]
    fn dotted_capital_i_folds_to_i_and_dotless_i_stays() {
        // Full (not Turkish) folding: "İ" is "i" plus a dot, and the dot is
        // dropped like an accent; "ı" has no folding, so it stays its own letter.
        let idx = build(
            vec![
                task(1, "İstanbul", ListKey::MyTasks),
                task(2, "Kılıç", ListKey::MyTasks),
            ],
            vec![],
            None,
        );
        assert_eq!(titles(&idx, "istanbul"), ["İstanbul"]);
        assert_eq!(titles(&idx, "ISTANBUL"), ["İstanbul"]);
        assert_eq!(titles(&idx, "kılıc"), ["Kılıç"]);
        assert!(titles(&idx, "kilic").is_empty());
    }

    #[test]
    fn matching_ignores_accents_both_ways() {
        let idx = build(
            vec![
                task(1, "Café on Rue Saint-Honoré", ListKey::MyTasks),
                // Decomposed: "e" + combining acute.
                task(2, "Cafe\u{301} two", ListKey::MyTasks),
                task(3, "Über plans", ListKey::MyTasks),
            ],
            vec![],
            None,
        );
        let mut cafe = titles(&idx, "cafe");
        cafe.sort();
        assert_eq!(cafe, ["Cafe\u{301} two", "Café on Rue Saint-Honoré"]);
        assert_eq!(titles(&idx, "CAFÉ honore"), ["Café on Rue Saint-Honoré"]);
        assert_eq!(titles(&idx, "uber"), ["Über plans"]);
    }

    #[test]
    fn blank_text_finds_nothing() {
        let idx = build(vec![task(1, "a", ListKey::MyTasks)], vec![], None);
        for text in ["", "   ", "\t\n"] {
            let r = run(&idx, &q(text));
            assert!(r.groups.is_empty(), "{text:?}");
            assert!(!r.more_in_completed && !r.more_in_details);
        }
    }

    #[test]
    fn status_filter() {
        let idx = build(
            vec![
                task(1, "milk open", ListKey::MyTasks),
                done(2, "milk older", ListKey::MyTasks, 100),
                done(3, "milk newer", ListKey::MyTasks, 200),
            ],
            vec![],
            None,
        );
        assert_eq!(titles(&idx, "milk"), ["milk open"]);
        let mut query = q("milk");
        query.status = SearchStatus::Completed;
        assert_eq!(found(&run(&idx, &query)), ["milk newer", "milk older"]);
        query.status = SearchStatus::Both;
        let r = run(&idx, &query);
        // Completed after open, the newest completed first.
        assert_eq!(found(&r), ["milk open", "milk newer", "milk older"]);
        assert_eq!(r.groups[0].count, 3);
        assert_eq!(r.groups[0].open.len(), 1);
        assert!(r.groups[0].completed.iter().all(|h| h.task.completed));
    }

    #[test]
    fn fields_filter() {
        let mut a = task(1, "call mom", ListKey::MyTasks);
        a.details = "about the Trip".into();
        let mut b = task(2, "trip plans", ListKey::MyTasks);
        b.details = "call the agent".into();
        let idx = build(vec![a, b], vec![], None);
        assert_eq!(titles(&idx, "trip"), ["trip plans"]);
        let mut query = q("trip");
        query.fields = SearchIn::TitleAndDetails;
        let mut both = found(&run(&idx, &query));
        both.sort();
        assert_eq!(both, ["call mom", "trip plans"]);
        // A word may match the title and another the details.
        assert_eq!(found(&run(&idx, &q("mom trip"))), Vec::<String>::new());
        query.text = "mom trip".into();
        assert_eq!(found(&run(&idx, &query)), ["call mom"]);
    }

    #[test]
    fn lists_filter_and_combinations() {
        let idx = build(
            vec![
                task(1, "milk home", ListKey::MyTasks),
                task(2, "milk work", named("Work")),
                done(3, "milk errand", named("Errands"), 100),
                {
                    let mut t = task(4, "groceries", named("Errands"));
                    t.details = "milk".into();
                    t
                },
            ],
            vec![
                list_rec(10, "Work", "a", SortMode::MyOrder),
                list_rec(11, "Errands", "b", SortMode::MyOrder),
            ],
            None,
        );
        let mut query = q("milk");
        query.lists = Some(vec![named("work")]);
        assert_eq!(found(&run(&idx, &query)), ["milk work"]);
        query.lists = Some(vec![ListKey::MyTasks, named("Errands")]);
        assert_eq!(found(&run(&idx, &query)), ["milk home"]);
        query.status = SearchStatus::Both;
        assert_eq!(found(&run(&idx, &query)), ["milk home", "milk errand"]);
        query.fields = SearchIn::TitleAndDetails;
        assert_eq!(
            found(&run(&idx, &query)),
            ["milk home", "groceries", "milk errand"]
        );
        query.status = SearchStatus::Completed;
        assert_eq!(found(&run(&idx, &query)), ["milk errand"]);
        query.lists = Some(vec![]);
        assert!(run(&idx, &query).groups.is_empty());
    }

    #[test]
    fn waiting_and_deleted_tasks_are_not_searched() {
        let mut waiting = task(1, "milk later", ListKey::MyTasks);
        waiting.wait = Some(nn() + chrono::Duration::days(1));
        let mut deleted = task(2, "milk gone", ListKey::MyTasks);
        deleted.status = TaskStatus::Deleted;
        let mut parent = task(3, "waits", ListKey::MyTasks);
        parent.wait = Some(nn() + chrono::Duration::days(1));
        let child = sub(4, "milk child", ListKey::MyTasks, 3);
        let mut passed = task(5, "milk now", ListKey::MyTasks);
        passed.wait = Some(nn());
        let idx = build(vec![waiting, deleted, parent, child, passed], vec![], None);
        let mut query = q("milk");
        query.status = SearchStatus::Both;
        assert_eq!(found(&run(&idx, &query)), ["milk now"]);
    }

    #[test]
    fn list_names_are_not_searched() {
        let idx = build(
            vec![task(1, "a", named("Milk run"))],
            vec![list_rec(10, "Milk run", "a", SortMode::MyOrder)],
            None,
        );
        assert!(titles(&idx, "milk").is_empty());
    }

    #[test]
    fn a_subtask_is_its_own_row_with_its_parents_title() {
        let family = |parent_title: &str| {
            let child = |n, title, order: &str| {
                let mut t = sub(n, title, ListKey::MyTasks, 1);
                t.order = Some(order.into());
                t
            };
            build(
                vec![
                    ordered(1, parent_title, ListKey::MyTasks, "a"),
                    child(2, "milk", "a"),
                    child(3, "bread", "b"),
                    ordered(4, "milk top", ListKey::MyTasks, "b"),
                ],
                vec![],
                None,
            )
        };
        let idx = family("Groceries");
        let r = run(&idx, &q("milk"));
        let rows: Vec<_> = r.groups[0]
            .open
            .iter()
            .map(|h| (h.task.title.as_str(), h.parent_title.as_deref()))
            .collect();
        // The subtask follows its parent's place ("a"), before "milk top" ("b").
        assert_eq!(rows, [("milk", Some("Groceries")), ("milk top", None)]);

        // A matching parent doesn't bring its subtasks, and keeps its place
        // before its matching subtask.
        assert_eq!(titles(&idx, "groceries"), ["Groceries"]);
        let idx = family("milk groceries");
        assert_eq!(titles(&idx, "milk"), ["milk groceries", "milk", "milk top"]);

        // A subtask whose parent is completed stands on its own in the list.
        let mut idx = family("Groceries");
        idx.tasks.get_mut(&TaskId(u(1))).unwrap().status = TaskStatus::Completed;
        let r = run(&idx, &q("milk"));
        assert_eq!(
            r.groups[0].open[0].parent_title.as_deref(),
            Some("Groceries")
        );
    }

    #[test]
    fn groups_follow_the_lists_order_with_counts() {
        let idx = build(
            vec![
                task(1, "milk b", named("B")),
                task(2, "milk a", named("A")),
                task(3, "milk a2", named("A")),
                task(4, "milk home", ListKey::MyTasks),
                task(5, "bread", named("C")),
            ],
            vec![
                list_rec(10, "A", "b", SortMode::MyOrder),
                list_rec(11, "B", "a", SortMode::MyOrder),
                list_rec(12, "C", "c", SortMode::MyOrder),
            ],
            None,
        );
        let r = run(&idx, &q("milk"));
        let groups: Vec<_> = r
            .groups
            .iter()
            .map(|g| (g.list.name.as_str(), g.count))
            .collect();
        // My Tasks (no order) first, then B ("a"), A ("b"); C has no match.
        assert_eq!(groups, [("My Tasks", 1), ("B", 1), ("A", 2)]);
        assert_eq!(r.groups[2].list.key, named("A"));
        assert_eq!(r.groups[2].list.open_count, 2);
    }

    #[test]
    fn each_group_keeps_its_lists_sort() {
        let mut late = ordered(1, "milk late", named("Dated"), "a");
        late.when = Some(When::AllDay(NaiveDate::from_ymd_opt(2026, 3, 1).unwrap()));
        let mut early = ordered(2, "milk early", named("Dated"), "b");
        early.when = Some(When::AllDay(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()));
        let undated = ordered(3, "milk undated", named("Dated"), "c");
        let idx = build(
            vec![
                late,
                early,
                undated,
                ordered(4, "milk zebra", named("Titled"), "a"),
                ordered(5, "milk apple", named("Titled"), "b"),
                ordered(6, "milk first", named("Mine"), "a"),
                ordered(7, "milk second", named("Mine"), "b"),
            ],
            vec![
                list_rec(10, "Dated", "a", SortMode::Date),
                list_rec(11, "Titled", "b", SortMode::Title),
                list_rec(12, "Mine", "c", SortMode::MyOrder),
            ],
            None,
        );
        assert_eq!(
            titles(&idx, "milk"),
            [
                "milk early",
                "milk late",
                "milk undated",
                "milk apple",
                "milk zebra",
                "milk first",
                "milk second",
            ]
        );
    }

    #[test]
    fn a_renamed_my_tasks_is_searched_under_its_name() {
        let meta = MetaRecord {
            my_tasks_name: Some("Inbox".into()),
            ..MetaRecord::default()
        };
        let idx = build(vec![task(1, "milk", ListKey::MyTasks)], vec![], Some(meta));
        let r = run(&idx, &q("milk"));
        assert_eq!(r.groups[0].list.name, "Inbox");
        assert_eq!(r.groups[0].list.key, ListKey::MyTasks);
        let mut query = q("milk");
        query.lists = Some(vec![named("inbox")]);
        assert_eq!(found(&run(&idx, &query)), ["milk"]);
    }

    #[test]
    fn a_repeat_shows_its_current_occurrence() {
        let mut t = task(1, "water plants", ListKey::MyTasks);
        t.iter = Some("FREQ=DAILY".into());
        t.when = Some(When::AllDay(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()));
        let idx = build(vec![t], vec![], None);
        let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let now = Utc.with_ymd_and_hms(2026, 12, 19, 12, 0, 0).unwrap();
        let r = search(&idx, &q("water"), today, now);
        assert_eq!(r.groups[0].open[0].task.when, Some(When::AllDay(today)));
    }

    #[test]
    fn hints_say_what_other_filters_would_add() {
        let mut d = task(2, "plans", ListKey::MyTasks);
        d.details = "milk".into();
        let idx = build(
            vec![
                task(1, "bread", ListKey::MyTasks),
                d,
                done(3, "milk done", named("Work"), 100),
            ],
            vec![list_rec(10, "Work", "a", SortMode::MyOrder)],
            None,
        );
        let r = run(&idx, &q("milk"));
        assert!(r.groups.is_empty());
        assert!(r.more_in_completed);
        assert!(r.more_in_details);

        // Within the lists chosen.
        let mut query = q("milk");
        query.lists = Some(vec![ListKey::MyTasks]);
        let r = run(&idx, &query);
        assert!(!r.more_in_completed);
        assert!(r.more_in_details);

        // Already searching there: nothing more to offer.
        let mut query = q("milk");
        query.status = SearchStatus::Both;
        query.fields = SearchIn::TitleAndDetails;
        let r = run(&idx, &query);
        assert_eq!(found(&r), ["plans", "milk done"]);
        assert!(!r.more_in_completed && !r.more_in_details);

        // Details only count with the status searched.
        let mut query = q("milk");
        query.status = SearchStatus::Completed;
        let r = run(&idx, &query);
        assert!(!r.more_in_details);

        // Nothing anywhere.
        let r = run(&idx, &q("cheese"));
        assert!(!r.more_in_completed && !r.more_in_details);
    }

    /// Tasks with a priority, tags or both, open and completed.
    fn filterable() -> Index {
        let with = |mut t: TaskRecord, priority: Option<&str>, tags: &[&str]| {
            t.priority = priority.map(Into::into);
            t.tags = tags.iter().map(|t| t.to_string()).collect();
            t.order = Some(t.title.clone());
            t
        };
        let mine = ListKey::MyTasks;
        let mut detailed = with(task(4, "d plain", mine.clone()), None, &["errand"]);
        detailed.details = "call the bank".into();
        let mut waiting = with(task(8, "waiting", mine.clone()), Some("H"), &["phone"]);
        waiting.wait = Some(nn() + chrono::Duration::days(1));
        build(
            vec![
                with(task(1, "a call", mine.clone()), Some("H"), &["phone"]),
                with(task(2, "b call", mine.clone()), Some("L"), &["Phone"]),
                with(
                    task(3, "c shop", mine.clone()),
                    Some("later"),
                    &["errand", "phone"],
                ),
                detailed,
                with(task(5, "e bare", mine.clone()), None, &[]),
                with(done(6, "f done", mine.clone(), 9), Some("M"), &["phone"]),
                with(done(7, "g done call", mine, 8), None, &["old"]),
                waiting,
            ],
            vec![],
            None,
        )
    }
    fn priorities(p: &[Option<&str>]) -> Option<Vec<Option<String>>> {
        Some(p.iter().map(|p| p.map(String::from)).collect())
    }
    fn tags(t: &[&str]) -> Option<Vec<String>> {
        Some(t.iter().map(|t| t.to_string()).collect())
    }

    #[test]
    fn priority_and_tag_filters_find_tasks_with_no_text() {
        let idx = filterable();
        let find = |priorities, tags| {
            let query = SearchQuery {
                priorities,
                tags,
                ..q(" ")
            };
            found(&run(&idx, &query))
        };
        // Any of the choices in one filter, and both filters together.
        assert_eq!(find(priorities(&[Some("H")]), None), ["a call"]);
        assert_eq!(
            find(priorities(&[Some("later"), Some("H")]), None),
            ["a call", "c shop"]
        );
        assert_eq!(find(priorities(&[None]), None), ["d plain", "e bare"]);
        assert_eq!(
            find(priorities(&[None, Some("L")]), None),
            ["b call", "d plain", "e bare"]
        );
        // Capitals count in a tag.
        assert_eq!(find(None, tags(&["phone"])), ["a call", "c shop"]);
        assert_eq!(
            find(None, tags(&["Phone", "errand"])),
            ["b call", "c shop", "d plain"]
        );
        assert_eq!(
            find(priorities(&[Some("H"), None]), tags(&["phone"])),
            ["a call"]
        );
        // Filters with nothing chosen match nothing, as with lists.
        assert!(find(priorities(&[]), None).is_empty());
        assert!(find(None, tags(&[])).is_empty());
        assert!(find(None, None).is_empty());
    }

    #[test]
    fn priority_and_tag_filters_narrow_text_and_status() {
        let idx = filterable();
        let mut query = q("call");
        query.tags = tags(&["phone", "old"]);
        assert_eq!(found(&run(&idx, &query)), ["a call"]);
        query.status = SearchStatus::Both;
        assert_eq!(found(&run(&idx, &query)), ["a call", "g done call"]);
        query.priorities = priorities(&[None]);
        assert_eq!(found(&run(&idx, &query)), ["g done call"]);
        query.lists = Some(vec![named("Elsewhere")]);
        assert!(run(&idx, &query).groups.is_empty());
    }

    #[test]
    fn hints_respect_the_priority_and_tag_filters() {
        let idx = filterable();
        let hints = |query: &SearchQuery| {
            let r = run(&idx, query);
            (r.more_in_completed, r.more_in_details)
        };
        // With text: "g done call" is tagged old, "d plain" errand.
        let mut query = q("call");
        assert_eq!(hints(&query), (true, true));
        query.tags = tags(&["phone"]);
        assert_eq!(hints(&query), (false, false));
        query.tags = tags(&["old"]);
        assert_eq!(hints(&query), (true, false));
        query.tags = tags(&["errand"]);
        assert_eq!(hints(&query), (false, true));
        // Without: details can't add any, completed tasks can.
        query.text = String::new();
        assert_eq!(hints(&query), (false, false));
        query.tags = None;
        query.priorities = priorities(&[Some("M")]);
        assert_eq!(hints(&query), (true, false));
        assert!(run(&idx, &query).groups.is_empty());
    }

    #[test]
    fn hits_say_whether_a_task_has_subtasks_and_how_many_are_open() {
        let mut deleted = sub(13, "deleted sub", ListKey::MyTasks, 3);
        deleted.status = TaskStatus::Deleted;
        let mut waiting = sub(15, "waiting sub", ListKey::MyTasks, 5);
        waiting.wait = Some(nn() + chrono::Duration::days(1));
        let mut done_sub = sub(12, "done sub", ListKey::MyTasks, 2);
        done_sub.status = TaskStatus::Completed;
        done_sub.completed_at = Some(ts(1));
        let idx = build(
            vec![
                task(1, "p open", ListKey::MyTasks),
                sub(11, "open sub", ListKey::MyTasks, 1),
                task(2, "p completed", ListKey::MyTasks),
                done_sub,
                task(3, "p deleted", ListKey::MyTasks),
                deleted,
                task(4, "p other list", ListKey::MyTasks),
                sub(14, "elsewhere sub", named("Work"), 4),
                task(5, "p waiting", ListKey::MyTasks),
                waiting,
                task(6, "p none", ListKey::MyTasks),
                // A completed parent still says how many of its subtasks are open.
                done(7, "p done", ListKey::MyTasks, 5),
                sub(17, "late sub", ListKey::MyTasks, 7),
            ],
            vec![],
            None,
        );
        let r = run(
            &idx,
            &SearchQuery {
                status: SearchStatus::Both,
                ..q("p")
            },
        );
        let got: HashMap<String, (bool, u32)> = r
            .groups
            .iter()
            .flat_map(|g| g.open.iter().chain(&g.completed))
            .map(|h| (h.task.title.clone(), (h.has_subtasks, h.open_subtasks)))
            .collect();
        assert_eq!(got["p open"], (true, 1));
        assert_eq!(got["p completed"], (true, 0));
        assert_eq!(got["p deleted"], (false, 0));
        assert_eq!(got["p other list"], (true, 1));
        assert_eq!(got["p waiting"], (true, 1));
        assert_eq!(got["p none"], (false, 0));
        assert_eq!(got["p done"], (true, 1));
        assert_eq!(got["open sub"], (false, 0));
    }

    #[test]
    fn search_result_round_trips_json() {
        let idx = build(vec![task(1, "milk", ListKey::MyTasks)], vec![], None);
        let r = run(&idx, &q("milk"));
        let back: SearchResult = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r);
        let query: SearchQuery = serde_json::from_str(
            r#"{"text":"x","status":"Both","fields":"TitleAndDetails","lists":null}"#,
        )
        .unwrap();
        assert_eq!(query.status, SearchStatus::Both);
        // From before these two filters.
        assert_eq!((query.priorities, query.tags), (None, None));
        let query: SearchQuery = serde_json::from_str(
            r#"{"text":"","status":"Open","fields":"Title","lists":null,"priorities":["H",null],"tags":["a"]}"#,
        )
        .unwrap();
        assert_eq!(query.priorities, priorities(&[Some("H"), None]));
        assert_eq!(query.tags, tags(&["a"]));
    }
}
