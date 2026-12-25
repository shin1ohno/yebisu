/// Whether the bare numbers on a notice's buttons can only mean its options.
///
/// The categories of notices are fixed before anybody asks, so their buttons say
/// "1" and "2" and never what they pick. Any other number beside them can turn a
/// press into the wrong answer: a question that lists its options itself in
/// another order, or an option called "2" that is the first one.
enum ButtonNumbers {
    /// Whether neither the question's words nor the options' names use a number
    /// of the `choices` buttons for something else.
    static func areClear(_ choices: [CardChoice], under text: String) -> Bool {
        let buttons = 1...max(1, choices.count)
        return numbers(in: text).filter(\.counts).allSatisfy { !buttons.contains($0.value) }
            && choices.enumerated().allSatisfy { index, choice in
                numbers(in: choice.label).allSatisfy { !buttons.contains($0.value) || $0.value == index + 1 }
            }
    }

    private struct Number {
        let value: Int
        /// False where a sentence uses it for something that is no option:
        /// "S3", "2つ".
        let counts: Bool
    }

    /// The whole numbers of a text, in digits of any script, in circles or in
    /// brackets. Versions and times such as 3.12 or 10:30 are none.
    private static func numbers(in text: String) -> [Number] {
        let scalars = Array(text.unicodeScalars)
        var found: [Number] = []
        var index = 0
        while index < scalars.count {
            let start = index
            guard let first = value(scalars[start]) else {
                index += 1
                continue
            }
            var number: Int? = first
            index += 1
            if digit(scalars[start]) != nil {
                while index < scalars.count {
                    if let next = digit(scalars[index]) {
                        number = number.flatMap { $0 < 1_000 ? $0 * 10 + next : nil }
                    } else if ".:".unicodeScalars.contains(scalars[index]), index + 1 < scalars.count,
                              digit(scalars[index + 1]) != nil {
                        number = nil
                    } else {
                        break
                    }
                    index += 1
                }
            }
            let after = scalars[index...]
            // 一 counts in "一、" and "一つ目", and is part of a word in "一部".
            if scalars[start].properties.isIdeographic, after.first?.properties.isAlphabetic == true,
               !after.starts(with: "つ目".unicodeScalars) { continue }
            guard let number else { continue }
            let joined = start > 0 && scalars[start - 1].isASCII && scalars[start - 1].properties.isAlphabetic
            found.append(Number(value: number, counts: !joined && !isAmount(after)))
        }
        return found
    }

    /// "2つ" says how many. "2つ目" says which.
    private static func isAmount(_ after: ArraySlice<Unicode.Scalar>) -> Bool {
        let word = after.drop { $0 == " " }
        return word.first == "つ" && word.dropFirst().first != "目"
    }

    private static func digit(_ scalar: Unicode.Scalar) -> Int? {
        scalar.properties.numericType == .decimal ? value(scalar) : nil
    }

    private static func value(_ scalar: Unicode.Scalar) -> Int? {
        scalar.properties.numericValue.flatMap { Int(exactly: $0) }
    }
}
