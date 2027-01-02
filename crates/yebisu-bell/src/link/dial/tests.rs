use super::*;

#[test]
fn an_address_is_taken_apart_or_refused() {
    for (url, expected) in [
        ("https://10.0.0.1:7444", Some(("10.0.0.1", 7444))),
        ("https://[fd7a::1]:7444", Some(("fd7a::1", 7444))),
        ("https://box.local:7444", Some(("box.local", 7444))),
        ("http://10.0.0.1:7444", None),
        ("https://10.0.0.1", None),
        ("https://10.0.0.1:0", None),
        ("https://10.0.0.1:99999", None),
        ("https://:7444", None),
        ("https://a@b:7444", None),
        ("https://a/b:7444", None),
        ("https://a\r\nX:7444", None),
    ] {
        assert_eq!(target(url), expected, "{url}");
    }
}

/// Who is asked for a name, and what is dialled, until `right` is among it.
async fn way_to(right: &str, system: &[&str], network: &[&str]) -> (bool, Vec<String>) {
    let ips =
        |said: &[&str]| -> Vec<IpAddr> { said.iter().map(|ip| ip.parse().unwrap()).collect() };
    let (system, network) = (ips(system), ips(network));
    let right: SocketAddr = right.parse().unwrap();
    let steps = Arc::new(std::sync::Mutex::new(Vec::new()));
    let note = |step: String| steps.lock().unwrap().push(step);
    let attempt = |address: SocketAddr| {
        note(address.to_string());
        async move {
            let refused = io::ErrorKind::ConnectionRefused;
            (address == right).then_some(()).ok_or(refused.into())
        }
    };
    let found = first(
        vec![("hub.example", 2), ("Hub.local", 1), ("10.0.0.1", 3)],
        |name| {
            note(format!("system {name}"));
            let said = if name == "Hub.local" {
                system.clone()
            } else {
                Vec::new()
            };
            async move { said }
        },
        |name| {
            note(format!("network {name}"));
            let heard = network.clone();
            async move { heard }
        },
        attempt,
    )
    .await;
    (found.is_some(), steps.lock().unwrap().clone())
}

#[tokio::test]
async fn a_name_server_that_says_anything_does_not_hide_the_hub() {
    let asked = ["10.0.0.1:3", "system hub.example", "system Hub.local"];
    let steps = |more: &[&str]| -> Vec<String> {
        asked
            .iter()
            .chain(more)
            .map(|step| (*step).to_owned())
            .collect()
    };
    // A number that answers needs no name, and a right one no second question.
    assert_eq!(
        way_to("10.0.0.1:3", &[], &[]).await,
        (true, steps(&[])[..1].to_vec())
    );
    let (found, way) = way_to("192.168.1.7:1", &["192.168.1.7"], &[]).await;
    assert_eq!((found, way), (true, steps(&["192.168.1.7:1"])));
    for system in [&["203.0.113.1"][..], &[]] {
        let (found, way) = way_to("192.168.1.7:1", system, &["203.0.113.1", "192.168.1.7"]).await;
        assert!(found);
        assert!(way.contains(&"network Hub.local".to_owned()));
        assert!(!way.contains(&"network hub.example".to_owned()));
        assert_eq!(
            way.iter().filter(|step| *step == "203.0.113.1:1").count(),
            1
        );
    }
}
