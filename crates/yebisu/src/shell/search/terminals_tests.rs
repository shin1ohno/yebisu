//! What a TERMINALS row says of its terminal.
use super::*;

fn terminal() -> HostTerminal {
    HostTerminal {
        pane: "default\0t7".into(),
        parent: None,
        status: SidebarStatus::NoStatus,
        name: String::new(),
        title: "make watch".into(),
        program: "zsh".into(),
        folder: "/src/yebisu/".into(),
        space: Some("alpha".into()),
        tab: 1,
        tab_name: String::new(),
    }
}

#[test]
fn a_row_says_the_folder_the_space_and_the_host() {
    let shell = terminal();
    assert_eq!(shell.label(), "make watch");
    assert_eq!(
        detail(&shell, None, "Studio"),
        "/src/yebisu · alpha · Studio"
    );
    assert_eq!(
        detail(&shell, Some("builder"), "Studio"),
        "from builder · /src/yebisu · alpha · Studio"
    );
    let bare = HostTerminal {
        folder: String::new(),
        space: None,
        ..terminal()
    };
    assert_eq!(detail(&bare, None, "Studio"), "Studio");
}

#[test]
fn a_tab_is_called_by_its_name_then_by_what_its_terminal_does() {
    let mut shell = terminal();
    assert_eq!(shell.tab_title(), Some("make watch"));
    shell.tab_name = "deploy".into();
    assert_eq!(shell.tab_title(), Some("deploy"));
    shell.tab_name.clear();
    shell.title.clear();
    assert_eq!(shell.tab_title(), Some("zsh"));
}
