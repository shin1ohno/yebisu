import BellKit
import SwiftUI

struct WatchRoot: View {
    @Environment(WatchModel.self) private var model
    @Environment(\.scenePhase) private var phase

    var body: some View {
        @Bindable var model = model
        NavigationStack(path: $model.path) {
            // The identity keeps what belongs to one question, such as dictated words
            // and picked options, away from the next one: a tap on a notice puts that in
            // the same place.
            QuestionList().navigationDestination(for: Card.self) { QuestionPage(card: $0).id($0.digest) }
        }
        .fullScreenCover(item: $model.ended) { ResultPage(result: $0.result) }
        .sheet(isPresented: $model.showsEnrolment) { EnrolmentPage() }
        // Only while somebody looks: every look wakes the iPhone.
        .task(id: phase) { if phase == .active { await model.follow() } }
    }
}

private struct QuestionList: View {
    /// Below this the list is as good as new.
    private static let freshMs: UInt64 = 60_000

    @Environment(WatchModel.self) private var model

    var body: some View {
        let entries = model.questions?.entries ?? []
        List {
            if let problem = model.problem, !entries.isEmpty || model.needsEnrolment { ProblemRow(problem: problem) }
            if model.needsEnrolment {
                Button { model.showsEnrolment = true } label: { Label(Strings.enrol, systemImage: "applewatch") }
                    .accessibilityIdentifier("enrol")
            }
            ForEach(entries) { entry in
                NavigationLink(value: entry.card) { QuestionRow(entry: entry) }
                    .accessibilityIdentifier("question")
            }
            if let questions = model.questions, questions.more > 0 {
                Text(Strings.more(questions.more)).font(.caption2).foregroundStyle(.secondary)
            }
            if let age = model.questions?.ageMs, age > Self.freshMs {
                Text(Strings.old).font(.caption2).foregroundStyle(.secondary)
            }
        }
        .overlay { if entries.isEmpty, !model.needsEnrolment { EmptyList() } }
        .navigationTitle(Strings.title)
    }
}

/// Why there is nothing to see: nobody asks, the iPhone does not answer, or it has
/// not answered yet.
private struct EmptyList: View {
    @Environment(WatchModel.self) private var model

    var body: some View {
        if let problem = model.problem {
            ContentUnavailableView(problem.title, systemImage: "iphone.slash", description: Text(problem.message))
                .accessibilityIdentifier("phone-unreachable")
        } else if let questions = model.questions {
            // Some may wait all the same, and the line about them says so.
            if questions.more == 0 { ContentUnavailableView(Strings.nobodyWaits, systemImage: "checkmark.circle") }
        } else {
            ProgressView()
        }
    }
}

/// Above a list from before the iPhone went away, and above the way to enrol.
private struct ProblemRow: View {
    let problem: WatchDesk.Problem

    private var symbol: String { problem == .refused(.notEnrolled) ? "applewatch.slash" : "iphone.slash" }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Label(problem.title, systemImage: symbol).font(.caption.weight(.semibold)).foregroundStyle(.orange)
            Text(problem.message).font(.caption2).foregroundStyle(.secondary)
        }
        .accessibilityIdentifier("phone-unreachable")
    }
}

private struct QuestionRow: View {
    let entry: WatchQuestions.Entry

    var body: some View {
        let text = CardText(entry.card)
        VStack(alignment: .leading, spacing: 2) {
            Text(verbatim: text.title).font(.headline).lineLimit(2)
            Text(verbatim: text.origin).font(.caption2).foregroundStyle(.secondary).lineLimit(2)
            if entry.hostUnreachable {
                Text(Strings.hostUnreachable).font(.caption2).foregroundStyle(.orange)
            }
        }
        .privacySensitive()
    }
}

/// Has the iPhone vouch for this watch, while this page is open.
struct EnrolmentPage: View {
    @Environment(WatchModel.self) private var model
    @State private var attempt = 0

    var body: some View {
        ScrollView {
            VStack(spacing: 10) {
                Image(systemName: "applewatch").font(.title2)
                Text(Strings.enrolReason).font(.footnote)
                if let problem = model.enrolmentProblem {
                    Text(problem.title).font(.headline)
                    Text(problem.message).font(.footnote).foregroundStyle(.secondary)
                    if problem != .refused(.needsPhone) { Button(Strings.retry) { attempt += 1 } }
                } else {
                    ProgressView()
                    Text(Strings.enrolling).font(.footnote).foregroundStyle(.secondary)
                }
            }
            .multilineTextAlignment(.center)
        }
        .task(id: attempt) { await model.enrol() }
    }
}
