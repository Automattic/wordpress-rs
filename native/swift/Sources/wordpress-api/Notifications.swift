import Foundation
import WordPressAPIInternal

extension NotificationTab {
    /// The tab's name in the user's preferred language, or in English until it's translated.
    public var localizedText: String {
        localizedText(languages: Locale.preferredLanguages)
    }

    /// The tab's name in the first of `languages` the library has translations for. It's in English
    /// when none of them has any, or when that language has no translation of this name yet.
    public func localizedText(languages: [String]) -> String {
        localizeNotificationTab(value: self, locale: wpLocaleResolve(langIds: languages))
    }
}
