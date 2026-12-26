//! What happened during a sync and the person has to hear of. It stays, also
//! across a restart, until they close it.

use super::contract::{OutputOffer, SyncNotice};
use nf_sync::engine::Change;
use nf_sync::payload::{DocRef, Document, Kind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The oldest go first. A page with more than these helps nobody.
const MAX_NOTICES: usize = 20;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Notice {
    pub(super) id: String,
    pub(super) what: What,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum What {
    KeptBoth {
        kind: Kind,
        name: String,
        copy: String,
    },
    ChangedWhilePlaying {
        /// What the person listened to. Later changes do not replace it.
        previous: Document,
        /// Names the content that is here instead, see [`Document::hash`].
        now: String,
        name: String,
        changed_by: String,
    },
    OutputOffer {
        output_id: String,
        output: String,
        from: String,
    },
}

/// `plays`: whether a document is heard now.
pub(super) fn add_changes(
    notices: &mut Vec<Notice>,
    changes: Vec<Change>,
    plays: impl Fn(&DocRef) -> bool,
) {
    for change in changes {
        match change {
            Change::KeptBoth { document, copy } => {
                let what = What::KeptBoth {
                    kind: document.doc.kind(),
                    name: document.name,
                    copy: copy.name,
                };
                add(notices, format!("copy:{}", copy.doc.id()), what);
            }
            Change::Taken {
                document,
                saved_by,
                previous: Some(previous),
            } if plays(&document.doc) => {
                let id = format!("changed:{}:{}", document.doc.kind().as_str(), {
                    document.doc.id()
                });
                // Two changes in a row: go back to what was there before both,
                // unless the person changed something in between.
                let first = notices.iter().find_map(|notice| match &notice.what {
                    What::ChangedWhilePlaying {
                        previous: first,
                        now,
                        ..
                    } if notice.id == id && *now == previous.hash() => Some(first.clone()),
                    _ => None,
                });
                let what = What::ChangedWhilePlaying {
                    previous: first.unwrap_or(previous),
                    now: document.hash(),
                    name: document.name,
                    changed_by: saved_by,
                };
                add(notices, id, what);
            }
            // New here, not heard, or deleted after a question.
            Change::Taken { .. } | Change::Deleted { .. } => {}
        }
    }
}

/// An output that came just now, with a sound of another computer for its name.
pub(super) fn add_offer(notices: &mut Vec<Notice>, offer: &OutputOffer) {
    if let Some(sound) = offer.offers.iter().find(|sound| sound.same_name) {
        let what = What::OutputOffer {
            output_id: offer.output_id.clone(),
            output: offer.output_name.clone(),
            from: sound.computer.clone(),
        };
        add(notices, format!("output:{}", offer.output_id), what);
    }
}

fn add(notices: &mut Vec<Notice>, id: String, what: What) {
    notices.retain(|notice| notice.id != id);
    notices.push(Notice { id, what });
    let extra = notices.len().saturating_sub(MAX_NOTICES);
    notices.drain(..extra);
}

/// `here`: the hash of each document of this computer.
pub(super) fn show(notices: &[Notice], here: &BTreeMap<DocRef, String>) -> Vec<SyncNotice> {
    let show = |notice: &Notice| {
        let id = notice.id.clone();
        match notice.what.clone() {
            What::KeptBoth { kind, name, copy } => SyncNotice::KeptBoth {
                id,
                item_kind: kind,
                name,
                copy_name: copy,
            },
            What::ChangedWhilePlaying {
                previous,
                now,
                name,
                changed_by,
            } => SyncNotice::ChangedWhilePlaying {
                id,
                name,
                changed_by,
                // Not after an edit of the person: that would throw it away.
                can_go_back: here.get(&previous.doc) == Some(&now),
            },
            What::OutputOffer { output, from, .. } => SyncNotice::OutputOffer {
                id,
                output_name: output,
                from,
            },
        }
    };
    notices.iter().map(show).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eq(text: &str) -> Document {
        Document {
            doc: DocRef::new(Kind::Eq, "a").expect("id"),
            name: "Bass".into(),
            parts: BTreeMap::from([("eq.json".into(), text.into())]),
        }
    }

    fn taken(before: &str, after: &str) -> Vec<Change> {
        vec![Change::Taken {
            document: eq(after),
            saved_by: "PC".into(),
            previous: Some(eq(before)),
        }]
    }

    fn previous(notices: &[Notice]) -> &Document {
        match notices {
            [Notice {
                what: What::ChangedWhilePlaying { previous, .. },
                ..
            }] => previous,
            _ => panic!("one notice"),
        }
    }

    #[test]
    fn going_back_skips_every_change_since_the_person_listened() {
        let mut notices = Vec::new();
        add_changes(&mut notices, taken("one", "two"), |_| true);
        add_changes(&mut notices, taken("two", "three"), |_| true);
        assert!(*previous(&notices) == eq("one"));
        // The person changed it to "mine" before the next one came.
        add_changes(&mut notices, taken("mine", "four"), |_| true);
        assert!(*previous(&notices) == eq("mine"));
    }

    #[test]
    fn an_edit_after_the_change_cannot_be_thrown_away() {
        let mut notices = Vec::new();
        add_changes(&mut notices, taken("one", "two"), |_| true);
        let can_go_back = |text: &str| {
            let here = BTreeMap::from([(eq(text).doc, eq(text).hash())]);
            matches!(
                show(&notices, &here)[..],
                [SyncNotice::ChangedWhilePlaying {
                    can_go_back: true,
                    ..
                }]
            )
        };
        assert!(can_go_back("two"));
        assert!(!can_go_back("mine"));
    }

    #[test]
    fn a_change_that_nobody_hears_is_no_news() {
        let mut notices = Vec::new();
        add_changes(&mut notices, taken("one", "two"), |_| false);
        assert!(notices.is_empty());
    }

    #[test]
    fn the_list_does_not_grow_for_ever() {
        let mut notices = Vec::new();
        for number in 0..50 {
            let what = What::KeptBoth {
                kind: Kind::Eq,
                name: String::new(),
                copy: String::new(),
            };
            add(&mut notices, number.to_string(), what);
        }
        assert_eq!(notices.len(), MAX_NOTICES);
        assert_eq!(notices[MAX_NOTICES - 1].id, "49");
    }
}
