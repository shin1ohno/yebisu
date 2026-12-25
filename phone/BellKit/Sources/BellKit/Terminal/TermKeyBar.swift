/// The keys under a terminal. What an agent's dialog asks for comes first,
/// because a phone shows about nine keys of a row; the rest is reached by
/// scrolling. Letters come from the text field.
///
/// The fork lets the person arrange the rows (`TermKeyLayout`). Its default rows
/// serve a shell and have no digits.
public enum TermKeyBar {
    public static let rows: [[TermKey]] = [
        ["1", "2", "3", "4", "5", "up", "down", "left", "right"],
        [
            "enter", "esc", "tab", "shift+tab", "space", "backspace", "ctrl+c", "ctrl+j", "ctrl+o", "ctrl+r", "ctrl+e",
            "ctrl+d", "ctrl+l", "ctrl+u", "ctrl+w", "ctrl+z", "slash",
        ],
    ].map { row in row.map { TermKey(keys: [$0]) } }
}
