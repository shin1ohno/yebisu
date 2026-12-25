use super::*;

/// A reply as Avahi sends it: the answer points back at the question.
fn reply(records: &[(u16, &[u8])]) -> Vec<u8> {
    let mut packet = question("Hub.local").unwrap();
    // One question is repeated, and this is an answer.
    packet.truncate(12 + 11 + 4);
    packet[2] = 0x84;
    packet[5] = 1;
    packet[7] = u8::try_from(records.len()).unwrap();
    for (kind, value) in records {
        packet.extend([0xC0, 12]);
        packet.extend(kind.to_be_bytes());
        packet.extend([0x80, 1, 0, 0, 0, 120]);
        packet.extend(u16::try_from(value.len()).unwrap().to_be_bytes());
        packet.extend(*value);
    }
    packet
}

const FOUR: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 7));

#[test]
fn addresses_are_read_and_all_else_is_left_out() {
    let six: Ipv6Addr = "fd00::7".parse().unwrap();
    let near: Ipv6Addr = "fe80::7".parse().unwrap();
    let packet = reply(&[
        (16, b"some text"),
        (IPV4, &[192, 168, 1, 7]),
        (IPV4, &[192, 168, 1, 7]),
        (IPV4, &[1, 2]),
        (IPV6, &near.octets()),
        (IPV6, &six.octets()),
    ]);
    assert_eq!(answers(&packet, "hub.LOCAL.").unwrap(), [FOUR, six.into()]);
    assert_eq!(
        answers(&packet, "other.local").unwrap(),
        [IpAddr::V4(Ipv4Addr::LOCALHOST); 0]
    );
    // The question itself comes back from the group, too.
    assert_eq!(answers(&question("hub.local").unwrap(), "hub.local"), None);
}

#[test]
fn a_packet_of_a_stranger_does_no_harm() {
    let packet = reply(&[(IPV4, &[192, 168, 1, 7]), (IPV4, &[192, 168, 1, 8])]);
    for end in 0..packet.len() {
        let _ = answers(&packet[..end], "hub.local");
    }
    for at in 0..packet.len() {
        for value in [0, 1, 0x3F, 0x40, 0xC0, 0xFF] {
            let mut odd = packet.clone();
            odd[at] = value;
            let _ = answers(&odd, "hub.local");
        }
    }
    // A name that points at itself, or forwards.
    for to in [12, 14, 200] {
        let mut packet = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        packet.extend([0xC0, to, 0, 1, 0, 1, 0, 0, 0, 1, 0, 4, 1, 2, 3, 4]);
        assert_eq!(answers(&packet, "hub.local").unwrap_or_default().len(), 0);
    }
    for name in ["", "hub", ".local", "a..local", &"x".repeat(70)] {
        assert_eq!(question(name), None, "{name}");
    }
}

#[tokio::test]
async fn a_lost_packet_is_asked_for_again() {
    let responder = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let group = responder.local_addr().unwrap();
    let answering = tokio::spawn(async move {
        let mut packet = [0; 512];
        responder.recv_from(&mut packet).await.unwrap();
        let (_, from) = responder.recv_from(&mut packet).await.unwrap();
        for packet in [
            b"odd".to_vec(),
            reply(&[]),
            reply(&[(IPV4, &[192, 168, 1, 7])]),
        ] {
            responder.send_to(&packet, from).await.unwrap();
        }
    });
    assert_eq!(look_up("hub.local", group).await, [FOUR]);
    answering.await.unwrap();
    // Nobody answers.
    let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let none = look_up("hub.local", silent.local_addr().unwrap()).await;
    assert!(none.is_empty());
}
