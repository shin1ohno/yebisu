import XCTest

extension SmokeQA {
    /// Selects the real application menu item; SpringBoard owns the menu.
    func choosePaletteMenu(_ app: XCUIApplication) throws {
        let board = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let bar = board.statusBars.containing(.button, identifier: "yebisu").firstMatch
        let menu = bar.buttons.matching(NSPredicate(format: "label == %@", "yebisu")).firstMatch
        if menu.exists {
            // The previous selection can leave the menu bar visible. Tapping its
            // nested static text as the app name would open, then close, the menu.
        } else if ProcessInfo.processInfo.operatingSystemVersion.majorVersion >= 27 {
            let name = board.statusBars.staticTexts.matching(NSPredicate(format: "label == %@", "yebisu")).firstMatch
            if !name.waitForExistence(timeout: 3) {
                let top = board.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0))
                top.press(forDuration: 0.2,
                          thenDragTo: board.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.15)),
                          withVelocity: .slow, thenHoldForDuration: 0.5)
            }
            XCTAssertTrue(name.waitForExistence(timeout: 10), "application name missing from status bar")
            name.tap()
        } else {
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.001))
                .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.09)))
        }
        XCTAssertTrue(menu.waitForExistence(timeout: 10), "native menu bar not revealed")
        let screen = board.frame
        let barFrame = bar.frame
        let barScale: CGFloat = abs(barFrame.width * 2 - screen.width) < 1 ? 2 : 1
        let scaledBar = barFrame.applying(CGAffineTransform(scaleX: barScale, y: barScale))
        let reported = menu.frame
        let buttonScale: CGFloat = abs(reported.height * 2 - scaledBar.height) < 1 ? 2 : 1
        let target = reported.applying(CGAffineTransform(scaleX: buttonScale, y: buttonScale))
        XCTAssertTrue(scaledBar.contains(target), "native menu button frame lies outside the status bar")
        if buttonScale == 1 {
            menu.tap()
        } else {
            app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(
                dx: target.midX - app.frame.minX, dy: target.midY - app.frame.minY)).tap()
        }
        let item = board.buttons.matching(NSPredicate(format: "label == %@ OR label BEGINSWITH %@",
                                                       "Command Palette", "Command Palette　")).firstMatch
        let exists = item.waitForExistence(timeout: 10)
        if !exists {
            let hierarchy = XCTAttachment(string: board.debugDescription)
            hierarchy.name = "palette-menu-springboard-hierarchy"
            hierarchy.lifetime = .keepAlways
            add(hierarchy)
        }
        XCTAssertTrue(exists, "native Palette menu item missing")
        let list = board.collectionViews.containing(NSPredicate(format: "label BEGINSWITH %@", "Command Palette")).firstMatch
        for _ in 0..<3 where !item.isHittable && list.exists { list.swipeUp() }
        XCTAssertTrue(item.isEnabled && item.isHittable, "native Palette menu item unavailable")
        item.tap()
        let closed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: item)
        XCTAssertEqual(XCTWaiter().wait(for: [closed], timeout: 5), .completed, "native menu did not close")
    }
}
