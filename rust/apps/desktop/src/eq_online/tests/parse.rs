use super::super::index::{BandKind, HeadphoneKind};
use super::super::opra::parse_database;
use super::{eq_line, fixture_database, product, sample_bands, vendor};
use serde_json::json;

#[test]
fn parser_reads_vendor_product_and_eq_lines() {
    let index = parse_database(&fixture_database()).unwrap();
    let hd650 = index
        .products
        .iter()
        .find(|product| product.id == "p2")
        .unwrap();
    assert_eq!(hd650.vendor, "Acme");
    // The name with more corrections wins after folding "HD 650" and "HD650".
    assert_eq!(hd650.model, "HD650");
    assert_eq!(hd650.kind, HeadphoneKind::OverEar);
    assert_eq!(hd650.corrections.len(), 5);
    let best = hd650
        .corrections
        .iter()
        .find(|item| item.id == "e_best")
        .unwrap();
    assert_eq!(best.author, "oratory1990");
    assert_eq!(best.details, "Harman Target");
    assert_eq!(
        best.link.as_deref(),
        Some("https://example.test/harman.pdf")
    );
    assert_eq!(best.preamp_db, -5.5);
    assert_eq!(best.bands[0].kind, BandKind::LowShelf);
    assert_eq!(best.bands[1].kind, BandKind::PeakDip);
    assert_eq!(best.bands[2].kind, BandKind::HighShelf);
    assert_eq!(index.products.len(), 6);
}

#[test]
fn a_broken_line_fails_the_whole_database() {
    let broken = format!("{}\n{{\"type\":\"vendor\"", fixture_database());
    let error = parse_database(&broken).unwrap_err();
    assert!(error.contains("line"), "{error}");
    let empty_line = format!("{}\n\n{}", fixture_database(), vendor("v9", "Nine"));
    assert!(parse_database(&empty_line).is_err());
}

#[test]
fn unlisted_author_and_unplayable_corrections_are_left_out() {
    let index = parse_database(&fixture_database()).unwrap();
    let ids: Vec<&str> = index
        .products
        .iter()
        .flat_map(|product| product.corrections.iter().map(|item| item.id.as_str()))
        .collect();
    for missing in [
        "e_unlisted",
        "e_lowpass",
        "e_too_many",
        "e_gain",
        "e_preamp",
    ] {
        assert!(!ids.contains(&missing), "{missing} must be omitted");
    }
    // A correction with one low-pass band is omitted whole, never part of it.
    let sundara = index
        .products
        .iter()
        .find(|product| product.id == "p3")
        .unwrap();
    assert_eq!(sundara.corrections.len(), 1);
    assert_eq!(sundara.corrections[0].id, "e_sundara");
}

#[test]
fn equal_names_in_one_vendor_merge_and_keep_the_name_with_more_corrections() {
    let index = parse_database(&fixture_database()).unwrap();
    let acme: Vec<_> = index
        .products
        .iter()
        .filter(|product| product.vendor == "Acme")
        .collect();
    assert_eq!(acme.len(), 1);
    assert_eq!(acme[0].model, "HD650");
    assert_eq!(acme[0].corrections.len(), 5);
    let ids: Vec<&str> = acme[0]
        .corrections
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    assert!(ids.contains(&"e_best") && ids.contains(&"e_merge1"));
}

#[test]
fn exact_playback_rule_keeps_supported_bands_and_links_only_https() {
    let json = fixture_database();
    let index = parse_database(&json).unwrap();
    let hd650 = index
        .products
        .iter()
        .find(|product| product.id == "p2")
        .unwrap();
    let link = |id: &str| {
        hd650
            .corrections
            .iter()
            .find(|item| item.id == id)
            .unwrap()
            .link
            .clone()
    };
    assert_eq!(
        link("e_best").as_deref(),
        Some("https://example.test/harman.pdf")
    );
    assert_eq!(link("e_merge1"), None, "http link becomes null");
    assert_eq!(link("e_merge2"), None, "missing link is null");
    assert_eq!(link("e_auto_oratory"), None, "non-https link becomes null");
}

#[test]
fn an_unknown_entry_type_is_ignored_and_a_band_without_gain_is_not_played() {
    let other_type = json!({"type": "eq", "id": "e_new", "data": {
        "author": "a", "details": "d", "type": "graphic_eq",
        "parameters": {"points": []}, "product_id": "p3"
    }});
    let no_gain = eq_line(
        "e_no_gain",
        "a",
        "d",
        None,
        -4.0,
        json!([{"type": "peak_dip", "frequency": 100, "q": 1}]),
        "p3",
    );
    let text = format!("{}\n{other_type}\n{no_gain}", fixture_database());
    assert_eq!(
        parse_database(&text).unwrap(),
        parse_database(&fixture_database()).unwrap()
    );
}

#[test]
fn a_correction_listed_under_both_spellings_appears_once_with_its_link() {
    let entry = |id: &str, link: Option<&str>, preamp_db: f32, product_id: &str| {
        eq_line(
            id,
            "Jane Doe",
            "Mine",
            link,
            preamp_db,
            sample_bands(),
            product_id,
        )
    };
    let text = [
        vendor("v1", "Acme"),
        product("a", "v1", "HD 650", "over_the_ear"),
        product("b", "v1", "HD650", "over_the_ear"),
        entry("plain", None, -4.0, "a"),
        entry("linked", Some("https://example.test/mine.pdf"), -4.0, "b"),
        entry("quieter", None, -5.0, "b"),
    ]
    .join("\n");
    let index = parse_database(&text).unwrap();
    let ids: Vec<&str> = index.products[0]
        .corrections
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(ids, ["linked", "quieter"]);
}
