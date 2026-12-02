import XCTest

extension SmokeQA {
    func testEditBarInputDelivery() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        try launchPeerTerminal(app, qa, "YEBISU_EDIT_MENU_QA")
        try editPrepare(qa, 0)
        try editPrepare(qa, 1)
        let cases = [
            (QAIds.editBarCopy, "edit_bar_copy"),
            (QAIds.editBarCopyOneLine, "edit_bar_copy_one_line"),
            (QAIds.editBarPaste, "edit_bar_paste"),
            (QAIds.editBarPasteImage, "edit_bar_paste_image"),
            (QAIds.editBarCancel, "edit_bar_cancel")
        ]
        for pointer in [false, true] {
            for (id, counter) in cases {
                let current = try qa.waitState("before edit selection", timeout: 5) { _ in true }
                try pressSettled(qa, QAIds.editSelect, movesKeyboard: false, what: "selection created") {
                    $0.count("edit_selection") > current.count("edit_selection") && $0.bool("selecting") == true
                }
                let before = try qa.waitState("before \(id)", timeout: 5) { _ in true }
                let button = try qa.find(id)
                let coordinate = button.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
                if pointer { coordinate.click() } else { coordinate.tap() }
                try qa.waitState("\(id) handler", timeout: 5) { $0.count(counter) == before.count(counter) + 1 }
            }
        }
    }

    /// The screenshot's conditions: a multi-line selection made by a real pointer drag lower in
    /// the terminal, with the bar at the terminal's top edge. Each button is then tapped or clicked.
    func testEditBarAfterPointerDragSelection() throws {
        continueAfterFailure = true
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        try launchPeerTerminal(app, qa, "YEBISU_EDIT_MENU_QA")
        let cases = [
            (QAIds.editBarCopy, "edit_bar_copy"),
            (QAIds.editBarCopyOneLine, "edit_bar_copy_one_line"),
            (QAIds.editBarPaste, "edit_bar_paste"),
            (QAIds.editBarPasteImage, "edit_bar_paste_image"),
            (QAIds.editBarCancel, "edit_bar_cancel")
        ]
        var missed: [String] = []
        for pointer in [true, false] {
            for (id, counter) in cases {
                let terminal = try qa.find(QAIds.terminalInput)
                let start = terminal.coordinate(withNormalizedOffset: CGVector(dx: 0.08, dy: 0.55))
                let end = terminal.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.7))
                start.click(forDuration: 0.3, thenDragTo: end)
                let selecting = try qa.waitState("selecting after pointer drag", timeout: 5) {
                    $0.bool("selecting") == true
                }
                print("EDITBAR DRAG \(id) pointer=\(pointer) selection=\(selecting.raw["selection"] ?? "nil")")
                let before = try qa.waitState("before \(id)", timeout: 5) { _ in true }
                let button = try qa.find(id)
                let coordinate = button.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
                if pointer { coordinate.click() } else { coordinate.tap() }
                do {
                    try qa.waitState("\(id) handler", timeout: 5) { $0.count(counter) == before.count(counter) + 1 }
                    print("EDITBAR CASE \(id) pointer=\(pointer) delivered")
                } catch {
                    print("EDITBAR CASE \(id) pointer=\(pointer) MISSED: \(error)")
                    missed.append("\(id) pointer=\(pointer)")
                }
                if let after = qa.read(), after.bool("selecting") == true, id != QAIds.editBarCopy, id != QAIds.editBarCopyOneLine {
                    print("EDITBAR CASE \(id) pointer=\(pointer) still selecting after the press")
                }
            }
        }
        XCTAssertEqual(missed, [], "edit bar presses that never reached their handler")
    }
}
