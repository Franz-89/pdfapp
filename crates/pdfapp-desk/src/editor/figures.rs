//! What the engine gives to draw a piece of the page alone, and what has been asked for it.
//!
//! There is one rule for asking. A [`Wish`] is asked once, and what comes of it is remembered, whatever it
//! is: also that there is nothing. Only what nobody needs any more is given up. So nothing is asked for
//! ever, however many pieces are taken and in whatever order the answers come. A worker that dies has not
//! answered, and it may be the fault of something else: then it is asked again when the person takes the
//! piece again, and only then.

use std::collections::HashMap;
use std::sync::Arc;

use pdfapp_core::Query;
use pdfapp_page::{ImageRef, Letters, PieceId, Rect};

use super::tiles::Picture;
use super::work::Lost;

/// What can be asked about a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Wish {
    /// How a line is written.
    Letters,
    /// The piece alone.
    Picture(Sharp),
}

/// How sharp a picture is, in thousandths of a pixel for each point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Sharp(u32);

impl Sharp {
    pub fn new(scale: f64) -> Sharp {
        Sharp((scale * 1000.0).floor().max(1.0) as u32)
    }

    /// Pixels in a point.
    pub fn scale(self) -> f64 {
        f64::from(self.0) / 1000.0
    }
}

enum Asked {
    Waiting(Query),
    Answered,
    /// There will be no answer.
    Died,
}

/// What has come of a wish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    /// The engine has answered, also that it cannot.
    Answer,
    GivenUp,
    Died,
}

impl Outcome {
    pub fn of<T>(answer: &Option<Result<T, Lost>>) -> Outcome {
        match answer {
            None => Outcome::GivenUp,
            Some(Err(Lost::Worker)) => Outcome::Died,
            Some(_) => Outcome::Answer,
        }
    }
}

pub(super) struct Alone {
    pub number: ImageRef,
    pub picture: Arc<Picture>,
    /// The part of the original page that it shows.
    pub place: Rect,
    sharp: Sharp,
}

#[derive(Default)]
struct Figure {
    asked: HashMap<Wish, Asked>,
    letters: Option<Arc<Letters>>,
    alone: Option<Alone>,
    /// When it was last needed.
    used: u64,
    /// Another one for each thing that has come.
    version: u64,
}

impl Figure {
    /// The same was asked for already, or a sharper one.
    fn has_asked(&self, wish: Wish) -> bool {
        let covers = |(other, asked): (&Wish, &Asked)| match (other, wish) {
            (Wish::Picture(other), Wish::Picture(sharp)) if *other > sharp => {
                !matches!(asked, Asked::Waiting(query) if query.is_cancelled())
            }
            _ => *other == wish,
        };
        self.asked.iter().any(covers)
    }

    fn is_waiting(&self) -> bool {
        let mut asked = self.asked.values();
        asked.any(|asked| matches!(asked, Asked::Waiting(_)))
    }
}

/// Those of the pieces in hand, and of the last ones that were.
#[derive(Default)]
pub(super) struct Figures {
    of: HashMap<PieceId, Figure>,
    counter: u64,
    numbers: u32,
}

/// The images of a document are numbered from 0, and these from the last number down.
const FIRST_NUMBER: u32 = u32::MAX / 2;
/// Of so many that are no longer in hand.
const MOST: usize = 8;

impl Figures {
    pub fn picture(&self, image: ImageRef) -> Option<&Arc<Picture>> {
        let mut all = self.of.values().filter_map(|figure| figure.alone.as_ref());
        let found = all.find(|alone| alone.number == image);
        found.map(|alone| &alone.picture)
    }

    pub fn letters(&self, piece: PieceId) -> Option<&Arc<Letters>> {
        self.of.get(&piece)?.letters.as_ref()
    }

    pub fn alone(&self, piece: PieceId) -> Option<&Alone> {
        self.of.get(&piece)?.alone.as_ref()
    }

    /// It changes when there is something else to draw the piece with.
    pub fn version(&self, piece: PieceId) -> u64 {
        self.of.get(&piece).map_or(0, |figure| figure.version)
    }

    /// Something is still to come.
    pub fn is_waiting(&self, piece: PieceId) -> bool {
        self.of.get(&piece).is_some_and(Figure::is_waiting)
    }

    pub fn has_answered(&self, piece: PieceId, wish: Wish) -> bool {
        let asked = self
            .of
            .get(&piece)
            .and_then(|figure| figure.asked.get(&wish));
        matches!(asked, Some(Asked::Answered | Asked::Died))
    }

    /// `None` when there is nothing to ask: the same, or something better, was asked for already.
    pub fn ask(&mut self, piece: PieceId, wish: Wish) -> Option<Query> {
        self.counter += 1;
        let figure = self.of.entry(piece).or_default();
        figure.used = self.counter;
        if figure.has_asked(wish) {
            return None;
        }
        let query = Query::new();
        figure.asked.insert(wish, Asked::Waiting(query.clone()));
        Some(query)
    }

    /// The person has taken this piece again.
    pub fn taken_again(&mut self, piece: PieceId) {
        if let Some(figure) = self.of.get_mut(&piece) {
            figure
                .asked
                .retain(|_, asked| !matches!(asked, Asked::Died));
        }
    }

    /// Something has come of what was asked for. False when nobody has asked, and when it had been given up:
    /// then it may be asked again.
    pub fn is_answered(&mut self, piece: PieceId, wish: Wish, outcome: Outcome) -> bool {
        let Some(figure) = self.of.get_mut(&piece) else {
            return false;
        };
        let Some(Asked::Waiting(query)) = figure.asked.get(&wish) else {
            return false;
        };
        if outcome == Outcome::GivenUp && query.is_cancelled() {
            figure.asked.remove(&wish);
            return false;
        }
        let asked = match outcome {
            Outcome::Died => Asked::Died,
            Outcome::Answer | Outcome::GivenUp => Asked::Answered,
        };
        figure.asked.insert(wish, asked);
        true
    }

    pub fn put_letters(&mut self, piece: PieceId, letters: Letters) {
        self.counter += 1;
        let figure = self.of.entry(piece).or_default();
        figure.letters = Some(Arc::new(letters));
        figure.version = self.counter;
    }

    pub fn put_picture(
        &mut self,
        piece: PieceId,
        picture: Arc<Picture>,
        place: Rect,
        sharp: Sharp,
    ) {
        let figure = self.of.entry(piece).or_default();
        if figure.alone.as_ref().is_some_and(|one| one.sharp > sharp) {
            return;
        }
        self.counter += 1;
        self.numbers = (self.numbers + 1) % FIRST_NUMBER;
        figure.version = self.counter;
        figure.alone = Some(Alone {
            number: ImageRef(u32::MAX - self.numbers),
            picture,
            place,
            sharp,
        });
    }

    /// Of the pieces that nobody needs what is on its way is given up, and only the last ones are kept.
    pub fn keep(&mut self, is_needed: impl Fn(PieceId) -> bool) {
        let mut others = Vec::new();
        for (&piece, figure) in &self.of {
            if is_needed(piece) {
                continue;
            }
            for asked in figure.asked.values() {
                if let Asked::Waiting(query) = asked {
                    query.cancel();
                }
            }
            // Its answer has to find what it is about.
            if !figure.is_waiting() {
                others.push((figure.used, piece));
            }
        }
        others.sort_unstable();
        let too_many = others.len().saturating_sub(MOST);
        for (_, piece) in &others[..too_many] {
            self.of.remove(piece);
        }
    }

    /// The person wants all that was lost to be tried again.
    pub fn try_again(&mut self) {
        for figure in self.of.values_mut() {
            let (has_letters, sharp) = (
                figure.letters.is_some(),
                figure.alone.as_ref().map(|alone| alone.sharp),
            );
            figure.asked.retain(|wish, asked| match (asked, wish) {
                (Asked::Waiting(_), _) => true,
                (Asked::Died, _) => false,
                (Asked::Answered, Wish::Letters) => has_letters,
                (Asked::Answered, Wish::Picture(wished)) => sharp.is_some_and(|it| it >= *wished),
            });
        }
    }

    /// Another version of the document.
    pub fn clear(&mut self) {
        self.keep(|_| false);
        // The numbers go on: an app keeps what it made of a picture by its number.
        *self = Figures {
            counter: self.counter,
            numbers: self.numbers,
            ..Figures::default()
        };
    }
}
