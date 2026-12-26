//! Two computers with the files of the app, and the real server between them.

use super::super::contract::*;
use super::letting_in::{number_here, number_there};
use super::support::*;
use crate::live_chain_tests::peak_eq;
use crate::sync::store::tests::{doc, Pc, SPEAKERS};
use nf_sync::payload::{DocRef, Document, Kind};
use std::collections::BTreeMap;

const OUTPUTS: [(&str, &str); 2] = [(SPEAKERS, "Desk speakers"), ("dac", "Topping E30")];

pub(super) struct Real {
    pub(super) app: App,
    pub(super) pc: Pc,
}

impl Real {
    fn new(name: &'static str) -> Self {
        Self::of(Pc::new(name))
    }

    pub(super) fn of(pc: Pc) -> Self {
        let app = Self::app(&pc);
        Self { app, pc }
    }

    fn app(pc: &Pc) -> App {
        let pages = Pages::default();
        App::new(pc.host(&OUTPUTS, pages.clone()), pages, &pc.dir.path)
    }

    /// Quit the app and open it again.
    pub(super) fn restart(&mut self) {
        self.app.control.stop();
        self.app = Self::app(&self.pc);
        self.app.control.resume();
    }

    /// The names of the EQs, in order.
    pub(super) fn eqs(&mut self) -> Vec<String> {
        let documents = self.pc.documents().into_values();
        let eqs = documents.filter(|document| document.doc.kind() == Kind::Eq);
        let mut names: Vec<String> = eqs.map(|eq| eq.name).collect();
        names.sort();
        names
    }

    pub(super) fn text(&mut self, doc: &DocRef) -> String {
        self.pc.document(doc).parts["eq.json"].clone()
    }

    fn plays_gain(&self, output: &str, gain_db: f32) -> bool {
        self.pc.sound_of(output).eq == peak_eq(gain_db)
    }
}

/// Sync until nothing is left to do. Both have the same files then.
pub(super) fn settle(one: &mut Real, other: &mut Real) -> BTreeMap<DocRef, Document> {
    for app in [&one.app, &other.app, &one.app, &other.app] {
        assert!(app.is_up_to_date(), "{:#?}", app.state());
    }
    let documents = one.pc.documents();
    assert_eq!(documents, other.pc.documents());
    documents
}

/// A person compares the six digits on both screens and says yes twice.
fn let_in(new: &App, by: &App) {
    new.ask(|worker| worker.join_ask()).expect("ask");
    by.sync();
    let state = by.state();
    let [JoinRequest::Asked { id, .. }] = &state.join_requests[..] else {
        panic!("one request: {state:#?}");
    };
    let (looked, answered) = (id.clone(), id.clone());
    by.ask(move |worker| worker.request_look(&looked))
        .expect("look");
    let here = new.wait("a number here", |state| number_here(state).is_some());
    let there = by.wait("a number there", |state| number_there(state).is_some());
    let number = number_here(&here).expect("number");
    assert!(number.chars().filter(char::is_ascii_digit).count() == 6);
    assert_eq!(number_there(&there).expect("number").1, number);
    by.ask(move |worker| worker.request_answer(&answered, true))
        .expect("yes");
    new.ask(|worker| worker.join_answer(true)).expect("yes");
}

/// What one of the two had before they met.
struct Had {
    room: DocRef,
    bass: DocRef,
    treble: DocRef,
}

/// A MacBook with an account, and a studio PC that was let in and has met it.
fn two_that_met(server: &Server) -> (Real, Real, Had) {
    server.account("mira");
    let (mac, pc) = (Real::new("MacBook Air"), Real::new("Studio PC"));
    let had = Had {
        room: mac.pc.save_room("Studio room"),
        bass: mac.pc.save_eq(None, "Bass", 3.0),
        treble: pc.pc.save_eq(None, "Treble", 1.0),
    };
    mac.pc.save_mic("umik");
    mac.pc.use_profile("dac", &had.room);
    mac.pc.load_eq("dac", &had.bass);
    mac.app.sign_in(server, "mira");
    assert!(mac.app.is_up_to_date());

    pc.app.sign_in(server, "mira");
    assert_eq!(pc.app.state().phase, SyncPhase::Locked { join: None });
    let_in(&pc.app, &mac.app);
    (mac, pc, had)
}

fn two_in_sync(server: &Server) -> (Real, Real, Had) {
    let (mut mac, mut pc, had) = two_that_met(server);
    pc.app.meet();
    settle(&mut mac, &mut pc);
    (mac, pc, had)
}

#[test]
fn the_first_contact_brings_both_sides_together() {
    let server = Server::start();
    let (mut mac, mut pc, had) = two_that_met(&server);
    let state = pc.app.wait("both sides", |state| {
        matches!(state.phase, SyncPhase::FirstContact { .. })
    });
    let SyncPhase::FirstContact { preview } = state.phase else {
        panic!("a preview");
    };
    let shown = |holding: Holding| (holding.profiles, holding.eqs, holding.microphones);
    assert_eq!(shown(preview.account), (1, 1, 1));
    assert_eq!(shown(preview.here), (0, 1, 0));
    assert_eq!(preview.settings_from.as_deref(), Some("MacBook Air"));
    assert_eq!(pc.eqs(), ["Treble"], "nothing changed before the answer");

    pc.app.meet();
    let documents = settle(&mut mac, &mut pc);
    for doc in [&had.room, &had.bass, &had.treble] {
        assert!(documents.contains_key(doc), "{doc:?}");
    }
    assert!(documents.contains_key(&doc(Kind::Microphone, "umik")));
    assert_eq!(server.computers(), 2);

    // A setting follows, and the state of both is there after a restart.
    mac.pc.change_osd();
    settle(&mut mac, &mut pc);
    mac.restart();
    pc.restart();
    settle(&mut mac, &mut pc);
    assert!(pc.app.state().notices.is_empty());
}

#[test]
fn edits_on_both_sides_and_a_conflict_lose_nothing_and_change_no_sound() {
    let server = Server::start();
    let (mut mac, mut pc, had) = two_in_sync(&server);
    let bass = Some(had.bass.id());
    pc.pc.load_eq(SPEAKERS, &had.bass);

    // One edit on each side. What plays follows the other computer, and a
    // person can take that back.
    mac.pc.save_eq(bass, "Bass", 5.0);
    pc.pc.save_eq(Some(had.treble.id()), "Treble, softer", -1.0);
    settle(&mut mac, &mut pc);
    assert_eq!(mac.eqs(), ["Bass", "Treble, softer"]);
    assert!(pc.plays_gain(SPEAKERS, 5.0));
    let state = pc.app.state();
    let [SyncNotice::ChangedWhilePlaying {
        id,
        can_go_back: true,
        ..
    }] = &state.notices[..]
    else {
        panic!("one notice: {:?}", state.notices);
    };
    let id = id.clone();
    pc.app
        .ask(move |worker| worker.go_back(&id))
        .expect("go back");
    assert!(pc.plays_gain(SPEAKERS, 3.0));
    settle(&mut mac, &mut pc);

    // The same EQ on both: ours goes on playing, under the name of the copy.
    mac.pc.save_eq(bass, "Bass", 6.0);
    pc.pc.save_eq(bass, "Bass", -4.0);
    pc.pc.load_eq(SPEAKERS, &had.bass);
    assert!(mac.app.is_up_to_date());
    settle(&mut mac, &mut pc);
    let names = ["Bass", "Bass (from Studio PC)", "Treble, softer"];
    assert_eq!(mac.eqs(), names);
    let sound = pc.pc.sound_of(SPEAKERS);
    assert_eq!(sound.eq, peak_eq(-4.0));
    let copy = doc(Kind::Eq, sound.eq_entry.as_deref().expect("an entry"));
    assert_ne!(copy, had.bass);
    assert_eq!(mac.pc.document(&copy).name, "Bass (from Studio PC)");
    let kept = |notice: &SyncNotice| matches!(notice, SyncNotice::KeptBoth { .. });
    assert!(pc.app.state().notices.iter().any(kept));
}

#[test]
fn a_deletion_of_what_an_output_uses_waits_for_the_person() {
    let server = Server::start();
    let (mut mac, mut pc, had) = two_in_sync(&server);
    pc.pc.load_eq(SPEAKERS, &had.bass);
    pc.pc.name_outputs(&OUTPUTS);
    for (answer, stays) in [(KeepOrDelete::Keep, true), (KeepOrDelete::Delete, false)] {
        mac.pc.delete_eq(&had.bass);
        assert!(mac.app.is_up_to_date() && pc.app.is_up_to_date());
        let state = pc.app.state();
        let [SyncQuestion::DeletedInUse { id, outputs, .. }] = &state.questions[..] else {
            panic!("one question: {:?}", state.questions);
        };
        assert_eq!(outputs[..], ["Desk speakers"]);
        assert!(pc.pc.documents().contains_key(&had.bass));
        let id = id.clone();
        pc.app
            .ask(move |worker| worker.answer(&id, answer))
            .expect("answer");
        let documents = settle(&mut mac, &mut pc);
        assert_eq!(documents.contains_key(&had.bass), stays);
        assert_eq!(pc.app.state().questions, []);
        assert!(pc.plays_gain(SPEAKERS, 3.0), "the sound stays either way");
    }
    assert_eq!(pc.pc.sound_of(SPEAKERS).eq_entry, None);
}

#[test]
fn a_new_key_and_a_server_that_is_away_lose_nothing() {
    let mut server = Server::start();
    let (mut mac, mut pc, had) = two_in_sync(&server);

    // Without the server both go on by themselves, also after a restart.
    server.stop();
    mac.pc.save_eq(Some(had.bass.id()), "Bass", 7.0);
    let new = pc.pc.save_eq(None, "New", 2.0);
    let away = |status| matches!(status, SyncStatus::ServerUnreachable { .. });
    assert!(away(mac.app.sync()) && away(pc.app.sync()));
    assert_eq!((mac.app.state().unsynced, pc.app.state().unsynced), (1, 1));
    pc.restart();
    assert!(away(pc.app.sync()));
    server.start_again();
    assert!(settle(&mut mac, &mut pc).contains_key(&new));
    assert_eq!(pc.eqs(), ["Bass", "New", "Treble"]);
    assert!(pc.app.state().notices.is_empty(), "no copies");

    // A new key: the other computer keeps its files and has to be let in again.
    let before = mac.app.recovery_key();
    mac.app.ask(|worker| worker.start_new()).expect("start new");
    assert!(mac.app.is_up_to_date());
    assert_ne!(mac.app.recovery_key(), before);
    pc.pc.save_eq(Some(new.id()), "New", 4.0);
    let mine = pc.pc.documents();
    assert_eq!(pc.app.sync(), SyncStatus::KeyChanged);
    assert_eq!(pc.pc.documents(), mine);
    assert_ne!(mac.pc.document(&new), mine[&new], "it could not write");
    let_in(&pc.app, &mac.app);
    pc.app.meet();
    settle(&mut mac, &mut pc);
    let names = ["Bass", "New", "New (from Studio PC)", "Treble"];
    assert_eq!(mac.eqs(), names);
    assert_eq!(pc.app.recovery_key(), mac.app.recovery_key());
}

#[test]
fn an_output_takes_the_sound_that_it_has_on_the_other_computer() {
    let server = Server::start();
    let (mut mac, mut pc, had) = two_in_sync(&server);
    mac.pc.name_outputs(&OUTPUTS);
    settle(&mut mac, &mut pc);
    let control = &pc.app.control;
    let computers = control.computers();
    let offers = control.host.output_offers(&computers).expect("offers");
    let dac = offers.iter().find(|offer| offer.output_id == "dac");
    let first = &dac.expect("an offer for the DAC").offers[0];
    assert!(first.same_name);
    let take = TakeSound {
        output_id: "dac".into(),
        offer_id: first.id.clone(),
    };
    let taken = control.host.take_output_sounds(&computers, &[take]);
    taken.expect("take");
    let sound = pc.pc.sound_of("dac");
    assert_eq!(sound.correction.as_deref(), Some(had.room.id()));
    assert_eq!(sound.eq_entry.as_deref(), Some(had.bass.id()));
    assert!(pc.plays_gain("dac", 3.0));
    settle(&mut mac, &mut pc);
}
