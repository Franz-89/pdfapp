//! What Swift relies on. The behaviour of the core has its own tests.

use pdfapp_ffi::*;

fn named(key: &str, value: OptionValue) -> NamedValue {
    NamedValue {
        key: key.to_owned(),
        value,
    }
}

#[test]
fn the_catalogue_arrives_whole_and_translated() {
    let english = tools(Language::English);
    let italian = tools(Language::Italian);
    assert_eq!(english.len(), pdfapp_core::tools().len());
    let rotate = italian.iter().find(|tool| tool.id == "rotate").unwrap();
    assert_eq!(rotate.name, "Ruota");
    assert!(!rotate.together && rotate.accepts_pdf && !rotate.accepts_images);
    let OptionKind::Choice { choices, initial } = &rotate.options[0].kind else {
        panic!("the angle is a choice");
    };
    assert_eq!((choices.len(), initial.as_str()), (3, "90"));

    let split = english.iter().find(|tool| tool.id == "split").unwrap();
    let ranges = split.options.iter().find(|o| o.key == "ranges").unwrap();
    assert!(ranges.required && ranges.hint.is_some());
    assert_eq!(ranges.when.as_ref().unwrap().value, "ranges");
}

#[test]
fn texts_have_values_and_a_missing_one_is_told_apart() {
    let find = |key: &str, values: &[&str]| {
        let values = values.iter().map(|value| (*value).to_owned()).collect();
        find_text(Language::English, key.to_owned(), values)
    };
    assert!(find("error.too-few-files", &["2"]).unwrap().contains('2'));
    assert_eq!(find("no.such.text", &[]), None);
    assert_eq!(language_named("it-IT".to_owned()), Language::Italian);
    assert_eq!(language_named("fr".to_owned()), Language::English);
}

#[test]
fn pages_are_checked_with_and_without_a_document() {
    let read = |text: &str, count| read_page_ranges(Language::English, text.to_owned(), count);
    assert_eq!(read("1-2, 4-", Some(5)).unwrap(), [0, 1, 3, 4]);
    assert!(read("1-2, 40", None).unwrap().is_empty());
    let CoreError::Failed { failure } = read("8-3", None).unwrap_err();
    assert_eq!(failure.code, "page-range-reversed");
    assert!(failure.message.contains("3-8"), "{}", failure.message);
    let groups = read_page_groups(Language::English, "4-, 1-2".to_owned(), 5).unwrap();
    assert_eq!(
        groups,
        [
            PageSpan { first: 3, last: 4 },
            PageSpan { first: 0, last: 1 }
        ]
    );
    assert_eq!(
        read_page_list(Language::English, "2:1r90".to_owned()).unwrap(),
        [PageRef {
            source: 1,
            page: 0,
            rotate: 90
        }]
    );
}

#[test]
fn a_missing_worker_is_an_error_with_a_message() {
    let Err(CoreError::Failed { failure }) = Engine::new("/no/worker".into(), Language::Italian)
    else {
        panic!("there is no worker there");
    };
    assert_eq!(failure.code, "worker-unavailable");
    assert_eq!(failure.kind, FailureKind::Other);
    assert!(!failure.message.is_empty());
}

#[test]
fn settings_survive_and_leave_out_passwords() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("settings.json").display().to_string();
    let store = SettingsStore::new(file.clone());
    store.set_destination(Some("/tmp/results".to_owned()));
    let angle = named(
        "angle",
        OptionValue::Text {
            text: "270".to_owned(),
        },
    );
    store.remember("rotate".to_owned(), vec![angle.clone()]);
    let password = OptionValue::Password {
        password: "hunter2".to_owned(),
    };
    store.remember("protect".to_owned(), vec![named("new-password", password)]);
    assert!(store.save());

    assert!(!std::fs::read_to_string(&file).unwrap().contains("hunter2"));
    let again = SettingsStore::new(file);
    assert_eq!(again.destination().as_deref(), Some("/tmp/results"));
    assert!(again.options("rotate".to_owned()) == [angle]);
    assert!(again.options("protect".to_owned()).is_empty());
}
