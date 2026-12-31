//! Sounds of other computers for the outputs here.

use super::*;
use crate::sync::contract::TakeSound;
use crate::sync::store::offers::{offers_for, take_for};

fn outputs() -> Vec<(String, String)> {
    vec![
        ("mac-speakers".to_owned(), "MacBook speakers".to_owned()),
        ("usb-dac".to_owned(), "Topping E30".to_owned()),
    ]
}

/// The studio PC with a sound on two outputs, and a MacBook that has met it.
fn set_up() -> (Pc, Pc, Vec<Document>, DocRef, DocRef) {
    let (mut pc, mut mac) = two();
    let (room, eq) = (pc.save_room("Studio room"), pc.save_eq(None, "Bass", 3.0));
    pc.use_profile("dac", &room);
    pc.load_eq("dac", &eq);
    pc.load_eq(SPEAKERS, &eq);
    let names = [("dac", "Topping E30"), (SPEAKERS, "Monitors")];
    pc.files().control().name_outputs(names.into_iter());
    pc.sync();
    mac.sync();
    let computers = mac.engine().computers().cloned().collect();
    (pc, mac, computers, room, eq)
}

fn take(output: &str, offer: &str) -> Vec<TakeSound> {
    let take = serde_json::json!([{ "outputId": output, "offerId": offer }]);
    serde_json::from_value(take).expect("take")
}

#[test]
fn an_output_takes_the_sound_and_keeps_its_volume_and_its_unsaved_eq() {
    let (pc, mut mac, computers, room, eq) = set_up();
    let offers = offers_for(mac.files(), &computers, &outputs());
    let shown = serde_json::to_value(&offers).expect("json");
    assert_eq!(shown.as_array().expect("a list").len(), 2);
    let dac = &shown[1];
    assert_eq!(dac["outputId"], "usb-dac");
    let first = &dac["offers"][0];
    assert_eq!(first["outputName"], "Topping E30");
    assert_eq!(
        first["sameName"], true,
        "the one with the same name comes first"
    );
    assert_eq!(dac["offers"][1]["sameName"], false);

    mac.files().control().set_eq_of("usb-dac", peak_eq(-7.0));
    let volume = mac.files().control().software_volume();
    let id = first["id"].as_str().expect("id").to_owned();
    mac.told();
    take_for(mac.files(), &computers, &take("usb-dac", &id), &outputs()).expect("take");
    let sound = mac.files().control().sound_of("usb-dac");
    let theirs = pc.files().control().sound_of("dac");
    assert_eq!(sound.correction.as_deref(), Some(room.id()));
    assert_eq!((sound.eq, sound.target), (theirs.eq, theirs.target));
    assert_eq!(sound.eq_entry.as_deref(), Some(eq.id()));
    assert_eq!(sound.name, "Topping E30");
    assert_eq!(mac.files().control().software_volume(), volume);
    assert_eq!(mac.told(), ["sound"]);
    let kept = mac.files().eqs.list().expect("list").entries;
    let kept = kept.iter().find(|entry| entry.eq == peak_eq(-7.0));
    assert_eq!(kept.expect("kept").name, "Topping E30 (before the copy)");

    // It has this sound now, so nothing is offered for it but the other one.
    let offers = offers_for(mac.files(), &computers, &outputs());
    let shown = serde_json::to_value(&offers).expect("json");
    assert_eq!(shown[1]["offers"].as_array().expect("a list").len(), 1);
    assert!(mac.store.in_use(&room));
}

#[test]
fn a_sound_is_taken_whole_or_not_at_all() {
    let (_pc, mut mac, computers, room, _) = set_up();
    let offers = serde_json::to_value(offers_for(mac.files(), &computers, &outputs()));
    let offers = offers.expect("json");
    let id = offers[1]["offers"][0]["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let before = mac.files().control().sounds();
    let code = |mac: &Pc, take: &[TakeSound]| {
        let taken = take_for(mac.files(), &computers, take, &outputs());
        taken.expect_err("refused").code
    };
    let mut both = take("mac-speakers", &id);
    both.extend(take("usb-dac", "gone/dac"));
    assert_eq!(code(&mac, &both), "sync.offer_gone");
    assert_eq!(code(&mac, &take("unplugged", &id)), "sync.offer_gone");
    mac.busy.store(true, Ordering::Relaxed);
    assert_eq!(code(&mac, &take("usb-dac", &id)), "sync.busy");
    mac.busy.store(false, Ordering::Relaxed);

    // Without the profile it is not the sound that it is over there.
    let ours = mac.document(&room);
    mac.store.delete(&ours).expect("delete");
    let offers = offers_for(mac.files(), &computers, &outputs());
    let offers = serde_json::to_string(&offers).expect("json");
    assert!(
        offers.contains("Monitors") && !offers.contains(&id),
        "{offers}"
    );
    assert_eq!(code(&mac, &take("usb-dac", &id)), "sync.offer_gone");
    assert_eq!(mac.files().control().sounds(), before);
}

#[test]
fn a_group_neither_offers_a_sound_nor_is_offered_one() {
    let (mut pc, mut mac, _, _, eq) = set_up();
    // An earlier version saved one for a group as a whole. It never plays now.
    pc.load_eq("group-desk", &eq);
    pc.sync();
    mac.sync();
    let computers: Vec<Document> = mac.engine().computers().cloned().collect();
    let theirs = computer::parse(&computers[0]).expect("the studio PC");
    let named: Vec<&str> = theirs.outputs.keys().map(String::as_str).collect();
    assert!(named.contains(&"dac"), "{named:?}");
    assert!(!named.contains(&"group-desk"), "{named:?}");

    let mut here = outputs();
    here.insert(0, ("group-both".to_owned(), "Both".to_owned()));
    let offers = serde_json::to_value(offers_for(mac.files(), &computers, &here)).expect("json");
    let to: Vec<_> = offers.as_array().expect("a list").iter().collect();
    assert_eq!(to.len(), 2, "{to:?}");
    assert!(to.iter().all(|offer| offer["outputId"] != "group-both"));
}
