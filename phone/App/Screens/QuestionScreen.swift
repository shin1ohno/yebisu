import BellKit
import SwiftUI

/// One question: what is asked, the complete text behind it, and the way to answer.
///
/// `QuestionPage` decides what can be pressed. Every button holds the very card it
/// was drawn for, so a card that changes under a finger cannot get an answer that
/// was meant for the one before.
struct QuestionScreen: View {
    let question: QuestionId
    @Environment(AppState.self) private var state
    @Environment(Drafts.self) private var drafts
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.verticalSizeClass) private var height
    @State private var reader = QuestionReader()
    @State private var isSending = false
    /// The card whose buttons take presses. They wait a moment after they appear:
    /// the second of two quick taps on what stood there before, such as "try
    /// again", must not allow anything.
    @State private var ready: CardDigest?
    @State private var attempt = 0

    /// Whenever one of these changes there may be more to load.
    private struct Need: Hashable {
        let digest: CardDigest?
        let isOver: Bool
        let isOnline: Bool
        let attempt: Int
    }

    var body: some View {
        let page = page
        layout(page)
            .navigationTitle(page.card?.kind.label ?? Strings.unknownQuestion)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                // At the top: a second tap must not hit an answer to the next question.
                ToolbarItem(placement: .topBarTrailing) {
                    if let next = state.inbox.next(after: question) {
                        Button(Strings.nextQuestion, systemImage: "arrow.forward") { state.show(.question(next)) }
                            .accessibilityIdentifier(QA.nextQuestion)
                    }
                }
            }
            .task(id: need) {
                let item = state.inbox.item(question)
                await reader.load(question, card: item?.card, isOver: isOver(item), from: state)
            }
            .task(id: openCard(page)) {
                ready = nil
                guard let card = openCard(page) else { return }
                try? await Task.sleep(for: .milliseconds(500))
                if !Task.isCancelled { ready = card }
            }
            .onAppear { if page.card != nil { state.didShow(question) } }
            .onChange(of: page.card?.digest) { _, digest in
                if digest != nil { state.didShow(question) }
            }
            .onDisappear { state.didHide(question) }
            .tells(page.report)
    }

    /// The buttons stand below the text and not over it, so that nothing counts as
    /// seen that was behind them, and nothing that loads above can move them.
    ///
    /// Large text, or a phone on its side, needs the whole screen for reading. Then
    /// the buttons follow the text.
    private func layout(_ page: QuestionPage) -> some View {
        let hasRoom = !typeSize.isAccessibilitySize && height != .compact
        return VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    asked(page)
                    if !hasRoom { answers(page) }
                    QuestionLinks(question: question, page: page)
                }
                .padding()
                .frame(maxWidth: 720, alignment: .leading)
                .frame(maxWidth: .infinity)
            }
            .scrollDismissesKeyboard(.interactively)
            if hasRoom {
                Divider()
                answers(page)
                    .padding(.horizontal)
                    .padding(.vertical, 12)
                    .frame(maxWidth: 720)
                    .frame(maxWidth: .infinity)
                    .background(.bar)
            }
        }
    }

    @ViewBuilder private func asked(_ page: QuestionPage) -> some View {
        if let card = page.card {
            QuestionHead(heading: card.title, asker: card.asker, askedMs: card.askedMs)
            QuestionContent(card: card, reader: reader, isOpen: openCard(page) != nil, isReady: isReady(page)) { answer($0, to: card) }
        } else if let brief = page.brief {
            QuestionHead(heading: brief.heading, asker: brief.asker, askedMs: nil)
            TextBlock(text: ShownText(brief.body), isCode: false)
        }
    }

    private var page: QuestionPage {
        QuestionPage(
            state.inbox.item(question), lookup: reader.lookup, report: state.reports[question],
            answered: drafts.answered[question], isSending: isSending, hubNowMs: state.hubNowMs
        )
    }

    private var need: Need {
        let item = state.inbox.item(question)
        return Need(digest: item?.card?.digest, isOver: isOver(item), isOnline: state.status == .online, attempt: attempt)
    }

    private func isOver(_ item: QuestionInbox.Item?) -> Bool {
        if case .ended = item?.standing { true } else { false }
    }

    /// The card that can be answered now.
    private func openCard(_ page: QuestionPage) -> CardDigest? {
        if case .open = page.stage { page.card?.digest } else { nil }
    }

    private func isReady(_ page: QuestionPage) -> Bool {
        let card = openCard(page)
        return card != nil && card == ready
    }

    private func answers(_ page: QuestionPage) -> some View {
        AnswerArea(
            page: page, reader: reader, isReady: isReady(page), press: answer, askAgain: askAgain, retry: { attempt += 1 }
        )
    }

    // MARK: Answering

    private func answer(_ content: AnswerContent, to card: Card) {
        guard !isSending else { return }
        isSending = true
        drafts.willAnswer(card)
        let evidence = reader.seen(for: card)
        Task {
            await state.answer(content, to: card, evidence: evidence)
            isSending = false
        }
    }

    private func askAgain() {
        guard !isSending else { return }
        isSending = true
        Task {
            await state.askAgain(question)
            // The envelope lives only as long as the process. Without it the hub's
            // next state tells whether the question is still open.
            if state.inbox.item(question)?.standing == .undecided { await state.refresh() }
            isSending = false
        }
    }
}

extension View {
    /// Says and lets feel how an answer ended, for a person who does not look.
    fileprivate func tells(_ report: AnswerReport?) -> some View {
        onChange(of: report) { _, report in
            guard let report else { return }
            AccessibilityNotification.Announcement("\(report.title)。\(report.body)").post()
        }
        .sensoryFeedback(trigger: report) { _, report in
            switch report?.tone {
            case .success: .success
            case .caution: .warning
            case .failure: .error
            case nil: nil
            }
        }
    }
}

/// What is asked, by whom, and since when.
private struct QuestionHead: View {
    let heading: String
    let asker: String
    let askedMs: UInt64?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if !heading.isEmpty {
                Text(verbatim: heading).font(.title3.weight(.semibold)).accessibilityAddTraits(.isHeader)
            }
            Text(verbatim: asker).font(.subheadline).foregroundStyle(.secondary)
            if let askedMs { AgeText(sinceMs: askedMs) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The ways to look further before an answer.
private struct QuestionLinks: View {
    let question: QuestionId
    let page: QuestionPage
    @Environment(AppState.self) private var state

    var body: some View {
        if page.card != nil, !isOver {
            VStack(alignment: .leading, spacing: 12) {
                NavigationLink(value: AppState.Route.changes(question)) {
                    Label(Strings.changes, systemImage: "plusminus")
                }
                if let (host, agent) = state.agent(asking: question), agent.terminal, host.reachable {
                    NavigationLink(value: AppState.Route.terminal(host: host.host, agent: agent)) {
                        Label(Strings.terminal, systemImage: "terminal")
                    }
                }
            }
            .buttonStyle(.bordered)
        }
    }

    private var isOver: Bool { if case .ended = page.stage { true } else { false } }
}
