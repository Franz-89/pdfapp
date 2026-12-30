//! The command line, built from the catalogue: a new tool or option appears by itself.

use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use clap::builder::ValueRange;
use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use pdfapp_core::texts;
use pdfapp_core::{
    APP_NAME, ErrorCode, Lang, OptionKind, OptionSpec, Options, PdfError, ToolId, ToolSpec,
    all_tools,
};
use pdfapp_page::{EditFile, EditList};

/// What was asked, before reading any password.
pub struct Request {
    pub tool: ToolId,
    pub files: Vec<PathBuf>,
    pub options: Options,
    pub output: Option<PathBuf>,
    pub json: bool,
    /// The password of the files is on the standard input.
    pub password_stdin: bool,
    /// Options that are passwords, and where to read them, in the order of the catalogue.
    pub secrets: Vec<(&'static str, Source)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Terminal,
    Stdin,
}

/// The language has to be known before the texts of the command line are written.
pub fn language(args: &[OsString]) -> Lang {
    let mut args = args.iter().skip(1).filter_map(|arg| arg.to_str());
    while let Some(arg) = args.next() {
        let value = match arg.strip_prefix("--lang") {
            Some("") => args.next(),
            Some(rest) => rest.strip_prefix('='),
            None if arg == "--" => break,
            None => continue,
        };
        if let Some(lang) = value.and_then(Lang::from_locale) {
            return lang;
        }
    }
    Lang::system()
}

pub fn command(lang: Lang) -> Command {
    let text = |key| texts::get(lang, key);
    let usage = text("cli.usage");
    let options = text("cli.options");
    let help = || {
        Arg::new("help")
            .short('h')
            .long("help")
            .action(ArgAction::Help)
            .help(text("cli.help"))
            .help_heading(options)
    };

    let mut command = Command::new(APP_NAME)
        .version(env!("CARGO_PKG_VERSION"))
        .about(text("cli.about"))
        .help_template(format!("{{about}}\n\n{usage} {{usage}}\n\n{{all-args}}"))
        .subcommand_help_heading(text("cli.commands"))
        .subcommand_value_name(text("cli.tool-name"))
        .subcommand_required(true)
        .arg_required_else_help(true)
        .disable_help_subcommand(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(help())
        .arg(
            Arg::new("version")
                .short('V')
                .long("version")
                .action(ArgAction::Version)
                .help(text("cli.version"))
                .help_heading(options),
        )
        .arg(
            Arg::new("lang")
                .long("lang")
                .value_name("en|it")
                .value_parser(["en", "it"])
                .hide_possible_values(true)
                .global(true)
                .help(text("cli.lang"))
                .help_heading(options),
        );
    for spec in all_tools() {
        // The images that it uses are named in the edits.
        let is_alone = spec
            .options
            .iter()
            .any(|option| option.kind == OptionKind::Edits);
        let (count, files): (ValueRange, _) = if is_alone {
            (1.into(), text("cli.file"))
        } else {
            ((1..).into(), text("cli.files"))
        };
        let mut tool = Command::new(spec.id.as_str())
            .about(texts::tool_description(lang, spec.id))
            .help_template(format!("{{about}}\n\n{usage} {{usage}}\n\n{{all-args}}"))
            .disable_help_flag(true)
            .arg(
                Arg::new("files")
                    .value_name("FILE")
                    .num_args(count)
                    .required(true)
                    .value_parser(value_parser!(PathBuf))
                    .help(files)
                    .help_heading(options),
            );
        for option in spec.options {
            tool = tool.args(option_args(lang, spec, option));
        }
        command = command.subcommand(
            tool.arg(
                Arg::new("output")
                    .short('o')
                    .long("output")
                    .value_name("DIR")
                    .value_parser(value_parser!(PathBuf))
                    .help(text("cli.output"))
                    .help_heading(options),
            )
            .arg(flag("password-stdin", text("cli.password-stdin"), options))
            .arg(flag("json", text("cli.json"), options))
            .arg(help()),
        );
    }
    command
}

fn flag(name: &'static str, help: &'static str, heading: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .action(ArgAction::SetTrue)
        .help(help)
        .help_heading(heading)
}

fn stdin_flag(key: &str) -> String {
    format!("{key}-stdin")
}

fn option_args(lang: Lang, tool: &ToolSpec, option: &OptionSpec) -> Vec<Arg> {
    let heading = texts::get(lang, "cli.options");
    let mut help = texts::option_label(lang, tool.id, option.key).to_owned();
    // A hint written for a field of the apps may not fit an option.
    let own = texts::find(lang, &format!("cli.hint.{}.{}", tool.id, option.key));
    let mut add = |text: &str| {
        if !help.ends_with('.') {
            help.push('.');
        }
        help.push(' ');
        help.push_str(text);
    };
    if let Some(hint) = own.or_else(|| texts::option_hint(lang, tool.id, option.key)) {
        add(hint);
    }
    let mut default = |value: &str| add(&texts::format(lang, "cli.default", &[value]));

    let value = |name: String| {
        Arg::new(option.key)
            .long(option.key)
            .value_name(name)
            // Our own messages are translated: the value is checked later.
            .allow_hyphen_values(true)
            .help_heading(heading)
    };
    match option.kind {
        OptionKind::Choice {
            values,
            default: chosen,
        } => {
            default(chosen);
            vec![value(values.join("|")).help(help)]
        }
        OptionKind::Int {
            min,
            max,
            default: number,
        } => {
            default(&number.to_string());
            vec![value(format!("{min}-{max}")).help(help)]
        }
        OptionKind::Text => vec![value("TEXT".into()).help(help)],
        OptionKind::PageRange { default: range } => {
            if let Some(range) = range {
                default(range);
            }
            vec![value("PAGES".into()).help(help)]
        }
        OptionKind::PageList => vec![value("PAGES".into()).help(help)],
        OptionKind::Edits => vec![
            value("JSON".into())
                .value_parser(value_parser!(PathBuf))
                .required(option.required)
                .help(help),
        ],
        OptionKind::Bool { .. } => vec![
            Arg::new(option.key)
                .long(option.key)
                .action(ArgAction::SetTrue)
                .help(help)
                .help_heading(heading),
        ],
        OptionKind::Password => {
            add(texts::get(lang, "cli.ask-option"));
            let stdin = stdin_flag(option.key);
            vec![
                Arg::new(option.key)
                    .long(option.key)
                    .action(ArgAction::SetTrue)
                    .conflicts_with(stdin.clone())
                    .help(help)
                    .help_heading(heading),
                Arg::new(stdin.clone())
                    .long(stdin)
                    .action(ArgAction::SetTrue)
                    .help(texts::get(lang, "cli.option-stdin"))
                    .help_heading(heading),
            ]
        }
    }
}

/// What clap refused, in the language of the person: it writes only in English. `None` for the
/// help and the version, which it prints by itself.
pub fn complaint(lang: Lang, error: &clap::Error) -> Option<String> {
    let text = |key| texts::get(lang, key);
    let say = |key, values: &[&str]| texts::format(lang, key, values);
    let all = |kind| match error.get(kind) {
        Some(ContextValue::String(value)) => vec![value.clone()],
        Some(ContextValue::Strings(values)) => values.clone(),
        _ => Vec::new(),
    };
    let one = |kind| all(kind).into_iter().next().unwrap_or_default();
    // Clap names an option with its values: `--level <light|strong>`.
    let option = |kind| {
        one(kind)
            .split([' ', '='])
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    Some(match error.kind() {
        ErrorKind::DisplayHelp
        | ErrorKind::DisplayVersion
        | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => return None,
        ErrorKind::InvalidSubcommand => {
            let mut message = say("cli.unknown-tool", &[&one(ContextKind::InvalidSubcommand)]);
            // The closest one is the last.
            if let Some(close) = all(ContextKind::SuggestedSubcommand).pop() {
                message = format!("{message} {}", say("cli.did-you-mean", &[&close]));
            }
            message
        }
        ErrorKind::UnknownArgument => {
            let unknown = one(ContextKind::InvalidArg);
            let mut message = say("cli.unknown-option", &[&unknown]);
            // `-draft.pdf` is read as the option `-d`.
            if unknown.len() == 2 && unknown.starts_with('-') {
                message = format!("{message} {}", text("cli.dash-file"));
            }
            message
        }
        ErrorKind::MissingRequiredArgument => {
            let missing = option(ContextKind::InvalidArg);
            if missing.starts_with("--") {
                say("error.missing-option", &[&missing])
            } else {
                text("cli.no-files").to_owned()
            }
        }
        ErrorKind::MissingSubcommand => text("cli.bad-command").to_owned(),
        ErrorKind::InvalidValue if one(ContextKind::InvalidValue).is_empty() => {
            say("cli.no-value", &[&option(ContextKind::InvalidArg)])
        }
        ErrorKind::InvalidValue => say(
            "cli.bad-value",
            &[
                &option(ContextKind::InvalidArg),
                &one(ContextKind::InvalidValue),
                &all(ContextKind::ValidValue).join(", "),
            ],
        ),
        ErrorKind::ArgumentConflict => {
            let (first, other) = (
                option(ContextKind::InvalidArg),
                option(ContextKind::PriorArg),
            );
            if first == other {
                say("cli.twice", &[&first])
            } else {
                say("cli.together", &[&first, &other])
            }
        }
        _ => text("cli.bad-command").to_owned(),
    })
}

/// An argument that starts with a hyphen and is the name of a file: written by hand or by `*`,
/// it would be read as options, and `-hello.pdf` as a request for help.
pub fn file_as_option(args: &[OsString]) -> Option<&OsString> {
    args.iter()
        .skip(1)
        .take_while(|arg| *arg != "--")
        .find(|arg| {
            let bytes = arg.as_encoded_bytes();
            let known = matches!(arg.to_str(), Some("-h" | "-V" | "-o"));
            bytes.len() > 1 && bytes[0] == b'-' && !known && Path::new(arg).is_file()
        })
}

/// The last line of a mistake: how to ask for help, about the tool when one was named.
pub fn see_help(lang: Lang, args: &[OsString]) -> String {
    let tool = args
        .iter()
        .skip(1)
        .filter_map(|arg| arg.to_str()?.parse::<ToolId>().ok())
        .next();
    let command = match tool {
        Some(tool) => format!("{APP_NAME} {tool} --help"),
        None => format!("{APP_NAME} --help"),
    };
    texts::format(lang, "cli.see-help", &[&command])
}

/// A password asked for with an option, and nobody to type it.
pub fn no_terminal(lang: Lang, key: &str) -> String {
    texts::format(
        lang,
        "cli.no-terminal",
        &[&format!("--{}", stdin_flag(key))],
    )
}

/// A mistake in the command line, already in the language of the person.
pub struct Mistake(pub String);

pub fn request(lang: Lang, matches: &ArgMatches) -> Result<Request, Mistake> {
    let (name, matches) = matches.subcommand().expect("clap requires a tool");
    let tool: ToolId = name.parse().expect("clap accepts only our tools");
    let spec = tool.spec();
    let mut files: Vec<PathBuf> = matches
        .get_many::<PathBuf>("files")
        .expect("clap requires a file")
        .cloned()
        .collect();
    let mut secrets = Vec::new();
    let mut options = Options::new();
    for option in spec.options {
        match option.kind {
            OptionKind::Bool { .. } => {
                if matches.get_flag(option.key) {
                    options.set(option.key, true);
                }
            }
            OptionKind::Password => {
                if matches.get_flag(&stdin_flag(option.key)) {
                    secrets.push((option.key, Source::Stdin));
                } else if matches.get_flag(option.key) || option.required {
                    secrets.push((option.key, Source::Terminal));
                }
            }
            OptionKind::Edits => {
                if let Some(path) = matches.get_one::<PathBuf>(option.key) {
                    let (list, images) = read_edits(lang, path)?;
                    options.set(option.key, list);
                    files.extend(images);
                }
            }
            _ => {
                if let Some(text) = matches.get_one::<String>(option.key) {
                    let value = option
                        .kind
                        .parse(text)
                        .map_err(|error| Mistake(explain(lang, option, error)))?;
                    options.set(option.key, value);
                }
            }
        }
    }
    apply_conditions(lang, spec, &mut options)?;
    Ok(Request {
        tool,
        files,
        options,
        output: matches.get_one::<PathBuf>("output").cloned(),
        json: matches.get_flag("json"),
        password_stdin: matches.get_flag("password-stdin"),
        secrets,
    })
}

/// The edits in a file, and the images that it names: their paths start from its folder.
fn read_edits(lang: Lang, path: &Path) -> Result<(EditList, Vec<PathBuf>), Mistake> {
    /// Far more than a person can draw, and what fits in a request to the worker.
    const LARGEST: u64 = 64 << 20;
    let name = path.display().to_string();
    let refused = |why: &str| Mistake(texts::format(lang, "cli.bad-edits", &[&name, why]));
    let unread = |error: &std::io::Error| {
        let message = PdfError::reading(error).message(lang);
        Mistake(format!("{name}: {message}"))
    };
    let mut json = String::new();
    let file = File::open(path).map_err(|error| unread(&error))?;
    let read = file.take(LARGEST + 1).read_to_string(&mut json);
    match read {
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            return Err(refused("it is not written in UTF-8"));
        }
        Err(error) => return Err(unread(&error)),
        Ok(read) if read as u64 > LARGEST => {
            let message = texts::format(lang, "cli.edits-too-large", &[&name]);
            return Err(Mistake(message));
        }
        Ok(_) => {}
    }
    // Some editors on Windows put it at the start of every file.
    let json = json.strip_prefix('\u{feff}').unwrap_or(&json);
    let edits = EditFile::from_json(json).map_err(|error| refused(&error.to_string()))?;
    let folder = path.parent().unwrap_or(Path::new(""));
    let images = edits.images.iter().map(|image| folder.join(image));
    Ok((edits.edits, images.collect()))
}

/// `--every 3` is enough to mean `--mode every --every 3`, while `--mode ranges --every 3` is
/// a mistake: ignoring what someone wrote would surprise them.
fn apply_conditions(lang: Lang, spec: &ToolSpec, options: &mut Options) -> Result<(), Mistake> {
    for option in spec.options {
        let Some(when) = option.when else { continue };
        if options.get(option.key).is_none() || options.holds(when) {
            continue;
        }
        if options.get(when.key).is_some() {
            let needed = format!("--{} {}", when.key, when.value);
            let key = format!("--{}", option.key);
            return Err(Mistake(texts::format(
                lang,
                "cli.option-conflict",
                &[&key, &needed],
            )));
        }
        options.set(when.key, when.value);
    }
    Ok(())
}

fn explain(lang: Lang, option: &OptionSpec, error: PdfError) -> String {
    if error.code != ErrorCode::InvalidOption {
        return error.message(lang);
    }
    let message = error.arg(format!("--{}", option.key)).message(lang);
    match option.kind {
        OptionKind::Choice { values, .. } => format!("{message} ({})", values.join(", ")),
        OptionKind::Int { min, max, .. } => format!("{message} ({min}-{max})"),
        _ => message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfapp_core::OptionValue;

    fn parse(line: &str) -> Result<Request, String> {
        let args = ["pdfapp"].into_iter().chain(line.split_whitespace());
        let matches = command(Lang::En)
            .try_get_matches_from(args)
            .map_err(|error| error.to_string())?;
        request(Lang::En, &matches).map_err(|mistake| mistake.0)
    }

    fn mistake(line: &str) -> String {
        match parse(line) {
            Ok(_) => panic!("{line} was accepted"),
            Err(message) => message,
        }
    }

    #[test]
    fn the_command_is_valid_in_every_language() {
        for &lang in Lang::ALL {
            command(lang).debug_assert();
        }
    }

    #[test]
    fn every_option_of_the_catalogue_has_its_argument() {
        let command = command(Lang::En);
        for spec in all_tools() {
            let tool = command.find_subcommand(spec.id.as_str()).unwrap();
            for option in spec.options {
                assert!(
                    tool.get_arguments().any(|arg| arg.get_id() == option.key),
                    "{} {}",
                    spec.id,
                    option.key
                );
            }
        }
    }

    #[test]
    fn values_are_read_with_their_type() {
        let request = parse("rotate --angle 180 --pages 1-3,5 -o out a.pdf b.pdf").unwrap();
        assert_eq!(request.tool, ToolId::Rotate);
        assert_eq!(request.files, [PathBuf::from("a.pdf"), "b.pdf".into()]);
        assert_eq!(request.options.text("angle"), "180");
        assert_eq!(request.options.text("pages"), "1-3,5");
        assert_eq!(request.output, Some("out".into()));
        assert!(!request.json && !request.password_stdin && request.secrets.is_empty());

        let request = parse("extract --pages 1 --separate --json a.pdf").unwrap();
        assert!(request.options.flag("separate") && request.json);
    }

    #[test]
    fn mistakes_say_what_is_accepted() {
        let message = mistake("rotate --angle 45 a.pdf");
        assert!(message.contains("--angle") && message.contains("90, 180, 270"));
        assert!(mistake("rotate --pages 8-3 a.pdf").contains("3-8"));
        assert!(mistake("split --every 0 a.pdf").contains("--every"));
        assert!(mistake("rotate --pages -3 a.pdf").contains("“-3”"));
        assert!(mistake("rotate").contains("FILE"));
        assert!(mistake("explode a.pdf").contains("explode"));
    }

    #[test]
    fn a_dependent_option_chooses_its_mode() {
        let request = parse("split --every 3 a.pdf").unwrap();
        assert_eq!(request.options.text("mode"), "every");
        assert_eq!(request.options.get("every"), Some(&OptionValue::Int(3)));
        assert!(mistake("split --mode ranges --every 3 a.pdf").contains("--mode every"));
        assert!(mistake("split --ranges 1 --every 3 a.pdf").contains("--mode every"));
    }

    #[test]
    fn passwords_are_never_arguments() {
        let secrets = |line| parse(line).unwrap().secrets;
        assert_eq!(
            secrets("protect a.pdf"),
            [("new-password", Source::Terminal)]
        );
        assert_eq!(
            secrets("protect --new-password-stdin a.pdf"),
            [("new-password", Source::Stdin)]
        );
        assert_eq!(secrets("merge a.pdf b.pdf"), []);
        assert_eq!(
            secrets("merge a.pdf b.pdf --new-password"),
            [("new-password", Source::Terminal)]
        );
        assert!(parse("protect --new-password=secret a.pdf").is_err());
    }

    #[test]
    fn the_language_is_found_before_the_rest() {
        let lang = |line: &str| {
            let args: Vec<OsString> = line.split(' ').map(Into::into).collect();
            language(&args)
        };
        assert_eq!(lang("pdfapp --lang it rotate"), Lang::It);
        assert_eq!(lang("pdfapp rotate --lang=it a.pdf"), Lang::It);
        assert_eq!(lang("pdfapp rotate --lang en a.pdf"), Lang::En);
    }

    #[test]
    fn what_clap_refuses_is_said_in_the_language_of_the_person() {
        let complaint_of = |lang, line: &str| {
            let args = ["pdfapp"].into_iter().chain(line.split(' '));
            let error = command(lang).try_get_matches_from(args).unwrap_err();
            complaint(lang, &error).expect("a mistake")
        };
        let english = |line| complaint_of(Lang::En, line);
        assert_eq!(
            english("mrge a.pdf"),
            "There is no tool called “mrge”. Did you mean “merge”?"
        );
        assert!(english("rotate --bogus a.pdf").contains("“--bogus”"));
        assert!(english("rotate -draft.pdf").contains("write --"));
        assert_eq!(english("rotate"), "Name at least one file to work on.");
        assert_eq!(
            english("compress a.pdf --level"),
            "“--level” needs a value."
        );
        assert!(english("rotate --lang fr a.pdf").contains("en, it"));
        assert_eq!(
            english("rotate --json --json a.pdf"),
            "“--json” can be written only once."
        );
        assert!(english("protect --new-password --new-password-stdin a.pdf").contains("together"));
        assert!(complaint_of(Lang::It, "mrge a.pdf").starts_with("Non esiste"));

        for line in ["--help", "--version", "rotate --help", ""] {
            let args = ["pdfapp"].into_iter().chain(line.split_whitespace());
            let error = command(Lang::En).try_get_matches_from(args).unwrap_err();
            assert_eq!(complaint(Lang::En, &error), None, "{line}");
        }
        let args = ["pdfapp", "rotate", "-x"].map(OsString::from);
        assert!(see_help(Lang::En, &args).ends_with("pdfapp rotate --help"));
    }

    #[test]
    fn the_help_is_translated() {
        let mut command = command(Lang::It);
        let rotate = command.find_subcommand_mut("rotate").unwrap();
        let help = rotate.render_help().to_string();
        assert!(help.contains("--angle <90|180|270>"), "{help}");
        for english in ["Usage", "Options", "default:", "possible values", "Print"] {
            assert!(!help.contains(english), "{english} in {help}");
        }
    }
}
