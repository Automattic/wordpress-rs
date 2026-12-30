use super::endpoint::{
    domains_endpoint::{DomainsRequestBuilder, DomainsRequestExecutor},
    followers_endpoint::{FollowersRequestBuilder, FollowersRequestExecutor},
    jetpack_connection_endpoint::{
        JetpackConnectionRequestBuilder, JetpackConnectionRequestExecutor,
    },
    me_connections_endpoint::{MeConnectionsRequestBuilder, MeConnectionsRequestExecutor},
    me_endpoint::{MeRequestBuilder, MeRequestExecutor},
    notifications_endpoint::{NotificationsRequestBuilder, NotificationsRequestExecutor},
    oauth2::{Oauth2RequestBuilder, Oauth2RequestExecutor},
    products_endpoint::{ProductsRequestBuilder, ProductsRequestExecutor},
    publicize_endpoint::{PublicizeRequestBuilder, PublicizeRequestExecutor},
    purchases_endpoint::{PurchasesRequestBuilder, PurchasesRequestExecutor},
    reader_blocks_endpoint::{ReaderBlocksRequestBuilder, ReaderBlocksRequestExecutor},
    reader_comments_endpoint::{ReaderCommentsRequestBuilder, ReaderCommentsRequestExecutor},
    reader_likes_endpoint::{ReaderLikesRequestBuilder, ReaderLikesRequestExecutor},
    reader_post_endpoint::{ReaderPostRequestBuilder, ReaderPostRequestExecutor},
    reader_posts_endpoint::{ReaderPostsRequestBuilder, ReaderPostsRequestExecutor},
    reader_saved_endpoint::{ReaderSavedRequestBuilder, ReaderSavedRequestExecutor},
    reader_seen_endpoint::{ReaderSeenRequestBuilder, ReaderSeenRequestExecutor},
    reader_sites_endpoint::{ReaderSitesRequestBuilder, ReaderSitesRequestExecutor},
    reader_subscriptions_endpoint::{
        ReaderSubscriptionsRequestBuilder, ReaderSubscriptionsRequestExecutor,
    },
    reader_tags_endpoint::{ReaderTagsRequestBuilder, ReaderTagsRequestExecutor},
    reader_users_endpoint::{ReaderUsersRequestBuilder, ReaderUsersRequestExecutor},
    shopping_cart_endpoint::{ShoppingCartRequestBuilder, ShoppingCartRequestExecutor},
    site_plans_endpoint::{SitePlansRequestBuilder, SitePlansRequestExecutor},
    stats_archives_endpoint::{StatsArchivesRequestBuilder, StatsArchivesRequestExecutor},
    stats_city_views_endpoint::{StatsCityViewsRequestBuilder, StatsCityViewsRequestExecutor},
    stats_clicks_endpoint::{StatsClicksRequestBuilder, StatsClicksRequestExecutor},
    stats_country_views_endpoint::{
        StatsCountryViewsRequestBuilder, StatsCountryViewsRequestExecutor,
    },
    stats_devices_browser_endpoint::{
        StatsDevicesBrowserRequestBuilder, StatsDevicesBrowserRequestExecutor,
    },
    stats_devices_platform_endpoint::{
        StatsDevicesPlatformRequestBuilder, StatsDevicesPlatformRequestExecutor,
    },
    stats_devices_screensize_endpoint::{
        StatsDevicesScreensizeRequestBuilder, StatsDevicesScreensizeRequestExecutor,
    },
    stats_email_opens_endpoint::{StatsEmailOpensRequestBuilder, StatsEmailOpensRequestExecutor},
    stats_emails_summary_endpoint::{
        StatsEmailsSummaryRequestBuilder, StatsEmailsSummaryRequestExecutor,
    },
    stats_file_downloads_endpoint::{
        StatsFileDownloadsRequestBuilder, StatsFileDownloadsRequestExecutor,
    },
    stats_insights_endpoint::{StatsInsightsRequestBuilder, StatsInsightsRequestExecutor},
    stats_post_endpoint::{StatsPostRequestBuilder, StatsPostRequestExecutor},
    stats_referrers_endpoint::{StatsReferrersRequestBuilder, StatsReferrersRequestExecutor},
    stats_region_views_endpoint::{
        StatsRegionViewsRequestBuilder, StatsRegionViewsRequestExecutor,
    },
    stats_search_terms_endpoint::{
        StatsSearchTermsRequestBuilder, StatsSearchTermsRequestExecutor,
    },
    stats_subscribers_endpoint::{StatsSubscribersRequestBuilder, StatsSubscribersRequestExecutor},
    stats_summary_endpoint::{StatsSummaryRequestBuilder, StatsSummaryRequestExecutor},
    stats_tags_endpoint::{StatsTagsRequestBuilder, StatsTagsRequestExecutor},
    stats_top_authors_endpoint::{StatsTopAuthorsRequestBuilder, StatsTopAuthorsRequestExecutor},
    stats_top_posts_endpoint::{StatsTopPostsRequestBuilder, StatsTopPostsRequestExecutor},
    stats_utm_endpoint::{StatsUtmRequestBuilder, StatsUtmRequestExecutor},
    stats_video_plays_endpoint::{StatsVideoPlaysRequestBuilder, StatsVideoPlaysRequestExecutor},
    stats_visits_endpoint::{StatsVisitsRequestBuilder, StatsVisitsRequestExecutor},
    subscribers_endpoint::{SubscribersRequestBuilder, SubscribersRequestExecutor},
    support_bots_endpoint::{SupportBotsRequestBuilder, SupportBotsRequestExecutor},
    support_eligibility_endpoint::{
        SupportEligibilityRequestBuilder, SupportEligibilityRequestExecutor,
    },
    support_tickets_endpoint::{SupportTicketsRequestBuilder, SupportTicketsRequestExecutor},
    unified_conversations_endpoint::{
        UnifiedConversationsRequestBuilder, UnifiedConversationsRequestExecutor,
    },
    video_press_endpoint::{VideoPressRequestBuilder, VideoPressRequestExecutor},
};
use crate::{
    api_client::WpApiClientDelegate,
    api_client_generate_api_client, api_client_generate_endpoint_impl,
    api_client_generate_request_builder,
    auth::WpAuthenticationProvider,
    language::WpLanguageProvider,
    request::endpoint::ApiUrlResolver,
    wp_com::endpoint::{
        WpComApiClientInternalUrlResolver,
        languages_endpoint::{LanguagesRequestBuilder, LanguagesRequestExecutor},
        segments_endpoint::{SegmentsRequestBuilder, SegmentsRequestExecutor},
        sites_endpoint::{SitesRequestBuilder, SitesRequestExecutor},
    },
};
use std::sync::Arc;

pub struct WpComApiRequestBuilder {
    domains: Arc<DomainsRequestBuilder>,
    followers: Arc<FollowersRequestBuilder>,
    jetpack_connection: Arc<JetpackConnectionRequestBuilder>,
    languages: Arc<LanguagesRequestBuilder>,
    me: Arc<MeRequestBuilder>,
    me_connections: Arc<MeConnectionsRequestBuilder>,
    notifications: Arc<NotificationsRequestBuilder>,
    oauth2: Arc<Oauth2RequestBuilder>,
    products: Arc<ProductsRequestBuilder>,
    publicize: Arc<PublicizeRequestBuilder>,
    purchases: Arc<PurchasesRequestBuilder>,
    reader_blocks: Arc<ReaderBlocksRequestBuilder>,
    reader_comments: Arc<ReaderCommentsRequestBuilder>,
    reader_likes: Arc<ReaderLikesRequestBuilder>,
    reader_post: Arc<ReaderPostRequestBuilder>,
    reader_posts: Arc<ReaderPostsRequestBuilder>,
    reader_saved: Arc<ReaderSavedRequestBuilder>,
    reader_seen: Arc<ReaderSeenRequestBuilder>,
    reader_sites: Arc<ReaderSitesRequestBuilder>,
    reader_subscriptions: Arc<ReaderSubscriptionsRequestBuilder>,
    reader_tags: Arc<ReaderTagsRequestBuilder>,
    reader_users: Arc<ReaderUsersRequestBuilder>,
    shopping_cart: Arc<ShoppingCartRequestBuilder>,
    site_plans: Arc<SitePlansRequestBuilder>,
    sites: Arc<SitesRequestBuilder>,
    stats_archives: Arc<StatsArchivesRequestBuilder>,
    stats_city_views: Arc<StatsCityViewsRequestBuilder>,
    stats_clicks: Arc<StatsClicksRequestBuilder>,
    stats_file_downloads: Arc<StatsFileDownloadsRequestBuilder>,
    stats_insights: Arc<StatsInsightsRequestBuilder>,
    stats_country_views: Arc<StatsCountryViewsRequestBuilder>,
    stats_devices_browser: Arc<StatsDevicesBrowserRequestBuilder>,
    stats_email_opens: Arc<StatsEmailOpensRequestBuilder>,
    stats_emails_summary: Arc<StatsEmailsSummaryRequestBuilder>,
    stats_devices_platform: Arc<StatsDevicesPlatformRequestBuilder>,
    stats_devices_screensize: Arc<StatsDevicesScreensizeRequestBuilder>,
    stats_post: Arc<StatsPostRequestBuilder>,
    stats_referrers: Arc<StatsReferrersRequestBuilder>,
    stats_subscribers: Arc<StatsSubscribersRequestBuilder>,
    stats_region_views: Arc<StatsRegionViewsRequestBuilder>,
    stats_search_terms: Arc<StatsSearchTermsRequestBuilder>,
    stats_summary: Arc<StatsSummaryRequestBuilder>,
    stats_tags: Arc<StatsTagsRequestBuilder>,
    stats_top_authors: Arc<StatsTopAuthorsRequestBuilder>,
    stats_top_posts: Arc<StatsTopPostsRequestBuilder>,
    stats_utm: Arc<StatsUtmRequestBuilder>,
    stats_video_plays: Arc<StatsVideoPlaysRequestBuilder>,
    stats_visits: Arc<StatsVisitsRequestBuilder>,
    segments: Arc<SegmentsRequestBuilder>,
    subscribers: Arc<SubscribersRequestBuilder>,
    support_bots: Arc<SupportBotsRequestBuilder>,
    support_eligibility: Arc<SupportEligibilityRequestBuilder>,
    support_tickets: Arc<SupportTicketsRequestBuilder>,
    unified_conversations: Arc<UnifiedConversationsRequestBuilder>,
    video_press: Arc<VideoPressRequestBuilder>,
}

impl WpComApiRequestBuilder {
    pub fn new(
        auth_provider: Arc<WpAuthenticationProvider>,
        language_provider: Arc<dyn WpLanguageProvider>,
    ) -> Self {
        let language_provider = Some(language_provider);
        let api_url_resolver: Arc<dyn ApiUrlResolver> =
            Arc::new(WpComApiClientInternalUrlResolver::default());
        api_client_generate_request_builder!(
            api_url_resolver,
            auth_provider,
            language_provider;
            domains,
            followers,
            jetpack_connection,
            languages,
            me,
            me_connections,
            notifications,
            oauth2,
            products,
            publicize,
            purchases,
            reader_blocks,
            reader_comments,
            reader_likes,
            reader_post,
            reader_posts,
            reader_saved,
            reader_seen,
            reader_sites,
            reader_subscriptions,
            reader_tags,
            reader_users,
            shopping_cart,
            site_plans,
            sites,
            stats_archives,
            stats_city_views,
            stats_clicks,
            stats_file_downloads,
            stats_insights,
            stats_country_views,
            stats_devices_browser,
            stats_email_opens,
            stats_emails_summary,
            stats_devices_platform,
            stats_devices_screensize,
            stats_post,
            stats_referrers,
            stats_subscribers,
            stats_region_views,
            stats_search_terms,
            stats_summary,
            stats_tags,
            stats_top_authors,
            stats_top_posts,
            stats_utm,
            stats_video_plays,
            stats_visits,
            segments,
            subscribers,
            support_bots,
            support_eligibility,
            support_tickets,
            unified_conversations,
            video_press
        )
    }
}

#[derive(uniffi::Object)]
struct UniffiWpComApiClient {
    inner: WpComApiClient,
}

#[uniffi::export]
impl UniffiWpComApiClient {
    #[uniffi::constructor]
    fn new(delegate: WpApiClientDelegate) -> Self {
        Self {
            inner: WpComApiClient::new(delegate),
        }
    }
}

pub struct WpComApiClient {
    domains: Arc<DomainsRequestExecutor>,
    followers: Arc<FollowersRequestExecutor>,
    jetpack_connection: Arc<JetpackConnectionRequestExecutor>,
    languages: Arc<LanguagesRequestExecutor>,
    me: Arc<MeRequestExecutor>,
    me_connections: Arc<MeConnectionsRequestExecutor>,
    notifications: Arc<NotificationsRequestExecutor>,
    oauth2: Arc<Oauth2RequestExecutor>,
    products: Arc<ProductsRequestExecutor>,
    publicize: Arc<PublicizeRequestExecutor>,
    purchases: Arc<PurchasesRequestExecutor>,
    reader_blocks: Arc<ReaderBlocksRequestExecutor>,
    reader_comments: Arc<ReaderCommentsRequestExecutor>,
    reader_likes: Arc<ReaderLikesRequestExecutor>,
    reader_post: Arc<ReaderPostRequestExecutor>,
    reader_posts: Arc<ReaderPostsRequestExecutor>,
    reader_saved: Arc<ReaderSavedRequestExecutor>,
    reader_seen: Arc<ReaderSeenRequestExecutor>,
    reader_sites: Arc<ReaderSitesRequestExecutor>,
    reader_subscriptions: Arc<ReaderSubscriptionsRequestExecutor>,
    reader_tags: Arc<ReaderTagsRequestExecutor>,
    reader_users: Arc<ReaderUsersRequestExecutor>,
    shopping_cart: Arc<ShoppingCartRequestExecutor>,
    site_plans: Arc<SitePlansRequestExecutor>,
    sites: Arc<SitesRequestExecutor>,
    stats_archives: Arc<StatsArchivesRequestExecutor>,
    stats_city_views: Arc<StatsCityViewsRequestExecutor>,
    stats_clicks: Arc<StatsClicksRequestExecutor>,
    stats_file_downloads: Arc<StatsFileDownloadsRequestExecutor>,
    stats_insights: Arc<StatsInsightsRequestExecutor>,
    stats_country_views: Arc<StatsCountryViewsRequestExecutor>,
    stats_devices_browser: Arc<StatsDevicesBrowserRequestExecutor>,
    stats_email_opens: Arc<StatsEmailOpensRequestExecutor>,
    stats_emails_summary: Arc<StatsEmailsSummaryRequestExecutor>,
    stats_devices_platform: Arc<StatsDevicesPlatformRequestExecutor>,
    stats_devices_screensize: Arc<StatsDevicesScreensizeRequestExecutor>,
    stats_post: Arc<StatsPostRequestExecutor>,
    stats_referrers: Arc<StatsReferrersRequestExecutor>,
    stats_subscribers: Arc<StatsSubscribersRequestExecutor>,
    stats_region_views: Arc<StatsRegionViewsRequestExecutor>,
    stats_search_terms: Arc<StatsSearchTermsRequestExecutor>,
    stats_summary: Arc<StatsSummaryRequestExecutor>,
    stats_tags: Arc<StatsTagsRequestExecutor>,
    stats_top_authors: Arc<StatsTopAuthorsRequestExecutor>,
    stats_top_posts: Arc<StatsTopPostsRequestExecutor>,
    stats_utm: Arc<StatsUtmRequestExecutor>,
    stats_video_plays: Arc<StatsVideoPlaysRequestExecutor>,
    stats_visits: Arc<StatsVisitsRequestExecutor>,
    segments: Arc<SegmentsRequestExecutor>,
    subscribers: Arc<SubscribersRequestExecutor>,
    support_bots: Arc<SupportBotsRequestExecutor>,
    support_eligibility: Arc<SupportEligibilityRequestExecutor>,
    support_tickets: Arc<SupportTicketsRequestExecutor>,
    unified_conversations: Arc<UnifiedConversationsRequestExecutor>,
    video_press: Arc<VideoPressRequestExecutor>,
}

impl WpComApiClient {
    pub fn new(delegate: WpApiClientDelegate) -> Self {
        let api_url_resolver: Arc<dyn ApiUrlResolver> =
            Arc::new(WpComApiClientInternalUrlResolver::default());

        api_client_generate_api_client!(
            api_url_resolver,
            delegate;
            domains,
            followers,
            jetpack_connection,
            languages,
            me,
            me_connections,
            notifications,
            oauth2,
            products,
            publicize,
            purchases,
            reader_blocks,
            reader_comments,
            reader_likes,
            reader_post,
            reader_posts,
            reader_saved,
            reader_seen,
            reader_sites,
            reader_subscriptions,
            reader_tags,
            reader_users,
            shopping_cart,
            site_plans,
            sites,
            stats_archives,
            stats_city_views,
            stats_clicks,
            stats_file_downloads,
            stats_insights,
            stats_country_views,
            stats_devices_browser,
            stats_email_opens,
            stats_emails_summary,
            stats_devices_platform,
            stats_devices_screensize,
            stats_post,
            stats_referrers,
            stats_subscribers,
            stats_region_views,
            stats_search_terms,
            stats_summary,
            stats_tags,
            stats_top_authors,
            stats_top_posts,
            stats_utm,
            stats_video_plays,
            stats_visits,
            segments,
            subscribers,
            support_bots,
            support_eligibility,
            support_tickets,
            unified_conversations,
            video_press
        )
    }
}
api_client_generate_endpoint_impl!(WpComApi, domains);
api_client_generate_endpoint_impl!(WpComApi, followers);
api_client_generate_endpoint_impl!(WpComApi, jetpack_connection);
api_client_generate_endpoint_impl!(WpComApi, languages);
api_client_generate_endpoint_impl!(WpComApi, me);
api_client_generate_endpoint_impl!(WpComApi, me_connections);
api_client_generate_endpoint_impl!(WpComApi, notifications);
api_client_generate_endpoint_impl!(WpComApi, oauth2);
api_client_generate_endpoint_impl!(WpComApi, products);
api_client_generate_endpoint_impl!(WpComApi, publicize);
api_client_generate_endpoint_impl!(WpComApi, purchases);
api_client_generate_endpoint_impl!(WpComApi, reader_blocks);
api_client_generate_endpoint_impl!(WpComApi, reader_comments);
api_client_generate_endpoint_impl!(WpComApi, reader_likes);
api_client_generate_endpoint_impl!(WpComApi, reader_post);
api_client_generate_endpoint_impl!(WpComApi, reader_posts);
api_client_generate_endpoint_impl!(WpComApi, reader_saved);
api_client_generate_endpoint_impl!(WpComApi, reader_seen);
api_client_generate_endpoint_impl!(WpComApi, reader_sites);
api_client_generate_endpoint_impl!(WpComApi, reader_subscriptions);
api_client_generate_endpoint_impl!(WpComApi, reader_tags);
api_client_generate_endpoint_impl!(WpComApi, reader_users);
api_client_generate_endpoint_impl!(WpComApi, shopping_cart);
api_client_generate_endpoint_impl!(WpComApi, site_plans);
api_client_generate_endpoint_impl!(WpComApi, sites);
api_client_generate_endpoint_impl!(WpComApi, stats_archives);
api_client_generate_endpoint_impl!(WpComApi, stats_city_views);
api_client_generate_endpoint_impl!(WpComApi, stats_clicks);
api_client_generate_endpoint_impl!(WpComApi, stats_file_downloads);
api_client_generate_endpoint_impl!(WpComApi, stats_insights);
api_client_generate_endpoint_impl!(WpComApi, stats_country_views);
api_client_generate_endpoint_impl!(WpComApi, stats_devices_browser);
api_client_generate_endpoint_impl!(WpComApi, stats_email_opens);
api_client_generate_endpoint_impl!(WpComApi, stats_emails_summary);
api_client_generate_endpoint_impl!(WpComApi, stats_devices_platform);
api_client_generate_endpoint_impl!(WpComApi, stats_devices_screensize);
api_client_generate_endpoint_impl!(WpComApi, stats_post);
api_client_generate_endpoint_impl!(WpComApi, stats_referrers);
api_client_generate_endpoint_impl!(WpComApi, stats_subscribers);
api_client_generate_endpoint_impl!(WpComApi, stats_region_views);
api_client_generate_endpoint_impl!(WpComApi, stats_search_terms);
api_client_generate_endpoint_impl!(WpComApi, stats_summary);
api_client_generate_endpoint_impl!(WpComApi, stats_tags);
api_client_generate_endpoint_impl!(WpComApi, stats_top_authors);
api_client_generate_endpoint_impl!(WpComApi, stats_top_posts);
api_client_generate_endpoint_impl!(WpComApi, stats_utm);
api_client_generate_endpoint_impl!(WpComApi, stats_video_plays);
api_client_generate_endpoint_impl!(WpComApi, stats_visits);
api_client_generate_endpoint_impl!(WpComApi, segments);
api_client_generate_endpoint_impl!(WpComApi, subscribers);
api_client_generate_endpoint_impl!(WpComApi, support_bots);
api_client_generate_endpoint_impl!(WpComApi, support_eligibility);
api_client_generate_endpoint_impl!(WpComApi, support_tickets);
api_client_generate_endpoint_impl!(WpComApi, unified_conversations);
api_client_generate_endpoint_impl!(WpComApi, video_press);
