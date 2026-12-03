import Foundation
import Testing
@testable import WordPressAPI
@testable import WordPressAPIInternal

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

@Suite("Download errors")
struct DownloadErrorTests {
    static let destination = URL(fileURLWithPath: "/downloads/image")

    @Test(
        "A file URLSession couldn't write is DownloadFileUnwritable",
        arguments: [
            URLError(.cannotWriteToFile) as Error,
            URLError(.cannotCreateFile),
            NSError(domain: NSPOSIXErrorDomain, code: Int(ENOSPC)),
            CocoaError(.fileWriteOutOfSpace),
            // A full disk can surface as an unexpected error with the system's error underneath.
            NSError(
                domain: NSURLErrorDomain,
                code: NSURLErrorUnknown,
                userInfo: [NSUnderlyingErrorKey: NSError(domain: NSPOSIXErrorDomain, code: Int(ENOSPC))]
            )
        ]
    )
    func fileWriteFailures(error: Error) {
        let result = moveDownload(from: nil, to: Self.destination, response: nil, error: error)

        guard case .failure(let failure) = result,
            case .DownloadFileUnwritable(let filePath) = failure as? RequestExecutionError
        else {
            Issue.record("Expected DownloadFileUnwritable, got \(result)")
            return
        }
        #expect(filePath == Self.destination.path)
    }

    @Test(
        "A network failure is passed on as it is",
        arguments: [URLError(.notConnectedToInternet) as Error, URLError(.cancelled), URLError(.timedOut)]
    )
    func networkFailures(error: Error) {
        let result = moveDownload(from: nil, to: Self.destination, response: nil, error: error)

        guard case .failure(let failure) = result else {
            Issue.record("Expected a failure, got \(result)")
            return
        }
        #expect((failure as NSError).domain == (error as NSError).domain)
        #expect((failure as NSError).code == (error as NSError).code)
    }
}
