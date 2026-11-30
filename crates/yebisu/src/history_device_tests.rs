use super::{Manifest, layout_sizes};
use serde_json::json;

fn manifest() -> serde_json::Value {
    json!({
        "run_id": "run-123", "host": "example", "core_session": "owned-session",
        "fixture_script": "/tmp/fixture.py", "case": "primary",
        "columns": 200, "emitted_rows": 60000
    })
}

#[test]
fn layout_uses_the_real_emulator_types() {
    let sizes = layout_sizes();
    assert_eq!(sizes.pointer_bits, usize::BITS);
    assert!(sizes.cell_bytes > 0 && sizes.row_bytes > 0);
    assert_eq!(sizes.architecture, std::env::consts::ARCH);
}

#[test]
fn accepts_bounded_manifest_and_rejects_unsafe_identifiers_and_geometry() {
    let good = manifest();
    let parsed = Manifest::parse(&good.to_string());
    assert!(parsed.is_ok());
    for (name, value) in [
        ("run_id", json!("../escape")),
        ("fixture_script", json!("relative.py")),
        ("columns", json!(201)),
        ("emitted_rows", json!(60001)),
        ("host", json!("bad\nhost")),
    ] {
        let mut invalid = good.clone();
        invalid[name] = value;
        assert!(Manifest::parse(&invalid.to_string()).is_err(), "{name}");
    }
    assert!(Manifest::parse(&"a".repeat(8193)).is_err());
}
