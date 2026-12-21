import Foundation
import WordPressAPIInternal

extension NotificationText {
    /// The line's text as paragraphs to show, in order.
    public var styledParagraphs: [StyledParagraph] {
        notificationTextStyledParagraphs(text: self)
    }
}

extension NotificationBlock {
    /// The block's text as paragraphs to show, in order.
    public var styledParagraphs: [StyledParagraph] {
        notificationBlockStyledParagraphs(block: self)
    }
}

extension WpComNotification {
    /// How to show the note, in one of five layouts modelled on WordPress.com's web
    /// notifications panel.
    /// A note fetched without its note context is always a notice.
    public var layout: NotificationLayout {
        notificationLayout(note: self)
    }
}

extension NotificationLabel {
    /// The label in the user's preferred language, or in English until it's translated.
    public var localizedText: String {
        localizedText(languages: Locale.preferredLanguages)
    }

    /// The label in the first of `languages` the library has translations for. It's in English
    /// when none of them has any, or when that language has no translation of this label yet.
    public func localizedText(languages: [String]) -> String {
        localizeNotificationLabel(value: self, locale: wpLocaleResolve(langIds: languages))
    }
}
