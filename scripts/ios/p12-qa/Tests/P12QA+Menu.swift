import XCTest

extension P12QA {
    /// After a modal closes the terminal's software keyboard comes up as the OS menu opens and covers
    /// its lower rows (run 2, Toggle Sidebar at y 1028). The menu scrolls, so it is swiped up until
    /// the item can be pressed (at most 3 swipes, logged).
    func scrollMenu(to item: XCUIElement, title: String, caseName: String) {
        let list = springboard.collectionViews.containing(NSPredicate(format: "label BEGINSWITH %@", title)).firstMatch
        var swipes = 0
        while swipes < 3 && list.exists && !item.isHittable { list.swipeUp(); swipes += 1 }
        events.append(["kind": "menu-scroll", "case": caseName, "swipes": swipes, "hittable": item.isHittable,
                       "time": Date().timeIntervalSince1970])
    }

    /// The app's field and panel must be painted by the same live session.
    func palettePainted(_ state: QAState) -> Bool {
        guard let palette = state.raw["palette"] as? [String: Any],
              let session = palette["session"] as? Int,
              palette["open"] as? Bool == true,
              palette["painted_session"] as? Int == session,
              palette["field_focused"] as? Bool == true else { return false }
        return ["panel_bounds", "field_bounds", "selected_bounds"].allSatisfy { key in
            guard let rect = palette[key] as? [Double], rect.count == 4 else { return false }
            return rect.allSatisfy(\.isFinite) && rect[2] > 0 && rect[3] > 0
        }
    }


    func recordPaletteAndClose(_ qa: QAAx) throws {
        let painted = try qa.waitState("native Palette selection painted its current field", timeout: 10) {
            self.palettePainted($0)
        }
        events.append(["kind": "palette-paint", "case": "palette", "time": Date().timeIntervalSince1970,
                       "palette": painted.raw["palette"] ?? NSNull()])
        try qa.press("qa.palette.backdrop", at: CGVector(dx: 0.01, dy: 0.5),
                     what: "backdrop closed the palette before releasing the held request") {
            ($0.raw["palette"] as? [String: Any])?["open"] as? Bool == false
        }
    }

    /// Reuse the fixture's existing state read; no extra query during a held request. A reset's
    /// state is read before its press, so the reset after `boot` records the state after the boot
    /// pick (SH1-420: the text view and its keyboard stay through it).
    func captureInputState(_ state: QAState, step: String) {
        if step == "boot" || step == "reset" || step == "focus" {
            events.append(["kind": "fixture-input-state", "step": step, "time": Date().timeIntervalSince1970,
                           "keyboard": state.keyboard, "rows": state.raw["rows"] ?? NSNull(),
                           "key_bar": state.raw["key_bar"] ?? NSNull(), "input_mode": state.raw["input_mode"] ?? NSNull()])
        }
    }

    /// Takes the screenshot only when the check that the assertions after it make
    /// failed, so the failure keeps its picture and a pass takes none.
    func screenshotOnFailure(_ name: String, _ passed: Bool) {
        if !passed { screenshot(name) }
    }
    func screenshot(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
