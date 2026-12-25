import Foundation

extension TermScreen {
    /// What VoiceOver reads for each row; empty for a row that says nothing. Lines
    /// of frames, bars, spinners and icons of special fonts are drawing and are
    /// left out. Everything else is read as it stands, because a person may decide
    /// by it.
    public var spokenRows: [String] {
        rows.map { row in
            let text = row.map { run in run.hidden ? " " : String(run.text.map { Self.isDrawing($0) ? " " : $0 }) }.joined()
            return text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        }
    }

    private static func isDrawing(_ character: Character) -> Bool {
        guard let scalar = character.unicodeScalars.first else { return true }
        switch scalar.value {
        case 0x2500...0x259F, // frames and blocks
             0x2800...0x28FF, // Braille dots, which are spinners here
             0xE000...0xF8FF, 0xF0000...0x10FFFF: // private use, the icons of special fonts
            return true
        default:
            return false
        }
    }
}

extension DiffLine {
    /// What VoiceOver reads for a line, where colour and column say it to others.
    public var spoken: String {
        let number = (new ?? old).map { "\($0)行目" } ?? ""
        return [spokenMark, number, text.trimmingCharacters(in: .whitespaces)].filter { !$0.isEmpty }.joined(separator: "、")
    }
}
