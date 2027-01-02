@testable import BellKit

extension HubSession {
    /// The questions after everything that has happened so far. The session's copy
    /// follows the feed only once it is on disk, which can be after an answer's end,
    /// so a test that reads `snapshot` then may still see the answer on its way.
    func settledInbox() async -> QuestionInbox {
        await takePushes()
        return snapshot.inbox
    }
}
