import UIKit

/// One text with a selection and a marked range, all in UTF-16 units.
final class ProbeDocument {
    let id: Int
    var text = NSMutableString(string: "")
    var marked: NSRange?
    var selection = NSRange(location: 0, length: 0)

    init(id: Int) { self.id = id }

    func clamp(_ range: NSRange) -> NSRange {
        let start = min(max(range.location, 0), text.length)
        let end = min(max(range.location + range.length, start), text.length)
        return NSRange(location: start, length: end - start)
    }

    /// `insertText:`: replaces the marked text, or the selection without one.
    func insert(_ string: String) {
        replace(marked ?? selection, with: string)
        marked = nil
    }

    func mark(_ string: String, selected: NSRange) {
        let target = marked ?? selection
        let length = (string as NSString).length
        text.replaceCharacters(in: target, with: string)
        marked = length == 0 ? nil : NSRange(location: target.location, length: length)
        let start = min(max(selected.location, 0), length)
        let end = min(start + max(selected.length, 0), length)
        selection = NSRange(location: target.location + start, length: end - start)
    }

    func replace(_ range: NSRange, with string: String) {
        let range = clamp(range)
        text.replaceCharacters(in: range, with: string)
        selection = NSRange(location: range.location + (string as NSString).length, length: 0)
    }

    func deleteBackward() {
        if selection.length > 0 {
            replace(selection, with: "")
            return
        }
        guard selection.location > 0 else { return }
        let character = text.rangeOfComposedCharacterSequence(at: selection.location - 1)
        let within = marked
        replace(character, with: "")
        if let within, within.location <= character.location, NSMaxRange(character) <= NSMaxRange(within) {
            let length = within.length - character.length
            marked = length == 0 ? nil : NSRange(location: within.location, length: length)
        }
    }

    /// Removes `length` units from the front; the rest and the cursor stay together.
    func dropFront(_ length: Int) {
        text.deleteCharacters(in: NSRange(location: 0, length: length))
        selection = clamp(NSRange(location: max(selection.location - length, 0), length: selection.length))
    }

    func reset(to string: String) {
        text = NSMutableString(string: string)
        marked = nil
        selection = NSRange(location: text.length, length: 0)
    }
}

final class ProbePosition: UITextPosition {
    let offset: Int
    init(_ offset: Int) { self.offset = offset }
}

final class ProbeRange: UITextRange {
    let range: NSRange
    init(_ range: NSRange) { self.range = range }
    override var start: UITextPosition { ProbePosition(range.location) }
    override var end: UITextPosition { ProbePosition(NSMaxRange(range)) }
    override var isEmpty: Bool { range.length == 0 }
}

func pair(_ range: NSRange?) -> Any {
    guard let range else { return NSNull() }
    return [range.location, range.length]
}
