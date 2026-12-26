//! Four computers, one server, and everything that goes wrong between them.
//!
//! After any history, once nobody changes anything any more:
//! 1. all computers have the same documents,
//! 2. the exchange stops,
//! 3. each content that a person saved is still there, unless a person
//!    replaced or deleted it on a computer that showed it.

use super::memory::{text, Account, Cloud, Computer};
use crate::engine::{Answer, Outcome, ServerError, SyncError};
use crate::keys::Seed;
use crate::payload::{DocRef, Kind};
use nf_test_support::env_cases;
use proptest::prelude::*;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

const COMPUTERS: usize = 4;
const SLOTS: usize = 6;

#[derive(Clone, Debug)]
enum Step {
    /// Save new content, in a document that is there or a new one.
    Save {
        on: usize,
        slot: usize,
    },
    /// Save what another computer has there, as a person who types the same.
    SaveSame {
        on: usize,
        slot: usize,
    },
    Rename {
        on: usize,
        slot: usize,
    },
    Delete {
        on: usize,
        slot: usize,
    },
    DeleteAll {
        on: usize,
    },
    Use {
        on: usize,
        slot: usize,
    },
    /// The process or the connection ends after this many calls.
    Sync {
        on: usize,
        ends_after: Option<usize>,
        old_list: bool,
    },
    Answer {
        on: usize,
        delete: bool,
    },
    Busy {
        on: usize,
        busy: bool,
    },
    DiskFull {
        on: usize,
        full: bool,
    },
    Unreadable {
        on: usize,
        slot: usize,
    },
    Readable {
        on: usize,
    },
    /// Turn the two switches of a computer.
    Choose {
        on: usize,
        sound: bool,
        settings: bool,
    },
    /// Sign out and in again, which forgets everything.
    ForgetState {
        on: usize,
    },
    /// Set up the next computer from a copy of this one, with its memory.
    CopyComputer {
        on: usize,
    },
    BackUpServer,
    RestoreServer,
    NewStart {
        on: usize,
    },
}

fn step() -> impl Strategy<Value = Step> {
    let on = 0..COMPUTERS;
    let slot = 0..SLOTS;
    let end = prop_oneof![2 => Just(None), 1 => (1_usize..25).prop_map(Some)];
    prop_oneof![
        12 => (on.clone(), slot.clone()).prop_map(|(on, slot)| Step::Save { on, slot }),
        2 => (on.clone(), slot.clone()).prop_map(|(on, slot)| Step::SaveSame { on, slot }),
        3 => (on.clone(), slot.clone()).prop_map(|(on, slot)| Step::Rename { on, slot }),
        5 => (on.clone(), slot.clone()).prop_map(|(on, slot)| Step::Delete { on, slot }),
        1 => on.clone().prop_map(|on| Step::DeleteAll { on }),
        2 => (on.clone(), slot.clone()).prop_map(|(on, slot)| Step::Use { on, slot }),
        18 => (on.clone(), end, any::<bool>())
            .prop_map(|(on, ends_after, old_list)| Step::Sync { on, ends_after, old_list }),
        3 => (on.clone(), any::<bool>()).prop_map(|(on, delete)| Step::Answer { on, delete }),
        1 => (on.clone(), any::<bool>()).prop_map(|(on, busy)| Step::Busy { on, busy }),
        1 => (on.clone(), any::<bool>()).prop_map(|(on, full)| Step::DiskFull { on, full }),
        1 => (on.clone(), slot).prop_map(|(on, slot)| Step::Unreadable { on, slot }),
        1 => on.clone().prop_map(|on| Step::Readable { on }),
        1 => (on.clone(), any::<bool>(), any::<bool>())
            .prop_map(|(on, sound, settings)| Step::Choose { on, sound, settings }),
        1 => on.clone().prop_map(|on| Step::ForgetState { on }),
        1 => on.clone().prop_map(|on| Step::CopyComputer { on }),
        2 => Just(Step::BackUpServer),
        2 => Just(Step::RestoreServer),
        1 => on.prop_map(|on| Step::NewStart { on }),
    ]
}

struct World {
    computers: Vec<Computer>,
    cloud: Rc<RefCell<Cloud>>,
    /// The key of the account, and the one of the backup.
    seed: Rc<Seed>,
    backup: Option<(Rc<Seed>, Account)>,
    /// What the account held after the last request of each computer.
    last_seen: Vec<Account>,
    /// Contents that no person replaced or deleted. Settings are not in here:
    /// for them the last computer wins.
    kept: BTreeSet<String>,
    contents: usize,
    seeds: u8,
    /// Two computers have the same id, so they are one in the list.
    is_copied: bool,
}

/// Always the same ones, so that a failing case fails again.
fn fixed_seed(number: u8) -> Rc<Seed> {
    Rc::new(Seed::from_bytes(&[number; 16]).expect("16 bytes"))
}

impl World {
    fn new() -> Self {
        let seed = fixed_seed(0);
        let cloud = Rc::new(RefCell::new(Cloud::default()));
        cloud.borrow_mut().account.key_id = seed.keys().expect("keys").key_id().to_owned();
        let computers: Vec<Computer> = (0..COMPUTERS)
            .map(|number| Computer::new(&format!("PC{number}"), &seed, &cloud))
            .collect();
        let empty = cloud.borrow().account.clone();
        Self {
            last_seen: vec![empty; COMPUTERS],
            computers,
            cloud,
            seed,
            backup: None,
            kept: BTreeSet::new(),
            contents: 0,
            seeds: 0,
            is_copied: false,
        }
    }

    /// A document that the person sees: the documents of a computer in order,
    /// or one of a few common ids, so that computers also make the same one.
    fn pick(&self, on: usize, slot: usize) -> DocRef {
        let files = &self.computers[on].files.files;
        let shown: Vec<&DocRef> = files
            .keys()
            .filter(|doc| doc.kind() != Kind::Computer)
            .collect();
        if slot.is_multiple_of(2) {
            if let Some(doc) = shown.get(slot * 7 % shown.len().max(1)) {
                return (*doc).clone();
            }
        }
        let common = [
            (Kind::Eq, "bass"),
            (Kind::Profile, "studio"),
            (Kind::Settings, "hud"),
            (Kind::Microphone, "umik"),
            (Kind::Eq, "voice"),
            (Kind::Profile, "desk"),
        ];
        let (kind, id) = common[slot];
        DocRef::new(kind, id).expect("id")
    }

    /// A person replaces or deletes what this computer shows.
    fn let_go(&mut self, on: usize, doc: &DocRef) {
        if let Some(text) = self.computers[on].text(doc) {
            self.kept.remove(&text);
        }
    }

    fn save(&mut self, on: usize, doc: &DocRef, text: String) {
        self.let_go(on, doc);
        if doc.kind() != Kind::Settings {
            self.kept.insert(text.clone());
        }
        let name = match self.computers[on].files.files.get(doc) {
            Some(file) => file.name.clone(),
            None => format!("Name {}", doc.id()),
        };
        self.computers[on].save(doc, &name, &text);
    }

    fn is_readable(&self, on: usize, doc: &DocRef) -> bool {
        !self.computers[on].files.unreadable.contains(doc)
    }

    fn apply(&mut self, step: Step) {
        match step {
            Step::Save { on, slot } => {
                let doc = self.pick(on, slot);
                if self.is_readable(on, &doc) {
                    self.contents += 1;
                    self.save(on, &doc, format!("content {}", self.contents));
                }
            }
            Step::SaveSame { on, slot } => {
                let doc = self.pick(on, slot);
                let other = self.computers[(on + 1) % COMPUTERS].text(&doc);
                if let Some(text) = other.filter(|_| self.is_readable(on, &doc)) {
                    // The one who saved it first counts.
                    self.let_go(on, &doc);
                    self.computers[on].save(&doc, &format!("Name {}", doc.id()), &text);
                }
            }
            Step::Rename { on, slot } => {
                let doc = self.pick(on, slot);
                self.contents += 1;
                let name = format!("Renamed {}", self.contents);
                let text = self.computers[on].text(&doc);
                if let Some(text) = text.filter(|_| self.is_readable(on, &doc)) {
                    self.computers[on].save(&doc, &name, &text);
                }
            }
            Step::Delete { on, slot } => {
                let doc = self.pick(on, slot);
                self.delete(on, &doc);
            }
            Step::DeleteAll { on } => {
                for doc in self.computers[on].texts().into_keys() {
                    self.delete(on, &doc);
                }
            }
            Step::Use { on, slot } => {
                let doc = self.pick(on, slot);
                if self.computers[on].text(&doc).is_some() {
                    self.computers[on].files.in_use.insert(doc);
                }
            }
            Step::Sync {
                on,
                ends_after,
                old_list,
            } => {
                self.sync(on, ends_after, old_list);
            }
            Step::Answer { on, delete } => self.answer(on, delete),
            Step::Busy { on, busy } => self.computers[on].files.busy = busy,
            Step::DiskFull { on, full } => self.computers[on].files.disk_full = full,
            Step::Unreadable { on, slot } => {
                let doc = self.pick(on, slot);
                if self.computers[on].text(&doc).is_some() {
                    self.computers[on].files.unreadable.insert(doc);
                }
            }
            Step::Readable { on } => self.computers[on].files.unreadable.clear(),
            Step::Choose {
                on,
                sound,
                settings,
            } => self.computers[on].choose(sound, settings),
            Step::ForgetState { on } => self.computers[on].files.state = None,
            Step::CopyComputer { on } => self.copy_computer(on),
            Step::BackUpServer => {
                self.backup = Some((Rc::clone(&self.seed), self.cloud.borrow().account.clone()));
            }
            Step::RestoreServer => {
                // Both at once can lose the older of two changes: the numbers of
                // two computers with one memory say nothing about their order.
                let backup = self.backup.as_ref().filter(|_| !self.is_copied);
                if let Some((seed, account)) = backup {
                    self.seed = Rc::clone(seed);
                    self.cloud.borrow_mut().account = account.clone();
                    self.last_seen = vec![account.clone(); COMPUTERS];
                }
            }
            Step::NewStart { on } => {
                self.seeds += 1;
                self.seed = fixed_seed(self.seeds);
                let account = Account {
                    key_id: self.seed.keys().expect("keys").key_id().to_owned(),
                    ..Account::default()
                };
                self.last_seen = vec![account.clone(); COMPUTERS];
                self.cloud.borrow_mut().account = account;
                self.let_in(on);
            }
        }
    }

    /// What was on the next computer is gone, as the person wanted.
    fn copy_computer(&mut self, on: usize) {
        let to = (on + 1) % COMPUTERS;
        for doc in self.computers[to].texts().into_keys() {
            self.let_go(to, &doc);
        }
        let from = &self.computers[on];
        let mut copy = Computer::new(&from.this.name, &from.seed, &self.cloud);
        copy.files.files.clone_from(&from.files.files);
        copy.files.unreadable.clone_from(&from.files.unreadable);
        copy.files.in_use.clone_from(&from.files.in_use);
        copy.files.state.clone_from(&from.files.state);
        copy.files.writes = self.computers[to].files.writes;
        self.computers[to] = copy;
        self.last_seen[to] = self.last_seen[on].clone();
        self.is_copied = true;
    }

    fn delete(&mut self, on: usize, doc: &DocRef) {
        if self.is_readable(on, doc) && self.computers[on].text(doc).is_some() {
            self.let_go(on, doc);
            self.computers[on].delete(doc);
        }
    }

    fn let_in(&mut self, on: usize) {
        self.computers[on].seed = Rc::clone(&self.seed);
        self.computers[on].line.key_id = self.seed.keys().expect("keys").key_id().to_owned();
    }

    /// False if the computer has to be let in or to meet the account first.
    fn sync(&mut self, on: usize, ends_after: Option<usize>, old_list: bool) -> bool {
        let computer = &mut self.computers[on];
        computer.line.old_list = old_list.then(|| self.last_seen[on].clone());
        computer.files.fuse.set(ends_after);
        let result = computer.try_sync();
        computer.files.fuse.set(None);
        computer.line.old_list = None;
        self.last_seen[on] = self.cloud.borrow().account.clone();
        let synced = matches!(result, Ok(Outcome::Synced(_)));
        match result {
            Ok(Outcome::FirstContact(_)) => {
                let choices = computer.engine().choices();
                computer.choose(choices.sound, choices.settings);
            }
            Ok(Outcome::Synced(_)) => {}
            Err(SyncError::Server(ServerError::KeyChanged)) => self.let_in(on),
            Err(_) => assert!(ends_after.is_some(), "a sync failed without a reason"),
        }
        // Whatever an output uses is there.
        let computer = &self.computers[on];
        for doc in &computer.files.in_use {
            assert!(computer.text(doc).is_some(), "an output lost its {doc:?}");
        }
        synced
    }

    fn answer(&mut self, on: usize, delete: bool) {
        let engine = self.computers[on].engine();
        let asked: Vec<DocRef> = engine.questions().iter().map(|q| q.doc.clone()).collect();
        for doc in asked {
            if delete {
                self.let_go(on, &doc);
            }
            let answer = if delete { Answer::Delete } else { Answer::Keep };
            self.computers[on].answer(&doc, answer);
        }
    }

    /// Everything works again, nobody changes anything, and each computer syncs
    /// now and then.
    fn settle(&mut self) {
        for computer in &mut self.computers {
            computer.files.busy = false;
            computer.files.disk_full = false;
            computer.files.unreadable.clear();
            computer.choose(true, true);
        }
        let mut quiet = 0;
        for round in 0.. {
            assert!(round < 20, "the exchange does not end");
            let before = self.activity();
            let mut all_synced = true;
            for on in 0..COMPUTERS {
                self.answer(on, false);
                all_synced &= self.sync(on, None, false);
            }
            quiet = if all_synced && self.activity() == before {
                quiet + 1
            } else {
                0
            };
            if quiet == 2 {
                break;
            }
        }
    }

    /// Uploads, downloads and writes so far.
    fn activity(&self) -> (usize, usize, usize) {
        let cloud = self.cloud.borrow();
        let writes = self
            .computers
            .iter()
            .map(|computer| computer.files.writes)
            .sum();
        (
            cloud.puts,
            writes,
            self.computers.iter().map(|c| c.texts().len()).sum(),
        )
    }

    fn check(&self) {
        let first = self.computers[0].texts();
        for computer in &self.computers {
            assert_eq!(computer.texts(), first, "on {}", computer.this.name);
            if !self.is_copied {
                assert_eq!(computer.engine().computers().count(), COMPUTERS - 1);
            }
            assert!(computer.engine().questions().is_empty());
        }
        let shown: BTreeSet<String> = self.computers[0]
            .files
            .files
            .values()
            .map(|file| text(file).to_owned())
            .collect();
        let lost: Vec<&String> = self.kept.difference(&shown).collect();
        assert!(lost.is_empty(), "lost {lost:?}, left {first:?}");
    }
}

fn run(steps: Vec<Step>) {
    let mut world = World::new();
    for step in steps {
        world.apply(step);
    }
    world.settle();
    world.check();
}

proptest! {
    #![proptest_config(ProptestConfig { cases: env_cases(400), ..ProptestConfig::default() })]

    #[test]
    fn computers_agree_and_lose_nothing(steps in proptest::collection::vec(step(), 1..60)) {
        run(steps);
    }
}
