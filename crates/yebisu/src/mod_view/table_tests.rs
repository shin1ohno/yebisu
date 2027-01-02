use super::*;

#[test]
fn issue_607_only_the_widest_columns_give() {
    let all = |all: &[f32]| all.iter().copied().map(px).collect::<Vec<_>>();
    let (least, most) = (all(&[30., 50., 80.]), all(&[40., 60., 900.]));
    assert_eq!(shared(&least, &most, px(1_000.)), most);
    assert_eq!(shared(&least, &most, px(300.)), all(&[40., 60., 199.]));
    // Too narrow for the longest words: the table is wider than its room.
    assert_eq!(shared(&least, &most, px(100.)), least);
    let two = shared(&all(&[10., 10.]), &all(&[500., 900.]), px(200.));
    assert!(two[0] == two[1] && two[0] > px(98.), "{two:?}");
}
