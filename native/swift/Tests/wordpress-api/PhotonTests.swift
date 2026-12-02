import Foundation
import Testing
import WordPressAPI

struct PhotonTests {

    @Test
    func resizesAnImageThroughPhoton() throws {
        let url = try #require(URL(string: "https://example.com/a/b.JPG?w=100#top"))
        #expect(
            url.photonURL(size: .width(width: 800)).absoluteString
                == "https://i0.wp.com/example.com/a/b.JPG?quality=80&strip=info&w=800&ssl=1"
        )
    }

    @Test
    func passesQualityAndCrop() throws {
        let url = try #require(URL(string: "http://example.com/a.png"))
        #expect(
            url.photonURL(size: .crop(width: 300, height: 200), quality: 65).absoluteString
                == "https://i0.wp.com/example.com/a.png?quality=65&strip=info&resize=300,200"
        )
    }

    @Test
    func leavesNonImagesUnchanged() throws {
        let url = try #require(URL(string: "https://example.com/page"))
        #expect(url.photonURL(size: .width(width: 800)) == url)
    }

    @Test
    func recognisesPhotonAndMshotsURLs() throws {
        #expect(try #require(URL(string: "https://i12.wp.com/example.com/a.jpg")).isPhotonURL)
        #expect(try !#require(URL(string: "https://files.wp.com/a.jpg")).isPhotonURL)
        #expect(try #require(URL(string: "https://s0.wp.com/mshots/v1/example.com")).isMshotsURL)
    }
}
