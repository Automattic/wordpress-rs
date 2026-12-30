import Foundation
import Testing
import WordPressAPI

@Suite
struct NotificationTabTests {
    @Test(arguments: [
        (NotificationTab.all, "All"),
        (NotificationTab.unread, "Unread"),
        (NotificationTab.comments, "Comments"),
        (NotificationTab.subscribers, "Subscribers"),
        (NotificationTab.likes, "Likes")
    ])
    func aTabHasItsName(tab: NotificationTab, name: String) {
        #expect(tab.localizedText(languages: ["en-US"]) == name)
    }
}
