import Foundation
import WordPressAPI

final class MockAppNotifier: WpAppNotifier {
    func requestedWithInvalidAuthentication(requestUrl: String) async {
        // no-op
    }
}

/// Has no language of its own, so requests ask for the user's where they can.
final class TestLanguageProvider: WpLanguageProvider {
    func languagePreference() -> WpLanguagePreference {
        WpLanguagePreference(language: nil)
    }
}
