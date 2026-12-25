/// Names by which the UI tests find what they press and read. The texts may change
/// without breaking a test, and VoiceOver never says these names. This file is also
/// a part of the test target.
enum QA {
    static let settings = "settings"
    static let nextQuestion = "question.next"
    static func question(_ hex: String) -> String { "question.\(hex.prefix(8))" }

    static func choice(_ id: String) -> String { "choice.\(id)" }
    static let words = "words"
    static let sendWords = "words.send"
    static let clearWords = "words.clear"
    static let sendForm = "form.send"
    /// The title of what is said in place of the buttons, or above them.
    static let status = "status"
    static let hint = "hint"
    /// Stands at the end of the text a person has to read.
    static let wholeText = "text.whole"

    static let scan = "pairing.scan"
    static let code = "pairing.code"
    static let pair = "pairing.pair"
    static let digits = "pairing.digits"
    static let cancelPairing = "pairing.cancel"

    static let delivery = "settings.delivery"
    static let unpair = "settings.unpair"
    static let waitingDevices = "devices.waiting"
    static let acceptDevice = "devices.accept"
    static let lastPush = "delivery.lastPush"
}
