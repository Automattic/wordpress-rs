//! Downloaded images kept in a folder the app passes in, with a size limit.
//!
//! Downloads are written to the `partial` folder, then linked into place. Each account has a
//! folder, named by a hash of its token, so one account never sees images fetched with another's
//! token. In it, each site's images are in a folder of their own, named by a hash of the site, so
//! one site's images can be deleted together. Images with no site share a folder. Each image is a
//! file named by its [`CacheKey`], holding the image's bytes as they were downloaded. A SQLite
//! database records each file's folder, size and when it was last used, so the folders aren't
//! listed on each lookup. The database is the cache's own, separate from `wp_mobile_cache`, because it lives and
//! is deleted with the folder it describes.
//!
//! A file is deleted before its row. A missing file, left by a crash or deleted by the system,
//! reads as a miss and its row is removed, and so does a file that isn't an image. A crash while
//! storing an image can leave a file the database doesn't list, which the check below adds.
//!
//! On first use, the cache checks the database against the folder: it adds rows for image files
//! it doesn't know about and drops rows whose files are gone. That puts things right after files
//! are deleted from outside, the database is deleted, or its last writes are lost.
//!
//! The database also counts calls to `clear()`, `clear_site()` and `clear_account()`, so a clear from any cache on
//! the folder stops downloads that started before it from being stored after it.
//!
//! An image is never evicted within [`RECENTLY_USED`] of being returned, so a caller has time to
//! open the file.
//!
//! All file and database work runs on a thread the cache starts on first use, so no caller's
//! thread ever waits on the disk. Downloads themselves are written by the request executor.

use super::ImageData;
use crate::service::sites::SiteInfo;
use futures::channel::oneshot;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use wp_api::auth::WpAuthentication;
use wp_api::image_format::{ImageFileInfo, read_image_file_info_at};
use wp_api::image_request::PhotonFormat;
use wp_api::photon::{PhotonOptions, PhotonSize};

const DATABASE: &str = "index.sqlite";

/// Bumped when the database's tables change. A database with another version is emptied and
/// rebuilt from the image files.
const SCHEMA_VERSION: i64 = 2;

/// Holds files while they're written, and downloads the cache didn't keep. Files older than
/// [`PARTIAL_FILE_LIFETIME`] are deleted when the cache starts.
const PARTIAL_FOLDER: &str = "partial";

/// Younger partial files may be downloads still being written by another cache on the folder, or
/// files a caller was handed.
const PARTIAL_FILE_LIFETIME: Duration = Duration::from_secs(60 * 60);

/// How long a returned image is protected from eviction.
const RECENTLY_USED: Duration = Duration::from_secs(60);

/// Sizes are counted in whole blocks of this many bytes, as the disk stores them.
pub(super) const BLOCK_SIZE: u64 = 4096;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum ImageCacheError {
    /// The cache folder couldn't be created or used.
    #[error("The image cache folder couldn't be used: {reason}")]
    Folder { reason: String },

    /// The cache's database couldn't be opened, read or updated.
    #[error("The image cache's database couldn't be used: {reason}")]
    Database { reason: String },

    /// The cache's worker thread couldn't be started, or stopped unexpectedly.
    #[error("The image cache stopped working: {reason}")]
    Stopped { reason: String },
}

impl From<io::Error> for ImageCacheError {
    fn from(error: io::Error) -> Self {
        Self::Folder {
            reason: error.to_string(),
        }
    }
}

impl From<rusqlite::Error> for ImageCacheError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database {
            reason: error.to_string(),
        }
    }
}

type Job = Box<dyn FnOnce(&mut Store) + Send>;

/// An amount of disk space. Kilobytes, megabytes and gigabytes are powers of 1,000, the units
/// iOS and Android show storage in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ByteSize {
    Bytes(u64),
    Kilobytes(u64),
    Megabytes(u64),
    Gigabytes(u64),
}

impl ByteSize {
    /// Returns the size in bytes, or `u64::MAX` if it's larger than that.
    pub fn bytes(self) -> u64 {
        match self {
            Self::Bytes(n) => n,
            Self::Kilobytes(n) => n.saturating_mul(1_000),
            Self::Megabytes(n) => n.saturating_mul(1_000_000),
            Self::Gigabytes(n) => n.saturating_mul(1_000_000_000),
        }
    }
}

/// Downloaded images kept in a folder, up to a size limit. Past the limit, the images used least
/// recently are deleted.
///
/// Creating one does no work: the folder is set up on first use, on the cache's own thread. Put
/// the folder inside the platform's cache directory (`Library/Caches` on iOS, `cacheDir` on
/// Android), so the system can reclaim the space. Create one cache for the app and share it
/// between clients: each account's images are kept apart, so one account never sees images
/// fetched with another's token. Call `clear_site()` when a site is removed,
/// `ImageClient::clear_cache()` when an account signs out, and `clear()` to delete everything.
#[derive(Debug, uniffi::Object)]
pub struct ImageDiskCache {
    directory: PathBuf,
    max_bytes: u64,
    /// Started on first use.
    worker: Mutex<Option<mpsc::Sender<Job>>>,
    /// Makes each download's file name unique within the process.
    downloads: AtomicU64,
    /// How long a returned image is protected from eviction: [`RECENTLY_USED`], or zero in tests.
    protect_for: Duration,
}

#[uniffi::export]
impl ImageDiskCache {
    /// Creates a cache in `directory`, which is created on first use if needed. `max_size` is
    /// the most disk space the images may take up.
    ///
    /// This never fails. Images are downloaded into the folder, so a folder the cache can't
    /// write to makes every fetch fail with
    /// [`RequestExecutionError::DownloadFileUnwritable`](wp_api::prelude::RequestExecutionError).
    /// Call [`ImageDiskCache::size_in_bytes`] to check that the cache works.
    #[uniffi::constructor]
    pub fn new(directory: String, max_size: ByteSize) -> Self {
        Self {
            directory: PathBuf::from(directory),
            max_bytes: max_size.bytes(),
            worker: Mutex::new(None),
            downloads: AtomicU64::new(0),
            protect_for: RECENTLY_USED,
        }
    }

    /// Deletes every image. Images still downloading when this is called aren't stored, even by
    /// another cache on the same folder.
    pub async fn clear(&self) -> Result<(), ImageCacheError> {
        self.run(Store::clear).await?
    }

    /// Deletes the images fetched for `site`. No image still downloading when this is called is
    /// stored, whichever site it's for, even by another cache on the same folder.
    pub async fn clear_site(&self, site: SiteInfo) -> Result<(), ImageCacheError> {
        let folder = site_folder(Some(&site));
        self.run(move |store| store.clear_site(&folder)).await?
    }

    /// How much disk space the cached images take up, counting whole 4 KB blocks.
    pub async fn size_in_bytes(&self) -> Result<u64, ImageCacheError> {
        self.run(|store| Ok(total_bytes(store.database()?)?))
            .await?
    }
}

impl ImageDiskCache {
    /// Deletes the images fetched with `account`'s token. Images still downloading when this is
    /// called aren't stored, whichever account they're for.
    pub(super) async fn clear_account(&self, account: String) -> Result<(), ImageCacheError> {
        self.run(move |store| store.clear_account(&account)).await?
    }

    /// Returns the cached image for `key`, marking it as just used, and how many times the cache
    /// has been cleared. Pass that count to `store` if the image is downloaded instead. The first
    /// lookup sets up the folder that `download_path` points into.
    ///
    /// Failures are logged and read as a miss, so they never stop an image from loading. The count
    /// is `None` when it couldn't be read, and then the download isn't stored.
    pub(super) async fn lookup(&self, key: &CacheKey) -> (Option<ImageData>, Option<u64>) {
        let key = key.clone();
        match self.run(move |store| store.lookup(&key)).await {
            Ok(Ok((image, clears))) => (image, Some(clears)),
            Ok(Err(error)) | Err(error) => {
                log::warn!("Couldn't read the image cache: {error}");
                (None, None)
            }
        }
    }

    /// Returns a new path in the `partial` folder to download an image to. No other cache on the
    /// folder, in this process or another, returns the same path.
    pub(super) fn download_path(&self) -> PathBuf {
        let count = self.downloads.fetch_add(1, Ordering::Relaxed);
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        self.directory
            .join(PARTIAL_FOLDER)
            .join(format!("download-{}-{started}-{count}", std::process::id()))
    }

    /// Stores the image downloaded to `downloaded` for `key`, leaving `downloaded` in place, and
    /// returns the stored copy. Returns `None` when the cache was cleared since `lookup` returned
    /// `clears`, when the image is bigger than the whole cache, or when storing failed, which is
    /// logged.
    pub(super) async fn store(
        &self,
        key: &CacheKey,
        downloaded: &Path,
        info: ImageFileInfo,
        clears: u64,
    ) -> Option<ImageData> {
        let (key, downloaded) = (key.clone(), downloaded.to_owned());
        match self
            .run(move |store| store.store(&key, &downloaded, info, clears))
            .await
        {
            Ok(Ok(image)) => image,
            Ok(Err(error)) | Err(error) => {
                log::warn!("Couldn't store a downloaded image: {error}");
                None
            }
        }
    }

    /// Runs `job` on the cache's thread and waits for its result.
    async fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Store) -> T + Send + 'static,
    ) -> Result<T, ImageCacheError> {
        let (result, receiver) = oneshot::channel();
        self.send(Box::new(move |store| {
            let _ = result.send(job(store));
        }))?;
        receiver.await.map_err(|_| ImageCacheError::Stopped {
            reason: "the job ended without a result".to_string(),
        })
    }

    /// Sends `job` to the cache's thread, starting the thread if it isn't running.
    fn send(&self, job: Job) -> Result<(), ImageCacheError> {
        let mut worker = self.worker.lock().expect("image cache lock poisoned");
        let job = match worker.as_ref() {
            Some(sender) => match sender.send(job) {
                Ok(()) => return Ok(()),
                // The thread stopped. Start a new one.
                Err(mpsc::SendError(job)) => job,
            },
            None => job,
        };
        let (sender, jobs) = mpsc::channel::<Job>();
        let mut store = Store {
            directory: self.directory.clone(),
            max_bytes: self.max_bytes,
            database: None,
            partial_files: 0,
            recently_used: HashMap::new(),
            protect_for: self.protect_for,
        };
        std::thread::Builder::new()
            .name("image-disk-cache".to_string())
            .spawn(move || {
                for job in jobs {
                    job(&mut store);
                }
            })
            .map_err(|error| ImageCacheError::Stopped {
                reason: error.to_string(),
            })?;
        sender.send(job).map_err(|_| ImageCacheError::Stopped {
            reason: "the thread stopped as it started".to_string(),
        })?;
        *worker = Some(sender);
        Ok(())
    }
}

/// The cache's files and database. Only the cache's thread uses it.
struct Store {
    directory: PathBuf,
    max_bytes: u64,
    /// Opened, and the folder set up, by the first job.
    database: Option<Connection>,
    /// Makes each partial file's name unique.
    partial_files: u64,
    /// When each image was last returned, so it isn't evicted while a caller opens it.
    recently_used: HashMap<(String, String), Instant>,
    protect_for: Duration,
}

impl Store {
    /// Sets up the folder and opens the database the first time it's needed, and again if the
    /// folder was deleted or emptied while in use. A failed setup is tried again by the next job.
    fn database(&mut self) -> Result<&Connection, ImageCacheError> {
        if self.database.is_some() && !self.is_set_up() {
            log::warn!("The image cache's folder was emptied while in use. Setting it up again.");
            self.database = None;
        }
        if self.database.is_none() {
            let partial = self.directory.join(PARTIAL_FOLDER);
            fs::create_dir_all(&partial)?;
            remove_old_partial_files(&partial)?;
            let path = self.directory.join(DATABASE);
            if !path.exists() {
                // A log left by a deleted database must not be applied to a new one.
                for suffix in ["-wal", "-shm"] {
                    remove_if_present(&self.directory.join(format!("{DATABASE}{suffix}")))?;
                }
            }
            let mut database = match open_database(&path) {
                Err(error) if is_corrupt(&error) => {
                    // The image files are added back to a new database by `reconcile`.
                    log::warn!("Replacing the image cache's damaged database: {error}");
                    for suffix in ["", "-wal", "-shm"] {
                        remove_if_present(&self.directory.join(format!("{DATABASE}{suffix}")))?;
                    }
                    open_database(&path)?
                }
                result => result?,
            };
            reconcile(&self.directory, &mut database)?;
            evict(
                &self.directory,
                &database,
                self.max_bytes,
                &mut self.recently_used,
                self.protect_for,
            )?;
            self.database = Some(database);
        }
        Ok(self.database.as_ref().expect("opened above"))
    }

    /// Whether the folder still has the database and the `partial` folder that setup made. The
    /// system can delete a cache folder's contents while the app runs.
    fn is_set_up(&self) -> bool {
        self.directory.join(DATABASE).is_file() && self.directory.join(PARTIAL_FOLDER).is_dir()
    }

    fn lookup(&mut self, key: &CacheKey) -> Result<(Option<ImageData>, u64), ImageCacheError> {
        let directory = self.directory.clone();
        let database = self.database()?;
        let clears = clear_count(database)?;
        let known = database
            .query_row(
                "SELECT 1 FROM images WHERE folder = ?1 AND name = ?2",
                [&key.folder, &key.name],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !known {
            return Ok((None, clears));
        }
        let path = key.path(&directory);
        let info = match read_image_file_info_at(&path) {
            Ok(info) => info.ok_or_else(|| "the file isn't an image".to_string()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err("the file is missing".to_string())
            }
            Err(error) => return Err(error.into()),
        };
        match info {
            Ok(info) => {
                database.execute(
                    "UPDATE images SET last_used = (SELECT MAX(last_used) + 1 FROM images)
                     WHERE folder = ?1 AND name = ?2",
                    [&key.folder, &key.name],
                )?;
                self.recently_used
                    .insert((key.folder.clone(), key.name.clone()), Instant::now());
                Ok((Some(ImageData::new(&path, info)), clears))
            }
            Err(reason) => {
                log::warn!("Removing a cached image that can't be read: {reason}");
                remove(&directory, database, &key.folder, &key.name)?;
                Ok((None, clears))
            }
        }
    }

    fn store(
        &mut self,
        key: &CacheKey,
        downloaded: &Path,
        info: ImageFileInfo,
        clears: u64,
    ) -> Result<Option<ImageData>, ImageCacheError> {
        let bytes = fs::metadata(downloaded)?.len().div_ceil(BLOCK_SIZE) * BLOCK_SIZE;
        if bytes > self.max_bytes {
            return Ok(None);
        }
        self.partial_files += 1;
        let partial = self
            .directory
            .join(PARTIAL_FOLDER)
            .join(format!("{}.{}", key.name, self.partial_files));
        let (directory, max_bytes) = (self.directory.clone(), self.max_bytes);
        self.database()?;
        let database = self.database.as_mut().expect("opened above");
        // A second name for the download, so callers sharing it can each store it. Copied where
        // the file system has no hard links.
        if fs::hard_link(downloaded, &partial).is_err() {
            fs::copy(downloaded, &partial)?;
        }
        // Held from the check to the move, so a clear from another cache can't happen between.
        let transaction =
            database.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if clear_count(&transaction)? != clears {
            drop(transaction);
            fs::remove_file(&partial)?;
            return Ok(None);
        }
        // Inside the transaction, so a clear can't delete the folder before the file is moved in.
        if let Err(error) = fs::create_dir_all(directory.join(&key.folder)) {
            let _ = fs::remove_file(&partial);
            return Err(error.into());
        }
        // The row and the move commit together: if the move fails, the row is rolled back.
        transaction.execute(
            "INSERT OR REPLACE INTO images (folder, name, bytes, last_used)
             VALUES (?1, ?2, ?3, (SELECT COALESCE(MAX(last_used), 0) + 1 FROM images))",
            params![key.folder, key.name, bytes],
        )?;
        let path = key.path(&directory);
        if let Err(error) = fs::rename(&partial, &path) {
            let _ = fs::remove_file(&partial);
            // Dropping the transaction rolls the row back.
            return Err(error.into());
        }
        // Renaming a link onto another link to the same file does nothing, so when two callers
        // store one download for the same key, the second link is still here.
        remove_if_present(&partial)?;
        transaction.commit()?;
        self.recently_used
            .insert((key.folder.clone(), key.name.clone()), Instant::now());
        evict(
            &directory,
            database,
            max_bytes,
            &mut self.recently_used,
            self.protect_for,
        )?;
        Ok(Some(ImageData::new(&path, info)))
    }

    fn clear(&mut self) -> Result<(), ImageCacheError> {
        let directory = self.directory.clone();
        self.database()?;
        let database = self.database.as_mut().expect("opened above");
        let transaction =
            database.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        transaction.execute("UPDATE clears SET count = count + 1", [])?;
        // Every account folder goes, including files the database doesn't list, such as one
        // another cache on the folder stored after this one last checked. The files go before
        // their rows.
        for (_, path) in hash_folders(&directory)? {
            remove_dir_if_present(&path)?;
        }
        transaction.execute("DELETE FROM images", [])?;
        transaction.commit()?;
        Ok(())
    }

    fn clear_site(&mut self, site: &str) -> Result<(), ImageCacheError> {
        let directory = self.directory.clone();
        self.database()?;
        let database = self.database.as_mut().expect("opened above");
        let transaction =
            database.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        transaction.execute("UPDATE clears SET count = count + 1", [])?;
        // The files go before their rows, so a crash can't leave files the database doesn't know
        // about. Each account has its own folder for the site.
        for (_, account) in hash_folders(&directory)? {
            remove_dir_if_present(&account.join(site))?;
        }
        transaction.execute("DELETE FROM images WHERE folder LIKE '%/' || ?1", [site])?;
        transaction.commit()?;
        Ok(())
    }

    fn clear_account(&mut self, account: &str) -> Result<(), ImageCacheError> {
        let directory = self.directory.clone();
        self.database()?;
        let database = self.database.as_mut().expect("opened above");
        let transaction =
            database.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        transaction.execute("UPDATE clears SET count = count + 1", [])?;
        remove_dir_if_present(&directory.join(account))?;
        transaction.execute("DELETE FROM images WHERE folder LIKE ?1 || '/%'", [account])?;
        transaction.commit()?;
        Ok(())
    }
}

/// Brings the database in line with the image files in `directory`: drops rows whose files are
/// gone, and adds rows for files it doesn't list, such as after the database was deleted. Added
/// files count as more recently used than every listed one, in the order they were written.
/// Files the cache didn't write are left alone.
fn reconcile(directory: &Path, database: &mut Connection) -> Result<(), ImageCacheError> {
    let mut files: HashMap<(String, String), (u64, SystemTime)> = HashMap::new();
    for (account, account_path) in hash_folders(directory)? {
        for (site, site_path) in hash_folders(&account_path)? {
            let folder = format!("{account}/{site}");
            for file in fs::read_dir(site_path)? {
                let file = file?;
                let name = file.file_name().to_string_lossy().into_owned();
                let metadata = file.metadata()?;
                if metadata.is_file() && is_hash(&name) {
                    let bytes = metadata.len().div_ceil(BLOCK_SIZE) * BLOCK_SIZE;
                    let written = metadata.modified().unwrap_or(UNIX_EPOCH);
                    files.insert((folder.clone(), name), (bytes, written));
                }
            }
        }
    }

    let transaction =
        database.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let listed: Vec<(String, String)> = transaction
        .prepare("SELECT folder, name FROM images")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for image in &listed {
        if files.remove(image).is_none() {
            transaction.execute(
                "DELETE FROM images WHERE folder = ?1 AND name = ?2",
                [&image.0, &image.1],
            )?;
        }
    }
    let mut unlisted: Vec<((String, String), (u64, SystemTime))> = files.into_iter().collect();
    unlisted.sort_by_key(|(_, (_, written))| *written);
    for ((folder, name), (bytes, _)) in unlisted {
        transaction.execute(
            "INSERT INTO images (folder, name, bytes, last_used)
             VALUES (?1, ?2, ?3, (SELECT COALESCE(MAX(last_used), 0) + 1 FROM images))",
            params![folder, name, bytes],
        )?;
    }
    transaction.commit()?;
    Ok(())
}

/// Opens the database at `path`, creating its tables if needed. A database with another
/// [`SCHEMA_VERSION`] is emptied.
fn open_database(path: &Path) -> rusqlite::Result<Connection> {
    let database = Connection::open(path)?;
    // Other caches on the same folder may be writing.
    database.busy_timeout(std::time::Duration::from_secs(5))?;
    database.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    let version: i64 = database.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version != SCHEMA_VERSION {
        database.execute_batch(&format!(
            "BEGIN IMMEDIATE;
             DROP TABLE IF EXISTS images;
             PRAGMA user_version = {SCHEMA_VERSION};
             COMMIT;"
        ))?;
    }
    database.execute_batch(
        "CREATE TABLE IF NOT EXISTS images (
             folder TEXT NOT NULL,
             name TEXT NOT NULL,
             bytes INTEGER NOT NULL,
             last_used INTEGER NOT NULL,
             PRIMARY KEY (folder, name)
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS images_by_last_use ON images (last_used);
         CREATE TABLE IF NOT EXISTS clears (count INTEGER NOT NULL);
         INSERT INTO clears (count) SELECT 0 WHERE NOT EXISTS (SELECT 1 FROM clears);",
    )?;
    Ok(database)
}

/// Whether `error` means the database file is damaged or isn't a database, so it can only be
/// replaced.
fn is_corrupt(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(
                failure.code,
                rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt
            )
    )
}

fn clear_count(database: &Connection) -> rusqlite::Result<u64> {
    database.query_row("SELECT count FROM clears", [], |row| row.get(0))
}

/// The folders in `directory` whose names are hashes, with their paths.
fn hash_folders(directory: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_dir() && is_hash(&name) {
            folders.push((name, entry.path()));
        }
    }
    Ok(folders)
}

/// Whether `name` is a folder or file name [`CacheKey`] makes: 64 lowercase hex digits.
fn is_hash(name: &str) -> bool {
    name.len() == 64
        && name
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Deletes the least recently used images until the cache fits `max_bytes`, skipping images
/// returned within `protect_for`. The cache can stay over the limit until they're older.
fn evict(
    directory: &Path,
    database: &Connection,
    max_bytes: u64,
    recently_used: &mut HashMap<(String, String), Instant>,
    protect_for: Duration,
) -> Result<(), ImageCacheError> {
    recently_used.retain(|_, used| used.elapsed() < protect_for);
    let mut total = total_bytes(database)?;
    if total <= max_bytes {
        return Ok(());
    }
    let oldest_first: Vec<(String, String, u64)> = database
        .prepare("SELECT folder, name, bytes FROM images ORDER BY last_used")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    for (folder, name, bytes) in oldest_first {
        if total <= max_bytes {
            break;
        }
        if recently_used.contains_key(&(folder.clone(), name.clone())) {
            continue;
        }
        remove(directory, database, &folder, &name)?;
        total -= bytes;
    }
    Ok(())
}

/// Deletes the file before its row, so a crash can't leave a file the database doesn't know
/// about.
fn remove(
    directory: &Path,
    database: &Connection,
    folder: &str,
    name: &str,
) -> Result<(), ImageCacheError> {
    remove_if_present(&directory.join(folder).join(name))?;
    database.execute(
        "DELETE FROM images WHERE folder = ?1 AND name = ?2",
        [folder, name],
    )?;
    Ok(())
}

/// Deletes the files in `partial` older than [`PARTIAL_FILE_LIFETIME`]: writes that didn't finish,
/// and downloads the cache didn't keep.
fn remove_old_partial_files(partial: &Path) -> io::Result<()> {
    for file in fs::read_dir(partial)? {
        let file = file?;
        let age = file
            .metadata()?
            .modified()
            .ok()
            .and_then(|modified| modified.elapsed().ok());
        // A file whose age can't be read is treated as old, so it can't stay forever.
        if age.is_none_or(|age| age >= PARTIAL_FILE_LIFETIME) {
            remove_if_present(&file.path())?;
        }
    }
    Ok(())
}

fn remove_dir_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn total_bytes(database: &Connection) -> rusqlite::Result<u64> {
    database.query_row("SELECT COALESCE(SUM(bytes), 0) FROM images", [], |row| {
        row.get(0)
    })
}

/// Names a cached image: the folder of the account and site it was fetched for, and a hash of the
/// image URL and the size and format it was asked for. The kind of site isn't part of it, so an image found
/// in the cache needs no request to work out how to load it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CacheKey {
    /// `<account>/<site>`, both [`hash`]es.
    folder: String,
    name: String,
}

impl CacheKey {
    pub(super) fn new(
        image_url: &str,
        options: &PhotonOptions,
        format: PhotonFormat,
        site: Option<&SiteInfo>,
        account: &str,
    ) -> Self {
        let size = match options.size {
            PhotonSize::Width { width } => format!("w{width}"),
            PhotonSize::Height { height } => format!("h{height}"),
            PhotonSize::Crop { width, height } => format!("crop{width}x{height}"),
            PhotonSize::Fit { width, height } => format!("fit{width}x{height}"),
        };
        let quality = options
            .quality
            .map(|quality| quality.to_string())
            .unwrap_or_default();
        let format = match format {
            PhotonFormat::Jpeg => "jpeg",
            PhotonFormat::Webp => "webp",
        };
        Self {
            folder: format!("{account}/{}", site_folder(site)),
            name: hash(&format!("{image_url}\n{size}\n{quality}\n{format}")),
        }
    }

    fn path(&self, directory: &Path) -> PathBuf {
        directory.join(&self.folder).join(&self.name)
    }
}

/// The name of the folder holding the images fetched with `authentication`'s bearer token. Every
/// other client, signed out or not using a token, shares one folder, because its images are
/// fetched without a token.
pub(super) fn account_folder(authentication: &WpAuthentication) -> String {
    match authentication {
        WpAuthentication::Bearer { token } => hash(&format!("bearer:{token}")),
        _ => hash(""),
    }
}

/// The name of the folder holding `site`'s images, or the shared folder's for `None`.
fn site_folder(site: Option<&SiteInfo>) -> String {
    hash(&match site {
        None => String::new(),
        Some(SiteInfo::WordPressCom { site_id }) => format!("wordpress.com:{site_id}"),
        Some(SiteInfo::SelfHosted { site_url, .. }) => format!("self-hosted:{}", site_url.url()),
    })
}

fn hash(value: &str) -> String {
    Sha256::digest(value)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use wp_api::prelude::ParsedUrl;
    use wp_api::wp_com::WpComSiteId;

    /// A JPEG whose bytes end with `bytes`.
    fn image(bytes: &[u8]) -> Vec<u8> {
        [&[0xFF, 0xD8, 0xFF, 0xE0][..], bytes].concat()
    }

    /// The contents of the cached image for `key`, if there is one.
    async fn cached(cache: &ImageDiskCache, key: &CacheKey) -> Option<Vec<u8>> {
        let image = cache.lookup(key).await.0?;
        Some(fs::read(image.path).unwrap())
    }

    /// Downloads `contents` to a file the way the client does, stores it for `key`, and deletes
    /// the download as the client does once every caller is done with it.
    async fn store_download(
        cache: &ImageDiskCache,
        key: &CacheKey,
        contents: Vec<u8>,
        clears: u64,
    ) -> Option<ImageData> {
        let downloaded = cache.download_path();
        fs::write(&downloaded, &contents).unwrap();
        let info = read_image_file_info_at(&downloaded).unwrap().unwrap();
        let stored = cache.store(key, &downloaded, info, clears).await;
        fs::remove_file(downloaded).unwrap();
        stored
    }

    fn key(name: &str) -> CacheKey {
        site_key(name, None)
    }

    fn site_key(name: &str, site: Option<&SiteInfo>) -> CacheKey {
        account_key(name, site, &WpAuthentication::None)
    }

    fn account_key(
        name: &str,
        site: Option<&SiteInfo>,
        authentication: &WpAuthentication,
    ) -> CacheKey {
        CacheKey::new(
            &format!("https://example.com/{name}.jpg"),
            &PhotonOptions {
                size: PhotonSize::Width { width: 400 },
                quality: None,
            },
            PhotonFormat::Jpeg,
            site,
            &account_folder(authentication),
        )
    }

    fn bearer(token: &str) -> WpAuthentication {
        WpAuthentication::Bearer {
            token: token.to_string(),
        }
    }

    fn wpcom_site(site_id: u64) -> SiteInfo {
        SiteInfo::WordPressCom {
            site_id: WpComSiteId(site_id),
        }
    }

    fn self_hosted_site(url: &str) -> SiteInfo {
        let url = Arc::new(ParsedUrl::parse(url).unwrap());
        SiteInfo::SelfHosted {
            site_url: url.clone(),
            api_root: url,
        }
    }

    /// A cache that doesn't protect returned images from eviction, so eviction order can be
    /// tested.
    fn open(directory: &Path, max_bytes: u64) -> ImageDiskCache {
        ImageDiskCache {
            protect_for: Duration::ZERO,
            ..ImageDiskCache::new(
                directory.to_string_lossy().into_owned(),
                ByteSize::Bytes(max_bytes),
            )
        }
    }

    /// How many times the cache has been cleared, as a download starting now would record it.
    async fn clears(cache: &ImageDiskCache) -> u64 {
        cache.lookup(&key("unused")).await.1.unwrap()
    }

    async fn put(cache: &ImageDiskCache, name: &str, contents: Vec<u8>) {
        put_key(cache, &key(name), contents).await;
    }

    async fn put_key(cache: &ImageDiskCache, key: &CacheKey, contents: Vec<u8>) {
        let clears = clears(cache).await;
        store_download(cache, key, contents, clears).await;
    }

    /// The image files in the site folders, leaving out the database and the partial folder.
    fn image_files(directory: &Path) -> usize {
        hash_folders(directory)
            .unwrap()
            .into_iter()
            .flat_map(|(_, account)| hash_folders(&account).unwrap())
            .map(|(_, site)| fs::read_dir(site).unwrap().count())
            .sum()
    }

    #[tokio::test]
    async fn creating_a_cache_touches_nothing_until_it_is_used() {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path().join("images");

        let cache = open(&directory, 1_000_000);
        assert!(!directory.exists());

        cache.size_in_bytes().await.unwrap();
        assert!(directory.join(DATABASE).exists());
    }

    #[tokio::test]
    async fn work_runs_on_the_caches_own_thread() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);

        let worker = cache.run(|_| std::thread::current().id()).await.unwrap();

        assert_ne!(worker, std::thread::current().id());
    }

    #[tokio::test]
    async fn a_stored_image_comes_back_with_its_format() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);

        put(&cache, "a", image(b"jpeg")).await;

        assert_eq!(cached(&cache, &key("a")).await, Some(image(b"jpeg")));
        assert_eq!(cached(&cache, &key("b")).await, None);
    }

    #[tokio::test]
    async fn sizes_are_counted_in_whole_blocks() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);

        put(&cache, "a", image(b"jpeg")).await;
        put(&cache, "b", image(&[0; 5_000])).await;

        assert_eq!(cache.size_in_bytes().await.unwrap(), BLOCK_SIZE * 3);
    }

    #[tokio::test]
    async fn images_are_still_there_after_reopening() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"jpeg")).await;
        drop(cache);

        let reopened = open(folder.path(), 1_000_000);

        assert_eq!(cached(&reopened, &key("a")).await, Some(image(b"jpeg")));
        assert_eq!(reopened.size_in_bytes().await.unwrap(), BLOCK_SIZE);
    }

    #[tokio::test]
    async fn the_least_recently_used_image_is_deleted_first() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), BLOCK_SIZE * 2);
        put(&cache, "a", image(b"a")).await;
        put(&cache, "b", image(b"b")).await;
        cache.lookup(&key("a")).await;

        put(&cache, "c", image(b"c")).await;

        assert!(cached(&cache, &key("a")).await.is_some());
        assert_eq!(cached(&cache, &key("b")).await, None);
        assert!(cached(&cache, &key("c")).await.is_some());
        assert_eq!(cache.size_in_bytes().await.unwrap(), BLOCK_SIZE * 2);
        assert_eq!(image_files(folder.path()), 2);
    }

    #[tokio::test]
    async fn reopening_with_a_smaller_limit_deletes_the_oldest_images() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"a")).await;
        put(&cache, "b", image(b"b")).await;
        drop(cache);

        let reopened = open(folder.path(), BLOCK_SIZE);

        assert_eq!(cached(&reopened, &key("a")).await, None);
        assert!(cached(&reopened, &key("b")).await.is_some());
        assert_eq!(image_files(folder.path()), 1);
    }

    #[tokio::test]
    async fn an_image_bigger_than_the_cache_isnt_stored() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), BLOCK_SIZE);

        put(&cache, "a", image(&[0; 5_000])).await;

        assert_eq!(cached(&cache, &key("a")).await, None);
        assert_eq!(cache.size_in_bytes().await.unwrap(), 0);
        assert_eq!(image_files(folder.path()), 0);
    }

    #[tokio::test]
    async fn storing_an_image_again_replaces_it() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);

        put(&cache, "a", image(b"old")).await;
        put(&cache, "a", image(b"newer")).await;

        assert_eq!(cached(&cache, &key("a")).await, Some(image(b"newer")));
        assert_eq!(cache.size_in_bytes().await.unwrap(), BLOCK_SIZE);
    }

    #[tokio::test]
    async fn clearing_deletes_every_image() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"jpeg")).await;

        cache.clear().await.unwrap();

        assert_eq!(cached(&cache, &key("a")).await, None);
        assert_eq!(cache.size_in_bytes().await.unwrap(), 0);
        assert_eq!(image_files(folder.path()), 0);
    }

    #[tokio::test]
    async fn a_download_that_started_before_clearing_isnt_stored() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        let clears = clears(&cache).await;

        cache.clear().await.unwrap();
        store_download(&cache, &key("a"), image(b"jpeg"), clears).await;

        assert_eq!(cached(&cache, &key("a")).await, None);
        assert_eq!(image_files(folder.path()), 0);
        assert_eq!(
            fs::read_dir(folder.path().join(PARTIAL_FOLDER))
                .unwrap()
                .count(),
            0
        );
    }

    #[tokio::test]
    async fn an_unreadable_image_is_a_miss_and_is_removed() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"jpeg")).await;
        fs::write(key("a").path(folder.path()), [200]).unwrap();

        assert_eq!(cached(&cache, &key("a")).await, None);
        assert_eq!(cache.size_in_bytes().await.unwrap(), 0);
        assert_eq!(image_files(folder.path()), 0);
    }

    #[tokio::test]
    async fn an_image_deleted_from_outside_is_a_miss_and_is_removed() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"jpeg")).await;
        fs::remove_file(key("a").path(folder.path())).unwrap();

        assert_eq!(cached(&cache, &key("a")).await, None);
        assert_eq!(cache.size_in_bytes().await.unwrap(), 0);
    }

    #[tokio::test]
    async fn a_deleted_folder_opens_as_an_empty_cache() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"jpeg")).await;
        drop(cache);
        fs::remove_dir_all(folder.path()).unwrap();

        let reopened = open(folder.path(), 1_000_000);

        assert_eq!(cached(&reopened, &key("a")).await, None);
        assert_eq!(reopened.size_in_bytes().await.unwrap(), 0);
    }

    #[tokio::test]
    async fn a_folder_emptied_while_in_use_is_set_up_again() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"a")).await;
        for entry in fs::read_dir(folder.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                fs::remove_dir_all(path).unwrap();
            } else {
                fs::remove_file(path).unwrap();
            }
        }

        put(&cache, "b", image(b"b")).await;

        assert_eq!(cached(&cache, &key("a")).await, None);
        assert_eq!(cached(&cache, &key("b")).await, Some(image(b"b")));
        assert_eq!(cache.size_in_bytes().await.unwrap(), BLOCK_SIZE);
    }

    #[tokio::test]
    async fn a_damaged_database_is_replaced_and_rebuilt_from_the_images() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"a")).await;
        drop(cache);
        delete_database(folder.path());
        fs::write(folder.path().join(DATABASE), vec![b'x'; 8192]).unwrap();

        let reopened = open(folder.path(), 1_000_000);
        put(&reopened, "b", image(b"b")).await;

        assert_eq!(cached(&reopened, &key("a")).await, Some(image(b"a")));
        assert_eq!(cached(&reopened, &key("b")).await, Some(image(b"b")));
    }

    #[tokio::test]
    async fn clearing_deletes_images_the_database_doesnt_list() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"a")).await;
        let unlisted = key("b").path(folder.path());
        fs::write(&unlisted, image(b"b")).unwrap();
        fs::write(folder.path().join("not-a-cached-image.txt"), b"keep").unwrap();

        cache.clear().await.unwrap();

        assert_eq!(image_files(folder.path()), 0);
        assert!(!unlisted.exists());
        assert!(folder.path().join("not-a-cached-image.txt").exists());
    }

    #[tokio::test]
    async fn storing_one_download_twice_for_the_same_image_leaves_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        let started = clears(&cache).await;
        let downloaded = cache.download_path();
        fs::write(&downloaded, image(b"a")).unwrap();
        let info = read_image_file_info_at(&downloaded).unwrap().unwrap();

        for _ in 0..2 {
            cache
                .store(&key("a"), &downloaded, info, started)
                .await
                .unwrap();
        }
        fs::remove_file(&downloaded).unwrap();

        assert_eq!(
            fs::read_dir(folder.path().join(PARTIAL_FOLDER))
                .unwrap()
                .count(),
            0
        );
        assert_eq!(cached(&cache, &key("a")).await, Some(image(b"a")));
    }

    fn delete_database(directory: &Path) {
        for suffix in ["", "-wal", "-shm"] {
            remove_if_present(&directory.join(format!("{DATABASE}{suffix}"))).unwrap();
        }
    }

    #[tokio::test]
    async fn a_deleted_database_is_rebuilt_from_the_images_left() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"a")).await;
        put(&cache, "b", image(&[0; 5_000])).await;
        drop(cache);
        delete_database(folder.path());
        fs::write(folder.path().join("not-a-cached-image.txt"), b"keep").unwrap();

        let reopened = open(folder.path(), 1_000_000);

        assert_eq!(reopened.size_in_bytes().await.unwrap(), BLOCK_SIZE * 3);
        assert_eq!(cached(&reopened, &key("a")).await, Some(image(b"a")));
        assert!(folder.path().join("not-a-cached-image.txt").exists());
    }

    #[tokio::test]
    async fn a_rebuilt_database_evicts_the_oldest_images_first() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"a")).await;
        std::thread::sleep(std::time::Duration::from_millis(20));
        put(&cache, "b", image(b"b")).await;
        drop(cache);
        delete_database(folder.path());

        let reopened = open(folder.path(), BLOCK_SIZE);

        assert_eq!(cached(&reopened, &key("a")).await, None);
        assert!(cached(&reopened, &key("b")).await.is_some());
        assert_eq!(image_files(folder.path()), 1);
    }

    #[tokio::test]
    async fn a_clear_from_another_cache_on_the_folder_stops_a_download_being_stored() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        let clears = clears(&cache).await;

        open(folder.path(), 1_000_000).clear().await.unwrap();
        store_download(&cache, &key("a"), image(b"jpeg"), clears).await;

        assert_eq!(cached(&cache, &key("a")).await, None);
        assert_eq!(cache.size_in_bytes().await.unwrap(), 0);
        assert_eq!(image_files(folder.path()), 0);
    }

    #[tokio::test]
    async fn images_deleted_from_outside_stop_counting_on_first_use() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"a")).await;
        put(&cache, "b", image(b"b")).await;
        drop(cache);
        fs::remove_file(key("a").path(folder.path())).unwrap();

        let reopened = open(folder.path(), 1_000_000);

        assert_eq!(reopened.size_in_bytes().await.unwrap(), BLOCK_SIZE);
    }

    #[tokio::test]
    async fn images_the_database_lost_are_counted_on_first_use() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"a")).await;
        put(&cache, "b", image(b"b")).await;
        drop(cache);
        Connection::open(folder.path().join(DATABASE))
            .unwrap()
            .execute("DELETE FROM images WHERE name = ?1", [&key("b").name])
            .unwrap();

        let reopened = open(folder.path(), 1_000_000);

        assert_eq!(reopened.size_in_bytes().await.unwrap(), BLOCK_SIZE * 2);
        assert_eq!(cached(&reopened, &key("b")).await, Some(image(b"b")));
    }

    #[tokio::test]
    async fn old_partial_files_are_deleted_on_first_use_and_recent_ones_kept() {
        let folder = tempfile::tempdir().unwrap();
        let partial = folder.path().join(PARTIAL_FOLDER);
        fs::create_dir_all(&partial).unwrap();
        fs::write(partial.join("old"), b"half").unwrap();
        fs::File::options()
            .write(true)
            .open(partial.join("old"))
            .unwrap()
            .set_modified(SystemTime::now() - PARTIAL_FILE_LIFETIME)
            .unwrap();
        // Possibly another cache's download, still being written.
        fs::write(partial.join("recent"), b"half").unwrap();

        open(folder.path(), 1_000_000)
            .size_in_bytes()
            .await
            .unwrap();

        let left: Vec<_> = fs::read_dir(&partial)
            .unwrap()
            .map(|file| file.unwrap().file_name())
            .collect();
        assert_eq!(left, ["recent"]);
    }

    #[tokio::test]
    async fn an_image_returned_in_the_last_minute_isnt_evicted() {
        let folder = tempfile::tempdir().unwrap();
        let cache = ImageDiskCache::new(
            folder.path().to_string_lossy().into_owned(),
            ByteSize::Bytes(BLOCK_SIZE),
        );
        put(&cache, "a", image(b"a")).await;

        put(&cache, "b", image(b"b")).await;

        // Over the limit until "a" is a minute old.
        assert!(cached(&cache, &key("a")).await.is_some());
        assert!(cached(&cache, &key("b")).await.is_some());
        assert_eq!(cache.size_in_bytes().await.unwrap(), BLOCK_SIZE * 2);
    }

    #[tokio::test]
    async fn a_stored_download_stays_where_it_was_downloaded_too() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        let clears = clears(&cache).await;
        let downloaded = cache.download_path();
        fs::write(&downloaded, image(b"a")).unwrap();
        let info = read_image_file_info_at(&downloaded).unwrap().unwrap();

        let stored = cache
            .store(&key("a"), &downloaded, info, clears)
            .await
            .unwrap();

        // Another caller sharing the download can still store it under its own key.
        assert_eq!(fs::read(&downloaded).unwrap(), image(b"a"));
        assert_eq!(fs::read(stored.path).unwrap(), image(b"a"));
        assert!(
            store_download(
                &cache,
                &site_key("a", Some(&wpcom_site(1))),
                image(b"a"),
                clears
            )
            .await
            .is_some()
        );
    }

    #[test]
    fn sizes_are_powers_of_a_thousand_and_saturate() {
        assert_eq!(ByteSize::Bytes(7).bytes(), 7);
        assert_eq!(ByteSize::Kilobytes(2).bytes(), 2_000);
        assert_eq!(ByteSize::Megabytes(250).bytes(), 250_000_000);
        assert_eq!(ByteSize::Gigabytes(3).bytes(), 3_000_000_000);
        assert_eq!(ByteSize::Gigabytes(u64::MAX).bytes(), u64::MAX);
    }

    #[test]
    fn keys_differ_by_url_size_quality_and_format() {
        let key = |url: &str, size, quality, format| {
            CacheKey::new(
                url,
                &PhotonOptions { size, quality },
                format,
                None,
                "account",
            )
        };
        let a = "https://example.com/a.jpg";
        let width = PhotonSize::Width { width: 400 };
        let base = key(a, width, None, PhotonFormat::Jpeg);

        assert_eq!(base, key(a, width, None, PhotonFormat::Jpeg));
        assert_ne!(
            base,
            key("https://example.com/b.jpg", width, None, PhotonFormat::Jpeg)
        );
        assert_ne!(
            base,
            key(
                a,
                PhotonSize::Height { height: 400 },
                None,
                PhotonFormat::Jpeg
            )
        );
        assert_ne!(base, key(a, width, Some(80), PhotonFormat::Jpeg));
        assert_ne!(base, key(a, width, None, PhotonFormat::Webp));
    }

    #[test]
    fn each_site_has_its_own_folder() {
        let folders = [
            site_key("a", None).folder,
            site_key("a", Some(&wpcom_site(1))).folder,
            site_key("a", Some(&wpcom_site(2))).folder,
            site_key("a", Some(&self_hosted_site("https://example.com"))).folder,
        ];

        assert_eq!(
            folders
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            4
        );
        assert_eq!(
            site_key("a", Some(&wpcom_site(1))),
            site_key("a", Some(&wpcom_site(1)))
        );
    }

    #[tokio::test]
    async fn clearing_a_site_deletes_only_its_images() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        let (one, two) = (wpcom_site(1), self_hosted_site("https://example.com"));
        put_key(&cache, &site_key("a", Some(&one)), image(b"a")).await;
        put_key(&cache, &site_key("b", Some(&one)), image(b"b")).await;
        put_key(&cache, &site_key("a", Some(&two)), image(b"a")).await;
        put(&cache, "a", image(b"a")).await;

        cache.clear_site(one.clone()).await.unwrap();

        assert_eq!(cached(&cache, &site_key("a", Some(&one))).await, None);
        assert_eq!(cached(&cache, &site_key("b", Some(&one))).await, None);
        assert!(cached(&cache, &site_key("a", Some(&two))).await.is_some());
        assert!(cached(&cache, &key("a")).await.is_some());
        assert_eq!(cache.size_in_bytes().await.unwrap(), BLOCK_SIZE * 2);
        assert!(
            !site_key("a", Some(&one))
                .path(folder.path())
                .parent()
                .unwrap()
                .exists()
        );
    }

    #[test]
    fn each_account_has_its_own_folder() {
        let site = Some(wpcom_site(1));
        let signed_out = site_key("a", site.as_ref());
        let one = account_key("a", site.as_ref(), &bearer("one"));
        let two = account_key("a", site.as_ref(), &bearer("two"));

        assert_ne!(one, two);
        assert_ne!(one, signed_out);
        assert_eq!(one, account_key("a", site.as_ref(), &bearer("one")));
        assert!(!one.folder.contains("one"));
    }

    #[tokio::test]
    async fn clearing_an_account_deletes_only_its_images() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        let site = Some(wpcom_site(1));
        let key = |name, site: Option<&SiteInfo>, token| account_key(name, site, &bearer(token));
        put_key(&cache, &key("a", site.as_ref(), "one"), image(b"a")).await;
        put_key(&cache, &key("b", None, "one"), image(b"b")).await;
        put_key(&cache, &key("a", site.as_ref(), "two"), image(b"a")).await;

        cache
            .clear_account(account_folder(&bearer("one")))
            .await
            .unwrap();

        assert_eq!(cached(&cache, &key("a", site.as_ref(), "one")).await, None);
        assert_eq!(cached(&cache, &key("b", None, "one")).await, None);
        assert!(
            cached(&cache, &key("a", site.as_ref(), "two"))
                .await
                .is_some()
        );
        assert_eq!(image_files(folder.path()), 1);
    }

    #[tokio::test]
    async fn clearing_a_site_deletes_its_images_for_every_account() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        let site = wpcom_site(1);
        let key = |site: Option<&SiteInfo>, token| account_key("a", site, &bearer(token));
        put_key(&cache, &key(Some(&site), "one"), image(b"a")).await;
        put_key(&cache, &key(Some(&site), "two"), image(b"a")).await;
        put_key(&cache, &key(None, "two"), image(b"a")).await;

        cache.clear_site(site.clone()).await.unwrap();

        assert_eq!(image_files(folder.path()), 1);
        assert_eq!(cache.size_in_bytes().await.unwrap(), BLOCK_SIZE);
    }

    #[tokio::test]
    async fn a_download_that_started_before_clearing_a_site_isnt_stored() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        let site = wpcom_site(1);
        let started = clears(&cache).await;

        cache.clear_site(site.clone()).await.unwrap();
        store_download(&cache, &site_key("a", Some(&site)), image(b"a"), started).await;

        assert_eq!(cached(&cache, &site_key("a", Some(&site))).await, None);
        assert_eq!(image_files(folder.path()), 0);
    }

    #[tokio::test]
    async fn clearing_everything_deletes_the_site_folders() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put_key(&cache, &site_key("a", Some(&wpcom_site(1))), image(b"a")).await;
        put(&cache, "a", image(b"a")).await;

        cache.clear().await.unwrap();

        let folders = fs::read_dir(folder.path())
            .unwrap()
            .filter(|entry| is_hash(&entry.as_ref().unwrap().file_name().to_string_lossy()))
            .count();
        assert_eq!(folders, 0);
    }

    #[tokio::test]
    async fn a_rebuilt_database_can_still_clear_a_site() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        let site = wpcom_site(1);
        put_key(&cache, &site_key("a", Some(&site)), image(b"a")).await;
        put(&cache, "b", image(b"b")).await;
        drop(cache);
        delete_database(folder.path());

        let reopened = open(folder.path(), 1_000_000);
        reopened.clear_site(site.clone()).await.unwrap();

        assert_eq!(cached(&reopened, &site_key("a", Some(&site))).await, None);
        assert_eq!(cached(&reopened, &key("b")).await, Some(image(b"b")));
        assert_eq!(reopened.size_in_bytes().await.unwrap(), BLOCK_SIZE);
    }

    #[tokio::test]
    async fn a_database_from_another_version_is_rebuilt_from_the_images() {
        let folder = tempfile::tempdir().unwrap();
        let cache = open(folder.path(), 1_000_000);
        put(&cache, "a", image(b"a")).await;
        drop(cache);
        let database = Connection::open(folder.path().join(DATABASE)).unwrap();
        database
            .execute_batch(
                "DROP TABLE images; CREATE TABLE images (name TEXT); PRAGMA user_version = 0;",
            )
            .unwrap();
        drop(database);

        let reopened = open(folder.path(), 1_000_000);

        assert_eq!(cached(&reopened, &key("a")).await, Some(image(b"a")));
        assert_eq!(reopened.size_in_bytes().await.unwrap(), BLOCK_SIZE);
    }
}
