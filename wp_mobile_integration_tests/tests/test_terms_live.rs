//! Read-only checks of stored term names against a real site, run by hand.
//!
//! Self-hosted site:
//!   WP_MOBILE_LIVE_SITE_URL=https://example.com WP_MOBILE_LIVE_USERNAME=admin \
//!   WP_MOBILE_LIVE_APP_PASSWORD=... cargo test -p wp_mobile_integration_tests \
//!   --test test_terms_live -- --ignored --nocapture
//!
//! WordPress.com site: set WP_MOBILE_LIVE_WPCOM_SITE_ID and WP_COM_API_KEY instead.
//! WP_MOBILE_LIVE_PAGES sets how many pages of 20 posts to load (default 3).
//!
//! Nothing on the site is changed.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;
use wp_api::{
    EmptyAppNotifier, posts::PostId, prelude::*,
    request::endpoint::posts_endpoint::PostEndpointType,
    request::endpoint::terms_endpoint::TermEndpointType,
    reqwest_request_executor::ReqwestRequestExecutor, terms::TermId,
};
use wp_mobile::filters::PostListFilter;
use wp_mobile::service::WpService;
use wp_mobile::service::sites::SiteInfo;
use wp_mobile::service::terms::{TermRefreshPolicy, TermTaxonomy};
use wp_mobile_cache::WpApiCache;

/// The most tags whose stored name is compared with the site's own single-term answer.
const NAMES_TO_COMPARE: usize = 25;

struct LiveSite {
    name: String,
    service: WpService,
    api: WpApiClient,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn live_site() -> LiveSite {
    let (site_info, auth, name) = if let Some(site_id) = env("WP_MOBILE_LIVE_WPCOM_SITE_ID") {
        let token = env("WP_COM_API_KEY").expect("WP_COM_API_KEY must be set");
        (
            SiteInfo::WordPressCom {
                site_id: site_id.parse().expect("a numeric site ID"),
            },
            WpAuthenticationProvider::static_with_auth(WpAuthentication::Bearer { token }),
            format!("WordPress.com site {site_id}"),
        )
    } else {
        let url = env("WP_MOBILE_LIVE_SITE_URL").expect("WP_MOBILE_LIVE_SITE_URL must be set");
        let username = env("WP_MOBILE_LIVE_USERNAME").expect("WP_MOBILE_LIVE_USERNAME must be set");
        let password =
            env("WP_MOBILE_LIVE_APP_PASSWORD").expect("WP_MOBILE_LIVE_APP_PASSWORD must be set");
        let site_url = ParsedUrl::parse(&url).expect("a valid site URL");
        let api_root = ParsedUrl::parse(&format!("{}/wp-json", url.trim_end_matches('/')))
            .expect("a valid API root");
        (
            SiteInfo::SelfHosted {
                site_url: Arc::new(site_url),
                api_root: Arc::new(api_root),
            },
            WpAuthenticationProvider::static_with_username_and_password(username, password),
            url,
        )
    };
    let delegate = WpApiClientDelegate {
        auth_provider: Arc::new(auth),
        request_executor: Arc::new(ReqwestRequestExecutor::default()),
        middleware_pipeline: Arc::new(WpApiMiddlewarePipeline::default()),
        app_notifier: Arc::new(EmptyAppNotifier),
        language_provider: None,
    };
    let cache = Arc::new(WpApiCache::new(None).expect("an in-memory cache"));
    cache.perform_migrations().expect("migrations");
    let api = WpApiClient::new(site_info.api_url_resolver(), delegate.clone());
    let service = WpService::new(site_info, delegate, cache).expect("a WpService");
    LiveSite { name, service, api }
}

#[tokio::test]
#[ignore = "hits a real site; see the file comment for how to run it"]
async fn test_stored_term_names_match_a_live_site() {
    let site = live_site();
    let pages: usize = env("WP_MOBILE_LIVE_PAGES").map_or(3, |p| p.parse().unwrap());
    println!("Site: {}", site.name);

    let collection = site
        .service
        .posts()
        .create_post_metadata_collection_with_edit_context(
            PostEndpointType::Posts,
            PostListFilter::default(),
            20,
        );
    let started = Instant::now();
    collection.refresh().await.expect("the first refresh");
    println!("First refresh, page 1: {:?}", started.elapsed());
    for _ in 1..pages {
        if collection.has_more_pages() != Some(true) {
            break;
        }
        collection.load_next_page().await.expect("the next page");
    }

    // Every loaded post has every category and tag name stored.
    let post_ids: Vec<i64> = collection
        .load_items()
        .await
        .expect("the list items")
        .iter()
        .map(|item| item.id)
        .collect();
    let mut tag_ids = BTreeSet::new();
    let mut category_ids = BTreeSet::new();
    let mut encoded_names = BTreeSet::new();
    for post_id in &post_ids {
        let terms = site
            .service
            .posts()
            .read_post_terms_from_db(PostId(*post_id))
            .expect("a database read")
            .unwrap_or_else(|| panic!("post {post_id} should be stored"));
        assert!(
            terms.tags.missing.is_empty() && terms.categories.missing.is_empty(),
            "post {post_id} is missing names: tags {:?}, categories {:?}",
            terms.tags.missing,
            terms.categories.missing
        );
        for term in terms.tags.terms.iter().chain(&terms.categories.terms) {
            if term.name != term.display_name {
                encoded_names.insert((term.name.clone(), term.display_name.clone()));
            }
        }
        tag_ids.extend(terms.tags.terms.iter().map(|term| term.id.0));
        category_ids.extend(terms.categories.terms.iter().map(|term| term.id.0));
    }
    println!(
        "Posts loaded: {}, distinct tags: {}, distinct categories: {}",
        post_ids.len(),
        tag_ids.len(),
        category_ids.len()
    );
    println!("Names that decode differently: {}", encoded_names.len());
    for (name, display_name) in encoded_names.iter().take(5) {
        println!("  {name:?} -> {display_name:?}");
    }

    // Stored names match the site's answer for each single term.
    let terms = site.service.terms();
    for id in tag_ids.iter().take(NAMES_TO_COMPARE) {
        let from_site = site
            .api
            .terms()
            .retrieve_with_view_context(&TermEndpointType::Tags, &TermId(*id))
            .await
            .expect("a single tag")
            .data;
        let stored = terms
            .read_terms_from_db(TermTaxonomy::Tag, vec![TermId(*id)])
            .expect("a database read");
        assert_eq!(stored.terms[0].name, from_site.name, "tag {id}");
    }

    // Nothing was deleted on the site during the run, so a full refresh removes nothing.
    let started = Instant::now();
    let result = terms.refresh_stored_terms().await.expect("a full refresh");
    println!("Full term refresh: {:?}, {:?}", started.elapsed(), result);
    assert_eq!(result.removed_count, 0);
    assert_eq!(
        result.checked_count,
        (tag_ids.len() + category_ids.len()) as u64
    );

    // The cost a full refresh adds to a list refresh.
    let started = Instant::now();
    collection.refresh().await.expect("a refresh");
    let never = started.elapsed();
    terms.set_refresh_policy(TermRefreshPolicy::AlwaysUpdate);
    let started = Instant::now();
    collection.refresh().await.expect("a refresh");
    let always = started.elapsed();
    println!("List refresh with NeverUpdate: {never:?}, with AlwaysUpdate: {always:?}");
}
