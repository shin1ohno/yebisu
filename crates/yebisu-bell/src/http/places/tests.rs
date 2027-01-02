#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

fn limits(connections: usize, connections_per_address: usize) -> Limits {
    Limits {
        connections,
        connections_per_address,
        ..Limits::default()
    }
}

const PHONE: Guest = Guest::Device(DeviceId::from_bytes([1; 16]));
const OTHER: Guest = Guest::Device(DeviceId::from_bytes([2; 16]));

fn v4(network: u8, host: u8) -> IpAddr {
    IpAddr::from([10, 0, network, host])
}

/// Which of `seats` lost their place.
fn lost(seats: &mut [Seat]) -> Vec<usize> {
    let over = seats.iter_mut().map(|seat| seat.is_over(None));
    let over: Vec<bool> = over.collect();
    (0..over.len()).filter(|index| over[*index]).collect()
}

#[test]
fn the_oldest_connection_of_the_greediest_goes_first() {
    let places = Places::default();
    let limits = limits(5, 3);
    let mut seats: Vec<Seat> = [v4(1, 1), v4(1, 2), v4(1, 2), v4(1, 3), v4(1, 2)]
        .into_iter()
        .map(|ip| places.take(ip, &limits).unwrap())
        .collect();
    let _owner = places.take(v4(1, 9), &limits).unwrap();
    assert_eq!(
        lost(&mut seats),
        [1],
        "the oldest of the address with three"
    );
    let _next = places.take(v4(1, 8), &limits).unwrap();
    assert_eq!(lost(&mut seats), [1, 2]);
    // Everybody has one now, so age decides.
    let _next = places.take(v4(1, 7), &limits).unwrap();
    assert_eq!(lost(&mut seats), [0, 1, 2]);
    assert_eq!(places.lock().by.len(), 5);
}

#[test]
fn who_has_said_who_it_is_stays() {
    let places = Places::default();
    let limits = limits(3, 3);
    let mut seats: Vec<Seat> = (1..=3)
        .map(|host| places.take(v4(1, host), &limits).unwrap())
        .collect();
    seats[0].place().prove(PHONE);
    seats[1].place().prove(PHONE);
    let newest = places.take(v4(1, 4), &limits).unwrap();
    assert_eq!(lost(&mut seats), [2]);
    newest.place().prove(OTHER);
    assert!(places.take(v4(1, 5), &limits).is_none(), "all are known");
    assert_eq!(lost(&mut seats), [2]);
    drop(newest);
    assert!(places.take(v4(1, 5), &limits).is_some());
}

/// A device with a session opens as many as there are.
#[test]
fn one_identity_keeps_only_so_many() {
    let places = Places::default();
    let limits = limits(PER_IDENTITY + 4, 99);
    let mut greedy: Vec<Seat> = (0..PER_IDENTITY + 4)
        .map(|_| places.take(v4(1, 1), &limits).unwrap())
        .collect();
    for seat in &greedy {
        seat.place().prove(OTHER);
        // Proving it again changes nothing.
        greedy[0].place().prove(OTHER);
    }
    let known = |places: &Places| {
        places
            .lock()
            .by
            .values()
            .filter(|by| by.who.is_some())
            .count()
    };
    assert_eq!(known(&places), PER_IDENTITY);
    let phone = places.take(v4(2, 1), &limits).unwrap();
    phone.place().prove(PHONE);
    assert_eq!(lost(&mut greedy).len(), 1);
    // It is revoked: all it has can be taken away, and the phone's cannot.
    places.forget(OTHER);
    assert_eq!(known(&places), 1);
    let next: Vec<_> = (0..20)
        .map(|host| places.take(v4(3, host), &limits).unwrap())
        .collect();
    assert_eq!(lost(&mut greedy).len(), PER_IDENTITY + 4);
    assert_eq!(lost(&mut [phone]), [0_usize; 0]);
    drop(next);
}

/// One machine takes a new address for every connection. It is still one
/// network, and the owner's connection, although older, is not hit.
#[test]
fn a_whole_ipv6_network_counts_as_one() {
    let places = Places::default();
    let limits = limits(8, 1);
    let address = |network: u16, host: u16| IpAddr::from([0xfd00, 0, 0, network, 0, 0, 0, host]);
    let mut owner = vec![places.take(address(1, 1), &limits).unwrap()];
    let mut strangers = Vec::new();
    for host in 0..100 {
        strangers.push(places.take(address(2, host), &limits).unwrap());
    }
    assert_eq!(lost(&mut owner), [0_usize; 0]);
    assert_eq!(lost(&mut strangers).len(), 93);
    // The share is still counted for each address.
    assert!(places.take(address(2, 99), &limits).is_none());
}

#[test]
fn a_place_is_free_when_its_socket_is_gone() {
    let places = Places::default();
    let limits = limits(9, 1);
    let seat = places.take(v4(1, 1), &limits).unwrap();
    assert!(places.take(v4(1, 1), &limits).is_none());
    let place = seat.place();
    drop(seat);
    assert!(places.take(v4(1, 1), &limits).is_some());
    // A request that outlives its connection changes nothing any more.
    place.prove(PHONE);
    assert!(places.lock().by.is_empty());
}

/// An upgraded connection is often read and written by two tasks. Both end, and
/// the one that waits for bytes is woken.
#[tokio::test]
async fn both_halves_of_a_connection_hear_of_its_end() {
    let places = Places::default();
    let (near, _far) = tokio::io::duplex(64);
    let seat = places.take(v4(1, 1), &limits(9, 9)).unwrap();
    let (mut reader, mut writer) = tokio::io::split(Seated::new(near, seat));
    let reading = tokio::spawn(async move { reader.read_u8().await });
    writer.write_all(b"a").await.unwrap();
    tokio::task::yield_now().await;
    writer.write_all(b"b").await.unwrap();
    assert!(!reading.is_finished());
    places.clear();
    let reading = tokio::time::timeout(Duration::from_secs(5), reading);
    let error = reading.await.unwrap().unwrap().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
    assert!(writer.write_all(b"c").await.is_err());
}
