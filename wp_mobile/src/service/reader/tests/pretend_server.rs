//! Runs a stream against a server whose posts change at random, and checks that no post is missing.

use super::*;
use async_trait::async_trait;
use std::collections::BTreeSet;
use wp_api::prelude::*;
use wp_api::request::{RequestContext, WpMultipartFormRequest};

/// How a post comes from the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Shown,
    /// The server counts it, and then leaves it out.
    LeftOut,
    /// It has a date that can't be read, but not the one the stream is ordered by.
    Unreadable,
    /// It has no date, so it can't be placed, and doesn't say how far a page reaches.
    Undated,
}

#[derive(Debug, Clone, Copy)]
struct ServerPost {
    id: u64,
    seconds: i64,
    kind: Kind,
}

/// Answers for the Following stream as WordPress.com does: `before` leaves out posts with that very
/// date, and the server looks at 5 posts more than it was asked for, in case it has to leave some out.
#[derive(Debug, Default)]
struct PretendServer {
    posts: Mutex<Vec<ServerPost>>,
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
        posts.sort_by_key(|post| std::cmp::Reverse((post.seconds, post.id)));
        let sent: Vec<Value> = posts
            .iter()
            .filter(|post| before.is_none_or(|before| server_date(post.seconds).0 < before.0))
            .take(number + 5)
            .filter(|post| post.kind != Kind::LeftOut)
            .take(number)
            .map(|post| {
                let mut json = post_json(post.id, 0);
                json["date"] = json!(server_date(post.seconds).0.to_rfc3339());
                if post.kind == Kind::Unreadable {
                    json["modified"] = json!("2026-11-18T11:00:00+91:00");
                }
                if post.kind == Kind::Undated {
                    json["date"] = json!(null);
                }
                json
            })
            .collect();
        Ok(WpNetworkResponse {
            body: json!({ "posts": sent }).to_string().into_bytes(),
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
async fn load_everything(stream: &ReaderStreamCollection, seed: u64) {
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

/// The largest page looks at 45 posts, so a stream seems to end at a longer run of posts that are left
/// out or have no date. This deletes what's past 40 in every run. Showing them instead would put posts
/// where the stream has already loaded, which it can't notice.
fn shorten_long_runs(posts: &mut Vec<ServerPost>) {
    posts.sort_by_key(|post| std::cmp::Reverse((post.seconds, post.id)));
    let mut run = 0;
    posts.retain(|post| {
        run = match post.kind {
            Kind::LeftOut | Kind::Undated => run + 1,
            Kind::Shown | Kind::Unreadable => 0,
        };
        run <= 40
    });
}

/// Posts are added, moved to the top, deleted, left out and made unreadable between calls. Up to 12
/// share a date, and up to 40 in a row are left out or have no date. After a refresh, filling every gap
/// and loading to the end has to give every post the server shows.
#[tokio::test]
async fn no_post_is_missing_once_everything_is_loaded() {
    // `READER_SEEDS=1000..2000` runs other seeds than the usual ones.
    let seeds = std::env::var("READER_SEEDS").unwrap_or("1..41".to_string());
    let (from, to) = seeds.split_once("..").expect("a range of seeds");
    let seed = |text: &str| text.parse::<u64>().expect("a seed is a number");
    for seed in seed(from)..seed(to) {
        let server = Arc::new(PretendServer::default());
        let service = ReaderService::new(delegate(server.clone()), cache(), ACCOUNT)
            .expect("the service is created");
        let stream = service.stream(ReaderStream::Following);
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
                    let count = 1 + random(match kind {
                        Kind::LeftOut => 30,
                        // A page full of them can't be passed.
                        Kind::Undated => 3,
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
                shorten_long_runs(&mut posts);
            }
            let items = stream.load_items().await.expect("the stream is read");
            let gap = items.iter().rfind(|item| item.gap_before);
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
                .all(|pair| pair[0].sort_date.0 >= pair[1].sort_date.0),
            "seed {seed}: the posts are out of order"
        );
    }
}
