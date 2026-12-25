import XCTest

/// One named screenshot of each page, after the page has shown what it is about.
final class ScreenshotTests: PageTestCase {
    @MainActor
    func testList() {
        for isDark in [false, true] {
            let app = open("list", dark: isDark)
            // The ones that wait longest stand first.
            for name in ["text", "plan", "parts"] { see(Self.question(name), in: app) }
            keepScreenshot(isDark ? "list-dark" : "list")
            app.terminate()
        }
    }

    @MainActor
    func testEmptyList() {
        let app = open("empty")
        read("待っているエージェントはありません。", in: app)
        keepScreenshot("list-empty")
    }

    @MainActor
    func testApproval() {
        for isDark in [false, true] {
            let app = open("approval", dark: isDark)
            see("choice.c1", in: app)
            read("git push origin main", in: app)
            keepScreenshot(isDark ? "detail-approval-dark" : "detail-approval")
            app.terminate()
        }
    }

    @MainActor
    func testChange() {
        let app = open("diff")
        see("choice.c1", in: app)
        read("+++ b/src/設定.rs", in: app)
        keepScreenshot("detail-diff")
    }

    @MainActor
    func testChoice() {
        let app = open("choice")
        for id in ["choice.c1", "choice.c2", "choice.c3"] { see(id, in: app) }
        keepScreenshot("detail-choice")
    }

    @MainActor
    func testParts() {
        let app = open("parts")
        see("choice.a1", in: app)
        see(QA.sendForm, in: app)
        keepScreenshot("detail-parts")
    }

    @MainActor
    func testHighRisk() {
        let app = open("highrisk")
        expectEnabled("choice.c1", in: app)
        read("rm -rf ~/build/cache", in: app)
        keepScreenshot("detail-highrisk")
    }

    @MainActor
    func testPlanAndText() {
        var app = open("plan")
        see("choice.c1", in: app)
        keepScreenshot("detail-plan")
        app.terminate()
        app = open("text")
        see(QA.words, in: app)
        keepScreenshot("detail-text")
    }

    @MainActor
    func testOffline() {
        let app = open("offline")
        see("choice.c1", in: app)
        keepScreenshot("detail-offline")
    }

    @MainActor
    func testPairing() {
        let form = open("pairing")
        see(QA.scan, in: form)
        keepScreenshot("pairing")
        form.terminate()
        // The sample shows the digits for about five seconds.
        let digits = open("pairing", ["-pairLink", PairingTests.link])
        see(QA.digits, in: digits)
        keepScreenshot("pairing-digits")
    }

    @MainActor
    func testSettings() {
        let app = open("list")
        see(QA.settings, in: app).tap()
        read("登録番号", in: app)
        keepScreenshot("settings")
        reach(QA.unpair, in: app)
        keepScreenshot("settings-end")
    }

    @MainActor
    func testDelivery() {
        let app = open("delivery")
        see(QA.lastPush, in: app)
        keepScreenshot("delivery")
    }

    /// A new iPad waits; one press vouches for it, because the sample asks nobody.
    @MainActor
    func testDevices() {
        let app = open("devices")
        see(QA.acceptDevice, in: app)
        read("鍵の確認番号", in: app)
        keepScreenshot("devices")
        reach(QA.acceptDevice, in: app).tap()
        read("「iPad」を承認しました。", in: app)
    }

    @MainActor
    func testTerminal() {
        let app = open("terminal")
        // Only the terminal has this line; the list may stand beside it.
        read("1行を追加し、1行を削除しました", in: app)
        keepScreenshot("terminal")
    }

    @MainActor
    func testChanges() {
        let app = open("changes")
        read("説明.md", in: app)
        keepScreenshot("changes")
    }

    @MainActor
    func testLandscape() {
        let app = open("approval", landscape: true)
        see("choice.c1", in: app)
        keepScreenshot("detail-approval-landscape")
        // On a phone on its side the buttons follow the text.
        for id in ["choice.c2", "choice.c1"] { reach(id, in: app) }
    }

    /// With the largest text everything must still be reachable.
    @MainActor
    func testLargestText() {
        let app = open("diff", ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"])
        read("Edit src/設定.rs", in: app)
        keepScreenshot("detail-largest-text")
        for id in ["choice.c2", "choice.c1"] { reach(id, in: app) }
        keepScreenshot("detail-largest-text-buttons")
    }
}
