use super::*;

fn listed(index: u32, from: u64, to: u64, held: bool) -> Listed {
    Listed {
        index,
        from: Moment(from),
        to: Moment(to),
        held,
        useless: false,
    }
}

fn damage(kind: DamageKind, from: u64, to: u64) -> Damage {
    Damage {
        kind,
        from: Moment(from),
        to: Moment(to),
        seqs: 0..1,
    }
}

fn told(listed: &[Listed], damages: &[Damage]) -> Vec<(HoleWhy, u64, u64)> {
    let holes = holes(listed, damages);
    holes
        .iter()
        .map(|one| (one.why, one.from.0, one.to.0))
        .collect()
}

#[test]
fn what_is_still_on_the_host_is_not_called_lost() {
    use DamageKind::{Missing, Unreadable};
    let list = [
        listed(0, 0, 10, false),
        listed(1, 10, 20, false),
        listed(2, 20, 30, true),
        listed(5, 50, 60, false),
        listed(7, 70, 80, true),
        listed(8, 80, 90, false),
    ];
    let expected = [
        (HoleWhy::Fetching, 0, 20),
        (HoleWhy::Unreadable, 22, 25),
        (HoleWhy::Missing, 30, 50),
        (HoleWhy::Fetching, 50, 60),
        (HoleWhy::Missing, 60, 70),
        (HoleWhy::Fetching, 80, 90),
    ];
    let damages = [
        damage(Missing, 20, 20),
        damage(Unreadable, 22, 25),
        damage(Missing, 30, 70),
    ];
    assert_eq!(told(&list, &damages), expected);
    let holes = holes(&list, &damages);
    assert_eq!(
        hole_at(&holes, Moment(30)).map(|one| one.why),
        Some(HoleWhy::Missing)
    );
    assert_eq!(hole_at(&holes, Moment(25)), None);
    assert_eq!(hole_at(&holes, Moment(90)), None);
}
