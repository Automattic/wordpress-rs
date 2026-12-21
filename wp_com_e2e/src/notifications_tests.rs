//! The user's notifications, read only: nothing here marks a note read or seen.
//!
//! CI runs these with an account that may have few notes or none, while new ones can arrive
//! between two requests. So each trial checks only what the API promises, never what the account
//! holds, and a trial that needs a note and finds none passes and says so.
//!
//! The notes are a real account's, so no trial prints anything from a note but its type.
//!
//! The server stores a note's hash when it builds the note with its body, and the hash changes
//! with how it was built. So every trial that gets notes back with their bodies also asks for the
//! note context, and no request sends a `locale`: the trials build each note one way.

use libtest_mimic::{Failed, Trial};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use wp_api::wp_com::notifications::{
    NotificationId, NotificationLayoutContent, NotificationLayoutFallback, NotificationParams,
    NotificationType, NotificationsParams, NotificationsQuery, NotificationsResponse,
    UnparsableNotification, WpComNotification, notification_block_styled_paragraphs,
    notification_layout, notification_text_styled_paragraphs,
};

use crate::context::TestContext;

/// Notes per page: enough to see several types, few enough to stay quick.
const PAGE_SIZE: u32 = 20;

/// Fails when the page lists a note the library couldn't parse, naming only its type and why.
fn no_unparsable(unparsable: &[UnparsableNotification]) -> Result<(), Failed> {
    match unparsable.first() {
        None => Ok(()),
        Some(note) => Err(format!(
            "{} note(s) couldn't be parsed. The first is of type `{}`: {}",
            unparsable.len(),
            note.note_type.as_deref().unwrap_or("(no type)"),
            note.error
        )
        .into()),
    }
}

fn note_type(note: &WpComNotification) -> &str {
    note.note_type.as_str()
}

/// A note within the first day of 1970: the API sends a note with no date at the very start of
/// 1970.
fn undated(note: &WpComNotification) -> bool {
    note.timestamp.0.timestamp() < 86_400
}

async fn list(
    ctx: &TestContext,
    query: NotificationsQuery,
    include_body: bool,
    include_context: bool,
) -> Result<NotificationsResponse, Failed> {
    let page = ctx
        .client
        .notifications()
        .list(&NotificationsParams {
            query,
            include_body,
            include_context,
        })
        .await
        .map_err(|e| e.to_string())?
        .data;
    no_unparsable(&page.unparsable_notes)?;
    Ok(page)
}

fn first_page() -> NotificationsQuery {
    NotificationsQuery {
        number: Some(PAGE_SIZE),
        ..Default::default()
    }
}

/// Counts of note types, for a trial's output.
fn types(notes: &[WpComNotification]) -> BTreeMap<&str, usize> {
    let mut types = BTreeMap::new();
    for note in notes {
        *types.entry(note_type(note)).or_default() += 1;
    }
    types
}

pub fn tests(ctx: Arc<TestContext>) -> Vec<Trial> {
    vec![
        Trial::test("notifications::list_whole_notes", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    let page = list(&ctx, first_page(), true, true).await?;
                    if page.notes.len() > PAGE_SIZE as usize {
                        return Err(
                            format!("{} notes on a page of {PAGE_SIZE}", page.notes.len()).into(),
                        );
                    }
                    let ids: HashSet<_> = page.notes.iter().map(|note| note.id).collect();
                    if ids.len() != page.notes.len() {
                        return Err("A note is on the page twice".into());
                    }
                    // Newest first, compared among the dated notes only.
                    let dated: Vec<_> = page
                        .notes
                        .iter()
                        .filter(|note| !undated(note))
                        .map(|note| note.timestamp)
                        .collect();
                    if dated.windows(2).any(|pair| pair[0].0 < pair[1].0) {
                        return Err("The notes aren't newest first".into());
                    }
                    if !page.notes.is_empty() && page.notes.iter().all(|note| note.body.is_empty())
                    {
                        return Err("No note on the page has a body".into());
                    }
                    let with_context = page
                        .notes
                        .iter()
                        .filter(|note| note.meta.as_ref().is_some_and(|meta| meta.actor.is_some()))
                        .count();
                    println!(
                        "{} notes, {with_context} with someone they're from: {:?}",
                        page.notes.len(),
                        types(&page.notes)
                    );
                    Ok(())
                })
            }
        }),
        Trial::test("notifications::list_without_body_or_context", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    let page = list(&ctx, first_page(), false, false).await?;
                    for note in &page.notes {
                        if !note.header.is_empty() || !note.body.is_empty() {
                            return Err(format!(
                                "A `{}` note has a header or body that wasn't asked for",
                                note_type(note)
                            )
                            .into());
                        }
                        let meta = note.meta.as_ref();
                        let context = meta.is_some_and(|meta| {
                            meta.actor.is_some()
                                || meta.summary.is_some()
                                || meta.post.is_some()
                                || meta.site.is_some()
                                || meta.parent_comment.is_some()
                        });
                        if context {
                            return Err(format!(
                                "A `{}` note has note context that wasn't asked for",
                                note_type(note)
                            )
                            .into());
                        }
                    }
                    println!("{} notes", page.notes.len());
                    Ok(())
                })
            }
        }),
        Trial::test("notifications::list_hashes", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    let page = ctx
                        .client
                        .notifications()
                        .list_hashes(&first_page())
                        .await
                        .map_err(|e| e.to_string())?
                        .data;
                    no_unparsable(&page.unparsable_notes)?;
                    let ids: HashSet<_> = page.notes.iter().map(|note| note.id).collect();
                    if ids.len() != page.notes.len() {
                        return Err("A note is on the page twice".into());
                    }
                    println!("{} notes", page.notes.len());
                    Ok(())
                })
            }
        }),
        Trial::test("notifications::list_ids", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    let page = ctx
                        .client
                        .notifications()
                        .list_ids(&first_page())
                        .await
                        .map_err(|e| e.to_string())?
                        .data;
                    no_unparsable(&page.unparsable_notes)?;
                    if page.ids.len() > PAGE_SIZE as usize {
                        return Err(
                            format!("{} IDs on a page of {PAGE_SIZE}", page.ids.len()).into()
                        );
                    }
                    let ids: HashSet<_> = page.ids.iter().collect();
                    if ids.len() != page.ids.len() {
                        return Err("An ID is on the page twice".into());
                    }
                    println!("{} IDs", page.ids.len());
                    Ok(())
                })
            }
        }),
        Trial::test("notifications::get_one", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    // Taken from whole notes: a list of IDs also has the notes the API leaves
                    // out of whole notes because it can't show them.
                    let newest = list(&ctx, first_page(), false, false).await?;
                    let Some(id) = newest.notes.first().map(|note| &note.id) else {
                        println!("The account has no notes, so there's none to fetch");
                        return Ok(());
                    };
                    let params = NotificationParams {
                        include_context: true,
                        ..Default::default()
                    };
                    let page = ctx
                        .client
                        .notifications()
                        .get(id, &params)
                        .await
                        .map_err(|e| e.to_string())?
                        .data;
                    no_unparsable(&page.unparsable_notes)?;
                    match page.notes.as_slice() {
                        [note] if note.id == *id => {
                            println!("Fetched a `{}` note", note_type(note));
                            Ok(())
                        }
                        notes => Err(format!(
                            "Expected the note asked for alone, got {} notes",
                            notes.len()
                        )
                        .into()),
                    }
                })
            }
        }),
        Trial::test("notifications::get_one_that_does_not_exist", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    // An ID the account's notes are very unlikely to have.
                    let id = NotificationId(999_999_999_999_999);
                    let page = ctx
                        .client
                        .notifications()
                        .get(&id, &NotificationParams::default())
                        .await
                        .map_err(|e| e.to_string())?
                        .data;
                    if !page.notes.is_empty() || !page.unparsable_notes.is_empty() {
                        return Err("A note that doesn't exist came back".into());
                    }
                    Ok(())
                })
            }
        }),
        Trial::test("notifications::paging_with_before", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    const SMALL_PAGE: u32 = 5;
                    let query = NotificationsQuery {
                        number: Some(SMALL_PAGE),
                        ..Default::default()
                    };
                    let first = list(&ctx, query.clone(), false, false).await?;
                    let oldest = first
                        .notes
                        .iter()
                        .filter(|note| !undated(note))
                        .min_by_key(|note| note.timestamp.0);
                    let Some(oldest) = oldest else {
                        println!("The account has no dated notes, so there's nothing to page");
                        return Ok(());
                    };
                    let before = oldest.timestamp;
                    let next = list(
                        &ctx,
                        NotificationsQuery {
                            before: Some(before),
                            ..query
                        },
                        false,
                        false,
                    )
                    .await?;
                    if let Some(newer) = next
                        .notes
                        .iter()
                        .find(|note| !undated(note) && note.timestamp.0 > before.0)
                    {
                        return Err(format!(
                            "A `{}` note newer than `before` came back",
                            note_type(newer)
                        )
                        .into());
                    }
                    // `before` includes its second, so the oldest note comes back, unless more
                    // notes share that second than fit on the page.
                    let all_in_that_second = next.notes.len() == SMALL_PAGE as usize
                        && next.notes.iter().all(|note| note.timestamp == before);
                    if !all_in_that_second && !next.notes.iter().any(|note| note.id == oldest.id) {
                        return Err(
                            "The oldest note of the first page isn't on the next page".into()
                        );
                    }
                    let older = next
                        .notes
                        .iter()
                        .filter(|note| note.timestamp.0 < before.0)
                        .count();
                    println!(
                        "The next page has {} notes, {older} of them older than the first page",
                        next.notes.len()
                    );
                    Ok(())
                })
            }
        }),
        Trial::test("notifications::unread_and_read_filters", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    for unread in [true, false] {
                        let query = NotificationsQuery {
                            unread,
                            read: !unread,
                            ..first_page()
                        };
                        let page = list(&ctx, query, false, false).await?;
                        if let Some(note) = page.notes.iter().find(|note| note.read == unread) {
                            let (filter, state) = if unread {
                                ("unread", "read")
                            } else {
                                ("read", "unread")
                            };
                            return Err(format!(
                                "The `{filter}` filter returned a {state} `{}` note",
                                note_type(note)
                            )
                            .into());
                        }
                        let filter = if unread { "unread" } else { "read" };
                        println!("{} {filter} notes", page.notes.len());
                    }
                    Ok(())
                })
            }
        }),
        Trial::test("notifications::type_filter", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    // The API matches a type against a name it keeps for each note. These types
                    // match the names of their own notes. Some types miss their own notes, such
                    // as `activitypub_followed_note`, and some bring other types' notes, such as
                    // `like` bringing `comment_like` notes.
                    let matched_by_name = [
                        NotificationType::Like,
                        NotificationType::CommentLike,
                        NotificationType::Follow,
                        NotificationType::Reblog,
                    ];
                    let first = list(&ctx, first_page(), false, false).await?;
                    let Some(wanted) = first
                        .notes
                        .iter()
                        .map(|note| note.note_type.clone())
                        .find(|note_type| matched_by_name.contains(note_type))
                    else {
                        println!("The first page has no note of a type the filter matches by name");
                        return Ok(());
                    };
                    let query = NotificationsQuery {
                        types: vec![wanted.clone()],
                        ..first_page()
                    };
                    let page = list(&ctx, query, false, false).await?;
                    let matching = page
                        .notes
                        .iter()
                        .filter(|note| note.note_type == wanted)
                        .count();
                    if matching == 0 {
                        return Err(format!("No `{}` notes came back", wanted.as_str()).into());
                    }
                    println!(
                        "{} notes, {matching} of them `{}`: {:?}",
                        page.notes.len(),
                        wanted.as_str(),
                        types(&page.notes)
                    );
                    Ok(())
                })
            }
        }),
        Trial::test("notifications::layouts_and_paragraphs", {
            let ctx = Arc::clone(&ctx);
            move || {
                ctx.runtime.block_on(async {
                    // Builds every note's layout and paragraphs from real notes. A panic fails
                    // the trial. What each type got is printed, since which layout a note gets
                    // depends on what the account holds.
                    let page = list(&ctx, first_page(), true, true).await?;
                    let mut layouts: BTreeMap<String, usize> = BTreeMap::new();
                    let mut paragraphs = 0;
                    for note in &page.notes {
                        let layout = notification_layout(note);
                        let content = match layout.content {
                            NotificationLayoutContent::Comment { .. } => "comment",
                            NotificationLayoutContent::Reactions { .. } => "reactions",
                            NotificationLayoutContent::Follow { .. } => "follow",
                            NotificationLayoutContent::NewPost { .. } => "new post",
                            NotificationLayoutContent::Notice { .. } => "notice",
                        };
                        let fallback = match layout.fallback {
                            Some(NotificationLayoutFallback::NoContext) => " (no context)",
                            Some(NotificationLayoutFallback::NoLayoutForType) => " (no layout)",
                            None => "",
                        };
                        *layouts
                            .entry(format!("{}: {content}{fallback}", note_type(note)))
                            .or_default() += 1;
                        paragraphs += note
                            .subject
                            .iter()
                            .chain(&note.header)
                            .map(|text| notification_text_styled_paragraphs(text).len())
                            .sum::<usize>()
                            + note
                                .body
                                .iter()
                                .map(|block| notification_block_styled_paragraphs(block).len())
                                .sum::<usize>();
                    }
                    println!(
                        "{} notes, {paragraphs} paragraphs, layouts {layouts:?}",
                        page.notes.len()
                    );
                    Ok(())
                })
            }
        }),
    ]
}
