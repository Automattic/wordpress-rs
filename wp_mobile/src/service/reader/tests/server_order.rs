//! The streams kept in the order the server sends their posts.

use super::*;
use async_trait::async_trait;
use wp_api::prelude::*;
use wp_api::request::{RequestContext, WpMultipartFormRequest};
use wp_api::wp_com::reader_posts::{
    ReaderListOwner, ReaderListSlug, ReaderSearchSort, ReaderTagSlug,
};

fn slug(slug: &str) -> ReaderTagSlug {
    ReaderTagSlug(slug.to_string())
}

fn tag() -> ReaderStream {
    ReaderStream::Tag { slug: slug("art") }
}

fn search() -> ReaderStream {
    ReaderStream::Search {
        query: "cats".to_string(),
        sort: ReaderSearchSort::Date,
    }
}

fn discover() -> ReaderStream {
    ReaderStream::Discover { tags: Vec::new() }
}

/// A stream for a signed-out reader, whose clock says 12:00 on the day of [`date`].
fn stream_of(stream: ReaderStream) -> (Arc<ReaderStreamCollection>, Arc<ScriptedExecutor>) {
    let executor = Arc::new(ScriptedExecutor::default());
    let noon: WpGmtDateTime = date(12).parse().expect("the date is valid");
    let service = ReaderService::with_clock(
        delegate(executor.clone()),
        cache(),
        ReaderOwner::SignedOut,
        WPComLanguage::English,
        Arc::new(move || noon.0.into()),
    )
    .expect("the service is created");
    (service.stream(stream), executor)
}

/// A page of a tag's posts, all dated 10:00.
fn tag_page(posts: &[u64]) -> Step {
    page(&posts.iter().map(|id| (*id, 10)).collect::<Vec<_>>())
}

fn search_page(posts: &[u64], next: Option<&str>) -> Step {
    let posts: Vec<_> = posts.iter().map(|id| post_json(*id, 10)).collect();
    Step::Respond(200, json!({ "posts": posts, "next_page": next }))
}

fn card_page(cards: Value, next: Option<&str>) -> Step {
    Step::Respond(200, json!({ "cards": cards, "next_page_handle": next }))
}

fn post_card(id: u64) -> Value {
    json!({ "type": "post", "data": post_json(id, 10) })
}

fn site_json(id: u64) -> Value {
    json!({
        "ID": id,
        "name": format!("Site {id}"),
        "URL": "https://example.com",
        "is_private": false,
        "jetpack": false,
        "prefer_feed": false,
        "subscribers_count": 12,
    })
}

/// The values each request had for a query parameter, or `-` without it.
fn sent_values(executor: &ScriptedExecutor, name: &str) -> Vec<String> {
    executor
        .sent()
        .iter()
        .map(|sent| {
            url::Url::parse(&sent.url)
                .expect("the URL is valid")
                .query_pairs()
                .find(|(key, _)| key == name)
                .map_or("-".to_string(), |(_, value)| value.to_string())
        })
        .collect()
}

#[rstest]
#[case(
    tag(),
    "tag:pt:art",
    "/wpcom/v2/read/tags/art/posts?sort=date&_locale=pt"
)]
#[case(
    ReaderStream::Tags { slugs: vec![slug("b"), slug("a"), slug("b")] },
    "tags:pt:a,b",
    "/wpcom/v2/read/tags/posts?tags=b%2Ca%2Cb&sort=date&_locale=pt"
)]
#[case(
    ReaderStream::Search { query: "cats & dogs".to_string(), sort: ReaderSearchSort::Relevance },
    "search:relevance:pt:cats & dogs",
    "/rest/v1.2/read/search?q=cats+%26+dogs&number=20&sort=relevance&lang=pt&meta=site%2Cfeed"
)]
#[case(
    ReaderStream::ReaderList {
        owner: ReaderListOwner("owner".to_string()),
        slug: ReaderListSlug("list".to_string()),
    },
    "list:owner/list",
    "/rest/v1.3/read/list/owner/list/posts?"
)]
#[case(
    ReaderStream::Discover { tags: vec![slug("b"), slug("a")] },
    "discover:pt:a,b",
    "/wpcom/v2/read/streams/discover?tags=b%2Ca&_locale=pt"
)]
#[case(
    ReaderStream::FirstPosts,
    "first-posts:pt",
    "/wpcom/v2/read/streams/first-posts?_locale=pt"
)]
#[case(
    ReaderStream::Related { site_id: WpComSiteId(1), post_id: PostId(2) },
    "related:1:2",
    "/rest/v1.2/read/site/1/post/2/related?size_global=2&size_local=2&meta=site%2Cfeed"
)]
#[tokio::test]
async fn each_stream_has_its_own_key_and_request(
    #[case] stream: ReaderStream,
    #[case] key: &str,
    #[case] request: &str,
) {
    let language = WPComLanguage::PortugueseBrazil;
    // The cache finds a stream's posts by its key, so a key can't change.
    assert_eq!(stream.key(language), key);

    let executor = Arc::new(ScriptedExecutor::default());
    let owner = ReaderOwner::SignedOut;
    let service = ReaderService::new(delegate(executor.clone()), cache(), owner, language)
        .expect("the service is created");
    let is_cards = matches!(stream, ReaderStream::Discover { .. })
        || matches!(
            stream,
            ReaderStream::FirstPosts | ReaderStream::ReaderList { .. }
        );
    executor.push(if is_cards {
        card_page(json!([post_card(1)]), None)
    } else {
        tag_page(&[1])
    });
    let stream = service.stream(stream);
    stream.refresh().await.unwrap();

    assert_eq!(
        executor.sent()[0].url,
        format!("https://public-api.wordpress.com{request}")
    );
    assert_eq!(shown(&stream).await, ["1"]);
}

/// The requests that pick posts by language find none for a code that isn't in lower case.
#[test]
fn every_language_is_sent_in_lower_case() {
    for language in WPComLanguage::all() {
        let sent = stream::posts_language(language);
        assert!(!sent.is_empty(), "{language:?}");
        assert!(sent.chars().all(|c| c.is_ascii_lowercase()), "{sent}");
    }
}

#[tokio::test]
async fn a_refresh_replaces_the_stream_and_load_more_adds_to_its_end() {
    let (stream, executor) = stream_of(tag());
    executor.push(tag_page(&[5, 4]));
    let result = stream.refresh().await.unwrap();
    assert_eq!(result.new_post_count, 2);
    assert!(result.has_more);

    // Post 4 is on both pages.
    executor.push(tag_page(&[4, 3]));
    let result = stream.load_more().await.unwrap();
    assert_eq!((result.post_count, result.new_post_count), (2, 1));
    assert_eq!(shown(&stream).await, ["5", "4", "3"]);
    let items = stream.load_items().await.unwrap();
    assert!(items.iter().all(|item| item.sort_date.is_none()));

    executor.push(tag_page(&[6, 5]));
    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["6", "5"]);
}

#[tokio::test]
async fn a_tags_later_pages_are_asked_for_by_number_with_one_date() {
    let (stream, executor) = stream_of(tag());
    executor.push(tag_page(&[5, 4]));
    stream.refresh().await.unwrap();
    for post in [3, 2] {
        executor.push(tag_page(&[post]));
        stream.load_more().await.unwrap();
    }
    // The clock says 12:00.
    let noon = "2026-11-18T12:01:00+00:00";
    assert_eq!(sent_values(&executor, "page"), ["-", "2", "3"]);
    assert_eq!(sent_values(&executor, "before"), ["-", noon, noon]);

    // If the clock is behind, the newest post says a later time.
    executor.push(page(&[(7, 9), (8, 15)]));
    stream.refresh().await.unwrap();
    executor.push(tag_page(&[6]));
    stream.load_more().await.unwrap();
    assert_eq!(
        sent_values(&executor, "before")[3..],
        ["-", "2026-11-18T15:01:00+00:00"]
    );
}

#[tokio::test]
async fn an_empty_page_ends_a_tags_posts() {
    let (stream, executor) = stream_of(tag());
    executor.push(tag_page(&[5]));
    stream.refresh().await.unwrap();
    // A page with only a post that can't be read isn't empty.
    executor.push(page_of(vec![unreadable_json(4)]));
    executor.push(tag_page(&[3]));
    assert!(stream.load_more().await.unwrap().has_more);

    executor.push(tag_page(&[]));
    assert!(!stream.load_more().await.unwrap().has_more);
    assert_eq!(shown(&stream).await, ["5", "3"]);
    assert_eq!(sent_values(&executor, "page"), ["-", "2", "3", "4"]);

    // At the end, nothing more is sent.
    stream.load_more().await.unwrap();
    assert_eq!(executor.sent().len(), 4);
}

#[tokio::test]
async fn a_call_goes_on_until_a_page_has_something_new() {
    let (stream, executor) = stream_of(search());
    // Neither an empty page nor one with only posts the stream has is the end.
    executor.push(search_page(&[], Some("a")));
    executor.push(search_page(&[1, 2], Some("b")));
    stream.refresh().await.unwrap();
    executor.push(search_page(&[2], Some("c")));
    executor.push(search_page(&[3], None));
    let result = stream.load_more().await.unwrap();

    assert_eq!(result.new_post_count, 1);
    assert!(!result.has_more);
    assert_eq!(shown(&stream).await, ["1", "2", "3"]);
    assert_eq!(sent_values(&executor, "page_handle"), ["-", "a", "b", "c"]);
}

#[tokio::test]
async fn a_call_stops_after_eight_pages_and_the_next_goes_on_from_there() {
    let (stream, executor) = stream_of(search());
    executor.push(search_page(&[1], Some("0")));
    stream.refresh().await.unwrap();
    for page in 1..=8 {
        executor.push(search_page(&[], Some(&page.to_string())));
    }
    let result = stream.load_more().await.unwrap();
    assert_eq!(result.new_post_count, 0);
    assert!(result.has_more);
    assert_eq!(executor.sent().len(), 1 + 8);

    executor.push(search_page(&[2], None));
    stream.load_more().await.unwrap();
    assert_eq!(sent_values(&executor, "page_handle")[9], "8");
    assert_eq!(shown(&stream).await, ["1", "2"]);
}

#[tokio::test]
async fn a_refresh_that_can_show_nothing_keeps_the_stream_unless_it_is_empty() {
    let (stream, executor) = stream_of(search());
    executor.push(search_page(&[1], Some("a")));
    stream.refresh().await.unwrap();

    // The only post can't be read.
    executor.push(page_of(vec![unreadable_json(2)]));
    let result = stream.refresh().await.unwrap();
    assert_eq!(result.unreadable_post_count, 1);
    assert!(result.has_more);
    assert_eq!(shown(&stream).await, ["1"]);
    // The stream goes on from where it was.
    executor.push(search_page(&[3], None));
    stream.load_more().await.unwrap();
    assert_eq!(sent_values(&executor, "page_handle"), ["-", "-", "a"]);
    assert_eq!(shown(&stream).await, ["1", "3"]);

    // Eight empty pages, and there are more.
    for page in 1..=8 {
        executor.push(search_page(&[], Some(&page.to_string())));
    }
    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["1", "3"]);

    executor.push(search_page(&[], None));
    assert!(!stream.refresh().await.unwrap().has_more);
    assert!(shown(&stream).await.is_empty());
}

#[tokio::test]
async fn cards_are_kept_among_the_posts() {
    let (stream, executor) = stream_of(discover());
    let first = json!([
        { "type": "recommended_blogs", "data": [site_json(7), { "ID": 8 }] },
        post_card(1),
        post_card(2),
        { "type": "interests_you_may_like", "data": [
            { "slug": "art", "title": "Art", "score": 1.5 },
        ] },
        { "type": "new_sites", "data": [] },
        { "type": "something_new", "data": {} },
    ]);
    executor.push(card_page(first, Some("a")));
    let result = stream.refresh().await.unwrap();
    assert_eq!(result.post_count, 2);
    // Site 8 can't be read, but it isn't a post.
    assert_eq!(result.unreadable_post_count, 0);

    let cards = stream.load_cards().await.unwrap();
    let places: Vec<_> = cards.iter().map(|card| card.after_post.clone()).collect();
    assert_eq!(places, [None, Some(key(2))]);
    let ReaderStreamCardKind::RecommendedSites { sites } = &cards[0].card else {
        panic!("the first card has sites");
    };
    assert_eq!(sites.len(), 1);
    assert_eq!(sites[0].site_id, WpComSiteId(7));
    assert_eq!(sites[0].subscribers_count, 12);
    let ReaderStreamCardKind::SuggestedTags { tags } = &cards[1].card else {
        panic!("the second card has tags");
    };
    assert_eq!((&tags[0].slug, tags[0].score), (&slug("art"), 1.5));

    let second = json!([post_card(3), { "type": "new_sites", "data": [site_json(9)] }]);
    executor.push(card_page(second, None));
    stream.load_more().await.unwrap();
    let cards = stream.load_cards().await.unwrap();
    assert_eq!(cards.len(), 3);
    assert_eq!(cards[2].after_post, Some(key(3)));

    executor.push(card_page(json!([post_card(4)]), None));
    stream.refresh().await.unwrap();
    assert!(stream.load_cards().await.unwrap().is_empty());
}

/// Discover and the first posts can send a page that has a card and no posts.
#[tokio::test]
async fn a_page_with_only_a_card_does_not_count_as_new() {
    let (stream, executor) = stream_of(discover());
    let sites = |id| json!({ "type": "recommended_blogs", "data": [site_json(id)] });
    executor.push(card_page(json!([post_card(1), sites(7)]), Some("a")));
    stream.refresh().await.unwrap();

    // The refresh finds no post that can be read, so the stream stays.
    let unreadable = json!({ "type": "post", "data": unreadable_json(2) });
    executor.push(card_page(json!([unreadable, sites(8)]), None));
    let result = stream.refresh().await.unwrap();
    assert_eq!(result.unreadable_post_count, 1);
    assert!(result.has_more);
    assert_eq!(shown(&stream).await, ["1"]);
    assert_eq!(stream.load_cards().await.unwrap().len(), 1);

    // The call goes on past a page that has only a post the stream has, and keeps its card.
    executor.push(card_page(json!([post_card(1), sites(9)]), Some("b")));
    executor.push(card_page(json!([post_card(3)]), None));
    let result = stream.load_more().await.unwrap();
    assert_eq!(result.new_post_count, 1);
    assert_eq!(sent_values(&executor, "page_handle"), ["-", "-", "a", "b"]);
    assert_eq!(shown(&stream).await, ["1", "3"]);
    assert_eq!(stream.load_cards().await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_refresh_forgets_the_unreadable_posts_of_the_pages_it_replaces() {
    let (stream, executor) = stream_of(search());
    let unreadable_count = || stream.info().unwrap().unreadable_post_count;
    executor.push(page_of(vec![post_json(1, 10), unreadable_json(2)]));
    stream.refresh().await.unwrap();
    assert_eq!(unreadable_count(), 1);

    executor.push(page_of(vec![post_json(3, 10), unreadable_json(4)]));
    stream.refresh().await.unwrap();
    assert_eq!(unreadable_count(), 1);

    // This one keeps the stream, so it keeps what's known about its posts too.
    executor.push(page_of(vec![unreadable_json(5)]));
    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["3"]);
    assert_eq!(unreadable_count(), 2);

    executor.push(page_of(vec![post_json(6, 10)]));
    stream.refresh().await.unwrap();
    assert_eq!(unreadable_count(), 0);
}

#[tokio::test]
async fn each_language_has_its_own_posts() {
    let (service, executor) = service_for(ReaderOwner::SignedOut);
    let english = service.stream(tag());
    executor.push(tag_page(&[1]));
    english.refresh().await.unwrap();

    service.set_language(WPComLanguage::FrenchCanada);
    let french = service.stream(tag());
    assert!(shown(&french).await.is_empty());
    executor.push(tag_page(&[2]));
    french.refresh().await.unwrap();

    // The stream from before the change is still in English.
    executor.push(tag_page(&[3]));
    english.refresh().await.unwrap();
    assert_eq!(shown(&english).await, ["3"]);
    assert_eq!(shown(&french).await, ["2"]);
    assert_eq!(sent_values(&executor, "_locale"), ["en", "fr", "en"]);

    // Regional forms are sent as the language, so they're one stream.
    service.set_language(WPComLanguage::French);
    assert_eq!(shown(&service.stream(tag())).await, ["2"]);
}

#[tokio::test]
async fn a_page_is_dropped_if_another_service_refreshed_the_stream_meanwhile() {
    let cache = cache();
    let new = || {
        let executor = Arc::new(ScriptedExecutor::default());
        let (owner, language) = (ReaderOwner::SignedOut, WPComLanguage::English);
        let service =
            ReaderService::new(delegate(executor.clone()), cache.clone(), owner, language)
                .expect("the service is created");
        (service.stream(search()), executor)
    };
    let (stream, executor) = new();
    let (other, other_executor) = new();
    executor.push(search_page(&[1], Some("a")));
    stream.refresh().await.unwrap();
    let (release, held) = oneshot::channel();
    let body = json!({ "posts": [post_json(2, 10)] });
    executor.push(Step::Hold(held, 200, body));
    other_executor.push(search_page(&[9], Some("z")));

    let (more, ()) = futures::join!(stream.load_more(), async {
        other.refresh().await.unwrap();
        release.send(()).expect("the request waits");
    });

    let more = more.unwrap();
    assert_eq!(more.post_count, 0);
    assert!(more.has_more);
    assert_eq!(shown(&stream).await, ["9"]);
    assert_eq!(stream.info().unwrap().state, ListState::Idle);
}

/// A post as the server's list of a tag's posts has it.
#[derive(Debug, Clone, Copy)]
struct TagPost {
    id: u64,
    /// When the server found it, in seconds. The list is ordered by this.
    found: i64,
    /// Some time before that, and sometimes long before.
    published: i64,
    is_shown: bool,
}

/// Answers for a tag's posts as WordPress.com does: a page is the first 10 posts it can show of 20, and
/// each page starts 10 further.
#[derive(Debug, Default)]
struct TagServer {
    posts: Mutex<Vec<TagPost>>,
}

fn at(seconds: i64) -> WpGmtDateTime {
    let start: WpGmtDateTime = "2026-01-01T00:00:00Z".parse().expect("the date is valid");
    WpGmtDateTime(start.0 + chrono::Duration::seconds(seconds))
}

#[async_trait]
impl RequestExecutor for TagServer {
    async fn execute(
        &self,
        request: Arc<WpNetworkRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError> {
        let url = url::Url::parse(&request.url().0).expect("the URL is valid");
        let value = |name: &str| {
            let mut pairs = url.query_pairs();
            pairs.find(|(key, _)| key == name).map(|(_, value)| value)
        };
        let page: usize = value("page").map_or(1, |page| page.parse().expect("a number"));
        let before: Option<WpGmtDateTime> =
            value("before").map(|before| before.parse().expect("the date is valid"));
        let mut posts = self.posts.lock().expect("posts lock poisoned").clone();
        posts.retain(|post| before.is_none_or(|before| at(post.found).0 < before.0));
        posts.sort_by_key(|post| (std::cmp::Reverse(post.found), post.id));
        let posts = posts.iter().skip((page - 1) * 10).take(20);
        let sent = posts.filter(|post| post.is_shown).take(10).map(|post| {
            let mut json = post_json(post.id, 0);
            json["date"] = json!(at(post.published).0.to_rfc3339());
            json
        });
        let body = json!({ "posts": sent.collect::<Vec<_>>() });
        Ok(WpNetworkResponse {
            body: body.to_string().into_bytes(),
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
        unimplemented!("The Reader uploads nothing")
    }

    async fn sleep(&self, _: u64) {}

    fn cancel(&self, _: Arc<RequestContext>) {}
}

/// Posts are published while the pages load. The stream has to end up with every post that the server
/// could show at the refresh, in the server's order, and with none from more than a minute later: they'd
/// be among the older ones.
#[tokio::test]
async fn no_post_of_a_tag_is_missing_once_everything_is_loaded() {
    let seeds = std::env::var("READER_SEEDS").unwrap_or("1..41".to_string());
    let (from, to) = seeds.split_once("..").expect("a range of seeds");
    let seed = |text: &str| text.parse::<u64>().expect("a seed is a number");
    for seed in seed(from)..seed(to) {
        // xorshift, so that a seed always gives the same run.
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut random = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below as u64) as usize
        };
        let server = Arc::new(TagServer::default());
        let now = Arc::new(Mutex::new(0));
        let clock = {
            let now = now.clone();
            Arc::new(move || at(*now.lock().expect("clock lock poisoned")).0.into())
        };
        let service = ReaderService::with_clock(
            delegate(server.clone()),
            cache(),
            ReaderOwner::SignedOut,
            WPComLanguage::English,
            clock,
        )
        .expect("the service is created");
        let stream = service.stream(tag());
        let mut last_id = 0;
        let mut hidden = 0;
        let mut publish = |count: usize, random: &mut dyn FnMut(usize) -> usize| {
            let mut now = now.lock().expect("clock lock poisoned");
            let mut posts = server.posts.lock().expect("posts lock poisoned");
            for _ in 0..count {
                // At most 19 hidden in a row, so that no page is empty before the end.
                let hide = hidden < 19 && (hidden > 0 && random(25) > 0 || random(15) == 0);
                // A hidden post shares its second with no other. The server would put such posts in
                // another order, which can make a longer row.
                *now += random(20) as i64 + i64::from(hide || hidden > 0);
                last_id += 1;
                hidden = if hide { hidden + 1 } else { 0 };
                let delay = if random(8) == 0 { 100_000 } else { random(40) };
                posts.push(TagPost {
                    id: last_id,
                    found: *now,
                    published: *now - delay as i64,
                    is_shown: !hide,
                });
            }
        };
        publish(random(150), &mut random);

        stream.refresh().await.unwrap();
        let refreshed_at = *now.lock().expect("clock lock poisoned");
        let mut expected = server.posts.lock().expect("posts lock poisoned").clone();
        expected.retain(|post| post.is_shown);
        expected.sort_by_key(|post| (std::cmp::Reverse(post.found), post.id));
        for call in 0.. {
            assert!(call < 200, "seed {seed}: the stream never ends");
            if stream.info().unwrap().has_more == Some(false) {
                break;
            }
            // Often more than a page has.
            publish(random(40), &mut random);
            stream.load_more().await.unwrap();
        }

        let shown = shown(&stream).await;
        let posts = server.posts.lock().expect("posts lock poisoned").clone();
        let late = posts
            .iter()
            .find(|post| post.found >= refreshed_at + 60 && shown.contains(&post.id.to_string()));
        assert!(late.is_none(), "seed {seed}: {late:?}");
        let had: Vec<_> = expected.iter().map(|post| post.id.to_string()).collect();
        let shown: Vec<_> = shown.into_iter().filter(|id| had.contains(id)).collect();
        assert_eq!(shown, had, "seed {seed}");
    }
}
