use super::{Bold, Colours, Error, HostTheme, Imported, parse};
use crate::{terminal::color, theme::Theme};
use std::sync::Arc;

fn reply(lines: &str) -> Vec<u8> {
    format!("ghostty-colours 1\n{lines}end\n").into_bytes()
}

fn read(lines: &str) -> Colours {
    parse(&reply(lines)).unwrap_or_else(|error| panic!("{lines}: {error}"))
}

fn drawn(colours: Colours) -> Theme {
    HostTheme {
        selected: true,
        palette: Some(Arc::new(Imported::new("studio", colours))),
    }
    .theme()
    .unwrap_or_else(|| panic!("selected palette"))
}

/// Herdr issue 197: entries 16 to 255 can be changed too.
#[test]
fn palette_entries_from_0_to_255_reach_the_indexed_cell_colours() {
    let theme = drawn(read("palette = 16=#162200\npalette = 0x16=10301a\n"));
    assert_eq!(color(0x0100_0010, 0, &theme), 0x162200);
    assert_eq!(color(0x0100_0016, 0, &theme), 0x10301a);
    assert_eq!(color(0x0100_0011, 0, &theme), 0x00005f);
}

#[test]
fn roles_and_colour_spellings_are_read_and_the_last_line_wins() {
    let theme = drawn(read(
        "background = #112233\nbackground = fff\nforeground = Navy\ncursor-color = #abc\n\
         bold-color = 445566\nselection-background = #010203\nselection-foreground = white\n",
    ));
    assert_eq!(theme.background, 0xffffff);
    assert_eq!(theme.foreground, 0x000080);
    assert_eq!(theme.cursor, 0xaabbcc);
    assert_eq!(theme.bold, Some(0x445566));
    assert_eq!(theme.selected.background, Some(0x010203));
    assert_eq!(theme.selected.foreground, Some(0xffffff));
    // An empty value is Ghostty's own default again.
    let theme = drawn(read(
        "background = #112233\nbackground = \ncursor-color = red\n",
    ));
    assert_eq!(theme.background, 0x282c34);
    assert_eq!(drawn(read("foreground = red\n")).cursor, 0xff0000);
}

/// A host may name any colours; the terminal must not go blank for them.
#[test]
fn text_and_cursor_are_seen_with_any_colours() {
    use crate::terminal_contrast::ratio as contrast;
    let shades = [
        0x000000, 0xffffff, 0x777777, 0x808080, 0xff0000, 0x00ff00, 0x0000ff, 0x282c34,
    ];
    for background in shades {
        for text in shades {
            for cursor in shades {
                let theme = drawn(read(&format!(
                    "background = {background:06x}\nforeground = {text:06x}\n\
                     cursor-color = {cursor:06x}\nbold-color = {cursor:06x}\n"
                )));
                assert_eq!(theme.background, background);
                for (name, drawn, wanted) in [
                    ("text", theme.foreground, text),
                    ("cursor", theme.cursor, cursor),
                    ("bold", theme.bold.unwrap_or(background), cursor),
                ] {
                    let ratio = contrast(drawn, background);
                    assert!(ratio >= 1.5, "{name} {drawn:06x} on {background:06x}");
                    // A colour that can be seen is the host's own.
                    if contrast(wanted, background) >= 1.5 {
                        assert_eq!(drawn, wanted, "{name} on {background:06x}");
                    }
                }
            }
        }
    }
}

#[test]
fn bright_bold_uses_the_upper_eight_colours() {
    use crate::terminal::{BOLD, cell_colors};
    for line in ["bold-color = bright\n", "bold-is-bright = true\n"] {
        let colours = read(line);
        assert_eq!(colours.bold, Some(Bold::Bright));
        let theme = drawn(colours);
        for fg in [2, 0x0100_0001] {
            let mut cell = sheprd_client::protocol::CellData {
                symbol: "a".into(),
                fg,
                bg: 0,
                modifier: 0,
                skip: false,
                hyperlink: None,
            };
            assert_eq!(cell_colors(&cell, &theme).0, theme.palette[1]);
            cell.modifier = BOLD;
            assert_eq!(cell_colors(&cell, &theme).0, theme.palette[9]);
        }
    }
}

#[test]
fn unknown_colours_are_skipped_and_nothing_known_is_no_theme() {
    let colours = read(
        "foreground = #123456\nforeground = blurple\npalette = 256=#ffffff\npalette = -1=#ffffff\n",
    );
    assert_eq!(colours.foreground, 0x123456);
    assert_eq!(colours.palette, Colours::default().palette);
    for lines in [
        "",
        "background = blurple\n",
        "background = #12345\n",
        "palette = 256=#fff\n",
    ] {
        assert_eq!(parse(&reply(lines)), Err(Error::Missing), "{lines}");
    }
}

#[test]
fn a_reply_that_is_not_exactly_the_readers_is_refused() {
    let long = format!("background = {}\n", "a".repeat(49));
    for lines in [
        "command = /bin/sh\n",
        "background=#ffffff\n",
        "background = #ff\u{1b}[31m\n",
        "palette = red\n",
        "\n",
        long.as_str(),
    ] {
        assert_eq!(parse(&reply(lines)), Err(Error::Malformed), "{lines:?}");
    }
    for bytes in [
        &b""[..],
        b"ghostty-colours 1\nbackground = #ffffff\n",
        b"ghostty-colours 1\nbackground = #ffffffend\n",
        b"motd\nghostty-colours 1\nbackground = #ffffff\nend\n",
        b"ghostty-colours 1\nbackground = #ffffff\nend\nmore\n",
        b"ghostty-colours 1\n\xff\nend\n",
    ] {
        assert_eq!(parse(bytes), Err(Error::Malformed), "{bytes:?}");
    }
    let huge = reply(&"background = #ffffff\n".repeat(4000));
    assert_eq!(parse(&huge), Err(Error::TooLarge));
}
