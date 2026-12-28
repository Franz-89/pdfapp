//! What the program is told when it starts.

use std::ffi::OsString;

use pdfapp_core::{EngineConfig, Lang, PdfError};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Window {
    #[default]
    Home,
    /// Every element in every state, to look at them. Only in debug builds.
    #[cfg(debug_assertions)]
    Gallery,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub lang: Lang,
    pub window: Window,
}

impl Launch {
    /// `--lang it` chooses the language, as in the command line. The first argument is the
    /// program.
    pub fn new(args: impl IntoIterator<Item = OsString>) -> Launch {
        let mut lang = None;
        #[cfg_attr(not(debug_assertions), expect(unused_mut))]
        let mut window = Window::default();
        let mut args = args.into_iter().skip(1);
        while let Some(arg) = args.next() {
            let Some(arg) = arg.to_str() else {
                continue;
            };
            let value = match arg.strip_prefix("--lang") {
                Some("") => args.next().and_then(|value| value.into_string().ok()),
                Some(rest) => rest.strip_prefix('=').map(str::to_owned),
                None if arg == "--" => break,
                None => {
                    #[cfg(debug_assertions)]
                    if arg == "--gallery" {
                        window = Window::Gallery;
                    }
                    continue;
                }
            };
            if lang.is_none() {
                lang = value.as_deref().and_then(Lang::from_locale);
            }
        }
        Launch {
            lang: lang.unwrap_or_else(Lang::system),
            window,
        }
    }
}

/// How to run the workers: the one beside this program, or that of `PDFAPP_WORKER` while
/// developing.
pub fn engine_config() -> Result<EngineConfig, PdfError> {
    config_with(std::env::var_os("PDFAPP_WORKER"))
}

fn config_with(worker: Option<OsString>) -> Result<EngineConfig, PdfError> {
    match worker.filter(|path| !path.is_empty()) {
        Some(path) => Ok(EngineConfig::new(path)),
        None => EngineConfig::beside_this_program(),
    }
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
    fn the_worker_is_beside_the_program_unless_told() {
        let told = config_with(Some("/elsewhere/worker".into())).unwrap();
        assert_eq!(told.worker, std::path::Path::new("/elsewhere/worker"));

        let beside = config_with(Some("".into())).unwrap().worker;
        let here = std::env::current_exe().unwrap().canonicalize().unwrap();
        assert_eq!(beside.parent(), here.parent());
        assert_eq!(beside.file_stem().unwrap(), "pdfapp-worker");
    }
}
