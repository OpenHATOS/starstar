//! The recorded oracle data must stay complete and self-consistent.

use std::collections::BTreeSet;

#[derive(serde::Deserialize)]
struct Record {
    identical: bool,
    calls: Vec<Call>,
}

#[derive(serde::Deserialize)]
struct Call {
    function: String,
    args: Vec<String>,
    result: String,
    host_result: String,
}

#[test]
fn libm_record_is_complete_and_identical() {
    let text = include_str!("../corpus/oracle/libm.json");
    let record: Record = serde_json::from_str(text).expect("valid record");
    assert!(record.identical, "host and reference libm differ");
    assert_eq!(record.calls.len(), 173);
    let mut functions = BTreeSet::new();
    for call in &record.calls {
        functions.insert(call.function.as_str());
        assert_eq!(
            call.result, call.host_result,
            "{} {:?}",
            call.function, call.args
        );
        assert!(call.args.iter().all(|arg| arg.len() == 16));
        assert_eq!(call.result.len(), 16);
    }
    for required in [
        "sin", "cos", "tan", "atan2", "acos", "asin", "pow", "hypot", "fmod", "log", "exp",
    ] {
        assert!(functions.contains(required), "missing {required}");
    }
}
