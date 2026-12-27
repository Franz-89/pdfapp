# Can PDFium edit existing PDF text well enough for a click-to-edit desktop editor?

**Answer: no, not for writing.** Use PDFium to render, hit-test and read text geometry; write edits with our own content-stream editor over qpdf objects.

Setup: PDFium 161.0.8216.0 via pypdfium2 5.16.1, pikepdf 10.19, macOS. 31 PDFs collected (7 MB); 30 had text objects and were tested, one page and one target text object each.
Tests: (a) SetText with the same letters reshuffled; (b) SetText "Zürich €"; (c) move object; (d) delete object; (e) after GenerateContent + save + reopen, pixel diff outside the edited box, plus text extraction.
Verdicts below come from looking at renders, not only from the automatic checks. Renderer used for checking: PDFium only.

## Results

"tofu/blank/missing" = glyph boxes or nothing drawn. `ok*` = works, but the object is a single letter, not a line. "broken" = the target was edited, the rest of the page was damaged.

| file | producer | a | b | c | d | e: rest of page |
|---|---|---|---|---|---|---|
| chrome_local | Chrome/Skia m159 | ok | tofu | ok | ok | intact |
| chrome-text-selection-markedContent | iLovePDF | ok | tofu | ok | ok | ~intact |
| googledocs | Skia (Google Docs) | n/a glyph | tofu/overlap | ok* | ok* | ~intact |
| bug1937438_from_word | MS Word 365 | ok | tofu | ok | ok | intact |
| libreoffice_writer | LibreOffice 6.4 | ok | tofu | ok | ok | intact |
| libreoffice_form | LibreOffice 6.4 | ok | tofu | ok | ok | intact |
| latex4 | pdfTeX | spaces lost | blank | ok | ok | intact |
| tracemonkey | pdfeTeX | spaces lost | blank | ok | ok | intact |
| arxiv_attention | pdfTeX (vertical stamp) | ok | missing | ok | ok | intact |
| irs_p5 | InDesign 15 | ok, colour lost | ok, colour lost | broken | broken | colours, spacing lost |
| irs_p594 | InDesign 20 | ok | tofu | broken | broken | word spacing lost |
| irs_p1 | Illustrator CS6 | ok, colour lost | tofu | broken | broken | colours lost |
| irs_fw9 | Designer 6.5 (XFA form) | ok | tofu | damage | damage | rules/lines altered |
| nist_csf | Adobe PDF Lib (Word) | ok | missing | broken | broken | text shifted (Tc/Tw) |
| quartz_local | macOS Quartz | ok | tofu | ok | ok | intact |
| ArabicCIDTrueType | Apple pstopdf (RTL) | tofu | tofu | ok | ok | intact |
| arabic_rtl_logical_order | pypdf (RTL, CID) | garbled | tofu | ok | ok | intact |
| habibi_rot | pypdf (RTL, rotated 90) | garbled | missing | ok | ok | intact |
| ThuluthFeatures | al-Nashir (RTL, CID) | garbled | missing | ok | ok | intact |
| complex_ttf_font | Quartz 10.6 (RTL, CID) | garbled | missing | damage | damage | other lines altered |
| cid_cff | CorelDRAW X6 (CID CFF) | ok | missing | ok | ok | intact |
| rotation | Acrobat Distiller 8 | ok | overlap | ok | ok | ~intact |
| reportlab_overlay | PyPDF2/ReportLab | ok | tofu | ok | ok | intact |
| pdfkit | Qt 5 / wkhtmltopdf | n/a glyph | tofu | ok* | ok* | intact |
| Type3WordSpacing | hand-made Type3 | page vanishes | page vanishes | page vanishes | page vanishes | all text lost |
| issue18768_word_spaces | unknown (Type3+Type1) | ok | wrong glyphs | ok | ok | intact |
| ocr_graph | OCRmyPDF (invisible text) | extract ok | n/a invisible | extract ok | extract ok | intact |
| cropped_rotated | pypdf (cropped/rotated) | unverified | unverified | extract ok | extract ok | intact |
| perf_structure_forms | unknown (Form XObjects) | not saved | not saved | not saved | not saved | unexplained 1.9% px diff on d |
| structure_form_xobject_mcid | unknown (Form XObject) | not saved | not saved | not saved | not saved | intact |

## Counts and failure causes

- (a) same letters: glyphs right in 18 of 24 judgeable files; only 11 are clean on both the edited line and the rest of the page.
- (b) new letters in place: correct in 1 of 26 judgeable files (InDesign, and it lost the colour). `FPDFText_SetText` returned success in every case.
- (c)/(d) move/delete on top-level text: 21 of 28 leave the rest of the page essentially intact; 7 damage it. Inside Form XObjects: 0 of 2 files persisted any edit (in memory it "succeeds").

Causes (files affected):
- **GenerateContent rewrites the content stream and drops state (7 damaged):** spot/CMYK colour spaces become black (`cs/scn/k`), character and word spacing `Tc/Tw` vanish (words run together or shift), line-art state changes, Type3 text disappears entirely. In the regenerated streams `Tc` vanished in 8 files, `Tw` in 6, `cs` in 6; `g/G`, clip `W*` and others were also dropped or rewritten.
- **Characters missing from the font (b, 24; the other failure is Type3 vanishing):** tofu, blank or wrong glyph. Text extraction still returns "Zürich €", so extraction is not a valid check.
- **SetText discards per-glyph positioning (a):** re-setting the *same* string changed the target's pixels (>2% of box) in 16 files, mostly small kerning shifts. In both sampled LaTeX papers all word spaces disappeared (TeX uses gaps, not space glyphs).
- **Right-to-left / shaped scripts (5 of 5):** GetText gives characters that cannot be written back; garbled or tofu.
- **Form XObjects (2):** PDFium does not save the form's stream.

## How text is split into objects

- One PDFium text object = one show operator (`Tj/TJ/'/"`), in all 28 files with top-level text (counts matched exactly).
- Per line or long run: LaTeX, LibreOffice, Chrome, InDesign headings. Fragments/words: many InDesign, Word-made and Arabic pages (up to 15 objects per line).
- Per glyph: Google Docs (86% of objects are one character, 26 per line), wkhtmltopdf (91%), the Word sample (89%); the Quartz and Distiller samples have many empty or one-character objects (95%, 75%).
- So "click a line and edit it" needs our own grouping of objects into lines and paragraphs, with either engine.

## What can be detected in advance

- Form XObject text: yes (object type/depth). Type3 font, RTL script, invisible OCR text (render mode 3, all 26 objects): yes.
- Missing glyphs: **not with PDFium.** `FPDFFont_GetGlyphPath`/`GetGlyphWidth` reported glyphs present that render as tofu (Word, Quartz, Chrome and others).
- Safe but conservative rule: allow only characters already used with that same font in the document. Better (not tested): read the embedded font's cmap/encoding with a font library.
- Page damage from GenerateContent: only roughly (look for `cs/scn/k`, `Tc/Tw`, Type3 beforehand); not worth building on.

## Replacing the font (workaround for b)

- New object with standard Helvetica, or Arial via `FPDFText_LoadFont` (CID), same matrix and fill colour, old object removed: "Zürich €" drew correctly wherever the result was visible, including LaTeX and Arabic pages.
- Limits: the typeface visibly changes; clip, marked content, spacing are not copied; per-glyph pages overlap (only one letter is replaced); it still calls GenerateContent, so the 7 damaged files stay damaged and Type3 still vanishes.

## Feasibility check of the alternative

A small pikepdf edit that leaves every original operator and only hides the k-th show operator (`3 Tr` around it): **zero changed pixels outside the target in 28 of 28 files**, including all InDesign, Type3 and Arabic ones. The PDFium object index mapped to the operator index directly.
This proves surgical rewriting preserves the page. It does **not** prove that writing new text, moving or removing with advance compensation is easy.

## Recommendation: our own content-stream editor over qpdf objects

- PDFium stays for rendering, click hit-testing, boxes and fonts per object. Never call `FPDFPage_GenerateContent` on a page that already has content.
- Editor: parse the stream with qpdf, replace only the affected show operators; delete = replace with an equal advance; move = wrap with position changes and restore; forms = copy-on-write when the XObject is shared.
- "PDFium with workarounds" is rejected: the worst failure (damage to untouched content) happens inside the save step and no API option avoids it.
- Main risks: (1) encoding Unicode back to character codes (ToUnicode, custom encodings, CID); (2) adding glyphs: embedding and subsetting a substitute font, ideally a close match; (3) `TJ/Tc/Tw/Tz` advance arithmetic; (4) grouping per-glyph objects into lines; (5) Arabic/Indic need shaping (HarfBuzz) and could be move/delete only at first; (6) the object-to-operator mapping must also cover forms and odd streams.
- A sensible first scope: move and delete everywhere; retype only where every character exists in the font; otherwise offer an explicit font substitution.

## Not tested

- Other viewers (Acrobat, Preview, pdf.js); only PDFium rendered. No desktop UI or hit-testing.
- Writing new text, moving or true deletion with our own editor (only hiding). Font-file glyph detection.
- `FPDFText_SetCharcodes`/`FPDFText_SetPositions` (exist in this build; might reduce the kerning loss, would not fix the page damage).
- More than one page/object per file, reflow, paragraph editing, encrypted or signed files, incremental save, vertical writing, a real scanner-made OCR PDF, newer or patched PDFium.
- Causes of the XFA-form line-art change and the 1.9% pixel change in one forms file were not isolated. Causes above marked by operator loss are inferred from renders plus operator counts.

## Sources (`pdfjs:` = https://raw.githubusercontent.com/mozilla/pdf.js/master/test/pdfs/ , `pypdf:` = https://raw.githubusercontent.com/py-pdf/sample-files/main/ )

Scripts: `scripts/`; outputs and renders: `out/`.

- chrome_local: local: headless Chrome 159 print of own HTML; chrome-text-selection-markedContent: pdfjs:chrome-text-selection-markedContent.pdf; googledocs: pypdf:011-google-doc-document/google-doc-document.pdf; bug1937438_from_word: pdfjs:bug1937438_from_word.pdf
- libreoffice_writer: pypdf:002-trivial-libre-office-writer/002-trivial-libre-office-writer.pdf; libreoffice_form: pypdf:012-libreoffice-form/libreoffice-form.pdf; latex4: pypdf:004-pdflatex-4-pages/pdflatex-4-pages.pdf; tracemonkey: pdfjs:tracemonkey.pdf
- arxiv_attention: https://arxiv.org/pdf/1706.03762; irs_p5: https://www.irs.gov/pub/irs-pdf/p5.pdf; irs_p594: https://www.irs.gov/pub/irs-pdf/p594.pdf; irs_p1: https://www.irs.gov/pub/irs-pdf/p1.pdf
- irs_fw9: https://www.irs.gov/pub/irs-pdf/fw9.pdf; nist_csf: https://nvlpubs.nist.gov/nistpubs/CSWP/NIST.CSWP.29.pdf; quartz_local: local: macOS cupsfilter of own text file; ArabicCIDTrueType: pdfjs:ArabicCIDTrueType.pdf
- arabic_rtl_logical_order: pdfjs:arabic_rtl_logical_order.pdf; habibi_rot: pypdf:015-arabic/habibi-rotated.pdf; ThuluthFeatures: pdfjs:ThuluthFeatures.pdf; complex_ttf_font: pdfjs:complex_ttf_font.pdf
- cid_cff: pdfjs:cid_cff.pdf; rotation: pdfjs:rotation.pdf; reportlab_overlay: pypdf:013-reportlab-overlay/reportlab-overlay.pdf; pdfkit: pypdf:022-pdfkit/pdfkit.pdf
- Type3WordSpacing: pdfjs:Type3WordSpacing.pdf; issue18768_word_spaces: pdfjs:issue18768_word_spaces.pdf; ocr_graph: https://raw.githubusercontent.com/ocrmypdf/OCRmyPDF/main/tests/resources/graph_ocred.pdf; cropped_rotated: pypdf:027-cropped-rotated-scaled/cropped-rotated-scaled.pdf
- perf_structure_forms: pdfjs:perf_structure_forms.pdf; structure_form_xobject_mcid: pdfjs:structure_form_xobject_mcid.pdf; issue20504_skia (no text objects, not tested): pdfjs:issue20504_skia.pdf
