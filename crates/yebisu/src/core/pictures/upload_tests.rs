use super::*;
use base64::engine::general_purpose::STANDARD as ENCODE;

/// Reads one command whose body arrives in `pieces`.
fn send(upload: &mut Upload, pieces: &[&[u8]]) -> Option<Request> {
    upload.begin();
    for piece in pieces {
        upload.body(piece);
    }
    upload.end()
}

fn whole(upload: &mut Upload, body: &str) -> Request {
    send(upload, &[body.as_bytes()]).unwrap_or_else(|| panic!("{body} is not complete"))
}

#[test]
fn f39_chunks_make_one_image_at_every_split() {
    let data: Vec<u8> = (0..48).collect();
    let text = ENCODE.encode(&data);
    let first = format!("a=T,f=24,s=4,v=4,i=3,m=1;{}", &text[..32]);
    let last = format!("m=0;{}", &text[32..]);
    for at in 0..=first.len() {
        let mut upload = Upload::default();
        let (left, right) = first.as_bytes().split_at(at);
        assert!(send(&mut upload, &[left, right]).is_none());
        let (left, right) = last.as_bytes().split_at(at.min(last.len()));
        let request = send(&mut upload, &[left, right]);
        let request = request.unwrap_or_else(|| panic!("cut at {at}"));
        assert_eq!(request.refusal, None, "cut at {at}");
        assert_eq!(request.data, data, "cut at {at}");
        assert_eq!((request.command.id, request.command.more), (3, false));
    }
}

#[test]
fn f39_files_and_shared_memory_are_refused_and_their_names_dropped() {
    for medium in ['f', 't', 's'] {
        for action in ['t', 'T', 'q'] {
            let body = format!("a={action},t={medium},i=1,s=1,v=1;L2V0Yy9wYXNzd2Q=");
            let request = whole(&mut Upload::default(), &body);
            assert_eq!(request.refusal, Some(Refusal::Medium), "{body}");
            assert!(request.data.is_empty());
        }
    }
}

#[test]
fn f39_a_refused_image_keeps_nothing_and_is_refused_once() {
    let mut upload = Upload::default();
    assert!(send(&mut upload, &[b"a=T,i=1,s=9999,v=9999,m=1;AAAA"]).is_none());
    for _ in 0..200 {
        assert!(send(&mut upload, &[b"m=1;", &[b'A'; 4096]]).is_none());
        assert!(upload.kept() < 16 * 1024, "{}", upload.kept());
    }
    let request = whole(&mut upload, "m=0;AAAA");
    assert_eq!(request.refusal, Some(Refusal::Big));
    assert_eq!(request.command.id, 1);
}

#[test]
fn f39_more_data_than_the_size_says_is_refused_and_an_endless_command_is_bounded() {
    let request = whole(&mut Upload::default(), "a=T,f=24,s=1,v=1;AAAAAAAA");
    assert_eq!(request.refusal, Some(Refusal::Big));
    let mut upload = Upload::default();
    upload.begin();
    for _ in 0..1000 {
        upload.body(&[b'a'; 4096]);
    }
    assert!(upload.kept() <= 2 * MAX_CONTROL);
    let request = upload.end().unwrap_or_else(|| panic!("no request"));
    assert_eq!(request.refusal, Some(Refusal::Control));
}

#[test]
fn f39_a_delete_or_another_image_ends_an_upload_not_complete() {
    let mut upload = Upload::default();
    assert!(send(&mut upload, &[b"a=T,f=24,s=1,v=1,i=1,m=1;AA"]).is_none());
    assert_eq!(whole(&mut upload, "a=d").command.action, Action::Delete);
    // What still comes of it is refused, not taken for a new image.
    assert_eq!(whole(&mut upload, "m=0;AA").refusal, Some(Refusal::Size));
    assert!(send(&mut upload, &[b"a=T,f=24,s=1,v=1,i=1,m=1;AA"]).is_none());
    let request = whole(&mut upload, "a=t,f=24,s=1,v=1,i=2;AAAA");
    assert_eq!((request.command.id, request.data.len()), (2, 3));
}

#[test]
fn f39_damaged_base64_refuses_the_image() {
    let request = whole(&mut Upload::default(), "a=T,f=24,s=1,v=1,i=1;A$AA");
    assert_eq!(request.refusal, Some(Refusal::Encoding));
}
