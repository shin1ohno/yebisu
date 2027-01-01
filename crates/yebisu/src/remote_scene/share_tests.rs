use super::*;

#[test]
fn only_the_last_file_is_kept_and_it_stays_in_its_folder() -> io::Result<()> {
    let first = write("one.pdf", b"1")?;
    assert_eq!(std::fs::read(&first)?, b"1");
    let second = write("two.pdf", b"2")?;
    assert!(!first.exists() && second.exists());
    assert!(write("../two.pdf", b"3").is_err());
    assert!(write("a/b.pdf", b"3").is_err());
    clear();
    assert!(!second.exists());
    Ok(())
}
