# WordPress.com notification endpoints

Every WordPress.com notification endpoint the library has: what it's for, the parameters it sends, what comes back, and the traps a caller must know. `WPCOM_REST_API_CHECKLIST.md` lists the notification endpoints that aren't built yet. To show a list of notes that works offline, use the service in [notification-sync.md](notification-sync.md) instead: it takes care of the traps about hashes, languages and notes that don't come.

The most common task is fetching the newest page of notes, with who each is from:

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
    // Who it's from, for the types that have someone.
    let actor = note.meta.as_ref().and_then(|meta| meta.actor.as_ref());
}
```

In Swift the endpoints are `WPComApiClient.notifications`. In Kotlin they are `client.request { it.notifications().list(params) }`.

Every request needs a token. The endpoints are in `wp_api/src/wp_com/endpoint/notifications_endpoint.rs`, and the note model is in `wp_api/src/wp_com/notifications.rs`.

## Terms

- **Note:** the API's name for a notification. The library's type is `WpComNotification`.
- **Note context:** a summary of who a note is from and the post, site and comment it's about, in the note's `meta`: `actor`, `actor_count`, `summary`, `heading`, `post`, `site` and `parent_comment`. The API sends it only when `include_context` asks for it.
- **Seen time:** a time the server keeps for the account, which apps set to the time of the newest note the user has seen. Responses send it as `last_seen_time`.
- **The bell:** the notifications icon. It's lit while a note is newer than the seen time.
- **Hash:** a number the server keeps for each note. It changes when the server builds the whole note again and something in it changed, which isn't always something the user sees. Comparing hashes shows which notes to fetch again, though it can miss a change: see the traps below.

## Traps

- **A short page of whole notes is not the end.** The API picks the newest notes first, then leaves out the ones it can't show: notes on a site the user can no longer read, notes of a type the user turned off, and notes it fails to build. So a page from `list` can have fewer notes than asked for, or none, while older notes exist. The server also stops early when it runs low on time or memory, and then the page's `incomplete` is `true`. `list_ids` and `list_hashes` don't leave any out, so with `number` at 200 or less, a page from either with fewer notes than asked for is the last.
- **A note that didn't come may come later.** When a page's `incomplete` is `true`, the notes missing from it may be ones the server didn't get to, so ask for them again. If a page comes back `incomplete` with no notes, ask for the notes one at a time, because the server doesn't stop early for a single note. A note that failed to build is left out with nothing to say so, and it may build next time.
- **A note missing from a page may have moved.** A new event, such as another like, gives a note a later time and keeps its ID. A withdrawn like can give it an earlier one. So a note your app stored can still exist when a page that covers its stored time doesn't have it. To find out, call `list_hashes` with the note's ID in `ids`.
- **Fetch a note by an ID from `list`.** `list_ids` and `list_hashes` also list the notes `list` leaves out, and fetching one of those returns no note.
- **To page back, send the oldest dated note's time as `before`.** `before` includes its second, so that note comes back at the top of the next page. When more notes share that second than fit on a page, the next page can be the same page again. Ask for a larger `number`, up to 200, so they fit on one page. A note with no date has a time at the very start of 1970, so it comes last.
- **A hash changes with how the note was built.** The server keeps one hash per note for every client of the account, and stores it when it builds the whole note with its body. Building it with or without the note context can give it a new hash. So fetch notes the same way every time.
- **The same hash doesn't mean that nothing changed.** A new event, such as another like, and marking a note read leave a note's hash as it was until the server builds the whole note again. Until then, the note your app stored is out of date. Two signs of it are a stored time that doesn't fit where the note is in a list, which is newest first, and a note stored as read in a list of unread notes.
- **Send one fixed language.** A request in a different language from the account's previous request, from any client, gives a new hash to every note it matches, up to 200. Without a `locale`, the API uses the client's language, or the account's when the client has none. So send the same language on every request.
- **A note that doesn't exist is an empty success.** Fetching a note that doesn't exist, or that the user can't see, returns a page with no notes, not an error. A note that can't be parsed also leaves `notes` empty, and is listed in `unparsable_notes`.
- **Positions count UTF-16 units.** A range's or medium's `indices` count UTF-16 units, as a Kotlin `String` and an `NSString` do. Ranges can nest, overlap and cover no text, and some end past their text.
- **A note that can't be parsed doesn't fail its page.** It's listed in the page's `unparsable_notes`, with its ID and type when those could be parsed.
- **A write's parameters all go in the body.** The API reads `counts`, `time` and `source` from the body only, and `read/all` refuses a `time` in the address. The client's language, if it has one, still goes in the address.
- **Marking every note read can't be narrowed to a type.** `mark_all_read` takes only a time and `source`, and the API refuses a time more than a day ahead. To mark only some notes, mark them by ID with `mark_read`.
- **The seen time doesn't move back.** The server keeps the later of its seen time and the time sent, unless its seen time is after now. `mark_seen` and `mark_all_read` answer success even when they leave the seen time as it was. Read the `last_seen_time` they return. For `mark_read`, check `updated`, which lists the notes of the request still unread afterwards: 40 at most.
- **The type filter matches names, not types.** The API matches each type against a name it keeps for each note. `like` also brings `comment_like` notes, and some types bring none of their own notes, such as `activitypub_interaction_note`. Check each note's `note_type`.

## `GET /rest/v1.1/notifications`

A page of the user's notes, newest first. The library has four methods for it, which differ in what they return of each note:

| Method | `fields` sent | Response |
|---|---|---|
| `list` | the whole note, with or without its header and body, and with or without its note context | `NotificationsResponse` |
| `list_with_json` | as for `list` | `NotificationsWithJsonResponse` |
| `list_hashes` | `id,note_hash` | `NotificationHashesResponse` |
| `list_ids` | `id` | `NotificationIdsResponse` |

Parameters the library sends in the query, from `NotificationsQuery`:

- `number` (`u32`): How many notes to return: 200 at most. The API returns 9 without it.
- `before` (`WpGmtDateTime`): Only notes from this second or earlier, sent as seconds since 1970.
- `since` (`WpGmtDateTime`): Only notes after this second, sent as seconds since 1970.
- `ids` (`Vec<NotificationId>`): Only these notes, comma-separated.
- `type` (from `types: Vec<NotificationType>`): Notes of these types, comma-separated. The API matches each type against a name it keeps for each note, so a type can bring other types' notes, or miss its own: see the traps above.
- `unread` (`bool`): Only notes the user hasn't read. Sent as `1`, and only when set. With `read` set too, the API lists only unread notes.
- `read` (`bool`): Only notes the user has read. Sent as `1`, and only when set.
- `locale` (`WPComLanguage`): The language to write the notes in.
- `source` (`NotificationsSource`): Which kind of client is asking: `mobile`, `notifications-panel` (WordPress.com's web notifications panel) or `reader-conversations`. The API uses it for its stats only.

The query also has `fields`, which says what to send of each note. `list_hashes` and `list_ids` send the fixed value in the table. For `list` and `list_with_json`, `NotificationsParams` builds it:

- `include_body` adds `header,body`. Without them a page is smaller.
- `include_context` adds `note_context`. It isn't a field. It turns on the note context, which notes of some types carry in `meta`.
- `note_hash` is always added. When a request sends `fields`, the API sends a note's hash only if `fields` lists it.

What comes back: the notes, the notes that couldn't be parsed, and `last_seen_time`. The API sends that time as seconds since 1970, as a number or as text. `list` and `list_with_json` also have `incomplete`, which says whether the server stopped before the end of the page.

`list_with_json` sends the same request as `list`. Each note comes as a `NotificationWithJson`: the parsed `note`, and `json`, the note's JSON object exactly as the API sent it. It's for a cache. To fetch one note this way, send its ID in `ids`: `get` doesn't return the JSON. A cache that keeps the JSON can parse its notes again with a later version of the library, which may read fields this one doesn't.

`NotificationTab` has the tabs of WordPress.com's web notifications panel: All, Unread, Comments, Subscribers and Likes. `NotificationTab::narrow` sets the `types` and `unread` of a query to ask for one tab's notes. The API's type filter can bring notes of other types (see the traps above), so check each note's type against `NotificationTab::types`. Swift and Kotlin don't have `narrow` and `types`. For a tab's name to show, use `localizedText` in Swift and `localizedDescription()` in Kotlin.

Public documentation: not listed in WordPress.com's REST API reference.

## `GET /rest/v1.1/notifications/$note_id`

One note, as a page that has it or has no notes.

Method `get`, response `NotificationsResponse`.

Parameters the library sends in the query, from `NotificationParams`:

- `locale` (`WPComLanguage`): As for the list.
- `source` (`NotificationsSource`): As for the list.
- `fields` (`String`): As for `list`, from `include_body` and `include_context`.

Public documentation: not listed in WordPress.com's REST API reference.

## `POST /rest/v1.1/notifications/read`

Marks notes read or unread. For each note, the server keeps a count of updates the user hasn't read, and the note is read when the count is 0. The request sends an amount for each note, which the server takes off the count: a positive amount lowers it, down to 0, and a negative one raises it, which makes the note unread.

Method `mark_read`, response `NotificationsReadResponse`.

Parameters the library sends in the body, from `NotificationsReadParams`:

- `counts` (from `changes: NotificationReadChanges`): Each note's ID, with `9999` to mark it read or `-1` to mark it unread. Read and unread can be mixed. `NotificationReadChanges` has a `first` change and the `rest`, so it can't be empty. That matters because, given no notes, the API marks nothing and answers with up to 40 of the account's newest unread notes in `updated`, as if they came from the request. In Rust, `NotificationReadChanges::try_from` makes one from a `Vec`, and fails on an empty one.
- `source` (`NotificationsSource`): As for the list.

What comes back: `success`, and `updated`, the notes of the request that are unread afterwards. A note marked read shouldn't be in it, and a note marked unread should. It lists 40 at most, and leaves out notes on sites the user can no longer read.

Public documentation: [`POST /notifications/read`](https://developer.wordpress.com/docs/api/1/post/notifications/read/).

## `POST /rest/v1.1/notifications/read/all`

Marks every note at or before a time read, without listing them. It also moves the seen time to that time, or to now without one, as `mark_seen` does.

Method `mark_all_read`, response `NotificationsReadAllResponse`.

Parameters the library sends in the body, from `NotificationsReadAllParams`:

- `time` (`WpGmtDateTime`): Only notes at or before this second, sent as seconds since 1970. Leaving it out marks every note read. Send the newest note the user saw, so one that arrived since stays unread.
- `source` (`NotificationsSource`): As for the list.

What comes back: `success`, `count`, how many notes were marked, and `last_seen_time`.

Public documentation: [`POST /notifications/read/all`](https://developer.wordpress.com/docs/api/1/post/notifications/read/all/).

## `POST /rest/v1.1/notifications/seen`

Sets the seen time to the time sent, which should be the time of the newest note the user has seen. It marks no note read. The bell goes off once no note is newer than the seen time. The server keeps the later of its seen time and the time sent, unless its seen time is after now, so an earlier time doesn't undo a later one. It counts a time after now as now.

Method `mark_seen`, response `NotificationsSeenResponse`.

Parameters the library sends in the body, from `NotificationsSeenParams`:

- `time` (`WpGmtDateTime`): Sent as seconds since 1970.
- `source` (`NotificationsSource`): As for the list.

What comes back: `success`, and `last_seen_time` as the server now has it.

Public documentation: [`POST /notifications/seen`](https://developer.wordpress.com/docs/api/1/post/notifications/seen/).

## `GET /rest/v1.1/me?fields=has_unseen_notes`

Whether the account has a note newer than the seen time: whether the bell should be lit. Method `me().unseen_notes()`, response `WpComUnseenNotes`. A missing flag is an error, not a clear bell. The server answers from a cached record of the account's newest note and seen time, and answers `false` when that record is missing. So the flag can be `false` while a note newer than the seen time exists.

## Testing against WordPress.com

`wp_com_e2e/src/notifications_tests.rs` checks `list`, `list_hashes`, `list_ids` and `get` against the account of `WP_COM_API_KEY`. Every request is a GET, so nothing is marked read or seen. Run them with `cargo run -q -p wp_com_e2e --bin wp_com_e2e -- notifications`.
