use super::super::sync::{after_sign_in, may_sign_out, plain};
use super::parse;
use serde_json::{json, Value};

#[test]
fn sync_commands_take_json_and_sign_in_takes_an_address() {
    for args in [
        &["status"][..],
        &["now"],
        &["sign-out"],
        &["sign-in", "https://sync.example.com"],
    ] {
        let args = [&["neutrafi", "sync"][..], args].concat();
        assert!(!parse(&args).expect("plain").command.json(), "{args:?}");
        let json = [&args[..], &["--json"]].concat();
        assert!(parse(&json).expect("json").command.json(), "{args:?}");
    }
    assert!(parse(&["neutrafi", "sync", "sign-in"]).is_err());
}

fn on(status: Value) -> Value {
    json!({
        "phase": { "kind": "on", "status": status },
        "account": { "address": "https://sync.example.com", "accountName": "mira" },
        "unsynced": 0,
        "questions": [],
    })
}

#[test]
fn the_status_says_what_waits_and_what_failed() {
    assert_eq!(
        plain(&on(json!({ "kind": "up_to_date", "syncedAtMs": 1 }))),
        [
            "Sync: up to date",
            "Server: https://sync.example.com",
            "Account: mira"
        ]
    );
    let mut state = on(json!({
        "kind": "some_failed",
        "failed": [{ "name": "Bass", "reason": "It is damaged." }],
    }));
    state["unsynced"] = json!(3);
    state["questions"] = json!([{ "kind": "deleted" }]);
    assert_eq!(
        plain(&state),
        [
            "Sync: something could not sync",
            "  Bass: It is damaged.",
            "Server: https://sync.example.com",
            "Account: mira",
            "Changes that wait here: 3",
            "Neutrafi has a question. Open it to answer.",
        ]
    );
    let off = plain(&json!({ "phase": { "kind": "off" } }));
    assert!(matches!(&off[..], [line] if line.starts_with("Sync: off.")));
}

#[test]
fn a_sign_in_waits_until_it_is_clear_how_it_ended() {
    let mut state = json!({ "phase": { "kind": "off" }, "terminalSignIn": "waiting" });
    assert!(after_sign_in(&state).is_none());
    for end in ["timed_out", "refused", "failed"] {
        state["terminalSignIn"] = json!(end);
        let error = after_sign_in(&state).expect("over").unwrap_err();
        assert_eq!(error.code, "sync.sign_in_failed", "{end}");
    }
    state["terminalSignIn"] = Value::Null;
    assert!(
        after_sign_in(&state).expect("over").is_err(),
        "cancelled in the app"
    );
    let locked = json!({ "phase": { "kind": "locked" }, "terminalSignIn": null });
    assert!(after_sign_in(&locked).expect("over").is_ok());
}

#[test]
fn a_sign_out_stops_while_the_only_key_may_be_here() {
    let flag = ["neutrafi", "sync", "sign-out", "--without-recovery-key"];
    assert!(parse(&flag).is_ok());
    let mut state = on(json!({ "kind": "up_to_date", "syncedAtMs": 1 }));
    state["recoveryKeySaved"] = json!(false);
    let error = may_sign_out(&state).unwrap_err();
    assert_eq!(error.code, "sync.key_not_saved");
    assert!(error.message.contains("--without-recovery-key"));
    state["recoveryKeySaved"] = json!(true);
    assert!(may_sign_out(&state).is_ok());
    // A key that opens nothing is no loss.
    for mut state in [
        on(json!({ "kind": "key_changed" })),
        json!({ "phase": { "kind": "locked" } }),
        json!({ "phase": { "kind": "off" } }),
    ] {
        state["recoveryKeySaved"] = json!(false);
        assert!(may_sign_out(&state).is_ok(), "{state}");
    }
}
