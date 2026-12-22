//! A WordPress.com account's notifications (notes), kept in the cache and synced with the server.
//!
//! A sync of a tab sends two requests at once:
//!
//! - **The tab's newest 20 notes in full.** They're stored whatever their hashes say, so what the user
//!   sees first is up to date. If the server stops before the end of them, the rest are asked for by ID.
//! - **The IDs and hashes of its newest 100 notes.** They show which other notes to download, and which
//!   stored notes may be gone.
//!
//! The newest are downloaded every time because a hash misses changes: a new event, such as another
//! like, and marking a note read leave it as it was until the server builds the note again. After the
//! newest 20, a sync downloads a listed note when:
//!
//! - The cache doesn't have it, or its hash is different from the stored one.
//! - It's stored in another language.
//! - Something about the list says that the stored note is out of date: the note isn't where its stored
//!   time puts it, or it's in the Unread tab's list and stored as read.
//! - It didn't come the last time.
//!
//! So a change that none of these show, such as a note further down that was read on another device,
//! stays out of date until the server builds the note again.
//!
//! **Notes that don't come.** The API leaves out a note it fails to build, and doesn't say so. It does
//! the same for a note the user can't see any more. A stored note that doesn't come is kept for a day,
//! and asked for at every sync that lists it. After that the cache only remembers that it's listed, as
//! it does for a note that never came. Such a listed-only note is asked for once a day, or sooner when
//! its hash changes.
//!
//! **Notes that aren't listed.** A note can leave a list and still exist, because its time moved or it
//! was read. So a sync asks the server which of them exist, and deletes only the others. It asks the same
//! about the notes that didn't come, because the server deletes some notes when it finds, while building
//! them, that they're no longer valid, such as one about a comment that's in the trash.
//!
//! **When the server fails.** If a query fails on the server, the API answers as if it found no notes. So
//! an empty answer never deletes a note.
//!
//! [`NotificationRepository`] says more about hashes, times and languages.

use futures::future::try_join;
use futures::lock::Mutex as AsyncMutex;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use wp_api::date::WpGmtDateTime;
use wp_api::prelude::{WpApiClientDelegate, WpApiError};
use wp_api::wp_com::client::WpComApiClient;
use wp_api::wp_com::language::WPComLanguage;
use wp_api::wp_com::me::WpComUserId;
use wp_api::wp_com::notifications::{
    NotificationHashesResponse, NotificationId, NotificationTab, NotificationsParams,
    NotificationsQuery, NotificationsWithJsonResponse, UnparsableNotification, WpComNotification,
};
use wp_mobile_cache::repository::notifications::{
    DbKnownNote, DbNotificationFilter, DbNotificationWindow, NotificationRepository,
};
use wp_mobile_cache::repository::wordpress_com_accounts::WordPressComAccountRepository;
use wp_mobile_cache::repository::{InTransaction, QueryExecutor};
use wp_mobile_cache::{DbTable, RowId, SqliteDbError, UpdateHook, WpApiCache};

/// How many of a tab's newest notes every sync downloads.
const NEWEST_SIZE: u32 = 20;

/// How many of a tab's newest notes a sync lists.
const LIST_SIZE: u32 = 100;

/// How many notes one request downloads by ID.
const DOWNLOAD_AT_A_TIME: usize = 100;

/// The most notes the API lists in one request.
const MAX_LIST_SIZE: usize = 200;

/// The most notes [`NotificationService::hashes_of_existing`] asks about at once: it adds one more to them.
const MAX_CHECKED: usize = MAX_LIST_SIZE - 1;

const DAY: i64 = 86_400;

/// How long a stored note that doesn't come is kept, in seconds.
const KEEP_MISSING_FOR: i64 = DAY;

/// When to ask again for a listed-only note whose hash is the same, in seconds.
const ASK_AGAIN_AFTER: i64 = DAY;

/// How long to wait before asking again for a listed-only note whose hash changed, in seconds. A note
/// the server has no hash for gets a new one in every list, so without a wait every sync would ask.
const ASK_AGAIN_AFTER_CHANGE: i64 = 5 * 60;

#[allow(clippy::large_enum_variant)] // Boxing doesn't cross the FFI boundary.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum NotificationServiceError {
    #[error("{0}")]
    Api(WpApiError),

    #[error("{0}")]
    Database(SqliteDbError),
}

impl From<WpApiError> for NotificationServiceError {
    fn from(err: WpApiError) -> Self {
        Self::Api(err)
    }
}

impl From<SqliteDbError> for NotificationServiceError {
    fn from(err: SqliteDbError) -> Self {
        Self::Database(err)
    }
}

/// What a sync did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct NotificationSyncResult {
    /// How many notes were downloaded, counting the newest ones that every sync downloads.
    pub downloaded_count: u64,
    /// How many notes didn't come or couldn't be parsed, without the deleted ones.
    pub missing_count: u64,
    /// How many notes were deleted from the cache because the server doesn't have them any more.
    pub deleted_count: u64,
}

/// What [`NotificationService::refresh_note`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NotificationRefreshResult {
    /// The note came, and the cache has it.
    Stored,
    /// The server doesn't have the note any more, and neither does the cache.
    Deleted,
    /// The note didn't come or couldn't be parsed, and the server didn't say that it's gone. If the cache
    /// has an older copy, it stays for up to a day, in case the note comes again.
    Unavailable,
}

/// What the cache has of the account's notifications.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationsInfo {
    /// How many notes are stored.
    pub note_count: u64,
    /// How many notes the server lists that the cache couldn't store, because they didn't come or
    /// couldn't be parsed.
    pub listed_only_count: u64,
    /// How many of those couldn't be parsed.
    pub unparsable_count: u64,
    /// When [`NotificationTab::All`] was last synced. `None` before its first sync.
    #[uniffi(default = None)]
    pub last_synced_at: Option<WpGmtDateTime>,
    /// The account's seen time, as the last sync got it. `None` before the first sync.
    #[uniffi(default = None)]
    pub last_seen_time: Option<WpGmtDateTime>,
}

type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

/// A WordPress.com account's notifications, for an app that shows them from the cache.
///
/// Show a tab with [`Self::cached_notes`], which works offline, and call [`Self::sync`] to bring it up
/// to date: when the user opens the tab, and when they ask for a refresh. Read the notes again when
/// [`Self::is_relevant_update`] says that a change to the cache can show.
///
/// An app that hears of one note, such as from a push notification, calls [`Self::refresh_note`] or
/// [`Self::remove_note`] with its ID.
///
/// Nothing here marks a note read or seen.
///
/// Create one per account and share it: its calls take turns, and a second instance would send
/// alongside it.
///
/// When the user signs out, [`WpApiCache::remove_wordpress_com_account`] deletes everything it stores.
/// The service can't store anything after that, so create a new one when they sign in again.
#[derive(uniffi::Object)]
pub struct NotificationService {
    client: WpComApiClient,
    cache: Arc<WpApiCache>,
    /// The account's row in the cache.
    account: RowId,
    language: Mutex<WPComLanguage>,
    /// Stored notes that this version of the library couldn't parse. The next sync downloads them.
    unparsable: Mutex<HashSet<NotificationId>>,
    /// Held by everything that uses the network, so one call runs at a time.
    lane: AsyncMutex<()>,
    clock: Clock,
    newest_size: u32,
    list_size: u32,
}

#[uniffi::export]
impl NotificationService {
    /// Uses what the cache has for the account. `cache` must have had its migrations run.
    ///
    /// `language` is the one the notes are written in: pass the app's. The delegate's
    /// `language_provider` isn't used.
    #[uniffi::constructor]
    pub fn new(
        delegate: WpApiClientDelegate,
        cache: Arc<WpApiCache>,
        user_id: WpComUserId,
        language: WPComLanguage,
    ) -> Result<Self, NotificationServiceError> {
        Self::with_clock(
            delegate,
            cache,
            user_id,
            language,
            Arc::new(SystemTime::now),
        )
    }

    /// Changes the language the notes are written in. The stored notes stay in the old one until a sync
    /// downloads them again, so sync the tab that's showing.
    pub fn set_language(&self, language: WPComLanguage) {
        *self.language.lock().expect("language lock poisoned") = language;
    }

    /// The stored notes that `tab` shows, newest first. Doesn't use the network.
    pub fn cached_notes(
        &self,
        tab: NotificationTab,
    ) -> Result<Vec<WpComNotification>, NotificationServiceError> {
        let stored = self.cache.execute(|connection| {
            NotificationRepository::select(connection, self.account, &tab.into())
        })?;
        Ok(stored
            .into_iter()
            .filter_map(|stored| match serde_json::from_str(&stored.json) {
                Ok(note) => Some(note),
                // It was parsed before it was stored, so this version parses notes differently.
                Err(error) => {
                    log::error!(
                        "A stored notification can't be parsed: {:?} at column {}",
                        error.classify(),
                        error.column()
                    );
                    self.unparsable
                        .lock()
                        .expect("unparsable lock poisoned")
                        .insert(stored.note_id);
                    None
                }
            })
            .collect())
    }

    /// What the cache has of the account's notifications. Doesn't use the network.
    pub fn info(&self) -> Result<NotificationsInfo, NotificationServiceError> {
        Ok(self.cache.execute(|connection| {
            let state = NotificationRepository::sync_state(connection, self.account)?;
            Ok::<_, SqliteDbError>(NotificationsInfo {
                note_count: NotificationRepository::count(connection, self.account)?,
                listed_only_count: NotificationRepository::count_listed_only(
                    connection,
                    self.account,
                )?,
                unparsable_count: NotificationRepository::count_unparsable(
                    connection,
                    self.account,
                )?,
                last_synced_at: state.last_synced_at.and_then(date),
                last_seen_time: state.last_seen_time.and_then(date),
            })
        })?)
    }

    /// Whether a change to the cache can change what [`Self::cached_notes`] returns.
    pub fn is_relevant_update(&self, hook: &UpdateHook) -> bool {
        hook.table == DbTable::Notifications
    }

    /// Brings the newest notes of `tab` up to date. It waits for a call that's already running.
    ///
    /// The newest 20 are then as the server has them. The next 80 are there, but a change to one can
    /// show later: `Documentation/notification-sync.md` says when. Notes older than those stay as they
    /// were, and when more than 100 notes arrived since the tab's last sync, the ones in between aren't
    /// in the cache.
    ///
    /// If it fails, what it had stored by then stays, and the next sync does the rest.
    pub async fn sync(
        &self,
        tab: NotificationTab,
    ) -> Result<NotificationSyncResult, NotificationServiceError> {
        let _lane = self.lane.lock().await;
        self.sync_in_lane(tab).await
    }

    /// Downloads one note, for an app that heard it's new or changed, such as from a push
    /// notification. It waits for a call that's already running.
    pub async fn refresh_note(
        &self,
        note_id: NotificationId,
    ) -> Result<NotificationRefreshResult, NotificationServiceError> {
        let _lane = self.lane.lock().await;
        let language = self.language();
        let mut progress = Progress::default();
        self.download(&[note_id], &HashMap::new(), language, &mut progress)
            .await?;
        self.delete_gone(language, &mut progress).await?;
        Ok(if progress.downloaded_count > 0 {
            NotificationRefreshResult::Stored
        } else if progress.deleted_count > 0 {
            NotificationRefreshResult::Deleted
        } else {
            NotificationRefreshResult::Unavailable
        })
    }

    /// Deletes a note from the cache, for an app that heard it was deleted on the server, such as from
    /// a push notification. Returns whether the cache had it. Sends no request, and waits for a call
    /// that's already running.
    pub async fn remove_note(
        &self,
        note_id: NotificationId,
    ) -> Result<bool, NotificationServiceError> {
        let _lane = self.lane.lock().await;
        Ok(self.delete(&[note_id])? > 0)
    }
}

impl NotificationService {
    fn with_clock(
        delegate: WpApiClientDelegate,
        cache: Arc<WpApiCache>,
        user_id: WpComUserId,
        language: WPComLanguage,
        clock: Clock,
    ) -> Result<Self, NotificationServiceError> {
        let account = cache.execute(|connection| {
            WordPressComAccountRepository::get_or_create(connection, user_id)
        })?;
        Ok(Self {
            // Each request sends the service's language itself. A provider's would be sent too.
            client: WpComApiClient::new(WpApiClientDelegate {
                language_provider: None,
                ..delegate
            }),
            cache,
            account,
            language: Mutex::new(language),
            unparsable: Mutex::default(),
            lane: AsyncMutex::new(()),
            clock,
            newest_size: NEWEST_SIZE,
            list_size: LIST_SIZE,
        })
    }

    fn language(&self) -> WPComLanguage {
        *self.language.lock().expect("language lock poisoned")
    }

    fn now(&self) -> i64 {
        chrono::DateTime::<chrono::Utc>::from((self.clock)()).timestamp()
    }

    async fn sync_in_lane(
        &self,
        tab: NotificationTab,
    ) -> Result<NotificationSyncResult, NotificationServiceError> {
        // The same language for the whole sync, though the app can change it meanwhile.
        let language = self.language();
        let newest_of_tab = |number| {
            tab.narrow(NotificationsQuery {
                number: Some(number),
                locale: Some(language),
                ..Default::default()
            })
        };
        let (list, newest) = try_join(
            self.list(newest_of_tab(self.list_size)),
            self.fetch(newest_of_tab(self.newest_size)),
        )
        .await?;

        let hashes = hashes_of(&list);
        let mut progress = Progress::default();
        self.store(&newest, &hashes, language, &mut progress)?;
        let on_page = ids_on(&newest);
        let listed: Vec<NotificationId> = list.notes.iter().map(|note| note.id).collect();

        let mut wanted = self.outdated(tab, &listed, &hashes, &newest, language)?;
        let unparsable = self
            .unparsable
            .lock()
            .expect("unparsable lock poisoned")
            .clone();
        wanted.extend(
            unparsable
                .iter()
                .filter(|id| !on_page.contains(id) && !wanted.contains(id))
                .copied()
                .collect::<Vec<_>>(),
        );
        self.download(&wanted, &hashes, language, &mut progress)
            .await?;
        self.unparsable
            .lock()
            .expect("unparsable lock poisoned")
            .retain(|id| !unparsable.contains(id));

        let present: HashSet<NotificationId> = listed.iter().chain(&on_page).copied().collect();
        let is_full = list.notes.len() + list.unparsable_notes.len() >= self.list_size as usize;
        let mut fresh: HashSet<NotificationId> = on_page.iter().chain(&wanted).copied().collect();
        // A downloaded note's time can show that another note's is out of date. This ends, because every
        // round but the last adds a listed note to `fresh`.
        let mut unlisted = loop {
            // The list has no notes and the tab has some, so the query for the list failed on the server.
            // It says nothing about the stored notes.
            if listed.is_empty() && !on_page.is_empty() {
                break Vec::new();
            }
            let misplaced = self.misplaced(&listed, &fresh)?;
            if !misplaced.is_empty() {
                self.download(&misplaced, &hashes, language, &mut progress)
                    .await?;
                fresh.extend(misplaced);
                continue;
            }
            let unlisted = self.unlisted(tab, &listed, is_full, &present)?;
            // The time of the list's oldest note says how far back the list goes. If it's out of date,
            // notes the list doesn't reach look like they're missing from it.
            if is_full
                && !unlisted.is_empty()
                && let Some(oldest) = self.oldest_that_came(&listed)?
                && fresh.insert(oldest)
            {
                self.download(&[oldest], &hashes, language, &mut progress)
                    .await?;
                continue;
            }
            break unlisted;
        };
        if tab == NotificationTab::All {
            unlisted.extend(self.listed_only_to_check(&present)?);
        }
        self.check_with_server(&unlisted, language, &mut progress)
            .await?;
        self.delete_gone(language, &mut progress).await?;

        let now = self.now();
        self.cache.write(|transaction| {
            let mut state = NotificationRepository::sync_state(transaction, self.account)?;
            if tab == NotificationTab::All {
                state.last_synced_at = Some(now);
            }
            state.last_seen_time = Some(newest.last_seen_time.0.timestamp());
            NotificationRepository::set_sync_state(transaction, self.account, &state)
        })?;
        Ok(NotificationSyncResult {
            downloaded_count: progress.downloaded_count,
            missing_count: progress.missing_count,
            deleted_count: progress.deleted_count,
        })
    }

    /// The listed notes to download, after the notes of `newest` are stored.
    fn outdated(
        &self,
        tab: NotificationTab,
        listed: &[NotificationId],
        hashes: &HashMap<NotificationId, u64>,
        newest: &NotificationsWithJsonResponse,
        language: WPComLanguage,
    ) -> Result<Vec<NotificationId>, SqliteDbError> {
        let (known, read) = self.cache.execute(|connection| {
            Ok::<_, SqliteDbError>((
                NotificationRepository::known_notes(connection, self.account, listed)?,
                NotificationRepository::read_states(connection, self.account, listed)?,
            ))
        })?;
        let now = self.now();
        let on_page = ids_on(newest);
        let should_have_come = self.reach_of(newest, listed);
        // If the server stopped early, the rest of the newest notes are asked for by ID.
        let cut_off = if newest.incomplete {
            self.newest_size as usize
        } else {
            0
        };
        let misplaced = self.misplaced(listed, &on_page)?;
        let is_outdated = |index: usize, id: &NotificationId| match known.get(id) {
            None => true,
            Some(DbKnownNote::Stored {
                hash,
                language: stored_language,
                missing_since,
            }) => {
                hashes.get(id) != Some(hash)
                    || *stored_language != Some(language)
                    || missing_since.is_some()
                    || index < should_have_come.max(cut_off)
                    || misplaced.contains(id)
                    || (tab.unread_only() && read.get(id) == Some(&true))
            }
            Some(DbKnownNote::ListedOnly { hash, asked_at }) => {
                let waited = now - asked_at;
                let is_changed = hash.as_ref() != hashes.get(id);
                is_due(waited) || (is_changed && waited >= ASK_AGAIN_AFTER_CHANGE)
            }
        };
        Ok(listed
            .iter()
            .enumerate()
            .filter(|(index, id)| !on_page.contains(id) && is_outdated(*index, id))
            .map(|(_, id)| *id)
            .collect())
    }

    /// The `listed` notes whose stored time is out of date: see [`misplaced`].
    fn misplaced(
        &self,
        listed: &[NotificationId],
        fresh: &HashSet<NotificationId>,
    ) -> Result<Vec<NotificationId>, SqliteDbError> {
        let times = self
            .cache
            .execute(|connection| self.times_that_came(connection, listed))?;
        Ok(misplaced(&times, fresh))
    }

    /// The stored time of each of the `listed` notes, in their order. A note that didn't come the last
    /// time is left out, because its time can't be brought up to date.
    fn times_that_came(
        &self,
        executor: &impl QueryExecutor,
        listed: &[NotificationId],
    ) -> Result<Vec<(NotificationId, i64)>, SqliteDbError> {
        let known = NotificationRepository::known_notes(executor, self.account, listed)?;
        let times = NotificationRepository::times(executor, self.account, listed)?;
        let came = |id: &NotificationId| {
            matches!(
                known.get(id),
                Some(DbKnownNote::Stored {
                    missing_since: None,
                    ..
                })
            )
        };
        Ok(listed
            .iter()
            .filter(|id| came(id))
            .filter_map(|id| Some((*id, *times.get(id)?)))
            .collect())
    }

    /// The oldest of the `listed` notes, without the ones that didn't come the last time.
    fn oldest_that_came(
        &self,
        listed: &[NotificationId],
    ) -> Result<Option<NotificationId>, SqliteDbError> {
        let times = self
            .cache
            .execute(|connection| self.times_that_came(connection, listed))?;
        Ok(times.last().map(|(id, _)| *id))
    }

    /// How many of the `listed` notes, from the newest, the page of the newest notes went through. One
    /// of these that isn't on the page didn't come.
    fn reach_of(&self, newest: &NotificationsWithJsonResponse, listed: &[NotificationId]) -> usize {
        let count = newest.notes.len() + newest.unparsable_notes.len();
        if !newest.incomplete && count < self.newest_size as usize {
            // The server ran out of notes.
            return listed.len();
        }
        let on_page = ids_on(newest);
        listed
            .iter()
            .rposition(|id| on_page.contains(id))
            .map_or(0, |index| index + 1)
    }

    /// The stored notes of `tab` that a list of its newest notes should have had and didn't.
    fn unlisted(
        &self,
        tab: NotificationTab,
        listed: &[NotificationId],
        is_full: bool,
        present: &HashSet<NotificationId>,
    ) -> Result<Vec<NotificationId>, SqliteDbError> {
        self.cache.execute(|connection| {
            let after = if is_full {
                let times = self.times_that_came(connection, listed)?;
                let Some((_, oldest)) = times.last() else {
                    return Ok(Vec::new());
                };
                Some(*oldest)
            } else {
                None
            };
            let window = DbNotificationWindow {
                after,
                before: None,
            };
            NotificationRepository::unlisted(connection, self.account, window, &tab.into(), present)
        })
    }

    /// The listed-only notes that aren't `present` and haven't been asked for in a while. A note deleted
    /// on the server is never listed again, so only asking for it shows that it's gone.
    fn listed_only_to_check(
        &self,
        present: &HashSet<NotificationId>,
    ) -> Result<Vec<NotificationId>, SqliteDbError> {
        let now = self.now();
        self.cache.execute(|connection| {
            let ids: Vec<NotificationId> =
                NotificationRepository::listed_only_ids(connection, self.account)?
                    .into_iter()
                    .filter(|id| !present.contains(id))
                    .collect();
            let known = NotificationRepository::known_notes(connection, self.account, &ids)?;
            Ok(ids
                .into_iter()
                .filter(|id| {
                    matches!(
                        known.get(id),
                        Some(DbKnownNote::ListedOnly { asked_at, .. }) if is_due(now - asked_at)
                    )
                })
                .collect())
        })
    }

    /// Asks the server which of `ids` it still has. Downloads those, and deletes the others.
    async fn check_with_server(
        &self,
        ids: &[NotificationId],
        language: WPComLanguage,
        progress: &mut Progress,
    ) -> Result<(), NotificationServiceError> {
        for ids in ids.chunks(MAX_CHECKED) {
            let Some(hashes) = self.hashes_of_existing(ids, language).await? else {
                self.record_all_missing(ids, &HashMap::new())?;
                progress.missing_count += ids.len() as u64;
                continue;
            };
            let (existing, gone): (Vec<_>, Vec<_>) =
                ids.iter().partition(|id| hashes.contains_key(id));
            progress.deleted_count += self.delete(&gone)?;
            self.download(&existing, &hashes, language, progress)
                .await?;
        }
        Ok(())
    }

    /// Deletes the notes that didn't come because the server doesn't have them.
    async fn delete_gone(
        &self,
        language: WPComLanguage,
        progress: &mut Progress,
    ) -> Result<(), NotificationServiceError> {
        let did_not_come = std::mem::take(&mut progress.did_not_come);
        for ids in did_not_come.chunks(MAX_CHECKED) {
            let Some(hashes) = self.hashes_of_existing(ids, language).await? else {
                continue;
            };
            let gone: Vec<NotificationId> = ids
                .iter()
                .filter(|id| !hashes.contains_key(id))
                .copied()
                .collect();
            progress.deleted_count += self.delete(&gone)?;
            progress.missing_count -= gone.len() as u64;
        }
        Ok(())
    }

    /// The hashes of the notes among `ids` that the server has. `None` when its answer doesn't say.
    ///
    /// When a query fails on the server, the API answers as if it found no notes. So this also asks for a
    /// note that the server should have, and an answer with no notes says nothing.
    async fn hashes_of_existing(
        &self,
        ids: &[NotificationId],
        language: WPComLanguage,
    ) -> Result<Option<HashMap<NotificationId, u64>>, NotificationServiceError> {
        let asked: HashSet<NotificationId> = ids.iter().copied().collect();
        let others = self.cache.execute(|connection| {
            NotificationRepository::unlisted(
                connection,
                self.account,
                DbNotificationWindow::default(),
                &DbNotificationFilter::default(),
                &asked,
            )
        })?;
        let ids: Vec<NotificationId> = ids.iter().chain(others.first()).copied().collect();
        let list = self.list(ids_query(&ids, language)).await?;
        // An entry that couldn't be parsed may be any of the notes.
        let says = !list.notes.is_empty() && list.unparsable_notes.is_empty();
        Ok(says.then(|| hashes_of(&list)))
    }

    /// Downloads `ids` and stores the notes that come. `hashes` has the hashes they were listed with.
    async fn download(
        &self,
        ids: &[NotificationId],
        hashes: &HashMap<NotificationId, u64>,
        language: WPComLanguage,
        progress: &mut Progress,
    ) -> Result<(), NotificationServiceError> {
        let mut waiting: Vec<Vec<NotificationId>> = ids
            .chunks(DOWNLOAD_AT_A_TIME)
            .rev()
            .map(<[_]>::to_vec)
            .collect();
        while let Some(asked) = waiting.pop() {
            let page = self.fetch(ids_query(&asked, language)).await?;
            self.store(&page, hashes, language, progress)?;
            let on_page = ids_on(&page);
            let rest: Vec<NotificationId> = asked
                .iter()
                .filter(|id| !on_page.contains(id))
                .copied()
                .collect();
            // The server stopped before the end, so it may not have got to these. It never stops before
            // the first note, so one note at a time always gets an answer.
            if page.incomplete && asked.len() > 1 {
                if rest.len() < asked.len() {
                    waiting.extend((!rest.is_empty()).then_some(rest));
                } else {
                    waiting.extend(rest.chunks(1).rev().map(<[_]>::to_vec));
                }
                continue;
            }
            self.record_all_missing(&rest, hashes)?;
            progress.missing_count += rest.len() as u64;
            progress.did_not_come.extend(rest);
        }
        Ok(())
    }

    /// Stores what came on a page.
    fn store(
        &self,
        page: &NotificationsWithJsonResponse,
        hashes: &HashMap<NotificationId, u64>,
        language: WPComLanguage,
        progress: &mut Progress,
    ) -> Result<(), SqliteDbError> {
        let now = self.now();
        let unparsable: Vec<(NotificationId, &UnparsableNotification)> = page
            .unparsable_notes
            .iter()
            .filter_map(|note| Some((note.id?, note)))
            .collect();
        self.cache.write(|transaction| {
            for note in &page.notes {
                NotificationRepository::upsert(transaction, self.account, note, language)?;
            }
            for (id, note) in &unparsable {
                let hash = hashes.get(id).copied();
                self.record_missing(transaction, *id, hash, Some(&note.error), now)?;
            }
            Ok(())
        })?;
        progress.downloaded_count += page.notes.len() as u64;
        progress.missing_count += unparsable.len() as u64;
        Ok(())
    }

    /// Records that none of `ids` came.
    fn record_all_missing(
        &self,
        ids: &[NotificationId],
        hashes: &HashMap<NotificationId, u64>,
    ) -> Result<(), SqliteDbError> {
        let now = self.now();
        self.cache.write(|transaction| {
            ids.iter().try_for_each(|id| {
                self.record_missing(transaction, *id, hashes.get(id).copied(), None, now)
            })
        })
    }

    /// Records that a note didn't come or couldn't be parsed. A stored copy is kept for
    /// [`KEEP_MISSING_FOR`].
    fn record_missing(
        &self,
        transaction: &impl InTransaction,
        note_id: NotificationId,
        hash: Option<u64>,
        parse_error: Option<&str>,
        now: i64,
    ) -> Result<(), SqliteDbError> {
        let since = NotificationRepository::mark_missing(transaction, self.account, note_id, now)?;
        if since.is_some_and(|since| now - since < KEEP_MISSING_FOR) {
            return Ok(());
        }
        NotificationRepository::record_listed_only(
            transaction,
            self.account,
            note_id,
            hash,
            parse_error,
            now,
        )
    }

    /// Deletes what the cache has of `ids`. Returns how many it had something of.
    fn delete(&self, ids: &[NotificationId]) -> Result<u64, SqliteDbError> {
        self.cache.write(|transaction| {
            ids.iter().try_fold(0, |count, id| {
                let had = NotificationRepository::delete(transaction, self.account, *id)?;
                Ok(count + u64::from(had))
            })
        })
    }

    async fn list(
        &self,
        query: NotificationsQuery,
    ) -> Result<NotificationHashesResponse, WpApiError> {
        Ok(self.client.notifications().list_hashes(&query).await?.data)
    }

    /// Every note is fetched with the same parts, because a note's hash depends on them.
    async fn fetch(
        &self,
        query: NotificationsQuery,
    ) -> Result<NotificationsWithJsonResponse, WpApiError> {
        let params = NotificationsParams {
            query,
            include_body: true,
            include_context: true,
        };
        let notifications = self.client.notifications();
        Ok(notifications.list_with_json(&params).await?.data)
    }
}

/// What a call has done so far.
#[derive(Default)]
struct Progress {
    downloaded_count: u64,
    missing_count: u64,
    deleted_count: u64,
    /// The notes that didn't come, until [`NotificationService::delete_gone`] asks whether they exist.
    did_not_come: Vec<NotificationId>,
}

/// Whether to ask again for a listed-only note that was last asked for `waited` seconds ago, though its
/// hash is the same. A time after now means that the device's clock was changed.
fn is_due(waited: i64) -> bool {
    !(0..ASK_AGAIN_AFTER).contains(&waited)
}

fn ids_query(ids: &[NotificationId], language: WPComLanguage) -> NotificationsQuery {
    NotificationsQuery {
        number: Some(ids.len() as u32),
        ids: ids.to_vec(),
        locale: Some(language),
        ..Default::default()
    }
}

fn hashes_of(list: &NotificationHashesResponse) -> HashMap<NotificationId, u64> {
    list.notes
        .iter()
        .map(|note| (note.id, note.note_hash))
        .collect()
}

/// The notes on a page, with the ones that couldn't be parsed.
fn ids_on(page: &NotificationsWithJsonResponse) -> HashSet<NotificationId> {
    let unparsable = page.unparsable_notes.iter().filter_map(|note| note.id);
    page.notes
        .iter()
        .map(|note| note.note.id)
        .chain(unparsable)
        .collect()
}

/// The notes whose stored time is out of date, given stored times in the order the server lists the
/// notes, newest first. `fresh` has the notes whose time is known to be right.
///
/// When two times are in the wrong order, a fresh note's is the right one. When neither is fresh, either
/// can be wrong. So this keeps as many of those as can be in the right order together, and returns the
/// others. Once they're fresh, calling it again shows whether it kept a wrong one.
fn misplaced(
    listed: &[(NotificationId, i64)],
    fresh: &HashSet<NotificationId>,
) -> Vec<NotificationId> {
    let contradicts_fresh = |index: usize| {
        let (id, time) = listed[index];
        let is_fresh = |(id, _): &&(NotificationId, i64)| fresh.contains(id);
        !fresh.contains(&id)
            && (listed[..index]
                .iter()
                .filter(is_fresh)
                .any(|newer| newer.1 < time)
                || listed[index..]
                    .iter()
                    .filter(is_fresh)
                    .any(|older| older.1 > time))
    };
    let (wrong, rest): (Vec<usize>, Vec<usize>) =
        (0..listed.len()).partition(|index| contradicts_fresh(*index));

    // For each of the rest, the longest run in the right order that ends with it: its length, and the
    // position in `rest` of the note before it.
    let mut runs: Vec<(usize, Option<usize>)> = Vec::with_capacity(rest.len());
    for (position, index) in rest.iter().enumerate() {
        let before = (0..position)
            .filter(|earlier| listed[rest[*earlier]].1 >= listed[*index].1)
            .max_by_key(|earlier| runs[*earlier].0);
        runs.push((before.map_or(1, |before| runs[before].0 + 1), before));
    }
    let last = (0..rest.len()).max_by_key(|position| runs[*position].0);
    let kept: HashSet<usize> = std::iter::successors(last, |position| runs[*position].1)
        .map(|position| rest[position])
        .collect();
    let left_out = rest.into_iter().filter(|index| !kept.contains(index));
    wrong
        .into_iter()
        .chain(left_out)
        .map(|index| listed[index].0)
        .filter(|id| !fresh.contains(id))
        .collect()
}

fn date(seconds: i64) -> Option<WpGmtDateTime> {
    chrono::DateTime::from_timestamp(seconds, 0).map(WpGmtDateTime)
}

#[cfg(test)]
mod simulation_tests;
#[cfg(test)]
mod tests;
