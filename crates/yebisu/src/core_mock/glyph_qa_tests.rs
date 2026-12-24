//! The rows the Simulator tests count on, as the emulator lays them out.
use super::{launch_output, output};
use sheprd_backend::Size;
use sheprd_terminal::{Damage, Emulator};

fn rows(case: &str) -> crate::Result<Vec<String>> {
    let mut emulator = Emulator::new(Size::new(80, 24).map_err(|_| crate::Error::CoreState)?, 0);
    emulator.feed(b"\x1b[38;2;136;192;208mbanner\x1b[0m");
    emulator.feed(output(case).as_bytes());
    let Damage::Full(frame) = emulator.take_damage() else {
        return Err(crate::Error::CoreState);
    };
    Ok(frame
        .cells
        .chunks(80)
        .map(|row| {
            let text = row.iter().map(|cell| cell.symbol.as_str());
            text.collect::<String>().trim_end().to_owned()
        })
        .collect())
}

#[test]
fn each_case_draws_the_rows_its_simulator_test_looks_for() -> crate::Result<()> {
    let leading = rows("leading-emoji")?;
    let starts = |row: &String| row.starts_with('\u{1f449}');
    assert_eq!(leading.iter().filter(|row| starts(row)).count(), 2);
    assert!(
        leading[0].is_empty() && leading[2].is_empty(),
        "a blank row keeps the two apart"
    );
    let row = rows("emoji-row")?.concat();
    assert!(!row.contains("banner"), "only the emoji have a colour");
    assert_eq!(
        row.matches(|ch: char| !ch.is_ascii() && ch != '\u{fe0f}')
            .count(),
        7
    );
    let text = rows("text")?;
    assert_eq!(text.iter().filter(|row| row.len() == 39).count(), 12);
    assert_eq!(output("other"), "");
    // A host build prints nothing, whatever its environment.
    assert_eq!(launch_output(), "");
    Ok(())
}
