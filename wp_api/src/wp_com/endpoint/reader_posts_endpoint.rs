use crate::{
    language::LanguageParam,
    request::endpoint::{ApiUrlResolver, AsNamespace, DerivedRequest},
    wp_com::{
        WpComNamespace, WpComSiteId,
        reader_posts::{
            ReaderDiscoverParams, ReaderDiscoverResponse, ReaderFirstPostsParams,
            ReaderFirstPostsResponse, ReaderFreshlyPressedParams, ReaderLikedPostsParams,
            ReaderListOwner, ReaderListPostsParams, ReaderListPostsResponse, ReaderListSlug,
            ReaderOrganizationPostsParams, ReaderPostsResponse, ReaderSearchPostsParams,
            ReaderSearchPostsResponse, ReaderStreamParams, ReaderTagPostsParams,
            ReaderTagPostsResponse, ReaderTagSlug, ReaderTagsPostsParams,
        },
        reader_saved::ReaderFeedId,
    },
};
use wp_derive_request_builder::WpDerivedRequest;

#[derive(WpDerivedRequest)]
enum ReaderPostsRequest {
    // Posts from the sites and feeds the user follows.
    #[get(url = "/read/following", params = &ReaderStreamParams, output = ReaderPostsResponse)]
    Following,
    // A WordPress.com site's posts.
    #[get(url = "/read/sites/<wp_com_site_id>/posts", params = &ReaderStreamParams, output = ReaderPostsResponse)]
    SitePosts,
    // An RSS feed's posts.
    #[get(url = "/read/feed/<reader_feed_id>/posts", params = &ReaderStreamParams, output = ReaderPostsResponse)]
    FeedPosts,
    // A tag's posts.
    #[get(url = "/read/tags/<reader_tag_slug>/posts", params = &ReaderTagPostsParams, output = ReaderTagPostsResponse)]
    TagPosts,
    // The posts the user liked, newest like first. Signed out, the API answers 403.
    #[get(url = "/read/liked", params = &ReaderLikedPostsParams, output = ReaderPostsResponse)]
    Liked,
    // Posts from Automattic's sites, for Automatticians. Signed out, the API answers with a page
    // with no posts.
    #[get(url = "/read/a8c", params = &ReaderOrganizationPostsParams, output = ReaderPostsResponse)]
    Automattic,
    // Posts from the P2s the user follows. Signed out, the API answers 403.
    #[get(url = "/read/following/p2", params = &ReaderOrganizationPostsParams, output = ReaderPostsResponse)]
    FollowingP2,
    // Freshly Pressed: the posts WordPress.com's editors picked. Answers signed out.
    #[get(url = "/freshly-pressed", params = &ReaderFreshlyPressedParams, output = ReaderPostsResponse)]
    FreshlyPressed,
    // A search of Reader posts. Answers signed out.
    #[get(url = "/read/search", params = &ReaderSearchPostsParams, output = ReaderSearchPostsResponse)]
    Search,
    // A Reader list's posts. Answers signed out for a public list, and 404 for a list that
    // doesn't exist.
    #[get(url = "/read/list/<reader_list_owner>/<reader_list_slug>/posts", params = &ReaderListPostsParams, output = ReaderListPostsResponse)]
    ListPosts,
    // Discover's stream of recommended posts, as cards. Answers signed out.
    #[get(url = "/read/streams/discover", params = &ReaderDiscoverParams, output = ReaderDiscoverResponse)]
    Discover,
    // The first posts of new sites, as cards. Answers signed out.
    #[get(url = "/read/streams/first-posts", params = &ReaderFirstPostsParams, output = ReaderFirstPostsResponse)]
    FirstPosts,
    // The posts of several tags, which is Discover's "latest" tab. Answers signed out.
    #[get(url = "/read/tags/posts", params = &ReaderTagsPostsParams, output = ReaderTagPostsResponse)]
    TagsPosts,
}

impl DerivedRequest for ReaderPostsRequest {
    fn namespace(&self) -> impl AsNamespace {
        match self {
            // The newest tag stream. `rest/v1.2` and `rest/v1.3` have older ones. The card streams
            // are only in `wpcom/v2`.
            Self::TagPosts | Self::TagsPosts | Self::Discover | Self::FirstPosts => {
                WpComNamespace::V2
            }
            // The newest list stream. It pages with a handle and returns cards, where `rest/v1.2`
            // pages by date and returns posts.
            Self::ListPosts => WpComNamespace::RestV1_3,
            // `rest/v1.2` is the newest Automattic stream with whole posts: `rest/v1.3` returns
            // only each post's IDs and date.
            _ => WpComNamespace::RestV1_2,
        }
    }

    fn language_param(&self, api_url_resolver: &dyn ApiUrlResolver) -> LanguageParam {
        match self {
            // These pick posts by the language in `_locale`, and take `user` for a language's code.
            Self::TagPosts | Self::TagsPosts | Self::Discover | Self::FirstPosts => {
                LanguageParam::Code("_locale")
            }
            _ => self.namespace().language_param(api_url_resolver),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wp_com::{
        endpoint::tests::{
            fixture_wp_com_api_url_resolver, validate_wp_com_rest_v1_2_endpoint,
            validate_wp_com_rest_v1_3_endpoint, validate_wp_com_v2_endpoint,
        },
        reader_posts::{
            ReaderDiscoverSort, ReaderSearchSort, ReaderStreamOrder, ReaderTagPostsSort,
        },
    };
    use rstest::*;
    use std::sync::Arc;

    fn all_params() -> ReaderStreamParams {
        ReaderStreamParams {
            number: Some(7),
            before: Some("2026-11-01T00:00:00Z".parse().expect("it parses")),
            after: Some("2026-10-01T00:00:00Z".parse().expect("it parses")),
            meta: Some("site,likes".to_string()),
            fields: Some("ID,site_ID,date".to_string()),
        }
    }

    const ALL_PARAMS_QUERY: &str = "number=7&before=2026-11-01T00%3A00%3A00%2B00%3A00&after=2026-10-01T00%3A00%3A00%2B00%3A00&meta=site%2Clikes&fields=ID%2Csite_ID%2Cdate";

    #[rstest]
    fn following(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.following(&ReaderStreamParams::default()),
            "/read/following?",
        );
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.following(&all_params()),
            &format!("/read/following?{ALL_PARAMS_QUERY}"),
        );
    }

    #[rstest]
    fn site_posts(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.site_posts(&WpComSiteId(3584907), &ReaderStreamParams::default()),
            "/read/sites/3584907/posts?",
        );
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.site_posts(&WpComSiteId(3584907), &all_params()),
            &format!("/read/sites/3584907/posts?{ALL_PARAMS_QUERY}"),
        );
    }

    #[rstest]
    fn feed_posts(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.feed_posts(&ReaderFeedId(8857199), &ReaderStreamParams::default()),
            "/read/feed/8857199/posts?",
        );
    }

    #[rstest]
    fn tag_posts(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_v2_endpoint(
            endpoint.tag_posts(
                &ReaderTagSlug("photography".to_string()),
                &ReaderTagPostsParams::default(),
            ),
            "/read/tags/photography/posts?",
        );
        validate_wp_com_v2_endpoint(
            endpoint.tag_posts(
                &ReaderTagSlug("photography".to_string()),
                &ReaderTagPostsParams {
                    number: Some(10),
                    page_handle: Some("abc==".to_string()),
                    page: Some(2),
                    sort: Some(ReaderTagPostsSort::Popularity),
                    before: Some("2026-11-01T00:00:00Z".parse().expect("it parses")),
                    after: Some("2026-10-01T00:00:00Z".parse().expect("it parses")),
                    locale: Some("fr".to_string()),
                },
            ),
            "/read/tags/photography/posts?number=10&page_handle=abc%3D%3D&page=2&sort=popularity&before=2026-11-01T00%3A00%3A00%2B00%3A00&after=2026-10-01T00%3A00%3A00%2B00%3A00&_locale=fr",
        );
    }

    /// A tag's slug can hold any character, such as Japanese, so it's escaped in the path.
    #[rstest]
    fn tag_posts_escapes_the_slug(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_v2_endpoint(
            endpoint.tag_posts(
                &ReaderTagSlug("写真".to_string()),
                &ReaderTagPostsParams::default(),
            ),
            "/read/tags/%E5%86%99%E7%9C%9F/posts?",
        );
    }

    #[rstest]
    fn liked(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.liked(&ReaderLikedPostsParams::default()),
            "/read/liked?",
        );
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.liked(&ReaderLikedPostsParams {
                number: Some(40),
                before: Some("2026-11-01T00:00:00Z".parse().expect("it parses")),
                after: Some("2026-10-01T00:00:00Z".parse().expect("it parses")),
                order: Some(ReaderStreamOrder::Asc),
                page: Some(2),
                meta: Some("site,likes".to_string()),
                fields: Some("ID,site_ID,date_liked".to_string()),
            }),
            "/read/liked?number=40&before=2026-11-01T00%3A00%3A00%2B00%3A00&after=2026-10-01T00%3A00%3A00%2B00%3A00&order=ASC&page=2&meta=site%2Clikes&fields=ID%2Csite_ID%2Cdate_liked",
        );
    }

    fn all_organization_params() -> ReaderOrganizationPostsParams {
        ReaderOrganizationPostsParams {
            number: Some(40),
            before: Some("2026-11-01T00:00:00Z".parse().expect("it parses")),
            after: Some("2026-10-01T00:00:00Z".parse().expect("it parses")),
            order: Some(ReaderStreamOrder::Desc),
            page: Some(2),
            meta: Some("site,likes".to_string()),
            fields: Some("ID,site_ID,date".to_string()),
        }
    }

    const ALL_ORGANIZATION_PARAMS_QUERY: &str = "number=40&before=2026-11-01T00%3A00%3A00%2B00%3A00&after=2026-10-01T00%3A00%3A00%2B00%3A00&order=DESC&page=2&meta=site%2Clikes&fields=ID%2Csite_ID%2Cdate";

    #[rstest]
    fn automattic(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.automattic(&ReaderOrganizationPostsParams::default()),
            "/read/a8c?",
        );
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.automattic(&all_organization_params()),
            &format!("/read/a8c?{ALL_ORGANIZATION_PARAMS_QUERY}"),
        );
    }

    #[rstest]
    fn following_p_2(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.following_p_2(&ReaderOrganizationPostsParams::default()),
            "/read/following/p2?",
        );
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.following_p_2(&all_organization_params()),
            &format!("/read/following/p2?{ALL_ORGANIZATION_PARAMS_QUERY}"),
        );
    }

    #[rstest]
    fn freshly_pressed(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.freshly_pressed(&ReaderFreshlyPressedParams::default()),
            "/freshly-pressed?",
        );
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.freshly_pressed(&ReaderFreshlyPressedParams {
                number: Some(40),
                before: Some("2026-11-01T00:00:00Z".parse().expect("it parses")),
                after: Some("2026-10-01T00:00:00Z".parse().expect("it parses")),
                content_width: Some(675),
                thumb_width: Some(252),
                thumb_height: Some(160),
                meta: Some("site,likes".to_string()),
                fields: Some("ID,site_ID,date,editorial".to_string()),
            }),
            "/freshly-pressed?number=40&before=2026-11-01T00%3A00%3A00%2B00%3A00&after=2026-10-01T00%3A00%3A00%2B00%3A00&content_width=675&thumb_width=252&thumb_height=160&meta=site%2Clikes&fields=ID%2Csite_ID%2Cdate%2Ceditorial",
        );
    }

    #[rstest]
    fn search(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.search(&ReaderSearchPostsParams {
                q: "street photography".to_string(),
                ..Default::default()
            }),
            "/read/search?q=street+photography",
        );
        validate_wp_com_rest_v1_2_endpoint(
            endpoint.search(&ReaderSearchPostsParams {
                q: "café & bar".to_string(),
                number: Some(20),
                page_handle: Some("offset=20&algorithm=read:search:posts/11".to_string()),
                offset: Some(20),
                sort: Some(ReaderSearchSort::Date),
                before: Some("2026-11-01T00:00:00Z".parse().expect("it parses")),
                after: Some("2026-10-01T00:00:00Z".parse().expect("it parses")),
                lang: Some("fr".to_string()),
                algorithm: Some("read:search:posts/11".to_string()),
                meta: Some("site,likes".to_string()),
                fields: Some("ID,site_ID,date".to_string()),
            }),
            "/read/search?q=caf%C3%A9+%26+bar&number=20&page_handle=offset%3D20%26algorithm%3Dread%3Asearch%3Aposts%2F11&offset=20&sort=date&before=2026-11-01T00%3A00%3A00%2B00%3A00&after=2026-10-01T00%3A00%3A00%2B00%3A00&lang=fr&algorithm=read%3Asearch%3Aposts%2F11&meta=site%2Clikes&fields=ID%2Csite_ID%2Cdate",
        );
    }

    #[rstest]
    fn list_posts(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_rest_v1_3_endpoint(
            endpoint.list_posts(
                &ReaderListOwner("automattic".to_string()),
                &ReaderListSlug("a12s".to_string()),
                &ReaderListPostsParams::default(),
            ),
            "/read/list/automattic/a12s/posts?",
        );
        validate_wp_com_rest_v1_3_endpoint(
            endpoint.list_posts(
                &ReaderListOwner("automattic".to_string()),
                &ReaderListSlug("a12s".to_string()),
                &ReaderListPostsParams {
                    number: Some(40),
                    page_handle: Some("abc==".to_string()),
                },
            ),
            "/read/list/automattic/a12s/posts?number=40&page_handle=abc%3D%3D",
        );
    }

    fn tags() -> Vec<ReaderTagSlug> {
        vec![
            ReaderTagSlug("photography".to_string()),
            ReaderTagSlug("travel".to_string()),
        ]
    }

    #[rstest]
    fn discover(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_v2_endpoint(
            endpoint.discover(&ReaderDiscoverParams::default()),
            "/read/streams/discover?",
        );
        validate_wp_com_v2_endpoint(
            endpoint.discover(&ReaderDiscoverParams {
                count: Some(8),
                page_handle: Some("abc==".to_string()),
                tags: tags(),
                sort: Some(ReaderDiscoverSort::Latest),
                age_based_decay: Some(0.5),
                locale: Some("fr".to_string()),
            }),
            "/read/streams/discover?count=8&page_handle=abc%3D%3D&tags=photography%2Ctravel&sort=latest&age_based_decay=0.5&_locale=fr",
        );
    }

    #[rstest]
    fn first_posts(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_v2_endpoint(
            endpoint.first_posts(&ReaderFirstPostsParams::default()),
            "/read/streams/first-posts?",
        );
        validate_wp_com_v2_endpoint(
            endpoint.first_posts(&ReaderFirstPostsParams {
                count: Some(8),
                page_handle: Some("abc==".to_string()),
                locale: Some("fr".to_string()),
            }),
            "/read/streams/first-posts?count=8&page_handle=abc%3D%3D&_locale=fr",
        );
    }

    #[rstest]
    fn tags_posts(endpoint: ReaderPostsRequestEndpoint) {
        validate_wp_com_v2_endpoint(
            endpoint.tags_posts(&ReaderTagsPostsParams {
                tags: tags(),
                ..Default::default()
            }),
            "/read/tags/posts?tags=photography%2Ctravel",
        );
        validate_wp_com_v2_endpoint(
            endpoint.tags_posts(&ReaderTagsPostsParams {
                tags: tags(),
                number: Some(10),
                page_handle: Some("abc==".to_string()),
                page: Some(2),
                sort: Some(ReaderTagPostsSort::Popularity),
                before: Some("2026-11-01T00:00:00Z".parse().expect("it parses")),
                after: Some("2026-10-01T00:00:00Z".parse().expect("it parses")),
                locale: Some("fr".to_string()),
            }),
            "/read/tags/posts?tags=photography%2Ctravel&number=10&page_handle=abc%3D%3D&page=2&sort=popularity&before=2026-11-01T00%3A00%3A00%2B00%3A00&after=2026-10-01T00%3A00%3A00%2B00%3A00&_locale=fr",
        );
    }

    #[fixture]
    fn endpoint(
        fixture_wp_com_api_url_resolver: Arc<dyn ApiUrlResolver>,
    ) -> ReaderPostsRequestEndpoint {
        ReaderPostsRequestEndpoint::new(fixture_wp_com_api_url_resolver)
    }
}
