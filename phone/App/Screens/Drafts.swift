import BellKit
import Observation

/// What the person has begun on the pages, kept while the app lives: half-written
/// answers survive a look at another question or a change of the window's size.
///
/// It is never written to a file, because it holds the person's words.
@MainActor
@Observable
final class Drafts {
    private var forms: [QuestionId: AnswerForm] = [:]
    /// The card that the last answer to a question was given to.
    private(set) var answered: [QuestionId: CardDigest] = [:]
    /// Something to tell although the page it is about has gone.
    var message: String?

    /// The form as the person left it. It belongs to one card: for another card
    /// under the same question it starts empty.
    func form(for card: Card) -> AnswerForm {
        guard let form = forms[card.question], form.card.digest == card.digest else { return AnswerForm(card: card) }
        return form
    }

    func keep(_ form: AnswerForm) { forms[form.card.question] = form }

    func willAnswer(_ card: Card) { answered[card.question] = card.digest }

    func forgetAll() { (forms, answered) = ([:], [:]) }
}
