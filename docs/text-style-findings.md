# Can our own content-stream editor change the size and colour of a line already on a page?

**Yes.** The rewriting itself almost never fails: colour came out right on 364 of 368 visible lines, size on 367 of 368. What remains is layout: at 125 % four lines in ten run off the page, into a neighbour or into a clip, and the app can say so in advance most of the time.

Setup: the earlier trial's scripts, model and grouping, with a new writer. pikepdf (qpdf), PDFium at 144 dpi for "nothing else changed" and 288 dpi for colour and size, poppler at 288 dpi on the first two lines of each page (154 lines), Quartz only for the colour chart.
Lines: the same 371 as the earlier trial plus 19 from four pages it had dropped = 390; 368 leave ink (the other 22: OCR text, white on white, outside the crop). Plus a hand-made file with every colour and size case the corpus lacks (127 lines, 3 pages).
## Results on real files

| operation | right | rest |
|---|---|---|
| Colour | 364 / 368 | 3 lines grouped wrongly on the Arabic display page (`pdfjs-ThuluthFeatures`), 1 flag emoji keeps its own colours (`pypdf-google-doc-document`) |
| Size, the rewriting alone | 367 / 368 at 80, 125 and 200 % | 1 drift (`pypdf-GeoTopo`, PDFium truncates widths; same line as in the earlier trial) |
| Colour + 125 % + move + one word longer | 367 / 368 | the same drift. 314 lines had a word to lengthen; the others had colour, size and move only. See the note |

Note on the combined edit: my fixed move (15 pt right, 11 down) put about half the lines partly under the next one or into a clip (195 lines). They count as right because letters, size, colour where visible and the rest of the page are right; 165 pass every check untouched. On 11 lines the size check picked a wrong letter; measured again without the longer word, every letter was in place.

"Right" for colour: 348 by the automatic check, 20 rejected by it and viewed one by one (16 were right: a drawing, stamp or picture lies on the text).

What a right-sized line then meets (each line counted once, first cause that applies):

| | 80 % | 125 % | 200 % |
|---|---|---|---|
| clean | 361 | 224 | 110 |
| cut by a clip or a form's BBox | 0 | 8 | 14 |
| partly under something painted later | 1 | 1 | 14 |
| off the page | 3 (already were) | 100 | 147 |
| on top of a neighbour (text, rule, picture) | 2 | 34 | 81 |
| drift / one neighbour letter lost in PDFium's text layer, not looked into | 1 / 0 | 1 / 0 | 1 / 1 |

- Pixels outside the line's old and new box (threshold 8/255): PDFium 0 for colour in 368 of 368, for size in 367 of 368; poppler 0 in 154 of 154 for every operation. qpdf syntax check: no new problem in any file.
- Colour drawn against colour asked: within 1/255 on 367 of 368 (PDFium), within 2/255 on 154 of 154 (poppler).
- Size drawn: PDFium's own letter positions all where expected; ink edges within a pixel or so at 288 dpi unless cut.
- **Lifting** (re-emit at the end of the page) made 8 of 10 (125 %) and 27 of 28 (200 %) of the lines cut or painted over whole again, apart from what leaves the page. Same cost as for moving: order, layer and tag.

## 1. Colour
- Corpus, 2377 lines: gray 1378, CMYK 501 (all but one pure black), RGB 287, ICCBased 82, Separation 62. 2366 lines have one colour, 11 have two. **No pattern, shading, stroke, text clip, transparency or blend mode on any line**: those results come only from the hand-made file.
- Rule that works: cut the array where the line starts and ends, write the new colour before, the old one after. No number is written, so nothing can shift (shared operators too).
- The old colour is restored by repeating the operators that set it (`cs` **and** `scn`), never with q/Q (not allowed inside BT/ET). If it was set outside a form, its colour space or pattern must be copied into the form's resources. If nothing set it, it is `0 g`.
- Hand-made cases that work in both viewers: g, rg, k, Separation, ICCBased 3 and 4, DeviceN, Lab, Indexed, `cs` without `scn`, tiling and shading patterns, uncoloured pattern, stroke only, fill and stroke (both set), three colours in a line, colour inherited by a form, a form used twice (only one copy changes), overprint, soft mask, Type3 d1, Type3 d0 without colours of its own.
- Cases that do not give the asked colour:

| case | what happens |
|---|---|
| Type3 d0 that sets its own colour, or draws an image (4 lines in the corpus) | nothing changes for those letters |
| transparency (`ca` 0.5) | a paler colour: 234,137,197 for 214,20,140 |
| Multiply on yellow | 214,18,0 |
| text as clip only (Tr 7) | nothing changes: the colour is that of what is painted through it |
| resources with DefaultRGB | PDFium reads our `rg` through it (255,0,169), poppler does not. None in the corpus by a raw search; compressed objects not searched |
| Separation /None, invisible text (Tr 3) | the first **appears** once coloured; the second stays invisible |
| shadow made of a second copy (hand-made) | copy and text take the same colour, the shadow is lost |

- An underline is a separate drawing: 14 lines on 11 pages; it keeps its old colour and length.
- **Black print text in CMYK.** An RGB colour is drawn exactly as asked in PDFium, poppler and Quartz, also on a page with a CMYK group. The same colour converted by the plain formula to `k` is off by 35/255 in the median and 109 at worst (Quartz 135). CMYK black is not black on screen: 35,31,32. So RGB is right for the screen; in print it is converted by the printer, and black as `0 0 0 rg` may become four inks. Grays written with `g` avoid that. PDF/X and PDF/A rules were not tested.

## 2. Size
- Rule: scale every letter about the line's left end on the baseline. In the text space of each operator: `Tf` size x s, `Tc` and `Tw` x s, `Ts` moved so that superscripts scale with the line, line width x s when stroked, `Tz` unchanged. TJ numbers are relative to the size and stay as they are. Then put all of it back. `Tm` is never written.
- It does not matter how the file sets the size: `Tf` alone 1443 lines, `Tm` 750, with `cm` 128, unequal horizontal scale 51. 79 lines have two or more sizes. Hand-made: slanted, mirrored, negative size, 30 degrees, rise, superscript by moves, 50 % width: all right.
- "Size as seen" = font size x length of the vertical unit through `Tm` and `cm`, of the size most letters have. For Type3 it has no fixed meaning.
## Can the app say it in advance?
From the letter boxes, clips, painted paths and page box, without drawing (368 lines; "problem" = clip, page edge, overlap or painted over):

| | problem foreseen | false alarm | missed | rightly silent |
|---|---|---|---|---|
| 125 % | 135 | 26 | 9 | 198 |
| 200 % | 254 | 6 | 4 | 104 |

False alarms are mostly table rules and form fields that are touched but not visibly crossed. Missed: annotations on top, map drawings. My own first version missed every page edge in `pdfjs-xfa_filled_imm1344e`: its MediaBox is written upside down (0 792 612 0) and must be put in order first.

## 3. Together, and a second edit
- Kept as **one state per line** (new text, scale, colour, move) and always written from the original, order cannot matter: text at the original size first, then scale, then move.
- Step by step instead, saving and reading again (147 lines, 3 random orders = 441): 363 identical; 21 differ by rounding at 144 dpi and not at 288; **47 stopped because the line was not recognised again**, having grown or moved onto a neighbour and been grouped with it; 10 really differ, e.g. a table cell joined to the next one (`local-reportlab`, `local-typst`).
- Second edit after saving (125 % and coloured, then 80 % more): equal to the direct result on 123 of the 133 lines found again; 14 not found.

## 4. Bold and italic: not worth it with the file's own fonts
2186 lines in 70 files. Bold: 291 of 2064 lines not yet bold (14 %) have a bold sister font with all their letters; the files that allow it are 13 of 70. Italic: 320 of 2172 (15 %), 7 of 70 files. On the others it would need our own fonts, with a visibly different shape.
## Does the check notice mistakes?
Each fault was put in on purpose on real pages and on the hand-made file; counted where it changes the drawing.

| fault | noticed, real | noticed, hand-made |
|---|---|---|
| old colour not restored / only half restored | 41 of 41 / 3 of 3 | 16 of 16 / 3 of 3 |
| last letter left out / one letter too many | 51 of 51 / no case | 21 of 21 / 1 of 1 |
| colour off by 4 % | 61 of 65 | 21 of 21 |
| size off by 4 % / fixed point 3 pt off the baseline / size not restored | 124 of 128 / 125 of 125 / 75 of 75 | 43 of 43 / 43 of 43 / 11 of 11 |
| spacing not scaled / rise not scaled | 8 of 25 / 1 of 6 (the others shift less than my tolerance, half a point) | 2 of 2 / 4 of 4 |
| **line width not scaled** | no case | **0 of 6: my check does not see it**; compare the ink area |

## Surprises
- **Deleting text used as a clip uncovers what it was clipping**: with Tr 7 the shading filled the hand-made page, with Tr 4 a whole stripe appeared (5 and 6 not tried). This concerns delete and move too, already decided; the corpus has none, so the earlier trial could not see it.
- PDFium's colour for a line matched the drawn one on all 597 lines measured, CMYK and Separation included, but is wrong for patterns, and for stroke-only text it returns the fill.

## Recommended for the Rust engine
1. One state per line, replayed on the original; never recognise lines again while the document is open.
2. Colour alone: split the array, no positions. Anything else: the general rewrite. Colours as `rg`, neutral ones as `g`; a colour picked from the page keeps its original operators.
3. For each line give the app: colour if there is only one, else "several"; size as seen and whether there are several; can change colour; can change size; the reason when not.
4. Refuse colour for invisible text, Separation /None and Type3 letters with their own colours. Refuse **every** edit, delete and move included, for text used as a clip. Warn for transparency, blend modes, soft masks, and when only part of a line can change.
5. Before applying a size, warn for page edge, overlap and clip. For a clip or something painted over it, lift as for moving.

## Not tested
Acrobat, pdf.js; real print files with spot colours, PDF/X, PDF/A validation; Knockout groups; size of retyped lines with a substitute font; lines lifted twice; vertical text; speed; Rust. Right-to-left lines were resized and coloured, not retyped. Links and form fields do not follow a line that grows. The hand-made file shows that the rule works, not how often such cases occur.
