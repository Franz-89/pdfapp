//! What the program is told when it starts.

use std::ffi::OsString;
use std::path::PathBuf;

use pdfapp_core::{APP_NAME, Lang};
use pdfapp_desk::EngineService;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Window {
    #[default]
    Home,
    /// Every element in every state, to look at them. Only in debug builds.
    #[cfg(debug_assertions)]
    Gallery,
    /// A grid with thousands of things. Only in debug builds.
    #[cfg(debug_assertions)]
    GalleryGrid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub lang: Lang,
    pub window: Window,
    /// To put on the desk: from "Open with", or written after the name of the program.
    pub files: Vec<PathBuf>,
}

impl Launch {
    /// `--lang it` chooses the language, as in the command line. The first argument is the
    /// program.
    pub fn new(args: impl IntoIterator<Item = OsString>) -> Launch {
        let mut lang = None;
        #[cfg_attr(not(debug_assertions), expect(unused_mut))]
        let mut window = Window::default();
        let mut files = Vec::new();
        let mut args = args.into_iter().skip(1);
        while let Some(arg) = args.next() {
            // A name may not be a text: then it is not an option.
            let option = arg.to_str().filter(|arg| arg.starts_with("--"));
            let Some(option) = option else {
                files.push(arg.into());
                continue;
            };
            let value = match option.strip_prefix("--lang") {
                Some("") => args.next().and_then(|value| value.into_string().ok()),
                Some(rest) => rest.strip_prefix('=').map(str::to_owned),
                None if option == "--" => {
                    files.extend(args.by_ref().map(PathBuf::from));
                    break;
                }
                None => {
                    #[cfg(debug_assertions)]
                    match option {
                        "--gallery" => window = Window::Gallery,
                        "--gallery-grid" => window = Window::GalleryGrid,
                        _ => {}
                    }
                    continue;
                }
            };
            if lang.is_none() {
                lang = value.as_deref().and_then(Lang::from_locale);
            }
        }
        files.retain(|file| !file.as_os_str().is_empty());
        Launch {
            lang: lang.unwrap_or_else(Lang::system),
            window,
            files,
        }
    }
}

/// The engine, with the worker beside this program, or that of `PDFAPP_WORKER` while
/// developing.
pub fn service(lang: Lang) -> EngineService {
    service_with(std::env::var_os("PDFAPP_WORKER"), lang)
}

fn service_with(worker: Option<OsString>, lang: Lang) -> EngineService {
    match worker.filter(|path| !path.is_empty()) {
        Some(path) => EngineService::with_worker(path.into(), lang),
        None => EngineService::new(lang),
    }
}

/// Where the habits of this person are kept.
pub fn settings_file() -> PathBuf {
    settings_in(std::env::var_os("APPDATA"))
}

fn settings_in(folder: Option<OsString>) -> PathBuf {
    let folder = folder
        .filter(|folder| !folder.is_empty())
        .map_or_else(std::env::temp_dir, PathBuf::from);
    folder.join(APP_NAME).join("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(line: &str) -> Launch {
        Launch::new(line.split(' ').map(OsString::from))
    }

    #[test]
    fn the_language_can_be_chosen() {
        assert_eq!(launch("pdfapp-desktop --lang it").lang, Lang::It);
        assert_eq!(launch("pdfapp-desktop a.pdf --lang=en").lang, Lang::En);
        assert_eq!(launch("pdfapp-desktop --lang").lang, Lang::system());
        assert_eq!(launch("pdfapp-desktop -- --lang=it").lang, Lang::system());
    }

    #[test]
    fn the_first_window_is_home() {
        assert_eq!(launch("pdfapp-desktop a.pdf").window, Window::Home);
        #[cfg(debug_assertions)]
        assert_eq!(launch("pdfapp-desktop --gallery").window, Window::Gallery);
    }

    #[test]
    fn the_rest_are_files() {
        let files = |line| launch(line).files;
        assert_eq!(files("pdfapp-desktop"), Vec::<PathBuf>::new());
        let two = ["a.pdf", "b.pdf"].map(PathBuf::from);
        assert_eq!(files("pdfapp-desktop a.pdf --lang it b.pdf"), two);
        let odd = ["--lang".into(), PathBuf::from("a.pdf")];
        assert_eq!(files("pdfapp-desktop -- --lang a.pdf"), odd);
    }

    #[test]
    fn the_habits_are_in_the_folder_of_the_person() {
        let file = settings_in(Some("/person".into()));
        assert_eq!(
            file,
            PathBuf::from("/person")
                .join(APP_NAME)
                .join("settings.json")
        );
        assert!(settings_in(None).is_absolute());
    }
}
