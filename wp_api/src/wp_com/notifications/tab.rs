//! The tabs of a notifications list, and which notes each one shows.

use super::{NotificationType, NotificationsQuery};
use wp_localization::{MessageBundle, WpMessages, WpSupportsLocalization};
use wp_localization_macro::WpDeriveLocalizable;

/// A tab of the notifications list. The tabs, their names and the notes each shows are those of
/// WordPress.com's web notifications panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum, WpDeriveLocalizable)]
pub enum NotificationTab {
    /// Every note.
    All,
    /// The notes the user hasn't read.
    Unread,
    /// The notes of type [`NotificationType::Comment`].
    Comments,
    /// The notes of type [`NotificationType::Follow`]: people who subscribed to the user's sites.
    Subscribers,
    /// Likes of the user's posts and comments.
    Likes,
}

impl NotificationTab {
    /// The note types the tab shows. Empty for a tab that shows every type.
    pub fn types(&self) -> Vec<NotificationType> {
        match self {
            Self::All | Self::Unread => Vec::new(),
            Self::Comments => vec![NotificationType::Comment],
            Self::Subscribers => vec![NotificationType::Follow],
            Self::Likes => vec![NotificationType::Like, NotificationType::CommentLike],
        }
    }

    /// Whether the tab shows only the notes the user hasn't read.
    pub fn unread_only(&self) -> bool {
        matches!(self, Self::Unread)
    }

    /// Narrows `query` to the tab, replacing its `types` and `unread`.
    ///
    /// The API's type filter can bring notes of other types: `like` also brings `comment_like`. So
    /// check each note's type against [`Self::types`].
    pub fn narrow(&self, query: NotificationsQuery) -> NotificationsQuery {
        NotificationsQuery {
            types: self.types(),
            unread: self.unread_only(),
            ..query
        }
    }

    /// The name a cache stores the tab under. It must never change: a stored tab is found by it.
    pub fn key(&self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Unread => "unread",
            Self::Comments => "comments",
            Self::Subscribers => "subscribers",
            Self::Likes => "likes",
        }
    }
}

impl WpSupportsLocalization for NotificationTab {
    fn message_bundle(&self) -> MessageBundle<'_> {
        match self {
            Self::All => WpMessages::notification_tab_all(),
            Self::Unread => WpMessages::notification_tab_unread(),
            Self::Comments => WpMessages::notification_tab_comments(),
            Self::Subscribers => WpMessages::notification_tab_subscribers(),
            Self::Likes => WpMessages::notification_tab_likes(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::url_query::AppendUrlQueryPairs;
    use rstest::rstest;
    use url::Url;
    use wp_localization::{WpLocale, WpLocalizable};

    #[rstest]
    #[case::all(NotificationTab::All, "number=5")]
    #[case::unread(NotificationTab::Unread, "number=5&unread=1")]
    #[case::comments(NotificationTab::Comments, "number=5&type=comment")]
    #[case::subscribers(NotificationTab::Subscribers, "number=5&type=follow")]
    #[case::likes(NotificationTab::Likes, "number=5&type=like%2Ccomment_like")]
    fn test_a_tab_asks_for_the_notes_the_web_panel_asks_for(
        #[case] tab: NotificationTab,
        #[case] expected: &str,
    ) {
        let mut url = Url::parse("https://example.com/").expect("a valid URL");
        tab.narrow(NotificationsQuery {
            number: Some(5),
            ..Default::default()
        })
        .append_query_pairs(&mut url.query_pairs_mut());
        assert_eq!(url.query(), Some(expected));
    }

    #[test]
    fn test_narrowing_replaces_the_types_and_unread_of_the_query() {
        let query = NotificationsQuery {
            types: vec![NotificationType::Reblog],
            unread: true,
            ..Default::default()
        };
        let narrowed = NotificationTab::Comments.narrow(query);
        assert_eq!(narrowed.types, [NotificationType::Comment]);
        assert!(!narrowed.unread);
    }

    #[rstest]
    #[case(NotificationTab::All, "All")]
    #[case(NotificationTab::Unread, "Unread")]
    #[case(NotificationTab::Comments, "Comments")]
    #[case(NotificationTab::Subscribers, "Subscribers")]
    #[case(NotificationTab::Likes, "Likes")]
    fn test_a_tab_has_the_web_panels_name(#[case] tab: NotificationTab, #[case] name: &str) {
        assert_eq!(tab.localize(Some(WpLocale::from("en-US"))), name);
    }

    /// A cache on a device finds a tab by its key, so a changed key loses the tab's place.
    #[rstest]
    #[case(NotificationTab::All, "all")]
    #[case(NotificationTab::Unread, "unread")]
    #[case(NotificationTab::Comments, "comments")]
    #[case(NotificationTab::Subscribers, "subscribers")]
    #[case(NotificationTab::Likes, "likes")]
    fn test_a_tabs_key_never_changes(#[case] tab: NotificationTab, #[case] key: &str) {
        assert_eq!(tab.key(), key);
    }
}
