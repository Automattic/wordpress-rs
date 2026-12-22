//! Every note, ID, hash and time here is invented.

use super::*;
use crate::testing::scripted::{ScriptedExecutor, Step, delegate};
use futures::channel::oneshot;
use rstest::rstest;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use url::Url;
use wp_api::wp_com::language::WpComLanguageProvider;
use wp_mobile_cache::{DatabaseDelegate, HookAction};

/// The time of note 0. Note `n` is `n` seconds after it.
const T: i64 = 1_800_000_000;

const ENGLISH: WPComLanguage = WPComLanguage::English;

fn id(n: u64) -> NotificationId {
    NotificationId(10_000_000_000 + n)
}

/// Note `n`, unread, with the hash `hash`.
fn note(n: u64, hash: u64) -> Value {
    json!({
        "id": id(n).0,
        "type": "like",
        "read": 0,
        "timestamp": rfc3339(T + n as i64),
        "title": "First",
        "icon": "",
        "noticon": "",
        "url": "",
        "note_hash": hash,
        "subject": [],
    })
}

fn rfc3339(time: i64) -> String {
    date(time).expect("a valid time").0.to_rfc3339()
}

/// Note `n` with one field changed.
fn note_with(n: u64, hash: u64, field: &str, value: Value) -> Value {
    let mut note = note(n, hash);
    note[field] = value;
    note
}

/// A list of notes' IDs and hashes.
fn list(notes: &[(u64, u64)]) -> Value {
    let notes: Vec<Value> = notes
        .iter()
        .map(|(n, hash)| json!({ "id": id(*n).0, "note_hash": hash }))
        .collect();
    json!({ "last_seen_time": T, "notes": notes })
}

fn page(notes: &[Value]) -> Value {
    json!({ "last_seen_time": T, "notes": notes })
}

/// A page the server stopped building before its end.
fn cut_page(notes: &[Value]) -> Value {
    json!({ "last_seen_time": T, "notes": notes, "incomplete": true })
}

/// A service that downloads the newest 2 notes and lists 4, with a clock and a server to script.
struct World {
    service: NotificationService,
    executor: Arc<ScriptedExecutor>,
    cache: Arc<WpApiCache>,
    now: Arc<AtomicI64>,
}

impl World {
    fn new() -> Self {
        let cache = WpApiCache::new(None).expect("an in-memory cache opens");
        cache.perform_migrations().expect("the migrations run");
        let cache = Arc::new(cache);
        let executor = Arc::new(ScriptedExecutor::default());
        let now = Arc::new(AtomicI64::new(T + 1_000));
        let clock = now.clone();
        let service = NotificationService::with_clock(
            delegate(executor.clone()),
            cache.clone(),
            WpComUserId(1),
            ENGLISH,
            Arc::new(move || {
                let seconds = clock.load(Ordering::SeqCst) as u64;
                SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
            }),
        )
        .expect("the service starts");
        Self {
            service: NotificationService {
                newest_size: 2,
                list_size: 4,
                ..service
            },
            executor,
            cache,
            now,
        }
    }

    /// A service that has synced notes 4 to 1, each with the hash `n`.
    async fn synced() -> Self {
        let world = Self::new();
        let result = world
            .sync(
                NotificationTab::All,
                &[
                    list(&[(4, 4), (3, 3), (2, 2), (1, 1)]),
                    page(&[note(4, 4), note(3, 3)]),
                    page(&[note(2, 2), note(1, 1)]),
                ],
            )
            .await;
        assert_eq!(result.downloaded_count, 4);
        world.executor.clear_sent();
        world
    }

    fn wait(&self, seconds: i64) {
        self.now.fetch_add(seconds, Ordering::SeqCst);
    }

    /// Syncs `tab` with these answers: the list, the newest notes, then the other requests' in order.
    async fn sync(&self, tab: NotificationTab, answers: &[Value]) -> NotificationSyncResult {
        self.answer(answers);
        let result = self.service.sync(tab).await.expect("the sync succeeds");
        assert_eq!(self.executor.steps_left(), 0, "Every answer is used");
        result
    }

    /// Syncs when notes 4 and 3 haven't changed, so only the notes after them matter.
    async fn sync_below(&self, listed: &[(u64, u64)], answers: &[Value]) -> NotificationSyncResult {
        let listed: Vec<_> = [(4, 4), (3, 3)].iter().chain(listed).copied().collect();
        let mut all = vec![list(&listed), page(&[note(4, 4), note(3, 3)])];
        all.extend_from_slice(answers);
        self.sync(NotificationTab::All, &all).await
    }

    fn answer(&self, answers: &[Value]) {
        for answer in answers {
            self.executor.push(Step::Respond(200, answer.clone()));
        }
    }

    /// The stored notes that `tab` shows.
    fn notes(&self, tab: NotificationTab) -> Vec<WpComNotification> {
        self.service.cached_notes(tab).expect("the notes are read")
    }

    /// The stored notes, newest first, by their `n`.
    fn shown(&self) -> Vec<u64> {
        self.notes(NotificationTab::All)
            .iter()
            .map(|note| note.id.0 - id(0).0)
            .collect()
    }

    fn info(&self) -> NotificationsInfo {
        self.service.info().expect("the info is read")
    }

    /// Each request's query parameters.
    fn requests(&self) -> Vec<BTreeMap<String, String>> {
        self.executor
            .sent()
            .iter()
            .map(|sent| {
                let url = Url::parse(&sent.url).expect("a valid URL");
                url.query_pairs().into_owned().collect()
            })
            .collect()
    }

    /// The notes that each request after a sync's first two asked for by ID, by their `n`, and whether
    /// it asked only for their hashes.
    fn asked(&self) -> Vec<(Vec<u64>, bool)> {
        self.requests()
            .iter()
            .filter_map(|request| {
                let ids = request
                    .get("ids")?
                    .split(',')
                    .map(|text| text.parse::<u64>().expect("an ID") - id(0).0)
                    .collect();
                Some((ids, request["fields"] == "id,note_hash"))
            })
            .collect()
    }
}

fn downloaded(ns: &[u64]) -> (Vec<u64>, bool) {
    (ns.to_vec(), false)
}

fn listed_by_id(ns: &[u64]) -> (Vec<u64>, bool) {
    (ns.to_vec(), true)
}

// The newest notes

#[tokio::test]
async fn test_a_first_sync_stores_the_listed_notes() {
    let world = World::synced().await;
    assert_eq!(world.shown(), [4, 3, 2, 1]);
    let info = world.info();
    assert_eq!(info.note_count, 4);
    assert_eq!(info.last_synced_at, date(T + 1_000));
    assert_eq!(info.last_seen_time, date(T));
}

#[tokio::test]
async fn test_a_sync_asks_for_a_tabs_list_and_its_newest_notes() {
    let world = World::new();
    world
        .sync(NotificationTab::Likes, &[list(&[]), page(&[])])
        .await;
    let [list, newest] = &world.requests()[..] else {
        panic!("Expected two requests");
    };
    assert_eq!(list["fields"], "id,note_hash");
    assert_eq!(list["number"], "4");
    assert!(newest["fields"].ends_with(",header,body,note_context"));
    assert_eq!(newest["number"], "2");
    for request in [list, newest] {
        assert_eq!(request["type"], "like,comment_like");
        assert_eq!(request["locale"], "en");
    }
    assert_eq!(world.info().last_synced_at, None, "It's the All tab's");
}

/// Such as a note marked read on another device: its hash stays the same.
#[tokio::test]
async fn test_a_change_to_a_newest_note_shows_though_its_hash_is_the_same() {
    let world = World::synced().await;
    world
        .sync(
            NotificationTab::All,
            &[
                list(&[(4, 4), (3, 3), (2, 2), (1, 1)]),
                page(&[note(4, 4), note_with(3, 3, "read", json!(1))]),
            ],
        )
        .await;
    let read: Vec<bool> = world
        .notes(NotificationTab::All)
        .iter()
        .map(|note| note.read)
        .collect();
    assert_eq!(read, [false, true, false, false]);
}

#[derive(Default)]
struct Hooks(Mutex<Vec<UpdateHook>>);

impl DatabaseDelegate for Hooks {
    fn did_update(&self, hook: UpdateHook) {
        self.0.lock().expect("the hooks aren't poisoned").push(hook);
    }
}

/// An app reloads its list on a relevant update, so a sync that finds nothing new mustn't cause one.
#[tokio::test]
async fn test_a_sync_that_changes_nothing_sends_two_requests_and_tells_the_list_nothing() {
    let world = World::synced().await;
    let hooks = Arc::new(Hooks::default());
    world.cache.start_listening_for_updates(hooks.clone());
    world.sync_below(&[(2, 2), (1, 1)], &[]).await;
    let relevant = |hooks: &Hooks| {
        let hooks = hooks.0.lock().expect("the hooks aren't poisoned");
        hooks
            .iter()
            .filter(|hook| world.service.is_relevant_update(hook))
            .map(|hook| hook.action.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(world.requests().len(), 2);
    assert_eq!(relevant(&hooks), []);

    world
        .sync_below(&[(2, 22), (1, 1)], &[page(&[note(2, 22)])])
        .await;
    assert_eq!(relevant(&hooks), [HookAction::Update]);
}

/// A listed note that isn't on the page of the newest, though older ones are, didn't come.
#[tokio::test]
async fn test_a_newest_note_that_did_not_come_is_asked_for_by_id() {
    let world = World::synced().await;
    let result = world
        .sync(
            NotificationTab::All,
            &[
                list(&[(4, 4), (3, 3), (2, 2), (1, 1)]),
                page(&[note(4, 4), note(2, 2)]),
                page(&[]),
                list(&[(3, 3), (4, 4)]),
            ],
        )
        .await;
    assert_eq!(world.asked(), [downloaded(&[3]), listed_by_id(&[3, 4])]);
    assert_eq!(result.missing_count, 1);
    assert_eq!(world.shown(), [4, 3, 2, 1]);
}

// The notes after the newest

#[tokio::test]
async fn test_a_note_whose_hash_changed_is_downloaded() {
    let world = World::synced().await;
    world
        .sync_below(
            &[(2, 22), (1, 1)],
            &[page(&[note_with(2, 22, "title", json!("Second"))])],
        )
        .await;
    assert_eq!(world.asked(), [downloaded(&[2])]);
    assert_eq!(
        world.notes(NotificationTab::All)[2].title.as_deref(),
        Some("Second")
    );
}

#[tokio::test]
async fn test_notes_in_the_old_language_are_downloaded_though_their_hash_is_the_same() {
    let world = World::synced().await;
    world.service.set_language(WPComLanguage::PortugueseBrazil);
    world
        .sync_below(&[(2, 2), (1, 1)], &[page(&[note(2, 2), note(1, 1)])])
        .await;
    assert_eq!(world.asked(), [downloaded(&[2, 1])]);
    assert!(
        world
            .requests()
            .iter()
            .all(|request| request["locale"] == "pt-br")
    );
    world.executor.clear_sent();
    world.sync_below(&[(2, 2), (1, 1)], &[]).await;
    assert_eq!(world.asked(), []);
}

/// The service's language is the only one in the address.
#[tokio::test]
async fn test_the_delegates_language_is_not_sent() {
    #[derive(Debug)]
    struct German;
    impl WpComLanguageProvider for German {
        fn current_language(&self) -> Option<WPComLanguage> {
            Some(WPComLanguage::German)
        }
    }
    let world = World::new();
    let service = NotificationService::new(
        WpApiClientDelegate {
            language_provider: Some(Arc::new(German)),
            ..delegate(world.executor.clone())
        },
        world.cache.clone(),
        WpComUserId(1),
        ENGLISH,
    )
    .expect("the service starts");
    world.answer(&[list(&[]), page(&[])]);
    service
        .sync(NotificationTab::All)
        .await
        .expect("the sync succeeds");
    for sent in world.executor.sent() {
        assert!(sent.url.contains("locale=en"), "{}", sent.url);
        assert!(!sent.url.contains("=de"), "{}", sent.url);
    }
}

/// Note 1 got another like, so it's listed before note 2. Its hash is still the old one.
#[tokio::test]
async fn test_a_note_that_moved_is_downloaded_though_its_hash_is_the_same() {
    let world = World::synced().await;
    let moved = note_with(1, 1, "timestamp", json!(rfc3339(T + 2)));
    let result = world.sync_below(&[(1, 1), (2, 2)], &[page(&[moved])]).await;
    assert_eq!(world.asked(), [downloaded(&[1])]);
    assert_eq!(result.downloaded_count, 3);
}

/// Note 4 is as new as it was, and note 3 moved back past the others: a like was withdrawn. Only
/// note 3's time is wrong, but the list alone can't say so.
#[tokio::test]
async fn test_a_note_that_moved_back_is_found_from_the_notes_around_it() {
    let world = World::synced().await;
    let moved = note_with(3, 3, "timestamp", json!(rfc3339(T + 1)));
    world
        .sync(
            NotificationTab::All,
            &[
                list(&[(4, 4), (2, 2), (1, 1), (3, 3)]),
                page(&[note(4, 4), note(2, 2)]),
                page(&[moved]),
            ],
        )
        .await;
    assert_eq!(world.asked(), [downloaded(&[3])]);
}

#[rstest]
#[case::in_order(&[9, 7, 7, 2], &[], &[])]
#[case::one_moved_up(&[1, 9, 7, 5], &[], &[0])]
#[case::one_moved_down(&[9, 7, 5, 8], &[], &[3])]
#[case::a_fresh_note_is_right(&[3, 5], &[0], &[1])]
#[case::a_fresh_older_note_is_right(&[3, 5], &[1], &[0])]
#[case::fresh_notes_are_never_returned(&[3, 5], &[0, 1], &[])]
#[case::no_notes(&[], &[], &[])]
fn test_misplaced(#[case] times: &[i64], #[case] fresh: &[u64], #[case] expected: &[u64]) {
    let listed: Vec<_> = (0..).map(id).zip(times.iter().copied()).collect();
    let fresh = fresh.iter().map(|n| id(*n)).collect();
    let expected: Vec<_> = expected.iter().map(|n| id(*n)).collect();
    assert_eq!(misplaced(&listed, &fresh), expected);
}

/// Note 1 was marked unread on another device, which leaves its hash and time as they were.
#[tokio::test]
async fn test_a_note_stored_as_read_that_the_unread_tab_lists_is_downloaded() {
    let world = World::new();
    let read = |n| note_with(n, n, "read", json!(1));
    let first = [
        list(&[(4, 4), (3, 3), (1, 1)]),
        page(&[note(4, 4), note(3, 3)]),
        page(&[read(1)]),
    ];
    world.sync(NotificationTab::All, &first).await;
    assert_eq!(world.notes(NotificationTab::Unread).len(), 2);
    world
        .sync(
            NotificationTab::Unread,
            &[
                list(&[(4, 4), (3, 3), (1, 1)]),
                page(&[note(4, 4), note(3, 3)]),
                page(&[note(1, 1)]),
            ],
        )
        .await;
    assert_eq!(world.notes(NotificationTab::Unread).len(), 3);
}

// Notes that don't come

#[tokio::test]
async fn test_a_changed_note_that_does_not_come_is_kept_for_a_day() {
    let world = World::synced().await;
    let listed = [(2, 22), (1, 1)];
    let did_not_come = [page(&[]), list(&[(2, 22), (4, 4)])];
    for _ in 0..2 {
        let result = world.sync_below(&listed, &did_not_come).await;
        assert_eq!(result.missing_count, 1);
        assert_eq!(world.shown(), [4, 3, 2, 1]);
        world.wait(DAY - 1);
    }
    // Most of a second day has passed.
    world.sync_below(&listed, &did_not_come).await;
    assert_eq!(world.shown(), [4, 3, 1]);
    assert_eq!(world.info().listed_only_count, 1);
}

/// Note 3 didn't come among the newest. Two new notes push it down, where only hashes would count.
#[tokio::test]
async fn test_a_kept_note_is_asked_for_again_though_its_hash_is_the_same() {
    let world = World::synced().await;
    let without_3 = [
        list(&[(4, 4), (3, 3), (2, 2), (1, 1)]),
        page(&[note(4, 4), note(2, 2)]),
        page(&[]),
        list(&[(3, 3), (4, 4)]),
    ];
    world.sync(NotificationTab::All, &without_3).await;
    world.executor.clear_sent();
    world
        .sync(
            NotificationTab::All,
            &[
                list(&[(6, 6), (5, 5), (4, 4), (3, 3)]),
                page(&[note(6, 6), note(5, 5)]),
                page(&[note(3, 3)]),
            ],
        )
        .await;
    assert_eq!(world.asked(), [downloaded(&[3])]);
}

#[tokio::test]
async fn test_a_kept_note_that_comes_again_starts_a_new_day() {
    let world = World::synced().await;
    let listed = [(2, 22), (1, 1)];
    let did_not_come = [page(&[]), list(&[(2, 22), (4, 4)])];
    world.sync_below(&listed, &did_not_come).await;
    world.wait(DAY - 1);
    world.sync_below(&listed, &[page(&[note(2, 22)])]).await;
    world.wait(DAY - 1);
    world.sync_below(&[(2, 23), (1, 1)], &did_not_come).await;
    assert_eq!(world.shown(), [4, 3, 2, 1]);
}

/// A listed-only note, last asked for `waited` seconds ago with the hash 22.
#[rstest]
#[case::the_same_hash(DAY - 1, 22, false)]
#[case::the_same_hash_a_day_later(DAY, 22, true)]
#[case::a_new_hash_too_soon(ASK_AGAIN_AFTER_CHANGE - 1, 23, false)]
#[case::a_new_hash(ASK_AGAIN_AFTER_CHANGE, 23, true)]
#[case::a_clock_moved_back(-60, 22, true)]
#[tokio::test]
async fn test_when_a_listed_only_note_is_asked_for_again(
    #[case] waited: i64,
    #[case] hash: u64,
    #[case] is_asked: bool,
) {
    let world = World::new();
    world
        .sync_below(&[(2, 22)], &[page(&[]), list(&[(2, 22), (4, 4)])])
        .await;
    assert_eq!(world.info().listed_only_count, 1);
    world.executor.clear_sent();
    world.wait(waited);
    let answers = if is_asked {
        vec![page(&[note(2, hash)])]
    } else {
        vec![]
    };
    world.sync_below(&[(2, hash)], &answers).await;
    assert_eq!(world.shown().contains(&2), is_asked);
}

#[tokio::test]
async fn test_a_note_that_cannot_be_parsed_is_counted() {
    let world = World::new();
    let broken = note_with(3, 3, "read", json!("yes"));
    let result = world
        .sync(
            NotificationTab::All,
            &[list(&[(4, 4), (3, 3)]), page(&[note(4, 4), broken])],
        )
        .await;
    assert_eq!(result.missing_count, 1);
    assert_eq!(world.shown(), [4]);
    assert_eq!(world.info().unparsable_count, 1);
}

#[tokio::test]
async fn test_the_notes_a_cut_page_left_out_are_asked_for_again() {
    let world = World::synced().await;
    let result = world
        .sync_below(
            &[(2, 22), (1, 11)],
            &[cut_page(&[note(2, 22)]), page(&[note(1, 11)])],
        )
        .await;
    assert_eq!(world.asked(), [downloaded(&[2, 1]), downloaded(&[1])]);
    assert_eq!(result.missing_count, 0);
}

#[tokio::test]
async fn test_the_notes_of_a_cut_page_with_no_notes_are_asked_for_one_at_a_time() {
    let world = World::synced().await;
    let result = world
        .sync_below(
            &[(2, 22), (1, 11)],
            &[
                cut_page(&[]),
                page(&[]),
                page(&[note(1, 11)]),
                list(&[(2, 22), (4, 4)]),
            ],
        )
        .await;
    assert_eq!(
        world.asked()[..3],
        [downloaded(&[2, 1]), downloaded(&[2]), downloaded(&[1])]
    );
    assert_eq!(result.missing_count, 1);
}

/// The server stopped after note 4. Note 3 is one of the newest too, so it's asked for by ID, and it's
/// up to date though its hash is the same. Notes 2 and 1 aren't.
#[tokio::test]
async fn test_the_newest_notes_that_a_cut_page_left_out_are_asked_for_by_id() {
    let world = World::synced().await;
    world
        .sync(
            NotificationTab::All,
            &[
                list(&[(4, 4), (3, 3), (2, 2), (1, 1)]),
                cut_page(&[note(4, 4)]),
                page(&[note_with(3, 3, "read", json!(1))]),
            ],
        )
        .await;
    assert_eq!(world.asked(), [downloaded(&[3])]);
    assert!(world.notes(NotificationTab::All)[1].read);
}

/// A later version of the library can parse notes differently from the one that stored them.
#[tokio::test]
async fn test_a_stored_note_that_cannot_be_parsed_is_downloaded_again() {
    let world = World::synced().await;
    world.cache.execute(|connection| {
        connection
            .execute(
                "UPDATE notifications SET json = '{}' WHERE note_id = ?1",
                [id(1).0],
            )
            .expect("the note is changed")
    });
    assert_eq!(world.shown(), [4, 3, 2]);
    world
        .sync_below(&[(2, 2), (1, 1)], &[page(&[note(1, 1)])])
        .await;
    assert_eq!(world.shown(), [4, 3, 2, 1]);
    world.executor.clear_sent();
    world.sync_below(&[(2, 2), (1, 1)], &[]).await;
    assert_eq!(world.asked(), [], "It's asked for once");
}

// Notes that aren't listed

#[tokio::test]
async fn test_only_a_note_the_server_does_not_have_is_deleted() {
    let world = World::synced().await;
    let moved = note_with(2, 2, "timestamp", json!(rfc3339(T)));
    let result = world
        .sync_below(&[], &[list(&[(2, 2)]), page(&[moved])])
        .await;
    assert_eq!(world.asked(), [listed_by_id(&[2, 1, 4]), downloaded(&[2])]);
    assert_eq!(result.deleted_count, 1);
    assert_eq!(world.shown(), [4, 3, 2]);
}

/// A full list goes back to its oldest note, so it says nothing of the notes before that.
#[tokio::test]
async fn test_a_full_list_leaves_older_notes_alone() {
    let world = World::synced().await;
    world
        .sync(
            NotificationTab::All,
            &[
                list(&[(6, 6), (5, 5), (4, 4), (3, 3)]),
                page(&[note(6, 6), note(5, 5)]),
            ],
        )
        .await;
    assert_eq!(world.asked(), []);
    assert_eq!(world.shown(), [6, 5, 4, 3, 2, 1]);
}

/// Note 1 got another like, and it's the oldest note of the list: note 2 isn't on it because the list
/// ends there. With note 1's old time, note 2 would look like it's missing.
#[tokio::test]
async fn test_the_oldest_listed_notes_time_is_checked_before_asking_for_others() {
    let world = World::synced().await;
    let moved = note_with(1, 1, "timestamp", json!(rfc3339(T + 3)));
    world
        .sync(
            NotificationTab::All,
            &[
                list(&[(5, 5), (4, 4), (3, 3), (1, 1)]),
                page(&[note(5, 5), note(4, 4)]),
                page(&[moved]),
            ],
        )
        .await;
    assert_eq!(world.asked(), [downloaded(&[1])]);
    assert_eq!(world.shown().len(), 5);
}

/// Note 3 moved back to the end of the list and didn't come, so its stored time is too new. The list
/// goes back to note 1 at least, so note 2 is missing from it.
#[tokio::test]
async fn test_a_note_that_did_not_come_does_not_say_how_far_a_list_goes() {
    let world = World::synced().await;
    let result = world
        .sync(
            NotificationTab::All,
            &[
                list(&[(5, 5), (4, 4), (1, 1), (3, 33)]),
                page(&[note(5, 5), note(4, 4)]),
                page(&[note(1, 1)]),
                list(&[(5, 5)]),
                list(&[(3, 33), (5, 5)]),
            ],
        )
        .await;
    assert_eq!(
        world.asked(),
        [
            downloaded(&[1, 3]),
            listed_by_id(&[2, 5]),
            listed_by_id(&[3, 5])
        ]
    );
    assert_eq!(result.deleted_count, 1);
    assert_eq!(world.shown(), [5, 4, 3, 1]);
}

#[tokio::test]
async fn test_an_unread_note_that_was_read_leaves_the_unread_tab_and_stays_stored() {
    let world = World::synced().await;
    world
        .sync(
            NotificationTab::Unread,
            &[
                list(&[(4, 4), (3, 3), (2, 2)]),
                page(&[note(4, 4), note(3, 3)]),
                list(&[(1, 1)]),
                page(&[note_with(1, 1, "read", json!(1))]),
            ],
        )
        .await;
    assert_eq!(world.notes(NotificationTab::Unread).len(), 3);
    assert_eq!(world.shown(), [4, 3, 2, 1]);
}

/// When a query fails on the server, its answer has no notes. An entry that can't be parsed may be any
/// note. Neither says that note 1 is gone.
#[rstest]
#[case::no_notes(json!([]))]
#[case::an_entry_that_cannot_be_parsed(json!([{ "id": id(4).0, "note_hash": 4 }, { "id": "unclear" }]))]
#[tokio::test]
async fn test_an_unclear_answer_deletes_nothing(#[case] notes: Value) {
    let world = World::synced().await;
    let unclear = json!({ "last_seen_time": T, "notes": notes });
    let result = world.sync_below(&[(2, 2)], &[unclear]).await;
    assert_eq!((result.missing_count, result.deleted_count), (1, 0));
    assert_eq!(world.shown(), [4, 3, 2, 1]);
}

/// Only the query for the list fails. Taking the empty list at its word would ask about every stored
/// note and download them all.
#[tokio::test]
async fn test_a_failed_list_does_not_download_every_stored_note() {
    let world = World::synced().await;
    let newest = page(&[note(4, 4), note(3, 3)]);
    world.sync(NotificationTab::All, &[list(&[]), newest]).await;
    assert_eq!(world.asked(), []);
    assert_eq!(world.shown(), [4, 3, 2, 1]);
}

/// Every query fails: the list, the newest notes, and what's asked by ID.
#[tokio::test]
async fn test_a_server_whose_queries_fail_deletes_nothing() {
    let world = World::synced().await;
    let result = world
        .sync(NotificationTab::All, &[list(&[]), page(&[]), list(&[])])
        .await;
    assert_eq!(result.deleted_count, 0);
    assert_eq!(world.shown(), [4, 3, 2, 1]);
}

/// The server deletes some notes when it builds them, such as one about a comment in the trash.
#[tokio::test]
async fn test_a_note_the_server_deletes_while_building_it_goes_in_the_same_sync() {
    let world = World::synced().await;
    let result = world
        .sync_below(&[(2, 22), (1, 1)], &[page(&[]), list(&[(4, 4)])])
        .await;
    assert_eq!((result.missing_count, result.deleted_count), (0, 1));
    assert_eq!(world.shown(), [4, 3, 1]);
}

/// Notes 2 and 1 got likes, and their stored times are still in the right order. Note 1 is downloaded
/// to see how far back the list goes, and its new time shows that note 2's is out of date.
#[tokio::test]
async fn test_the_oldest_notes_new_time_can_show_that_another_is_out_of_date() {
    let world = World::synced().await;
    let moved = |n: u64, to| note_with(n, n, "timestamp", json!(rfc3339(T + to)));
    world
        .sync(
            NotificationTab::All,
            &[
                list(&[(9, 9), (8, 8), (2, 2), (1, 1)]),
                page(&[note(9, 9), note(8, 8)]),
                page(&[moved(1, 6)]),
                page(&[moved(2, 7)]),
            ],
        )
        .await;
    assert_eq!(world.asked(), [downloaded(&[1]), downloaded(&[2])]);
    assert_eq!(world.shown(), [9, 8, 2, 1, 4, 3]);
}

/// A listed-only note that's deleted on the server is never listed again.
#[tokio::test]
async fn test_a_listed_only_note_that_is_gone_is_forgotten_after_a_day() {
    let world = World::new();
    world
        .sync_below(&[(2, 2)], &[page(&[]), list(&[(2, 2), (4, 4)])])
        .await;
    world.wait(DAY - 1);
    world.sync_below(&[], &[]).await;
    assert_eq!(world.info().listed_only_count, 1);
    world.wait(1);
    let result = world.sync_below(&[], &[list(&[(4, 4)])]).await;
    assert_eq!(result.deleted_count, 1);
    assert_eq!(world.info().listed_only_count, 0);
}

// One note at a time

#[rstest]
#[case::it_came(&[page(&[note_with(1, 1, "title", json!("Second"))])], NotificationRefreshResult::Stored, Some("Second"))]
#[case::it_is_gone(&[page(&[]), list(&[(4, 4)])], NotificationRefreshResult::Deleted, None)]
#[case::the_answer_is_unclear(&[page(&[]), list(&[])], NotificationRefreshResult::Unavailable, Some("First"))]
#[case::it_did_not_come(&[page(&[]), list(&[(1, 1), (4, 4)])], NotificationRefreshResult::Unavailable, Some("First"))]
#[tokio::test]
async fn test_refreshing_a_note(
    #[case] answers: &[Value],
    #[case] expected: NotificationRefreshResult,
    #[case] title: Option<&str>,
) {
    let world = World::synced().await;
    world.answer(answers);
    let result = world.service.refresh_note(id(1)).await;
    assert_eq!(result.expect("the refresh succeeds"), expected);
    let notes = world.notes(NotificationTab::All);
    let note = notes.iter().find(|note| note.id == id(1));
    assert_eq!(note.and_then(|note| note.title.as_deref()), title);
}

#[tokio::test]
async fn test_refreshing_a_note_that_did_not_come_for_a_day_stops_keeping_it() {
    let world = World::synced().await;
    for is_shown in [true, false] {
        world.answer(&[page(&[]), list(&[(1, 1), (4, 4)])]);
        let result = world.service.refresh_note(id(1)).await;
        assert_eq!(
            result.expect("the refresh succeeds"),
            NotificationRefreshResult::Unavailable
        );
        assert_eq!(world.shown().contains(&1), is_shown);
        world.wait(DAY);
    }
}

#[tokio::test]
async fn test_removing_a_note_sends_nothing() {
    let world = World::synced().await;
    let remove = || async {
        world
            .service
            .remove_note(id(1))
            .await
            .expect("it's removed")
    };
    assert!(remove().await);
    assert!(!remove().await);
    assert_eq!(world.shown(), [4, 3, 2]);
    assert!(world.requests().is_empty());
}

/// The refresh is called while the sync's first request is in flight. It sends its own only after the
/// sync has stored what it got.
#[tokio::test]
async fn test_calls_take_turns() {
    let world = World::new();
    let (release, held) = oneshot::channel();
    world
        .executor
        .push(Step::Hold(held, 200, list(&[(2, 2), (1, 1)])));
    let refreshed = note_with(1, 1, "title", json!("Second"));
    world.answer(&[page(&[note(2, 2), note(1, 1)]), page(&[refreshed])]);

    let sync = world.service.sync(NotificationTab::All);
    let refresh = world.service.refresh_note(id(1));
    let release = async {
        assert_eq!(world.requests().len(), 2, "The refresh waits");
        release.send(()).expect("the sync is waiting");
    };
    let (synced, refreshed, ()) = futures::join!(sync, refresh, release);
    synced.expect("the sync succeeds");
    refreshed.expect("the refresh succeeds");
    assert_eq!(world.asked(), [downloaded(&[1])]);
    let notes = world.notes(NotificationTab::All);
    assert_eq!(notes[1].title.as_deref(), Some("Second"));
}

/// The answer comes after the user signed out, so it must not bring the account's notes back.
#[tokio::test]
async fn test_a_sync_stores_nothing_after_the_user_signed_out() {
    let world = World::synced().await;
    let (release, held) = oneshot::channel();
    world.executor.push(Step::Hold(held, 200, list(&[(5, 5)])));
    world.answer(&[page(&[note(5, 5)])]);
    let sign_out = async {
        let removed = world.cache.remove_wordpress_com_account(WpComUserId(1));
        assert_eq!(removed, Ok(true));
        release.send(()).expect("the sync is waiting");
    };
    let (synced, ()) = futures::join!(world.service.sync(NotificationTab::All), sign_out);
    assert!(matches!(synced, Err(NotificationServiceError::Database(_))));
    let stored: i64 = world.cache.execute(|connection| {
        connection
            .query_row("SELECT COUNT(*) FROM notifications", [], |row| row.get(0))
            .expect("the notes are counted")
    });
    assert_eq!(stored, 0);
}

/// The newest notes are stored by the time the download of note 2 fails.
#[tokio::test]
async fn test_a_sync_that_fails_halfway_keeps_what_it_stored() {
    let world = World::synced().await;
    world.wait(60);
    let listed = [(4, 4), (3, 3), (2, 22), (1, 1)];
    let newest = [note(4, 4), note_with(3, 3, "read", json!(1))];
    world.answer(&[list(&listed), page(&newest)]);
    world.executor.push(Step::TimedOut);
    let result = world.service.sync(NotificationTab::All).await;
    assert!(matches!(result, Err(NotificationServiceError::Api(_))));
    assert!(world.notes(NotificationTab::All)[1].read);
    assert_eq!(world.info().last_synced_at, date(T + 1_000));

    world
        .sync(
            NotificationTab::All,
            &[list(&listed), page(&newest), page(&[note(2, 22)])],
        )
        .await;
    assert_eq!(world.info().last_synced_at, date(T + 1_060));
}

#[tokio::test]
async fn test_a_failed_sync_changes_nothing() {
    let world = World::synced().await;
    let before = world.info();
    world.wait(60);
    world.executor.push(Step::Offline);
    world.executor.push(Step::Offline);
    let result = world.service.sync(NotificationTab::All).await;
    assert!(matches!(result, Err(NotificationServiceError::Api(_))));
    assert_eq!(world.info(), before);
    assert_eq!(world.shown(), [4, 3, 2, 1]);
}
