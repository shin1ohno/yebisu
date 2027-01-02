import BellKit
import SwiftUI

/// The place of the buttons: what can be answered now, or why nothing can, and how
/// the last answer ended.
struct AnswerArea: View {
    let page: QuestionPage
    let reader: QuestionReader
    /// Whether the buttons that answer take presses yet.
    let isReady: Bool
    let press: @MainActor (AnswerContent, Card) -> Void
    let askAgain: @MainActor () -> Void
    let retry: @MainActor () -> Void
    @Environment(AppState.self) private var state

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            switch page.stage {
            case .loading:
                BusyLine(text: Strings.loadingQuestion)
            case .sending:
                BusyLine(text: Strings.sending)
            case let .open(offers):
                if let report = page.report { ReportLine(report: report) }
                if let card = page.card {
                    AnswerControls(card: card, offers: offers, reader: reader, isReady: isReady, retry: retry) { press($0, card) }
                }
                // The second way only: a device that is paired anew must be accepted too.
                if page.report?.end == .decided(.unauthorized) {
                    Button(Strings.pairAgain) { state.show(.pairing) }.font(.footnote)
                }
            case .unknown:
                StatusLine(tone: .failure, title: Strings.cannotLoadQuestion, detail: Strings.problem(HubClient.Failure.unreachable))
                wideButton(Strings.retry, retry)
            case .terminalOnly:
                StatusLine(tone: .caution, title: Strings.answerAtTerminal, detail: Strings.terminalOnly)
            case .hostNotice:
                StatusLine(tone: .caution, title: Strings.nothingToAnswer, detail: Strings.hostNotice)
            case .hostUnreachable:
                if let report = page.report { ReportLine(report: report) } else {
                    StatusLine(tone: .caution, title: Strings.cannotAnswerNow, detail: Strings.hostAway)
                }
            case .undecided:
                ReportLine(report: page.report ?? AnswerReport(.undecided))
                wideButton(Strings.askAgain, askAgain)
            case .refused:
                if let report = page.report { ReportLine(report: report) }
                wideButton(Strings.refreshNow) { Task { await state.refresh() } }
            case let .ended(reason):
                if let report = page.report { ReportLine(report: report) } else {
                    let isNotice = page.card?.isHostNotice == true
                    StatusLine(
                        tone: .caution, title: reason.words(about: page.card),
                        detail: isNotice ? Strings.noticeOver : Strings.questionOver
                    )
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func wideButton(_ title: String, _ action: @escaping @MainActor () -> Void) -> some View {
        Button(action: action) { Text(verbatim: title).frame(maxWidth: .infinity) }
            .buttonStyle(.bordered)
            .controlSize(.large)
    }
}

private struct BusyLine: View {
    let text: String

    var body: some View {
        HStack(spacing: 10) {
            ProgressView()
            Text(verbatim: text).foregroundStyle(.secondary).accessibilityIdentifier(QA.status)
        }
        .frame(minHeight: 44)
    }
}

/// How an answer ended, in BellKit's words.
private struct ReportLine: View {
    let report: AnswerReport

    var body: some View { StatusLine(tone: report.tone, title: report.title, detail: report.body) }
}

private struct StatusLine: View {
    let tone: AnswerReport.Tone
    let title: String
    let detail: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: symbol).foregroundStyle(color).imageScale(.large).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: title).font(.headline).accessibilityIdentifier(QA.status)
                Text(verbatim: detail).font(.subheadline).foregroundStyle(.secondary)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private var symbol: String {
        switch tone {
        case .success: "checkmark.circle.fill"
        case .caution: "exclamationmark.circle.fill"
        case .failure: "xmark.octagon.fill"
        }
    }

    private var color: Color {
        switch tone {
        case .success: .green
        case .caution: .orange
        case .failure: .red
        }
    }
}

/// The buttons and the field of an open question.
private struct AnswerControls: View {
    let card: Card
    let offers: Offers
    let reader: QuestionReader
    let isReady: Bool
    let retry: @MainActor () -> Void
    let press: @MainActor (AnswerContent) -> Void
    @Environment(Drafts.self) private var drafts

    var body: some View {
        let form = drafts.form(for: card)
        // A form has a field in each part that takes words. This one is for words
        // about the question as a whole.
        let takesWords = offers.wordsNeed != nil && (!offers.form || card.reply != .none)
        if takesWords {
            WordsField(card: card, prompt: prompt, needsPerson: offers.wordsNeed == .presence, isReady: isReady, press: press)
        }
        // Somebody who has written something wants to send it. A permission next to
        // it would drop the words.
        if !takesWords || form.words.isEmpty {
            if offers.form {
                sendForm(form)
            } else if card.kind == .approval || card.kind == .plan {
                permission
            }
        } else if offers.form || card.kind == .choice {
            Hint(text: Strings.wordsFirst)
        }
    }

    private var prompt: String {
        switch card.kind {
        case .approval: Strings.replyInstead
        case .plan: Strings.replyToPlan
        case .choice: offers.form ? Strings.replyToAll : Strings.ownWords
        case .text: Strings.reply
        }
    }

    // MARK: A permission

    @ViewBuilder private var permission: some View {
        let lasting = offers.choices.filter { $0.effect == .allowMore }
        let once = offers.choices.filter { $0.effect != .allowMore }
        let obstacle = offers.choices.contains(where: needsWholeText) ? self.obstacle : nil
        if once.contains(where: needsWholeText) {
            Hint(text: obstacle ?? Strings.presenceNext)
        } else if !reader.hasSeenEnd {
            Hint(text: Strings.moreBelow)
        }
        if obstacle != nil, case .failed = reader.whole {
            Button(Strings.retry, action: retry).buttonStyle(.bordered)
        }
        ForEach(lasting) { choice in
            Hint(text: Strings.lastingNeeds(choice.label))
            button(choice, isBlocked: obstacle != nil)
        }
        // Refusing on the left, allowing on the right, always.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) { ForEach(once) { button($0, isBlocked: obstacle != nil) } }
            VStack(spacing: 12) { ForEach(once) { button($0, isBlocked: obstacle != nil) } }
        }
    }

    private func button(_ choice: CardChoice, isBlocked: Bool) -> some View {
        ChoiceButton(choice: choice) {
            if let content = card.answer(picking: choice.id) { press(content) }
        }
        .disabled(!isReady || (isBlocked && needsWholeText(choice)))
    }

    private func needsWholeText(_ choice: CardChoice) -> Bool {
        card.answer(picking: choice.id).map(card.needsWholeText) ?? false
    }

    /// Why a dangerous permission cannot be given yet: the person has not seen all
    /// of what it allows.
    private var obstacle: String? {
        switch reader.whole {
        case .waiting, .loading: Strings.loadingBeforeAllow
        case let .failed(problem): "\(Strings.noWholeText)\(problem)"
        case .ready: reader.hasSeenEnd ? nil : Strings.readBeforeAllow
        }
    }

    // MARK: A form

    @ViewBuilder private func sendForm(_ form: AnswerForm) -> some View {
        let content = form.content
        switch content {
        case .success: EmptyView()
        case let .failure(.unanswered(part)):
            Hint(text: Strings.unanswered(card.parts.indices.contains(part) ? card.parts[part].header : ""))
        case let .failure(.text(_, problem)):
            Hint(text: AnswerReport(.unsendable(problem)).body)
        }
        Button {
            if case let .success(content) = content { press(content) }
        } label: {
            Text(verbatim: Strings.sendAnswer).frame(maxWidth: .infinity)
        }
        .buttonStyle(.borderedProminent)
        .controlSize(.large)
        .disabled(!isReady || !isComplete(content))
        .accessibilityIdentifier(QA.sendForm)
    }

    private func isComplete(_ content: Result<AnswerContent, AnswerForm.Problem>) -> Bool {
        if case .success = content { true } else { false }
    }
}

struct Hint: View {
    let text: String

    var body: some View {
        Text(verbatim: text)
            .font(.footnote).foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier(QA.hint)
    }
}

/// One choice as a button. Refusing is red, allowing once stands out, and a lock
/// says that iOS will ask for the person.
struct ChoiceButton: View {
    let choice: CardChoice
    let action: @MainActor () -> Void

    var body: some View {
        Group {
            if choice.effect == .allow {
                Button(action: action) { label }.buttonStyle(.borderedProminent)
            } else {
                Button(action: action) { label }.buttonStyle(.bordered).tint(choice.effect == .deny ? .red : nil)
            }
        }
        .controlSize(.large)
        .accessibilityHint(Text(verbatim: choice.need == .presence ? Strings.presenceHint : ""))
        .accessibilityIdentifier(QA.choice(choice.id))
    }

    private var label: some View {
        HStack(spacing: 6) {
            if choice.need == .presence { Image(systemName: "lock.fill").accessibilityHidden(true) }
            Text(verbatim: choice.label).multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity, minHeight: 28)
    }
}
