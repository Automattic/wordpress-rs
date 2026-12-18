use crate::{
    collection::FetchError, service::entity_state_service::EntityStateService, sync::DbEntityState,
};
use std::{
    collections::{BTreeSet, HashSet},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use wp_api::{
    api_client::WpApiClient,
    html_entities::decode_html_entities,
    request::endpoint::terms_endpoint::TermEndpointType,
    taxonomies::TaxonomyType,
    terms::{
        AnyTermWithEditContext, AnyTermWithViewContext, TermCreateParams, TermId, TermListParams,
        TermUpdateParams,
    },
};
use wp_mobile_cache::{
    SqliteDbError, WpApiCache,
    db_types::{db_site::DbSite, terms::DbTerm},
    repository::{
        entity_state::EntityType,
        term_relationships::TermRelationshipRepository,
        terms::{TermRefreshRepository, TermRepository},
    },
};

/// The most IDs the terms endpoint returns in one page.
const MAX_TERMS_PER_REQUEST: usize = 100;

/// A taxonomy whose terms are stored for offline use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum TermTaxonomy {
    Category,
    Tag,
}

impl TermTaxonomy {
    const ALL: [TermTaxonomy; 2] = [TermTaxonomy::Category, TermTaxonomy::Tag];

    fn taxonomy_type(&self) -> TaxonomyType {
        match self {
            TermTaxonomy::Category => TaxonomyType::Category,
            TermTaxonomy::Tag => TaxonomyType::PostTag,
        }
    }

    fn endpoint_type(&self) -> TermEndpointType {
        match self {
            TermTaxonomy::Category => TermEndpointType::Categories,
            TermTaxonomy::Tag => TermEndpointType::Tags,
        }
    }
}

/// A category or tag read from the cache.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StoredTerm {
    pub id: TermId,
    /// The name as the REST API returns it, which is HTML-encoded (`Tom &amp; Jerry`).
    ///
    /// Pass this form to code that matches names against the site.
    pub name: String,
    /// `name` with HTML character references decoded (`Tom & Jerry`), for showing to people.
    pub display_name: String,
    pub slug: String,
    /// The parent category as the REST API returns it: `0` for a top-level category, and `None`
    /// for a tag.
    pub parent: Option<TermId>,
    pub description: String,
    pub link: String,
}

impl From<DbTerm> for StoredTerm {
    fn from(term: DbTerm) -> Self {
        Self {
            id: term.id,
            display_name: decode_html_entities(term.name.clone()),
            name: term.name,
            slug: term.slug,
            parent: term.parent,
            description: term.description,
            link: term.link,
        }
    }
}

/// The stored terms for a list of IDs.
///
/// A caller that needs every name, such as an editor that saves the whole tag list, must treat a
/// non-empty `missing` as a failure: saving only the terms in `terms` would remove the others.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TermLookup {
    /// The stored terms, in the order of the requested IDs.
    pub terms: Vec<StoredTerm>,
    /// The requested IDs that have no stored term.
    pub missing: Vec<TermId>,
}

/// The stored categories and tags of one post.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PostTerms {
    pub categories: TermLookup,
    pub tags: TermLookup,
}

/// The outcome of [`TermService::refresh_stored_terms`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TermRefreshResult {
    /// The number of categories and tags fetched from the site.
    pub checked_count: u64,
    /// The number of categories and tags the site no longer has, which were removed from the
    /// cache and from the stored posts that used them.
    pub removed_count: u64,
    /// The number of stored posts that used a removed term. They are marked stale, so the next
    /// sync refetches them.
    pub stale_post_count: u64,
}

/// Whether a post list refresh also refreshes every stored term, with
/// [`TermService::refresh_stored_terms`].
///
/// A full refresh makes one request per 100 stored terms, and the post list refresh doesn't
/// return until it finishes. It runs alongside the post downloads, so it adds to the wait only
/// when it takes longer than they do. Loading more pages never runs one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum TermRefreshPolicy {
    /// Never. A post list refresh refetches only the terms of the posts on its first page.
    #[default]
    NeverUpdate,
    /// When the last full refresh that succeeded is more than `seconds` old, or none has. The time
    /// is stored in the cache, so it survives app restarts.
    UpdateInterval { seconds: u64 },
    /// On every post list refresh. Costly for a site with many tags.
    AlwaysUpdate,
}

/// Fetches and stores a site's categories and tags, so their names can be read offline.
///
/// Post sync fills the store for every post it saves, so apps don't need to call
/// [`TermService::fetch_terms`] for posts in a synced list.
#[derive(uniffi::Object)]
pub struct TermService {
    api_client: Arc<WpApiClient>,
    db_site: Arc<DbSite>,
    cache: Arc<WpApiCache>,
    refresh_policy: Mutex<TermRefreshPolicy>,
}

impl TermService {
    pub fn new(api_client: Arc<WpApiClient>, db_site: Arc<DbSite>, cache: Arc<WpApiCache>) -> Self {
        Self {
            api_client,
            db_site,
            cache,
            refresh_policy: Mutex::new(TermRefreshPolicy::default()),
        }
    }

    /// Returns whether the refresh policy says a post list refresh should also refresh every
    /// stored term now.
    pub(crate) fn full_refresh_due(&self) -> bool {
        let seconds = match *self.refresh_policy.lock().unwrap() {
            TermRefreshPolicy::NeverUpdate => return false,
            TermRefreshPolicy::AlwaysUpdate => return true,
            TermRefreshPolicy::UpdateInterval { seconds } => seconds,
        };
        let last = match self
            .cache
            .execute(|conn| TermRefreshRepository.last_full_refresh_at(conn, &self.db_site))
        {
            Ok(last) => last,
            Err(e) => {
                log::warn!(
                    "Failed to read when the stored terms were last refreshed: {}",
                    e
                );
                return false;
            }
        };
        let now = unix_now();
        // A clock set back since the last refresh would otherwise postpone the next one.
        last.is_none_or(|last| now < last || now - last >= seconds as i64)
    }

    /// Runs [`Self::refresh_stored_terms`], logs any error, and returns whether it succeeded.
    pub(crate) async fn refresh_stored_terms_logged(&self) -> bool {
        match self.refresh_stored_terms().await {
            Ok(_) => true,
            Err(e) => {
                log::warn!("Failed to refresh the stored terms: {}", e);
                false
            }
        }
    }

    /// Stores the terms of posts a list just saved, for a list that has its posts already.
    ///
    /// On a refresh, refreshes every stored term when the refresh policy says one is due, and
    /// otherwise refetches the terms of `post_ids`. Errors are logged and not returned, as in
    /// [`Self::store_terms_for_posts`].
    pub(crate) async fn store_terms_for_post_list(&self, post_ids: &[i64], is_refresh: bool) {
        let refreshed =
            is_refresh && self.full_refresh_due() && self.refresh_stored_terms_logged().await;
        self.store_terms_for_posts(post_ids, is_refresh && !refreshed)
            .await;
    }

    pub(crate) fn read_terms(
        &self,
        taxonomy: TermTaxonomy,
        ids: &[TermId],
    ) -> Result<TermLookup, SqliteDbError> {
        let taxonomy_type = taxonomy.taxonomy_type();
        let (found, missing) = self.cache.execute(|conn| {
            let found = TermRepository.select_by_ids(conn, &self.db_site, &taxonomy_type, ids)?;
            let missing = TermRepository.missing_ids(conn, &self.db_site, &taxonomy_type, ids)?;
            Ok::<_, SqliteDbError>((found, missing))
        })?;
        Ok(TermLookup {
            terms: found.into_iter().map(StoredTerm::from).collect(),
            missing,
        })
    }

    /// Fetches the terms with `ids` from the site, stores them, and returns the IDs the site
    /// returned.
    ///
    /// IDs the site doesn't return, such as deleted terms, are left out without an error.
    async fn fetch_and_store(
        &self,
        taxonomy: TermTaxonomy,
        ids: &[TermId],
    ) -> Result<HashSet<TermId>, FetchError> {
        let endpoint_type = taxonomy.endpoint_type();
        let mut returned = HashSet::new();
        for chunk in ids.chunks(MAX_TERMS_PER_REQUEST) {
            // `include` doesn't raise the page size, and a server may return smaller pages than
            // asked for, so follow pagination or terms past the first page are dropped.
            let mut params = Some(TermListParams {
                include: chunk.to_vec(),
                per_page: Some(MAX_TERMS_PER_REQUEST as u32),
                ..Default::default()
            });
            while let Some(page_params) = params {
                let response = self
                    .api_client
                    .terms()
                    .list_with_view_context(&endpoint_type, &page_params)
                    .await?;
                self.cache.execute(|conn| {
                    TermRepository.upsert_batch(conn, &self.db_site, &response.data)
                })?;
                returned.extend(response.data.iter().map(|term| term.id));
                params = response.next_page_params;
            }
        }
        Ok(returned)
    }

    /// Stores one term the site returned after a write.
    fn store_edited_term(&self, term: AnyTermWithEditContext) -> Result<StoredTerm, FetchError> {
        let term = view_from_edit(term);
        let (id, taxonomy) = (term.id, term.taxonomy.clone());
        let stored = self.cache.execute(|conn| {
            TermRepository.upsert_batch(conn, &self.db_site, std::slice::from_ref(&term))?;
            TermRepository.select_by_ids(conn, &self.db_site, &taxonomy, &[id])
        })?;
        stored
            .into_iter()
            .next()
            .map(StoredTerm::from)
            .ok_or_else(|| FetchError::Database {
                err_message: format!("Term {} was not found in the cache after saving it.", id.0),
            })
    }

    /// Fetches the terms with `ids`, stores them, and returns the IDs the site no longer has.
    ///
    /// IDs missing from the first answer are asked for again on their own before they count as
    /// gone. A term deleted while the pages of the first answer were fetched shifts later terms
    /// to earlier pages, so a term that still exists can be missing from it.
    async fn fetch_and_find_gone(
        &self,
        taxonomy: TermTaxonomy,
        ids: &[TermId],
    ) -> Result<Vec<TermId>, FetchError> {
        let returned = self.fetch_and_store(taxonomy, ids).await?;
        let missing: Vec<TermId> = ids
            .iter()
            .copied()
            .filter(|id| !returned.contains(id))
            .collect();
        if missing.is_empty() {
            return Ok(missing);
        }
        let returned = self.fetch_and_store(taxonomy, &missing).await?;
        Ok(missing
            .into_iter()
            .filter(|id| !returned.contains(id))
            .collect())
    }

    /// Removes the terms with `ids` from the cache and from every stored post, marks those posts
    /// stale so the next sync refetches them, and returns their IDs.
    ///
    /// Deleting a term on the site doesn't change the `modified_gmt` of its posts, so without the
    /// stale mark a sync would never refetch them. The site also gives the deleted categories'
    /// children a new parent, so those are refetched.
    async fn forget_terms(
        &self,
        taxonomy: TermTaxonomy,
        ids: &[TermId],
    ) -> Result<Vec<i64>, SqliteDbError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let taxonomy_type = taxonomy.taxonomy_type();
        let (post_ids, child_ids) = self.cache.execute(|conn| {
            let tx = conn.transaction()?;
            let post_ids = TermRelationshipRepository.object_ids_using_terms(
                &tx,
                &self.db_site,
                &taxonomy_type,
                ids,
            )?;
            let child_ids = TermRepository.child_ids(&tx, &self.db_site, &taxonomy_type, ids)?;
            TermRelationshipRepository.delete_terms_from_all_objects(
                &tx,
                &self.db_site,
                &taxonomy_type,
                ids,
            )?;
            TermRepository.delete_by_ids(&tx, &self.db_site, &taxonomy_type, ids)?;
            tx.commit()?;
            Ok::<_, SqliteDbError>((post_ids, child_ids))
        })?;
        if !post_ids.is_empty() {
            EntityStateService::save_batch(
                &self.cache,
                &self.db_site,
                EntityType::PostsEditContext,
                &post_ids,
                DbEntityState::Stale,
            );
        }
        // The terms are already forgotten, so a failure here isn't returned: the children keep
        // their old parent until the next full refresh.
        if !child_ids.is_empty()
            && let Err(e) = self.fetch_and_store(taxonomy, &child_ids).await
        {
            log::warn!(
                "Failed to refetch {} child term(s) of a deleted term: {}",
                child_ids.len(),
                e
            );
        }
        Ok(post_ids)
    }

    /// Stores the categories and tags of the stored posts with `post_ids`.
    ///
    /// Fetches only terms with no stored name, unless `refetch_stored` is set, which refetches
    /// them all so a term renamed on the site shows its new name. Errors are logged and not
    /// returned: the posts are already saved, and the next sync retries any names still missing.
    pub(crate) async fn store_terms_for_posts(&self, post_ids: &[i64], refetch_stored: bool) {
        if let Err(e) = self
            .try_store_terms_for_posts(post_ids, refetch_stored)
            .await
        {
            log::warn!(
                "Failed to store the terms of {} post(s): {}",
                post_ids.len(),
                e
            );
        }
    }

    async fn try_store_terms_for_posts(
        &self,
        post_ids: &[i64],
        refetch_stored: bool,
    ) -> Result<(), FetchError> {
        if post_ids.is_empty() {
            return Ok(());
        }
        let relationships = self.cache.execute(|conn| {
            TermRelationshipRepository.get_terms_for_objects(conn, &self.db_site, post_ids)
        })?;

        for taxonomy in TermTaxonomy::ALL {
            let taxonomy_type = taxonomy.taxonomy_type();
            let mut seen = HashSet::new();
            let ids: Vec<TermId> = relationships
                .values()
                .flatten()
                .filter(|relationship| relationship.taxonomy_type == taxonomy_type)
                .map(|relationship| relationship.term_id)
                .filter(|id| seen.insert(*id))
                .collect();

            let ids_to_fetch = if refetch_stored {
                ids
            } else {
                self.cache.execute(|conn| {
                    TermRepository.missing_ids(conn, &self.db_site, &taxonomy_type, &ids)
                })?
            };
            if !ids_to_fetch.is_empty() {
                let gone = self.fetch_and_find_gone(taxonomy, &ids_to_fetch).await?;
                self.forget_terms(taxonomy, &gone).await?;
            }
        }
        Ok(())
    }
}

#[uniffi::export]
impl TermService {
    /// Reads the stored terms with `ids`, without a network request.
    ///
    /// Returns the terms in the order of `ids`, and lists the IDs that have no stored term in
    /// `missing`.
    pub fn read_terms_from_db(
        &self,
        taxonomy: TermTaxonomy,
        ids: Vec<TermId>,
    ) -> Result<TermLookup, SqliteDbError> {
        self.read_terms(taxonomy, &ids)
    }

    /// Fetches the terms with `ids` from the site, stores them, and returns what is now stored.
    ///
    /// Terms the site no longer has are listed in `missing`, and are removed from the cache and
    /// from the stored posts that used them, as in [`Self::refresh_stored_terms`].
    pub async fn fetch_terms(
        &self,
        taxonomy: TermTaxonomy,
        ids: Vec<TermId>,
    ) -> Result<TermLookup, FetchError> {
        let mut seen = HashSet::new();
        let unique: Vec<TermId> = ids.iter().copied().filter(|id| seen.insert(*id)).collect();
        let gone = self.fetch_and_find_gone(taxonomy, &unique).await?;
        self.forget_terms(taxonomy, &gone).await?;
        Ok(self.read_terms(taxonomy, &ids)?)
    }

    /// Sets whether a post list refresh also refreshes every stored term. The default is
    /// [`TermRefreshPolicy::NeverUpdate`], and the policy isn't stored, so set it each time the
    /// service is created.
    pub fn set_refresh_policy(&self, policy: TermRefreshPolicy) {
        *self.refresh_policy.lock().unwrap() = policy;
    }

    /// Returns whether a post list refresh also refreshes every stored term.
    pub fn refresh_policy(&self) -> TermRefreshPolicy {
        *self.refresh_policy.lock().unwrap()
    }

    /// Refetches every stored category and tag, and every one a stored post uses, so renamed
    /// terms show their new names and deleted ones are removed.
    ///
    /// A term the site no longer returns is removed from the cache and from the stored posts that
    /// used it, and those posts are marked stale so the next sync refetches them. Nothing is
    /// removed unless every request succeeds. This makes one request per 100 terms, whatever the
    /// refresh policy, and records the time for [`TermRefreshPolicy::UpdateInterval`].
    pub async fn refresh_stored_terms(&self) -> Result<TermRefreshResult, FetchError> {
        let started = unix_now();
        let mut checked_count = 0;
        let mut gone = Vec::new();
        for taxonomy in TermTaxonomy::ALL {
            let taxonomy_type = taxonomy.taxonomy_type();
            let ids: Vec<TermId> = self.cache.execute(|conn| {
                let mut ids: BTreeSet<i64> = TermRepository
                    .stored_ids(conn, &self.db_site, &taxonomy_type)?
                    .into_iter()
                    .map(|id| id.0)
                    .collect();
                ids.extend(
                    TermRelationshipRepository
                        .term_ids_in_use(conn, &self.db_site, &taxonomy_type)?
                        .into_iter()
                        .map(|id| id.0),
                );
                Ok::<_, SqliteDbError>(ids.into_iter().map(TermId).collect())
            })?;
            gone.push((taxonomy, self.fetch_and_find_gone(taxonomy, &ids).await?));
            checked_count += ids.len();
        }

        let mut removed_count = 0;
        // A post can lose both a category and a tag, and counts once.
        let mut stale_posts = HashSet::new();
        for (taxonomy, ids) in gone {
            stale_posts.extend(self.forget_terms(taxonomy, &ids).await?);
            removed_count += ids.len();
        }
        let stale_post_count = stale_posts.len();
        // The terms are up to date either way, so a failure here only means the next refresh
        // comes sooner.
        if let Err(e) = self.cache.execute(|conn| {
            TermRefreshRepository.set_last_full_refresh_at(conn, &self.db_site, started)
        }) {
            log::warn!("Failed to record the time of the term refresh: {}", e);
        }
        Ok(TermRefreshResult {
            checked_count: checked_count as u64,
            removed_count: removed_count as u64,
            stale_post_count: stale_post_count as u64,
        })
    }

    /// Creates a term on the site, stores it, and returns it.
    pub async fn create_term(
        &self,
        taxonomy: TermTaxonomy,
        params: TermCreateParams,
    ) -> Result<StoredTerm, FetchError> {
        let response = self
            .api_client
            .terms()
            .create(&taxonomy.endpoint_type(), &params)
            .await?;
        self.store_edited_term(response.data)
    }

    /// Updates a term on the site, stores the new values, and returns them.
    pub async fn update_term(
        &self,
        taxonomy: TermTaxonomy,
        term_id: TermId,
        params: TermUpdateParams,
    ) -> Result<StoredTerm, FetchError> {
        let response = self
            .api_client
            .terms()
            .update(&taxonomy.endpoint_type(), &term_id, &params)
            .await?;
        self.store_edited_term(response.data)
    }

    /// Deletes a term on the site, then removes it from the cache and from the stored posts that
    /// used it. Those posts are marked stale, so the next sync refetches them, and a deleted
    /// category's stored children are refetched, since the site gives them a new parent.
    pub async fn delete_term(
        &self,
        taxonomy: TermTaxonomy,
        term_id: TermId,
    ) -> Result<(), FetchError> {
        self.api_client
            .terms()
            .delete(&taxonomy.endpoint_type(), &term_id)
            .await?;
        self.forget_terms(taxonomy, &[term_id]).await?;
        Ok(())
    }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

fn view_from_edit(term: AnyTermWithEditContext) -> AnyTermWithViewContext {
    AnyTermWithViewContext {
        id: term.id,
        count: term.count,
        description: term.description,
        link: term.link,
        name: term.name,
        slug: term.slug,
        taxonomy: term.taxonomy,
        parent: term.parent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::EmptyAppNotifier;
    use std::sync::Mutex;
    use wp_api::{
        prelude::*,
        request::{RequestContext, WpMultipartFormRequest},
    };
    use wp_mobile_cache::{
        MigrationManager, db_types::self_hosted_site::SelfHostedSite,
        repository::sites::SiteRepository,
    };

    /// A terms endpoint that answers `include` queries from `terms`, `page_size` terms a page,
    /// and creates, updates and deletes terms in `terms`.
    struct FakeSite {
        terms: Vec<(TermTaxonomy, i64, String)>,
        /// Category parents by category ID. A category not listed is top-level.
        parents: std::collections::HashMap<i64, i64>,
        /// IDs left out of the next `include` answer only, as a page shifted by a deletion would.
        skip_once: Vec<i64>,
        page_size: usize,
        offline: bool,
        requests: Vec<String>,
    }

    struct FakeSiteExecutor(Arc<Mutex<FakeSite>>);

    fn term_json(taxonomy: TermTaxonomy, id: i64, name: &str, parent: i64) -> serde_json::Value {
        let mut term = serde_json::json!({
            "id": id,
            "count": 1,
            "description": "",
            "link": format!("https://test.local/term/{id}"),
            "name": name,
            "slug": format!("term-{id}"),
            "taxonomy": taxonomy.taxonomy_type().to_string(),
            "meta": [],
        });
        if taxonomy == TermTaxonomy::Category {
            term["parent"] = serde_json::json!(parent);
        }
        term
    }

    impl FakeSite {
        fn answer(
            &mut self,
            method: RequestMethod,
            url: &str,
            body: Option<String>,
        ) -> Result<(Vec<u8>, u32), String> {
            self.requests.push(format!("{method:?} {url}"));
            if self.offline {
                return Err("The Internet connection appears to be offline.".to_string());
            }
            let url = url::Url::parse(url).unwrap();
            let segments: Vec<_> = url.path_segments().unwrap().collect();
            let (collection, term_id) = match segments.as_slice() {
                [.., collection @ ("tags" | "categories")] => (*collection, None),
                [.., collection @ ("tags" | "categories"), id] => {
                    (*collection, Some(id.parse::<i64>().unwrap()))
                }
                _ => panic!("unexpected request: {url}"),
            };
            let taxonomy = if collection == "categories" {
                TermTaxonomy::Category
            } else {
                TermTaxonomy::Tag
            };
            let body_name = || -> String {
                let body: serde_json::Value =
                    serde_json::from_str(body.as_deref().unwrap()).unwrap();
                body["name"].as_str().unwrap().to_string()
            };
            match (method.clone(), term_id) {
                (RequestMethod::GET, None) => {}
                (RequestMethod::POST, None) => {
                    let id = self.terms.iter().map(|(_, id, _)| *id).max().unwrap_or(0) + 1;
                    let name = body_name();
                    let term = term_json(taxonomy, id, &name, 0);
                    self.terms.push((taxonomy, id, name));
                    return Ok((serde_json::to_vec(&term).unwrap(), 1));
                }
                (RequestMethod::POST, Some(id)) => {
                    let name = body_name();
                    let stored = self
                        .terms
                        .iter_mut()
                        .find(|(t, i, _)| *t == taxonomy && *i == id)
                        .unwrap();
                    stored.2 = name.clone();
                    let term = term_json(taxonomy, id, &name, self.parent(taxonomy, id));
                    return Ok((serde_json::to_vec(&term).unwrap(), 1));
                }
                (RequestMethod::DELETE, Some(id)) => {
                    let index = self
                        .terms
                        .iter()
                        .position(|(t, i, _)| *t == taxonomy && *i == id)
                        .unwrap();
                    let (_, _, name) = self.terms.remove(index);
                    let parent = self.parent(taxonomy, id);
                    // WordPress moves a deleted category's children to its parent.
                    if taxonomy == TermTaxonomy::Category {
                        self.parents.remove(&id);
                        for child_parent in self.parents.values_mut() {
                            if *child_parent == id {
                                *child_parent = parent;
                            }
                        }
                    }
                    let response = serde_json::json!({
                        "deleted": true,
                        "previous": term_json(taxonomy, id, &name, parent),
                    });
                    return Ok((serde_json::to_vec(&response).unwrap(), 1));
                }
                _ => panic!("unexpected request: {method:?} {url}"),
            }
            let include: Vec<i64> = url
                .query_pairs()
                .filter(|(key, _)| key.starts_with("include"))
                .flat_map(|(_, value)| {
                    value
                        .split(',')
                        .map(|id| id.parse().unwrap())
                        .collect::<Vec<_>>()
                })
                .collect();
            let page: usize = url
                .query_pairs()
                .find(|(key, _)| key == "page")
                .map(|(_, value)| value.parse().unwrap())
                .unwrap_or(1);
            let skip = std::mem::take(&mut self.skip_once);
            let matching: Vec<_> = self
                .terms
                .iter()
                .filter(|(t, id, _)| *t == taxonomy && include.contains(id) && !skip.contains(id))
                .collect();
            let total_pages = matching.len().div_ceil(self.page_size).max(1);
            let body: Vec<serde_json::Value> = matching
                .iter()
                .skip((page - 1) * self.page_size)
                .take(self.page_size)
                .map(|(t, id, name)| term_json(*t, *id, name, self.parent(*t, *id)))
                .collect();
            Ok((serde_json::to_vec(&body).unwrap(), total_pages as u32))
        }

        fn parent(&self, taxonomy: TermTaxonomy, id: i64) -> i64 {
            match taxonomy {
                TermTaxonomy::Category => self.parents.get(&id).copied().unwrap_or(0),
                TermTaxonomy::Tag => 0,
            }
        }
    }

    #[async_trait::async_trait]
    impl RequestExecutor for FakeSiteExecutor {
        async fn execute(
            &self,
            request: Arc<WpNetworkRequest>,
        ) -> Result<WpNetworkResponse, RequestExecutionError> {
            let answer = self.0.lock().unwrap().answer(
                request.method(),
                &request.url().0,
                request.body_as_string(),
            );
            match answer {
                Ok((body, total_pages)) => {
                    let mut headers = http::HeaderMap::new();
                    headers.insert("X-WP-TotalPages", total_pages.into());
                    Ok(WpNetworkResponse {
                        body,
                        status_code: 200,
                        response_header_map: Arc::new(WpNetworkHeaderMap::new(headers)),
                        request_url: request.url(),
                        response_url: None,
                        request_method: request.method(),
                        request_header_map: request.header_map(),
                    })
                }
                Err(error_message) => Err(RequestExecutionError::RequestExecutionFailed {
                    status_code: None,
                    redirects: None,
                    reason: RequestExecutionErrorReason::GenericError { error_message },
                    request_url: request.url().0,
                    request_method: request.method(),
                }),
            }
        }

        async fn upload(
            &self,
            _: Arc<WpMultipartFormRequest>,
        ) -> Result<WpNetworkResponse, RequestExecutionError> {
            unimplemented!("the terms tests don't upload")
        }

        async fn sleep(&self, _: u64) {}

        fn cancel(&self, _: Arc<RequestContext>) {}
    }

    struct Context {
        service: TermService,
        site: Arc<Mutex<FakeSite>>,
    }

    impl Context {
        fn new(terms: Vec<(TermTaxonomy, i64, &'static str)>, page_size: usize) -> Self {
            let site = Arc::new(Mutex::new(FakeSite {
                terms: terms
                    .into_iter()
                    .map(|(taxonomy, id, name)| (taxonomy, id, name.to_string()))
                    .collect(),
                parents: Default::default(),
                skip_once: Vec::new(),
                page_size,
                offline: false,
                requests: Vec::new(),
            }));
            let api_root = Arc::new(ParsedUrl::parse("https://test.local/wp-json").unwrap());
            let api_client = Arc::new(WpApiClient::new(
                Arc::new(WpOrgSiteApiUrlResolver::new(api_root)),
                WpApiClientDelegate {
                    auth_provider: Arc::new(WpAuthenticationProvider::none()),
                    request_executor: Arc::new(FakeSiteExecutor(site.clone())),
                    middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
                    app_notifier: Arc::new(EmptyAppNotifier),
                    language_provider: None,
                },
            ));
            let mut conn = rusqlite::Connection::open_in_memory().unwrap();
            MigrationManager::new(&conn)
                .unwrap()
                .perform_migrations()
                .unwrap();
            let db_site = SiteRepository
                .upsert_self_hosted_site(
                    &mut conn,
                    &SelfHostedSite {
                        url: "https://test.local".to_string(),
                        api_root: "https://test.local/wp-json".to_string(),
                    },
                )
                .unwrap()
                .db_site;
            let cache = Arc::new(WpApiCache::try_from(conn).unwrap());
            Self {
                service: TermService::new(api_client, Arc::new(db_site), cache),
                site,
            }
        }

        /// Stores that the post with `post_id` has the terms with `ids`, as post sync does.
        fn link_post(&self, post_id: i64, taxonomy: TermTaxonomy, ids: &[i64]) {
            let ids: Vec<TermId> = ids.iter().map(|id| TermId(*id)).collect();
            self.service.cache.execute(|conn| {
                let tx = conn.transaction().unwrap();
                TermRelationshipRepository
                    .sync_terms_for_object(
                        &tx,
                        &self.service.db_site,
                        post_id,
                        &taxonomy.taxonomy_type(),
                        &ids,
                    )
                    .unwrap();
                tx.commit().unwrap();
            });
        }

        fn names(&self, taxonomy: TermTaxonomy, ids: &[i64]) -> (Vec<String>, Vec<i64>) {
            let ids: Vec<TermId> = ids.iter().map(|id| TermId(*id)).collect();
            let lookup = self.service.read_terms_from_db(taxonomy, ids).unwrap();
            (
                lookup.terms.into_iter().map(|term| term.name).collect(),
                lookup.missing.into_iter().map(|id| id.0).collect(),
            )
        }

        fn post_state(&self, post_id: i64) -> Option<DbEntityState> {
            self.service
                .cache
                .execute(|conn| {
                    wp_mobile_cache::repository::entity_state::EntityStateRepository::get_state(
                        conn,
                        post_id,
                        &self.service.db_site,
                        EntityType::PostsEditContext,
                    )
                })
                .unwrap()
        }

        fn post_term_ids(&self, post_id: i64, taxonomy: TermTaxonomy) -> Vec<i64> {
            self.service
                .cache
                .execute(|conn| {
                    TermRelationshipRepository.get_terms_for_object(
                        conn,
                        &self.service.db_site,
                        post_id,
                        &taxonomy.taxonomy_type(),
                    )
                })
                .unwrap()
                .into_iter()
                .map(|id| id.0)
                .collect()
        }

        fn take_requests(&self) -> Vec<String> {
            std::mem::take(&mut self.site.lock().unwrap().requests)
        }
    }

    #[tokio::test]
    async fn test_storing_post_terms_fetches_every_name_past_100_ids_and_short_pages() {
        let tags: Vec<_> = (1..=150).map(|id| (TermTaxonomy::Tag, id, "tag")).collect();
        let ctx = Context::new(tags, 30);
        ctx.link_post(1, TermTaxonomy::Tag, &(1..=80).collect::<Vec<_>>());
        ctx.link_post(2, TermTaxonomy::Tag, &(60..=150).collect::<Vec<_>>());

        ctx.service.store_terms_for_posts(&[1, 2], false).await;

        let (names, missing) = ctx.names(TermTaxonomy::Tag, &(1..=150).collect::<Vec<_>>());
        assert_eq!(names.len(), 150);
        assert!(missing.is_empty());
        // Two chunks of at most 100 IDs, each read 30 terms a page: 4 pages, then 2.
        assert_eq!(ctx.take_requests().len(), 6);
    }

    #[tokio::test]
    async fn test_storing_post_terms_fetches_only_missing_names_unless_refetching() {
        let ctx = Context::new(
            vec![
                (TermTaxonomy::Tag, 1, "One"),
                (TermTaxonomy::Category, 2, "Two"),
            ],
            100,
        );
        ctx.link_post(1, TermTaxonomy::Tag, &[1]);
        ctx.link_post(1, TermTaxonomy::Category, &[2]);
        ctx.service.store_terms_for_posts(&[1], false).await;
        assert_eq!(ctx.take_requests().len(), 2, "one request per taxonomy");

        ctx.service.store_terms_for_posts(&[1], false).await;
        assert!(ctx.take_requests().is_empty(), "every name is stored");

        ctx.site.lock().unwrap().terms[0].2 = "Uno".to_string();
        ctx.service.store_terms_for_posts(&[1], true).await;
        assert_eq!(ctx.take_requests().len(), 2);
        assert_eq!(ctx.names(TermTaxonomy::Tag, &[1]).0, ["Uno"]);
    }

    #[tokio::test]
    async fn test_a_failed_term_fetch_leaves_names_missing_until_the_next_sync() {
        let ctx = Context::new(vec![(TermTaxonomy::Tag, 1, "Tom &amp; Jerry")], 100);
        ctx.link_post(1, TermTaxonomy::Tag, &[1]);
        ctx.site.lock().unwrap().offline = true;

        ctx.service.store_terms_for_posts(&[1], false).await;
        assert_eq!(ctx.names(TermTaxonomy::Tag, &[1]), (vec![], vec![1]));

        ctx.site.lock().unwrap().offline = false;
        ctx.service.store_terms_for_posts(&[1], false).await;
        let lookup = ctx
            .service
            .read_terms_from_db(TermTaxonomy::Tag, vec![TermId(1)])
            .unwrap();
        assert_eq!(lookup.terms[0].name, "Tom &amp; Jerry");
        assert_eq!(lookup.terms[0].display_name, "Tom & Jerry");
        assert!(lookup.missing.is_empty());
    }

    #[tokio::test]
    async fn test_a_term_deleted_on_the_site_is_reported_missing() {
        let ctx = Context::new(vec![(TermTaxonomy::Tag, 1, "One")], 100);

        let lookup = ctx
            .service
            .fetch_terms(TermTaxonomy::Tag, vec![TermId(1), TermId(2)])
            .await
            .unwrap();

        let names: Vec<_> = lookup.terms.iter().map(|term| term.name.as_str()).collect();
        assert_eq!(names, ["One"]);
        assert_eq!(lookup.missing, [TermId(2)]);
    }

    #[tokio::test]
    async fn test_fetch_terms_forgets_a_stored_term_deleted_on_the_site() {
        let ctx = Context::new(
            vec![(TermTaxonomy::Tag, 1, "One"), (TermTaxonomy::Tag, 2, "Two")],
            100,
        );
        ctx.service
            .fetch_terms(TermTaxonomy::Tag, vec![TermId(1), TermId(2)])
            .await
            .unwrap();
        // Tag 2 is deleted on the site, for example from the web.
        ctx.site.lock().unwrap().terms.retain(|(_, id, _)| *id != 2);

        let lookup = ctx
            .service
            .fetch_terms(TermTaxonomy::Tag, vec![TermId(1), TermId(2)])
            .await
            .unwrap();

        let names: Vec<_> = lookup.terms.iter().map(|term| term.name.as_str()).collect();
        assert_eq!(names, ["One"]);
        assert_eq!(lookup.missing, [TermId(2)]);
    }

    #[tokio::test]
    async fn test_a_post_that_lost_a_category_and_a_tag_counts_once_as_stale() {
        let ctx = Context::new(
            vec![
                (TermTaxonomy::Tag, 1, "One"),
                (TermTaxonomy::Category, 2, "Two"),
            ],
            100,
        );
        ctx.link_post(10, TermTaxonomy::Tag, &[1]);
        ctx.link_post(10, TermTaxonomy::Category, &[2]);
        ctx.service.store_terms_for_posts(&[10], false).await;
        // Both of post 10's terms are deleted on the site.
        ctx.site.lock().unwrap().terms.clear();

        let result = ctx.service.refresh_stored_terms().await.unwrap();

        assert_eq!(result.removed_count, 2);
        assert_eq!(
            result.stale_post_count, 1,
            "only post 10 used a removed term"
        );
    }

    #[tokio::test]
    async fn test_a_term_missing_from_one_answer_is_kept_when_asked_again() {
        let ctx = Context::new(
            vec![(TermTaxonomy::Tag, 1, "One"), (TermTaxonomy::Tag, 2, "Two")],
            100,
        );
        ctx.link_post(10, TermTaxonomy::Tag, &[1, 2]);
        ctx.service.store_terms_for_posts(&[10], false).await;
        ctx.take_requests();
        // Tag 2 still exists, but the first answer leaves it out.
        ctx.site.lock().unwrap().skip_once = vec![2];

        let result = ctx.service.refresh_stored_terms().await.unwrap();

        assert_eq!(result.removed_count, 0);
        assert_eq!(ctx.names(TermTaxonomy::Tag, &[1, 2]).1, Vec::<i64>::new());
        assert_eq!(ctx.post_term_ids(10, TermTaxonomy::Tag), [1, 2]);
        assert_eq!(ctx.post_state(10), None);
        let requests = ctx.take_requests();
        assert_eq!(requests.len(), 2, "{requests:?}");
        assert!(requests[1].ends_with("include=2"), "{requests:?}");
    }

    #[tokio::test]
    async fn test_a_post_list_refresh_forgets_a_deleted_tag_of_a_post_on_the_page() {
        let ctx = Context::new(
            vec![(TermTaxonomy::Tag, 1, "One"), (TermTaxonomy::Tag, 2, "Two")],
            100,
        );
        ctx.link_post(10, TermTaxonomy::Tag, &[1, 2]);
        ctx.service.store_terms_for_posts(&[10], false).await;
        ctx.site.lock().unwrap().terms.retain(|(_, id, _)| *id != 2);

        ctx.service.store_terms_for_posts(&[10], true).await;

        assert_eq!(ctx.names(TermTaxonomy::Tag, &[2]).1, [2]);
        assert_eq!(ctx.post_term_ids(10, TermTaxonomy::Tag), [1]);
        assert_eq!(ctx.post_state(10), Some(DbEntityState::Stale));
    }

    #[tokio::test]
    async fn test_deleting_a_category_refetches_its_stored_children() {
        let ctx = Context::new(
            vec![
                (TermTaxonomy::Category, 1, "Travel"),
                (TermTaxonomy::Category, 2, "Europe"),
                (TermTaxonomy::Category, 3, "France"),
            ],
            100,
        );
        ctx.site.lock().unwrap().parents = [(2, 1), (3, 2)].into_iter().collect();
        ctx.service
            .fetch_terms(
                TermTaxonomy::Category,
                vec![TermId(1), TermId(2), TermId(3)],
            )
            .await
            .unwrap();

        ctx.service
            .delete_term(TermTaxonomy::Category, TermId(2))
            .await
            .unwrap();

        let lookup = ctx
            .service
            .read_terms_from_db(TermTaxonomy::Category, vec![TermId(3)])
            .unwrap();
        assert_eq!(lookup.terms[0].parent, Some(TermId(1)));
    }

    #[tokio::test]
    async fn test_a_failed_child_refetch_still_deletes_the_category() {
        let ctx = Context::new(
            vec![
                (TermTaxonomy::Category, 1, "Europe"),
                (TermTaxonomy::Category, 2, "France"),
            ],
            100,
        );
        ctx.site.lock().unwrap().parents = [(2, 1)].into_iter().collect();
        ctx.service
            .fetch_terms(TermTaxonomy::Category, vec![TermId(1), TermId(2)])
            .await
            .unwrap();
        // The site deletes category 1 and then can't be reached for the child refetch.
        ctx.site.lock().unwrap().terms.retain(|(_, id, _)| *id != 1);
        ctx.site.lock().unwrap().offline = true;
        let forgotten = ctx
            .service
            .forget_terms(TermTaxonomy::Category, &[TermId(1)])
            .await;

        assert!(forgotten.is_ok(), "{forgotten:?}");
        assert_eq!(ctx.names(TermTaxonomy::Category, &[1, 2]).1, [1]);
    }

    #[tokio::test]
    async fn test_fetch_terms_returns_the_error_when_the_site_cannot_be_reached() {
        let ctx = Context::new(vec![(TermTaxonomy::Tag, 1, "One")], 100);
        ctx.site.lock().unwrap().offline = true;

        let result = ctx
            .service
            .fetch_terms(TermTaxonomy::Tag, vec![TermId(1)])
            .await;

        assert!(matches!(result, Err(FetchError::Api(_))), "{result:?}");
    }

    #[tokio::test]
    async fn test_refresh_stored_terms_removes_deleted_terms_and_marks_their_posts_stale() {
        let ctx = Context::new(
            vec![
                (TermTaxonomy::Tag, 1, "One"),
                (TermTaxonomy::Tag, 2, "Two"),
                (TermTaxonomy::Category, 3, "Three"),
            ],
            100,
        );
        ctx.link_post(10, TermTaxonomy::Tag, &[1, 2]);
        ctx.link_post(11, TermTaxonomy::Tag, &[1]);
        ctx.link_post(11, TermTaxonomy::Category, &[3]);
        ctx.service.store_terms_for_posts(&[10, 11], false).await;
        ctx.take_requests();

        // Tag 2 is deleted and tag 1 renamed on the site, which changes neither post.
        {
            let mut site = ctx.site.lock().unwrap();
            site.terms.retain(|(_, id, _)| *id != 2);
            site.terms[0].2 = "Uno".to_string();
        }
        let result = ctx.service.refresh_stored_terms().await.unwrap();

        assert_eq!(
            result,
            TermRefreshResult {
                checked_count: 3,
                removed_count: 1,
                stale_post_count: 1,
            }
        );
        // One request per taxonomy, and one more to check that tag 2 is really gone.
        assert_eq!(ctx.take_requests().len(), 3);
        assert_eq!(
            ctx.names(TermTaxonomy::Tag, &[1, 2]),
            (vec!["Uno".into()], vec![2])
        );
        assert_eq!(ctx.post_term_ids(10, TermTaxonomy::Tag), [1]);
        assert_eq!(ctx.post_state(10), Some(DbEntityState::Stale));
        assert_eq!(ctx.post_state(11), None);
    }

    #[tokio::test]
    async fn test_refresh_stored_terms_also_checks_terms_no_stored_post_uses() {
        let ctx = Context::new(vec![(TermTaxonomy::Tag, 1, "One")], 100);
        ctx.service
            .fetch_terms(TermTaxonomy::Tag, vec![TermId(1)])
            .await
            .unwrap();
        ctx.site.lock().unwrap().terms.clear();

        let result = ctx.service.refresh_stored_terms().await.unwrap();

        assert_eq!(result.removed_count, 1);
        assert_eq!(result.stale_post_count, 0);
        assert_eq!(ctx.names(TermTaxonomy::Tag, &[1]), (vec![], vec![1]));
    }

    #[tokio::test]
    async fn test_a_failed_refresh_removes_nothing() {
        let ctx = Context::new(vec![(TermTaxonomy::Tag, 1, "One")], 100);
        ctx.link_post(10, TermTaxonomy::Tag, &[1]);
        ctx.service.store_terms_for_posts(&[10], false).await;
        {
            let mut site = ctx.site.lock().unwrap();
            site.terms.clear();
            site.offline = true;
        }

        let result = ctx.service.refresh_stored_terms().await;

        assert!(matches!(result, Err(FetchError::Api(_))), "{result:?}");
        assert_eq!(ctx.names(TermTaxonomy::Tag, &[1]).0, ["One"]);
        assert_eq!(ctx.post_term_ids(10, TermTaxonomy::Tag), [1]);
        assert_eq!(ctx.post_state(10), None);
    }

    #[tokio::test]
    async fn test_creating_and_updating_a_term_stores_it() {
        let ctx = Context::new(vec![], 100);

        let created = ctx
            .service
            .create_term(
                TermTaxonomy::Tag,
                TermCreateParams {
                    name: "Tom &amp; Jerry".to_string(),
                    description: None,
                    slug: None,
                    parent: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(created.display_name, "Tom & Jerry");
        assert_eq!(
            ctx.names(TermTaxonomy::Tag, &[created.id.0]).0,
            ["Tom &amp; Jerry"]
        );

        let updated = ctx
            .service
            .update_term(
                TermTaxonomy::Tag,
                created.id,
                TermUpdateParams {
                    name: Some("Jerry".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(updated.name, "Jerry");
        assert_eq!(ctx.names(TermTaxonomy::Tag, &[created.id.0]).0, ["Jerry"]);
    }

    #[tokio::test]
    async fn test_deleting_a_term_removes_it_from_the_cache_and_its_posts() {
        let ctx = Context::new(
            vec![
                (TermTaxonomy::Category, 1, "One"),
                (TermTaxonomy::Category, 2, "Two"),
            ],
            100,
        );
        ctx.link_post(10, TermTaxonomy::Category, &[1, 2]);
        ctx.link_post(11, TermTaxonomy::Category, &[2]);
        ctx.service.store_terms_for_posts(&[10, 11], false).await;

        ctx.service
            .delete_term(TermTaxonomy::Category, TermId(1))
            .await
            .unwrap();

        assert_eq!(
            ctx.names(TermTaxonomy::Category, &[1, 2]),
            (vec!["Two".into()], vec![1])
        );
        assert_eq!(ctx.post_term_ids(10, TermTaxonomy::Category), [2]);
        assert_eq!(ctx.post_state(10), Some(DbEntityState::Stale));
        assert_eq!(ctx.post_state(11), None);
    }

    #[tokio::test]
    async fn test_a_failed_delete_keeps_the_term() {
        let ctx = Context::new(vec![(TermTaxonomy::Tag, 1, "One")], 100);
        ctx.link_post(10, TermTaxonomy::Tag, &[1]);
        ctx.service.store_terms_for_posts(&[10], false).await;
        ctx.site.lock().unwrap().offline = true;

        let result = ctx.service.delete_term(TermTaxonomy::Tag, TermId(1)).await;

        assert!(matches!(result, Err(FetchError::Api(_))), "{result:?}");
        assert_eq!(ctx.names(TermTaxonomy::Tag, &[1]).0, ["One"]);
        assert_eq!(ctx.post_term_ids(10, TermTaxonomy::Tag), [1]);
    }

    /// Sets up a post with tag 1, and a stored tag 2 that no stored post uses, then deletes tag 2
    /// on the site. Only a full refresh notices tag 2 is gone.
    async fn context_with_an_unused_deleted_tag() -> Context {
        let ctx = Context::new(
            vec![(TermTaxonomy::Tag, 1, "One"), (TermTaxonomy::Tag, 2, "Two")],
            100,
        );
        ctx.link_post(10, TermTaxonomy::Tag, &[1]);
        ctx.service
            .fetch_terms(TermTaxonomy::Tag, vec![TermId(1), TermId(2)])
            .await
            .unwrap();
        ctx.site.lock().unwrap().terms.retain(|(_, id, _)| *id != 2);
        ctx.take_requests();
        ctx
    }

    fn tag_2_is_stored(ctx: &Context) -> bool {
        ctx.names(TermTaxonomy::Tag, &[2]).1.is_empty()
    }

    fn set_last_full_refresh_at(ctx: &Context, unix_seconds: i64) {
        ctx.service
            .cache
            .execute(|conn| {
                TermRefreshRepository.set_last_full_refresh_at(
                    conn,
                    &ctx.service.db_site,
                    unix_seconds,
                )
            })
            .unwrap();
    }

    #[tokio::test]
    async fn test_never_update_refetches_only_the_page_on_a_list_refresh() {
        let ctx = context_with_an_unused_deleted_tag().await;
        assert_eq!(ctx.service.refresh_policy(), TermRefreshPolicy::NeverUpdate);

        ctx.service.store_terms_for_post_list(&[10], true).await;

        assert!(tag_2_is_stored(&ctx));
    }

    #[tokio::test]
    async fn test_update_interval_refreshes_once_per_interval() {
        let ctx = context_with_an_unused_deleted_tag().await;
        ctx.service
            .set_refresh_policy(TermRefreshPolicy::UpdateInterval { seconds: 3600 });

        // Loading more pages never runs a full refresh.
        ctx.service.store_terms_for_post_list(&[10], false).await;
        assert!(tag_2_is_stored(&ctx));

        ctx.service.store_terms_for_post_list(&[10], true).await;
        assert!(!tag_2_is_stored(&ctx));

        // Within the interval, a refresh refetches only the page's tags.
        ctx.take_requests();
        ctx.service.store_terms_for_post_list(&[10], true).await;
        let requests = ctx.take_requests();
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert!(requests[0].contains("/tags"), "{requests:?}");

        // Past the interval, it runs again.
        set_last_full_refresh_at(&ctx, unix_now() - 3601);
        assert!(ctx.service.full_refresh_due());
        ctx.service.store_terms_for_post_list(&[10], true).await;
        assert!(!ctx.service.full_refresh_due());
    }

    #[tokio::test]
    async fn test_update_interval_runs_when_the_clock_went_back() {
        let ctx = context_with_an_unused_deleted_tag().await;
        ctx.service
            .set_refresh_policy(TermRefreshPolicy::UpdateInterval { seconds: 3600 });
        set_last_full_refresh_at(&ctx, unix_now() + 60);

        assert!(ctx.service.full_refresh_due());
    }

    #[tokio::test]
    async fn test_a_manual_refresh_counts_toward_the_interval() {
        let ctx = context_with_an_unused_deleted_tag().await;
        ctx.service
            .set_refresh_policy(TermRefreshPolicy::UpdateInterval { seconds: 3600 });
        assert!(ctx.service.full_refresh_due());

        ctx.service.refresh_stored_terms().await.unwrap();

        assert!(!ctx.service.full_refresh_due());
    }

    #[tokio::test]
    async fn test_always_update_refreshes_on_every_list_refresh() {
        let ctx = context_with_an_unused_deleted_tag().await;
        ctx.service
            .set_refresh_policy(TermRefreshPolicy::AlwaysUpdate);

        ctx.service.store_terms_for_post_list(&[10], true).await;
        ctx.service.store_terms_for_post_list(&[10], true).await;

        // Two full refreshes. Only tags are stored, so the first is one request plus one to check
        // that tag 2 is really gone. The second is one request, and the page's names are all
        // stored by then, so nothing else is fetched.
        let requests = ctx.take_requests();
        assert_eq!(requests.len(), 3, "{requests:?}");
        assert!(!tag_2_is_stored(&ctx));
    }

    #[tokio::test]
    async fn test_a_failed_automatic_refresh_is_retried_on_the_next_list_refresh() {
        let ctx = context_with_an_unused_deleted_tag().await;
        ctx.service
            .set_refresh_policy(TermRefreshPolicy::UpdateInterval { seconds: 3600 });
        ctx.site.lock().unwrap().offline = true;
        ctx.service.store_terms_for_post_list(&[10], true).await;
        assert!(tag_2_is_stored(&ctx));
        assert!(ctx.service.full_refresh_due());

        ctx.site.lock().unwrap().offline = false;
        ctx.service.store_terms_for_post_list(&[10], true).await;

        assert!(!tag_2_is_stored(&ctx));
    }
}
