import SwiftUI

/// Every text of the widget extension, except the words that BellKit decides.
enum Strings {
    // MARK: Numbers

    static func waiting(_ count: Int) -> String { "待ち \(count)" }
    static func working(_ count: Int) -> String { "作業中 \(count)" }
    static func finished(_ count: Int) -> String { "完了 \(count)" }

    // MARK: Live Activity

    static let nobodyWaits = "待っているエージェントはありません"
    /// Somebody waits, and the sealed part does not say who.
    static let openForMore = "アプリで質問を確認できます"
    static let stale = "情報が古くなっています"
    static let open = "アプリで開く"
    static func unreachable(_ host: String) -> String { "\(host)に接続できません" }
    static func moreHosts(_ count: Int) -> String { "ほか\(count)台" }

    // MARK: Widgets

    static let widgetName = "待っている質問"
    static let widgetDescription = "回答を待っているエージェントの数と質問を表示します。"
    static let unit = "件の質問"
    static let quiet = "待ちなし"
    static let notPaired = "アプリでホストとペアリングしてください"
    static let locked = "ロックを一度解除してください"
    static let hostUnreachable = "接続できません"
    static func more(_ count: Int) -> String { "ほか\(count)件" }

    /// How old something is; the system keeps it current.
    static func age(_ date: Date) -> Text { Text("\(Text(date, style: .relative))前の情報") }
}
