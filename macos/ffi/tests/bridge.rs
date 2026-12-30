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

#[test]
fn numbers_are_written_as_the_language_does() {
    let pages = |language, count| count_in_words(language, "app.pages".to_owned(), count);
    assert_eq!(pages(Language::English, 1), "1 page");
    assert_eq!(pages(Language::English, 1200), "1,200 pages");
    assert_eq!(pages(Language::Italian, 1200), "1.200 pagine");
    assert_eq!(number_in_words(Language::Italian, 12_345), "12.345");
    let all = [0.0, 0.004, 0.29, 0.57, 0.999, 1.0].map(progress_in_words);
    assert_eq!(all, ["0%", "0%", "29%", "57%", "99%", "100%"]);
}
