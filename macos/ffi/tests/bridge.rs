//! What Swift relies on, besides the desk. The behaviour of the core has its own tests.

use pdfapp_ffi::*;

#[test]
fn every_tool_arrives_translated() {
    let english = all_tools(Language::English);
    let italian = all_tools(Language::Italian);
    assert_eq!(english.len(), pdfapp_core::tools().len());
    let rotate = italian.iter().find(|tool| tool.id == "rotate").unwrap();
    assert_eq!(rotate.name, "Ruota");
    assert!(english.iter().all(|tool| !tool.description.is_empty()));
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
