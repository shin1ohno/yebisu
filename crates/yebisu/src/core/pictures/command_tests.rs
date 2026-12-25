use super::*;

fn parse(control: &str) -> Command {
    Command::parse(control.as_bytes()).unwrap_or_else(|(_, error)| panic!("{control}: {error}"))
}

fn answer(control: &str, id: u32, outcome: Result<(), Refusal>) -> Option<String> {
    let text = parse(control).answer(id, outcome)?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

#[test]
fn f39_the_control_keys_are_read() {
    let command = parse(
        "a=T,f=24,o=z,s=3,v=4,i=5,I=6,p=7,m=1,x=1,y=2,w=3,h=4,X=5,Y=6,c=8,r=9,C=1,z=-10,q=2,N=1",
    );
    assert_eq!(command.action, Action::TransmitAndPlace);
    assert_eq!(command.format, Format::Rgb);
    assert!(command.zlib && command.more && command.keeps_cursor && command.direct);
    assert_eq!((command.image_width, command.image_height), (3, 4));
    assert_eq!((command.id, command.number, command.placement), (5, 6, 7));
    assert_eq!(command.source, [1, 2, 3, 4]);
    assert_eq!((command.offset, command.cols, command.rows), ([5, 6], 8, 9));
    assert_eq!((command.z, command.quiet), (-10, 2));
    assert_eq!(parse("a=d").delete, b'a');
    assert!(!parse("a=T,t=f").direct);
}

#[test]
fn f39_a_value_that_cannot_be_read_refuses_the_command_but_keeps_its_id() {
    for control in [
        "i=7,s=x",
        "s=-1,i=7",
        "i=7,s=99999999999",
        "i=7,a=TT",
        "i=7,junk",
        "i=7,f=23",
        "i=7,o=y",
        "i=7,z=1.5",
    ] {
        match Command::parse(control.as_bytes()) {
            Err((command, _)) => assert_eq!(command.id, 7, "{control}"),
            Ok(_) => panic!("{control} was read"),
        }
    }
}

#[test]
fn f39_an_answer_names_the_image_and_stays_out_when_not_wanted() {
    let ok = Ok(());
    let no = Err(Refusal::Missing);
    assert_eq!(
        answer("i=5,p=7", 5, ok).as_deref(),
        Some("\x1b_Gi=5,p=7;OK\x1b\\")
    );
    assert_eq!(
        answer("I=9", 2, ok).as_deref(),
        Some("\x1b_Gi=2,I=9;OK\x1b\\")
    );
    assert_eq!(
        answer("i=5", 5, no).as_deref(),
        Some("\x1b_Gi=5;ENOENT:no such image\x1b\\")
    );
    assert_eq!(answer("a=T", 0, ok), None);
    assert_eq!(answer("i=5,q=1", 5, ok), None);
    assert!(answer("i=5,q=1", 5, no).is_some());
    assert_eq!(answer("i=5,q=2", 5, no), None);
}
