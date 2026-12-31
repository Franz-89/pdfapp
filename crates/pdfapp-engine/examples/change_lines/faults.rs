//! Faults put on purpose in what PDFium shows, to see that the measure notices them.

use pdfapp_page::{Color, Point, To};

use crate::judge::{Area, Shown, Trial, letters_without_ink};

/// Each with a page that has it. `after` is a page that is right.
pub fn of(
    trial: &Trial,
    to: &To,
    [after, without]: [&Shown; 2],
    areas: &[Area],
) -> Vec<(&'static str, Shown)> {
    let mut all = Vec::new();
    let mut with = |name, spoil: &dyn Fn(&mut Shown) -> Option<()>| {
        let mut page = after.clone();
        if spoil(&mut page).is_some() {
            all.push((name, page));
        }
    };
    let is_same = |a: Point, b: Point| (a - b).length() < 0.05;
    let was = |c: char, at: Point| {
        let mut before = trial.before.letters.iter();
        before.any(|one| one.c == c && is_same(one.at, at))
    };
    let is_of_line = |at: Point| {
        trial
            .starts
            .iter()
            .any(|&start| (start - at).length() < 0.45)
    };
    let is_said = |c: char| !c.is_whitespace();
    let is_other = |c: char, at: Point| is_said(c) && was(c, at) && !is_of_line(at);
    with("a pixel elsewhere", &|page| {
        let is_out = |at: &usize| !areas.iter().any(|area| page.is_in(area, *at));
        // A pixel that the line had is not elsewhere.
        let is_same = |at: &usize| page.pixels[at * 4..][..4] == trial.before.pixels[at * 4..][..4];
        let count = page.width * page.height;
        let at = (0..count).rev().filter(is_out).find(is_same)?;
        page.pixels[at * 4] ^= 0x40;
        Some(())
    });
    with("a letter of another line is gone", &|page| {
        let index = page
            .letters
            .iter()
            .rposition(|one| is_other(one.c, one.at))?;
        page.letters.remove(index);
        Some(())
    });
    with("a letter of another line is 1 point away", &|page| {
        let index = page
            .letters
            .iter()
            .position(|one| is_other(one.c, one.at))?;
        page.letters[index].at.x += 1.0;
        Some(())
    });
    if *to == To::Gone {
        for (name, away) in [
            ("a letter of the line is left", 0.0),
            ("a letter of the line is left, elsewhere", 7.0),
        ] {
            with(name, &|page| {
                let mut letters = trial.before.letters.iter();
                let left = letters.rfind(|one| is_said(one.c) && is_of_line(one.at))?;
                page.letters.push(left.clone());
                page.letters.last_mut()?.at.y += away;
                Some(())
            });
        }
        return all;
    }
    let To::Line(change) = to else {
        return all;
    };
    let new = |page: &Shown| {
        page.letters.iter().rposition(|one| {
            let is_own = change.color.is_some() && is_of_line(one.at);
            is_said(one.c) && (is_own || !was(one.c, one.at))
        })
    };
    with("a letter of the line is 1 point away", &|page| {
        let index = new(page)?;
        page.letters[index].at.x -= 1.0;
        Some(())
    });
    with("a letter of the line is gone", &|page| {
        let index = new(page)?;
        page.letters.remove(index);
        Some(())
    });
    with("a letter of the line is another", &|page| {
        let index = new(page)?;
        page.letters[index].c = '\u{2603}';
        Some(())
    });
    let had_ink = |page: &Shown| {
        let inked = page.changes(without).collect();
        letters_without_ink(&trial.boxes(page), &inked, (page.width, page.height)) == 0
    };
    if had_ink(trial.before) && !trial.is_mixed(after) {
        with("a letter of the line has no ink", &|page| {
            // With the pixels at its edges.
            let [left, top, right, bottom] = *trial.boxes(page).last()?;
            let area = [left - 1.0, top - 1.0, right + 1.0, bottom + 1.0];
            let pixels = 0..page.width * page.height;
            let inside: Vec<usize> = pixels.filter(|&at| page.is_in(&area, at)).collect();
            for at in inside {
                page.pixels[at * 4..][..4].copy_from_slice(&without.pixels[at * 4..][..4]);
            }
            Some(())
        });
    }
    // Where the line is read, if it is.
    let line = &trial.piece.line().expect("only lines are tried").text;
    let read = crate::read::plain(change.text.as_ref().unwrap_or(line));
    let is_known = crate::read::plain(&trial.before.text).contains(&crate::read::plain(line));
    if is_known && !trial.is_mixed(after) && read.chars().count() > 2 {
        with("a letter of the line is read after the others", &|page| {
            let text = crate::read::plain(&page.text);
            let first = read.chars().next()?;
            let rest = &read[first.len_utf8()..];
            page.text = text.replacen(&read, &format!("{rest} {first}"), 1);
            (page.text != text).then_some(())
        });
        with("the line is read twice", &|page| {
            page.text = format!("{} {read}", page.text);
            Some(())
        });
    }
    if change.color.is_some() {
        with("a letter has a color a little off", &|page| {
            let index = new(page)?;
            let Color(r, g, b) = page.letters[index].color;
            page.letters[index].color = Color(r, g.wrapping_add(3), b);
            Some(())
        });
    }
    all
}
