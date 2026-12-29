//! Runs a stream against a server whose posts change at random, and checks that no post is missing.

use super::*;
use async_trait::async_trait;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use wp_api::prelude::*;
use wp_api::request::{RequestContext, WpMultipartFormRequest};

/// How a post comes from the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Shown,
    /// The server counts it, and then leaves it out.
    LeftOut,
    /// It has a date that can't be read, but not the one the stream is ordered by.
    Unreadable,
    /// It has no date, so it can't be placed, and doesn't say how far a page reaches.
    Undated,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ServerPost {
    pub(super) id: u64,
    /// The date the stream is ordered by.
    pub(super) seconds: i64,
    pub(super) kind: Kind,
}

/// Answers for one stream as WordPress.com does. `before` leaves out posts with that very date. The
/// streams differ in which date orders them, in how many posts the server looks at in case it has to
/// leave some out, and in what `date_range` says.
#[derive(Debug)]
pub(super) struct PretendServer {
    stream: ReaderStream,
    pub(super) posts: Mutex<Vec<ServerPost>>,
    /// How many requests it has answered. Some streams can order the posts with one date differently
    /// for each.
    requests: AtomicU64,
}

impl PretendServer {
    pub(super) fn new(stream: ReaderStream) -> Self {
        Self {
            stream,
            posts: Mutex::default(),
            requests: AtomicU64::new(0),
        }
    }

    /// How many posts the server looks at to find `number` it can show.
    fn looked_at(&self, number: usize) -> usize {
        match self.stream {
            ReaderStream::Following | ReaderStream::Liked => number + 5,
            _ => number,
        }
    }

    /// The most posts in a row that can be left out or have no date before the stream seems to end:
    /// one fewer than the largest page looks at. Freshly Pressed says how far a page reaches even when
    /// it leaves out all of its posts, so a call can pass more. 100 is fewer than the 160 posts that a
    /// call's 8 requests look at.
    fn longest_run(&self) -> usize {
        match self.stream {
            ReaderStream::FreshlyPressed => 100,
            _ => self.looked_at(40) - 1,
        }
    }

    fn json(&self, post: &ServerPost) -> Value {
        let mut json = post_json(post.id, 0);
        let date = match post.kind {
            Kind::Undated => json!(null),
            _ => sent_date(post.seconds),
        };
        // When the post was published says nothing about when it was liked or featured.
        let published = sent_date((post.id * 7919 % 2000) as i64 - 1000);
        match self.stream {
            ReaderStream::Liked => {
                json["date"] = published;
                json["date_liked"] = date;
            }
            ReaderStream::FreshlyPressed => {
                json["date"] = published;
                json["editorial"] = json!({ "displayed_on": date });
            }
            _ => json["date"] = date,
        }
        if post.kind == Kind::Unreadable {
            json["modified"] = json!("2026-11-18T11:00:00+91:00");
        }
        json
    }

    /// `looked_at` are the posts the server found, and `sent` the ones of them that it can show.
    fn date_range(&self, looked_at: &[ServerPost], sent: &[ServerPost]) -> Option<Value> {
        let posts = match self.stream {
            ReaderStream::Site { .. } => return None,
            ReaderStream::FreshlyPressed => looked_at,
            _ => sent,
        };
        // Freshly Pressed has a date for each of its picks, whatever became of the post.
        let has_date = |post: &ServerPost| {
            post.kind != Kind::Undated || self.stream == ReaderStream::FreshlyPressed
        };
        let date = |post: Option<&ServerPost>| match post {
            Some(post) if !has_date(post) => json!(null),
            Some(post) => sent_date(post.seconds),
            None => json!(""),
        };
        Some(json!({ "before": date(posts.first()), "after": date(posts.last()) }))
    }
}

fn sent_date(seconds: i64) -> Value {
    json!(server_date(seconds).0.to_rfc3339())
}

fn server_date(seconds: i64) -> WpGmtDateTime {
    let start: WpGmtDateTime = "2026-01-01T00:00:00Z".parse().expect("the date is valid");
    WpGmtDateTime(start.0 + chrono::Duration::seconds(seconds))
}

#[async_trait]
impl RequestExecutor for PretendServer {
    async fn execute(
        &self,
        request: Arc<WpNetworkRequest>,
    ) -> Result<WpNetworkResponse, RequestExecutionError> {
        let url = url::Url::parse(&request.url().0).expect("the URL is valid");
        let value = |name: &str| {
            url.query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.to_string())
        };
        let number: usize = value("number")
            .and_then(|number| number.parse().ok())
            .expect("a number of posts is asked for");
        let before: Option<WpGmtDateTime> =
            value("before").map(|before| before.parse().expect("the date is valid"));

        let mut posts = self.posts.lock().expect("posts lock poisoned").clone();
        let request_count = self.requests.fetch_add(1, Ordering::SeqCst);
        posts.sort_by_key(|post| {
            // Freshly Pressed and the feed of a WordPress.com site don't say which of the posts with one
            // date comes first, so it can change.
            let order = match self.stream {
                ReaderStream::FreshlyPressed | ReaderStream::Feed { .. } => {
                    (post.id ^ request_count).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                }
                _ => post.id,
            };
            std::cmp::Reverse((post.seconds, order))
        });
        posts.retain(|post| before.is_none_or(|before| server_date(post.seconds).0 < before.0));
        posts.truncate(self.looked_at(number));
        let mut sent = posts.clone();
        sent.retain(|post| post.kind != Kind::LeftOut);
        sent.truncate(number);

        let mut body = json!({
            "posts": sent.iter().map(|post| self.json(post)).collect::<Vec<_>>(),
        });
        if let Some(range) = self.date_range(&posts, &sent) {
            body["date_range"] = range;
        }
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

/// Loads every gap and everything older.
pub(super) async fn load_everything(stream: &ReaderStreamCollection, seed: u64) {
    for _ in 0..200 {
        let items = stream.load_items().await.expect("the stream is read");
        if let Some(below) = items.iter().find(|item| item.gap_before) {
            stream.fill_gap(below.post.key.clone()).await.unwrap();
        } else if stream.info().unwrap().has_more != Some(false) {
            stream.load_more().await.unwrap();
        } else {
            return;
        }
    }
    panic!("seed {seed}: the stream never ends");
}

/// A stream seems to end at a run of posts that are left out or have no date, when it's longer than
/// `longest`. This deletes what's past that in every run. Showing them instead would put posts where the
/// stream has already loaded, which it can't notice.
fn shorten_long_runs(posts: &mut Vec<ServerPost>, longest: usize) {
    posts.sort_by_key(|post| std::cmp::Reverse((post.seconds, post.id)));
    let mut run = 0;
    posts.retain(|post| {
        run = match post.kind {
            Kind::LeftOut | Kind::Undated => run + 1,
            Kind::Shown | Kind::Unreadable => 0,
        };
        run <= longest
    });
}

/// Posts are added, moved to the top, deleted, left out and made unreadable between calls. Up to 35
/// posts that can be shown share a date. After a refresh, filling every gap and loading to the end has
/// to give every post the server shows. Another refresh then brings no new posts and leaves no gaps. None
/// of the calls made while the posts change sends more than 8 requests.
#[rstest]
#[case::following(ReaderStream::Following)]
#[case::liked(ReaderStream::Liked)]
#[case::freshly_pressed(ReaderStream::FreshlyPressed)]
#[case::site(ReaderStream::Site { site_id: WpComSiteId(123) })]
#[case::feed(ReaderStream::Feed { feed_id: ReaderFeedId(34) })]
#[tokio::test]
async fn no_post_is_missing_once_everything_is_loaded(#[case] stream: ReaderStream) {
    // `READER_SEEDS=1000..2000` runs other seeds than the usual ones.
    let seeds = std::env::var("READER_SEEDS").unwrap_or("1..41".to_string());
    let (from, to) = seeds.split_once("..").expect("a range of seeds");
    let seed = |text: &str| text.parse::<u64>().expect("a seed is a number");
    for seed in seed(from)..seed(to) {
        let server = Arc::new(PretendServer::new(stream.clone()));
        let service = ReaderService::new(
            delegate(server.clone()),
            cache(),
            ACCOUNT,
            WPComLanguage::English,
        )
        .expect("the service is created");
        let stream = service.stream(stream.clone());
        let requests = || server.requests.load(Ordering::SeqCst);
        // xorshift, so that a seed always gives the same run.
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut random = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below as u64) as usize
        };
        let mut seconds = 0;
        let mut last_id = 0;

        for _ in 0..12 {
            {
                let mut posts = server.posts.lock().expect("posts lock poisoned");
                seconds += 1;
                for _ in 0..random(4) {
                    let kind = match random(8) {
                        0 => Kind::LeftOut,
                        1 => Kind::Unreadable,
                        2 => Kind::Undated,
                        _ => Kind::Shown,
                    };
                    // A batch with one date, or one of posts that come one after another.
                    let same_date = random(2) == 0;
                    let is_large = random(6) == 0;
                    let count = 1 + random(match kind {
                        Kind::LeftOut if is_large => server.longest_run(),
                        Kind::LeftOut => 30,
                        // A page full of them can't be passed.
                        Kind::Undated => 3,
                        // More than the largest page has, so a page can have no post to show.
                        Kind::Unreadable if is_large => 60,
                        // More than the 20 posts of a page can have one date.
                        Kind::Shown if is_large => 35,
                        Kind::Shown | Kind::Unreadable => 12,
                    });
                    for _ in 0..count {
                        if !same_date {
                            seconds += 1;
                        }
                        let id = if !posts.is_empty() && random(4) == 0 {
                            let moved = random(posts.len());
                            posts.remove(moved).id
                        } else {
                            last_id += 1;
                            last_id
                        };
                        // Some of a batch can be left out, so a page of one date isn't always full.
                        let kind = if random(6) == 0 { Kind::LeftOut } else { kind };
                        posts.push(ServerPost { id, seconds, kind });
                    }
                    // A shown post between two batches.
                    seconds += 1;
                    last_id += 1;
                    posts.push(ServerPost {
                        id: last_id,
                        seconds,
                        kind: Kind::Shown,
                    });
                    seconds += 1;
                }
                if posts.len() > 3 && random(3) == 0 {
                    let deleted = random(posts.len());
                    posts.remove(deleted);
                }
                shorten_long_runs(&mut posts, server.longest_run());
            }
            let items = stream.load_items().await.expect("the stream is read");
            let gap = items.iter().rfind(|item| item.gap_before);
            let sent = requests();
            match (random(4), gap) {
                (0, Some(below)) => {
                    stream.fill_gap(below.post.key.clone()).await.unwrap();
                }
                (1, _) => {
                    stream.load_more().await.unwrap();
                }
                _ => {
                    stream.refresh().await.unwrap();
                }
            }
            assert!(
                requests() - sent <= 8,
                "seed {seed}: a call sent too many requests"
            );
        }

        stream.refresh().await.unwrap();
        load_everything(&stream, seed).await;
        let items = stream.load_items().await.expect("the stream is read");
        let has: BTreeSet<u64> = items.iter().map(|item| item.post.identity.id).collect();
        let posts = server.posts.lock().expect("posts lock poisoned").clone();
        let missing: Vec<_> = posts
            .iter()
            .filter(|post| post.kind == Kind::Shown && !has.contains(&post.id))
            .collect();
        assert!(missing.is_empty(), "seed {seed}: {missing:?}");
        assert!(
            items
                .windows(2)
                .all(|pair| pair[0].sort_date.map(|date| date.0)
                    >= pair[1].sort_date.map(|date| date.0)),
            "seed {seed}: the posts are out of order"
        );

        // Nothing changed on the server, so a refresh finds nothing missing.
        let refreshed = stream.refresh().await.unwrap();
        assert_eq!(refreshed.new_post_count, 0, "seed {seed}");
        let after = stream.load_items().await.expect("the stream is read");
        assert!(after.iter().all(|item| !item.gap_before), "seed {seed}");
        assert_eq!(refreshed.has_more, after.len() < items.len(), "seed {seed}");
    }
}
