//! Keeping both versions of a document.

use super::{LocalStore, Refused, WriteError};
use crate::payload::{DocRef, Document, MAX_NAME_CHARS};
use crate::{hex, sha256};

const MAX_ID_BASE: usize = 55;

/// Save `document` under a new id and as `Studio room (from MacBook Air)`.
///
/// The id comes from the content. After a crash, or when a backup is restored a
/// second time, this finds the copy that is there already.
pub(crate) fn save_copy(
    store: &mut dyn LocalStore,
    document: &Document,
    from: &str,
) -> Result<Document, WriteError> {
    // Read again: this sync may have saved other copies.
    let here = store.list().map_err(WriteError::Failed)?;
    let mut number = 0_u32;
    loop {
        let id = copy_id(document, number).ok_or_else(|| failed(Refused::Newer))?;
        number += 1;
        if here.unreadable.contains(&id) {
            continue;
        }
        if let Some(there) = here.documents.iter().find(|other| other.doc == id) {
            let copy = store.renamed(document, &id, &there.name).map_err(failed)?;
            if copy == *there {
                return Ok(copy);
            }
            // The person changed that copy since.
            continue;
        }
        let name = copy_name(&document.name, from, |name| {
            here.documents
                .iter()
                .any(|other| other.doc.kind() == id.kind() && other.name == name)
        });
        let copy = store.renamed(document, &id, &name).map_err(failed)?;
        return store.write(&copy, None);
    }
}

fn failed(refused: Refused) -> WriteError {
    WriteError::Failed(match refused {
        Refused::Newer => "A newer version of Neutrafi saved this.".to_owned(),
        Refused::Invalid(reason) => reason,
    })
}

fn copy_id(document: &Document, number: u32) -> Option<DocRef> {
    let (kind, id) = (document.doc.kind(), document.doc.id());
    let unique = sha256(&[
        id.as_bytes(),
        &[0],
        document.hash().as_bytes(),
        &number.to_be_bytes(),
    ]);
    let base = id.get(..MAX_ID_BASE).unwrap_or(id);
    DocRef::new(kind, &format!("{base}-{}", hex(&unique[..4])))
}

fn copy_name(name: &str, from: &str, taken: impl Fn(&str) -> bool) -> String {
    let from: String = from
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_NAME_CHARS / 2)
        .collect();
    let mut number = 1_u32;
    loop {
        let suffix = if number == 1 {
            format!(" (from {from})")
        } else {
            format!(" (from {from}) {number}")
        };
        let room = MAX_NAME_CHARS.saturating_sub(suffix.chars().count());
        let base: String = name.chars().take(room).collect();
        let copy = format!("{}{suffix}", base.trim_end());
        if !taken(&copy) {
            return copy;
        }
        number += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_have_the_name_of_their_computer_and_never_the_same_one() {
        let name =
            |taken: &[&str]| copy_name("Studio room", "MacBook Air", |name| taken.contains(&name));
        assert_eq!(name(&[]), "Studio room (from MacBook Air)");
        assert_eq!(
            name(&["Studio room (from MacBook Air)"]),
            "Studio room (from MacBook Air) 2"
        );
        assert_eq!(
            name(&[
                "Studio room (from MacBook Air)",
                "Studio room (from MacBook Air) 2"
            ]),
            "Studio room (from MacBook Air) 3"
        );
    }

    #[test]
    fn a_copy_of_a_long_name_keeps_the_computer_and_stays_within_the_limit() {
        let copy = copy_name(&"ä".repeat(120), &"c".repeat(400), |_| false);
        assert_eq!(copy.chars().count(), MAX_NAME_CHARS);
        assert!(copy.ends_with("ccc)"));
        assert!(copy.starts_with("äää"));
    }
}
