# Syncing WordPress.com notifications

`NotificationService` keeps a WordPress.com account's notifications (the API calls them notes) in the cache and brings them up to date. Use it when an app shows a list of notes. The requests it sends are described in [notification-endpoints.md](notification-endpoints.md).

Showing a tab takes two calls: read what's stored, then sync.

```swift
let service = try client.makeNotificationService(cache: cache, userID: account.userID, language: .english)

let stored = try service.cachedNotes(tab: .all)   // show these at once
_ = try await service.sync(tab: .all)             // then bring them up to date
```

In Kotlin it's `client.makeNotificationService(cache, userId, language)`, and in Rust `NotificationService::new(delegate, cache, user_id, language)`. The cache's migrations must have run. Create one service per account and share it.

## What to call, and when

- **`cached_notes(tab)`** returns the stored notes that a tab shows, newest first. It works offline.
- **`is_relevant_update(hook)`** says whether a change to the cache can change that list. When it's true, call `cached_notes` again. A sync that gets every note as it's already stored causes no such change.
- **`sync(tab)`** brings the newest notes of a tab up to date. Call it when the user opens the tab, and when they ask for a refresh.
- **`refresh_note(id)`** downloads one note, for an app that heard it's new or changed, such as from a push notification.
- **`remove_note(id)`** deletes a note from the cache, for an app that heard it was deleted.
- **`set_language(language)`** changes the language the notes are written in. Sync the tab that's showing after it.
- **`info()`** says how many notes are stored, how many couldn't be, and when the All tab was last synced.
- **`WpApiCache::remove_wordpress_com_account`** deletes everything stored for the account. Call it when the user signs out. The service can't store anything after that, so create a new one when they sign in again.

## How up to date a tab is after a sync

| Notes of the tab | After a sync |
|---|---|
| The newest 20 | As the server has them, except notes that don't come (see below). |
| The next 80 | All there, with the same exception. A note that was read or got a like can show that later. |
| Older ones | As they were. Some can be absent: see below. |

A sync looks at the newest 100 only. When more than 100 notes arrived since the tab's last sync, the ones between those 100 and the notes stored before aren't in the cache, and `cached_notes` doesn't show that they're absent. Syncing another tab can leave the All tab with holes too, because it shows the older notes that the other tab stored, without the ones between them.

The newest 20 are the ones the server lists for the tab. For Likes and Subscribers, that can include a few notes of other types, which the tab doesn't show.

Every sync downloads the newest 20 again, because the server doesn't always say that a note changed. It keeps a hash for each note, and a new like, or marking the note read, doesn't change the hash until the server builds the note again. For the next 80, the service downloads the notes whose hash changed, and the ones that the list itself shows are out of date, such as a note that isn't where its time puts it.

So a sync sends at least two requests, at the same time, and one of them brings up to 20 whole notes. It sends more when there are other notes to download or to ask about. Keep that in mind before calling it on a short timer.

## Notes that don't come

The API leaves out a note that it fails to build, and doesn't say so. It does the same for a note that the user can't see any more, such as one on a site they left.

- **A stored note that stops coming** stays for a day, and every sync that lists it asks for it again. So a passing failure on the server doesn't take a note out of the list. A note that the user can't see any more stays for that day too.
- **A note that was never stored** isn't shown. The service asks for it again after a day, or sooner when its hash changes.
- **A note deleted on the server** goes at the next sync whose list should have had it. The service asks the server whether the note exists before it deletes it. An answer with no notes at all can mean that the server failed, so the service doesn't delete anything then. It treats the note as one that stopped coming.
