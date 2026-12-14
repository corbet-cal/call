//! The convention's example files, loaded as any family's test suite would
//! load them. The files are the shared thing; this is the calendar
//! family's reading of them.

use call::convention::address::Address;
use call::convention::agent::{Manifest, Refusal};
use call::convention::envelope::Envelope;
use call::convention::id::AnyId;
use call::convention::party::Party;
use call::convention::time::{Instant, ZonedTime};
use serde_json::Value;

fn load(name: &str) -> Value {
    let path = format!("{}/conventions/examples/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn list<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v[key]
        .as_array()
        .unwrap_or_else(|| panic!("{key} is a list"))
}

fn s(v: &Value, key: &str) -> String {
    v[key]
        .as_str()
        .unwrap_or_else(|| panic!("{key} is text"))
        .to_owned()
}

#[test]
fn ids() {
    let f = load("ids.json");
    for v in list(&f, "valid") {
        let id = AnyId::parse(&s(v, "text")).unwrap_or_else(|e| panic!("{v}: {e}"));
        assert_eq!(id.to_string(), s(v, "normal"));
        let back: AnyId = serde_json::from_value(v["text"].clone()).expect("json");
        assert_eq!(back, id);
    }
    for v in list(&f, "invalid") {
        assert!(AnyId::parse(&s(v, "text")).is_err(), "{v}");
    }
}

#[test]
fn instants() {
    let f = load("instants.json");
    for v in list(&f, "valid") {
        let i = Instant::parse(&s(v, "text")).unwrap_or_else(|e| panic!("{v}: {e}"));
        assert_eq!(Some(i.unix_ms()), v["unixMs"].as_i64(), "{v}");
        assert_eq!(i.to_string(), s(v, "normal"));
    }
    for v in list(&f, "invalid") {
        assert!(Instant::parse(&s(v, "text")).is_err(), "{v}");
    }
}

#[test]
fn zoned_times() {
    let f = load("zoned.json");
    for v in list(&f, "valid") {
        let z = ZonedTime::parse(&s(v, "text")).unwrap_or_else(|e| panic!("{v}: {e}"));
        assert_eq!(Some(z.at.unix_ms()), v["unixMs"].as_i64(), "{v}");
        assert_eq!(z.zone.as_str(), s(v, "zone"));
        assert_eq!(z.to_string(), s(v, "normal"));
    }
    for v in list(&f, "invalid") {
        assert!(ZonedTime::parse(&s(v, "text")).is_err(), "{v}");
    }
}

#[test]
fn addresses() {
    let f = load("addresses.json");
    for v in list(&f, "valid") {
        let a = Address::parse(&s(v, "input")).unwrap_or_else(|e| panic!("{v}: {e}"));
        assert_eq!(a.to_string(), s(v, "normal"));
        let back: Address = serde_json::from_value(v["normal"].clone()).expect("normal form reads");
        assert_eq!(back, a);
    }
    for v in list(&f, "invalid") {
        assert!(Address::parse(&s(v, "input")).is_err(), "{v}");
    }
    for v in list(&f, "notNormal") {
        assert!(
            serde_json::from_value::<Address>(v.clone()).is_err(),
            "JSON holds the normal form only: {v}"
        );
    }
}

#[test]
fn parties() {
    let f = load("parties.json");
    for v in list(&f, "valid") {
        let p: Party = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"));
        assert_eq!(&serde_json::to_value(&p).expect("json"), v, "round trip");
    }
    for v in list(&f, "invalid") {
        assert!(serde_json::from_value::<Party>(v.clone()).is_err(), "{v}");
    }
}

#[test]
fn envelopes() {
    let f = load("envelopes.json");
    for v in list(&f, "valid") {
        let e: Envelope = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"));
        e.check().expect("valid");
        let mut want = v.clone();
        if want.get("datacontenttype").is_none() {
            want["datacontenttype"] = "application/json".into();
        }
        assert_eq!(serde_json::to_value(&e).expect("json"), want, "round trip");
    }
    for v in list(&f, "invalid") {
        assert!(
            serde_json::from_value::<Envelope>(v["event"].clone()).is_err(),
            "{}",
            v["why"]
        );
    }
}

#[test]
fn refusals() {
    let f = load("refusals.json");
    for v in list(&f, "valid") {
        let r: Refusal = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"));
        assert_eq!(&serde_json::to_value(&r).expect("json"), v, "round trip");
    }
    for v in list(&f, "invalid") {
        assert!(
            serde_json::from_value::<Refusal>(v["problem"].clone()).is_err(),
            "{}",
            v["why"]
        );
    }
}

#[test]
fn manifests() {
    let f = load("manifests.json");
    for v in list(&f, "valid") {
        let m: Manifest = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"));
        assert_eq!(&serde_json::to_value(&m).expect("json"), v, "round trip");
    }
    for v in list(&f, "invalid") {
        assert!(
            serde_json::from_value::<Manifest>(v["manifest"].clone()).is_err(),
            "{}",
            v["why"]
        );
    }
}

#[test]
fn id_map_contract() {
    call::contract::block_on(call::convention::external::id_map(
        &call::convention::external::MemoryIdMap::default(),
    ));
}
