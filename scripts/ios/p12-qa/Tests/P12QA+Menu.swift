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
}
