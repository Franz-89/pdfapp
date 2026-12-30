# Can our own content-stream editor retype, move and delete text already on a page?

**Yes, for left-to-right text with a usable font.** All operations were done by one primitive that rewrites only the affected show operators. What remains hard is layout (longer lines run into neighbours or clips), missing letters, and right-to-left scripts.

Setup: pikepdf 10.20 (qpdf 12.4), fontTools 4.69, PDFium at 144 dpi. Second viewer: poppler 26.10 (automatic, 219 lines). Third: macOS Quartz (3 files, by eye). OCR: macOS Vision, local.
Files: 65 corpus files + 10 made here (Chrome, LibreOffice x2, Quartz, Typst, matplotlib x2, ReportLab, fpdf2, hand-made operator torture file). 96 pages, 2377 lines; edits on 371 lines (random, up to 6 per page).

## Results

Counts are after viewing every result the automatic checks rejected (about 120 pairs) plus 46 random accepted ones; "success" = right glyphs in the right place, not cut, nothing else changed.

| operation | success | remaining failures |
|---|---|---|
| Grouping into lines | about 96 % of 2377 (estimate, see below) | Arabic display page, unmapped blanks, stacked fractions |
| Delete | 367 / 371 | 3 halo copies drawn as paths, 1 drift |
| Move, staying at its place in the stream | 348 / 371 | mostly cut by a clip or by the form's BBox |
| Move, re-emitted at page level ("lifted") | 367 / 371 | 3 halos left behind, 1 drift |
| Retype: 3 letters swapped | 305 / 309 | 3 halos, 1 drift |
| Retype: one word longer | 297 / 309 | 5 cut by clip, 3 off the page (not verified), 3 halos, 1 drift |
| Retype: one word shorter | 305 / 309 | 3 halos, 1 drift |
| "Zürich € ñ", only missing letters substituted | 300 / 309 | 2 clip, 3 not verified, 3 halos, 1 drift |
| "Zürich € ñ", whole line substituted | 297 / 309 | 6 lost symbols (pi, arrow, ff ligature), 2 clip, 3 halos, 1 drift |

- Not counted as failure but visible: the new text **overlaps a neighbour** in 19 (longer), 10 (mixed) and 27 (whole line) of 309 lines.
- Retype not attempted on 62 of 371 lines: 30 had no word of 3+ letters (a limit of the test), 15 no Unicode, 9 right-to-left, 8 invisible OCR text. So about 9 % of lines are really not retypable.
- Pixels outside the edited box (threshold 8/255): PDFium 0 changed in 370 of 371 deletes; **poppler 0 in 219 of 219** for delete and lifted move, 185 of 185 for longer and mixed. qpdf syntax check: no new problem in any file. Glyph count after delete is exact in all 371.
- Stress test: every glyph of a page "moved by 0": no change on 83 of 94 pages, single glyphs flipping by one pixel on the rest (renderer rounding).

## 1. Grouping

- Rule: glyph level, not operator level. Same angle and baseline (0.12 em), gap < 1.5 em, split at a white channel shared by 2+ nearby rows, then attach sub/superscripts.
- poppler's own line finder agrees exactly on 2118 of 2377. I viewed 9 of the disagreeing pages whole and the other disagreements as text: mostly poppler splitting leaders and "1. Title"; about 95 lines are really wrong in ours (55 on one Arabic calligraphy page, about 20 blanks whose code has no Unicode).
- 386 lines (16 %) consist of several operators; 99 lines share an operator with another line. One-glyph-per-operator pages (Google Docs, wkhtmltopdf, Word) group correctly.

## 2-3. Delete and move

- Delete: replace each glyph in the TJ array by `-(w*size + Tc + Tw)*1000/size`. Everything after keeps its place, with no other operator needed.
- Move: do **not** write `Tm`. The first version did (`Tm`, show, restore `Tm`): correct, but later lines shifted by one pixel in 12 cases from float rounding. Reaching the target with a TJ number (along) and `Ts` (across), then coming back, leaves the line matrix untouched: 0 cases.
- Moving in place fails when a clip surrounds the text: LibreOffice clips every paragraph, Google Docs every table cell, forms have a BBox. "Lifting" (delete in place, re-emit at the end of the page in its own q/Q with captured CTM, colour, gs, font, Tc/Tw/Tz/Ts/Tr) fixed 19 of 21; the other 2 are a check artefact and the drift case. Cost: stacking order, optional-content layer and tag are lost.
- **PDFium truncates glyph widths to whole 1/1000 em**, the PDF standard and poppler do not. In fonts with fractional widths (TeX) text after an edit inside the same operator drifts in PDFium only: 412 of 2377 lines could drift, median 0.25 pt, max 0.44 pt. Not fixable for both viewers; use exact widths.

## 4-5. Which characters can be typed

266 fonts in 74 files; for each, the characters used (first 30 pages) against those the embedded program can draw.

| embedded font (text fonts with 15+ letters) | used, ASCII | encoded and drawable, ASCII |
|---|---|---|
| Type1 subset (43) | 38 | 44 |
| CFF subset (17) | 40 | 46 |
| TrueType subset (33) | 28 | 31 |
| Type0 TrueType subset (16) | 30 | 31 |
| not subset (7) | 35-42 | 94, plus about 100 Latin |

- Reading the font program is reliable: no used character was reported missing; of 1784 extra characters drawn, 0 blank and 15 wrong (0.8 %, all boxes, TrueType, probably my fallback to the Mac cmap).
- But it gains little: 1 to 6 more ASCII letters on average in a subset. Real gain only for fonts embedded whole.
- 418 of the 1784 (23 %) have no or a wrong entry in `/Widths` or `/W`: typing them also needs a width written into the font dictionary (not implemented here).
- 25 fonts are standard fonts without a program; widths then come from the AFM tables. 10 programs could not be read (9 of them math fonts).
- TeX has no space glyph: a typed space must become a gap. Ligatures are one unit: editing inside one means deleting it and typing its letters.

## 6. Substitute font

- Embedded subset as Type0/Identity-H with ToUnicode: draws correctly in PDFium, poppler and Quartz.
- Only the missing letters: almost invisible next to Arial/Helvetica/Times; visible in TeX pages (heavier strokes) and next to Calibri/Aptos/DejaVu (different shape).
- Whole line: even in itself, but differs from the lines above and below, and flattens bold/italic (29 of 309 lines mix fonts). Better default: only the missing letters; or the whole word.
- Free families with the same metrics: Liberation Sans/Serif/Mono 2.x (OFL 1.1), Arimo/Tinos/Cousine (now under `ofl/` in Google Fonts). For Calibri/Cambria: Carlito/Caladea (licence not checked). Fonts used here (Arial, Times New Roman, Courier New) were for local rendering only.

## 7. What is on real pages (2377 lines, 96 pages)

| property | lines | pages | effect |
|---|---|---|---|
| marked content | 760 | 27 | harmless; tags stay |
| font not embedded | 158 | 32 | works with standard widths |
| clip within 15 pt | 131 | 11 | move and longer text get cut unless lifted |
| no Unicode for some glyph | 120 | 6 | move/delete only |
| inside a Form XObject | 106 | 6 | works; form copied on write; same form used twice tested in one hand-made file |
| invisible OCR text | 56 | 3 | delete/move work, but the scanned picture stays |
| link annotation on top | 31 | 14 | link and underline do not follow the text |
| Type3 | 25 | 2 | works with existing letters (retype seen on 3 lines of one matplotlib file) |
| right-to-left | 14 | 7 | move/delete work; retype needs shaping |
| drawn twice (fake bold, a11y copies) | 14 | 3 | both copies must be edited |
| rotated text | 10 | 9 | works |
| /ActualText | 7 | 3 | must be rewritten: it keeps deleted text; LibreOffice also uses it as the only Unicode of some glyphs |
| content in several streams | - | 5 | works (joined into one) |
| vertical writing, predefined CJK CMaps | 0 | 0 | not in the corpus |

Broken files: 6 of 15 parse and edit; the other 9 fail with a clean error from qpdf, no crash or hang.

## Several edits

48 pages, 3 edits each (delete, move, longer): rewriting once from the original model and editing step by step with save + re-parse give identical pixels in 48 of 48. Each line was found again by text + position in 48 of 48. Grouping of *other* lines changed after an edit on 1 page (move) and 2 pages (longer).

## Not tested

Acrobat, pdf.js; paragraph reflow; CJK and vertical text; new widths for unused codes; adding glyphs to an existing embedded font; tagged structure after lifting or form copies; encrypted, signed or incrementally saved files (an incremental save keeps the old text in the file); InDesign files (none in the corpus); speed; Rust.
Text in annotations and form fields was not touched. "Deleted" covers the page content only, not bookmarks, metadata or alternate text in the structure tree.

The trial was written in Python and thrown away; its pictures and scripts are not kept.
