# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- More WordPress.com Reader streams, through `WpComApiClient::reader_posts` (`WPComApiClient.readerPosts` in Swift). `tag_posts` returns a tag's posts, and `tags_posts` several tags' posts, as `ReaderTagPostsResponse`. `liked` (the posts the user liked), `automattic` (Automattic's posts), `following_p_2` (the P2s the user follows) and `freshly_pressed` return `ReaderPostsResponse`. `search` returns `ReaderSearchPostsResponse`, and `list_posts` a Reader list's posts as `ReaderListPostsResponse`. `discover` and `first_posts` (new sites' first posts) return pages of `ReaderCard`s, which hold posts, sites and tags. A post or card that a page can't read is listed in the page's `unreadable_posts` or `unreadable_cards`, and the rest of the page is kept.
- `ReaderStreamParams.fields` asks the Following, site and feed streams for only some fields of each post. `ReaderPost.editorial_displayed_on` is when Freshly Pressed shows a post.
- WordPress.com Reader single posts, through `WpComApiClient::reader_post` (`WPComApiClient.readerPost` in Swift). `site_post` and `feed_post` return one `ReaderPost`. `post_by_slug` finds a site's post by its slug, as `ReaderPostBySlug`. `related_posts` returns `ReaderRelatedPostsResponse`. `resolve_url` returns the site and post IDs of a post's address as `ReaderResolvedUrl`, and needs a token issued to the WordPress app for iOS or Android.
- Functions that work out what a Reader post shows in a stream, by one set of rules where the WordPress apps for iOS and Android each have their own: `reader_post_summary` (a plain-text summary), `reader_post_reading_time_minutes`, `reader_post_card_type` (the layout, a `ReaderPostCardType`) and `reader_post_gallery_image_urls`. For reading a post offline, `reader_post_content_image_urls` lists the images in its content, and `reader_post_content_with_stored_images` points them at stored copies. In Swift they are `ReaderPost.summary`, `readingTimeMinutes`, `cardType`, `galleryImageUrls`, `contentImageUrls` and `contentWithStoredImages(_:)`.
- The WordPress.com Reader menu and tags, through `WpComApiClient::reader_tags` (`WPComApiClient.readerTags` in Swift). `menu` returns `ReaderMenu`, `tag` returns a tag as `ReaderTagResponse`, and `interests` the tags a new reader picks from. `follow_tags` and `unfollow_tag` follow and unfollow tags for the user, and answer with every tag the user follows.
- The saved list can be ordered: `ReaderSavedPostsParams.order_by` takes a `ReaderSavedOrderBy` (when each post was saved, or when it was published), and `order` takes a `ReaderStreamOrder`.
- The cache keeps more of a Reader post. `ReaderPostRecord`, which the saved list returns, now has `summary`, `reading_time_minutes` and `card_type`, for the post's card in a list. It also has the post's cross-post, whether the user has seen it, its comment and like settings, its word count, its short URL, its author's ID, and more about its site. The new fields are `None` for a post stored by an earlier version, until it's fetched again.
- `WpApiCache::remove_reader_data` (`WordPressApiCache.removeReaderData` in Swift) deletes what the cache has for a Reader user. A `ReaderOwner` says which: a WordPress.com account, or whoever uses the Reader without signing in.
- `ReaderService` keeps Reader streams on the device, so an app can show them offline and as soon as it opens. `stream` takes a `ReaderStream`: Following, Liked, Automattic, P2, Freshly Pressed, a site's posts, a feed's posts, a tag's or several tags' posts, a search, a list's posts, Discover, the first posts of new sites, or the posts related to a post. The `ReaderStreamCollection` it returns reads the cached posts with `load_items`, and fetches with `refresh`, `load_more` and `fill_gap`, which loads the posts that a refresh didn't reach. Each item says whether its post is saved. `load_cards` reads the cards among Discover's and the first posts, such as recommended sites. `cached_post` returns a post with its content. The service takes the language to get posts in, which `set_language` changes. Create it with `WPComApiClient.makeReaderService(cache:owner:language:)` in Swift, or `WpComApiClient.makeReaderService` in Kotlin.
- **Internal:** The cache can store any Reader stream, not only the saved list. It merges a page into a stream ordered by date, marks where posts may be missing, and replaces a stream kept in the server's order. It also keeps the cards among a stream's posts, and the IDs of posts that couldn't be read.
- `ReaderPostSaveIdentity::site_post` gives a Reader post's site and post IDs, or `None` for a feed item or a post missing either ID.
- **Internal:** `wp_serde_helper` has three more helpers for the shapes WordPress.com sends: `deserialize_u64_or_string_or_none_with_negative_as_none` (a count or ID that can be a string, negative, `false` or empty), `deserialize_f64_or_string_or_none` (a number that can be a string or `false`), and `deserialize_object_or_empty_as_none` (an object that can be `null`, `false`, `[]`, `{}` or `""`). Each returns an error for anything else.
- **Internal:** `wp_com_e2e` has trials for the Reader streams, single posts, and menu and tags.

### Changed

- **Internal:** `CODEOWNERS` requests reviews from the apps-infrastructure team instead of apps-infra-tooling.
- **Internal:** The cache reads a Reader post's columns by their position, which is faster than by their names. Cleaning up old Reader streams keeps a stream whose first load failed, so an app can still show the error.
- A post that a page of the Following, site or feed stream, or of the saved list, can't read no longer fails the page. It's listed in the page's `unreadable_posts`, with its IDs and date when those can be read. A date that can't be read is kept as text in `ReaderUnreadablePost.unreadable_date`. A date in a page's `date_range` that can't be read is kept as text in `ReaderDateRange.unreadable_before` or `unreadable_after`.
- A Reader post's negative comment count, or its featured image's negative width or height, reads as `None`. WordPress.com has sent both.
- **BREAKING:** `ReaderSavedPostsResponse.found` is a `u64` instead of an optional one, so Swift and Kotlin see a number that can't be `nil` or `null`. A page of the saved list without `posts` or `found` is an error.
- A Reader post tag's `slug` is percent-decoded. The API sends a slug that isn't ASCII percent-encoded, as `%e5%86%99%e7%9c%9f` for `写真`.

## [0.14.0] - 2026-12-17

### Added

- The WordPress [Abilities API](https://developer.wordpress.org/rest-api/reference/abilities/)'s run route, through `WpApiClient::abilities`, with `run_get_site_info` for the `core/get-site-info` ability. `AbilityGetSiteInfoResponse.version` is the WordPress version a self-hosted site runs — the one piece of site information the REST API publishes nowhere else, so that reading it no longer needs `wp.getOptions` over XML-RPC. Every field of the response is optional, because `AbilityGetSiteInfoParams.fields` narrows what the ability returns; an empty list returns all of them (`name`, `description`, `url`, `wpurl`, `admin_email`, `charset`, `language` and `version`). The ability requires `manage_options` and answers `rest_ability_cannot_execute` otherwise, 401 without credentials and 403 with a non-administrator's. It arrived in WordPress 6.9, which is also when `wp-abilities/v1` joined the REST API root's `namespaces`, so `WpApiDetails::has_namespace` already says whether to ask; an older site answers `rest_no_route` instead. The namespace is not a guarantee either, since a plugin can unregister a core ability and the standalone Abilities API feature plugin can register the namespace on an older core — both answer `rest_ability_not_found`. New error codes: `AbilityCannotExecute`, `AbilityInvalidInput`, `AbilityInvalidMethod`, `AbilityNotFound` and `NoRoute`.
- `has_attached_logs` on support conversation messages, so a thread can show which message carried the device logs the person attached: on `UnifiedMessage` for `/mobile-support/unified-conversations[/{id}]`, and on `SupportMessage` for the legacy `/mobile-support/conversations[/{id}]`. Swift and Kotlin get `hasAttachedLogs`, as `Bool?` and `Boolean?`. It defaults to `nil`/`null`, so Swift and Kotlin code that builds a `UnifiedMessage` or `SupportMessage` itself keeps compiling. It is `null` when the response doesn't carry the key, which means the server predates the field — wpcom deploys files one at a time — rather than that no logs were attached; `false` is the server reporting none. Only the human-support half of a conversation can report it — the server derives it from a private, agent-only note, so on a server that reports the field at all, bot messages and anything sent to a conversation that was never escalated are `false`. Treat it as "this message carried logs" rather than an invariant: the derivation correlates the note to its message by adjacency across two Zendesk API calls, so it degrades to `false` if anything lands in between, can land on the neighbouring message when two log-carrying replies race, and gives one false negative for a pair straddling Zendesk's comment page boundary.
- WordPress.com VideoPress endpoints, through `WpComApiClient::video_press` (`WPComApiClient.videoPress` in Swift): `playback_token(site_id, guid)` (`POST /wpcom/v2/sites/<site_id>/media/videopress-playback-jwt/<guid>`) returns `VideoPressPlaybackToken` with `metadata_token`, and `video(guid)` (`GET /rest/v1.1/videos/<guid>`) returns `VideoPressVideo` with optional `original` and `poster` URLs.
- `SparseMedia` and the contextual media types (`MediaWithEditContext`, `MediaWithEmbedContext`, `MediaWithViewContext`) now capture unknown fields in `additional_fields` (excluded from `_fields`), and `WpAdditionalFields::parse_jetpack_videopress` reads the `jetpack_videopress` entry into `JetpackVideoPress` (`guid` validated to 8 ASCII alphanumeric characters, and `needs_playback_token`).
- Reading the user's WordPress.com notifications, through `WpComApiClient::notifications`. `list` returns a page of notes, newest first, and `get` fetches one. `list_hashes` returns only each note's ID and hash, a number that changes when the server rebuilds a note that changed, and `list_ids` only its ID. Comparing hashes lets an app find the notes that changed without downloading them all. A note that can't be parsed is listed in the page's `unparsable_notes` without failing the page. Swift has these as `WPComApiClient.notifications`.
- Marking WordPress.com notifications read, unread and seen, with `mark_read`, `mark_all_read` and `mark_seen` on the same `notifications`. `mark_read` takes a `NotificationReadChanges`, a `first` change and the `rest`, so a request always has at least one note. `WpComApiClient::me().unseen_notes()` says whether the notifications bell should be lit.
- **Internal:** `non_empty_list!` declares a list type that always has at least one item, for parameters an empty list would break. It's a record with a required `first` item and the `rest`, so Swift and Kotlin can't build an empty one either. With `Serialize` after the item type, the list serializes as an array of its items.
- **Internal:** The localization parser reads plural forms, written as a Fluent select expression such as `{ $count -> [one] … *[other] … }`. The generated function for such a message takes the selector, when it's a variable such as `$count`, and each variable the variants read. A message gets one argument per variable, however many times it reads it. `wp_localization_validation` reports a translated plural that leaves out one of these variables. A message that calls a function, such as `NUMBER($count)`, as a value or a selector, is an error, as the generated function wouldn't take the variables inside the call. In `en-US/main.ftl` it fails the build, and `wp_localization_validation` reports it in any language.
- WordPress.com Reader comments, through `WpComApiClient::reader_comments` (`WPComApiClient.readerComments` in Swift). `list` returns a page of a post's comments as `ReaderCommentsResponse`, with the total in `found`. A comment that can't be parsed is listed in `unreadable_comments` instead of failing the page. For a Jetpack site, pass `force: "wpcom"` to get each comment's likes. `new_comment` and `new_reply` post a comment and return it. `subscription`, `subscribe`, `unsubscribe` and `update_subscription` read and change the user's subscription to a post's comments, including whether it sends notifications.
- WordPress.com Reader seen status, through `WpComApiClient::reader_seen` (`WPComApiClient.readerSeen` in Swift): mark posts as seen or unseen. A post from a WordPress.com or Jetpack site is marked by its site and post IDs, and a post from an RSS feed by its feed IDs. `reader_post_is_feed_item` (`ReaderPostSaveIdentity.isFeedItem` in Swift) tells which.
- WordPress.com Reader blocked sites, through `WpComApiClient::reader_blocks` (`WPComApiClient.readerBlocks` in Swift): list the sites the user blocked, and block or unblock one. Blocking a site the user follows also unfollows it, and `ReaderBlockSiteResponse.follow_changed` says when that happened.
- Counting a Reader page view: `reader_page_view_request` (`ReaderPageView.request` in Swift) builds the request that counts a view of a post in its site's stats, for the app to send. It must go out with the app's `User-Agent`: a site's stats ignore views whose `User-Agent` contains `wordpress`, which the library's does. `reader_page_view_user_agent_counts` (`ReaderPageView.userAgentCounts` in Swift) checks a `User-Agent`.
- **Internal:** `wp_com_e2e` has trials for Reader comments, blocked sites and seen status.
- `reader_likes().get_comment_like_state` returns whether the current user likes a WordPress.com comment and its total like count.
- WordPress.com Reader subscriptions, through `WpComApiClient::reader_subscriptions` (`WPComApiClient.readerSubscriptions` in Swift). `list` returns a page of the sites and feeds the user follows as `ReaderSubscriptionsResponse`, newest first for an account with up to 5,000. A subscription that can't be parsed is listed in `unreadable_subscriptions` instead of failing the page. A short or empty page isn't the end of the list, so `next_page_params` (`ReaderSubscriptionsResponse.nextPageParams(from:)` in Swift) gives the next page's parameters, or none after the last page. `is_following_site` says whether the user follows a site. `follow_site` and `unfollow_site` follow and unfollow a WordPress.com or Jetpack site by its ID. `follow_url` and `unfollow_url` do it by address, which is the only way to follow an RSS feed. A follow by address answers with a `ReaderFollowedSubscription`, which has fewer fields than a subscription in the list. A subscription's `delivery_methods` say whether its new posts and comments are emailed, how often, and whether its new posts send a notification. `subscribe_to_post_emails`, `unsubscribe_from_post_emails`, `update_post_emails`, `subscribe_to_comment_emails`, `unsubscribe_from_comment_emails`, `subscribe_to_notifications` and `unsubscribe_from_notifications` change them.
- WordPress.com Reader sites and feeds, through `WpComApiClient::reader_sites` (`WPComApiClient.readerSites` in Swift). `site` returns a site's details as the Reader shows them, as `ReaderSite`, including whether the user follows it and how its new posts reach them. `feed` returns a feed's, as `ReaderFeed`. `ReaderSite.feed_id` and `ReaderFeed.site_id` link the two. `search_feeds` searches sites and feeds for some text, or finds the feeds at an address. It returns a `ReaderFeedSearchResponse`: a `Search` page, whose `next_offset` or `next_page_handle` asks for the next page, or the `Lookup` of the feeds at an address. Which one comes back depends on the answer: text that looks like an address is looked up as one. A result that can't be parsed is listed apart instead of failing the page.
- WordPress.com user profiles and mention suggestions, through `WpComApiClient::reader_users` (`WPComApiClient.readerUsers` in Swift). `profile_by_id` and `profile_by_login` return a user's public profile as `ReaderUserProfile`. `profile_by_id` finds the user with that ID even when another user's login is the same number. `suggestions` returns the people of a site to suggest when a reader types `@` in a comment.
- **Internal:** `wp_com_e2e` has trials for Reader subscriptions, sites and feeds, and user profiles and suggestions.
- **Internal:** `wp_serde_helper` has helpers for the shapes WordPress.com sends: `deserialize_non_empty_string_or_none` (text that can be `null`, `false` or empty), `deserialize_nonzero_u64_or_string_or_none_as_t` (an ID that can be a string, `0`, `false` or empty), `deserialize_object_or_none` (an object that can be `null`, `false` or `[]`), and `deserialize_object_or_wp_error_as_none` and `deserialize_bool_or_wp_error_as_none` (a value the API can replace with a `WP_Error`). Each returns an error for anything else.

### Changed

- **Internal:** CI skips unrelated wrapper checks on pull requests and trunk pushes. Trunk still publishes commit-specific Swift and Kotlin artifacts.
- **BREAKING:** `ImageMediaDetails.file_size` is now optional (`Option<u64>`, `UInt64?` in Swift, `ULong?` in Kotlin) instead of required (`u64`). Images uploaded before WordPress 6.0 have no `filesize` key in `media_details`, which previously caused `parse_as_mime_type` to fail and return `None`. Missing and `null` values now deserialize as `None`; `VideoMediaDetails`, `AudioMediaDetails`, and `DocumentMediaDetails` keep `file_size` required.
- **BREAKING:** `VideoMediaDetails.created_timestamp` is now signed (`Option<i64>`, `Int64?` in Swift, `Long?` in Kotlin) instead of unsigned (`Option<u64>`). MP4 files without a creation time come back from WordPress with `created_timestamp: -2082844800`, which previously failed video parsing and caused `parse_as_mime_type` to fall through to audio or document.
- **BREAKING:** `bulk_save` on `reader_saved` and `add_subscribers` on `subscribers` each send a list that the API rejects when it's empty, and their parameters now require at least one item. `ReaderSavedBulkParams.keys` is a `ReaderSavedBulkKeys`, and `AddSubscribersParams.emails` a `SubscriberEmails`. Each is built from a required `first` item and the `rest`, so Swift and Kotlin can't build an empty one. In Rust, `try_from` makes either from a `Vec`, and fails on an empty one. `AddSubscribersParams` no longer implements `Default` or `Deserialize`.
- **BREAKING:** The contextual media types (`MediaWithEditContext`, `MediaWithEmbedContext`, `MediaWithViewContext`, and their sparse counterparts) have a new `additional_fields` field, changing generated Swift and Kotlin initializers.
- **BREAKING:** The media cache, service, and collection now store and list media in view context instead of edit context. `MediaMetadataCollectionWithEditContext`, `create_media_metadata_collection_with_edit_context`, `EntityMediaWithEditContext`, `FullEntityMediaWithEditContext`, `get_entity_with_edit_context`, `count_edit_context`, `state_reader_with_edit_context`, `EntityType::MediaEditContext`, and `DbTable::MediaEditContext` are replaced by their `view_context` / `MediaViewContext` equivalents; `DbMediaWithEditContext` is removed (replaced by `DbMediaWithViewContext`); and `read_media_by_ids_from_db` and `MediaItemState` now carry view-context media. `create_media` and `update_media` still return `MediaWithEditContext` and convert results to view context before caching. Migration `0016` drops `media_edit_context` and clears its entity states and list metadata, so the first media sync after upgrading refetches.
- The Swift, Kotlin and `reqwest` executors keep a request's own `User-Agent` if it sets one, instead of using the library's. Two requests the library builds set their own: a Reader page view, and the WordPress.org update check (`WordPress/{version}; {site}`). Until now the update check's was replaced by the library's on `reqwest` and Kotlin, and sent together with it on Swift. It's now sent as the update check sets it.
- **Internal:** Bumped the Gradle wrapper from `9.5.0` to `9.9.4`, which fixes 13 Gradle vulnerabilities.

### Fixed

- `reader_saved_key_for_post` keys a Reader post with `ID` `0` and a feed item ID by its feed item. The API sends such posts for a feed whose site it no longer serves, and they had no key.
- Requests using `WpDynamicAuthenticationProvider` now track the credential sent on each request and retry once with the updated credential if a 401 arrives after the provider has already rotated to a newer non-empty credential. When the credential rotated while the request was in flight, the retry runs without calling `refresh()` again or introspecting the already-rotated credential on a plain 401 (such as `rest_forbidden_context`). When `refresh()` returns `false` after a concurrent update rotated the credential, the request still retries instead of reporting invalid authentication to `WpAppNotifier`.

## [0.13.0] - 2026-12-09

### Added

- WordPress.com `GET /rest/v1.1/sites/<site_id>/stats/opens/emails/<post_id>/rate` endpoint, for how the newsletter email for one post performed: `total_sends`, `unique_opens`, `total_opens` and `opens_rate`, each optional. Reachable as `stats_email_opens().get_stats_email_opens(site_id, post_id)`, it is what a post stats screen needs for its email metrics, which the site-level `stats/emails/summary` can't supply for a post outside its window. Note that its `opens_rate` is a fraction, where `StatsEmailsSummaryPost.opens_rate` is already a percentage; it is normally between 0 and 1 but the API doesn't cap it. For a post published on or before 2023-08-16 the API has no per-subscriber data and sends the repeat-counting total in `unique_opens`, which the field's documentation records.

## [0.12.0] - 2026-12-07

### Added

- REST URL resolution can now attach endpoint query parameters via `ParsedUrl.by_appending_query_pairs` (Swift/Kotlin), so consumers building `?rest_route=` URLs no longer re-implement the `?`→`&` merge. It preserves any existing query, is order-stable, keeps duplicate keys, and form-urlencodes names and values — the same encoding `WpOrgSiteApiUrlResolver.resolve` already produces. Pairs are passed as the new `QueryPair` record. A pair whose name WordPress would read as `rest_route` (including PHP's rewrites such as `rest.route` or `rest route`) would override the route, so it throws `QueryPairError.ReservedName` instead ([#1543](https://github.com/Automattic/wordpress-rs/issues/1543)).
- WordPress.com Reader likes, through `WpComApiClient::reader_likes`. `post_likes` and `comment_likes` return `ReaderLikesResponse`: a page of the users who liked a post or comment, newest like first, with `found` and `i_like`. Each `ReaderLike` is the user and their `date_liked`. `ReaderLikesParams` takes `number` (90 at most), `before` and `exclude`, and `ReaderLikesResponse::next_page_params` returns the parameters for the next page, or `None` on the last. Both lists answer signed out for a public site. Swift gets them through `WPComApiClient.readerLikes`, and `ReaderLikesResponse.nextPageParams(from:)`.
- Liking and unliking a WordPress.com Reader post or comment, for the signed-in user: `like_post` and `unlike_post` return `ReaderPostLikeResponse`, and `like_comment` and `unlike_comment` return `ReaderCommentLikeResponse`. Each has `success`, whether the user likes it now (`i_like`), and its `like_count`. A post's also has the user as `liker`. Unliking something the user doesn't like is a 200 with `success: false`.
- In-app feedback, through `WpComApiClient::support_tickets`. Each request files a support ticket and returns its `conversation_id`. `send_feedback` sends a signed-in user's `SendFeedbackParams`, which can have attachments. Send `send_signed_out_feedback` from a client built with `WpAuthenticationProvider::none()`. Its `SendSignedOutFeedbackParams` need an `email`, take an optional `name`, and can't have attachments. A rate-limited sender gets a `feedback_throttled` error code. Swift gets `SendFeedbackParams(message:application:attachmentURLs:)`.
- **Internal:** `wp_serde_helper::LenientVec<T>` reads a JSON list one element at a time. An element that isn't a valid `T` goes to `invalid`, with its JSON and the error, and the valid elements around it still go to `valid`.
- `CreateSupportTicketParams` and `AddMessageToSupportConversationParams` accept `attachmentURLs: [URL]` alongside the existing `attachments: [String]`. Attachments cross the bindings as filesystem paths and the request executor opens each one directly, so a caller converting a file URL with `URL.path()` — which percent-encodes by default — produced a path that doesn't exist on disk and failed the request with `MediaFileNotFound`. A filename with a space is enough, and non-ASCII names are escaped too. The new initializers own the conversion.
- `OAuth2ConfigurationStore.configuration_for(endpoints)`: like `find_configuration`, but fails with a localized `OAuth2ConfigurationStoreError` when the site's OAuth2 provider isn't registered, so apps can show a message instead of silently doing nothing.
- **Internal:** `wp_rs_cli wpcom-login` signs in to WordPress.com in a browser with the OAuth2 authorization code flow and saves the account's bearer token to a file only you can read, without printing it. It reads the application's client ID and secret from a JSON file such as `wp_com_test_credentials.json`. It catches the sign-in itself when the application lists `http://localhost:8765/callback` as a redirect URL, and asks for the address the browser was sent to for any other redirect URL.
- `WpNetworkResponse.response_url`: the URL a response came from, after any redirects. The Swift, Kotlin and `reqwest` executors set it. It defaults to `nil`/`null`, so Swift and Kotlin code that builds a `WpNetworkResponse` itself keeps compiling; a response without it resolves relative links against `request_url`.
- `redact_header_value_for_log` (`redactHeaderValueForLog` in Swift and Kotlin): a header's value as it can be printed for debugging. The value of `Authorization`, `Proxy-Authorization`, `Cookie`, `Set-Cookie` and `X-WP-Nonce`, matched without regard to case, becomes `REDACTED`. An `Authorization` or `Proxy-Authorization` value keeps a scheme of `Basic`, `Bearer`, `Digest` or `Negotiate` in front.
- `redact_json_body_for_log` (`redactJsonBodyForLog` in Swift and Kotlin): a JSON object or array with the value of each secret member, such as `access_token` or `password`, replaced by `"REDACTED"` at any depth. The secret names are those `redact_request_url_for_log` redacts in a query, except `code`. A body that starts with `{` or `[` but doesn't parse, such as a truncated one, becomes its size only, and so does any other body with a `{` followed, after any whitespace, by `"`, such as JSON after a PHP notice. Any other body is returned as it is.

### Changed

- **Internal:** Disabled Dependabot updates for rusqlite to preserve compatibility with Apple's system SQLite on iOS 18.
- **Internal:** Dependabot groups minor and patch Rust dependency updates into one pull request a week, instead of opening one per crate, so they start fewer full CI builds.
- **Internal:** Bumped the pinned stable Rust toolchain from `1.99.1` to `1.100.0`, and removed the unused dependencies its Cargo now warns about.
- **Internal:** Bumped the pinned stable Rust toolchain from `1.100.0` to `1.100.1`.
- Reworded several login-discovery error messages so they explain what went wrong and what to do next: invalid SSL certificates, unknown hostnames, connection timeouts, and an unreadable REST API root response (which also fixes a doubled "the"). Translations for these strings will lag until GlotPress catches up.
- **Internal:** The tests of how TLS failures are reported use a copy of badssl.com that CI runs on each machine (`scripts/badssl-server.sh`), instead of the live site, which sometimes drops connections. They skip unless `BADSSL_DOMAIN` is set.
- **Internal:** Mac CI runs on the `xcode-27.2-v4` image, which stops the SSH connection drops shortly after boot seen on `xcode-27.2-v3`.
- **Internal:** Two integration tests pass on WordPress 7.2 as well as 6.8.1. The comment test for a missing author accepts the permission error that 7.2 returns first, and the `show_on_front` settings test uses `page`, since WordPress 7.1.5 and later store any other value as `posts`.
- **Internal:** Moved the browser-style link resolution that `site_icons` uses (relative addresses, `<base href>`, `http`/`https` only) into a shared `html_links` module, so other code that reads links from a page can use it.
- **Internal:** Replaced the `parse_link_header` dependency with a small RFC 8288 parser.
- **Internal:** Added a golden URL table (`plain_permalinks_url_tests`) checking one representative URL builder from each of the 45 `request::endpoint` modules on a plain-permalinks site, by driving it through a `rest_route`-seeded `WpOrgSiteApiUrlResolver` and comparing against the exact `?rest_route=` URL. To guard the route paths the table builds on, 38 non-parameterized routes are also checked (`index_self_href_url_tests`) — on the `wp-json` path form — against WordPress's own published URL, the `_links.self.href` captured in a real-site REST index fixture. The REST index publishes no URL for ID-bearing routes; one of them, `/wp/v2/users/<id>`, is fetched end-to-end over `?rest_route=` by a new plain-permalinks integration test. That test and the existing one now restore the shared test server's permalink structure even when an assertion fails.
- **Internal:** The Kotlin test of relative links after a redirect no longer hangs for a minute in about one run in three. Login discovery also tries `https://` against the test's plain-HTTP server, where the TLS handshake could stall, so the test now refuses that attempt at once.

### Fixed

- `WpAppNotifier.requested_with_invalid_authentication` is no longer called for a plain 401 to a bearer token, which WordPress.com returns on some Jetpack site endpoints for a valid token. It is now called for WordPress.com's `oauth2_invalid_token`, `invalid_token` and `reauthorization_required` errors, which are added to `WpErrorCode`.
- Swift: `WpRequestExecutor` no longer crashes on a request whose address contains characters `URL(string:)` rejects, such as `{` in a host (`https://{cdn}/`, on every OS version) or `|` and `^` in a path or query (before iOS 17 and macOS 14). It percent-encodes them using the address's RFC 3986 form, from the new `wp_endpoint_url_rfc3986`. If a `URL` still can't be made, the request fails with `NonExistentSiteError` instead of crashing.
- Swift: a `CertificateNotValidForName` error names the host the certificate was checked against. It said "unknown host" for an address `URL(string:)` rejects, and named the original host after a redirect, when the certificate came from the redirect target.
- Kotlin: a `NoRouteToHostException` is now reported as `ConnectionError`, so `isSiteUnreachable` is `true`. It was the generic `HttpError`, though `ConnectionError` was meant to cover it, as it already does on Swift and reqwest. The JVM throws it whenever there is no route to the host. Android throws it only when the client has no connect timeout; with one, including `DefaultHttpClient`'s default, Android reports the failure as a `ConnectException`, which was already `ConnectionError`. A `ConnectionError`'s `reason` is now the exception's own message, without the "Connection failed:" prefix the localized message already repeats.
- Kotlin: a connection that can't be established while the device has no network is now reported as `DeviceIsOfflineError` (`isDeviceOffline`), not `ConnectionError`, which said the site may be down. The executor already asked `NetworkAvailabilityProvider` after a DNS failure, but a connect can fail first, without a lookup: for example, a site addressed by IP fails in airplane mode with "Network is unreachable".
- Kotlin: a connection that breaks after it opened, such as an upload cut off by a connection reset or a lost network, is now reported as `ConnectionError`, or as `DeviceIsOfflineError` when `NetworkAvailabilityProvider` reports no network. It was `GenericError`, so an app couldn't tell it from an unknown failure without matching the message. A request that fails with `ConnectionError` may therefore already have reached the server, and `isSiteUnreachable` is `true` for it. On HTTPS, Android can report these breaks as an `SSLException`; one thrown during the TLS handshake is still `GenericError`.
- The Kotlin `WpRequestExecutor` no longer makes `WpApiClient.request` throw an `InternalException` for a header value with non-ASCII characters. It now sends the value as UTF-8, as reqwest does.
- Cancelling the Kotlin coroutine that made a request now cancels the HTTP request. Before, the caller stopped waiting, but the Kotlin `WpRequestExecutor` kept the request running until the server answered, so a cancelled media upload kept sending the file.
- `site_icons` and `preferred_site_icon` now treat whitespace in an icon address the way a browser does: only ASCII whitespace is stripped from the ends, so an address starting with a no-break space is no longer read as root-relative. An HTML icon link inside an SVG `<foreignObject>` is no longer skipped when an SVG element named `template` contains it.
- XML-RPC discovery now resolves a relative RSD link (such as `/wp/xmlrpc.php?rsd`) against the address the homepage was served from, after any redirects, where it previously sent the link as-is, so the request failed and discovery fell back to `<site>/xmlrpc.php`. It follows the page's `<base href>`, as a browser does, and treats the homepage's address as a directory unless a redirect took it to another page, so `xmlrpc.php?rsd` on `example.com/blog` resolves to `example.com/blog/xmlrpc.php?rsd`. A relative `apiLink` inside the RSD document is resolved against the address the RSD document was served from. An empty link, or one that isn't an `http` or `https` address, is treated as missing, and a later link is used if there is one.
- Login site discovery now resolves a relative REST API link in the homepage's HTML (`<link rel="https://api.w.org/">`, such as `/wp/wp-json/`) against the address the homepage was served from, after any redirects, and its `<base href>`, as a browser does. A relative link was previously ignored, and discovery only found the REST API if it was at `<site>/wp-json`. The homepage's address is treated as a directory unless a redirect took it to another page, so `wp-json/` on `example.com/blog` resolves to `example.com/blog/wp-json/`. A link that is empty, isn't an `http` or `https` address, or is one a browser ignores (inside a `<template>`, or an SVG or MathML element) is skipped, and the next one is used.
- Login site discovery now also tries `<site>/wp-json` when the REST API address a site advertises isn't a REST API root, or is on another host and can't be reached, where it previously gave up. It doesn't retry after a cancelled request, when the device is offline, or when a request to the site's own host got no answer. If that fails too, it reports the advertised address's failure. The `<site>/wp-json` address no longer has a doubled slash (`/blog//wp-json`) when the site address ends in `/`.
- `WpNetworkResponse::get_link_header`, which login site discovery and pagination use, now resolves a relative `Link` header target (such as `</wp-json/>; rel="https://api.w.org/"`) against the URL the response came from, after any redirects, as RFC 8288 says. A relative target was previously ignored. It also no longer loses a link whose URL contains a comma, or the rest of a header line when one entry is malformed, no longer cuts a URL at a `;`, and no longer returns every link twice. Links with an `anchor` parameter, which describe another resource, and targets that aren't `http` or `https` are left out. Login site discovery resolves the homepage's `Link` header the same way as its `<link>` tag, treating the homepage's address as a directory in the same cases.
- The Kotlin `WpRequestExecutor` no longer makes `WpApiClient.request` throw an `InternalException` when it's asked to request an address that isn't `http` or `https`, such as a `file:` API root. OkHttp refuses those addresses, and its `IllegalArgumentException` escaped the executor. The request now fails with `GenericError`, as it does with reqwest.
- **Internal:** The `wp_rs_web` Docker image starts again. Its runtime stage used Debian bookworm while the binary was built on trixie, so it exited at launch with `GLIBC_2.38' not found`. CI now starts the image and requests its home page on pull requests that can affect it, and before each publish.
- **Internal:** Use Ruby 3.4.13 for automation tooling, and run Mac CI on the `xcode-27.2-v3` image, which ships it.

### Security

- Kotlin: `DebugMiddleware` redacts credentials. On requests and responses, it prints a header that carries a credential with its value redacted by `redactHeaderValueForLog`. It redacts secret query values in the URL, and secret members such as `access_token` and `password` in a JSON response body with `redactJsonBodyForLog`, which prints the body compactly. A response body that may contain a JSON object but doesn't start with one, such as JSON after a PHP notice, is printed as its size only.
- `redact_request_url_for_log` also redacts the value of a `cookie` query parameter.
- The reqwest executor's `GenericError` and `NonExistentSiteError` messages end with the request's URL as `redact_request_url_for_log` prints it, so a secret query value, such as `token`, is redacted.
- The `Debug` output of `WpNetworkHeaderMap`, and so of `WpNetworkRequest`, `WpMultipartFormRequest`, `WpNetworkResponse` and `ParsedResponse`, prints a header that carries a credential with its value redacted by `redact_header_value_for_log`. `WpNetworkRequest`'s and `WpMultipartFormRequest`'s print the URL through `redact_request_url_for_log`, so a secret query value, such as `token`, is redacted. `WpNetworkRequest`'s prints the body's size in place of the body, and `WpNetworkResponse`'s prints the body through `redact_json_body_for_log`. `WpAuthentication`'s `Debug` output no longer includes its token or nonce, and the headers it adds are marked sensitive.
- Swift: `WpNetworkRequest.debugPrint()` prints a header that carries a credential with its value redacted by `redactHeaderValueForLog`, redacts secret query values in the URL, and prints the body's size in place of the body. `DebugMiddleware` logs the URL without its user info, fragment or secret query values.

## [0.11.1] - 2026-11-18

### Fixed

- Fixed an app launch crash on iOS 18 caused by the missing `sqlite3_set_clientdata` symbol, while continuing to use Apple's system SQLite.

## [0.11.0] - 2026-11-17

### Added

- `libwordpressFFI.xcframework` now has a Mac Catalyst slice, and the `WordPressAPI` Swift package supports Mac Catalyst 16 and later.
- **BREAKING:** Errors that Cloudflare generates itself, in front of a site, now surface as `RequestExecutionErrorReason::CloudflareError` instead of `UnknownError` ("Something went wrong") or `HttpForbiddenError`. It carries a `CloudflareErrorKind` (request too large, site's server down or timing out, SSL problem, rate limited, blocked by a security rule, bot challenge, …), Cloudflare's error code when the response has one, the ray ID and any `Retry-After`, and its localized message says what happened and that the site owner or host can fix it. Login site discovery reports them too, where it previously said the site "does not appear to be a WordPress site" or that its server denied access. Responses the site's own server wrote are unchanged, even though they also pass through Cloudflare. Exhaustive `switch`/`when` statements over `RequestExecutionErrorReason` need a case for it.
- WordPress.com Reader saved posts: `GET /rest/v1.2/read/saved` and `GET /wpcom/v2/read/saved/keys` to read a user's saves, `POST /wpcom/v2/read/saved/new`, `/delete` and `/bulk` to change them, and `reader_saved_key_for_post` / `reader_saved_keys_for_post` to pick the key a post is saved under. `reader_saved_key_normalized` compares URL keys the way the API stores them. Swift gets them through `WPComApiClient.readerSaved`, `ReaderPostSaveIdentity.savedKey` / `.savedKeys` and `ReaderSavedKey.normalized`.
- WordPress.com Reader streams: `GET /rest/v1.2/read/following`, `/read/sites/{site}/posts` and `/read/feed/{feed}/posts` return `ReaderPostsResponse`, a page of `ReaderPost`s that pages by date with `before`. `ReaderPost` is the post every Reader stream shares: its save identity, content, author, site (including its locale, with `meta=site`), tags, likes, comments, seen state and cross-post, read the same way whichever of the shapes the API sends them in. Swift gets them through `WPComApiClient.readerPosts`.
- `wp_mobile` adds `ReaderSavedService` for a WordPress.com account's saved Reader posts. A save or unsave shows straight away, is kept in `WpApiCache` under the account so it survives a relaunch, and is sent to the server one request at a time in the order it was tapped; one that can't be sent yet goes with a later `sync()`. `save` and `unsave` return a `ReaderSavedOutcome` (`Synced` or `Pending`), and a write the server refuses is undone. Call `sync()` at launch, on coming to the foreground and on coming back online. `saved_posts()` returns a `ReaderSavedPostsCollection` that reads the saved list from the cache, with `refresh`, `load_next_page` and `is_relevant_update`, and `import_saves` adds a list of saves, such as a device's from before saves were synced or one read from a file, whenever it's called. Each is a save: one already saved stays as it is, so importing a list twice changes nothing. A save past the account's 1,000-save cap is undone if it was a tap, which fails with `ReaderSavedError::TooManySaves`. Any other, such as an import's, stays saved and waits for room: each sync tries the oldest once, after every unsave, and returns `TooManySaves` while any wait. `saves_waiting_for_room()` says how many, and `ReaderSavedListItem.is_waiting_for_room` marks them. Swift creates one with `WPComApiClient.makeReaderSavedService(source:cache:userID:)`; create one per account and share it.
- `WpApiCache::remove_wordpress_com_account` deletes everything cached for a WordPress.com account, including its Reader posts and saved posts. Call it on sign-out. Swift gets it as `WordPressApiCache.removeWordpressComAccount(userId:)`.
- **BREAKING:** The saved list reads its posts as `ReaderPost`, so `ReaderSavedPost` is now `date_saved` plus the `post`, and `ReaderSavedPostAuthor` is gone. `ReaderSavedPostsParams` takes `meta`, and `ReaderPost.site_icon_url` falls back to the icon `meta=site` sends and then an RSS feed's image from `meta=feed`. The saved posts collection asks for `meta=site,feed`, and its `ReaderPostRecord`s now carry `site_icon_url`, `tags` and `comment_count`, kept in the cache.
- `ReaderSavedService::save_with_details` saves a `ReaderPost` the app already has, from a Reader stream or the post screen, and stores its details with the save. The saved list then shows the post in full straight away, offline too, rather than only its key until the next refresh. The details only fill in what the cache doesn't have, so the server's copy of the post wins. `ReaderPost.tags` is `None` when the tags aren't known, whether the app doesn't have them or a response left them out, so a refresh that doesn't send them keeps the stored ones. They stay in the cache if the save fails, where the saved list doesn't show them. Swift calls it as `saveWithDetails(post:)`.
- `ReaderPost.display_image_url` and `ReaderPostRecord.display_image_url` are the image to show for a Reader post, picked the way the Reader apps pick it: `editorial.image` (unless it's a `wp.com/mshots/` screenshot), else `featured_image`, else `featured_media.uri` when it's an image. A post whose author set no featured image now has an image in the saved list, as it does in the other Reader streams. `featured_image` still holds only what the server sends as `featured_image`. A `ReaderPost` passed to `save_with_details` should set `display_image_url`; left `None`, the cache falls back to its `featured_image` or an image `featured_media`. `reader_post_display_image_url` applies the same rule. `ReaderPost.editorial_image_url` and `ReaderPostRecord.editorial_image_url` hold the editor's pick on its own. The cache keeps it once stored and shows it first, so refreshing the saved list, which never sends `editorial`, doesn't swap a post saved from Discover back to its featured image.
- `decode_html_entities` decodes the HTML character references in a field the API returns as HTML, such as a post title (`&#8211;` → `–`), the way a browser decodes text content. Swift gets it as `String.decodingHTMLEntities()`.
- `site_icons` lists the icons a web page declares (`<link rel="icon">`, `apple-touch-icon`, `mask-icon`, `msapplication-TileImage`), with their sizes and types, resolved against the page's address and `<base href>` and percent-encoded so strict URL parsers accept them. `preferred_site_icon` picks the one to show at a given size, skipping SVG and mask icons and ranking an icon without `sizes` by a `-WxH` file name (as WordPress names them), and falls back to `/favicon.ico` at the origin's root (or returns nothing when the page isn't on `http` or `https`). Swift gets them as `SiteIcon.all(inHTML:pageURL:)`, `SiteIcon.preferred(inHTML:pageURL:size:)` and `SiteIcon.asURL`.
- `WpLoginClient.verify_issued_application_password`, which detects a site whose server does not pass the `Authorization` header to WordPress. Call it only with a freshly issued application password. It reports a blocked header only when the API root and the `site_url` returned with the password share an origin.
- The Swift and Kotlin example apps have a Saved Posts screen, built on `ReaderSavedService` and its cache-backed `ReaderSavedPostsCollection`, with paging, saving a URL, unsaving and refreshing. The list is there after a relaunch, offline.

### Fixed

- WordPress.com support bots: creating a conversation no longer fails to parse when the server returns `zendesk_ticket_id` as a number (`invalid type: integer, expected a string`). It does when the first message asks for a human, so the ticket was created but the apps showed an error, and each retry created another ticket. `BotConversation.zendesk_ticket_id` is still `Option<String>`, and now reads a number, a string or `null`.
- **BREAKING:** Posts' and pages' `menu_order` is now a signed `Option<i64>` instead of `Option<u32>`, in `SparseAnyPost`, `PostCreateParams` and `PostUpdateParams`. WordPress stores `menu_order` as a signed integer, and negative values are commonly used to pin a page to the top of a list. Listing pages on such a site previously failed to parse the whole response (`invalid value: integer -1000, expected u32`), so the entire page list came back as an error. Swift and Kotlin now see `Int64?` where they saw `UInt32?`.

### Changed

- The default User-Agent now sends the release version, `wordpress-rs/0.11.0`, instead of `wordpress-rs/0.1.0`. Every crate now takes its version from `[workspace.package]` in the root `Cargo.toml`, and CI checks that it matches the newest release in this file.
- **Internal:** Added integration test covering the `MediaService::create_media` cache upsert and collection update path.
- **Internal:** Each PR build's xcframework is published at its own path, `pr-builds/<PR>/<build>`, rather than `pr-builds/<PR>`. A rebuild used to replace the file at the shared path while the CDN kept serving the old one, so apps pinned to the new `pr-build/<PR>` commit failed SwiftPM's checksum check. Package.swift on `pr-build/<PR>` points at the new path, so nothing changes for apps that pin it.
- **Internal:** Bumped the pinned stable Rust toolchain from `1.99.0` to `1.99.1`.
- **Internal:** Updated code signing configuration to not require a provisioning profile.
- **Internal:** Sign the PR-build XCFramework before zipping it, so the published PR artifact is signed.
- **Internal:** Bumped `cc` from `1.2.38` to `1.2.65`. The older version passes an invalid target triple to `clang` for Mac Catalyst with the pinned Rust toolchain.
- **Internal:** Bumped the CI toolkit from `3.7.1` to `7.1.1`, so Mac CI restores caches from the on-prem NAS before S3.
- **Internal:** Mac CI caches Swift packages with the toolkit's `restore_swiftpm_cache` / `save_swiftpm_cache`, instead of cloning them from GitHub on every job.
- **Internal:** Mac CI runs on the `xcode-27.2` image instead of `xcode-26.6`, which Apps Infra is retiring.

- **Internal:** The Android `cargoBuild` Gradle task now always runs and leaves it to cargo to skip unchanged work. It declared outputs but no inputs, so after its first run Gradle treated it as up to date, and a local Android build kept a stale `libwp_mobile.so` that crashed at launch once the generated bindings had moved on.
## [0.10.0] - 2026-10-20

### Added

- `POST /media/<media_id>/post-process` endpoint for generating the registered image sub-sizes that the attachment is missing.
- `GET /rest/v1.1/sites/<site_id>/stats/archives` endpoint, for views of a site's search, category and other archive pages.
- `SiteVisibility::Deleted`, for listing only the deleted sites that `GET /me/sites` includes.

### Fixed

- List requests now return `next_page_params`/`prev_page_params` when the WP.com REST proxy omits the `Link` pagination header (Atomic and Jetpack sites), using `X-WP-TotalPages` instead.
- **BREAKING:** `GET /me/sites` no longer fails to parse when the list includes deleted or VIP sites:
  - Several `WPComSite` fields are now optional
  - `WPComPlan.product_id` is now a `WpComPlanProductId`, with a `Vip` variant
  - `WPComLaunchStatus::Pending` is replaced by `Unlaunched`, and `false` reads as `None`
- **BREAKING:** Comments' `author_avatar_urls` is now optional in every context, so Swift and Kotlin see a nullable map. WordPress omits the field when a site turns off "Show Avatars", which previously failed every comment response from that site.

### Changed

- **Internal:** Bumped the pinned stable Rust toolchain from `1.98.1` to `1.99.0`.
- **Internal:** The Docker test server's database now keeps its data in memory (`tmpfs`), which makes restoring it between integration tests about 10x faster.
- **Internal:** `make test-server-native` runs the integration test server directly on a Mac, without Docker. CI uses it to run the Swift integration tests on macOS, where Docker isn't available. The upload progress and cancellation tests are only compiled on macOS, so they didn't run on CI before.
- **Internal:** The remote login-discovery tests for HTTP Basic sites now expect `RequestExecutionErrorReason`'s `hostname` to be the host alone, matching what the library returns.
- **Internal:** The test server Docker image now installs `zip`, which swiftly 1.2.0 requires to install the Swift toolchain.
- **Internal:** The WordPress.com e2e tests and both example apps' Bot Conversations screens now use the `wpcom-workflow-support_chat` bot. `jetpack-chat-mobile` ran on the retired chain bot runtime and now returns `410 legacy_chain_bot`.
- **Internal:** `make example-app-login` signs the Swift or Android example app into WordPress.com from a bearer token (`WPCOM_TOKEN`, `wp_com_test_credentials.json`, or `~/.wpcom-token`), with no OAuth app credentials required. The Swift example app's WordPress.com **Sign Out** button now appears on iPhone. The Android example app treats the placeholder `client_id: 0` / `client_secret: ""` in `wp_com_test_credentials.json` as unset, as the Swift example app already did.

## [0.9.1] - 2026-09-14

### Fixed

- Apple apps now use system SQLite, avoiding launch crashes caused by a missing `sqlite3_set_errmsg` symbol. Other platforms continue to bundle SQLite.

### Changed

- **Internal:** Bumped the pinned stable Rust toolchain from `1.98.0` to `1.98.1`.

## [0.9.0] - 2026-09-07

### Added

- `PostService.read_posts_by_ids_from_db(post_ids)`: a cache-only batched read of posts by `PostId` (missing IDs omitted), for resolving data like comment post titles without a fetch.

### Fixed

- `SiteDomain.auto_renewing` now parses when the API sends `0`/`1` rather than a boolean. A single `GET /sites/{site_id}/domains` response mixes both encodings, so any site with a mapped domain failed to parse.
- **BREAKING:** Every WordPress.com `*_integer` money field is now `i64` instead of `u64`, on `SitePlan`, `SitePlanIntroductoryOffer`, `SitePurchase`, `TransactionReceipt`, `TransactionPurchase` and the `ShoppingCart` types. `SitePlan.raw_discount_integer` arrives negative on a multi-term upgrade, which failed the whole `GET /sites/{site_id}/plans` response. Kotlin and Swift consumers move from `ULong`/`UInt64` to `Long`/`Int64`.
- **BREAKING:** `ShoppingCartCostOverride.percentage` is now `Decimal2` instead of `u32`, matching `SitePlanCostOverride.percentage`. The backend applies it from a float, so a fractional percentage previously failed the cart response.

## [0.8.0] - 2026-09-01

### Added

- WordPress.com requests now carry a locale query parameter, taken from a `WpComLanguageProvider` set on `WpApiClientDelegate.language_provider`. `/rest/v1.1`, `/rest/v1.2` and `/rest/v1.3` get `locale`; `/wpcom/v2` gets `_locale`; `/oauth2` and every WordPress.org namespace get neither. The provider is asked once per request, so a client is free to return a live value.
- Kotlin can now read the library's localized, translated message for any error that supports it, via a `localizedDescription(locales)` extension that negotiates an ordered `List<java.util.Locale>` — defaulting to `listOf(Locale.getDefault())`, but accepting a full preferred-language list (e.g. from `LocaleListCompat`) for parity with iOS's fallback chain — e.g. `ParseUrlException.localizedDescription()`, `AutoDiscoveryAttemptFailure.localizedDescription()`. This is the counterpart to Swift's generated `LocalizedError.errorDescription` (which negotiates `Locale.preferredLanguages`); both are generated from the same `WpSupportsLocalization` set and run the same FTL negotiation, so Android no longer hand-rolls English and every localizable type gets its Kotlin message with no per-type edit.

### Fixed

- **BREAKING:** Support-bot message sources (`BotMessageContextSource`) now parse when the bot only returns `title`, `content`, and `url`. Some bots (e.g. `jetpack-workflow-chat_mobile_support`) omit `heading`, `blog_id`, `post_id`, `score`, and `last_indexed_at`, which previously failed the untagged `MessageContext` match and aborted parsing of the whole conversation response. Those five fields plus `url` are now optional (`Option<...>`), so binding consumers reading them as non-null must handle the nullable type.
- **BREAKING (Kotlin):** `ApiDiscoveryResult` collapsed to a two-case envelope — `Success(AutoDiscoveryAttemptSuccess)` and `Failure(AutoDiscoveryAttemptFailure)` — that passes the values the Rust library emits straight through, mirroring how Swift returns `AutoDiscoveryAttemptSuccess` and throws `AutoDiscoveryAttemptFailure`. The per-variant `FailureParseSiteUrl` / `FailureFindApiRoot` / `FailureFetchAndParseApiRoot` classes, their accessors, and `userFacingErrorMessage()` are gone; match `result.failure` (a sealed `AutoDiscoveryAttemptFailure`) directly and read its localized message with `failure.localizedDescription()`. `WpLoginClient.apiDiscovery()` no longer discards the failure — which is what fixes the misdiagnosis: a private site surfaces the server's own reason (e.g. "This site is private.") instead of "Found a site at $url but failed to read its API configuration.", and `RestApiDisabled` is no longer collapsed to "Could not connect".
- Offline discovery and login failures now render a localized "No internet connection…" message instead of the raw host-resolution error the Kotlin executor previously surfaced. Both platforms share the library's translated `device_is_offline` string; a platform that supplies its own already-localized offline description (e.g. Apple's `URLError`) still has it passed through unchanged.

### Removed

- **BREAKING:** The per-endpoint `locale` parameter is gone from every WordPress.com params type that carried one — `ProductsParams`, `SitePlansParams`, and the `Stats*Params` types. The locale now comes from the client's `WpComLanguageProvider`, so drop the field from any call site that sets it. `StatsSummaryParams`, `StatsInsightsParams` and `LanguagesGetParams` held nothing else and are removed entirely, so `get_stats_summary`, `get_stats_insights` and the languages `get` no longer take a params argument.

### Changed

- **Internal:** `publish-wp-api-android.sh` sets the `PUBLISHED_WP_API_ANDROID_VERSION` Buildkite meta-data from the calculated `calculateVersionName` value instead of reading `published-version.txt`, which `prepareToPublishToS3` only writes when it actually uploads — so the "already published to S3, skipping" branch left no file and the read failed (build 6345, a release build re-running a version its trunk-merge build had already published).
- **Internal:** Require pull requests to update `CHANGELOG.md` and warn when code changes do not update `## [Unreleased]`.
- **Internal:** Build Rust test binaries with `debug = "line-tables-only"` instead of full debug info, via `[profile.test]` in the workspace `Cargo.toml`. This caps the memory a `cargo test` link consumes on CI, where full debug info was losing Buildkite agents. Backtraces still resolve to file and line; a debugger can no longer print locals. Override with `CARGO_PROFILE_TEST_DEBUG=full`.
- **Internal:** Bumped the pinned stable Rust toolchain from `1.97.1` to `1.98.0` in lockstep across local development, CI, and the web image. No new clippy lints surfaced ([#1436](https://github.com/Automattic/wordpress-rs/issues/1436)).

## [0.7.0] - 2026-08-18

### Added

- WordPress.com `POST /me/transactions` endpoint for redeeming a shopping cart with the account's WordPress.com credits, completing a domain purchase
- WordPress.com `GET /sites/<site_id>/purchases` endpoint for listing a site's purchases (plans, domains, and other subscriptions)
- Publish the Kotlin bindings' per-endpoint Markdown API reference as an `ai-docs` Maven classifier zip on `rs.wordpress.api:kotlin`, generated from the UniFFI bindings for agent/tooling consumption
- WordPress.com `POST /sites/<site_id>/domains/primary` endpoint for setting a site's primary domain
- WordPress.com `GET /sites/<site_id>/stats/post/<post_id>` endpoint for a post's view history, like count, comment count, and metadata
- WordPress.com `GET /sites/<site_id>/plans` endpoint for listing the plans a site can buy, priced for that site, with the plan it's currently on flagged.
- `RequestExecutionErrorReason` gained `isSiteUnreachable` and `isDeviceOffline` for distinguishing a site that could not be reached (the host did not resolve, or a connection to it could not be established) from a device with no network connection. Previously consumers had to match the `NonExistentSiteError` / `DeviceIsOfflineError` variants themselves. Available on both platforms as properties on the reason, which is reachable from `WpRequestResult.RequestExecutionFailed` and `WpApiException.RequestExecutionFailed` on Kotlin. Swift additionally exposes both as convenience properties on `WpApiError` and `RequestExecutionError`.
- Tools for redacting what a failed request writes to a log, selected per client with `WpRequestErrorLogPolicy`. Kotlin's `WpLoginClient` gained the `errorLogger` the other clients already took, so a failed API discovery is diagnosable too.
- **BREAKING:** `RequestExecutionErrorReason` gained a `ConnectionError` variant — the host resolved, but no connection to the server could be established (the connection was refused, there was no route, or the host was unreachable). Exhaustive matches over `RequestExecutionErrorReason` (Swift `switch`, Kotlin `when`, Rust `match`) must now handle the new case. `isSiteUnreachable` covers it alongside DNS failures, so it's a single portable "we couldn't reach the site" signal that returns the same answer on every executor; match `NonExistentSiteError` / `ConnectionError` directly to tell a bad domain apart from a server that's down. Refused and unreachable connections previously classified as the generic `HttpError` on Kotlin and reqwest. A connect timeout is not included; it remains `HttpTimeoutError`.

### Changed

- **Internal:** Removed the obsolete explicit Ruby OpenSSL dependency now that Ruby 3.4.9 provides the fixed OpenSSL 3.3.1 default gem.
- **BREAKING:** Kotlin: `RequestErrorLogger` is no longer a `fun interface` — it gained a `policy` property — so a logger written as a lambda becomes `WpRequestErrorLogger { … }`. `WpRequestResult.toLogErrorString()` is replaced by `wpApiErrorLogDescription(error, policy)`, which composes the line in Rust so both platforms report a failure the same way.
- **BREAKING:** `CommentListParams.status` now takes `WpApiParamCommentsStatus` instead of `CommentStatus`, fixing `status=approved` silently returning no comments and adding typed `all`/`any`. Use `.approve` in place of `Custom("approve")`.
- **BREAKING:** `product_type` fields on `Product` and `WPComProduct` changed from `String` to `ProductType`. Callers that match on or construct these values will need to wrap/unwrap with `ProductType(...)`.
- **BREAKING:** The cache now enables SQLite foreign key enforcement on every connection it prepares, and fails with `SqliteDbError::ForeignKeysUnavailable` if the setting doesn't take effect. Removing a site relies on `ON DELETE CASCADE` to clear its cached rows, so on builds where enforcement defaulted to off those rows were silently left behind.
- **BREAKING:** `ShoppingCart.coupon` changed from `String` to `CouponCode`, and `ShoppingCartCostOverride.override_code` from `String` to `CostOverrideCode`, so the shopping cart and site plans describe these values with the same types. Callers will need to wrap/unwrap with `CouponCode(...)` / `CostOverrideCode(...)`.
- **BREAKING:** Added a `MediaFileUnreadable { file_path }` variant to `RequestExecutionError` and `WpApiError` for a media file that exists but fails *mid-read* while its multipart body is streamed (e.g. deleted after the upload started, or a storage read error). Previously surfaced as a path-less `.genericError`; it now carries the file path and stays distinct from `MediaFileNotFound` (the file couldn't be opened at all). Both executors produce it — Swift maps a mid-read serialization failure, and Kotlin tags a file-read failure during the OkHttp upload (distinct from a socket write error) — surfacing as `WpRequestResult.MediaFileUnreadable` / `WpApiException.MediaFileUnreadable` on Kotlin. Adds a case that may affect exhaustive `match`/`when`/`switch` expressions. ([#1541](https://github.com/Automattic/wordpress-rs/issues/1541))
- **BREAKING:** The `period` on a WordPress.com stats time series was a `String` and now has a type per endpoint — `StatsVisitsPeriod`, `StatsSubscribersPeriod` and `StatsPostViewPeriod`. None of them is a date: the shape follows the unit the caller asked for and the endpoints don't agree on it, so display them or group by them rather than reading a date out of one. Each is a record with a single `value` field.
- **BREAKING:** Date fields that were `String` are now typed: `WpDateString` for a value that can't be resolved to an instant — a bare calendar date, or a datetime in the site's timezone — and `WpGmtDateTime` for one that can. This covers `date` and `modified` across posts, pages, media, blocks, navigation, templates, template parts and every revision and autosave resource, `date` on comments, the date parameters and response dates on the WordPress.com stats endpoints, and, as GMT, `users.registered_date`, application passwords' `created` and `last_used`, and `blog_registration_date`. `WpDateString` is a record with a single `value` field rather than an alias for a string, so Swift and Kotlin see a distinct type; Rust callers construct it with `WpDateString::new(...)` and read `.value`. `CONVENTIONS.md` records how to choose between the two.
- **BREAKING:** Every way of reading a `WpGmtDateTime` now goes through one parser and accepts the same set: an RFC 3339 offset, the offsetless WordPress form (`2026-08-06T09:15:49`, read as UTC), MySQL's (`2026-08-06 09:15:49`), sub-second precision, and a unix timestamp. In Rust, `FromStr` gains the offsetless forms and loses an offset written without a colon (`+0000`), which RFC 3339 forbids and neither server was found to emit; `WpGmtDateTime::from_timestamp` is no longer public. On the bindings, lifting a `WpGmtDateTime` from a timestamp now rejects WordPress's zero date and any instant before year 1, and an out-of-range value is an error rather than silently becoming the unix epoch.
- **BREAKING:** `users.registered_date`, comments' `date_gmt`, `Subscriber.date_subscribed` and `blog_registration_date` became optional, so Swift and Kotlin see `Date?`. These endpoints format their date column without guarding WordPress's zero date, so a record that has none sends that value rather than `null`, and one such row previously failed the entire response.
- **BREAKING:** `date` on `BlockCreateParams` and `BlockUpdateParams` changed from `WpGmtDateTime` to `WpDateString`. The field is the publish date in the site's timezone, but a `WpGmtDateTime` serializes without an offset and WordPress reads an offsetless value as site-local, so passing a UTC instant published at that wall clock in the site's timezone instead. Posts, pages, media and comments already used `WpDateString` for this parameter.
- **BREAKING:** `after`, `modified_after`, `before` and `modified_before` on `NavigationListParams` changed from `String` to `WpGmtDateTime`, matching the same parameters on posts, media, comments, blocks and navigation menu items. They are now sent with an offset rather than verbatim.
- Documented `GET /all-domains/` subtypes and parameters. `DomainSubtypeId::DefaultAddress` covers staging and garden subdomains as well as the free WordPress.com address, and is the set v1.1's `no_wpcom=true` excluded; v1.2 has no equivalent parameter, so clients filter this subtype out instead.
- **Internal:** Corrected `GET /all-domains/` fixtures that claimed subtypes the endpoint never returns (`site_redirect`, `domain_mapping`).
- Kotlin: The request executor now classifies cancelling an in-flight request via `CancellableCall.cancel()` as `CancellationError` instead of `GenericError`, matching Swift's handling of `URLError.cancelled`. Whole-call `callTimeout` expiry is classified as `HttpTimeoutError` rather than being mistaken for a cancellation, and a `CancellationException` surfacing synchronously inside the executor (e.g. from an upload callback) is classified as `CancellationError` rather than flattened into a `GenericError` ([#1492](https://github.com/Automattic/wordpress-rs/issues/1492)).
- **Internal:** Run clippy's `--tests` lint pass with `--jobs 1` to cap the Rust lint step's peak memory at ~4.7 GiB (down from ~9 GiB) on CI.
- **BREAKING:** The `commonName` on `SslCertificateInfo` and its `issuer` changed from `String` to `Option<String>` (`String?` on Swift and Kotlin). A certificate that omits its subject Common Name — the direction CAs are moving, toward SAN-only certificates — now parses instead of failing outright, so callers reading `commonName` must handle its absence. `SslCertificateInfo` gained `presentedHostnames()`, which returns the Common Name (when present) followed by the Subject Alternative Names, de-duplicated; prefer it over `commonName` when reporting which names a certificate covers.
- **Internal:** Build the Android JNI libraries with `cargo-ndk` instead of the `rust-android-gradle` Gradle plugin.
- **Internal:** Upgraded the Android/Kotlin build to Android Gradle Plugin `9.3.0` / Gradle `9.5.0` (Kotlin `2.3.21`, `compileSdk` 36), migrating `api/android` to the AGP 9 variant APIs and splitting the example app into a `com.android.kotlin.multiplatform.library` shared module and a standalone `com.android.application` module.
- **Internal:** Bumped `syn` from `2.0` to `3.0`, updating the proc-macro crates for its breaking changes.
- **Internal:** Use Xcode 26.6 on CI.
- **Internal:** Use Ruby 3.4.9 for automation tooling.
- **Internal:** Fix a flaky unit test.
- **Internal:** Route the Kotlin integration tests through the in-VPC Reposilite dependency mirror
- **Internal:** Merge `CHANGELOG.md` with git's built-in `union` driver (via `.gitattributes`), so the frequent conflicts on the `## [Unreleased]` section resolve by keeping both sides instead of emitting conflict markers.
- **Internal:** Documented how to pick an xcframework build for local work, and added `make help` descriptions for the `xcframework-only-*` targets. Verifying a UniFFI change needs only `make xcframework-only-macos`, not the full 11-target `make xcframework`.
- **Internal:** Update translations.
- **Internal:** Fixed `make xcframework-only-<platform>` building the per-target libraries but never assembling them into the xcframework. The `@# Help:` comments added for those `make help` descriptions became each rule's recipe and silently shadowed the shared `xcframework-only-%` pattern rule that ran the assemble step; each rule now runs the assemble step directly.
- **Internal:** Use fastlane 2.238.0 for automation tooling.

### Fixed

- The `hostname` on `RequestExecutionErrorReason`'s `HttpAuthenticationRequiredError`, `HttpAuthenticationRejectedError` and `HttpForbiddenError` is now the host, with its port when the URL names a non-default one, rather than the entire request URL — so the localized message these produce names the site instead of the whole request, query string and all.
- Swift: `WpRequestExecutor` classifies three more `URLError` codes that mean the device can't use the network right now — cellular data disallowed for the app or by carrier policy (`dataNotAllowed`, the common Wi-Fi-off case), international roaming turned off while abroad (`internationalRoamingOff`), and a voice call holding the radio on a single-radio device (`callIsActive`) — as `DeviceIsOfflineError` instead of the catch-all `GenericError`. `errorIsDeviceIsOffline` previously matched only `notConnectedToInternet` and `networkConnectionLost`, so these fell through and a caller wanting "we're offline" had to match `GenericError`, which also covers unrelated failures. This matches what Kotlin callers effectively get through the `NetworkAvailabilityProvider` gate. ([#1501](https://github.com/Automattic/wordpress-rs/issues/1501))
- Swift: `WpRequestExecutor` classifies a URLSession timeout (`URLError.timedOut`) as `HttpTimeoutError` instead of the catch-all `GenericError`. The timeout had no branch in the executor's error dispatch, so `HttpTimeoutError` was unreachable on Apple platforms and a caller wanting "retry on timeout" had to match `GenericError`, which also covers unrelated failures. This brings Swift to parity with reqwest (`is_timeout()`) and Kotlin (`SocketTimeoutException`). ([#1491](https://github.com/Automattic/wordpress-rs/issues/1491))
- Swift: Large (>10 MB) multipart uploads leaked their temporary file. A form estimated over 10 MB (or built with `forceWriteToFile: true`) is serialized to a UUID-named temp file under `FileManager.default.temporaryDirectory` and handed to `URLSession.uploadTask(fromFile:)`, which treats the file as caller-owned — it reads it during the transfer but never deletes it — so every large media upload (4K video, ProRAW, multi-file posts) left a temp file behind for the OS to reclaim later. `upload(...)` now removes the file once the transfer completes, on success, failure, or cancellation. ([#1540](https://github.com/Automattic/wordpress-rs/issues/1540))
- A datetime WordPress never set (`0000-00-00 00:00:00`, and PHP's renderings of it) is no longer read as an instant in 1 BCE. Fields that can be unset now report it as absent; everywhere else it is a parse error rather than a plausible-looking date.
- A cached post or media item whose stored `modified_gmt` could not be read was treated as up to date and never refetched, so the stale copy stayed in the cache indefinitely. The staleness check dropped such rows silently, and a row missing from that lookup means "not stale"; an unreadable timestamp now marks the item stale instead.
- Swift: `WpRequestExecutor.sleep(millis:)` converted milliseconds to nanoseconds with the wrong factor (`* 1_000` instead of `* 1_000_000`), so it slept 1000× too short — a `Retry-After: 30` waited 30 ms instead of 30 s. `RetryAfterMiddleware` then re-sent immediately, the server kept returning 429, and after `max_retries` the caller observed `MisconfiguredRateLimitError` where honoring the backoff would usually have succeeded. The executor now waits the full interval, and no longer risks a `fatalError` if the sleep's task is cancelled.
- Swift: Classify invalid-SSL failures from the failed handshake's `SecTrust` (`URLError.failureURLPeerTrust`), via `SecTrustCopyCertificateChain`, instead of reading the undocumented `NSErrorPeerCertificateChainKey` `userInfo` string that has no public constant. Behavior is unchanged on every platform: iOS/macOS/tvOS still surface the presented certificate as `certificateNotValidForName`, and watchOS — which exposes no peer trust — still degrades to `genericSslError`. ([#1510](https://github.com/Automattic/wordpress-rs/issues/1510))
- `isSiteUnreachable` now returns the same answer for a refused connection — the host resolves, but nothing is listening (server down, wrong port) — on every executor. Previously it was `NonExistentSiteError` on Swift (so `isSiteUnreachable` was `true`) but the generic `HttpError` on Kotlin and reqwest (so it was `false`); a refused connection is now a `ConnectionError` everywhere, which `isSiteUnreachable` covers. `NonExistentSiteError` is reserved for a DNS-resolution failure.
- Swift multipart form and media uploads no longer crash when a file becomes unreadable while its body is being serialized. `MultipartForm` fed a failed `InputStream.read` — a `-1` return, e.g. the file was deleted after the upload started or a mid-read I/O error on an external / file-provider / iCloud-evicted volume — straight into `Data(bytesNoCopy:count:deallocator:)`, whose negative count traps. The read failure now surfaces as a `RequestExecutionFailed` error carrying the underlying stream error instead of trapping the process.
- **BREAKING:** The comment create endpoint now returns `CommentWithViewContext`, fixing a deserialization failure for users without `moderate_comments` (core returns them a view-context body). Callers that need edit-only fields off the create result must retrieve the comment with edit context instead.
- Swift multipart serialization also throws `inaccessibleFile` when a field's `InputStream` fails to *open* — e.g. the backing file was deleted between the field's construction and serialization — not only when a `read` fails mid-body. A failed `open()` leaves the stream in `.error` with `hasBytesAvailable == false`, so the read loop never runs and the mid-read `-1` guard can't fire; without a post-loop `streamStatus == .error` check, serialization emitted the closing CRLF and handed back a well-formed-but-empty part. `multipart/form-data` carries no per-part length, so the server couldn't detect the truncation and a should-fail upload became a silently-wrong one. ([#1542](https://github.com/Automattic/wordpress-rs/issues/1542))
- **BREAKING:** A rejected WordPress.com REST v1.x request now surfaces as `WpApiError::WpError` carrying the API's error code, instead of an opaque `UnknownError`. v1.x names the code field `error` rather than `code`, and only `code` was read. Callers matching `UnknownError` to detect these will need to match `WpError` instead.

### Security

- **Internal:** Upgraded `reqwest` from `0.12` to `0.13` and removed the direct `hickory-resolver` dependency, moving `hickory-proto` to `0.26.1` to clear [RUSTSEC-2026-0119](https://rustsec.org/advisories/RUSTSEC-2026-0119.html) ([`GHSA-q2qq-hmj6-3wpp`](https://github.com/hickory-dns/hickory-dns/security/advisories/GHSA-q2qq-hmj6-3wpp)), a medium-severity O(n²) CPU-exhaustion DoS in DNS message encoding. Only the Rust `reqwest` request executor — used by the CLI, web tool, and integration tests — pulls in `hickory`; the shipping iOS/Android bindings don't compile `reqwest`, so they were never affected. `reqwest` 0.13 also drops the `native-tls`/`openssl` stack in favor of rustls-only, so the executor no longer links OpenSSL.
- **Internal:** Bumped the transitive `rand` dependency to `0.9.3` and `0.8.6` to clear [RUSTSEC-2026-0097](https://rustsec.org/advisories/RUSTSEC-2026-0097.html) (`GHSA-cq8v-f236-94qc`), a low-severity unsoundness in `rand` 0.9.2 / 0.8.5. Lockfile-only; the affected code path (a custom `log` logger calling `rand::rng()` during reseed) is not exercised here.
- **Internal:** Bumped `wp_rs_web`'s transitive `nanoid` dependency from `3.3.16` to `3.3.18` to clear [CVE-2026-67213](https://nvd.nist.gov/vuln/detail/CVE-2026-67213) ([GHSA-2v37-7h3g-55p8](https://github.com/advisories/GHSA-2v37-7h3g-55p8)), a denial-of-service via an infinite loop in `nanoid`'s `customAlphabet`/`customRandom` when called with a size of `0`. Lockfile-only; `nanoid` is pulled in only by Tailwind's build-time `postcss`, which never reaches the affected functions.
- A SAN-only (Common-Name-less) leaf certificate is now parsed rather than dropped, so a TLS name-mismatch error reports the site certificate's own hostnames. Previously the whole parse failed on the missing Common Name: the Swift executor could then report an intermediate CA's Common Name (e.g. `R10`) as the presented hostname, and the Kotlin executor reported an empty list. Both executors now report the leaf certificate's Common Name plus its Subject Alternative Names, and the Swift executor no longer assumes the leaf survived parsing when picking the site certificate out of the chain.

## [0.6.0] - 2026-07-16

### Added

- WordPress.com `GET /sites/<site_id>/stats/visits` now supports the `start_date` and `stat_fields` query parameters. `StatsVisitsParams` gained a `start_date: Option<String>` field and a `stat_fields: Vec<StatsVisitsField>` field, where `StatsVisitsField` is a new enum (`Views`, `Visitors`, `Likes`, `Reblogs`, `Comments`, `Posts`). An empty `stat_fields` omits the parameter, letting the API return its default set of fields.

### Changed

- Updated uniffi-rs to 0.32.0.
- Kotlin: `WpHttpClient.DefaultHttpClient` now applies more forgiving default OkHttp timeouts (connect 15s, read 60s, write 60s) instead of relying on OkHttp's 10s per-operation defaults, preventing premature timeouts when fetching large or slow-to-render responses. The values are configurable via a new `HttpClientTimeouts` type, accepted by both `DefaultHttpClient` and the `WpRequestExecutor` convenience constructor so callers can override them without building an `OkHttpClient` by hand.
- Posts and media are now fetched by ID in batches of `5` instead of `100`, so sites that can't render a large batch within the request timeout can still sync (at the cost of more, smaller requests).
- Swift: `WordPressAPI.uploadMedia` and `WpService.uploadMedia` now accept a `Progress` whose total is zero, defaulting the total to the upload file's byte size.
- Self-hosted login and endpoint requests now work against sites with plain permalinks. Previously, the client path-extended the discovered `?rest_route=/` API root, producing URLs like `…/index.php/wp/v2/users/me?rest_route=/` that WordPress collapsed to the API index ([#1366](https://github.com/Automattic/wordpress-rs/issues/1366)).
- **Internal:** Hardened the Claude review GitHub Actions workflow with scoped permissions and gated triggers.
- **Internal:** Added a `buildkite-triage` Claude skill for pulling failing tests from a Buildkite build via the Buildkite MCP.
- **Internal:** Quarantined the external login-discovery integration tests (`test_login_remote`) behind `#[ignore]`; they now run in a dedicated soft-fail Buildkite step so intermittent `*.wpmt.co` timeouts no longer fail the build.
- **Internal:** Added a scheduled Buildkite health digest for the quarantined `test_login_remote` tests that reads the soft-fail step's real pass/fail from the Buildkite API, separates external `*.wpmt.co` timeouts from genuine failures, and posts a summary to Slack.
- **Internal:** Updated `aes-gcm` from `0.10` to `0.11`, migrating the password encryption transformer to the `aead` 0.6 API. The AES-256-GCM scheme and stored `salt:nonce:ciphertext` format are unchanged.
- **Internal:** Bumped the CI Rust toolchain from `1.90.0` to `1.97.0` and added a pinned `rust-toolchain.toml` so local and CI compilers can't drift, fixed the clippy lints the newer toolchain surfaced (`iter_kv_map`, `manual_filter`, `useless_borrows_in_formatting`), and added a nightly Buildkite check that nudges Slack when the pin falls behind stable ([#1436](https://github.com/Automattic/wordpress-rs/issues/1436)).
- **Internal:** Bumped the pinned CI Rust toolchain from `1.97.0` to `1.97.1` (latest stable) in lockstep across `rust-toolchain.toml`, the `Makefile`, and `wp_rs_web/Dockerfile`. No new clippy lints surfaced ([#1436](https://github.com/Automattic/wordpress-rs/issues/1436)).

## [0.5.0] - 2026-06-18

### Added

- WordPress.com `POST /me/shopping-cart` endpoint for creating shopping carts with domain and plan products
- WordPress.com `GET /sites/<site_id>/domains` endpoint for fetching all domains associated with a site
- WordPress.com REST API implementation checklist (`WPCOM_REST_API_CHECKLIST.md`)
- WordPress.com `GET /me/transactions/supported-countries` endpoint for listing countries supported in payment transactions
- WordPress.com `GET /me/domain-contact-information` endpoint for fetching WHOIS/domain contact details
- Kotlin: `WpRequestResult.toLogErrorString()` returns a concise, log-only description of a failed request (or `null` on success) for diagnostics
- Kotlin: `WpComApiClient`, `WpApiClient`, and `JetpackApiClient` accept an optional `errorLogger: RequestErrorLogger` constructor parameter. When provided, failed requests are reported to it via `toLogErrorString()`, letting callers route errors to their own logger or crash reporter. No logging happens when no logger is configured.

### Changed
- **BREAKING:** `AllDomainItem.expiry` changed from `Option<WpGmtDateTime>` to `Option<WpDateString>`. The `/all-domains` endpoint returns date-only values (`"YYYY-MM-DD"`), which failed to deserialize as a datetime; callers now receive the raw `"YYYY-MM-DD"` string instead of a timestamp.
- **BREAKING:** `product_slug` and `billing_product_slug` fields on `Product`, `PaidDomainSuggestion`, `DomainPricing`, `WPComPlan`, and `WPComProduct` changed from `String` to `ProductSlug`. Callers that match on or construct these values will need to wrap/unwrap with `ProductSlug(...)`.
- Publish releases automatically on version-bump in the changelog file
- **Internal:** Route Dependabot Ruby dependency reviews through `CODEOWNERS` instead of the retired `reviewers` key.
- **Internal:** Extend CODEOWNERS Ruby/Apps-Infra review routing to CI config and toolchain pins.
- Pinned third-party GitHub Actions to commit SHA to mitigate supply-chain vulnerabilities

### Fixed

- Fixed a typo in a public doc comment (`maintainance` → `maintenance`)
- Fixed a crash when using an invalid token in `WpComApiClient`

## [0.4.0] - 2026-05-29

### Added

- `MediaService.create_media` for uploading media, with a Swift `WpService.uploadMedia` wrapper that streams upload progress
- `MediaService.update_media` for editing media items
- Sort/ordering predicates on `MediaListFilter`
- Live membership updates on `MediaMetadataCollectionWithEditContext`, so cached media lists reflect items moving in or out of the filter without a full refresh
- WordPress.com `/domains/{name}/is-available` endpoint for checking domain availability, pricing, and transfer status
- WordPress.com `/all-domains` endpoint for listing all domains across a user's sites
- WordPress.com `/mobile-support/unified-conversations` endpoints for listing, fetching, and replying to unified support conversations, with attachment uploads and encrypted log IDs supported when replying

### Changed

- **BREAKING:** Add `Alert`, `Neutral`, and `Premium` variants to `DomainListItemStatusType`. Values that previously deserialized as `Other(String)` will now match their own variants, which may affect exhaustive `match`/`when` expressions.
- **BREAKING:** Add `SiteRedirect` variant to `DomainSubtypeId` for redirect domains. Previously deserialized as `Other("site_redirect")`.
- **BREAKING:** Replace `u8`, `u16` types with `u32` across struct fields, function parameters, return types, and enum reprs as a defensive measure against an [Android ART AOT compiler bug](https://github.com/jkmassel/uniffi-armv7-aot-checksum-bug) that mishandles small integer JNI return values on ARM32 ([#1339](https://github.com/Automattic/wordpress-rs/issues/1339))
- `MediaService.delete_media_permanently` now updates live media collections in place, so deletes appear without a refresh round-trip
- **Internal:** Buildkite step on trunk pushes that prunes `pr-build/<n>` branches whose PR is closed, sweeping orphans accumulated since `publish_pr_xcframework` started creating them.
- **Internal:** Group Dependabot Ruby minor/patch updates and cap open bundler PRs at 5.
- **Internal:** Request reviews from the apps-infra-tooling team on Dependabot bundler PRs.

## [0.3.0] - 2026-05-18

### Added

- [Block Directory Items](https://developer.wordpress.org/rest-api/reference/block-directory-items/) endpoint
- [Block Pattern Categories](https://developer.wordpress.org/rest-api/reference/block-pattern-categories/) endpoint
- [Block Patterns](https://developer.wordpress.org/rest-api/reference/block-patterns/) endpoint
- [Block Types](https://developer.wordpress.org/rest-api/reference/block-types/) endpoint
- [Editor Blocks](https://developer.wordpress.org/rest-api/reference/blocks/) endpoint
- [Block Revisions](https://developer.wordpress.org/rest-api/reference/block-revisions/) endpoint
- [Block Autosaves](https://developer.wordpress.org/rest-api/reference/block-revisions/) endpoint
- [Global Styles](https://developer.wordpress.org/rest-api/reference/wp_global_styles/) endpoint
- [Global Styles Revisions](https://developer.wordpress.org/rest-api/reference/wp_global_styles-revisions/) endpoint
- [Pattern Directory Items](https://developer.wordpress.org/rest-api/reference/pattern-directory-items/) endpoint
- [Rendered Blocks](https://developer.wordpress.org/rest-api/reference/rendered-blocks/) endpoint
- [Sidebars](https://developer.wordpress.org/rest-api/reference/sidebars/) endpoint
- `MediaService` on `WpService` (sync, fetch, state tracking, `delete_media_permanently`) and `MediaMetadataCollectionWithEditContext`, mirroring the existing `PostService` / `PostMetadataCollectionWithEditContext` pattern for a cached, paginated, observable media list
- `MediaListFilter`, the subset of `MediaListParams` that backs `MediaService.create_media_metadata_collection_with_edit_context` (excludes pagination, include/exclude, and date ranges)
- `wp_mobile_cache` storage for media: `media_edit_context` table (migration 0014), `DbTable::MediaEditContext`, `EntityType::MediaEditContext`, and a `MediaRepository<EditContext>` mirroring `PostRepository` minus term relationships
- `MetadataService::remove_entity_from_lists_with_key_prefix` so service-level deletes can scrub a deleted entity from every cached list for a site without waiting for a refresh

### Changed

- `MediaDetails` now derives `Eq + Hash` (raw-JSON-string comparison) and is exported via `#[uniffi::export(Eq, Hash)]`; `SparseMedia`'s `#[WpContextualDontDerivePartialEq]` opt-out is removed so `MediaWithEditContext` and the generated `FullEntityMediaWithEditContext` Swift wrapper synthesize `Equatable + Hashable`

### Removed

- Investigation artifacts for Nav Menu Item Autosaves

## [0.2.0] - 2026-05-05

### Added

- [Post Types](https://developer.wordpress.org/rest-api/reference/post-types/) endpoint
- [Site Settings](https://developer.wordpress.org/rest-api/reference/settings/) endpoint
- [Wp Site Health Tests](https://developer.wordpress.org/rest-api/reference/wp-site-health-tests/) endpoint
- [Template Parts](https://developer.wordpress.org/rest-api/reference/wp_template_parts/) endpoint
- [Template Revisions](https://developer.wordpress.org/rest-api/reference/wp_template-revisions/) endpoint
- [Template Autosaves](https://developer.wordpress.org/rest-api/reference/wp_template-revisions/) endpoint
- [Template Part Autosaves](https://developer.wordpress.org/rest-api/reference/wp_template_part-revisions/) endpoint
- [Template Part Revisions](https://developer.wordpress.org/rest-api/reference/wp_template_part-revisions/) endpoint
- WordPress.com Publicize endpoints (`/sites/<site>/publicize/connections` and `/sites/<site>/publicize/services`) for listing, creating, updating, and deleting Jetpack Social connections
- WordPress.com `/me/connections` (keyring) endpoint for listing third-party OAuth connections used by Jetpack Social
- WordPress.com `/products` endpoint
- `WpApiCache` APIs to remove cached data for a self-hosted site (by URL) or a WordPress.com site (by site ID), with matching Swift wrappers on `WordPressApiCache`
- `WpDerivedRequest` now supports plain `get` requests
- `WpDerivedRequest` now supports `additional_query_pairs`

### Changed

- **BREAKING:** [Condense error variants into `WpError`](https://github.com/Automattic/wordpress-rs/pull/230)
- **BREAKING:** [Contextual filtering](https://github.com/Automattic/wordpress-rs/pull/176)
- **BREAKING:** Renamed `AnyJson` to `WpAdditionalFields`; the type is now constructible from foreign bindings and exposes typed value accessors
- **BREAKING:** `PostMeta` is now a `uniffi::Object` wrapping the raw meta payload instead of a typed record with a single `footnotes` field; consumers must use the `footnotes()` / `with_footnotes()` accessors and arbitrary meta keys are reachable via `value_for_key` / `with_value`
- **BREAKING:** `PostCreateParams::meta`, `PostUpdateParams::meta`, and `SparseAnyPost::meta` are now `Option<Arc<PostMeta>>` instead of `Option<PostMeta>`
- **BREAKING:** [Replace `WpService.selfHosted` and `WpService.wordpressCom` with a single `WpService.new(siteInfo:)` constructor](https://github.com/Automattic/wordpress-rs/pull/1239). `SiteInfo.SelfHosted` now carries `ParsedUrl` values for `site_url` and `api_root` instead of `String`, and the `wordpress_com_site_api_root` helper has been removed — construct `SiteInfo.WordPressCom` directly.
- **BREAKING:** [Swift `WordPressAPI` initializers now accept a `SiteInfo`](https://github.com/Automattic/wordpress-rs/pull/1239) instead of `apiRootUrl`/`apiUrlResolver`, and the `siteUrl` parameter is now a `ParsedUrl` rather than a `String`.
- **BREAKING:** `SparseUser::extra_capabilities` is now `Option<UserCapabilitiesMap>` instead of `Option<HashMap<String, bool>>`, mirroring the wrapper used by `SparseUser::capabilities`. In Swift and Kotlin bindings, `UserWithEditContext.extraCapabilities` is now `UserCapabilitiesMap` rather than `[String: Bool]` / `Map<String, Boolean>`
- Reformat `CHANGELOG.md` to follow [Keep a Changelog](https://keepachangelog.com/en/1.0.0/) and enforce changelog updates on PRs via a Buildkite check that also surfaces the failure as a GitHub PR comment (using the shared `comment_on_pr` helper from `a8c-ci-toolkit`)
- Release documentation

### Fixed

- [Support both Integer and String for `WPApiDetails.gmt_offset`](https://github.com/Automattic/wordpress-rs/pull/209)
- Pin `wp-cli/restful` to v0.4.1 to fix Docker build (v0.4.2+ requires unreleased `wp-cli ^2.13`)
- **Internal:** `WpApiCache` lookups for a self-hosted site by URL now tolerate trailing-slash and other URL-normalization differences.
- [Deserialize `extra_capabilities` on legacy WordPress sites and on sites where plugins write non-bool capability values to `wp_capabilities` usermeta](https://github.com/Automattic/wordpress-rs/issues/1313)

## [0.1]

Initial release with support for Kotlin, Rust, and Swift platforms.

### Added

- Authentication using Application Passwords
- [Application Passwords](https://developer.wordpress.org/rest-api/reference/application-passwords/) endpoint
- [Users](https://developer.wordpress.org/rest-api/reference/users/) endpoint
- [Plugins](https://developer.wordpress.org/rest-api/reference/plugins/) endpoint
- `wp_contextual` – a proc macro that generates `Edit`, `Embed` & `View` contextual types from a given Sparse type
- `wp_derive_request_builder` – a proc macro that generates endpoint, request builder, and request executor types
