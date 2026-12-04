import Foundation
import WordPressAPIInternal

extension ActivityLogContent {
    /// The activity's description as runs to show, in order. Their `text` put together is the
    /// whole description.
    public var styledRuns: [StyledTextRun] {
        activityLogContentStyledRuns(content: self)
    }
}
