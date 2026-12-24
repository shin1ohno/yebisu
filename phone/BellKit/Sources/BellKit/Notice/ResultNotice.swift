extension NoticeContent {
    /// How the identifiers of result notices start.
    public static let resultPrefix = "bell.result."

    /// Tells the person how a press behind a closed app ended. `nil` when that
    /// needs no notice of its own: the agent goes on.
    ///
    /// It takes the place of an earlier result for the same question, and a tap
    /// opens the question.
    public static func result(_ report: AnswerReport, for question: QuestionId) -> (id: String, content: Self)? {
        guard report.needsNotice else { return nil }
        let content = Self(
            title: report.title, subtitle: "", body: report.body, category: .open, urgency: .timeSensitive, sound: true,
            badge: nil, userInfo: NoticeTicket.userInfo(push: nil, question: question)
        )
        return (resultPrefix + question.hex, content)
    }
}
