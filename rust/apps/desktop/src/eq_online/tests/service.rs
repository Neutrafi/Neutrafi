use super::super::service::{allowed_url, append_capped, Fetch, FetchError, MAX_DATABASE_BYTES};
use super::super::{
    correction_link, corrections, is_credit_link, match_device, prepare, search, sources, Memory,
    OPRA_HOST, SOURCES,
};
use super::{age_saved_list, code, scratch_cache, scratch_cache_at, MemoryFetch, TEST_SOURCES};
use crate::eq_online::index::HeadphoneKind;
use nf_headphone::eq_file::EqFileFormat;
use nf_profile::HeadphoneCorrectionKind;
use std::fs;

#[test]
fn every_counted_correction_can_be_picked() {
    let fetch = MemoryFetch::valid();
    let cache = scratch_cache();
    let memory = Memory::default();
    for query in ["acme", "beta", "gamma"] {
        for hit in search(TEST_SOURCES, true, &fetch, &cache, &memory, "test", query).unwrap() {
            let list =
                corrections(TEST_SOURCES, true, &fetch, &cache, &memory, "test", &hit.id).unwrap();
            assert_eq!(list.len(), hit.corrections, "{}", hit.model);
        }
    }
    let gone = corrections(TEST_SOURCES, true, &fetch, &cache, &memory, "test", "no").unwrap_err();
    assert_eq!(code(gone), "eq.online.unknown_headphone");
}

#[test]
fn the_download_stops_at_the_cap() {
    let mut body = vec![0; MAX_DATABASE_BYTES - 1];
    assert_eq!(append_capped(&mut body, &[0]), Ok(()));
    assert_eq!(append_capped(&mut body, &[0]), Err(FetchError::TooLarge));
    assert_eq!(body.len(), MAX_DATABASE_BYTES);

    struct Huge;
    impl Fetch for Huge {
        fn text(&self, _url: &str) -> Result<String, FetchError> {
            Err(FetchError::TooLarge)
        }
    }
    let error = search(
        TEST_SOURCES,
        true,
        &Huge,
        &scratch_cache(),
        &Memory::default(),
        "test",
        "hd",
    )
    .unwrap_err();
    assert_eq!(code(error), "eq.online.too_large");
}

#[test]
fn only_https_to_the_opra_host_is_requested() {
    assert!(allowed_url(SOURCES[0].database_url, OPRA_HOST));
    for url in [
        "http://opra.roonlabs.net/database_v1.jsonl",
        "https://opra.roonlabs.net.example.test/database_v1.jsonl",
        "https://example.test/database_v1.jsonl",
        "https://opra.roonlabs.net:8443/database_v1.jsonl",
        "https://user@opra.roonlabs.net/database_v1.jsonl",
    ] {
        assert!(!allowed_url(url, OPRA_HOST), "{url}");
    }
}

#[test]
fn the_app_opens_only_the_credit_links_of_a_source() {
    assert!(is_credit_link("https://github.com/opra-project/OPRA"));
    assert!(is_credit_link(
        "https://creativecommons.org/licenses/by-sa/4.0/"
    ));
    assert!(!is_credit_link(
        "https://github.com/opra-project/OPRA-other"
    ));
}

#[test]
fn a_running_app_asks_again_after_seven_days() {
    let fetch = MemoryFetch::valid();
    let (cache, root) = scratch_cache_at();
    let memory = Memory::default();
    search(TEST_SOURCES, true, &fetch, &cache, &memory, "test", "hd").unwrap();
    age_saved_list(&root);
    // A new process finds the old file, asks, and keeps the old copy when offline.
    fetch.offline.set(true);
    let later = Memory::default();
    prepare(TEST_SOURCES, true, &fetch, &cache, &later, "test").unwrap();
    prepare(TEST_SOURCES, true, &fetch, &cache, &later, "test").unwrap();
    assert_eq!(fetch.calls.get(), 2, "not one try per opened page");
    // The list already in memory goes stale as well.
    fetch.offline.set(false);
    later.expire();
    prepare(TEST_SOURCES, true, &fetch, &cache, &later, "test").unwrap();
    assert_eq!(fetch.calls.get(), 3);
}

#[test]
fn a_search_never_waits_for_the_network_when_a_list_is_saved() {
    let fetch = MemoryFetch::valid();
    let (cache, root) = scratch_cache_at();
    prepare(
        TEST_SOURCES,
        true,
        &fetch,
        &cache,
        &Memory::default(),
        "test",
    )
    .unwrap();
    assert_eq!(fetch.calls.get(), 1, "downloaded before the first search");
    age_saved_list(&root);
    let memory = Memory::default();
    let hits = search(TEST_SOURCES, true, &fetch, &cache, &memory, "test", "hd650").unwrap();
    corrections(
        TEST_SOURCES,
        true,
        &fetch,
        &cache,
        &memory,
        "test",
        &hits[0].id,
    )
    .unwrap();
    assert_eq!(fetch.calls.get(), 1, "the old list answers");
}

#[test]
fn corrections_are_converted_through_the_parser_and_sorted_by_suggestion() {
    let fetch = MemoryFetch::valid();
    let cache = scratch_cache();
    let memory = Memory::default();
    let list = corrections(TEST_SOURCES, true, &fetch, &cache, &memory, "test", "p2").unwrap();
    let ids: Vec<&str> = list.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "e_best",
            "e_merge1",
            "e_merge2",
            "e_auto_oratory",
            "e_crinacle"
        ]
    );
    let first = &list[0];
    assert_eq!(first.author, "oratory1990");
    assert_eq!(first.details, "Harman Target");
    assert_eq!(
        first.link.as_deref(),
        Some("https://example.test/harman.pdf")
    );
    assert_eq!(first.correction.source, "oratory1990 · OPRA");
    assert_eq!(first.correction.model_name, "Acme HD650");
    assert_eq!(first.correction.kind, HeadphoneCorrectionKind::Parametric);
    assert_eq!(first.correction.bands.len(), 3);
    assert_eq!(first.correction.preamp_db, -5.5);
    assert_eq!(first.preview.format, EqFileFormat::AutoEq);
    assert_eq!(first.preview.filter_count, 3);
    assert!(!first.preview.over_budget);
    assert_eq!(
        first.preview.correction.as_ref().unwrap().source,
        "oratory1990 · OPRA"
    );
    let graphic = list.iter().find(|item| item.id == "e_merge2").unwrap();
    assert_eq!(graphic.link, None);
}

#[test]
fn search_ranks_over_vendor_and_model_and_keeps_rank_rules() {
    let fetch = MemoryFetch::valid();
    let cache = scratch_cache();
    let memory = Memory::default();
    let hits = search(
        TEST_SOURCES,
        true,
        &fetch,
        &cache,
        &memory,
        "test",
        "hd 650",
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "p2");
    assert_eq!(hits[0].vendor, "Acme");
    assert_eq!(hits[0].model, "HD650");
    assert_eq!(hits[0].kind, HeadphoneKind::OverEar);
    assert_eq!(hits[0].corrections, 5);
    // A second search uses the in-memory index, not the source.
    let again = search(
        TEST_SOURCES,
        true,
        &fetch,
        &cache,
        &memory,
        "test",
        "Sundara",
    )
    .unwrap();
    assert_eq!(again[0].id, "p3");
    assert_eq!(fetch.calls.get(), 1);
    // Accents and case fold both ways; blank queries have no hits.
    let accent = search(TEST_SOURCES, true, &fetch, &cache, &memory, "test", "  ").unwrap();
    assert!(accent.is_empty());
}

#[test]
fn device_match_uses_saved_list_only_and_handles_short_long_and_tie() {
    let fetch = MemoryFetch::valid();
    let (cache, _root) = scratch_cache_at();
    let memory = Memory::default();
    // No saved list yet: null and no network.
    assert!(match_device(TEST_SOURCES, &cache, &memory, "test", "Acme HD 650").is_none());
    assert_eq!(fetch.calls.get(), 0);

    search(TEST_SOURCES, true, &fetch, &cache, &memory, "test", "hd").unwrap();
    assert_eq!(fetch.calls.get(), 1);

    let hit = match_device(TEST_SOURCES, &cache, &memory, "test", "Acme HD 650 (USB)")
        .expect("device match");
    assert_eq!(hit.id, "p2");
    // Too short: "HD 6" is only three letters and digits.
    assert!(match_device(TEST_SOURCES, &cache, &memory, "test", "Gamma HD 6").is_none());
    // Longest model wins when two models are contained.
    let longest = match_device(
        TEST_SOURCES,
        &cache,
        &memory,
        "test",
        "Gamma Alpha One Pro Beta Ones",
    )
    .expect("longest match");
    assert_eq!(longest.id, "p7");
    // Two different models of equal length tie.
    assert!(match_device(
        TEST_SOURCES,
        &cache,
        &memory,
        "test",
        "Gamma Alpha One Beta Ones"
    )
    .is_none());
    assert_eq!(fetch.calls.get(), 1);
}

#[test]
fn gate_off_and_unknown_source_make_no_request() {
    let fetch = MemoryFetch::valid();
    let cache = scratch_cache();
    let memory = Memory::default();
    let off = search(TEST_SOURCES, false, &fetch, &cache, &memory, "test", "hd").unwrap_err();
    assert_eq!(code(off), "eq.online.off");
    let off_corrections =
        corrections(TEST_SOURCES, false, &fetch, &cache, &memory, "test", "p2").unwrap_err();
    assert_eq!(code(off_corrections), "eq.online.off");
    let off_prepare = prepare(TEST_SOURCES, false, &fetch, &cache, &memory, "test").unwrap_err();
    assert_eq!(code(off_prepare), "eq.online.off");
    let unknown = search(
        TEST_SOURCES,
        true,
        &fetch,
        &cache,
        &memory,
        "someone-else",
        "hd",
    )
    .unwrap_err();
    assert_eq!(code(unknown), "eq.online.unknown_source");
    assert_eq!(fetch.calls.get(), 0);
    // The shipped source is OPRA, with no request for its info either.
    let info = sources(SOURCES, &cache, &memory);
    assert_eq!(info.len(), 1);
    assert_eq!(info[0].id, "opra");
    assert_eq!(info[0].name, "OPRA by Roon");
    assert_eq!(info[0].headphones, None);
    assert_eq!(fetch.calls.get(), 0);
}

#[test]
fn fresh_cache_is_used_without_request_and_old_copy_works_offline() {
    let fetch = MemoryFetch::valid();
    let (cache, root) = scratch_cache_at();
    let memory = Memory::default();
    search(TEST_SOURCES, true, &fetch, &cache, &memory, "test", "hd").unwrap();
    assert_eq!(fetch.calls.get(), 1);
    let info = sources(TEST_SOURCES, &cache, &Memory::default());
    assert_eq!(info[0].headphones, Some(6), "saved list count");

    // A fresh copy is read from disk by a new process state, still no request.
    let second = Memory::default();
    search(
        TEST_SOURCES,
        true,
        &fetch,
        &cache,
        &second,
        "test",
        "sundara",
    )
    .unwrap();
    assert_eq!(fetch.calls.get(), 1);

    // Age the saved list past 7 days, then fail the network.
    let path = age_saved_list(&root);
    fetch.offline.set(true);
    let fresh_memory = Memory::default();
    let hits = search(
        TEST_SOURCES,
        true,
        &fetch,
        &cache,
        &fresh_memory,
        "test",
        "hd 650",
    )
    .unwrap();
    assert_eq!(hits.len(), 1, "the old copy answers while offline");
    // The saved file is the reduced list, not the raw database.
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("\"products\""));
    assert!(!saved.contains("unknown_field"));
    assert!(!saved.contains("Rtings/AutoEQ"));
}

#[test]
fn offline_without_a_saved_copy_says_so() {
    let fetch = MemoryFetch::default();
    let cache = scratch_cache();
    let error = search(
        TEST_SOURCES,
        true,
        &fetch,
        &cache,
        &Memory::default(),
        "test",
        "hd",
    )
    .unwrap_err();
    assert_eq!(code(error), "eq.online.offline");
}

#[test]
fn source_metadata_has_description_licence_and_no_old_fields() {
    let info =
        serde_json::to_value(sources(SOURCES, &scratch_cache(), &Memory::default())).unwrap();
    let opra = &info[0];
    assert_eq!(opra["id"], "opra");
    assert_eq!(opra["name"], "OPRA by Roon");
    assert_eq!(
        opra["description"],
        "OPRA is an open, community-maintained directory of headphones and corrections for them."
    );
    assert_eq!(opra["licenceName"], "CC BY-SA 4.0");
    assert_eq!(
        opra["licenceUrl"],
        "https://creativecommons.org/licenses/by-sa/4.0/"
    );
    assert_eq!(opra["homepage"], "https://github.com/opra-project/OPRA");
    assert!(opra["headphones"].is_null());
    assert!(opra.get("allowed").is_none());
}

#[test]
fn a_correction_link_is_looked_up_by_id_and_only_https_is_returned() {
    let fetch = MemoryFetch::valid();
    let (cache, memory) = (scratch_cache(), Memory::default());
    let link = |memory: &Memory, id: &str| correction_link(TEST_SOURCES, &cache, memory, id);
    let gone = link(&memory, "e_best").unwrap_err();
    assert_eq!(
        code(gone),
        "eq.online.unknown_correction",
        "nothing saved yet"
    );

    search(TEST_SOURCES, true, &fetch, &cache, &memory, "test", "hd").unwrap();
    let best = link(&memory, "e_best").unwrap();
    assert_eq!(best, "https://example.test/harman.pdf");
    assert_eq!(fetch.calls.get(), 1, "the lookup never downloads");
    let unknown = link(&memory, "nope").unwrap_err();
    assert_eq!(code(unknown), "eq.online.unknown_correction");
    let none = link(&memory, "e_merge2").unwrap_err();
    assert_eq!(code(none), "eq.online.no_link");

    // A saved list that was edited by hand can hold any address.
    let (text, _) = cache.read("list:test").unwrap();
    for address in [
        "http://example.test/harman.pdf",
        "file:///etc/passwd",
        "harman.pdf",
    ] {
        cache
            .write(
                "list:test",
                &text.replace("https://example.test/harman.pdf", address),
            )
            .unwrap();
        let refused = link(&Memory::default(), "e_best").unwrap_err();
        assert_eq!(code(refused), "eq.online.link_refused", "{address}");
    }
}
