# Can our own content-stream editor move, resize, replace and delete images already on a page?

**Yes.** On the collection every image tried could be deleted, moved, resized, turned and replaced, with nothing else on the page changed. The failures left are all in files made here to be difficult, and all but one come from one fallback (redrawing at the end of the page) that should be used less. What needs care is not the writing but the choice of what to offer: many "images" in a PDF are shadows, bars of a chart or backgrounds.

Setup: pikepdf 10.20 (qpdf 12.4), PDFium at 144 dpi, poppler 26.10. Own lexer that keeps byte offsets; edits are byte splices, the rest of the stream stays identical.
Files: 121 collection files (102 open; 10 want a password, 9 are broken) + 29 made here: 21 by hand, 8 by Chrome, LibreOffice x2, Quartz, Typst, matplotlib, ReportLab, fpdf2. At most the first 60 pages of each.
The reference for a correct edit is independent: PDFium moves, removes or swaps the same object in memory (nothing saved by it) and the two pictures are compared pixel by pixel.

## Results

Edits on 170 pictures (75 collection, 95 made; 49 files, 70 pages). Up to 4 per page, fewer for three copies of the same paper. I viewed the rejected results (one or two for each kind) and 32 random accepted ones.

| operation | collection | made here | failures |
|---|---|---|---|
| Find, with the right corners | 442 / 442 | 113 / 113 | none against PDFium's own object list |
| Delete | 75 / 75 | 95 / 95 | |
| Move | 75 / 75 | 92 / 95 | 1 refused, 1 wrong layer, 1 lost blend |
| Make smaller (0.5) | 75 / 75 | 94 / 95 | 1 refused |
| Make larger (1.4) | 75 / 75 | 89 / 95 | 1 refused, 3 wrong layer, 1 lost opacity, 1 lost blend |
| Turn 90° | 75 / 75 | 92 / 95 | 1 refused, 1 wrong layer, 1 lost blend |
| Turn 15° | 75 / 75 | 91 / 95 | 1 refused, 1 wrong layer, 1 lost opacity, 1 lost blend |
| Replace with a JPEG / a PNG with transparency | 75 / 75 each | 95 / 95 each | |
| Replace, save, reopen, move, save, reopen, delete = plain delete | 75 / 75 | 94 / 95 | 1 refused |

- Refused: a soft mask shared with other content (`hand-12-gstate`). Wrong layer, lost opacity or blend: `prod-chrome`, `hand-14-nested`; see "lifting" below.
- Pixels outside the touched place (threshold 8/255): poppler 0 in 848 of 848. PDFium 0 except one picture in `prod-chrome`, where 87 pixels of nearby text are smoothed differently (its transparency group is drawn on another grid; PDFium's own delete keeps the old smoothing). Other pages: 0 (all in files up to 13 pages, else the two neighbours). qpdf check: no new problem.
- 10 collection results differ from the reference only along edges, after resizing, turning or replacing (`pdfjs-freeculture`, `pypdf-grayscale-image`); I viewed all 10 and count them as rounding. In some made files the reference itself is the worse one (it cuts at the edge of a transparency group, or leaves the picture's own soft mask behind); those I judged by eye.
- **Faults put in on purpose** (8 files): moved 1 pixel too far 8/8 noticed; stray 3 pt square 8/8; broken syntax 8/8; lost image mask 3/3; shared form changed for everybody 3/3; a removed text operator 4/4 where it existed. A lost `Q` was noticed in 5 of 8; in the other 3 it changed no pixel. A swapped colour operator could apply to only one file and changed nothing there, so that check is unproven.

## 1. Finding, and what is worth offering

- 66 of 322 pages have images. **48 of the 66 (73 %) have at least one worth offering**; 42 (64 %) if pieces of drawings are left out. By file: 26 have images, 17 worth offering, 14 without the pieces.
- 442 images on the collection, 376 offered. Not offered: 21 off the page, 14 only 1-2 pixels wide or high (Chrome puts them behind highlighted text), 11 covered by an opaque shape, 9 whole-page scans, 6 thinner than 4 pt (or 1 % of a tiny page), 3 page backgrounds with content on top, 2 on a hidden layer.
- **264 of the 376 are pieces of drawings**: shaded bars and box shadows inside a figure (`pdfjs-tracemonkey` and two copies). Moving one is technically perfect and useless. Suggested rule, not tested as such: a form smaller than about 60 % of the page with 5 or more other painted things is a drawing; offer it whole. The size limit matters: in `pdfjs-TAMReview` whole page contents sit in a form.
- Strips: consecutive images that share a whole edge and have the same resolution are one picture. 8 strips and a 3x3 grid were recognised and edited as one, and two pictures 4 pt apart were kept separate. **No strips in the collection**, so the rule is proven only on my own file.
- Order: position in the stream is the stacking order. "Covered" is known only for plain opaque rectangles and images.
- Not page images: 150 inside patterns, 4 in Type3 glyphs, 1 in an annotation (stamp). Say so on click; the stamp belongs to the annotation tools.

## 2. Delete, move, resize, turn

- Delete: remove the draw operator only. An inline image: from `BI` to `EI`.
- Move, resize, turn: find the **outermost `q … Q` that paints only this image**, write one `cm` just after its `q`. Its own crop and mask move with it: what the person sees is what moves. 436 of the 442 images have such a block; otherwise wrap the operator in `q cm … Q`.
- **A clip shared with other content cuts the moved image in 5 of 75 (collection) and 12 of 95 (made)** if nothing is done. Ways out, in this order:
  1. *Step out*: close the levels that hold the clip, draw, reopen them repeating their state operators. Keeps layer, tag and stacking order. 3 moves.
  2. *Widen the form*: the image is in a form and its box cuts. The form is copied for this use, its box grows, the old box becomes a clip on the rest. 11 moves; it solved all 5 of the collection.
  3. *Lift*: draw again at the end of the page. 3 moves, 13 edits in all, and **every wrong result comes from here**. It covers what was above, and an image taken out of a half-transparent group becomes opaque. Forcing it on everything changed the visible result in 18 of 67 collection images.
- If the shared clip also cropped the old picture, repeat that clip (its own bytes, moved) around the image, so hidden parts do not appear.
- Shapes: cairo adds a stray `m` after the outline; drop it or a plain crop looks like an odd shape.
- Shared use: a form is copied before writing (36 of 170 moves); a page never changes a stream or resource dictionary in place. Same image twice, on 3 pages, in a form used 3 times: only the chosen one changed.

## 3. Replace

- Write a new image object; take **nothing** from the old one (mask, colour space, Decode, interpolation) except `/OC`, its layer. Opacity, blend and soft mask in the graphics state stay and apply to the new picture.
- **Do not reuse the old matrix.** On turned or mirrored placements the new picture comes out sideways or mirrored: 12 of 75 in the collection (one file with rotated pages), 14 of 95 made. Choose among the four turns of the visible area the unmirrored one that is most upright on the page as seen.
- Fit inside the visible area with its proportions. In a round or odd crop I filled the shape instead, so edges of the new picture are cut (decision below).
- Alternate text describes the old picture. It is removed from the marked content and from the structure element, checked in 3 files (LibreOffice, fpdf2, by hand). No collection image had any.
- **Does the old image leave the file?** Used once: gone in 64 of 68 (collection) and 34 of 36 (made) by dropping the name where it was drawn. The rest are still named in resource lists that nobody draws from (`pypdf-wrong-references`, `pdfjs-bigboundingbox`, `hand-02-shared`). A sweep that drops the name wherever no content draws it leaves 2 of 104, both held by the accessibility structure: it points at the image itself (`pypdf-tagged`), or at the original of the form that was copied (`prod-chrome`). Used elsewhere: it stays, rightly (44 of 44).

## Recommendation for the Rust engine

1. Lexer with byte offsets and splices, not parse-and-rewrite: it agreed with qpdf's parser on 333 of 333 streams. Uncompressed inline images need their computed length (data can contain `EI`).
2. Order of ways out: in place, step out, widen (through nested forms too, not done here), then lift. **Never lift out of a group with opacity, blend or mask**: refuse, or lift the whole group. Say when a lift puts the picture on top.
3. Remove a `Q` that closes nothing before wrapping a page (viewers ignore it; under our `q` it would count).
4. Copy a form only when it is used more than once; if used once, change it where it is, so its accessibility links stay right and the old image can leave (this trial always copied). After delete or replace, sweep the unused names and the structure tree's own links to the image, on the saved objects only.
5. Reuse the PDFium in-memory reference as the test: it is exact, cheap and independent of our code.
6. Data for each image: id (stream path + operator index, valid until the next save), members if in strips, quad of the visible area and of the whole image, pixel size, stacking position, kind (picture, scan, background, piece of a drawing, line), used elsewhere, has alternate text, can move / replace / delete, reason when not, "will go on top" for a planned move.

What the app must say: "shares a mask with other content: can be replaced or deleted, not moved"; "part of a drawing"; "part of a pattern or stamp"; "will be placed above the rest"; "this is the whole page (scan)"; "the same picture is used elsewhere and stays there".

## Surprises

- Clips were a smaller problem than for text: most producers give each image its own block.
- Shadows are separate objects: moving a picture made by Chrome leaves its shadow behind; text written over a picture stays too.
- PDFium's in-memory replace changes every use of the image, its delete and move do not.

## Not tested

Acrobat, pdf.js, Quartz; strips, stencils, alternate text and odd clips from real files (made here only); JPEG with rotation data, CMYK or 16-bit as the new picture; images drawn inside a text object (refused, never met in an edit); cut out by letters; password, signed and PDF/A files; whether a copied form keeps working accessibility tags (its links still point at the original); seams between strips at other zooms; several edits in one save; speed; Rust. The collection is small for this question: 17 files with a useful image, and one paper gives 70 % of the images.

The trial was written in Python and is thrown away; the scripts are not kept.
