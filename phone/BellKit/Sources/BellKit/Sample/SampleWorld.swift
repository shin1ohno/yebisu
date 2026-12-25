import Foundation

/// The made-up hosts, agents and questions behind `SampleHub`.
struct SampleWorld: Sendable {
    /// What the sample shows, newest question last.
    var cards: [Card] = []
    var hosts: [FleetHost] = []
    var recent: [RecentQuestion] = []
    private(set) var evidence: [QuestionId: String] = [:]

    /// An identifier that is the same in every run.
    static func id<Kind>(_ name: String) -> Identifier<Kind> {
        Identifier(unchecked: Array(Framed.sha256(Data("yebisu-bell sample \(name)".utf8)).prefix(Kind.length)))
    }

    static let hub: HostId = id("pro-dev")
    static let device: DeviceId = id("iPhone")
    static let terminal = "sample-terminal"

    private let nowMs: UInt64
    private static let minute: UInt64 = 60_000

    init(_ scene: SampleScene, nowMs: UInt64) throws {
        self.nowMs = nowMs
        let all = try makeCards()
        switch scene {
        case .empty, .pairing: cards = []
        case .list, .delivery, .terminal, .devices: cards = all.map(\.card)
        default: cards = all.map(\.card).filter { $0.question == scene.question }
        }
        for (card, text) in all { evidence[card.question] = text }
        recent = [
            RecentQuestion(
                question: Self.id("earlier"), host: Self.hub, request: Self.id("press"), outcome: .applied,
                atMs: nowMs - 12 * Self.minute
            ),
            RecentQuestion(
                question: Self.id("before"), host: Self.id("mini"), request: nil,
                outcome: .closed(.answeredAtTerminal), atMs: nowMs - 48 * Self.minute
            ),
        ]
        hosts = makeHosts(allReachable: scene != .list)
    }

    /// Whether the host of `card` can be reached now.
    func reaches(_ card: Card) -> Bool { hosts.first { $0.host == card.host }?.reachable ?? false }

    // MARK: Questions

    private func makeCards() throws -> [(card: Card, evidence: String)] {
        [
            try card(
                "text", on: "mini", agent: "codex", place: "dotfiles", kind: .text, title: "",
                body: "シェルの設定を移しました。ほかに直すところはありますか？", parts: [], minutes: 21,
                evidence: "シェルの設定を移しました。ほかに直すところはありますか？"
            ),
            try card(
                "plan", place: "yebisu", kind: .plan, title: "通知の計画",
                body: "1. 端末の状態を監視する\n2. 質問を通知する\n3. 回答を元の質問だけに返す",
                parts: [permission("この計画で進めますか？", allow: "計画を承認", deny: "計画を続ける")], minutes: 14,
                evidence: "# 通知の計画\n\n1. 端末の状態を監視する\n2. 質問を通知する\n3. 回答を元の質問だけに返す\n"
            ),
            try card(
                "parts", place: "site", kind: .choice, title: "公開の設定", body: "", parts: [
                    CardPart(header: "公開先", text: "どこに公開しますか？", choices: [
                        pick("a1", "本番"), pick("a2", "確認用"),
                    ]),
                    CardPart(header: "確認", text: "公開前に実行する確認を選んでください。", multi: true, custom: true, choices: [
                        pick("b1", "単体テスト"), pick("b2", "画面のテスト"), pick("b3", "リンク切れの確認"),
                    ]),
                ], minutes: 9, evidence: "公開先と、公開前の確認"
            ),
            try card(
                "choice", place: "yebisu", kind: .choice, title: "保存形式",
                body: "1. JSON: そのまま読めます\n2. SQLite: 検索が速くなります\n3. 保存しない: 毎回計算します", parts: [
                    CardPart(header: "形式", text: "結果をどの形式で保存しますか？", custom: true, choices: [
                        pick("c1", "JSON"), pick("c2", "SQLite"), pick("c3", "保存しない"),
                    ]),
                ], minutes: 6, evidence: "結果をどの形式で保存しますか？"
            ),
            try card(
                "delete", on: "air", place: "build", kind: .approval, title: "Bash", body: "rm -rf ~/build/cache",
                parts: [permission("危険な操作です。このコマンドを実行しますか？", need: .presence)], minutes: 4,
                evidence: "rm -rf ~/build/cache"
            ),
            try card(
                "edit", place: "yebisu", kind: .approval, title: "Edit src/設定.rs",
                body: "-    let limit = 10;\n+    let limit = 25;",
                parts: [permission("この変更を許可しますか？", more: "今後の編集も許可")], minutes: 2, evidence: Self.diff
            ),
            try card(
                "push", place: "yebisu", kind: .approval, title: "Bash", body: "git push origin main",
                parts: [permission("このコマンドを実行しますか？")], minutes: 1, evidence: "git push origin main"
            ),
        ]
    }

    private static let diff = """
        --- a/src/設定.rs
        +++ b/src/設定.rs
        @@ -12,7 +12,7 @@ pub struct 設定 {
         impl 設定 {
             pub fn 既定() -> Self {
        -        let limit = 10;
        +        let limit = 25;
                 Self { limit }
             }
         }

        """

    private func card(
        _ name: String, on host: String = "pro-dev", agent: String = "claude", place: String, kind: Card.Kind,
        title: String, body: String, parts: [CardPart], minutes: UInt64, evidence: String
    ) throws -> (Card, String) {
        let card = try Card(
            question: Self.id(name), host: Self.id(host), hostName: host, agent: agent, place: place, kind: kind,
            title: title, body: body, parts: parts, reply: .unlocked,
            evidence: EvidenceHash(bytes: Framed.sha256(Data(evidence.utf8))), askedMs: nowMs - minutes * Self.minute,
            expiresMs: nowMs + 24 * 60 * Self.minute
        )
        return (card, evidence)
    }

    private func permission(
        _ text: String, allow: String = "許可", deny: String = "拒否", need: TrustLevel = .unlocked, more: String? = nil
    ) -> CardPart {
        let lasting = more.map { [CardChoice(id: "c3", label: $0, effect: .allowMore, need: .presence)] } ?? []
        return CardPart(text: text, choices: [
            CardChoice(id: "c1", label: allow, effect: .allow, need: need),
            CardChoice(id: "c2", label: deny, effect: .deny, need: .locked),
        ] + lasting)
    }

    private func pick(_ id: String, _ label: String) -> CardChoice {
        CardChoice(id: id, label: label, effect: .pick, need: .locked)
    }

    // MARK: Hosts

    private func makeHosts(allReachable: Bool) -> [FleetHost] {
        [
            host("pro-dev", [
                Agent(
                    id: Self.terminal, name: "claude", place: "yebisu", state: waiting("push") ? .waiting : .working,
                    sinceMs: nowMs - Self.minute, questions: open(["push", "edit", "choice", "plan"]), terminal: true
                ),
                Agent(id: "p2", name: "claude", place: "site", state: waiting("parts") ? .waiting : .working,
                      sinceMs: nowMs - 9 * Self.minute, questions: open(["parts"]), terminal: true),
                Agent(id: "p3", name: "codex", place: "docs", state: .finished, sinceMs: nowMs - 30 * Self.minute,
                      terminal: true),
            ]),
            host("mini", [
                Agent(id: "m1", name: "codex", place: "dotfiles", state: waiting("text") ? .waiting : .idle,
                      sinceMs: nowMs - 21 * Self.minute, questions: open(["text"]), terminal: true),
            ]),
            host("air", reachable: allReachable, [
                Agent(id: "a1", name: "claude", place: "build", state: waiting("delete") ? .waiting : .working,
                      sinceMs: nowMs - 4 * Self.minute, questions: open(["delete"]), terminal: true),
            ]),
        ]
    }

    private func host(_ name: String, reachable: Bool = true, _ agents: [Agent]) -> FleetHost {
        FleetHost(host: Self.id(name), name: name, epoch: Self.id("epoch \(name)"), reachable: reachable, agents: agents)
    }

    private func waiting(_ name: String) -> Bool { cards.contains { $0.question == Self.id(name) } }

    private func open(_ names: [String]) -> [QuestionId] {
        names.filter(waiting).map { Self.id($0) }
    }

    // MARK: What an answer changes

    /// Ends a question as a host does, and its agent goes on.
    mutating func end(_ card: Card, _ outcome: Outcome, request: RequestId, nowMs: UInt64) {
        cards.removeAll { $0.question == card.question }
        recent.insert(
            RecentQuestion(question: card.question, host: card.host, request: request, outcome: outcome, atMs: nowMs), at: 0
        )
        hosts = hosts.map { host in
            FleetHost(host: host.host, name: host.name, epoch: host.epoch, reachable: host.reachable, agents: host.agents.map { agent in
                guard agent.questions.contains(card.question) else { return agent }
                let left = agent.questions.filter { $0 != card.question }
                return Agent(
                    id: agent.id, name: agent.name, place: agent.place, state: left.isEmpty ? .working : .waiting,
                    sinceMs: nowMs, questions: left, terminal: agent.terminal
                )
            })
        }
    }
}
