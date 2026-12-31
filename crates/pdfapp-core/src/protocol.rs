//! What the app and its workers say to each other, over the standard input and output of the
//! worker.
//!
//! A frame is the length of the JSON header (`u32`), the length of the binary body (`u64`),
//! both little-endian, then the header and the body. The body carries the pixels of a rendered
//! page and is otherwise empty.
//!
//! The worker answers one request at a time: any number of [`Response::Progress`] and
//! [`Response::Opened`], then exactly one other response. When its standard input closes, it stops at once and removes the
//! temporary files of the request it was working on.
//!
//! The two programs always come from the same build, so the format is free to change.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::ops::Range;
use std::path::PathBuf;

use pdfapp_page::{Change, EditList, Letters, PieceId, Pieces, Warning};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::area::{Area, PageBoxes, PageLayers, PageText};
use crate::catalog::ToolId;
use crate::error::PdfError;
use crate::job::{DocInfo, InputFile, Secret};
use crate::naming::Suffix;
use crate::notice::Notice;
use crate::options::{OptionValue, Options};
use crate::pages::PageRef;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Request {
    Run(RunRequest),
    Inspect {
        #[serde(with = "wire::input")]
        input: InputFile,
    },
    Render {
        #[serde(with = "wire::input")]
        input: InputFile,
        /// 0-based.
        page: u32,
        /// Longest side of the image.
        max_px: u32,
        changes: PageChanges,
    },
    /// Answered with [`Response::Bitmap`].
    RenderArea {
        #[serde(with = "wire::input")]
        input: InputFile,
        area: Area,
        changes: PageChanges,
    },
    TextLines {
        #[serde(with = "wire::input")]
        input: InputFile,
        /// 0-based.
        page: u32,
    },
    /// What hides what is added to the pages, for the whole document.
    BoxesAbove {
        #[serde(with = "wire::input")]
        input: InputFile,
    },
    /// An image file by itself, with what is transparent in it. Answered with
    /// [`Response::Bitmap`].
    Picture {
        #[serde(with = "wire::input")]
        input: InputFile,
        max_px: u32,
    },
    /// Gives up the request being answered, which then ends in [`Response::Cancelled`] if it
    /// is not done yet. It has no answer of its own.
    Cancel,
    PageLayers {
        #[serde(with = "wire::input")]
        input: InputFile,
        /// 0-based.
        page: u32,
    },
    /// What a person can change of a page.
    Pieces {
        #[serde(with = "wire::input")]
        input: InputFile,
        /// 0-based.
        page: u32,
    },
    /// What can be written in a line of a page.
    Letters {
        #[serde(with = "wire::input")]
        input: InputFile,
        piece: PieceId,
    },
    /// One piece alone, on nothing. Answered with [`Response::Bitmap`].
    PictureOf {
        #[serde(with = "wire::input")]
        input: InputFile,
        piece: PieceId,
        /// Pixels per point.
        scale: f64,
        /// To keep, with up to [`MOST_COPIED`] pixels, and not only to show.
        is_copy: bool,
    },
    /// What will not come out as expected of the changes of a page.
    Foresee {
        #[serde(with = "wire::input")]
        input: InputFile,
        /// 0-based.
        page: u32,
        changes: Vec<Change>,
    },
}

/// The pixels of a picture that is copied out of a document: with more than these it is made smaller. It is 256
/// megabytes in the worker, and as much in the app.
pub const MOST_COPIED: u32 = 64_000_000;

/// What a person changed of one page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PageChanges {
    pub list: Vec<Change>,
    /// The files of the new images, each in the place that its [`pdfapp_page::ImageRef`] says.
    #[serde(with = "wire::inputs")]
    pub images: Vec<InputFile>,
}

/// Everything a tool may read is in `inputs`; everything it may write is in `temp_dir`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunRequest {
    pub tool: ToolId,
    #[serde(with = "wire::inputs")]
    pub inputs: Vec<InputFile>,
    /// Already validated.
    #[serde(with = "wire::options")]
    pub options: Options,
    /// Only these pages, 0-based, when the file is divided among several workers.
    pub pages: Option<Range<u32>>,
    /// An existing folder on the disk of the destination.
    #[serde(with = "wire::path")]
    pub temp_dir: PathBuf,
    /// How the names of the temporary files must start: other workers may share the folder.
    pub temp_prefix: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Response {
    /// Sent once, before any request is read: the worker has started. One that ends without it
    /// could not run at all, whatever it was asked to open.
    Ready,
    /// The document is open, and the page asked for begins. Only for the requests about one page.
    Opened,
    Progress {
        done: u32,
        total: u32,
    },
    Done {
        files: Vec<ProducedFile>,
        notices: Vec<Notice>,
    },
    Info(DocInfo),
    Text(PageText),
    Cancelled,
    Layers(PageLayers),
    Boxes(Vec<PageBoxes>),
    Pieces(Pieces),
    Letters(Letters),
    Warnings(Vec<Warning>),
    /// The body has `width * height * 4` bytes.
    Bitmap {
        width: u32,
        height: u32,
    },
    Failed(PdfError),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProducedFile {
    /// The name inside the temporary folder. Not a path: a worker taken over by a hostile
    /// document must not be able to make the app move other files.
    pub temp_name: String,
    pub suffix: Suffix,
    pub ext: String,
}

const MAX_HEADER: u32 = 256 << 20;
const MAX_BODY: u64 = 4 << 30;

/// Writes one frame and flushes.
pub fn write_frame(out: &mut impl Write, header: &impl Serialize, body: &[u8]) -> io::Result<()> {
    let header = serde_json::to_vec(header)?;
    let mut frame = Vec::with_capacity(12 + header.len());
    frame.extend((header.len() as u32).to_le_bytes());
    frame.extend((body.len() as u64).to_le_bytes());
    frame.extend(header);
    out.write_all(&frame)?;
    out.write_all(body)?;
    out.flush()
}

/// Reads one frame, or `None` when the other side has closed.
pub fn read_frame<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<Option<(T, Vec<u8>)>> {
    let mut lengths = [0; 12];
    match input.read(&mut lengths)? {
        0 => return Ok(None),
        n => input.read_exact(&mut lengths[n..])?,
    }
    let header_len = u32::from_le_bytes(lengths[..4].try_into().expect("4 bytes"));
    let body_len = u64::from_le_bytes(lengths[4..].try_into().expect("8 bytes"));
    if header_len > MAX_HEADER || body_len > MAX_BODY {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the frame is too large",
        ));
    }
    let header = read_exactly(input, header_len.into())?;
    let body = read_exactly(input, body_len)?;
    Ok(Some((serde_json::from_slice(&header)?, body)))
}

/// Allocates as the bytes arrive, not as announced.
fn read_exactly(input: &mut impl Read, len: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(len.min(1 << 20) as usize);
    if input.take(len).read_to_end(&mut bytes)? as u64 == len {
        Ok(bytes)
    } else {
        Err(io::ErrorKind::UnexpectedEof.into())
    }
}

/// How types that hold passwords or paths travel. They have no `Serialize` of their own, so
/// that a password cannot end up anywhere else by accident.
pub(crate) mod wire {
    use super::*;

    #[derive(Serialize, Deserialize)]
    struct Input {
        #[serde(with = "path")]
        path: PathBuf,
        password: Option<String>,
    }

    impl From<&InputFile> for Input {
        fn from(file: &InputFile) -> Self {
            Self {
                path: file.path.clone(),
                password: file.password.as_ref().map(|p| p.reveal().to_owned()),
            }
        }
    }

    impl From<Input> for InputFile {
        fn from(file: Input) -> Self {
            Self {
                path: file.path,
                password: file.password.map(Secret::new),
            }
        }
    }

    pub mod input {
        use super::*;
        use serde::{Deserializer, Serializer};

        pub fn serialize<S: Serializer>(file: &InputFile, out: S) -> Result<S::Ok, S::Error> {
            Input::from(file).serialize(out)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<InputFile, D::Error> {
            Input::deserialize(input).map(Into::into)
        }
    }

    pub mod inputs {
        use super::*;
        use serde::{Deserializer, Serializer};

        pub fn serialize<S: Serializer>(files: &[InputFile], out: S) -> Result<S::Ok, S::Error> {
            out.collect_seq(files.iter().map(Input::from))
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(
            input: D,
        ) -> Result<Vec<InputFile>, D::Error> {
            let files = Vec::<Input>::deserialize(input)?;
            Ok(files.into_iter().map(Into::into).collect())
        }
    }

    pub mod options {
        use super::*;
        use serde::{Deserializer, Serializer};

        #[derive(Serialize, Deserialize)]
        enum Value {
            Text(String),
            Int(i64),
            Bool(bool),
            Password(String),
            Pages(Vec<PageRef>),
            Edits(EditList),
        }

        pub fn serialize<S: Serializer>(options: &Options, out: S) -> Result<S::Ok, S::Error> {
            out.collect_map(options.iter().map(|(key, value)| {
                let value = match value {
                    OptionValue::Text(text) => Value::Text(text.clone()),
                    OptionValue::Int(number) => Value::Int(*number),
                    OptionValue::Bool(flag) => Value::Bool(*flag),
                    OptionValue::Password(secret) => Value::Password(secret.reveal().to_owned()),
                    OptionValue::Pages(pages) => Value::Pages(pages.clone()),
                    OptionValue::Edits(list) => Value::Edits(list.clone()),
                };
                (key, value)
            }))
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<Options, D::Error> {
            let mut options = Options::new();
            for (key, value) in BTreeMap::<String, Value>::deserialize(input)? {
                let value = match value {
                    Value::Text(text) => OptionValue::Text(text),
                    Value::Int(number) => OptionValue::Int(number),
                    Value::Bool(flag) => OptionValue::Bool(flag),
                    Value::Password(text) => OptionValue::Password(Secret::new(text)),
                    Value::Pages(pages) => OptionValue::Pages(pages),
                    Value::Edits(list) => OptionValue::Edits(list),
                };
                options.set(key, value);
            }
            Ok(options)
        }
    }

    /// A path as text, or as its raw units when it is not valid Unicode: old Linux disks have
    /// such names, and those files must work too.
    pub mod path {
        use super::*;
        use serde::{Deserializer, Serializer};
        use std::ffi::OsString;
        use std::path::Path;

        #[derive(Serialize, Deserialize)]
        #[serde(untagged)]
        enum Name {
            Text(String),
            Units(Vec<u16>),
        }

        pub fn serialize<S: Serializer>(path: &Path, out: S) -> Result<S::Ok, S::Error> {
            match path.to_str() {
                Some(text) => out.serialize_str(text),
                None => out.collect_seq(units(path)),
            }
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<PathBuf, D::Error> {
            Ok(match Name::deserialize(input)? {
                Name::Text(text) => text.into(),
                Name::Units(units) => from_units(units).into(),
            })
        }

        #[cfg(unix)]
        fn units(path: &Path) -> Vec<u16> {
            use std::os::unix::ffi::OsStrExt;
            path.as_os_str()
                .as_bytes()
                .iter()
                .map(|&b| b.into())
                .collect()
        }

        #[cfg(unix)]
        fn from_units(units: Vec<u16>) -> OsString {
            use std::os::unix::ffi::OsStringExt;
            OsString::from_vec(units.into_iter().map(|unit| unit as u8).collect())
        }

        #[cfg(windows)]
        fn units(path: &Path) -> Vec<u16> {
            use std::os::windows::ffi::OsStrExt;
            path.as_os_str().encode_wide().collect()
        }

        #[cfg(windows)]
        fn from_units(units: Vec<u16>) -> OsString {
            use std::os::windows::ffi::OsStringExt;
            OsString::from_wide(&units)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    fn round_trip(request: &Request) -> Request {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, request, b"").unwrap();
        read_frame(&mut bytes.as_slice()).unwrap().unwrap().0
    }

    fn run(input: InputFile, options: Options) -> Request {
        Request::Run(RunRequest {
            tool: ToolId::Protect,
            inputs: vec![input],
            options,
            pages: Some(2..5),
            temp_dir: "/tmp/x".into(),
            temp_prefix: "0-".into(),
        })
    }

    #[test]
    fn a_request_arrives_whole() {
        let page = PageRef {
            source: 1,
            page: 2,
            rotate: 90,
        };
        let options = Options::new()
            .with("text", "è")
            .with("int", -3i64)
            .with("flag", true)
            .with("password", Secret::new("new"))
            .with("pages", vec![page]);
        let input = InputFile::new("a b.pdf").with_password("old");
        let sent = run(input.clone(), options.clone());
        let Request::Run(got) = round_trip(&sent) else {
            panic!("another request")
        };
        assert_eq!(got.inputs, [input]);
        assert_eq!(got.options, options);
        assert_eq!(got.pages, Some(2..5));
        assert_eq!(got.tool, ToolId::Protect);
        assert!(!format!("{sent:?}").contains("old"));
        // The password of a new image too.
        let images = vec![InputFile::new("c.png").with_password("old")];
        let changes = PageChanges {
            list: Vec::new(),
            images,
        };
        let sent = Request::Render {
            input: InputFile::new("a.pdf"),
            page: 0,
            max_px: 9,
            changes: changes.clone(),
        };
        let Request::Render { changes: got, .. } = round_trip(&sent) else {
            panic!("another request")
        };
        assert_eq!(got, changes);
        assert!(!format!("{sent:?}").contains("old"));
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_unicode_arrives_whole() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let path = PathBuf::from(OsStr::from_bytes(b"caff\xe8.pdf"));
        let input = InputFile::new(path.clone());
        let Request::Inspect { input } = round_trip(&Request::Inspect { input }) else {
            panic!("another request")
        };
        assert_eq!(input.path, path);
    }

    #[test]
    fn frames_follow_each_other_with_their_bodies() {
        let mut bytes = Vec::new();
        let bitmap = Response::Bitmap {
            width: 1,
            height: 1,
        };
        let failed = Response::Failed(PdfError::new(ErrorCode::NotAPdf, "no header").arg(1));
        write_frame(&mut bytes, &bitmap, &[1, 2, 3, 4]).unwrap();
        write_frame(&mut bytes, &failed, &[]).unwrap();
        let mut input = bytes.as_slice();
        assert_eq!(
            read_frame(&mut input).unwrap(),
            Some((bitmap, vec![1, 2, 3, 4]))
        );
        assert_eq!(read_frame(&mut input).unwrap(), Some((failed, vec![])));
        assert_eq!(read_frame::<Response>(&mut input).unwrap(), None);
    }

    #[test]
    fn a_broken_frame_is_an_error() {
        let mut bytes = Vec::new();
        write_frame(
            &mut bytes,
            &Response::Progress { done: 1, total: 2 },
            b"body",
        )
        .unwrap();
        for len in 1..bytes.len() {
            assert!(
                read_frame::<Response>(&mut &bytes[..len]).is_err(),
                "{len} bytes"
            );
        }
        assert!(read_frame::<Response>(&mut [0xff; 64].as_slice()).is_err());
    }
}
