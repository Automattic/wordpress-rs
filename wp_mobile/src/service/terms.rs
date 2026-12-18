use crate::collection::FetchError;
use std::{collections::HashSet, sync::Arc};
use wp_api::{
    api_client::WpApiClient,
    html_entities::decode_html_entities,
    request::endpoint::terms_endpoint::TermEndpointType,
    taxonomies::TaxonomyType,
    terms::{TermId, TermListParams},
};
use wp_mobile_cache::{
    SqliteDbError, WpApiCache,
    db_types::{db_site::DbSite, terms::DbTerm},
    repository::{term_relationships::TermRelationshipRepository, terms::TermRepository},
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

/// Fetches and stores a site's categories and tags, so their names can be read offline.
///
/// Post sync fills the store for every post it saves, so apps don't need to call
/// [`TermService::fetch_terms`] for posts in a synced list.
#[derive(uniffi::Object)]
pub struct TermService {
    api_client: Arc<WpApiClient>,
    db_site: Arc<DbSite>,
    cache: Arc<WpApiCache>,
}

impl TermService {
    pub fn new(api_client: Arc<WpApiClient>, db_site: Arc<DbSite>, cache: Arc<WpApiCache>) -> Self {
        Self {
            api_client,
            db_site,
            cache,
        }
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

    /// Fetches the terms with `ids` from the site and stores them.
    ///
    /// IDs the site doesn't return, such as deleted terms, are left out without an error.
    async fn fetch_and_store(
        &self,
        taxonomy: TermTaxonomy,
        ids: &[TermId],
    ) -> Result<(), FetchError> {
        let endpoint_type = taxonomy.endpoint_type();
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
                params = response.next_page_params;
            }
        }
        Ok(())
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
                self.fetch_and_store(taxonomy, &ids_to_fetch).await?;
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
    /// Terms the site doesn't return, such as deleted ones, are listed in `missing`.
    pub async fn fetch_terms(
        &self,
        taxonomy: TermTaxonomy,
        ids: Vec<TermId>,
    ) -> Result<TermLookup, FetchError> {
        let mut seen = HashSet::new();
        let unique: Vec<TermId> = ids.iter().copied().filter(|id| seen.insert(*id)).collect();
        self.fetch_and_store(taxonomy, &unique).await?;
        Ok(self.read_terms(taxonomy, &ids)?)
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

    /// A terms endpoint that answers `include` queries from `terms`, `page_size` terms a page.
    struct FakeSite {
        terms: Vec<(TermTaxonomy, i64, &'static str)>,
        page_size: usize,
        offline: bool,
        requests: Vec<String>,
    }

    struct FakeSiteExecutor(Arc<Mutex<FakeSite>>);

    impl FakeSite {
        fn answer(&mut self, url: &str) -> Result<(Vec<u8>, u32), String> {
            self.requests.push(url.to_string());
            if self.offline {
                return Err("The Internet connection appears to be offline.".to_string());
            }
            let url = url::Url::parse(url).unwrap();
            let taxonomy = if url.path().ends_with("/categories") {
                TermTaxonomy::Category
            } else {
                assert!(url.path().ends_with("/tags"), "unexpected request: {url}");
                TermTaxonomy::Tag
            };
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
            let matching: Vec<_> = self
                .terms
                .iter()
                .filter(|(t, id, _)| *t == taxonomy && include.contains(id))
                .collect();
            let total_pages = matching.len().div_ceil(self.page_size).max(1);
            let body: Vec<serde_json::Value> = matching
                .iter()
                .skip((page - 1) * self.page_size)
                .take(self.page_size)
                .map(|(t, id, name)| {
                    let mut term = serde_json::json!({
                        "id": id,
                        "count": 1,
                        "description": "",
                        "link": format!("https://test.local/term/{id}"),
                        "name": name,
                        "slug": format!("term-{id}"),
                        "taxonomy": t.taxonomy_type().to_string(),
                        "meta": [],
                    });
                    if *t == TermTaxonomy::Category {
                        term["parent"] = serde_json::json!(0);
                    }
                    term
                })
                .collect();
            Ok((serde_json::to_vec(&body).unwrap(), total_pages as u32))
        }
    }

    #[async_trait::async_trait]
    impl RequestExecutor for FakeSiteExecutor {
        async fn execute(
            &self,
            request: Arc<WpNetworkRequest>,
        ) -> Result<WpNetworkResponse, RequestExecutionError> {
            let answer = self.0.lock().unwrap().answer(&request.url().0);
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
                terms,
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

        ctx.site.lock().unwrap().terms[0].2 = "Uno";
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
    async fn test_fetch_terms_returns_the_error_when_the_site_cannot_be_reached() {
        let ctx = Context::new(vec![(TermTaxonomy::Tag, 1, "One")], 100);
        ctx.site.lock().unwrap().offline = true;

        let result = ctx
            .service
            .fetch_terms(TermTaxonomy::Tag, vec![TermId(1)])
            .await;

        assert!(matches!(result, Err(FetchError::Api(_))), "{result:?}");
    }
}
