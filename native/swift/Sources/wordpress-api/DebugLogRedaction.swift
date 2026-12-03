import Foundation
import WordPressAPIInternal

/// Keeps credentials out of what the library prints about a request for debugging.
enum DebugLogRedaction {
    /// Returns the lines `WpNetworkRequest.debugPrint()` prints, with the value of each header that carries a
    /// credential reduced by `redactHeaderValueForLog`, and the body as its size only.
    static func requestLines(method: String, url: String, headers: [String: [String]], body: String?) -> [String] {
        var lines = ["\(method) \(url)"]
        for (name, values) in headers.sorted(by: { $0.key < $1.key }) {
            for value in values {
                lines.append("\(name): \(redactHeaderValueForLog(name: name, value: value))")
            }
        }
        lines.append("")
        if let body {
            lines.append("<body of \(body.utf8.count) bytes, not printed>")
        }
        return lines
    }
}
