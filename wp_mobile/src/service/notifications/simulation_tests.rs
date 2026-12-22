//! The service against a fake server that random things happen to: new notes, likes, withdrawn likes,
//! notes read and unread on other devices, deletions, notes that stop coming, and changes of language.
//! After a sync that nothing happened during, what the cache shows is compared with what the server has.
//!
//! The fake keeps the rules of the API that a sync depends on:
//!
//! - A list is newest first, and has 200 notes at most.
//! - A new event changes a note's time, and leaves its hash.
//! - Building a note whole can give it a new hash. In a list, a note without one gets a new one every
//!   time.
//! - A request in a new language gives new hashes to the notes it matches.
//! - A page leaves out a note that doesn't come, and doesn't say so. A page can also be cut short.

use super::*;
use crate::testing::scripted::delegate;
use async_trait::async_trait;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use url::Url;
use wp_api::prelude::*;
use wp_api::request::{NetworkRequestAccessor, RequestContext, WpMultipartFormRequest};
use wp_mobile_cache::WpApiCache;

const START: i64 = 1_800_000_000;

const TABS: [NotificationTab; 5] = [
    NotificationTab::All,
    NotificationTab::Unread,
    NotificationTab::Comments,
    NotificationTab::Subscribers,
    NotificationTab::Likes,
];

const TYPES: [&str; 5] = ["like", "comment_like", "comment", "follow", "a_later_type"];

/// What the server looks for in a note's name to find a type's notes. The names have the type's own at
/// the start, so `like` finds `comment-like` notes too.
fn name(note_type: &str) -> &str {
    match note_type {
        "comment_like" => "comment-like",
        "comment" => "mod-comment",
        other => other,
    }
}

/// Numbers that look random and are the same on every run.
#[derive(Debug)]
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }

    fn one_in(&mut self, chance: u64) -> bool {
        self.below(chance) == 0
    }
}

#[derive(Debug, Clone)]
struct Note {
    id: u64,
    note_type: &'static str,
    time: i64,
    is_unread: bool,
    /// How many events the note has had, which its title says.
    events: u32,
    hash: Option<u64>,
    /// Whether the note comes when it's asked for.
    is_available: bool,
}

#[derive(Debug)]
struct Server {
    notes: Vec<Note>,
    now: i64,
    last_id: u64,
    last_hash: u64,
    last_language: String,
    random: Random,
    /// Whether pages are cut short now and then.
    cuts_pages: bool,
    /// Whether things happen between a sync's requests too.
    changes_between_requests: bool,
}

impl Server {
    fn new_hash(&mut self) -> u64 {
        self.last_hash += 1;
        self.last_hash
    }

    /// The notes of a tab, newest first, as their positions in `notes`.
    fn rows(&self, matches: impl Fn(&Note) -> bool) -> Vec<usize> {
        let mut rows: Vec<usize> = (0..self.notes.len())
            .filter(|row| matches(&self.notes[*row]))
            .collect();
        rows.sort_by_key(|row| (-self.notes[*row].time, self.notes[*row].id));
        rows.truncate(MAX_LIST_SIZE);
        rows
    }

    fn answer(&mut self, query: &HashMap<String, String>) -> Value {
        let ids: Option<Vec<u64>> = query.get("ids").map(|ids| {
            ids.split(',')
                .map(|id| id.parse().expect("an ID"))
                .collect()
        });
        let types: Option<Vec<&str>> = query.get("type").map(|types| types.split(',').collect());
        let rows = self.rows(|note| {
            ids.as_ref().is_none_or(|ids| ids.contains(&note.id))
                && (!query.contains_key("unread") || note.is_unread)
                && types.as_ref().is_none_or(|types| {
                    types
                        .iter()
                        .any(|asked| name(note.note_type).contains(name(asked)))
                })
        });
        let language = query["locale"].clone();
        if self.last_language != language {
            let hash = self.new_hash();
            for row in &rows {
                self.notes[*row].hash = Some(hash);
            }
            self.last_language = language.clone();
        }

        let number: usize = query["number"].parse().expect("a number");
        let mut page = json!({ "last_seen_time": START });
        page["notes"] = if query["fields"] == "id,note_hash" {
            rows.iter()
                .take(number)
                .map(|row| {
                    let hash = self.notes[*row].hash.unwrap_or_else(|| self.new_hash());
                    json!({ "id": self.notes[*row].id, "note_hash": hash })
                })
                .collect()
        } else {
            let mut built = Vec::new();
            for (index, row) in rows.into_iter().enumerate() {
                if built.len() == number {
                    break;
                }
                if index > 0 && self.cuts_pages && self.random.one_in(60) {
                    page["incomplete"] = json!(true);
                    break;
                }
                if self.notes[row].is_available {
                    built.push(self.build(row, &language));
                }
            }
            built.into()
        };
        page
    }

    fn build(&mut self, row: usize, language: &str) -> Value {
        // Building a note again gives it a new hash now and then, with nothing to see.
        let hash = match self.notes[row].hash {
            Some(hash) if !self.random.one_in(10) => hash,
            _ => self.new_hash(),
        };
        let note = &mut self.notes[row];
        note.hash = Some(hash);
        json!({
            "id": note.id,
            "type": note.note_type,
            "read": u8::from(!note.is_unread),
            "timestamp": rfc3339(note.time),
            "title": title(note, language),
            "icon": "",
            "noticon": "",
            "url": "",
            "note_hash": hash,
            "subject": [],
        })
    }

    /// Something happens to the account's notes.
    fn change(&mut self) {
        self.now += self.random.below(3) as i64;
        let count = self.notes.len() as u64;
        let what = self.random.below(20);
        if what < 9 || count == 0 {
            self.last_id += 1;
            let has_date = !self.random.one_in(40);
            let note_type = TYPES[self.random.below(TYPES.len() as u64) as usize];
            let is_available = !self.random.one_in(12);
            self.notes.push(Note {
                id: self.last_id,
                note_type,
                time: if has_date { self.now } else { 0 },
                is_unread: true,
                events: 1,
                hash: None,
                is_available,
            });
            return;
        }
        // More happens to newer notes.
        let from_newest = self.random.below(count).min(self.random.below(count)) as usize;
        let row = self.notes.len() - 1 - from_newest;
        let back = self.random.below(200) as i64;
        let now = self.now;
        let note = &mut self.notes[row];
        match what {
            9..=11 => {
                note.time = now;
                note.is_unread = true;
                note.events += 1;
            }
            12 => note.time = (note.time - back).max(0),
            13 => {
                self.notes.remove(row);
            }
            14 => note.is_available = !note.is_available,
            15 => note.is_unread = true,
            _ => note.is_unread = false,
        }
    }
}

fn rfc3339(time: i64) -> String {
    date(time).expect("a valid time").0.to_rfc3339()
}

fn title(note: &Note, language: &str) -> String {
    format!("{} events in {language}", note.events)
}

#[derive(Debug)]
struct ServerExecutor(Mutex<Server>);

#[async_trait]
impl RequestExecutor for ServerExecutor {
    async fn execute(
        &self,
        request: Arc<WpNetworkRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError> {
        let url = Url::parse(&request.url().0).expect("a valid URL");
        let query = url.query_pairs().into_owned().collect();
        let mut server = self.0.lock().expect("the server is up");
        if server.changes_between_requests {
            for _ in 0..server.random.below(4) {
                server.change();
            }
        }
        let answer = server.answer(&query);
        drop(server);
        Ok(WpNetworkResponse {
            body: answer.to_string().into_bytes(),
            status_code: 200,
            response_header_map: Default::default(),
            request_url: request.url(),
            request_method: request.method(),
            request_header_map: Default::default(),
            response_url: None,
        })
    }

    async fn upload(
        &self,
        _request: Arc<WpMultipartFormRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError> {
        unimplemented!("The service uploads nothing")
    }

    async fn sleep(&self, _: u64) {}

    fn cancel(&self, _: Arc<RequestContext>) {}
}

struct World {
    server: Arc<ServerExecutor>,
    service: NotificationService,
    now: Arc<AtomicI64>,
    language: WPComLanguage,
}

impl World {
    fn new(seed: u64) -> Self {
        let cache = WpApiCache::new(None).expect("an in-memory cache opens");
        cache.perform_migrations().expect("the migrations run");
        let server = Arc::new(ServerExecutor(Mutex::new(Server {
            notes: Vec::new(),
            now: START,
            last_id: 10_000_000_000,
            last_hash: 1_000_000,
            last_language: "en".to_string(),
            random: Random(seed),
            cuts_pages: true,
            changes_between_requests: false,
        })));
        let now = Arc::new(AtomicI64::new(START));
        let clock = now.clone();
        let language = WPComLanguage::English;
        let service = NotificationService::with_clock(
            delegate(server.clone()),
            Arc::new(cache),
            WpComUserId(1),
            language,
            Arc::new(move || {
                let seconds = clock.load(Ordering::SeqCst) as u64;
                SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
            }),
        )
        .expect("the service starts");
        Self {
            server,
            service,
            now,
            language,
        }
    }

    fn with_server<T>(&self, act: impl FnOnce(&mut Server) -> T) -> T {
        act(&mut self.server.0.lock().expect("the server is up"))
    }

    async fn sync(&self, tab: NotificationTab) {
        self.now
            .store(self.with_server(|server| server.now), Ordering::SeqCst);
        self.service.sync(tab).await.expect("the sync succeeds");
    }

    /// The server's notes that `tab` shows, newest first.
    fn on_server(&self, tab: NotificationTab) -> Vec<Note> {
        let types = tab.types();
        self.with_server(|server| {
            let rows = server.rows(|note| {
                (types.is_empty() || types.contains(&note.note_type.into()))
                    && (!tab.unread_only() || note.is_unread)
            });
            rows.into_iter()
                .map(|row| server.notes[row].clone())
                .collect()
        })
    }

    /// What's wrong with what `tab` shows right after a sync of it.
    fn check(&self, tab: NotificationTab) -> Vec<String> {
        let mut wrong = Vec::new();
        let cached = self.service.cached_notes(tab).expect("the notes are read");
        let stored: HashMap<u64, &WpComNotification> =
            cached.iter().map(|note| (note.id.0, note)).collect();
        let on_server = self.on_server(tab);
        let language = self.language.slug_str();

        // When the page of the newest is cut, a sync makes up for it from the first 20 notes of the list.
        // Some of those may not come.
        let newest: Vec<&Note> = if self.with_server(|server| server.cuts_pages) {
            let first = on_server.iter().take(NEWEST_SIZE as usize);
            first.filter(|note| note.is_available).collect()
        } else {
            let available = on_server.iter().filter(|note| note.is_available);
            available.take(NEWEST_SIZE as usize).collect()
        };
        for note in newest {
            let expected = (title(note, language), !note.is_unread, note.time);
            let shown = stored.get(&note.id).map(|shown| {
                let title = shown.title.clone().unwrap_or_default();
                (title, shown.read, shown.timestamp.0.timestamp())
            });
            if shown.as_ref() != Some(&expected) {
                wrong.push(format!("newest {}: {shown:?}, not {expected:?}", note.id));
            }
        }

        let listed = &on_server[..on_server.len().min(LIST_SIZE as usize)];
        for note in listed.iter().filter(|note| note.is_available) {
            match stored.get(&note.id) {
                None => wrong.push(format!("listed {} is missing", note.id)),
                Some(shown) if !shown.title.as_ref().is_some_and(|t| t.ends_with(language)) => {
                    wrong.push(format!("listed {} is in another language", note.id));
                }
                Some(_) => {}
            }
        }

        // Every note the tab shows from the time the list covers exists, and belongs in the tab.
        let exists: HashSet<u64> = on_server.iter().map(|note| note.id).collect();
        let unavailable: HashSet<u64> = self.with_server(|server| {
            let notes = server.notes.iter().filter(|note| !note.is_available);
            notes.map(|note| note.id).collect()
        });
        // How far back a full list goes shows only in the time of its oldest note that comes.
        let covered_after = if listed.len() == LIST_SIZE as usize {
            let oldest = listed.iter().rfind(|note| note.is_available);
            oldest.map_or(i64::MAX, |note| note.time)
        } else {
            -1
        };
        for shown in &cached {
            if shown.timestamp.0.timestamp() > covered_after
                && !exists.contains(&shown.id.0)
                && !unavailable.contains(&shown.id.0)
            {
                wrong.push(format!("{} shouldn't be shown", shown.id.0));
            }
        }
        wrong
    }
}

#[tokio::test]
async fn test_the_cache_follows_a_server_that_random_things_happen_to() {
    let mut notes_checked = 0;
    for seed in 1..=30 {
        let mut world = World::new(seed * 7_919);
        for round in 0..20 {
            let tab = world.with_server(|server| {
                server.cuts_pages = server.random.one_in(2);
                for _ in 0..server.random.below(60) {
                    server.change();
                }
                if server.random.one_in(4) {
                    // Another client asks in its own language.
                    server.last_language = "de".to_string();
                }
                server.now += [60, 3_600, 90_000][server.random.below(3) as usize];
                TABS[server.random.below(TABS.len() as u64) as usize]
            });
            if world.with_server(|server| server.random.one_in(6)) {
                world.language = match world.language {
                    WPComLanguage::English => WPComLanguage::PortugueseBrazil,
                    _ => WPComLanguage::English,
                };
                world.service.set_language(world.language);
            }
            // A note that didn't come last time waits before it's asked for again. The first sync
            // after the wait has it.
            world.with_server(|server| server.now += ASK_AGAIN_AFTER);
            if world.with_server(|server| server.random.one_in(3)) {
                // What this sync gets wrong, because of what happens while it runs, the next one fixes.
                world.with_server(|server| server.changes_between_requests = true);
                world.sync(tab).await;
                world.with_server(|server| {
                    server.changes_between_requests = false;
                    server.now += ASK_AGAIN_AFTER;
                });
            }
            world.sync(tab).await;
            let wrong = world.check(tab);
            assert_eq!(
                wrong,
                Vec::<String>::new(),
                "seed {seed}, round {round}, {tab:?}"
            );
            notes_checked += world.on_server(tab).len();
        }
    }
    assert!(
        notes_checked > 20_000,
        "Only {notes_checked} notes were checked"
    );
}

/// Whatever happened before, a sync right after another finds nothing to do but its two requests.
#[tokio::test]
async fn test_a_second_sync_has_nothing_left_to_do() {
    for seed in 1..=30 {
        let world = World::new(seed * 104_729);
        world.with_server(|server| {
            server.cuts_pages = false;
            for _ in 0..200 {
                server.change();
            }
            for note in &mut server.notes {
                note.is_available = true;
            }
        });
        world.sync(NotificationTab::All).await;
        world.with_server(|server| {
            for _ in 0..40 {
                server.change();
            }
            for note in &mut server.notes {
                note.is_available = true;
            }
        });
        world.sync(NotificationTab::All).await;
        let result = world
            .service
            .sync(NotificationTab::All)
            .await
            .expect("the sync succeeds");
        let newest = u64::from(NEWEST_SIZE).min(world.on_server(NotificationTab::All).len() as u64);
        assert_eq!(result.downloaded_count, newest, "seed {seed}");
        assert_eq!((result.missing_count, result.deleted_count), (0, 0));
    }
}
