import Foundation
import Testing
import WordPressAPI
import WordPressApiCache

/// Uses the service the way an app does, through `WordPressAPI` and `WordPressApiCache` only. None of
/// these calls reach a server.
@Suite
struct NotificationServiceTests {

    private func openCache() throws -> WordPressApiCache {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("notifications-\(UUID().uuidString).sqlite")
        let cache = try WordPressApiCache(path: url.path)
        _ = try cache.performMigrations()
        return cache
    }

    @Test
    func aNewAccountHasNoNotifications() async throws {
        let cache = try openCache()
        let service = try WPComApiClient(authentication: .none)
            .makeNotificationService(cache: cache, userID: 1, language: .portugueseBrazil)

        for tab in [NotificationTab.all, .unread, .comments, .subscribers, .likes] {
            #expect(try service.cachedNotes(tab: tab).isEmpty)
        }
        let info: NotificationsInfo = try service.info()
        #expect(info.noteCount == 0)
        #expect(info.lastSyncedAt == nil)
        #expect(try await service.removeNote(noteId: 10_000_000_001) == false)
        #expect(try cache.removeWordpressComAccount(userId: 1))
    }
}
