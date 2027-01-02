use super::*;

struct Agent {
    title: &'static str,
    waits: bool,
    texts: Vec<Text>,
}

impl Row for Agent {
    fn texts(&self) -> Cow<'_, [Text]> {
        Cow::Borrowed(&self.texts)
    }
    fn waits(&self) -> bool {
        self.waits
    }
}

fn agent(title: &'static str, place: &str, folder: &str, waits: bool) -> Agent {
    Agent {
        title,
        waits,
        texts: vec![Text::title(title), Text::place(place), Text::folder(folder)],
    }
}

fn fleet() -> Vec<Agent> {
    vec![
        agent(
            "api tests",
            "yebisu studio",
            "/home/owner/src/yebisu",
            false,
        ),
        agent("fix login redirect", "webapp mini", "/srv/webapp", true),
        agent("テスト整理", "yebisu mini", "/home/owner/src/yebisu", false),
        agent("web api docs", "docs studio", "/home/owner/docs", true),
        agent("release notes", "infra gpu-box", "/etc/infra", false),
        agent("GPUI アップデート", "yebisu gpu-box", "/work", false),
    ]
}

fn find(query: &str) -> Vec<&'static str> {
    let rows = fleet();
    order(&rows, query)
        .into_iter()
        .map(|index| rows[index].title)
        .collect()
}

#[test]
fn folding_ignores_case_width_and_kana() {
    assert_eq!(fold("ＡＰＩ　Ｔｅｓｔ"), "api test");
    assert_eq!(fold("テスト"), "てすと");
    assert_eq!(fold("ﾃｽﾄ"), "てすと");
    assert_eq!(fold("ﾊﾞｸﾞ ﾊﾟｽ"), "ばぐ ぱす");
    assert_eq!(fold("整理"), "整理");
    assert_eq!(fold("ﾞ"), "");
}

#[test]
fn title_space_host_and_folder_are_searched() {
    assert_eq!(find("login"), ["fix login redirect"]);
    assert_eq!(find("webapp"), ["fix login redirect"]);
    assert_eq!(find("gpu-box"), ["release notes", "GPUI アップデート"]);
    assert_eq!(find("/etc"), ["release notes"]);
    assert_eq!(find("notes gpu"), ["release notes"]);
    assert!(find("nothing like this").is_empty());
}

#[test]
fn japanese_is_found_while_it_is_still_kana() {
    assert_eq!(find("てすと"), ["テスト整理"]);
    assert_eq!(find("整理"), ["テスト整理"]);
    assert_eq!(find("ｱｯﾌﾟ"), ["GPUI アップデート"]);
}

#[test]
fn a_waiting_agent_comes_first_but_not_before_the_whole_title() {
    assert_eq!(find("api"), ["web api docs", "api tests"]);
    assert_eq!(find("api tests"), ["api tests"]);
    let mut rows = fleet();
    rows.push(agent("api tests for web", "yebisu", "", true));
    let first = order(&rows, "API tests")[0];
    assert_eq!(rows[first].title, "api tests");
}

#[test]
fn a_better_match_comes_first_among_calm_agents() {
    let rows = [
        agent("notes on testing", "a", "", false),
        agent("latest build", "a", "", false),
        agent("tests", "a", "", false),
    ];
    // At the start, at the start of a word, inside a word.
    assert_eq!(order(&rows, "test"), [2, 0, 1]);
}

#[test]
fn slips_and_shortened_words_are_forgiven_after_real_matches() {
    assert_eq!(find("relaese"), ["release notes"]);
    assert_eq!(find("relese"), ["release notes"]);
    assert_eq!(find("logon"), ["fix login redirect"]);
    assert_eq!(find("apitst"), ["api tests"]);
    // Two letters could be anything.
    assert!(find("rn").is_empty());
    let rows = [
        agent("tsets", "a", "", true),
        agent("tests", "a", "", false),
    ];
    assert_eq!(order(&rows, "tests"), [1, 0]);
}

#[test]
fn an_empty_query_lists_everything_waiting_first() {
    let all = find("  ");
    assert_eq!(all.len(), 6);
    assert_eq!(
        all[..3],
        ["fix login redirect", "web api docs", "api tests"]
    );
}
