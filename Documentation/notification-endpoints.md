# WordPress.com notification endpoints

Every WordPress.com notification endpoint the library has: what it's for, the parameters it sends, what comes back, and the traps a caller must know. `WPCOM_REST_API_CHECKLIST.md` lists the notification endpoints that aren't built yet.

The most common task is fetching the newest page of notes with their note context:

```rust
let page = client
    .notifications()
    .list(&NotificationsParams {
        query: NotificationsQuery {
            number: Some(50),
            ..Default::default()
        },
        include_body: true,
        include_context: true,
    })
    .await?
    .data;
for note in &page.notes {
    // Show `note`.
}
```

In Swift the endpoints are `WPComApiClient.notifications`. In Kotlin they are `client.request { it.notifications().list(params) }`.

Every request needs a token. The endpoints are in `wp_api/src/wp_com/endpoint/notifications_endpoint.rs`, and the note model is in `wp_api/src/wp_com/notifications.rs`.

## Traps

- **A short page is not the end.** A page can have fewer notes than asked for, or none, while older notes exist. The API leaves out notes it can't show, and a page that left some out can be short. To page back, send the oldest note's time as `before`.
- **A list of IDs or hashes has notes a list of whole notes leaves out.** The notes the API can't show are left out of whole notes, but `list_ids` and `list_hashes` still list them. Take an ID to fetch from a list of whole notes.
- **`before` includes its second**, so the oldest note of one page comes back at the top of the next.
- **A hash changes with how the note was built.** A note's hash changes when anything in it changes, including that it was read. The server keeps one hash per note for every client of the account, and stores it when it builds the whole note with its body. Building it with or without the note context, or in another language, gives it a new hash.
- **Send one fixed language.** A request in a different `locale` from the one before it gives a new hash to every note it lists, so send the same `locale` on every request.
- **A note that doesn't exist is an empty success.** Fetching a note that doesn't exist, or that the user can't see, returns a page with no notes, not an error.
- **A time at the very start of 1970 means no date.** Some notes have no date of their own, and come with a time on 1 January 1970.
- **Positions count UTF-16 units.** A range's or medium's `indices` count UTF-16 units, as a Kotlin `String` and an `NSString` do. Ranges can nest, overlap and cover no text, and some end past their text.
- **Note context is asked for, not sent.** Without `include_context`, a note's `meta` has no actor, summary, post, site or parent comment.
- **A note that can't be parsed doesn't fail its page.** It's listed in the page's `unparsable_notes`.
- **A write's parameters all go in the body.** The API reads `counts`, `time` and `source` from the body only, and `read/all` refuses a `time` in the address. The client's language, if it has one, still goes in the address.
- **Marking every note read can't be narrowed to a type.** `read/all` takes only a time and `source`, and refuses a time more than a day ahead. To mark only some notes, mark them by ID with `read`.
- **A success isn't always the change.** `seen` and `read/all` answer success without moving the seen time back, so read the `last_seen_time` they return. For `read`, check which notes `updated` lists as unread afterwards: it lists 40 at most.
- **The type filter matches names, not types.** The API matches each type against a name it keeps for each note. `like` also brings `comment_like` notes, and some types bring none of their own notes, such as `activitypub_interaction_note`. Check each note's `note_type`.

## `GET /rest/v1.1/notifications`

A page of the user's notes, newest first. The library has three requests for it, which differ in what they send of each note:

| Request | `fields` sent | Response |
|---|---|---|
| `NotificationsRequest::List` | the whole note, with or without its header and body, and with or without its note context | `NotificationsResponse` |
| `NotificationsRequest::ListHashes` | `id,note_hash` | `NotificationHashesResponse` |
| `NotificationsRequest::ListIds` | `id` | `NotificationIdsResponse` |

Parameters the library sends, in the query (`NotificationsQuery`):

- `number` (`u32`): How many notes to return: 200 at most. The API returns 9 without it.
- `before` (`WpGmtDateTime`): Only notes from this second or earlier, sent as seconds since 1970.
- `since` (`WpGmtDateTime`): Only notes after this second, sent as seconds since 1970.
- `ids` (`Vec<NotificationId>`): Only these notes, comma-separated.
- `type` (`Vec<NotificationType>`): Notes of these types, comma-separated. The API matches each type against a name it keeps for each note, so a type can bring other types' notes, or miss its own: see the traps above.
- `unread` (`bool`): Only notes the user hasn't read. Sent as `1`, and only when set. With `read` set too, the API lists only unread notes.
- `read` (`bool`): Only notes the user has read. Sent as `1`, and only when set.
- `locale` (`WPComLanguage`): The language to write the notes in.
- `source` (`NotificationsSource`): Which kind of client is asking: `mobile`, `notifications-panel` or `reader-conversations`. Used for the API's stats only.
- `fields` (`String`): What to send of each note. `NotificationsParams` sets it for whole notes:
  - `include_body` adds `header,body`. Without them a page is much smaller.
  - `include_context` adds `note_context`, which isn't a field: it turns on the note context in each note's `meta`.
  - `note_hash` is always asked for. Like `note_context`, it's sent only when asked for.

What comes back: the notes, the notes that couldn't be parsed, and `last_seen_time`, when the user last looked at their notifications. The API sends that time as seconds since 1970, as a number or as text.

Public documentation: not listed in WordPress.com's REST API reference.

## `GET /rest/v1.1/notifications/$note_id`

One note, as a page that has it or has no notes.

Request `NotificationsRequest::Get`, response `NotificationsResponse`.

Parameters the library sends, in the query (`NotificationParams`):

- `locale` (`WPComLanguage`): As for the list.
- `source` (`NotificationsSource`): As for the list.
- `fields` (`String`): As for the list's whole notes, from `include_body` and `include_context`.

Public documentation: not listed in WordPress.com's REST API reference.

## `POST /rest/v1.1/notifications/read`

Marks notes read or unread. A note's read state is a count of unread updates the server keeps: a positive amount lowers it, down to read, and a negative amount raises it, which makes the note unread.

Request `NotificationsRequest::MarkRead`, response `NotificationsReadResponse`.

Parameters the library sends, in the body (`NotificationsReadParams`):

- `counts` (from `changes: Vec<NotificationReadChange>`): Each note's ID, with `9999` to mark it read or `-1` to mark it unread. The server lowers a note's count of unread updates by a positive amount, down to none. Read and unread can be mixed.
- `source` (`NotificationsSource`): As for the list.

What comes back: `success`, and `updated`, the notes of the request that are unread afterwards: 40 at most, without notes on sites the user can no longer read.

Public documentation: [`POST /notifications/read`](https://developer.wordpress.com/docs/api/1/post/notifications/read/).

## `POST /rest/v1.1/notifications/read/all`

Marks every note at or before a time read, without listing them. It also moves the time the user last saw their notifications to that time, or to now without one, as `seen` does.

Request `NotificationsRequest::MarkAllRead`, response `NotificationsReadAllResponse`.

Parameters the library sends, in the body (`NotificationsReadAllParams`):

- `time` (`WpGmtDateTime`): Only notes at or before this second, sent as seconds since 1970. Leaving it out marks every note read. Send the newest note the user saw, so one that arrived since stays unread.
- `source` (`NotificationsSource`): As for the list.

What comes back: `success`, `count`, how many notes were marked, and `last_seen_time`.

Public documentation: [`POST /notifications/read/all`](https://developer.wordpress.com/docs/api/1/post/notifications/read/all/).

## `POST /rest/v1.1/notifications/seen`

Records the time of the newest note the user has seen. The bell goes off once no note is newer than that time. It can't be undone: the server keeps the latest time it was given, and counts a time after now as now.

Request `NotificationsRequest::MarkSeen`, response `NotificationsSeenResponse`.

Parameters the library sends, in the body (`NotificationsSeenParams`):

- `time` (`WpGmtDateTime`): Sent as seconds since 1970.
- `source` (`NotificationsSource`): As for the list.

What comes back: `success`, and `last_seen_time` as the server now has it.

Public documentation: [`POST /notifications/seen`](https://developer.wordpress.com/docs/api/1/post/notifications/seen/).

## `GET /rest/v1.1/me?fields=has_unseen_notes`

Whether the account has a note newer than the last seen time: the flag that lights the notifications bell. Request `MeRequest::UnseenNotes`, response `WpComUnseenNotes`. A missing flag is an error, not a clear bell. The server answers `false` when it has no data on the account's newest note, so the flag can lag behind a new note.

## Testing against WordPress.com

`wp_com_e2e/src/notifications_tests.rs` checks the GET endpoints against the account of `WP_COM_API_KEY`. Every request is a GET, so nothing is marked read or seen. Run them with `cargo run -q -p wp_com_e2e --bin wp_com_e2e -- notifications`.
