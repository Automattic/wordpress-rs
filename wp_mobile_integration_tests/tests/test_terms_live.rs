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

/// How many plain tag names are compared with the site's own single-term answer. Every name
/// that decodes differently is compared too.
const PLAIN_NAMES_TO_COMPARE: usize = 25;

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
    // Large WordPress.com sites sometimes take longer than the test client's 10-second timeout
    // to list posts, so each page is retried the way a user would, waiting longer each time.
    let started = Instant::now();
    let mut attempt = 1;
    while let Err(e) = collection.refresh().await {
        assert!(
            attempt < 4,
            "the first refresh failed {attempt} times: {e:?}"
        );
        println!("Retrying the first refresh after: {e}");
        tokio::time::sleep(std::time::Duration::from_secs(10 * attempt)).await;
        attempt += 1;
    }
    println!("First refresh, page 1: {:?}", started.elapsed());
    for _ in 1..pages {
        if collection.has_more_pages() != Some(true) {
            break;
        }
        let mut attempt = 1;
        while let Err(e) = collection.load_next_page().await {
            assert!(attempt < 4, "the next page failed {attempt} times: {e:?}");
            println!("Retrying a page after: {e}");
            tokio::time::sleep(std::time::Duration::from_secs(10 * attempt)).await;
            attempt += 1;
        }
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
        let tagged = terms.tags.terms.iter().map(|t| (TermTaxonomy::Tag, t));
        let categorized = terms
            .categories
            .terms
            .iter()
            .map(|t| (TermTaxonomy::Category, t));
        for (taxonomy, term) in tagged.chain(categorized) {
            if term.name != term.display_name {
                encoded_names.insert((
                    taxonomy == TermTaxonomy::Tag,
                    term.id.0,
                    term.name.clone(),
                    term.display_name.clone(),
                ));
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
    for (_, _, name, display_name) in encoded_names.iter().take(5) {
        println!("  {name:?} -> {display_name:?}");
    }

    // Stored names match the site's answer for each single term.
    let terms = site.service.terms();
    let plain_tags = tag_ids
        .iter()
        .take(PLAIN_NAMES_TO_COMPARE)
        .map(|id| (true, *id));
    let encoded = encoded_names
        .iter()
        .map(|(is_tag, id, _, _)| (*is_tag, *id));
    let to_compare: BTreeSet<(bool, i64)> = plain_tags.chain(encoded).collect();
    for (is_tag, id) in &to_compare {
        let (endpoint, taxonomy) = if *is_tag {
            (TermEndpointType::Tags, TermTaxonomy::Tag)
        } else {
            (TermEndpointType::Categories, TermTaxonomy::Category)
        };
        let from_site = site
            .api
            .terms()
            .retrieve_with_view_context(&endpoint, &TermId(*id))
            .await
            .expect("a single term")
            .data;
        let stored = terms
            .read_terms_from_db(taxonomy, vec![TermId(*id)])
            .expect("a database read");
        assert_eq!(stored.terms[0].name, from_site.name, "{taxonomy:?} {id}");
        assert_eq!(
            stored.terms[0].display_name,
            wp_api::html_entities::decode_html_entities(from_site.name.clone()),
            "{taxonomy:?} {id}"
        );
    }
    println!("Names compared with the site: {}", to_compare.len());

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
