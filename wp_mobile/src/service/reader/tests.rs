use super::*;
use crate::testing::scripted::{ScriptedExecutor, Step, delegate};
use futures::FutureExt;
use futures::channel::oneshot;
use rstest::rstest;
use serde_json::{Value, json};
use wp_api::posts::PostId;
use wp_api::wp_com::WpComSiteId;
use wp_api::wp_com::language::{WPComLanguage, WpComLanguageProvider};
use wp_api::wp_com::me::WpComUserId;
use wp_api::wp_com::reader_saved::ReaderFeedId;
use wp_mobile_cache::DbTable;
use wp_mobile_cache::list_metadata::ListState;
use wp_mobile_cache::repository::reader::ReaderSavedRepository;

mod pretend_server;
mod server_order;

const ACCOUNT: ReaderOwner = ReaderOwner::Account {
    user_id: WpComUserId(1),
};

fn cache() -> Arc<WpApiCache> {
    let cache = WpApiCache::new(None).expect("an in-memory cache opens");
    cache.perform_migrations().expect("migrations run");
    Arc::new(cache)
}

fn service_for(owner: ReaderOwner) -> (ReaderService, Arc<ScriptedExecutor>) {
    let executor = Arc::new(ScriptedExecutor::default());
    let service = ReaderService::new(
        delegate(executor.clone()),
        cache(),
        owner,
        WPComLanguage::English,
    )
    .expect("the service is created");
    (service, executor)
}

/// Following for a signed-in reader.
fn following() -> (Arc<ReaderStreamCollection>, Arc<ScriptedExecutor>) {
    let (service, executor) = service_for(ACCOUNT);
    (service.stream(ReaderStream::Following), executor)
}

/// A site's post dated at an hour of one day, so a larger hour is a newer post.
fn post_json(id: u64, hour: u32) -> Value {
    json!({
        "ID": id,
        "site_ID": 123,
        "is_external": false,
        "title": format!("Post {id}"),
        "content": format!("<p>The content of post {id}.</p>"),
        "date": date(hour),
    })
}

fn date(hour: u32) -> String {
    format!("2026-11-18T{hour:02}:00:00+00:00")
}

/// A page of `(post ID, hour)` posts.
fn page(posts: &[(u64, u32)]) -> Step {
    let posts = posts.iter().map(|(id, hour)| post_json(*id, *hour));
    page_of(posts.collect())
}

fn page_of(posts: Vec<Value>) -> Step {
    Step::Respond(200, json!({ "posts": posts }))
}

/// A post with a date that can't be read.
fn unreadable_json(id: u64) -> Value {
    let mut post = post_json(id, 1);
    post["date"] = json!("2026-11-18T11:00:00+91:00");
    post
}

fn key(id: i64) -> ReaderSavedKey {
    ReaderSavedKey::Post {
        blog_id: WpComSiteId(123),
        post_id: PostId(id),
    }
}

/// The stream's post IDs in order, each with `*` in front if it has a gap before it.
async fn shown(stream: &ReaderStreamCollection) -> Vec<String> {
    let items = stream.load_items().await.expect("the stream is read");
    items
        .iter()
        .map(|item| {
            let gap = if item.gap_before { "*" } else { "" };
            format!("{gap}{}", item.post.identity.id)
        })
        .collect()
}

/// What each request asked for: `newest`, or the time in `before`, with how many posts.
fn asked(executor: &ScriptedExecutor) -> Vec<String> {
    executor
        .sent()
        .iter()
        .map(|sent| {
            let url = url::Url::parse(&sent.url).expect("the URL is valid");
            let value = |name: &str| {
                url.query_pairs()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.to_string())
            };
            let before = value("before").map_or("newest".to_string(), |before| {
                before
                    .trim_start_matches("2026-11-18T")
                    .trim_end_matches("+00:00")
                    .to_string()
            });
            format!("{before} {}", value("number").unwrap_or_default())
        })
        .collect()
}

#[tokio::test]
async fn a_refresh_stores_the_newest_posts() {
    let (stream, executor) = following();
    assert!(shown(&stream).await.is_empty());
    assert_eq!(stream.info().unwrap().has_more, None);
    executor.push(page(&[(3, 12), (2, 11), (1, 10)]));

    let result = stream.refresh().await.unwrap();

    assert_eq!(
        result,
        ReaderStreamPageResult {
            post_count: 3,
            new_post_count: 3,
            unreadable_post_count: 0,
            has_more: true,
        }
    );
    assert_eq!(shown(&stream).await, ["3", "2", "1"]);
    let info = stream.info().unwrap();
    assert_eq!(info.state, ListState::Idle);
    assert_eq!(info.has_more, Some(true));
    assert!(info.last_refreshed_at.is_some());
}

#[rstest]
#[case(ReaderStream::Following, "following", "/read/following", true)]
#[case(ReaderStream::Liked, "liked", "/read/liked", true)]
#[case(ReaderStream::Automattic, "a8c", "/read/a8c", true)]
#[case(ReaderStream::P2, "p2", "/read/following/p2", true)]
#[case(
    ReaderStream::FreshlyPressed,
    "freshly-pressed",
    "/freshly-pressed",
    false
)]
#[case(ReaderStream::Site { site_id: WpComSiteId(12) }, "site:12", "/read/sites/12/posts", false)]
#[case(ReaderStream::Feed { feed_id: ReaderFeedId(34) }, "feed:34", "/read/feed/34/posts", false)]
#[tokio::test]
async fn each_stream_has_its_own_key_and_endpoint(
    #[case] stream: ReaderStream,
    #[case] key: &str,
    #[case] path: &str,
    #[case] needs_account: bool,
) {
    // The cache finds a stream's posts by its key, so a key can't change.
    assert_eq!(stream.key(WPComLanguage::English), key);

    let (service, executor) = service_for(ACCOUNT);
    let mut post = post_json(1, 10);
    post["date_liked"] = json!(date(10));
    post["editorial"] = json!({ "displayed_on": date(10) });
    executor.push(page_of(vec![post]));
    service.stream(stream.clone()).refresh().await.unwrap();
    assert_eq!(
        executor.sent()[0].url,
        format!("https://public-api.wordpress.com/rest/v1.2{path}?number=20&meta=site%2Cfeed")
    );

    let (service, executor) = service_for(ReaderOwner::SignedOut);
    let stream = service.stream(stream);
    if needs_account {
        for result in [
            stream.refresh().await,
            stream.load_more().await,
            stream.fill_gap(self::key(1)).await,
        ] {
            assert!(matches!(result, Err(ReaderError::NeedsAccount)));
        }
        assert!(executor.sent().is_empty());
    } else {
        executor.push(page(&[]));
        executor.push(page(&[]));
        stream.refresh().await.unwrap();
    }
}

#[tokio::test]
async fn liked_is_ordered_and_paged_by_when_each_post_was_liked() {
    let (service, executor) = service_for(ACCOUNT);
    let stream = service.stream(ReaderStream::Liked);
    // Post 1 was written last and liked first.
    let liked = |id: u64, written: u32, liked: u32| {
        let mut post = post_json(id, written);
        post["date_liked"] = json!(date(liked));
        post
    };
    executor.push(page_of(vec![liked(2, 5, 12), liked(1, 20, 11)]));
    stream.refresh().await.unwrap();

    assert_eq!(shown(&stream).await, ["2", "1"]);
    let items = stream.load_items().await.unwrap();
    assert_eq!(items[1].sort_date, Some(date(11).parse().unwrap()));

    executor.push(page_of(vec![liked(1, 20, 11), liked(3, 21, 9)]));
    stream.load_more().await.unwrap();
    assert_eq!(asked(&executor), ["newest 20", "11:00:01 20"]);
    assert_eq!(shown(&stream).await, ["2", "1", "3"]);
}

#[tokio::test]
async fn an_excerpt_liked_sends_as_the_content_does_not_replace_the_content() {
    let (service, executor) = service_for(ACCOUNT);
    let mut post = post_json(1, 10);
    post["use_excerpt"] = json!(false);
    executor.push(page_of(vec![post]));
    service
        .stream(ReaderStream::Following)
        .refresh()
        .await
        .unwrap();
    let mut post = post_json(1, 10);
    post["date_liked"] = json!(date(12));
    post["excerpt"] = json!("<p>An excerpt.</p>");
    post["content"] = json!("<p>An excerpt.</p>");
    post["use_excerpt"] = json!(true);
    executor.push(page_of(vec![post]));

    service.stream(ReaderStream::Liked).refresh().await.unwrap();

    let stored = service.cached_post(key(1)).unwrap().expect("it's stored");
    assert_eq!(
        stored.content.as_deref(),
        Some("<p>The content of post 1.</p>")
    );
    assert_eq!(stored.excerpt.as_deref(), Some("<p>An excerpt.</p>"));
    assert_eq!(stored.use_excerpt, Some(false));
}

#[tokio::test]
async fn freshly_pressed_is_ordered_by_when_each_post_was_featured() {
    let (service, executor) = service_for(ReaderOwner::SignedOut);
    let stream = service.stream(ReaderStream::FreshlyPressed);
    let featured = |id: u64, written: u32, displayed: u32| {
        let mut post = post_json(id, written);
        post["editorial"] = json!({ "displayed_on": date(displayed) });
        post
    };
    executor.push(page_of(vec![featured(2, 5, 12), featured(1, 20, 11)]));

    stream.refresh().await.unwrap();

    assert_eq!(shown(&stream).await, ["2", "1"]);
}

#[tokio::test]
async fn items_come_without_content_and_the_cached_post_has_it() {
    let (service, executor) = service_for(ACCOUNT);
    let stream = service.stream(ReaderStream::Following);
    executor.push(page(&[(1, 10)]));
    stream.refresh().await.unwrap();

    let items = stream.load_items().await.unwrap();
    assert_eq!(items[0].post.title.as_deref(), Some("Post 1"));
    assert_eq!(items[0].post.content, None);

    let stored = service.cached_post(key(1)).unwrap().expect("it's stored");
    assert_eq!(
        stored.content.as_deref(),
        Some("<p>The content of post 1.</p>")
    );
    assert_eq!(service.cached_post(key(99)).unwrap(), None);
}

#[tokio::test]
async fn an_item_says_whether_its_post_is_saved() {
    let (service, executor) = service_for(ACCOUNT);
    let stream = service.stream(ReaderStream::Following);
    executor.push(page(&[(2, 11), (1, 10)]));
    stream.refresh().await.unwrap();
    let context = &service.context;
    context
        .cache
        .execute(|connection| {
            let row = context.owner_row;
            ReaderSavedRepository::import_save(&*connection, row, &key(2), None, None)
        })
        .expect("the save is stored");

    let items = stream.load_items().await.unwrap();
    let saved: Vec<_> = items.iter().map(|item| item.is_saved).collect();
    assert_eq!(saved, [true, false]);
}

#[rstest]
#[case(ACCOUNT, Some(false))]
#[case(ReaderOwner::SignedOut, None)]
#[tokio::test]
async fn only_an_account_can_have_seen_a_post(
    #[case] owner: ReaderOwner,
    #[case] is_seen: Option<bool>,
) {
    let (service, executor) = service_for(owner);
    let stream = service.stream(ReaderStream::FreshlyPressed);
    let mut post = post_json(1, 10);
    post["editorial"] = json!({ "displayed_on": date(10) });
    post["is_seen"] = json!(false);
    executor.push(page_of(vec![post]));
    stream.refresh().await.unwrap();

    let items = stream.load_items().await.unwrap();
    assert_eq!(items[0].post.is_seen, is_seen);
}

#[tokio::test]
async fn a_gap_is_filled_a_page_at_a_time_from_its_top() {
    let (stream, executor) = following();
    executor.push(page(&[(3, 12), (2, 11), (1, 10)]));
    stream.refresh().await.unwrap();
    executor.push(page(&[(9, 20), (8, 19)]));
    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["9", "8", "*3", "2", "1"]);

    // The first page of the gap doesn't reach post 3.
    executor.push(page(&[(8, 19), (7, 18), (6, 17)]));
    let result = stream.fill_gap(key(3)).await.unwrap();
    assert_eq!(result.new_post_count, 2);
    assert_eq!(shown(&stream).await, ["9", "8", "7", "6", "*3", "2", "1"]);

    // The second does, and the gap closes.
    executor.push(page(&[(6, 17), (5, 16), (3, 12)]));
    stream.fill_gap(key(3)).await.unwrap();
    assert_eq!(
        shown(&stream).await,
        ["9", "8", "7", "6", "5", "3", "2", "1"]
    );
    assert_eq!(asked(&executor)[2..], ["19:00:01 20", "17:00:01 20"]);

    // With no gap left, nothing is sent.
    stream.fill_gap(key(3)).await.unwrap();
    assert_eq!(executor.sent().len(), 4);

    let result = stream.fill_gap(key(99)).await;
    assert!(matches!(result, Err(ReaderError::PostNotInStream)));
}

#[tokio::test]
async fn a_gap_closes_when_the_page_ends_at_the_date_of_the_post_below_it() {
    let (stream, executor) = following();
    executor.push(page(&[(3, 12), (2, 11)]));
    stream.refresh().await.unwrap();
    executor.push(page(&[(9, 20)]));
    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["9", "*3", "2"]);

    // The page ends at post 8, so it can't say which other posts have the same date.
    executor.push(page(&[(9, 20), (8, 12)]));
    executor.push(page(&[(8, 12), (7, 12), (3, 12), (2, 11)]));
    stream.fill_gap(key(3)).await.unwrap();

    assert_eq!(asked(&executor)[2..], ["20:00:01 20", "12:00:01 20"]);
    assert_eq!(shown(&stream).await, ["9", "3", "8", "7", "2"]);
}

#[tokio::test]
async fn a_gap_stays_when_the_post_above_it_is_gone_and_had_a_gap_too() {
    let (stream, executor) = following();
    executor.push(page(&[(1, 5)]));
    stream.refresh().await.unwrap();
    executor.push(page(&[(4, 12)]));
    stream.refresh().await.unwrap();
    executor.push(page(&[(9, 20)]));
    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["9", "*4", "*1"]);

    // Post 4 was deleted. The page goes from its date down, so it can't say what's above that.
    executor.push(page(&[(1, 5)]));
    stream.fill_gap(key(1)).await.unwrap();

    assert_eq!(shown(&stream).await, ["9", "*1"]);
}

#[tokio::test]
async fn a_gap_with_nothing_below_it_any_more_closes_and_ends_the_stream() {
    let (stream, executor) = following();
    executor.push(page(&[(3, 12), (2, 11)]));
    stream.refresh().await.unwrap();
    executor.push(page(&[(9, 20), (8, 19)]));
    stream.refresh().await.unwrap();

    // Posts 3 and 2 are gone from the server.
    executor.push(page(&[(8, 19)]));
    executor.push(page(&[(8, 19)]));
    executor.push(page(&[]));
    let result = stream.fill_gap(key(3)).await.unwrap();

    assert_eq!(shown(&stream).await, ["9", "8"]);
    assert!(!result.has_more);
}

#[tokio::test]
async fn load_more_goes_on_from_the_last_post_until_there_are_none() {
    let (stream, executor) = following();
    executor.push(page(&[(6, 15), (5, 14)]));
    stream.refresh().await.unwrap();

    // Post 4 has the same date as the last post, and wasn't on the first page.
    executor.push(page(&[(5, 14), (4, 14), (3, 12)]));
    let result = stream.load_more().await.unwrap();
    assert_eq!(result.post_count, 3);
    assert_eq!(result.new_post_count, 2);
    assert!(result.has_more);
    assert_eq!(shown(&stream).await, ["6", "5", "4", "3"]);

    // Only the post it starts from comes, on a larger page too. Then what's older is asked for, and
    // there's nothing.
    executor.push(page(&[(3, 12)]));
    executor.push(page(&[(3, 12)]));
    executor.push(page(&[]));
    let result = stream.load_more().await.unwrap();
    assert!(!result.has_more);
    assert_eq!(shown(&stream).await, ["6", "5", "4", "3"]);
    assert_eq!(
        asked(&executor),
        [
            "newest 20",
            "14:00:01 20",
            "12:00:01 20",
            "12:00:01 40",
            "12:00:00 40"
        ]
    );

    // At the end, nothing more is sent.
    stream.load_more().await.unwrap();
    assert_eq!(executor.sent().len(), 5);

    // A refresh that reaches the cached posts doesn't forget where the end is.
    executor.push(page(&[(7, 16), (6, 15)]));
    assert!(!stream.refresh().await.unwrap().has_more);
}

#[tokio::test]
async fn a_page_of_posts_with_one_date_is_asked_for_again_with_more() {
    let (stream, executor) = following();
    let posts = |ids: std::ops::Range<u64>| ids.map(|id| (id, 12)).collect::<Vec<_>>();
    executor.push(page(&posts(1..21)));
    stream.refresh().await.unwrap();

    // 25 posts share the date. The server left one out, so the page isn't full.
    executor.push(page(&posts(1..20)));
    let mut larger = posts(1..26);
    larger.push((26, 11));
    executor.push(page(&larger));
    let result = stream.load_more().await.unwrap();

    assert_eq!(asked(&executor)[1..], ["12:00:01 20", "12:00:01 40"]);
    assert_eq!(result.new_post_count, 6);
    assert_eq!(shown(&stream).await.len(), 26);
}

#[tokio::test]
async fn posts_that_share_a_date_with_many_left_out_ones_are_loaded() {
    use pretend_server::{Kind, PretendServer, ServerPost, load_everything};
    let server = Arc::new(PretendServer::new(ReaderStream::Following));
    let post = |id, seconds, kind| ServerPost { id, seconds, kind };
    // The server looks at 25 posts for a page of 20. From post 30's date down, those are post 30 and
    // 24 that it leaves out. So the page has only post 30, though post 1 has the same date.
    let mut posts: Vec<_> = (2..30).map(|id| post(id, 10, Kind::LeftOut)).collect();
    posts.push(post(40, 20, Kind::Shown));
    posts.push(post(30, 10, Kind::Shown));
    posts.push(post(1, 10, Kind::Shown));
    posts.push(post(50, 5, Kind::Shown));
    *server.posts.lock().expect("posts lock poisoned") = posts;
    let service = ReaderService::new(delegate(server), cache(), ACCOUNT, WPComLanguage::English)
        .expect("it's created");
    let stream = service.stream(ReaderStream::Following);

    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["40", "30"]);
    load_everything(&stream, 0).await;

    assert_eq!(shown(&stream).await, ["40", "30", "1", "50"]);
}

#[tokio::test]
async fn an_empty_page_is_not_the_end_when_a_larger_one_has_posts() {
    let (stream, executor) = following();
    executor.push(page(&[(6, 15), (5, 14)]));
    stream.refresh().await.unwrap();

    // The server left out every post it found for the first request.
    executor.push(page(&[]));
    executor.push(page(&[(1, 10)]));
    let result = stream.load_more().await.unwrap();

    assert!(result.has_more);
    // Post 5 would have been on the first of them, so it's gone too.
    assert_eq!(shown(&stream).await, ["6", "1"]);
}

#[tokio::test]
async fn a_stream_whose_last_post_moved_up_has_more() {
    let (stream, executor) = following();
    executor.push(page(&[(1, 5)]));
    stream.refresh().await.unwrap();
    executor.push(page(&[(1, 5)]));
    executor.push(page(&[(1, 5)]));
    executor.push(page(&[]));
    assert!(!stream.load_more().await.unwrap().has_more);

    // Post 1 is now the newest, and the page ends before its old place.
    executor.push(page(&[(1, 20), (9, 19), (8, 18)]));
    let result = stream.refresh().await.unwrap();

    assert_eq!(shown(&stream).await, ["1", "9", "8"]);
    assert!(result.has_more);
}

#[tokio::test]
async fn a_stream_whose_last_post_is_gone_from_below_a_gap_has_more() {
    let (stream, executor) = following();
    executor.push(page(&[(1, 5)]));
    stream.refresh().await.unwrap();
    executor.push(page(&[(9, 20), (8, 19)]));
    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["9", "8", "*1"]);

    // Post 1 was deleted, and nothing is older. That doesn't say what's between it and post 8.
    executor.push(page(&[]));
    executor.push(page(&[]));
    executor.push(page(&[]));
    let result = stream.load_more().await.unwrap();

    assert_eq!(shown(&stream).await, ["9", "8"]);
    assert!(result.has_more);
}

#[tokio::test]
async fn a_stream_whose_last_post_is_gone_with_no_gap_above_it_has_ended() {
    let (stream, executor) = following();
    executor.push(page(&[(3, 12), (2, 11), (1, 10)]));
    stream.refresh().await.unwrap();

    // Posts 1 and 2 were deleted, and nothing is older than post 1 was. With no gap, nothing is
    // missing above it either. Going on from post 2 would only remove one more post.
    executor.push(page(&[]));
    executor.push(page(&[]));
    executor.push(page(&[]));
    let result = stream.load_more().await.unwrap();

    assert_eq!(shown(&stream).await, ["3", "2"]);
    assert!(!result.has_more);
}

#[tokio::test]
async fn a_stream_cut_between_two_posts_with_one_date_has_more() {
    let (stream, executor) = following();
    let post = |id: u64, second: u64| {
        let mut post = post_json(id, 0);
        post["date"] = json!(format!(
            "2026-11-18T10:{:02}:{:02}+00:00",
            second / 60,
            second % 60
        ));
        post
    };
    // As many posts as a stream keeps. The last two share a date, and nothing is older.
    let mut posts: Vec<Value> = (2..=500).map(|id| post(id, 1000 - id)).collect();
    posts.push(post(501, 500));
    executor.push(page_of(posts));
    stream.refresh().await.unwrap();
    executor.push(page_of(vec![post(500, 500), post(501, 500)]));
    executor.push(page_of(vec![post(500, 500), post(501, 500)]));
    executor.push(page(&[]));
    assert!(!stream.load_more().await.unwrap().has_more);

    // A new post takes the place of one of them.
    executor.push(page_of(vec![post(1, 999), post(2, 998)]));
    let result = stream.refresh().await.unwrap();

    let items = shown(&stream).await;
    assert_eq!(items.len(), 500);
    assert_eq!(items.last().map(String::as_str), Some("500"));
    assert!(result.has_more);
}

#[tokio::test]
async fn load_more_on_a_stream_that_has_not_loaded_refreshes_it() {
    let (stream, executor) = following();
    executor.push(page(&[(2, 11), (1, 10)]));

    stream.load_more().await.unwrap();

    assert_eq!(asked(&executor), ["newest 20"]);
    assert_eq!(shown(&stream).await, ["2", "1"]);
    assert!(stream.info().unwrap().last_refreshed_at.is_some());
}

#[tokio::test]
async fn a_stream_the_server_has_no_posts_for_is_emptied() {
    let (stream, executor) = following();
    executor.push(page(&[(2, 11), (1, 10)]));
    stream.refresh().await.unwrap();
    executor.push(page(&[]));
    // A feed whose site was deleted answers with an empty list where the page would be.
    executor.push(Step::Respond(200, json!([])));

    let result = stream.refresh().await.unwrap();

    assert!(!result.has_more);
    assert!(shown(&stream).await.is_empty());
    assert_eq!(asked(&executor)[1..], ["newest 20", "newest 40"]);

    // It's known to be empty, so only a refresh asks again.
    assert!(!stream.load_more().await.unwrap().has_more);
    assert_eq!(executor.sent().len(), 3);
}

#[tokio::test]
async fn a_failed_refresh_is_recorded_and_keeps_the_cached_posts() {
    let (stream, executor) = following();
    executor.push(page(&[(2, 11), (1, 10)]));
    stream.refresh().await.unwrap();
    executor.push(Step::Offline);

    let result = stream.refresh().await;

    assert!(matches!(result, Err(ReaderError::Api(_))));
    let info = stream.info().unwrap();
    assert_eq!(info.state, ListState::Error);
    assert!(info.error_message.is_some());
    assert_eq!(shown(&stream).await, ["2", "1"]);

    // The next one that works clears the error.
    executor.push(page(&[(2, 11), (1, 10)]));
    stream.refresh().await.unwrap();
    let info = stream.info().unwrap();
    assert_eq!(info.state, ListState::Idle);
    assert_eq!(info.error_message, None);
}

#[tokio::test]
async fn a_failed_first_load_keeps_its_error_when_another_stream_refreshes() {
    let (service, executor) = service_for(ACCOUNT);
    let liked = service.stream(ReaderStream::Liked);
    executor.push(Step::Offline);
    assert!(liked.refresh().await.is_err());
    let failed = liked.info().unwrap();
    assert_eq!(failed.state, ListState::Error);

    // A refresh that works also deletes old streams, and Liked was never refreshed.
    executor.push(page(&[(1, 10)]));
    service
        .stream(ReaderStream::Following)
        .refresh()
        .await
        .unwrap();

    assert_eq!(liked.info().unwrap(), failed);
}

#[tokio::test]
async fn a_cancelled_refresh_leaves_the_stream_idle() {
    let (stream, executor) = following();
    let (_release, held) = oneshot::channel();
    executor.push(Step::Hold(held, 200, json!({ "posts": [] })));

    let mut refresh = Box::pin(stream.refresh());
    assert!((&mut refresh).now_or_never().is_none());
    assert_eq!(stream.info().unwrap().state, ListState::FetchingFirstPage);
    drop(refresh);

    assert_eq!(stream.info().unwrap().state, ListState::Idle);
    executor.push(page(&[(1, 10)]));
    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["1"]);
}

#[tokio::test]
async fn a_post_that_cannot_be_read_is_counted_until_a_page_reads_it() {
    let (stream, executor) = following();
    executor.push(page_of(vec![
        post_json(3, 12),
        unreadable_json(2),
        post_json(1, 10),
    ]));
    let result = stream.refresh().await.unwrap();
    assert_eq!(result.post_count, 2);
    assert_eq!(result.unreadable_post_count, 1);
    assert_eq!(shown(&stream).await, ["3", "1"]);
    assert_eq!(stream.info().unwrap().unreadable_post_count, 1);

    // The server now sends it in a form that reads.
    executor.push(page(&[(3, 12), (2, 11), (1, 10)]));
    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["3", "2", "1"]);
    assert_eq!(stream.info().unwrap().unreadable_post_count, 0);

    // A post the stream has stays when a later page can't read it.
    executor.push(page_of(vec![
        post_json(3, 12),
        unreadable_json(2),
        post_json(1, 10),
    ]));
    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["3", "2", "1"]);
}

#[tokio::test]
async fn pages_with_only_unreadable_posts_are_passed_when_they_have_dates() {
    let (stream, executor) = following();
    executor.push(page(&[(9, 20)]));
    stream.refresh().await.unwrap();
    // It can't be read for another date it has, and the one the stream is ordered by is fine.
    let mut unreadable = post_json(8, 19);
    unreadable["modified"] = json!("2026-11-18T11:00:00+91:00");
    executor.push(page_of(vec![unreadable]));
    executor.push(page(&[(7, 18)]));

    let result = stream.load_more().await.unwrap();

    assert_eq!(asked(&executor)[1..], ["20:00:01 20", "19:00:01 20"]);
    assert_eq!(result.unreadable_post_count, 1);
    assert!(result.has_more);
    // Nothing older than post 9 was missed, so there's no gap. Post 9 itself is gone.
    assert_eq!(shown(&stream).await, ["7"]);
}

#[tokio::test]
async fn a_stream_whose_oldest_post_cannot_be_read_ends() {
    let (stream, executor) = following();
    executor.push(page(&[(9, 20)]));
    stream.refresh().await.unwrap();
    let mut unreadable = post_json(8, 19);
    unreadable["modified"] = json!("2026-11-18T11:00:00+91:00");
    executor.push(page_of(vec![post_json(9, 20), unreadable.clone()]));
    executor.push(page_of(vec![unreadable.clone()]));
    executor.push(page_of(vec![unreadable]));
    executor.push(page(&[]));

    let result = stream.load_more().await.unwrap();

    assert!(!result.has_more);
    assert_eq!(shown(&stream).await, ["9"]);
    assert_eq!(
        asked(&executor)[1..],
        ["20:00:01 20", "19:00:01 20", "19:00:01 40", "19:00:00 40"]
    );
    // It was on three of the pages, and it's one post.
    assert_eq!(result.unreadable_post_count, 1);
}

#[tokio::test]
async fn full_pages_that_cannot_be_read_and_have_no_dates_change_nothing_and_end_load_more() {
    let (stream, executor) = following();
    executor.push(page(&[(2, 11), (1, 10)]));
    stream.refresh().await.unwrap();
    let push_full_pages = || {
        for number in [20, 40] {
            executor.push(page_of((101..=100 + number).map(unreadable_json).collect()));
        }
    };

    push_full_pages();
    let result = stream.refresh().await.unwrap();
    assert_eq!(result.post_count, 0);
    assert!(result.has_more);
    assert_eq!(shown(&stream).await, ["2", "1"]);

    // There's no date to go on from, so asking again would only get the same pages.
    push_full_pages();
    executor.push(page_of((101..=140).map(unreadable_json).collect()));
    assert!(!stream.load_more().await.unwrap().has_more);
    assert_eq!(shown(&stream).await, ["2", "1"]);
}

#[tokio::test]
async fn a_gap_closes_when_only_posts_that_cannot_be_read_are_left_below_it() {
    let (stream, executor) = following();
    executor.push(page(&[(1, 5)]));
    stream.refresh().await.unwrap();
    executor.push(page(&[(9, 20)]));
    stream.refresh().await.unwrap();
    assert_eq!(shown(&stream).await, ["9", "*1"]);

    // Post 1 was deleted. The last answer to a request for 40 has one post, so it's all there is.
    executor.push(page_of(vec![post_json(9, 20), unreadable_json(8)]));
    executor.push(page_of(vec![post_json(9, 20), unreadable_json(8)]));
    executor.push(page_of(vec![unreadable_json(8)]));
    let result = stream.fill_gap(key(1)).await.unwrap();

    assert_eq!(
        asked(&executor)[2..],
        ["20:00:01 20", "20:00:01 40", "20:00:00 40"]
    );
    assert_eq!(shown(&stream).await, ["9"]);
    assert!(!result.has_more);
}

#[tokio::test]
async fn load_more_gives_up_after_eight_requests_with_nothing_to_show() {
    let (stream, executor) = following();
    executor.push(page(&[(9, 20)]));
    stream.refresh().await.unwrap();
    for hour in 12..20 {
        let mut unreadable = post_json(u64::from(hour), 31 - hour);
        unreadable["modified"] = json!("2026-11-18T11:00:00+91:00");
        executor.push(page_of(vec![unreadable]));
    }

    let result = stream.load_more().await.unwrap();

    // Another call would send the same requests, so an app has to be told to stop.
    assert_eq!(executor.sent().len(), 1 + 8);
    assert!(!result.has_more);
    assert_eq!(shown(&stream).await, ["9"]);
}

#[tokio::test]
async fn a_post_without_ids_is_counted_as_unreadable() {
    let (stream, executor) = following();
    executor.push(page(&[(3, 12), (0, 11)]));

    let result = stream.refresh().await.unwrap();

    assert_eq!(result.post_count, 1);
    assert_eq!(result.unreadable_post_count, 1);
    assert_eq!(shown(&stream).await, ["3"]);
}

#[tokio::test]
async fn a_post_without_a_date_is_counted_as_unreadable() {
    let (stream, executor) = following();
    let mut undated = post_json(2, 11);
    undated.as_object_mut().expect("a post").remove("date");
    executor.push(page_of(vec![post_json(3, 12), undated]));

    let result = stream.refresh().await.unwrap();

    assert_eq!(result.unreadable_post_count, 1);
    assert_eq!(shown(&stream).await, ["3"]);
}

#[tokio::test]
async fn two_refreshes_at_once_send_one_request() {
    let (service, executor) = service_for(ACCOUNT);
    let stream = service.stream(ReaderStream::Following);
    let same_stream = service.stream(ReaderStream::Following);
    let (release, held) = oneshot::channel();
    let body = json!({ "posts": [post_json(1, 10)] });
    executor.push(Step::Hold(held, 200, body));

    let (first, second, ()) = futures::join!(stream.refresh(), same_stream.refresh(), async {
        release.send(()).expect("the request waits");
    });

    assert_eq!(first.unwrap(), second.unwrap());
    assert_eq!(executor.sent().len(), 1);
}

#[tokio::test]
async fn a_refresh_waits_for_a_page_that_is_loading() {
    let (stream, executor) = following();
    executor.push(page(&[(6, 15), (5, 14)]));
    stream.refresh().await.unwrap();
    let (release, held) = oneshot::channel();
    let body = json!({ "posts": [post_json(5, 14), post_json(4, 13)] });
    executor.push(Step::Hold(held, 200, body));
    executor.push(page(&[(7, 16), (6, 15)]));

    let (more, refreshed, ()) = futures::join!(stream.load_more(), stream.refresh(), async {
        assert_eq!(stream.info().unwrap().state, ListState::FetchingNextPage);
        assert_eq!(executor.sent().len(), 2);
        release.send(()).expect("the request waits");
    });

    more.unwrap();
    refreshed.unwrap();
    assert_eq!(shown(&stream).await, ["7", "6", "5", "4"]);
}

#[tokio::test]
async fn each_reader_has_its_own_streams() {
    let cache = cache();
    let executor = Arc::new(ScriptedExecutor::default());
    let new = |owner| {
        ReaderService::new(
            delegate(executor.clone()),
            cache.clone(),
            owner,
            WPComLanguage::English,
        )
        .expect("the service is created")
    };
    let site = ReaderStream::Site {
        site_id: WpComSiteId(123),
    };
    executor.push(page(&[(2, 11), (1, 10)]));
    let account = new(ACCOUNT).stream(site.clone());
    account.refresh().await.unwrap();

    assert_eq!(shown(&account).await, ["2", "1"]);
    let signed_out = new(ReaderOwner::SignedOut).stream(site.clone());
    assert!(shown(&signed_out).await.is_empty());

    assert!(cache.remove_reader_data(ACCOUNT).unwrap());
    // The old service has nowhere to store what it fetches, so it sends nothing.
    let sent = executor.sent().len();
    assert!(matches!(
        account.refresh().await,
        Err(ReaderError::Database(_))
    ));
    assert_eq!(executor.sent().len(), sent);
    assert!(shown(&account).await.is_empty());
    assert!(shown(&new(ACCOUNT).stream(site)).await.is_empty());
}

#[tokio::test]
async fn a_refresh_deletes_streams_that_were_not_refreshed_for_a_month() {
    let executor = Arc::new(ScriptedExecutor::default());
    let now = Arc::new(Mutex::new(SystemTime::now()));
    let clock = {
        let now = now.clone();
        Arc::new(move || *now.lock().expect("clock lock poisoned"))
    };
    let service = ReaderService::with_clock(
        delegate(executor.clone()),
        cache(),
        ACCOUNT,
        WPComLanguage::English,
        clock,
    )
    .expect("the service is created");
    let old = service.stream(ReaderStream::Site {
        site_id: WpComSiteId(123),
    });
    executor.push(page(&[(1, 10)]));
    old.refresh().await.unwrap();

    *now.lock().expect("clock lock poisoned") += Duration::from_secs(31 * 24 * 60 * 60);
    executor.push(page(&[(3, 12)]));
    let following = service.stream(ReaderStream::Following);
    following.refresh().await.unwrap();

    assert!(shown(&old).await.is_empty());
    assert_eq!(old.info().unwrap().last_refreshed_at, None);
    assert_eq!(service.cached_post(key(1)).unwrap(), None);
    assert_eq!(shown(&following).await, ["3"]);
}

#[rstest]
#[case(DbTable::ReaderStreamItems, true)]
#[case(DbTable::ReaderPosts, true)]
#[case(DbTable::ReaderStreamCards, true)]
#[case(DbTable::ReaderSavedPosts, true)] // Each item says whether it's saved.
#[case(DbTable::PostsEditContext, false)]
fn a_change_to_what_a_stream_shows_is_relevant(#[case] table: DbTable, #[case] relevant: bool) {
    let (stream, _) = following();
    let hook = wp_mobile_cache::UpdateHook {
        action: wp_mobile_cache::HookAction::Insert,
        db_name: "main".to_string(),
        table,
        row_id: 1,
    };
    assert_eq!(stream.is_relevant_update(&hook), relevant);
}

#[tokio::test]
async fn the_delegates_language_is_not_sent() {
    #[derive(Debug)]
    struct French;
    impl WpComLanguageProvider for French {
        fn current_language(&self) -> Option<WPComLanguage> {
            Some(WPComLanguage::French)
        }
    }
    let executor = Arc::new(ScriptedExecutor::default());
    let delegate = WpApiClientDelegate {
        language_provider: Some(Arc::new(French)),
        ..delegate(executor.clone())
    };
    let service = ReaderService::new(delegate, cache(), ACCOUNT, WPComLanguage::English)
        .expect("the service is created");
    executor.push(page(&[(1, 10)]));
    service
        .stream(ReaderStream::Following)
        .refresh()
        .await
        .unwrap();
    assert!(
        executor.sent()[0]
            .url
            .ends_with("?number=20&meta=site%2Cfeed")
    );
}
