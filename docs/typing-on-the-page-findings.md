# Writing in a text box: system control (A) or our own drawing (B)

**Decision: B in all three apps.** Mac: NSTextInputClient. Linux: GtkIMMulticontext + GtkAccessibleText. Windows: IMM32 + UIA TextPattern.
Main reason: A divides lines elsewhere on every system, so text would jump when confirmed. B has one layout, so nothing can move.

Code: branch `initial-development-typing-trial` (never to merge), folder `trial/`. The raw output and the pictures are not kept.
Font Liberation Sans, 11 texts, zoom 50/100/133/200/400%. "Sweep": the same 11 pt paragraph (Italian, dates, slashes, e-mail, euro) in many box widths.

## Mac (run here, unseen: transparent window beyond the screens; methods called directly)

| | A: NSTextView | B: ours |
|---|---|---|
| Letters across, same line | 0.00 px with TextKit 1; up to 0.6 px at 100% and 2.4 at 400% with TextKit 2 | same layout, 0 by construction |
| Letter + combining accent (x + tilde) | 1 px at 100%, 4 px at 400% | 0 |
| Tabs | 2.7 px at 100%, 208 at 400%; 0 once the tab interval is set as ours | 0 |
| Down the page | paragraph: 2.3 px at 100%. Setting our line height made it worse (3.6; 13 at 400%) | 0 |
| Sweep, 340 widths | 35-36 wrap elsewhere at every zoom, 8 with another number of lines | 0 |
| Dead keys, accent replacing a letter, Japanese marked text | right | right, same text and ranges |
| Rich paste | plain with isRichText off, keeps CR LF and U+2028 | plain, ends of line made alike |
| Word movement | 68 stops each way | the same 68 |
| 1, 2, 3 clicks, drag | right | same ranges |
| Letters the font lacks | drawn with other fonts, as if they would be saved | listed in `missing`, not drawn |
| Turned 30 and 90 | works (frameRotation): drawing, clicks, rectangle for candidates | works |
| Accessibility | text, selection, lines, frames; caret line = NSNotFound | the same, caret line right |

## Linux (real keys and mouse with xdotool, Xvfb/X11, ibus + anthy, AT-SPI read by pyatspi)

| | A: GtkTextView | B: ours |
|---|---|---|
| Letters across, same line | 0.00-0.02 px (measured on a Pango layout with the same settings) | 0 |
| Word longer than the box | Pango adds a hyphen: 6.7 px at 100%, 27 at 400%, other division | 0 |
| Down | paragraph 2.9 px at 100%, 11.5 at 400% | 0 |
| Sweep, 340 widths | 59-60 wrap elsewhere, 6 with another number of lines | 0 |
| Box exactly as wide as its text | wraps at 133% in 6 of 7 one-line texts (rounding) | never |
| Dead keys, Japanese, candidates under the caret | right; candidates 4 px lower than ours | right |
| Letters the font lacks | Hebrew and emoji drawn with other fonts | listed, not drawn |
| Turned 30 and 90 | works (gsk transform), candidates near the caret | works |
| Accessibility | text, caret, selection, lines, EditableText; extents of a line gave only its first letter | text, caret, selection, lines, right extents, also turned; no EditableText |

Up with a selection: GTK starts from its start, ours from the caret.
The real control at 100% wrapped differently from Pango alone too; not explained (at 133, 200, 400% it agreed).

## Windows (GitHub machines, SendInput, UIA client; x64 = Server, ARM = Windows 11)

| | A: RichEdit | A: EDIT | B: ours, IMM32 |
|---|---|---|---|
| Letters across, same line, lines alike | 7.1 px at 133% (accents), 20.8 at 400% (paragraph); tabs more | 9.6 px at 100% (kerning); tabs more | 0 |
| Kerning | not applied, asking for it changed nothing | none | as saved |
| Sweep, 170 widths, at 50/100/133/200/400% | 167/118/75/114/61 wrap elsewhere | 166/142/114/135/101 | 0 |
| Dead keys (US International) | right | right | right |
| Japanese (Microsoft IME, x64) | right | not tried | right, candidates in the same place |
| Emoji panel (Win + .) | works | not tried | works, x64 and ARM; told as missing |
| Ctrl+Z after "ciao àñé" | takes away everything | takes away everything | one step |
| Turned | a child window cannot turn | cannot | works at 30 and 90 |
| UIA | text, caret, lines, words, rectangles | the same | the same (TextPattern2), also turned |

Double click: RichEdit takes the space after the word, ours does not. Control+Right goes to the start of the next word on Windows only: `WordStop`.
IMM32 was enough for all of this; a TSF text store was not needed and not built.

## Traps
1. **Composition of letters the font lacks is invisible in B** (only a caret over the list). They cannot be saved, but whoever writes must see them: draw the composition with a system font until confirmed, then say what is missing. Not built.
2. The first opening of the emoji panel on Windows took more than 9 s, with RichEdit too: Enter went to the box. A test must open it once first.
3. AT-SPI: tell only the part that changed, and keep the old text readable while "remove" is told.
4. Moving the caret from a screen reader on Linux needs `set_caret_position`, GTK 4.22 (the crate feature here is v4_20).
5. Windows: raise UIA events outside any borrow of the state; whoever listens asks for the text at once.
6. A control as wide as its text needs spare width, in every system.

## Work
Lines in the trial: shared Rust 477 (3 tests inside), Mac 168, Linux 484, Windows 543 + 304 for UIA. The apps' own part is keys, clicks, input method and accessibility.
Hard to test automatically: the accent popup, dictation, real input methods on the Mac, what a screen reader says aloud.

## Not tried
- Mac: a real input method, the accent popup, the emoji picker, dictation; the window was never key and VoiceOver's tree was read inside the process.
- Linux: Wayland, the emoji chooser, triple click, drag, rich paste (only plain text was on the clipboard), Orca itself.
- Windows: paste, triple click, drag, dictation, Narrator itself, RichEdit without a window (could turn), other scales than 100%. The Japanese input method never started on ARM, for A or B: nothing is known there.
- Chinese; undo of A on the Mac (without an event loop it joined every step, so it is not comparable).
