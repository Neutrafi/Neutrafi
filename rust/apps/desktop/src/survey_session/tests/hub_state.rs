use super::*;
use std::fs;

fn hub_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "nf-survey-hub-{label}-{}-{}",
        std::process::id(),
        unix_ms()
    ))
}

#[test]
fn hub_debug_names_the_folder_and_whether_a_survey_is_active() {
    let root = hub_root("debug");
    let hub = SurveyHub::new(&root);
    assert_eq!(hub.data_dir(), root.as_path());
    let text = format!("{hub:?}");
    assert!(text.contains("SurveyHub"), "{text}");
    assert!(text.contains("active: false"), "{text}");
    assert!(hub.snapshot().is_none());
    assert_eq!(hub.active_draft_id(), None);
}

#[test]
fn a_linked_survey_reports_its_draft_until_it_is_stopped() {
    let root = hub_root("linked");
    let hub = SurveyHub::new(&root);

    hub.start_linked(
        Some("Living room".to_string()),
        Some(3),
        SweepSettings::default(),
        Some("draft-7".to_string()),
        None,
    )
    .expect("start");
    assert_eq!(hub.active_draft_id().as_deref(), Some("draft-7"));
    assert!(hub.snapshot().is_some());

    let again = hub.start(None, None);
    assert!(matches!(again, Err(SurveyError::AlreadyActive)));
    assert_eq!(hub.active_draft_id().as_deref(), Some("draft-7"));

    let stopped = hub.stop().expect("stop");
    assert!(stopped.is_some());
    assert_eq!(hub.active_draft_id(), None);
    assert!(hub.snapshot().is_none());
    assert!(hub.stop().expect("idle stop").is_none());
    fs::remove_dir_all(&root).ok();
}
