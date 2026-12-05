//! The sites and feeds the user is subscribed to in the Reader, and following and unfollowing one.
//!
//! The list and the follow check need a token: signed out, each is a 403
//! `authorization_required`. Following and unfollowing act for the user, so they need one too.
//!
//! There are two ways to follow. By its ID, for a WordPress.com or Jetpack site, which the apps
//! use when they have a site's ID. By its address, for anything with a feed, which is the only way
//! to follow an RSS feed, and how the web Reader follows.
//!
//! A subscription has three delivery settings, each turned on and off by its own pair of requests:
//! emails of new posts, emails of new comments, and notifications of new posts. They take the
//! site's ID, so they're for a WordPress.com or Jetpack site. What a subscription has turned on is
//! in its [`ReaderSubscriptionDeliveryMethods`].

use crate::{
    date::{WpGmtDateTime, deserialize_optional_wp_gmt_date_time},
    url_query::{
        AppendUrlQueryPairs, FromUrlQueryPairs, QueryPairs, QueryPairsExtension, UrlQueryPairsMap,
    },
    wp_com::{
        WpComSiteId,
        reader_saved::{ReaderFeedId, deserialize_optional_text},
    },
    wp_content_u64_id,
};
use serde::{Deserialize, Deserializer, Serialize};
use wp_derive::WpDeriveParamsField;
use wp_serde_helper::{LenientVec, deserialize_bool_or_int, deserialize_optional_bool_or_int};

wp_content_u64_id!(ReaderSubscriptionId);

/// The most subscriptions a page covers. Asking for more, or for none, gets this many.
const MAX_PAGE_SIZE: u32 = 100;

/// The last page the API sends. It answers a request for any later page with this one.
const LAST_PAGE: u32 = 75;

/// Query parameters for the user's subscriptions. A page's
/// [`ReaderSubscriptionsResponse::next_page_params`] are the parameters for the next page.
#[derive(Debug, Default, PartialEq, Eq, uniffi::Record, WpDeriveParamsField)]
#[supports_pagination(false)] // The response has no `Link` header to read the next page from.
pub struct ReaderSubscriptionsParams {
    /// The page to return, counting from 1. `0` returns the first page, and a page after 75
    /// returns page 75.
    #[uniffi(default = None)]
    pub page: Option<u32>,
    /// The number of subscriptions a page covers, 100 at most. Without it, or with `0` or more than
    /// 100, a page covers 100.
    #[uniffi(default = None)]
    pub number: Option<u32>,
    /// Text to search the subscriptions for. In trials every search came back empty, even for the
    /// whole name or address of a subscription, so don't rely on it. An empty `q` is ignored.
    #[uniffi(default = None)]
    pub q: Option<String>,
    /// Only return some subscriptions. `a8c` returns the ones to Automattic's sites: it drops the
    /// others from each page after the page is cut, so a page of 4 can come back with 2. No other
    /// value tried changed the list.
    #[uniffi(default = None)]
    pub filter: Option<String>,
    /// Extra data to include, comma-separated. `site,feed`, which the apps send, makes the API add
    /// each subscription's whole site and feed, which [`ReaderSubscription`] doesn't keep.
    #[uniffi(default = None)]
    pub meta: Option<String>,
}

/// A page of the user's subscriptions, newest subscription first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(from = "RawReaderSubscriptionsResponse")]
pub struct ReaderSubscriptionsResponse {
    /// The page's subscriptions, without any in [`Self::unreadable_subscriptions`].
    pub subscriptions: Vec<ReaderSubscription>,
    /// The subscriptions on the page that couldn't be read. Almost always empty.
    #[uniffi(default = [])]
    pub unreadable_subscriptions: Vec<ReaderUnreadableSubscription>,
    /// The page this is, counting from 1.
    pub page: u32,
    /// How many subscriptions the page has, which can be fewer than were asked for.
    pub number: u32,
    /// How many subscriptions the pages are cut from. It counts some that no page lists: an
    /// account with 39 gets 37 of them, whatever the page size. A first page that holds the whole
    /// list says 37 instead.
    pub total_subscriptions: u64,
}

impl ReaderSubscriptionsResponse {
    /// The parameters for the page after this one, where `params` asked for this one, or `None`
    /// when this is the last page.
    ///
    /// A short page isn't the end, and neither is an empty one. The API cuts each page from every
    /// subscription the user has, and then leaves out the ones it doesn't list. So the list ends
    /// once the pages asked for cover [`Self::total_subscriptions`], however many they returned.
    /// It also ends at page 75, the last one the API sends.
    pub fn next_page_params(
        &self,
        params: &ReaderSubscriptionsParams,
    ) -> Option<ReaderSubscriptionsParams> {
        let page_size = match params.number {
            None | Some(0) => MAX_PAGE_SIZE,
            Some(number) => number.min(MAX_PAGE_SIZE),
        };
        let has_next_page = self.page < LAST_PAGE
            && u64::from(self.page) * u64::from(page_size) < self.total_subscriptions;
        has_next_page.then(|| ReaderSubscriptionsParams {
            page: Some(self.page + 1),
            number: params.number,
            q: params.q.clone(),
            filter: params.filter.clone(),
            meta: params.meta.clone(),
        })
    }
}

/// The parameters for the page after `response`, where `params` asked for `response`, or `None`
/// when it's the last page. It's [`ReaderSubscriptionsResponse::next_page_params`], for Swift and
/// Kotlin, which can't call a method of a record.
#[uniffi::export]
pub fn reader_subscriptions_next_page_params(
    response: &ReaderSubscriptionsResponse,
    params: &ReaderSubscriptionsParams,
) -> Option<ReaderSubscriptionsParams> {
    response.next_page_params(params)
}

#[derive(Deserialize)]
struct RawReaderSubscriptionsResponse {
    subscriptions: LenientVec<ReaderSubscription>,
    page: u32,
    number: u32,
    total_subscriptions: u64,
}

impl From<RawReaderSubscriptionsResponse> for ReaderSubscriptionsResponse {
    fn from(raw: RawReaderSubscriptionsResponse) -> Self {
        let subscriptions = raw.subscriptions;
        let unreadable_subscriptions = subscriptions
            .invalid
            .into_iter()
            .map(|subscription| ReaderUnreadableSubscription {
                id: serde_json::from_str::<SubscriptionIdOnly>(subscription.json.get())
                    .ok()
                    .and_then(|subscription| subscription.id),
                error: subscription.error.to_string(),
            })
            .collect();
        Self {
            subscriptions: subscriptions.valid,
            unreadable_subscriptions,
            page: raw.page,
            number: raw.number,
            total_subscriptions: raw.total_subscriptions,
        }
    }
}

#[derive(Deserialize)]
struct SubscriptionIdOnly {
    #[serde(rename = "ID", default, deserialize_with = "deserialize_optional_id")]
    id: Option<ReaderSubscriptionId>,
}

/// A subscription on a page that couldn't be read. It doesn't fail the page: the page keeps the
/// subscriptions it can read, and lists the others as these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReaderUnreadableSubscription {
    /// Which subscription it is. `None` when its ID couldn't be read either.
    #[uniffi(default = None)]
    pub id: Option<ReaderSubscriptionId>,
    /// Why it couldn't be read. A line and column in it count from the start of the subscription.
    pub error: String,
}

/// A subscription to a site or a feed, as the list of subscriptions sends it.
///
/// What it's a subscription to is its [`Self::feed_id`] and, for a WordPress.com or Jetpack site,
/// its [`Self::blog_id`]. [`Self::feed_url`] is the address that was followed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderSubscription {
    /// The subscription's own ID. It isn't the site's or the feed's: unfollowing by subscription
    /// takes it, and so does asking for one subscription's details.
    #[serde(
        rename = "ID",
        deserialize_with = "wp_serde_helper::deserialize_u64_or_string_as_t"
    )]
    pub id: ReaderSubscriptionId,
    /// The site, for a WordPress.com or Jetpack site. `None` for anything else, which the API
    /// sends as `0` for a site and `false` for an RSS feed.
    #[serde(
        rename = "blog_ID",
        default,
        deserialize_with = "deserialize_optional_id"
    )]
    #[uniffi(default = None)]
    pub blog_id: Option<WpComSiteId>,
    /// The feed. Every subscription seen has one, a WordPress.com site's too.
    #[serde(
        rename = "feed_ID",
        default,
        deserialize_with = "deserialize_optional_id"
    )]
    #[uniffi(default = None)]
    pub feed_id: Option<ReaderFeedId>,
    /// The site's address: a WordPress.com or Jetpack site's home page, or the site a feed says
    /// it belongs to.
    #[serde(rename = "URL")]
    pub url: String,
    /// The address that was followed. Often not the same as [`Self::url`].
    #[serde(rename = "feed_URL")]
    pub feed_url: String,
    /// The site's or feed's name, as plain text. Can be empty.
    pub name: String,
    /// The address of the site's icon, or of the feed's image. `None` when there's neither.
    #[serde(default, deserialize_with = "deserialize_optional_text")]
    #[uniffi(default = None)]
    pub site_icon: Option<String>,
    /// When the user subscribed.
    #[serde(default, deserialize_with = "deserialize_optional_wp_gmt_date_time")]
    #[uniffi(default = None)]
    pub date_subscribed: Option<WpGmtDateTime>,
    /// When the site or feed last had something new.
    #[serde(default, deserialize_with = "deserialize_optional_wp_gmt_date_time")]
    #[uniffi(default = None)]
    pub last_updated: Option<WpGmtDateTime>,
    /// How many of its posts the user hasn't seen.
    #[serde(deserialize_with = "wp_serde_helper::deserialize_u64_or_string")]
    pub unseen_count: u64,
    /// `1` for an Automattic site, including its P2s, and `0` for a site in no organization.
    pub organization_id: u64,
    /// What the API calls the user owning the site. It's set for an Automattician's P2s too, so
    /// it isn't only the site's owner.
    pub is_owner: bool,
    /// Whether it's an RSS feed rather than a site.
    pub is_rss: bool,
    /// Whether the site is a P2. `None` when the API sends `null` for it.
    #[serde(default, deserialize_with = "deserialize_optional_bool_or_int")]
    #[uniffi(default = None)]
    pub is_wpforteams_site: Option<bool>,
    /// Whether the user pays for the subscription. `None` when the API sends `null` for it.
    /// `false` for every subscription seen that had a value.
    #[serde(default, deserialize_with = "deserialize_optional_bool_or_int")]
    #[uniffi(default = None)]
    pub is_paid_subscription: Option<bool>,
    /// Whether it's a complimentary subscription: a paid one the site gave the user for free.
    pub is_comp: bool,
    /// How the user hears about the subscription's new posts and comments.
    pub delivery_methods: ReaderSubscriptionDeliveryMethods,
}

/// The subscription a follow by address made, or found already there.
///
/// It's the same subscription the list returns, with fewer fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderFollowedSubscription {
    /// The subscription's own ID, as in [`ReaderSubscription::id`].
    #[serde(
        rename = "ID",
        deserialize_with = "wp_serde_helper::deserialize_u64_or_string_as_t"
    )]
    pub id: ReaderSubscriptionId,
    /// The site, for a WordPress.com or Jetpack site. `None` for anything else, which the API
    /// sends as `0`.
    #[serde(
        rename = "blog_ID",
        default,
        deserialize_with = "deserialize_optional_id"
    )]
    #[uniffi(default = None)]
    pub blog_id: Option<WpComSiteId>,
    /// The feed. `None` when the API couldn't find the feed for [`Self::url`].
    #[serde(
        rename = "feed_ID",
        default,
        deserialize_with = "deserialize_optional_id"
    )]
    #[uniffi(default = None)]
    pub feed_id: Option<ReaderFeedId>,
    /// The address that was followed, which the list sends as [`ReaderSubscription::feed_url`].
    /// It can differ from the address that was sent: one sent with `https` came back with `http`.
    #[serde(rename = "URL")]
    pub url: String,
    /// When the user subscribed.
    #[serde(default, deserialize_with = "deserialize_optional_wp_gmt_date_time")]
    #[uniffi(default = None)]
    pub date_subscribed: Option<WpGmtDateTime>,
    /// How the user hears about the site's new posts and comments. Only sent for a WordPress.com
    /// or Jetpack site.
    #[serde(default)]
    #[uniffi(default = None)]
    pub delivery_methods: Option<ReaderSubscriptionDeliveryMethods>,
}

/// How a subscription's new posts and comments reach the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderSubscriptionDeliveryMethods {
    /// By email. `None` when neither posts nor comments are emailed.
    #[serde(default)]
    #[uniffi(default = None)]
    pub email: Option<ReaderSubscriptionEmailDelivery>,
    /// By notification.
    pub notification: ReaderSubscriptionNotificationDelivery,
}

/// What a subscription emails the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderSubscriptionEmailDelivery {
    /// Whether new posts are emailed.
    pub send_posts: bool,
    /// Whether new comments are emailed.
    pub send_comments: bool,
    /// How often new posts are emailed. Only sent when [`Self::send_posts`] is `true`.
    #[serde(default, deserialize_with = "deserialize_optional_frequency")]
    #[uniffi(default = None)]
    pub post_delivery_frequency: Option<ReaderSubscriptionEmailFrequency>,
    /// When the user subscribed by email, which can be later than
    /// [`ReaderSubscription::date_subscribed`]. Only sent when [`Self::send_posts`] is `true`.
    #[serde(default, deserialize_with = "deserialize_optional_wp_gmt_date_time")]
    #[uniffi(default = None)]
    pub date_subscribed: Option<WpGmtDateTime>,
}

/// How often a subscription emails new posts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum ReaderSubscriptionEmailFrequency {
    /// As each post is published.
    Instantly,
    /// Once a day.
    Daily,
    /// Once a week.
    Weekly,
    /// A frequency this version doesn't know, as the API sent it.
    #[serde(untagged)]
    Other(String),
}

/// What a subscription notifies the user of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderSubscriptionNotificationDelivery {
    /// Whether new posts send a notification.
    pub send_posts: bool,
}

/// Whether the user follows a site, from `GET /rest/v1.1/sites/{site}/follows/mine`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderSiteFollowStatus {
    pub is_following: bool,
}

/// The answer to following or unfollowing a site by its ID. Both answer in this shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderFollowSiteResponse {
    /// Whether the user follows the site now.
    #[serde(deserialize_with = "deserialize_bool_or_int")]
    pub is_following: bool,
    /// Whether the follow or unfollow went through. An unfollow with nothing to remove isn't a
    /// `false` here: it's a 400 `are_not_subscribed`.
    pub success: bool,
}

/// Request body to follow a site or a feed by its address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReaderFollowUrlParams {
    /// The address of the site or feed to follow.
    pub url: String,
    /// Where the follow came from. The apps send `android` and `ios`. The API records `calypso`,
    /// `android`, `ios`, `desktop`, `reader-onboarding` and `four-for-four`, and drops anything
    /// else without an error.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[uniffi(default = None)]
    pub source: Option<String>,
}

/// The answer to following a site or a feed by its address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderFollowUrlResponse {
    /// Whether the user is subscribed now, including when they already were. `false`, in a 200,
    /// when the address wasn't followed: [`Self::info`] then says why.
    #[serde(deserialize_with = "deserialize_bool_or_int")]
    pub subscribed: bool,
    /// The subscription. `None` when the address wasn't followed.
    #[serde(default, deserialize_with = "deserialize_object_or_none")]
    #[uniffi(default = None)]
    pub subscription: Option<ReaderFollowedSubscription>,
    /// `already_subscribed`, with [`Self::subscribed`] `true`, when the user already followed the
    /// address. Otherwise why the address wasn't followed, such as `invalid_feed` for one with no
    /// feed, like a host that doesn't exist. `None` for a new follow.
    #[serde(default, deserialize_with = "deserialize_optional_text")]
    #[uniffi(default = None)]
    pub info: Option<String>,
}

/// Request body to unfollow a site or a feed, by its subscription or by the address followed.
/// Send one of [`Self::sub_id`] and [`Self::url`].
///
/// Only an unfollow by `url` was tried. The other three are here because the API declares them
/// and the web Reader can send them: no effect of theirs was seen.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReaderUnfollowUrlParams {
    /// The subscription to remove: a [`ReaderSubscription::id`]. The web Reader sends it rather
    /// than `url` whenever it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[uniffi(default = None)]
    pub sub_id: Option<ReaderSubscriptionId>,
    /// The address that was followed, for when the subscription's ID isn't known.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[uniffi(default = None)]
    pub url: Option<String>,
    /// The site to unsubscribe from.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[uniffi(default = None)]
    pub blog_id: Option<WpComSiteId>,
    /// An email's tracking ID, for an unfollow made from an email.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[uniffi(default = None)]
    pub email_id: Option<String>,
}

/// The answer to unfollowing by subscription or by address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderUnfollowUrlResponse {
    /// Whether the user is still subscribed. `false` once the unfollow went through, and for an
    /// address the user didn't follow, which [`Self::info`] tells apart. The apps and the web
    /// Reader take `true` as a failure.
    #[serde(deserialize_with = "deserialize_bool_or_int")]
    pub subscribed: bool,
    /// `are_not_subscribed` when the user didn't follow the address, and [`Self::subscribed`] is
    /// `false`. Otherwise the error the unfollow failed with, and `subscribed` is `true`. `None`
    /// when there was no error.
    #[serde(default, deserialize_with = "deserialize_optional_text")]
    #[uniffi(default = None)]
    pub info: Option<String>,
}

/// Request body to start or stop emailing the user a site's new posts.
///
/// The apps send none of these, and none was tried: every field is here because the API declares
/// it.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReaderPostEmailSubscriptionParams {
    /// How often to email the posts, for a subscription that's starting. The web Reader sends it
    /// when it starts one. A subscription started without it was
    /// [`ReaderSubscriptionEmailFrequency::Instantly`].
    #[serde(skip_serializing_if = "Option::is_none")]
    #[uniffi(default = None)]
    pub delivery_frequency: Option<ReaderSubscriptionEmailFrequency>,
    /// Where the change was made, which the API records.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[uniffi(default = None)]
    pub track_source: Option<String>,
    /// An email's tracking ID, for a change made from an email.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[uniffi(default = None)]
    pub email_id: Option<String>,
}

/// Request body to change how often a site's new posts are emailed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReaderPostEmailFrequencyParams {
    /// How often to email the posts. Send `Instantly`, `Daily` or `Weekly`: the API takes
    /// anything else as `Instantly`, without an error.
    pub delivery_frequency: ReaderSubscriptionEmailFrequency,
    /// Where the change was made, which the API records. It wasn't tried.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[uniffi(default = None)]
    pub track_source: Option<String>,
}

/// The answer to starting, stopping or changing the emails of a site's new posts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderPostEmailSubscriptionResponse {
    /// Whether the site's new posts are emailed to the user now.
    #[serde(deserialize_with = "deserialize_bool_or_int")]
    pub subscribed: bool,
    /// Go by [`Self::subscribed`] instead, as the apps do. One request to start the emails
    /// answered `success: false` with `subscribed: true` and a new subscription. It was sent for a
    /// site the user had just unfollowed. Every other answer seen had `true`, including a
    /// frequency change the API didn't apply as sent.
    pub success: bool,
    /// The emails' settings. `None` once they're stopped, which the API sends as `null`.
    #[serde(default, deserialize_with = "deserialize_object_or_none")]
    #[uniffi(default = None)]
    pub subscription: Option<ReaderPostEmailSubscription>,
}

/// The emails of a site's new posts, in the answer to changing them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderPostEmailSubscription {
    /// The site. Sent as a string.
    #[serde(
        rename = "blog_ID",
        deserialize_with = "wp_serde_helper::deserialize_u64_or_string_as_t"
    )]
    pub blog_id: WpComSiteId,
    /// How often the posts are emailed now. After a change, check it: a frequency the API doesn't
    /// know comes back as `Instantly`.
    #[serde(default, deserialize_with = "deserialize_optional_frequency")]
    #[uniffi(default = None)]
    pub delivery_frequency: Option<ReaderSubscriptionEmailFrequency>,
    /// `active` in every answer seen.
    pub status: String,
    /// When the emails were started, which the API calls `ts`. A frequency change doesn't move it.
    #[serde(rename = "ts")]
    pub date_subscribed: WpGmtDateTime,
}

/// The answer to starting or stopping the emails of a site's new comments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderCommentEmailSubscriptionResponse {
    /// Whether the site's new comments are emailed to the user now.
    #[serde(deserialize_with = "deserialize_bool_or_int")]
    pub subscribed: bool,
    /// Whether the change was made. Go by [`Self::subscribed`], as the apps do.
    pub success: bool,
    /// The emails' settings. `None` once they're stopped, which the API sends as `null`.
    #[serde(default, deserialize_with = "deserialize_object_or_none")]
    #[uniffi(default = None)]
    pub subscription: Option<ReaderCommentEmailSubscription>,
}

/// The emails of a site's new comments, in the answer to starting them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderCommentEmailSubscription {
    /// The site. Sent as a string.
    #[serde(
        rename = "blog_ID",
        deserialize_with = "wp_serde_helper::deserialize_u64_or_string_as_t"
    )]
    pub blog_id: WpComSiteId,
    /// When the emails were started, which the API calls `ts`.
    #[serde(rename = "ts")]
    pub date_subscribed: WpGmtDateTime,
}

/// The answer to turning notifications of a site's new posts on or off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderNotificationSubscriptionResponse {
    /// Whether the site's new posts send the user a notification now.
    #[serde(deserialize_with = "deserialize_bool_or_int")]
    pub subscribed: bool,
    /// `false` when, for example, turning notifications on finds them on already. Go by
    /// [`Self::subscribed`], as the apps do.
    pub success: bool,
}

/// An ID the API sends as a number or a string, and as `0`, `false`, `""` or `null` when there
/// isn't one.
fn deserialize_optional_id<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: From<u64>,
{
    Ok(deserialize_optional_count(deserializer)?
        .filter(|id| *id != 0)
        .map(T::from))
}

/// A count the API sends as a number or a string. Anything that isn't one reads as `None` rather
/// than failing the subscription.
fn deserialize_optional_count<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(
        match Option::<serde_json::Value>::deserialize(deserializer)? {
            Some(serde_json::Value::Number(number)) => number.as_u64(),
            Some(serde_json::Value::String(text)) => text.parse().ok(),
            _ => None,
        },
    )
}

/// An object, or `None` for `null`, `false`, or an empty list, which PHP sends for an empty object.
fn deserialize_object_or_none<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    match Option::<serde_json::Value>::deserialize(deserializer)? {
        Some(value @ serde_json::Value::Object(_)) => serde_json::from_value(value)
            .map(Some)
            .map_err(serde::de::Error::custom),
        _ => Ok(None),
    }
}

fn deserialize_optional_frequency<'de, D>(
    deserializer: D,
) -> Result<Option<ReaderSubscriptionEmailFrequency>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(
        deserialize_optional_text(deserializer)?.map(|frequency| match frequency.as_str() {
            "instantly" => ReaderSubscriptionEmailFrequency::Instantly,
            "daily" => ReaderSubscriptionEmailFrequency::Daily,
            "weekly" => ReaderSubscriptionEmailFrequency::Weekly,
            _ => ReaderSubscriptionEmailFrequency::Other(frequency),
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use serde_json::json;

    fn page(json: &str) -> ReaderSubscriptionsResponse {
        serde_json::from_str(json).expect("the page parses")
    }

    /// A subscription with every field the list always sends, and `fields` on top.
    fn subscription_json(fields: serde_json::Value) -> serde_json::Value {
        let mut subscription = json!({
            "ID": "1",
            "blog_ID": "10",
            "feed_ID": "20",
            "URL": "https://example.blog",
            "feed_URL": "https://example.blog/feed/",
            "name": "Example Blog",
            "unseen_count": 0,
            "organization_id": 0,
            "is_owner": false,
            "is_rss": false,
            "is_comp": false,
            "delivery_methods": { "notification": { "send_posts": false } },
        });
        let object = subscription.as_object_mut().expect("an object");
        for (name, value) in fields.as_object().expect("an object") {
            match value {
                serde_json::Value::Null => object.remove(name),
                value => object.insert(name.clone(), value.clone()),
            };
        }
        subscription
    }

    /// A page recorded from WordPress.com, with one subscription of each kind seen, and the
    /// names, addresses and IDs replaced. It keeps the types the API sent: IDs are strings,
    /// and a missing `blog_ID` is `0` or `false`.
    #[test]
    fn test_deserialize_subscriptions() {
        let page = page(include_str!(
            "../../tests/wpcom/reader_subscriptions/subscriptions.json"
        ));

        assert_eq!(page.page, 1);
        assert_eq!(page.number, 4);
        assert_eq!(page.total_subscriptions, 39);
        assert!(page.unreadable_subscriptions.is_empty());
        let [emailed, team, feed, rss] = &page.subscriptions[..] else {
            panic!("Expected four subscriptions");
        };

        // A WordPress.com site, whose posts are emailed.
        assert_eq!(emailed.id, ReaderSubscriptionId(900000004));
        assert_eq!(emailed.blog_id, Some(WpComSiteId(100000001)));
        assert_eq!(emailed.feed_id, Some(ReaderFeedId(200000001)));
        assert_eq!(emailed.url, "https://example.blog");
        assert_eq!(emailed.feed_url, "https://example.blog");
        assert_eq!(emailed.name, "Example Blog");
        assert_eq!(
            emailed.date_subscribed,
            Some("2026-11-03T23:17:59+00:00".parse().expect("a date"))
        );
        assert_eq!(emailed.unseen_count, 30);
        assert_eq!(emailed.organization_id, 0);
        assert!(!emailed.is_rss);
        let email = emailed.delivery_methods.email.as_ref().expect("an email");
        assert!(email.send_posts);
        assert!(!email.send_comments);
        assert_eq!(
            email.post_delivery_frequency,
            Some(ReaderSubscriptionEmailFrequency::Instantly)
        );
        // Sent without an offset, and read as UTC.
        assert_eq!(
            email.date_subscribed,
            Some("2026-11-04T08:00:00+00:00".parse().expect("a date"))
        );
        assert!(emailed.delivery_methods.notification.send_posts);

        // A P2 the user belongs to, with no email.
        assert_eq!(team.organization_id, 1);
        assert_eq!(team.is_wpforteams_site, Some(true));
        assert!(team.is_owner);
        assert_eq!(team.delivery_methods.email, None);

        // A site that isn't on WordPress.com: `blog_ID` is `0`, and it isn't RSS.
        assert_eq!(feed.blog_id, None);
        assert_eq!(feed.feed_id, Some(ReaderFeedId(200000003)));
        assert!(!feed.is_rss);
        assert_eq!(feed.site_icon, None);
        assert_ne!(feed.url, feed.feed_url);

        // An RSS feed: `blog_ID` is `false`.
        assert_eq!(rss.blog_id, None);
        assert_eq!(rss.feed_id, Some(ReaderFeedId(200000004)));
        assert!(rss.is_rss);
    }

    /// What the API sends past the last page, and for a search that finds nothing.
    #[test]
    fn test_deserialize_an_empty_page() {
        let page =
            page(r#"{ "subscriptions": [], "page": 9, "number": 0, "total_subscriptions": 39 }"#);
        assert!(page.subscriptions.is_empty());
        assert_eq!(page.page, 9);
        assert_eq!(page.number, 0);
        assert_eq!(page.next_page_params(&with_number(5)), None);
    }

    #[rstest]
    // Pages of 5 over 39 subscriptions, of which the API lists 37. The seventh page is short,
    // with one more after it.
    #[case::first_page(json!({ "page": 1, "number": 5, "total": 39 }), 5, true)]
    #[case::short_page_with_more_to_come(json!({ "page": 7, "number": 4, "total": 39 }), 5, true)]
    #[case::last_page(json!({ "page": 8, "number": 3, "total": 39 }), 5, false)]
    #[case::past_the_end(json!({ "page": 9, "number": 0, "total": 39 }), 5, false)]
    // One page that holds the whole list, which then counts only what it lists.
    #[case::whole_list(json!({ "page": 1, "number": 37, "total": 37 }), 100, false)]
    // A page covers 100 at most, however many were asked for.
    #[case::asked_for_too_many(json!({ "page": 1, "number": 100, "total": 250 }), 500, true)]
    #[case::asked_for_too_many_second_page(json!({ "page": 2, "number": 100, "total": 250 }), 500, true)]
    #[case::asked_for_too_many_last_page(json!({ "page": 3, "number": 50, "total": 250 }), 500, false)]
    // Asking for none gets pages of 100.
    #[case::asked_for_none(json!({ "page": 2, "number": 100, "total": 250 }), 0, true)]
    // The API answers a page after 75 with page 75, so there's no page after it.
    #[case::the_last_page_sent(json!({ "page": 75, "number": 100, "total": 9000 }), 100, false)]
    #[case::the_page_before_it(json!({ "page": 74, "number": 100, "total": 9000 }), 100, true)]
    fn test_has_next_page(
        #[case] sent: serde_json::Value,
        #[case] number_asked_for: u32,
        #[case] expected: bool,
    ) {
        let subscriptions: Vec<_> = (0..sent["number"].as_u64().expect("a number"))
            .map(|id| subscription_json(json!({ "ID": id + 1 })))
            .collect();
        let page: ReaderSubscriptionsResponse = serde_json::from_value(json!({
            "subscriptions": subscriptions,
            "page": sent["page"],
            "number": sent["number"],
            "total_subscriptions": sent["total"],
        }))
        .expect("the page parses");
        assert!(page.unreadable_subscriptions.is_empty());
        let next = page.next_page_params(&with_number(number_asked_for));
        assert_eq!(next.is_some(), expected);
        if let Some(next) = next {
            assert_eq!(next.page, Some(page.page + 1));
        }
    }

    fn with_number(number: u32) -> ReaderSubscriptionsParams {
        ReaderSubscriptionsParams {
            number: Some(number),
            ..Default::default()
        }
    }

    /// The next page asks for the same subscriptions, and leaving `number` out pages by 100.
    #[test]
    fn test_the_next_page_keeps_what_was_asked_for() {
        let page: ReaderSubscriptionsResponse = serde_json::from_value(json!({
            "subscriptions": [],
            "page": 1,
            "number": 0,
            "total_subscriptions": 150,
        }))
        .expect("the page parses");
        let params = ReaderSubscriptionsParams {
            page: Some(1),
            number: None,
            q: Some("example".to_string()),
            filter: Some("a8c".to_string()),
            meta: Some("site".to_string()),
        };
        assert_eq!(
            page.next_page_params(&params),
            Some(ReaderSubscriptionsParams {
                page: Some(2),
                ..params
            })
        );
    }

    #[rstest]
    #[case::string(json!("123"), Some(123))]
    #[case::number(json!(123), Some(123))]
    #[case::zero(json!(0), None)]
    #[case::zero_string(json!("0"), None)]
    #[case::false_(json!(false), None)]
    #[case::empty(json!(""), None)]
    #[case::negative(json!(-1), None)]
    fn test_site_and_feed_ids_that_vary_in_shape(
        #[case] sent: serde_json::Value,
        #[case] expected: Option<u64>,
    ) {
        let subscription: ReaderSubscription = serde_json::from_value(subscription_json(
            json!({ "blog_ID": sent, "feed_ID": sent }),
        ))
        .expect("the subscription parses");
        assert_eq!(subscription.blog_id, expected.map(WpComSiteId));
        assert_eq!(subscription.feed_id, expected.map(ReaderFeedId));
    }

    /// The list always sends these, so a subscription without one can't be read.
    #[rstest]
    #[case::id("ID")]
    #[case::url("URL")]
    #[case::feed_url("feed_URL")]
    #[case::name("name")]
    #[case::unseen_count("unseen_count")]
    #[case::organization_id("organization_id")]
    #[case::is_owner("is_owner")]
    #[case::is_rss("is_rss")]
    #[case::is_comp("is_comp")]
    #[case::delivery_methods("delivery_methods")]
    fn test_a_subscription_without_a_field_the_list_sends_is_an_error(#[case] field: &str) {
        let subscription = subscription_json(json!({ field: null }));
        assert!(serde_json::from_value::<ReaderSubscription>(subscription).is_err());
    }

    /// A subscription that emails nothing has no `email`, which the API leaves out or sends as
    /// `null`. `notification` is always there.
    #[rstest]
    #[case::left_out(json!({ "notification": { "send_posts": true } }))]
    #[case::null(json!({ "email": null, "notification": { "send_posts": true } }))]
    fn test_delivery_methods_without_email(#[case] delivery_methods: serde_json::Value) {
        let methods: ReaderSubscriptionDeliveryMethods =
            serde_json::from_value(delivery_methods).expect("the delivery methods parse");
        assert_eq!(methods.email, None);
        assert!(methods.notification.send_posts);
    }

    #[test]
    fn test_delivery_methods_without_notification_are_an_error() {
        let methods = json!({ "email": null });
        assert!(serde_json::from_value::<ReaderSubscriptionDeliveryMethods>(methods).is_err());
    }

    #[rstest]
    #[case("instantly", ReaderSubscriptionEmailFrequency::Instantly)]
    #[case("daily", ReaderSubscriptionEmailFrequency::Daily)]
    #[case("weekly", ReaderSubscriptionEmailFrequency::Weekly)]
    #[case("monthly", ReaderSubscriptionEmailFrequency::Other("monthly".to_string()))]
    fn test_email_frequency(
        #[case] sent: &str,
        #[case] expected: ReaderSubscriptionEmailFrequency,
    ) {
        let email: ReaderSubscriptionEmailDelivery = serde_json::from_value(json!({
            "send_posts": true,
            "send_comments": false,
            "post_delivery_frequency": sent,
        }))
        .expect("the email delivery parses");
        assert_eq!(email.post_delivery_frequency, Some(expected.clone()));
        // It's sent the way it's read, for the requests that change it.
        assert_eq!(
            serde_json::to_value(&expected).expect("it serializes"),
            json!(sent)
        );
    }

    #[test]
    fn test_a_page_keeps_its_subscriptions_when_one_cannot_be_read() {
        let page: ReaderSubscriptionsResponse = serde_json::from_value(json!({
            "subscriptions": [
                subscription_json(json!({ "ID": "1" })),
                subscription_json(json!({ "ID": "2", "date_subscribed": "2026-11-16T16:45:34+91:00" })),
                "not a subscription",
                subscription_json(json!({ "ID": "4", "blog_ID": false })),
            ],
            "page": 1,
            "number": 4,
            "total_subscriptions": 4,
        }))
        .expect("the page parses");

        let ids: Vec<_> = page.subscriptions.iter().map(|s| s.id).collect();
        assert_eq!(ids, [ReaderSubscriptionId(1), ReaderSubscriptionId(4)]);
        let unreadable: Vec<_> = page.unreadable_subscriptions.iter().map(|s| s.id).collect();
        assert_eq!(unreadable, [Some(ReaderSubscriptionId(2)), None]);
        assert!(
            page.unreadable_subscriptions[0]
                .error
                .starts_with("Invalid date format"),
            "{}",
            page.unreadable_subscriptions[0].error
        );
    }

    #[rstest]
    #[case::not_a_list(json!({ "subscriptions": 7, "page": 1, "number": 0, "total_subscriptions": 0 }))]
    #[case::no_list(json!({ "subscriptions": null, "page": 1, "number": 0, "total_subscriptions": 0 }))]
    #[case::no_total(json!({ "subscriptions": [], "page": 1, "number": 0 }))]
    fn test_a_page_that_is_not_one_is_an_error(#[case] page: serde_json::Value) {
        assert!(serde_json::from_value::<ReaderSubscriptionsResponse>(page).is_err());
    }

    /// The answer to unfollowing a site by its ID, recorded from WordPress.com, with the site
    /// replaced.
    #[test]
    fn test_deserialize_unfollow_site() {
        let answer: ReaderFollowSiteResponse = serde_json::from_str(include_str!(
            "../../tests/wpcom/reader_subscriptions/unfollow_site.json"
        ))
        .expect("the answer parses");
        assert_eq!(
            answer,
            ReaderFollowSiteResponse {
                is_following: false,
                success: true,
            }
        );
    }

    /// The answer to a follow by ID, recorded from WordPress.com, with the site's ID replaced.
    #[test]
    fn test_deserialize_follow_site() {
        let answer: ReaderFollowSiteResponse = serde_json::from_str(include_str!(
            "../../tests/wpcom/reader_subscriptions/follow_site.json"
        ))
        .expect("the answer parses");
        assert_eq!(
            answer,
            ReaderFollowSiteResponse {
                is_following: true,
                success: true,
            }
        );
    }

    #[rstest]
    #[case::no_is_following(json!({ "success": true }))]
    #[case::no_success(json!({ "is_following": true }))]
    fn test_a_follow_site_answer_without_both_flags_is_an_error(#[case] answer: serde_json::Value) {
        assert!(serde_json::from_value::<ReaderFollowSiteResponse>(answer).is_err());
    }

    /// The answer to following a WordPress.com site by its address, recorded from WordPress.com,
    /// with the site and the IDs replaced. It keeps the types the API sent: the subscription's
    /// `ID` and `blog_ID` are strings, and its `feed_ID` is a number, which the list sends as a
    /// string.
    #[test]
    fn test_deserialize_follow_url() {
        let answer: ReaderFollowUrlResponse = serde_json::from_str(include_str!(
            "../../tests/wpcom/reader_subscriptions/follow_url.json"
        ))
        .expect("the answer parses");

        assert!(answer.subscribed);
        assert_eq!(answer.info, None);
        let subscription = answer.subscription.expect("a subscription");
        assert_eq!(subscription.id, ReaderSubscriptionId(900000005));
        assert_eq!(subscription.blog_id, Some(WpComSiteId(100000001)));
        assert_eq!(subscription.feed_id, Some(ReaderFeedId(200000001)));
        assert_eq!(subscription.url, "http://example.wordpress.com");
        assert_eq!(
            subscription.date_subscribed,
            Some("2026-11-19T07:14:56+00:00".parse().expect("a date"))
        );
        let methods = subscription.delivery_methods.expect("delivery methods");
        let email = methods.email.expect("an email");
        assert!(email.send_posts);
        assert!(!email.send_comments);
        assert_eq!(
            email.post_delivery_frequency,
            Some(ReaderSubscriptionEmailFrequency::Instantly)
        );
        assert!(!methods.notification.send_posts);
    }

    /// For an RSS feed, the subscription has no site, so the API sends no delivery methods.
    #[test]
    fn test_deserialize_follow_url_of_a_feed() {
        let answer: ReaderFollowUrlResponse = serde_json::from_value(json!({
            "subscribed": true,
            "subscription": {
                "ID": "900000006",
                "blog_ID": "0",
                "URL": "https://example.com/feed/",
                "date_subscribed": "2026-11-19T07:14:56+00:00",
                "meta": { "links": {} },
                "feed_ID": 200000006,
            },
        }))
        .expect("the answer parses");
        let subscription = answer.subscription.expect("a subscription");
        assert_eq!(subscription.blog_id, None);
        assert_eq!(subscription.feed_id, Some(ReaderFeedId(200000006)));
        assert_eq!(subscription.delivery_methods, None);
    }

    /// What the API sends, in a 200, for an address with no feed.
    #[test]
    fn test_deserialize_follow_url_without_a_feed() {
        let answer: ReaderFollowUrlResponse =
            serde_json::from_str(r#"{ "info": "invalid_feed", "subscribed": false }"#)
                .expect("the answer parses");
        assert_eq!(
            answer,
            ReaderFollowUrlResponse {
                subscribed: false,
                subscription: None,
                info: Some("invalid_feed".to_string()),
            }
        );
    }

    #[rstest]
    #[case(json!({ "subscribed": false, "subscription": null, "info": false }))]
    #[case(json!({ "subscribed": 0, "subscription": [], "info": "" }))]
    fn test_a_follow_url_answer_with_nothing_set(#[case] answer: serde_json::Value) {
        let answer: ReaderFollowUrlResponse =
            serde_json::from_value(answer).expect("the answer parses");
        assert!(!answer.subscribed);
        assert_eq!(answer.subscription, None);
        assert_eq!(answer.info, None);
    }

    #[rstest]
    #[case::unfollowed(r#"{ "subscribed": false }"#, false, None)]
    #[case::not_followed(
        r#"{ "info": "are_not_subscribed", "subscribed": false }"#,
        false,
        Some("are_not_subscribed")
    )]
    #[case::failed(
        r#"{ "info": "error_unsubscribing", "subscribed": true }"#,
        true,
        Some("error_unsubscribing")
    )]
    fn test_deserialize_unfollow_url(
        #[case] json: &str,
        #[case] subscribed: bool,
        #[case] info: Option<&str>,
    ) {
        let answer: ReaderUnfollowUrlResponse =
            serde_json::from_str(json).expect("the answer parses");
        assert_eq!(answer.subscribed, subscribed);
        assert_eq!(answer.info.as_deref(), info);
    }

    #[test]
    fn test_the_body_to_follow_a_url() {
        let with_source = ReaderFollowUrlParams {
            url: "https://example.wordpress.com".to_string(),
            source: Some("ios".to_string()),
        };
        assert_eq!(
            serde_json::to_value(&with_source).unwrap(),
            json!({ "url": "https://example.wordpress.com", "source": "ios" })
        );

        let without = ReaderFollowUrlParams {
            url: "https://example.wordpress.com/feed/".to_string(),
            source: None,
        };
        assert_eq!(
            serde_json::to_value(&without).unwrap(),
            json!({ "url": "https://example.wordpress.com/feed/" })
        );
    }

    #[test]
    fn test_the_body_to_unfollow() {
        let by_url = ReaderUnfollowUrlParams {
            url: Some("https://example.wordpress.com".to_string()),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(&by_url).unwrap(),
            json!({ "url": "https://example.wordpress.com" })
        );

        let by_subscription = ReaderUnfollowUrlParams {
            sub_id: Some(ReaderSubscriptionId(900000005)),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(&by_subscription).unwrap(),
            json!({ "sub_id": 900000005 })
        );

        let everything = ReaderUnfollowUrlParams {
            sub_id: Some(ReaderSubscriptionId(900000005)),
            url: Some("https://example.wordpress.com".to_string()),
            blog_id: Some(WpComSiteId(100000001)),
            email_id: Some("abc123".to_string()),
        };
        assert_eq!(
            serde_json::to_value(&everything).unwrap(),
            json!({
                "sub_id": 900000005,
                "url": "https://example.wordpress.com",
                "blog_id": 100000001,
                "email_id": "abc123",
            })
        );
    }

    /// The answer to changing how often a site's posts are emailed, recorded from WordPress.com,
    /// with the site replaced. Starting the emails answers in the same shape.
    #[test]
    fn test_deserialize_post_email_subscription() {
        let answer: ReaderPostEmailSubscriptionResponse = serde_json::from_str(include_str!(
            "../../tests/wpcom/reader_subscriptions/post_email_subscription.json"
        ))
        .expect("the answer parses");

        assert!(answer.subscribed);
        assert!(answer.success);
        assert_eq!(
            answer.subscription,
            Some(ReaderPostEmailSubscription {
                blog_id: WpComSiteId(100000001),
                delivery_frequency: Some(ReaderSubscriptionEmailFrequency::Daily),
                status: "active".to_string(),
                // Sent as `2026-11-19 07:14:48`, without an offset, and read as UTC.
                date_subscribed: "2026-11-19T07:14:48+00:00".parse().unwrap(),
            })
        );
    }

    /// What the API sent to start the emails for a site the user had just unfollowed: the emails
    /// were started, and `success` was `false`.
    #[test]
    fn test_post_emails_started_without_success() {
        let answer: ReaderPostEmailSubscriptionResponse = serde_json::from_value(json!({
            "success": false,
            "subscribed": true,
            "subscription": {
                "blog_ID": "100000001",
                "delivery_frequency": "instantly",
                "status": "active",
                "ts": "2026-11-19 07:14:48",
            },
        }))
        .expect("the answer parses");

        assert!(answer.subscribed);
        assert!(!answer.success);
        let subscription = answer.subscription.expect("a subscription");
        assert_eq!(
            subscription.delivery_frequency,
            Some(ReaderSubscriptionEmailFrequency::Instantly)
        );
    }

    /// What the API sends once the emails of posts are stopped.
    #[test]
    fn test_deserialize_post_emails_stopped() {
        let answer: ReaderPostEmailSubscriptionResponse = serde_json::from_str(
            r#"{ "success": true, "subscribed": false, "subscription": null }"#,
        )
        .expect("the answer parses");
        assert_eq!(
            answer,
            ReaderPostEmailSubscriptionResponse {
                subscribed: false,
                success: true,
                subscription: None,
            }
        );
    }

    /// The answer to starting the emails of a site's comments, recorded from WordPress.com, with
    /// the site replaced.
    #[test]
    fn test_deserialize_comment_email_subscription() {
        let answer: ReaderCommentEmailSubscriptionResponse = serde_json::from_str(include_str!(
            "../../tests/wpcom/reader_subscriptions/comment_email_subscription.json"
        ))
        .expect("the answer parses");

        assert!(answer.subscribed);
        assert!(answer.success);
        assert_eq!(
            answer.subscription,
            Some(ReaderCommentEmailSubscription {
                blog_id: WpComSiteId(100000001),
                date_subscribed: "2026-11-19T07:14:51+00:00".parse().unwrap(),
            })
        );
    }

    /// What the API sends once the emails of comments are stopped.
    #[test]
    fn test_deserialize_comment_emails_stopped() {
        let answer: ReaderCommentEmailSubscriptionResponse = serde_json::from_str(
            r#"{ "success": true, "subscribed": false, "subscription": null, "meta": { "links": {} } }"#,
        )
        .expect("the answer parses");
        assert!(!answer.subscribed);
        assert_eq!(answer.subscription, None);
    }

    #[rstest]
    #[case(r#"{ "success": true, "subscribed": true }"#, true)]
    #[case(r#"{ "success": true, "subscribed": false }"#, false)]
    fn test_deserialize_notification_subscription(#[case] json: &str, #[case] subscribed: bool) {
        let answer: ReaderNotificationSubscriptionResponse =
            serde_json::from_str(json).expect("the answer parses");
        assert_eq!(
            answer,
            ReaderNotificationSubscriptionResponse {
                subscribed,
                success: true,
            }
        );
    }

    #[rstest]
    #[case::no_subscribed(r#"{ "success": true }"#)]
    #[case::no_success(r#"{ "subscribed": true }"#)]
    fn test_a_delivery_answer_without_both_flags_is_an_error(#[case] json: &str) {
        assert!(serde_json::from_str::<ReaderPostEmailSubscriptionResponse>(json).is_err());
        assert!(serde_json::from_str::<ReaderCommentEmailSubscriptionResponse>(json).is_err());
        assert!(serde_json::from_str::<ReaderNotificationSubscriptionResponse>(json).is_err());
    }

    #[test]
    fn test_the_body_to_start_or_stop_post_emails() {
        // With nothing set it's an empty object, which is what the trials sent.
        assert_eq!(
            serde_json::to_value(ReaderPostEmailSubscriptionParams::default()).unwrap(),
            json!({})
        );

        let everything = ReaderPostEmailSubscriptionParams {
            delivery_frequency: Some(ReaderSubscriptionEmailFrequency::Weekly),
            track_source: Some("reader".to_string()),
            email_id: Some("abc123".to_string()),
        };
        assert_eq!(
            serde_json::to_value(&everything).unwrap(),
            json!({ "delivery_frequency": "weekly", "track_source": "reader", "email_id": "abc123" })
        );
    }

    #[test]
    fn test_the_body_to_change_the_post_email_frequency() {
        let daily = ReaderPostEmailFrequencyParams {
            delivery_frequency: ReaderSubscriptionEmailFrequency::Daily,
            track_source: None,
        };
        assert_eq!(
            serde_json::to_value(&daily).unwrap(),
            json!({ "delivery_frequency": "daily" })
        );

        let with_source = ReaderPostEmailFrequencyParams {
            delivery_frequency: ReaderSubscriptionEmailFrequency::Instantly,
            track_source: Some("reader".to_string()),
        };
        assert_eq!(
            serde_json::to_value(&with_source).unwrap(),
            json!({ "delivery_frequency": "instantly", "track_source": "reader" })
        );
    }

    #[rstest]
    #[case(r#"{"is_following":true,"meta":{"links":{"site":"https://public-api.wordpress.com/rest/v1.1/sites/3584907"}}}"#, true)]
    #[case(r#"{"is_following":false,"meta":{"links":{"site":"https://public-api.wordpress.com/rest/v1.1/sites/3584907"}}}"#, false)]
    fn test_deserialize_site_follow_status(#[case] json: &str, #[case] expected: bool) {
        let status: ReaderSiteFollowStatus = serde_json::from_str(json).expect("it parses");
        assert_eq!(status.is_following, expected);
    }
}
