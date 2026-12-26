mod account;
pub(crate) mod memory;
mod rules;
mod safety;
mod simulation;
mod table;

use super::{Change, Report};
use crate::keys::Seed;
use memory::{Cloud, Computer};
use std::cell::RefCell;
use std::rc::Rc;

/// Computers that are signed in to one empty account.
fn computers<const N: usize>(names: [&str; N]) -> ([Computer; N], Rc<RefCell<Cloud>>) {
    let seed = Rc::new(Seed::generate().expect("seed"));
    let cloud = Rc::new(RefCell::new(Cloud::default()));
    cloud.borrow_mut().account.key_id = seed.keys().expect("keys").key_id().to_owned();
    let computers = names.map(|name| Computer::new(name, &seed, &cloud));
    (computers, cloud)
}

/// Two computers that have the same EQ `a`, and `b` and `c`.
fn in_sync() -> ([Computer; 2], Rc<RefCell<Cloud>>) {
    let ([mut mac, mut pc], cloud) = computers(["Mac", "PC"]);
    for id in ["a", "b", "c"] {
        mac.save(&memory::eq(id), &format!("Name {id}"), "one");
    }
    mac.sync();
    pc.sync();
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    ([mac, pc], cloud)
}

/// All computers show the same, and another sync of each changes nothing.
fn assert_same(all: &mut [&mut Computer], cloud: &Rc<RefCell<Cloud>>) {
    for _ in 0..2 {
        for computer in all.iter_mut() {
            computer.sync();
        }
    }
    let puts = cloud.borrow().puts;
    for computer in all.iter_mut() {
        let report = computer.sync();
        assert!(report.complete);
        assert_eq!(report.changes, []);
    }
    assert_eq!(cloud.borrow().puts, puts, "a sync without a change uploads");
    let first = all[0].texts();
    for computer in &all[1..] {
        assert_eq!(computer.texts(), first, "{}", computer.this.name);
    }
}

fn no_copies(report: &Report) -> bool {
    !report
        .changes
        .iter()
        .any(|change| matches!(change, Change::KeptBoth { .. }))
}
