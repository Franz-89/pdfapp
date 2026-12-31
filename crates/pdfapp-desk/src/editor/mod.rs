//! The editor of the pages of a document, without its interface: this is the guide for who writes
//! the interface, on any system.
//!
//! An app has three things to do: **pass on** the pointer, the keys and the text; **paint** the
//! [`Frame`] it is given; **tell** the [`Event`]s. No rule is in the app: not what a press takes, nor
//! where a line wraps, nor what Escape does. Nor is any word: every label, tooltip, title and message comes
//! from here, in the language of the person. If something seems to be missing, it is to be added here, and not
//! in one app.
//!
//! # From the start to the end
//!
//! 1. Once, when the window opens: [`Desk::offer_editor`]. Without it the tool is not among those
//!    offered, for the apps that have no canvas.
//! 2. The person chooses the tool: [`Desk::choose`] with [`ToolId::Edit`]. From when the document has
//!    been read, [`Desk::editor`] gives the [`Editor`]. Before, it is `None`: show what every tool
//!    shows, with the advice of the desk (a signature that will no longer be valid, a password).
//! 3. Say how large the canvas is: [`Editor::set_screen`]. Again whenever it changes.
//! 4. **Commands** go through [`Desk::edit`]: `desk.edit(|editor| editor.press(pointer))`. They return at
//!    once. **Readings**, such as [`Editor::properties`], are asked of [`Desk::editor`] when needed:
//!    keep no copy of them.
//! 5. After every command, and after every [`Desk::pump`], look at [`Desk::take_changes`]. With
//!    [`Changes::EDITOR`]: ask for [`Editor::frame`], paint it, look at [`Editor::take_events`], and
//!    refresh what is around the pages: see "Around the pages". With [`Changes::QUESTION`] see "Leaving".
//! 6. To save, [`Desk::start`], as for every tool: the button is enabled by [`Desk::can_run`], and what is
//!    missing is in [`Desk::what_is_missing`]. Its key is S with ⌘ or Ctrl. The stage becomes
//!    [`Stage::Running`] and then [`Stage::Results`], with [`Desk::progress`], [`Desk::stop`] and
//!    [`Desk::summary`]; the editor stays there all the time and can be used. Show the progress in the place
//!    of the button, and the results in a strip above the pages, with the button of [`Desk::go_back`] to
//!    take it away. Saving again makes another file: [`Desk::can_run`] says when it can be done,
//!    also beside the results.
//!    A save asked for while a text just typed is still being added begins by itself after it.
//!
//! `examples/editor.rs` plays all of this without a window.
//!
//! # Leaving
//!
//! **There is one question, and the desk asks it.** Whatever the person does that would lose what they added
//! (closing the window, removing the document, undoing its addition at the tools, going on with the results in
//! another tool, dropping new files after another job) is not done: [`Desk::leave_question`] has something to
//! ask, with [`Changes::QUESTION`]. Show it as a dialog with its three buttons, the first being the usual one, and
//! answer with [`Desk::answer_leaving`]. The desk then saves if it has to, and does what was asked. When the
//! question is `None` again the dialog goes away. An app asks nothing by itself: it calls the command, such
//! as [`Desk::close`], and waits for [`DeskEvent::CanClose`]. Images still being read count as something to lose.
//!
//! The title of the window is [`Desk::title`], as always: here the name of the document and its pages. Ask it
//! again with [`Changes::EDITOR`]. [`Desk::has_unsaved_edits`] is only for the mark that each system puts
//! there, such as the dot of the Mac.
//! Going back to the tools loses nothing and asks nothing.
//!
//! # Coordinates
//!
//! | | Unit | Origin |
//! |---|---|---|
//! | the window | that of the system: points on the Mac, 96ths of an inch on Windows and Linux | the top left corner of the canvas, y down |
//! | a page | points, as the page is seen | its top left corner, y down |
//! | the box of a text | points, before it is turned | its top left corner |
//!
//! [`Screen`] says how many pixels are in a unit of the window, and how many units in a point at 100%.
//! [`View`] turns a point of the window in one of a page and back: nothing else does it, and an app has
//! no need to. All that an app gives and gets is in units of the window, but for the objects, which are
//! in points of the page and come with their matrix.
//!
//! # Painting
//!
//! For each [`PageFrame`], from the first: paint `place` white, cut by it, paint its `marks` in order.
//! Then, without the cut, [`Frame::over`]. Around the pages there is the background of the window.
//!
//! - [`Mark::Tile`]: the part `from` of a picture, stretched over `to`. A picture never changes: keep the
//!   texture made of it by [`Picture::id`], and let it go when no frame has had it for a while. Stretch
//!   it smoothly. The pixels are RGBA, not multiplied by their alpha.
//! - [`Mark::Object`]: paint [`Look::draws`], which are in points of the page, moved by `by`, with
//!   `to_window`. A look never changes either: keep its paths by [`Look::id`]. While something is dragged only
//!   `by` is different, so a frame costs nothing but the painting. A line that is being drawn by hand is many of
//!   them, and only the last ones are new at each movement. When it is transparent it is one, with a
//!   [`Draw::Group`] of many draws: paint only those that touch what has changed. For the letters of
//!   [`Draw::Glyphs`] see [`fonts`]; for the pixels of [`Draw::Image`], [`Editor::picture`].
//! - [`Mark::Multiply`]: with the multiply blend mode, over what is already there.
//! - A caret is one unit wide, in the colour of the text, and blinks as the system does.
//!
//! No line that is a [`Draw::Stroke`] is thinner than a pixel of the screen, because programs paint it so in the
//! saved file: the widths in the frame are already right for its zoom and for [`Screen::pixels`]. So the look
//! of an object with a thin line has another [`Look::id`] at another zoom. An outline that is a [`Draw::Fill`]
//! is paler when it is thin, here and in the saved file.
//!
//! What is over the pages is not in the saved file, and has the accent colour of the system:
//!
//! | | |
//! |---|---|
//! | [`Over::Outline`], [`Over::Around`] | a line one unit wide, already a little out of the object |
//! | [`Over::Handle`] | a white circle of 8 units, with a line of one unit and a half around it. The one of [`Handle::Rotate`](pdfapp_page::Handle::Rotate) is full of the accent colour |
//! | [`Over::Guide`] | a line one pixel wide |
//! | [`Over::Sweep`] | a line one unit wide, filled with 15% of the colour |
//! | [`Mark::SelectedText`] | the colour of the selected text of the system |
//! | [`Mark::Underline`] | one unit wide, in the colour of the text |
//!
//! The background around the pages is that of a document window of the system, darker than a sheet, and the
//! sheets have no shadow.
//!
//! [`Frame::changes_from`] says what to paint again. [`SheetState::Failed`] is a page that cannot be drawn:
//! write [`Editor::failed_page_text`] on it, with a button for [`Editor::try_page_again`].
//!
//! ## Through a bridge to another language
//!
//! A frame crosses the bridge at every movement, so only numbers cross: for a tile the [`Picture::id`], `from`,
//! `to` and whether it multiplies; for an object the [`Look::id`] and `by`; the rest as it is, which is short.
//! The bridge keeps the last frame. When the other side meets a number that it does not know, it asks for the
//! thing itself, once: [`Frame::picture`] for the pixels, [`Frame::look`] for the draws. It keeps what it made
//! of them for as long as some frame of the last two seconds had them. [`Editor::picture`] is asked for by the
//! number of the image and does not change either. Everything else (the menus, the panel, the list of the
//! objects) crosses only when it is shown again, and never while something is dragged:
//! [`Editor::is_dragging`] says so.
//!
//! For the small pictures of the pages beside the canvas there is [`Desk::want_previews`] with
//! [`Editor::file`]; paint [`Editor::marks_on_at`] over them, with how many pixels a point of the page is there.
//! When [`Editor::is_outdated`] they stay those of the document that is being edited, as the pages: one that was
//! not ready by then is a plain sheet, as [`Desk::has_preview_failed`] says.
//!
//! # The pointer
//!
//! [`Editor::press`], [`Editor::moved`] and [`Editor::release`], with where it is in the window, also out of the canvas,
//! the keys held, and for a press the clicks as the system counts them. Movements are to be passed on
//! only while it is pressed; for the shape of the pointer ask [`Editor::cursor`] at any movement. When the
//! system takes the pointer away, or the window loses the focus: [`Editor::give_up`]. While it is
//! pressed, at every frame, scroll by [`Editor::drag_scroll_in`] the time since the last one: it is zero when
//! there is no need. (It is what [`Editor::drag_scroll`] gives for a screen of 60 frames in a second.)
//!
//! A system can put together many movements between two frames, and a line drawn quickly by hand would lose
//! its shape. Ask it for all of them and pass them on with [`Editor::moved_through`], in order, the last one
//! being where the pointer is. On the Mac `NSEvent.isMouseCoalescingEnabled = false` while a line is drawn gives
//! them one by one; on Windows it is `GetPointerInfoHistory`, or `GetMouseMovePointsEx` for the mouse; in GTK
//! `gtk_gesture_stylus_get_backlog` for a pen, and `gdk_event_get_history` for the rest. Several calls of [`Editor::moved`] before a
//! frame are as good, only a little slower.
//!
//! The wheel and two fingers: [`Editor::scroll_by`]; with ⌘ or Ctrl, or a pinch, [`Editor::zoom_by`] around the
//! pointer. For a wheel [`Editor::wheel`] does all of it. A double tap of two fingers on the trackpad of
//! a Mac is [`Editor::smart_zoom`]. A bar that scrolls has [`View::content`] and
//! [`View::scroll`]. While [`View::fit`] is something the pages stay in the middle across: there is no bar below.
//! Going clearly sideways on a page wider than the window ends the fit.
//!
//! What is dragged or made stays on the page where it began. When the pointer goes out of the page it is as if it
//! were at the nearest point of its edge, and [`Editor::drag_scroll_in`] does not go beyond the page. A line drawn
//! by hand can leave the page, which cuts it. An object that is moved keeps a part on its page.
//!
//! - The right button, or a long press of a finger, is [`Editor::open_menu`] with the point, and the key of the
//!   menus the same without a point: show the entries it gives. [`Editor::press`] is not called.
//! - A pen, and one finger, do what the main button does. Two fingers scroll and zoom; when the second comes,
//!   [`Editor::give_up`].
//! - One finger that taps twice on a screen, on every system: when the second tap comes ask
//!   [`Editor::double_tap`]. If it says true it has zoomed, and that tap is over: do not pass it on. If it says
//!   false the tap means something else, and is an [`Editor::press`] with two clicks and its release.
//! - Files dropped on the pages: images to [`Editor::drop_images`] with the point; everything else to
//!   [`Desk::add`], which says what it does not take. While one image is held over the pages ask
//!   [`Editor::drop_target`] at each movement: what it gives will be replaced by it, and is to be marked.
//!
//! # The keys and the text
//!
//! While nothing is being written every key goes to [`Editor::key`], which knows the shortcuts of each
//! system and says when a key is for somebody else. With nothing selected the arrows, the space bar, Page
//! Up and Down, Home and End scroll: an app does not scroll by itself. The commands of the menus go to
//! [`Editor::run`]. On the Mac the menu bar takes the keys with ⌘ first: they are in [`Item::shortcut`].
//!
//! While [`Editor::is_writing`]:
//!
//! | What comes | On the Mac (`NSTextInputClient`) | On Windows | On GTK |
//! |---|---|---|---|
//! | a key | to `interpretKeyEvents`, after the shortcuts with ⌘ | `WM_KEYDOWN` to [`Editor::key`] | to the input method first, then to [`Editor::key`] |
//! | letters | `insertText` | `WM_CHAR`, `GCS_RESULTSTR` | `commit` |
//! | ... go to | [`Editor::replace_text`], with the range when it is not `NSNotFound` | [`Editor::type_text`] | [`Editor::type_text`] |
//! | a composition | `setMarkedText` | `GCS_COMPSTR` | `preedit-changed` |
//! | ... goes to | [`Editor::compose`], with the range | [`Editor::compose`] | [`Editor::compose`] |
//! | a command of the text | `doCommandBySelector`: [`Editor::go`], [`Editor::delete_to`], [`Editor::run`] | is a key | is a key |
//! | delete around the caret | | | `delete-surrounding`: [`Editor::replace_text`] with an empty text |
//! | where the caret is | [`Editor::text_quads`] | the same | the same |
//!
//! The Mac and Windows count the places in UTF-16: [`Typing::to_utf16`] and [`Typing::from_utf16`] of
//! [`Editor::typing`], and [`Counted`] for a text that is not there yet, such as that of a composition.
//!
//! **One rule: after every call, when [`Editor::must_finish_input_method`] is true, tell the input method to
//! finish, then call [`Editor::input_method_finished`].** It is true also when the text is no longer being
//! written, because of a click elsewhere. How to tell it on each system, and why, is in the documentation of
//! `pdfapp_page`, under "A command during a composition".
//!
//! When the window loses the focus: [`Editor::confirm`], and the rule. The text goes on being written.
//!
//! The zoom of the keys and of the menus is around the caret, which stays in sight. That of the wheel and of the
//! fingers is around the pointer.
//!
//! A text can have a hundred thousand letters, and all of it must not be done again at each of them:
//!
//! - A text being written is a [`Mark::Object`] for each line in the window, and a letter changes one or two of
//!   them: make their paths once, by [`Look::id`]. [`Frame::changes_from`] says where to paint.
//! - Do not ask for [`Typing::text`], for the places in UTF-16 or for [`Editor::objects`] after every letter. The
//!   selection and the composition are enough to know what to tell the system, and the text is for when the
//!   system asks for it: keep it until the next change. Tell a screen reader that the value has changed, once,
//!   and not what it is.
//! - The small pictures beside the canvas can wait: once a letter has not come for half a second.
//!
//! [`Editor::warning`] is a line to show for as long as it is there, until the text changes, near it: characters that the
//! fonts do not have and were left out, or a text that is full.
//!
//! # Around the pages
//!
//! All of it is asked again with every [`Changes::EDITOR`], but not while [`Editor::is_dragging`]; menus, when
//! they are opened.
//!
//! - **The bar above**: [`Editor::tools`], in groups; then undo and redo, with [`Editor::item`]; then the button
//!   that saves. The tooltip of a tool is its `hint`.
//! - **The menus**: [`Editor::menus`]. Every [`Item`] has its words, its key, whether it is enabled and checked.
//!   Choosing it is [`Editor::run`].
//! - **The panel on the right**: [`Editor::panel`] has the title, the notes, the fields with their kind of control,
//!   values and limits, and the buttons. A field is changed with [`Editor::change`], also many times while a
//!   colour is being chosen or a slider moves: it is one step of undo. What is typed for a number goes to
//!   [`Editor::typed_number`] when the person presses Enter or leaves the field. A field without one value
//!   shows [`Panel::mixed`]. The list of the usual numbers is [`Number::usual_words`]. After a change with a button the focus goes back to the pages; from a field that
//!   is typed in, with Enter.
//! - **The zoom**, below on the right: [`Command::ZoomOut`], a button with [`Editor::zoom_words`] that opens
//!   [`Editor::zoom_menu`], [`Command::ZoomIn`].
//! - **The pages on the left**: the small pictures, 140 units wide; a click is [`Editor::go_to`]. Below them
//!   [`Editor::page_words`]; a click on it makes a field of it, for [`Editor::go_to_typed`].
//! - [`Editor::warning`] is among the notes of the panel; while a text is written show it below the text too.
//! - [`Event::Tell`] is a passing message, over the bottom of the pages for six seconds, one at a time.
//!
//! When the window is narrow the panel goes first, below 900 units, and then the small pictures, below 700; each
//! with a button to show it over the pages.
//!
//! # What was already on the page
//!
//! The lines of text and the images of the document can be changed too, and an app has nothing to do for it:
//! the same presses, keys, commands, controls of the panel and marks of a frame are for them. A click on a line
//! writes in it, and [`Editor::is_writing`] is true as for a text that was added; its letters may have to come
//! from the engine first, a tenth of a second at most. Enter ends the writing there. For
//! [`Command::ReplaceImage`] there is [`Event::ChooseImages`], answered as always.
//!
//! What is being moved or written is a [`Mark::Object`] over the page, and goes back into the page when the
//! engine has drawn it there. Its [`Look`] can have a [`Draw::Image`] whose number is not one of the images
//! that were added: [`Editor::picture`] knows it too.
//!
//! # The clipboard
//!
//! [`Editor::run`] and [`Editor::key`] answer [`Answer::Copy`], [`Answer::Cut`] or [`Answer::Paste`]: the
//! clipboard is of the app, which then does what follows.
//!
//! - Images are given as files or as bytes. Pasted or chosen: [`Editor::add_images`],
//!   [`Editor::add_image_bytes`]. Dropped: [`Editor::drop_images`], [`Editor::drop_image_bytes`]. They are read in the background. [`Desk::add`] does the same with files dropped
//!   anywhere on the window. The photos of an iPhone need a [`PhotoConverter`].
//! - Copy: [`Editor::copy_text`] while writing, otherwise [`Editor::copy`]. Put [`Clip::to_bytes`] in the clipboard
//!   with the type [`Clip::TYPE`], and [`Clip::text`] as text; with images it reads their files, so do it away
//!   from the thread of the interface, or keep the clip and make the bytes only when they are asked for.
//!   [`Clip::png`] and [`Clip::picture`] are for a program that takes only a picture.
//! - An image of the document has to come from the engine, in some hundredths of a second. Then [`Editor::copy`]
//!   and [`Editor::begin_cut`] give nothing, which is no fault, and [`Event::Answer`] says when to do the same
//!   again.
//! - Cut, in two halves, because another program can keep the clipboard busy: [`Editor::begin_cut`] gives what
//!   to copy, with [`Cut::clip`] or [`Cut::text`], and takes nothing away; when it is in the clipboard,
//!   [`Editor::finish_cut`] takes it away, in one step of undo. While letters are being composed with an input
//!   method it waits for their end. If the clipboard is busy, for a copy too, try
//!   again for a short while, about half a second; then show the text `app.editor.cannot-copy`, and do not
//!   finish the cut. [`Editor::cut`] is the old way, which did not know whether the copy went well: do not use it.
//! - Paste, in this order: our own objects with [`Editor::paste`] or [`Editor::paste_bytes`], unless a text is
//!   being written; then an image, with the same exception; then a text, with [`Editor::paste_text`].
//!
//! # The signature
//!
//! [`Event::MakeSignature`]: show a sheet of 480 by 180 units where to sign, with [`Editor::signing_words`].
//! Paint [`Signing::looks`], and keep their paths by [`Look::id`]: at a movement only the last ones are new.
//! [`Signing`] has the lines; [`Editor::sign_with`] takes it, or an image, and puts it on the page. The button to
//! sign is enabled when there is a line. From then on a click with the tool puts the same one; the panel has the
//! buttons for another and to delete the one kept, [`Command::NewSignature`] and [`Command::ForgetSignature`].
//! Above them show the signature itself: [`Editor::signature_look`].
//!
//! A new signature takes the place of the one before in every way. With the box to remember it, it is the one
//! that will be there the next time; without, nothing is kept and the file of the one kept before is deleted.
//! [`SigningWords::kept`] says so: show it under the box also while the box is off.
//!
//! # Without seeing the screen, and without the pointer
//!
//! [`Editor::objects`] is the list of what was added, and of the lines and images of the document in the pages in
//! sight, with a name, a place in the window and a state, in the
//! order in which it is read. Make of each an element of the accessibility of the system, inside that of its
//! page, whose action to focus is [`Editor::focus`]. Tell each [`Event::Say`] as an announcement, and do not
//! write it. The text being written is a text field: [`Editor::typing`] has its text, selection, lines and
//! parts, [`Editor::text_quads`] where they are, [`Editor::text_at`] what is under a point.
//!
//! Everything can be done with the keys: a tool and [`Command::Insert`] put something in the middle of what
//! is in sight, Tab goes from an object to the next, the arrows move, with ⌘ or Ctrl they resize, with Alt
//! they turn, Enter writes in a text.
//!
//! After what was added Tab goes to the lines and images of the document on the page in sight, and
//! [`Command::OtherKind`] goes from one kind to the other. After the last one Tab is [`Answer::Ignored`], and so is Shift+Tab before the first: the focus goes on
//! to the panel, or to what is before the canvas. The object stays selected, so the panel is about it and its
//! colours and buttons can be reached. Coming back, from either side, is of the window: the key that brings
//! the focus to the canvas is not given to the editor, and the app selects nothing by itself. So the focus is
//! on the same object, if it is still there, and only the next Tab or Shift+Tab goes to the one after or
//! before. Escape is what deselects.
//!
//! [`Desk::editor_shortcuts`] is the list of all the keys, for the window of the shortcuts of the app, and
//! [`Desk::editor_shortcuts_of`] for one that has only some of the tools yet.
//!
//! On some keyboards, such as the French one, the row of the digits writes them only with Shift. Ctrl or ⌘ with
//! 0, 1 or 2 works with Shift too. An app that knows the place of a key gives both, the character and the digit
//! of its place, to [`Editor::key_at`], for the keys of that row.
//!
//! With Alt, the left and right arrows turn what is selected, as in other programs that draw. On Windows and
//! Linux the same keys go back, but never while the focus is on the pages: with nothing selected they do
//! nothing there, and the answer is [`Answer::Done`]. So give the keys to the editor before looking at those of the
//! window, and going back is Alt+← from everywhere else, or the button. On the Mac going back is ⌘[.
//!
//! # When something goes wrong
//!
//! - The worker dies, or a job fails: what was added is here and not there. Nothing to do.
//! - The document changes on the disk: [`Editor::is_outdated`]. Nothing is drawn or saved until the person
//!   accepts the new one: show [`Editor::outdated_text`] and a button for [`Desk::accept_new_document`]
//!   (`app.editor.outdated.accept`). It may end by itself, when the file was only away for a moment and is the
//!   same one again.
//! - The new document has fewer pages: what was on those that are gone is still here, it is told, and
//!   [`Editor::lost_text`] is among the notes of the panel with the button of [`Command::BringBack`], which puts
//!   it on the last page. Until then it is not saved, and leaving the document asks.
//! - An image arrives while the person is writing or dragging: it goes on its page, and nothing else changes.
//!   It is selected only when nothing was touched since it was asked for, and moving the pages is touching:
//!   nobody is taken back to where they were. For one that is pasted that is since
//!   [`Answer::Paste`], so the app can look in the clipboard away from the thread of the interface. Many arrive
//!   in the order in which they were asked for, each with its step of undo.
//! - A highlight is made before the words of its page have come: it is what was drawn, or a band as high as a
//!   line when the hand went straight, and it follows the words if they come within three seconds from the
//!   release. It stays as it is seen from when the person selects it, undoes it or saves, also when the saving is
//!   then stopped or fails: nothing that a person has put changes by itself later.
//! - Something is under a form field or an annotation, which every program draws over it: it is told once
//!   with [`Event::Tell`], and [`ObjectView::is_covered`] says it for as long as it is so.
//!
//! # Inside
//!
//! `view` is where the pages are; `tiles` their pictures; `sets` with which changes they are drawn; `state` what
//! is on the pages, with cheap copies for undo; `existing` what was already there and is changed, and `hand` how it is seen meanwhile; `acting` the pointer; `commands` and `keys` the rest of what a person does; `writing` the text;
//! `adding`, `images` and `signature` what comes from outside; `looks` and `painting` make the frame; `work` is what
//! is asked of the background. Until the pointer is released nothing of `state` changes: what is seen
//! meanwhile is in the action that is going on, and giving it up is forgetting it.
//!
//! [`Desk::offer_editor`]: crate::Desk::offer_editor
//! [`Desk::editor_shortcuts`]: crate::Desk::editor_shortcuts
//! [`Desk::editor_shortcuts_of`]: crate::Desk::editor_shortcuts_of
//! [`Desk::choose`]: crate::Desk::choose
//! [`Desk::editor`]: crate::Desk::editor
//! [`Desk::edit`]: crate::Desk::edit
//! [`Desk::pump`]: crate::Desk::pump
//! [`Desk::take_changes`]: crate::Desk::take_changes
//! [`Desk::start`]: crate::Desk::start
//! [`Desk::can_run`]: crate::Desk::can_run
//! [`Desk::what_is_missing`]: crate::Desk::what_is_missing
//! [`Desk::progress`]: crate::Desk::progress
//! [`Desk::stop`]: crate::Desk::stop
//! [`Desk::summary`]: crate::Desk::summary
//! [`Desk::go_back`]: crate::Desk::go_back
//! [`Desk::add`]: crate::Desk::add
//! [`Desk::has_unsaved_edits`]: crate::Desk::has_unsaved_edits
//! [`Desk::want_previews`]: crate::Desk::want_previews
//! [`Desk::has_preview_failed`]: crate::Desk::has_preview_failed
//! [`Desk::accept_new_document`]: crate::Desk::accept_new_document
//! [`Changes::EDITOR`]: crate::Changes::EDITOR
//! [`Stage::Running`]: crate::Stage::Running
//! [`Stage::Results`]: crate::Stage::Results
//! [`PhotoConverter`]: crate::PhotoConverter
//! [`ToolId::Edit`]: pdfapp_core::ToolId::Edit
//! [`Draw::Glyphs`]: pdfapp_page::Draw::Glyphs
//! [`Draw::Stroke`]: pdfapp_page::Draw::Stroke
//! [`Draw::Fill`]: pdfapp_page::Draw::Fill
//! [`Draw::Group`]: pdfapp_page::Draw::Group
//! [`Draw::Image`]: pdfapp_page::Draw::Image
//! [`Typing::to_utf16`]: pdfapp_page::Typing::to_utf16
//! [`Typing::text`]: pdfapp_page::Typing::text
//! [`Typing::from_utf16`]: pdfapp_page::Typing::from_utf16
//! [`Desk::leave_question`]: crate::Desk::leave_question
//! [`Desk::answer_leaving`]: crate::Desk::answer_leaving
//! [`Desk::close`]: crate::Desk::close
//! [`Desk::title`]: crate::Desk::title
//! [`Changes::QUESTION`]: crate::Changes::QUESTION
//! [`DeskEvent::CanClose`]: crate::DeskEvent::CanClose
//! [`Counted`]: pdfapp_page::Counted

mod acting;
mod adding;
mod commands;
mod copying;
mod drawing;
mod existing;
mod figures;
mod frame;
mod hand;
mod images;
mod keys;
mod lines;
mod looks;
mod offers;
mod painting;
mod refusing;
mod sets;
mod signature;
mod state;
mod styles;
mod tiles;
mod told;
mod view;
mod words;
mod work;
mod writing;
mod written;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use pdfapp_core::{Lang, PageLayers, PageSize, PageText, Stamp};
use pdfapp_page::{
    Content, EditList, Fonts, ImageRef, MAX_CHANGES, MAX_CONTENT, MAX_OBJECTS, Object, ObjectId,
    PageKey, PictureChange, PieceId, Pieces, Placement, Point, Rect, Size, To,
};

pub use acting::{Cursor, Pointer};
pub use adding::Cut;
pub use commands::{Command, Order};
pub(crate) use copying::as_image;
pub(crate) use figures::Wish;
pub use frame::{Damage, Frame, HANDLE_REACH, Letters, Mark, Over, PageFrame, SheetState};
pub use images::Clip;
pub(crate) use keys::key_groups;
pub use keys::{Answer, Key, KeyGroup, KeyRow, Modifiers, Shortcut, System};
pub use looks::Look;
pub use offers::{
    Choice, ColorChoice, ContextMenu, Control, Entry, Field, Item, Menu, Number, Panel, Property,
    ToolGroup, ToolItem,
};
pub use signature::{SignatureSource, Signing, SigningWords};
pub use styles::{Change, Properties, Shared};
pub use tiles::{Picture, Tile};
pub use view::{Fit, Screen, View};
pub use words::{ObjectKind, ObjectView};

pub(crate) use images::{Image, write_private};
use images::{numbered, with_only_used};
pub(crate) use styles::Styles;
pub(crate) use tiles::simplified;
use work::Asked;
use work::{Arrival, Loaded, Moment};
pub(crate) use work::{Lost, Work};

use crate::FileId;
use crate::history::History;
use crate::words::text;
use acting::{Action, Early, EarlyClick};
use copying::Copying;
use figures::Figures;
use hand::{Hand, LastLooks};
use looks::Looks;
use refusing::{Foreseen, Judged, Small};
use sets::Sets;
use state::State;
use tiles::Tiles;
use told::Events;
use writing::{EarlyWriting, Writing};

/// The fonts of the texts, for the shapes of their letters: see [`Fonts::outline`].
pub fn fonts() -> &'static Fonts {
    static FONTS: Fonts = Fonts::new();
    &FONTS
}

/// What a press of the pointer on a page does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tool {
    #[default]
    Select,
    Text,
    Image,
    Highlight,
    Rectangle,
    Ellipse,
    Line,
    Arrow,
    /// Lines drawn by hand.
    Ink,
    Signature,
}

impl Tool {
    /// In the order in which to show them.
    pub const ALL: [Tool; 10] = [
        Tool::Select,
        Tool::Text,
        Tool::Image,
        Tool::Highlight,
        Tool::Rectangle,
        Tool::Ellipse,
        Tool::Line,
        Tool::Arrow,
        Tool::Ink,
        Tool::Signature,
    ];

    /// The key of the text with its name.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Select => "app.editor.tool.select",
            Tool::Text => "app.editor.tool.text",
            Tool::Image => "app.editor.tool.image",
            Tool::Highlight => "app.editor.tool.highlight",
            Tool::Rectangle => "app.editor.tool.rectangle",
            Tool::Ellipse => "app.editor.tool.ellipse",
            Tool::Line => "app.editor.tool.line",
            Tool::Arrow => "app.editor.tool.arrow",
            Tool::Ink => "app.editor.tool.ink",
            Tool::Signature => "app.editor.tool.signature",
        }
    }

    /// Many are made one after the other: the others go back to [`Tool::Select`] after each.
    fn stays(self) -> bool {
        matches!(self, Tool::Highlight | Tool::Ink)
    }
}

/// What the app must do or tell, once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// For who listens to a screen reader, and only for them: tell it as an announcement.
    Say(String),
    /// For everybody: a passing message.
    Tell(String),
    /// Ask for the images, and give them to [`Editor::add_images`] without a point. They can be to add, or
    /// for [`Command::ReplaceImage`]: the editor knows.
    ChooseImages,
    /// There is no signature yet: show where to make one, and give it to
    /// [`Editor::sign_with`].
    MakeSignature,
    /// The answer to a command that had to wait: do with it what you do with that of [`Editor::run`]. It is
    /// [`Answer::Copy`] or [`Answer::Cut`].
    Answer(Answer),
}

/// Which changes go together in one step of undo, when nothing else is done between them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Merge {
    #[default]
    Never,
    Nudge,
    Grow,
    Turn,
    Style(u8),
}

/// What the engine has said of the pages.
#[derive(Default)]
struct Known {
    layers: Asked<PageLayers>,
    texts: Asked<Arc<PageText>>,
    pieces: Asked<Arc<Pieces>>,
    /// The form fields and annotations of the whole document, as if of its first page.
    above: Asked<HashMap<u32, Vec<Rect>>>,
}

/// A document being edited. See the [module](self) for how an app uses it.
pub struct Editor {
    lang: Lang,
    system: System,
    file: FileId,
    /// Tells it from another opened later.
    number: u64,
    /// Of the file: see `Item::version`.
    version: u32,
    pub(crate) stamp: Option<Stamp>,
    is_outdated: bool,
    /// Nothing is asked of the engine: the file cannot be read for a moment.
    is_held: bool,
    /// Grows when the document is opened again: answers about the one before are of no use.
    edition: u64,

    view: View,
    /// The app has said how large the window is.
    has_screen: bool,
    tiles: Tiles,
    sets: Sets,
    /// The set with which each page could not be drawn, when it was told.
    told_undrawn: HashMap<u32, sets::SetId>,
    known: Known,
    is_planned: bool,
    /// The zoom has just changed, and may change again at once.
    is_settling: bool,
    settles: u64,
    /// Counts the movements of the view.
    moves: u64,
    /// The movement at which it was decided to let go of some pictures after a while.
    tidies: Option<u64>,
    /// It will be looked at whether something takes long: once for all that is going on.
    is_looking_at_time: bool,
    /// Counts the pauses before asking again for what was lost.
    pauses: u64,

    state: State,
    history: History<State>,
    merge: Merge,
    revisions: u64,
    saved: u64,
    next_id: u64,

    tool: Tool,
    styles: Styles,
    action: Action,
    pointer: Option<Pointer>,
    /// Since it was pressed it has been away from the edges of the window.
    has_been_inside: bool,
    writing: Option<Writing>,
    /// A line of the document to write in as soon as its letters are known.
    waiting_for_letters: Option<EarlyWriting>,
    /// Those that were left before that, with something typed in them.
    left_early: Vec<EarlyWriting>,
    /// How many times such a text could not be written.
    lost_texts: u32,
    /// What is being written now is one of those, and not what the person sees.
    is_writing_aside: bool,
    /// What is being changed of the original pages, and what is on its way to its new place.
    hands: Vec<Hand>,
    figures: Figures,
    last_looks: LastLooks,
    /// Counts the waits for another key: see [`hand::Phase::Restless`].
    waits: u64,
    judged: Judged,
    foreseen: Foreseen,
    /// The pages beside the canvas, how large they are drawn there, and those drawn with their changes.
    small_wanted: Vec<u32>,
    small_pixels: u32,
    small: HashMap<u32, Small>,
    is_drawing_small: bool,
    /// The changes about which the small pictures have waited long enough.
    small_due: u64,
    /// Those that are different from the last time the desk asked.
    small_news: Vec<u32>,
    images: Vec<Arc<Image>>,
    /// How many are being read.
    loading: usize,
    /// The number of the next one to be asked for, and that of the next one to be put on its page.
    asked: u64,
    arrives: u64,
    /// Those that have been read before one asked for earlier.
    early_arrivals: HashMap<u64, (Loaded, Arrival)>,
    /// Counts what the person does: presses, keys, commands, tools, words, and moving the pages.
    touches: u64,
    /// When the person asked to paste. The app looks in the clipboard away from the thread of the
    /// interface, and may bring what it finds later.
    pasting: Option<Moment>,
    /// The image of the document in the place of which goes the one that the app was asked for.
    replacing: Option<(PieceId, Moment)>,
    /// An image of the document that is being copied.
    copying: Option<Copying>,
    /// The last selected of what was added, and of what is in the document.
    last_object: Option<ObjectId>,
    last_piece: Option<PieceId>,
    /// A cut of a part of the text that waits for the end of what is being composed.
    cutting: Option<Cut>,
    /// The highlights that will follow the words of their page when they come.
    waiting_for_words: Vec<Early>,
    /// A click on a page whose pieces were not known yet.
    waiting_for_pieces: Option<EarlyClick>,
    /// Counts the early highlights.
    early: u64,
    signature: Option<Clip>,

    looks: Looks,
    told_covered: HashSet<ObjectId>,
    warning: Option<String>,
    /// A new text taken back to nothing, which redo brings back, and how many steps of the history
    /// were undone at that moment.
    dropped: Option<(usize, Writing)>,
    /// Grows with every other selection.
    selections: u64,
    has_unfinished_input: bool,
    orders: VecDeque<Work>,
    events: Events,
    is_changed: bool,
}

/// How long after the last change the small pictures are drawn again.
const SMALL_WAITS: std::time::Duration = std::time::Duration::from_millis(500);

/// More steps than anybody goes back.
const MOST_STEPS: usize = 1000;

/// What of an object stays on the page, to take it again, in points.
const KEPT_ON_PAGE: f64 = 10.0;

impl Editor {
    pub(crate) fn new(
        lang: Lang,
        file: FileId,
        number: u64,
        version: u32,
        stamp: Option<Stamp>,
        pages: &[PageSize],
    ) -> Editor {
        Editor {
            lang,
            system: System::of_this_program(),
            file,
            number,
            version,
            stamp,
            is_outdated: false,
            is_held: false,
            edition: 0,
            view: View::new(pages),
            has_screen: false,
            tiles: Tiles::default(),
            sets: Sets::default(),
            told_undrawn: HashMap::new(),
            known: Known::default(),
            is_planned: false,
            is_settling: false,
            settles: 0,
            moves: 0,
            tidies: None,
            is_looking_at_time: false,
            pauses: 0,
            state: State::default(),
            history: History::default(),
            merge: Merge::Never,
            revisions: 0,
            saved: 0,
            next_id: 1,
            tool: Tool::Select,
            styles: Styles::default(),
            action: Action::None,
            pointer: None,
            has_been_inside: false,
            writing: None,
            waiting_for_letters: None,
            left_early: Vec::new(),
            lost_texts: 0,
            is_writing_aside: false,
            hands: Vec::new(),
            figures: Figures::default(),
            last_looks: LastLooks::default(),
            waits: 0,
            judged: Judged::default(),
            foreseen: Foreseen::default(),
            small_wanted: Vec::new(),
            small_pixels: 0,
            small: HashMap::new(),
            is_drawing_small: false,
            small_due: 0,
            small_news: Vec::new(),
            images: Vec::new(),
            loading: 0,
            asked: 0,
            arrives: 0,
            early_arrivals: HashMap::new(),
            touches: 0,
            pasting: None,
            replacing: None,
            copying: None,
            last_object: None,
            last_piece: None,
            cutting: None,
            waiting_for_words: Vec::new(),
            waiting_for_pieces: None,
            early: 0,
            signature: None,
            looks: Looks::default(),
            told_covered: HashSet::new(),
            warning: None,
            dropped: None,
            selections: 0,
            has_unfinished_input: false,
            orders: VecDeque::new(),
            events: Events::default(),
            is_changed: true,
        }
    }

    // ------------------------------------------------------------------------------ the document

    /// The file it is about, for [`Desk::file`](crate::Desk::file) and for the small pictures of the
    /// pages, with [`Desk::want_previews`](crate::Desk::want_previews).
    pub fn file(&self) -> FileId {
        self.file
    }

    pub fn page_count(&self) -> usize {
        self.view.page_count()
    }

    pub(crate) fn number(&self) -> u64 {
        self.number
    }

    pub(crate) fn version(&self) -> u32 {
        self.version
    }

    fn text(&self, key: &str, values: &[&str]) -> String {
        text(self.lang, key, values)
    }

    /// There is something that no saved file has. The question before losing it is of the desk.
    pub fn is_unsaved(&self) -> bool {
        self.has_new() || self.lost() > 0
    }

    /// There is something on the pages that there are that no saved file has.
    pub(crate) fn has_new(&self) -> bool {
        let is_saved = self.is_as_saved();
        (!is_saved && !self.is_empty()) || self.is_writing_something()
    }

    /// Nothing has been added to the pages that there are: there is nothing to save.
    pub fn is_empty(&self) -> bool {
        let mut edited = self.state.edited_pages();
        let is_changed = |page: PageKey| !self.good_edits(page).is_empty();
        let has_edits = edited.any(|page| self.is_there(page) && is_changed(page));
        let has_added = self.state.pages().any(|page| self.is_there(page));
        !has_added && !has_edits && !self.is_writing_something()
    }

    /// Nothing at all, not even something that undo could bring back.
    pub(crate) fn has_nothing(&self) -> bool {
        self.state.is_empty() && self.writing.is_none()
    }

    fn is_there(&self, page: PageKey) -> bool {
        (page.0 as usize) < self.page_count()
    }

    /// How many objects are on pages that the document no longer has.
    pub(crate) fn lost(&self) -> usize {
        let pages = self.state.pages().filter(|&page| !self.is_there(page));
        pages.map(|page| self.state.on(page).len()).sum()
    }

    /// What to say of the objects on pages that the document no longer has, because it changed on the
    /// disk: they are not seen and not saved, and [`Command::BringBack`] puts them on the last page.
    /// It is among the notes of the panel too.
    pub fn lost_text(&self) -> Option<String> {
        let lost = self.lost();
        (lost > 0).then(|| crate::words::counted(self.lang, "app.editor.lost", lost))
    }

    pub(crate) fn tell_lost(&mut self) {
        if let Some(words) = self.lost_text() {
            self.tell(words);
        }
    }

    /// Something is being dragged or drawn: only the frame has to follow.
    pub fn is_dragging(&self) -> bool {
        self.action.is_going_on()
    }

    /// Something is still to be added: images are being read, or a line is not ready yet for what was typed in
    /// it. A save waits for it.
    pub fn is_loading(&self) -> bool {
        self.loading > 0 || self.has_early_text()
    }

    /// Only a text just typed is still to be added, and no image: a save can be asked for, and is done after it.
    pub(crate) fn waits_for_text(&self) -> bool {
        self.loading == 0 && self.has_early_text()
    }

    /// How many texts could not be added. It says whether one was lost since.
    pub(crate) fn lost_texts(&self) -> u32 {
        self.lost_texts
    }

    /// What it waits for, in words.
    pub fn loading_text(&self) -> Option<String> {
        let words = if self.loading > 0 {
            "app.editor.loading"
        } else {
            "app.editor.adding-text"
        };
        self.is_loading().then(|| self.text(words, &[]))
    }

    /// The document has changed on the disk since it was opened. What was added is still here, and
    /// is not saved in a document that is another one: see
    /// [`Desk::accept_new_document`](crate::Desk::accept_new_document).
    pub fn is_outdated(&self) -> bool {
        self.is_outdated
    }

    /// What is written beside the pages when [`Editor::is_outdated`].
    pub fn outdated_text(&self) -> String {
        self.text("app.editor.outdated", &[])
    }

    /// What to write on a page with [`SheetState::Failed`].
    pub fn failed_page_text(&self) -> String {
        self.text("app.editor.failed-page", &[])
    }

    /// A message to show for as long as it is so, such as the characters that cannot be written.
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    /// What the app must do or tell, once. To look at together with the changes of the desk.
    pub fn take_events(&mut self) -> Vec<Event> {
        self.events.take()
    }

    fn say(&mut self, words: String) {
        self.events.add(Event::Say(words));
    }

    fn tell(&mut self, words: String) {
        self.events.add(Event::Tell(words));
    }

    /// Something is to be painted again.
    fn changed(&mut self) {
        self.is_changed = true;
    }

    pub(crate) fn take_changed(&mut self) -> bool {
        let has_events = self.events.take_new();
        std::mem::take(&mut self.is_changed) || has_events
    }

    /// What was being done with the pointer is given up, and a text being written is on its page.
    pub(crate) fn finish(&mut self) {
        self.give_up_action();
        self.finish_writing();
    }

    pub(crate) fn dress(&mut self, styles: Styles) {
        self.styles = styles;
    }

    pub(crate) fn styles(&self) -> &Styles {
        &self.styles
    }

    /// The document is closed: removing its images waits for the disk.
    pub(crate) fn into_images(self) -> Vec<Arc<Image>> {
        self.images
    }

    /// The list to save, and the images it uses, in order.
    pub(crate) fn to_save(&self) -> (EditList, Vec<Arc<Image>>) {
        let there = self.state.all().filter(|object| self.is_there(object.page));
        let objects = there.map(|object| (**object).clone()).collect();
        let (objects, mut images) = with_only_used(objects, |image| self.image(image).cloned());
        let edited = self.state.edited_pages();
        let mut changes = Vec::new();
        for page in edited.filter(|page| self.is_there(*page)) {
            let edits = self.good_edits(page);
            changes.extend(edits.values().map(|edited| edited.change.clone()));
        }
        for change in &mut changes {
            self.number_image(change, &mut images);
        }
        (EditList::new(objects).with_changes(changes), images)
    }

    /// The new image of a change is one of these, and is added to them when it is not there.
    fn number_image(&self, change: &mut pdfapp_page::Change, images: &mut Vec<Arc<Image>>) {
        if let To::Picture(PictureChange {
            image: Some(image), ..
        }) = &mut change.to
            && let Some(found) = self.image(*image)
        {
            *image = numbered(images, found);
        }
    }

    pub(crate) fn revision(&self) -> u64 {
        self.state.revision
    }

    /// What is on the pages is about to be saved: nothing changes it but the person from now on, or
    /// the file would not have what is seen.
    pub(crate) fn waits_no_more(&mut self) {
        self.waiting_for_words.clear();
    }

    /// These changes are in a file.
    pub(crate) fn was_saved(&mut self, revision: u64) {
        self.saved = revision;
        self.changed();
    }

    /// The file has been opened again, and is another one.
    pub(crate) fn outdate(&mut self) {
        if !self.is_outdated {
            self.is_outdated = true;
            self.is_held = false;
            self.tiles.want(Vec::new());
            self.changed();
        }
    }

    /// Its file cannot be read now, and nothing is asked for. Tells whether it begins now: whoever makes it
    /// hold sees to it that it ends.
    pub(crate) fn hold(&mut self) -> bool {
        !self.is_outdated && !std::mem::replace(&mut self.is_held, true)
    }

    pub(crate) fn is_held(&self) -> bool {
        self.is_held
    }

    /// Asks again, whatever comes of it.
    pub(crate) fn end_hold(&mut self) {
        self.is_held = false;
        self.plan_again();
    }

    /// Whether it is about a document with these pages.
    pub(crate) fn has_pages(&self, pages: &[PageSize]) -> bool {
        self.view.has_pages(pages)
    }

    /// Its file is there, and is the one that was opened. What was lost in the meantime is asked for
    /// again.
    pub(crate) fn go_on(&mut self, version: u32) {
        self.version = version;
        self.is_outdated = false;
        self.is_held = false;
        self.ask_again();
        self.changed();
    }

    pub(crate) fn tell_failure(&mut self, words: String) {
        self.tell(words);
        self.changed();
    }

    /// The settings could not be written. `is_deleting` when there was one to delete.
    pub(crate) fn tell_signature_not_kept(&mut self, is_deleting: bool) {
        let key = if is_deleting {
            "app.editor.signature.not-deleted"
        } else {
            "app.editor.signature.not-kept"
        };
        self.tell(self.text(key, &[]));
        self.changed();
    }

    pub(crate) fn edition(&self) -> u64 {
        self.edition
    }

    pub(crate) fn renew(&mut self, version: u32, stamp: Option<Stamp>, pages: &[PageSize]) {
        // On its page, before the page is another one or is no longer there.
        self.finish();
        self.give_up_what_was_left();
        self.forget_copy();
        self.edition += 1;
        let (screen, zoom) = (self.view.screen(), self.view.zoom());
        let page = self.view.current_page();
        self.view = View::new(pages);
        self.view.set_screen(screen);
        self.view.zoom_at(zoom, Point::default());
        self.view.go_to(page);
        self.version = version;
        self.stamp = stamp;
        self.is_outdated = false;
        self.is_held = false;
        self.tiles.clear();
        self.sets.clear();
        self.told_undrawn.clear();
        self.known.layers.give_up(|_| true);
        self.known.texts.give_up(|_| true);
        self.known.pieces.give_up(|_| true);
        self.waiting_for_pieces = None;
        self.hands.clear();
        self.figures.clear();
        self.last_piece = None;
        self.judged = Judged::default();
        self.foreseen = Foreseen::default();
        self.small.clear();
        self.is_drawing_small = false;
        self.waiting_for_words.clear();
        self.known = Known::default();
        self.looks.forget_covered();
        self.leave_lost_page();
        self.tell_lost();
        self.forget_unfit_edits();
        self.plan_again();
        self.changed();
    }

    /// Nothing is selected on a page that is not there.
    fn leave_lost_page(&mut self) {
        if !self.is_there(self.state.page) {
            self.state.select(PageKey(0), Vec::new());
        }
    }

    // ------------------------------------------------------------------------------ the pages

    /// Where the pages are, the zoom, and how to go from the window to a page and back.
    pub fn view(&self) -> &View {
        &self.view
    }

    /// The part of the window with the pages has this size: at the start, and when it changes.
    pub fn set_screen(&mut self, screen: Screen) {
        let is_first = !std::mem::replace(&mut self.has_screen, true);
        if self.view.set_screen(screen) || is_first {
            self.view_changed(!is_first);
        }
    }

    /// Scrolls by so many units of the window. While something is dragged it follows the pointer.
    pub fn scroll_by(&mut self, x: f64, y: f64) {
        let before = self.view.scroll();
        self.view.scroll_by(Point::new(x, y));
        if self.view.scroll() != before {
            self.touched();
            self.view_changed(false);
        }
    }

    /// For the bars that scroll: see [`View::scroll`] and [`View::content`].
    pub fn scroll_to(&mut self, x: f64, y: f64) {
        let now = self.view.scroll();
        self.scroll_by(x - now.x, y - now.y);
    }

    /// Shows a page from its top.
    pub fn go_to(&mut self, page: PageKey) {
        self.touched();
        self.view.go_to(page);
        self.view_changed(false);
    }

    /// Makes everything larger or smaller, 1 being as it is, around a point of the window: that of
    /// the pointer or of the two fingers.
    pub fn zoom_by(&mut self, factor: f64, around: Point) {
        self.zoom_to(self.view.zoom() * factor, around);
    }

    /// The wheel, or two fingers on a touchpad, at a point of the window: `x` and `y` are how much
    /// to scroll to the right and down, in units of the window. With ⌘ or Ctrl held it is the zoom;
    /// with Shift a wheel goes sideways. For a wheel with notches a notch is 60 units, whatever the
    /// system says of lines.
    pub fn wheel(&mut self, x: f64, y: f64, at: Point, held: Modifiers) {
        if held.primary {
            self.zoom_by((-y / 600.0).exp(), at);
        } else if held.shift && x == 0.0 {
            self.scroll_by(y, 0.0);
        } else {
            self.scroll_by(x, y);
        }
    }

    /// 1 for 100%.
    pub fn zoom_to(&mut self, zoom: f64, around: Point) {
        let before = (self.view.zoom(), self.view.scroll());
        self.view.zoom_at(zoom, around);
        let now = (self.view.zoom(), self.view.scroll());
        // Also at the largest zoom, where only the place can change.
        if now != before {
            self.touched();
        }
        self.view_changed(now.0 != before.0);
    }

    /// The double tap of two fingers on the trackpad of a Mac, at a point of the window. For one finger
    /// on a screen see [`Editor::double_tap`]. The page becomes as wide as the window and, when it already is, twice as large around the point.
    pub fn smart_zoom(&mut self, at: Point) {
        let before = self.view.zoom();
        self.touched();
        self.view.smart_zoom(at);
        self.view_changed(self.view.zoom() != before);
    }

    /// Follows the size of the window until the zoom is changed.
    pub fn fit(&mut self, fit: Fit) {
        self.touched();
        self.view.set_fit(fit);
        self.view_changed(true);
    }

    fn view_changed(&mut self, is_zoom: bool) {
        self.moves += 1;
        self.plan_again();
        self.changed();
        if is_zoom {
            self.is_settling = true;
            self.settles += 1;
            self.orders.push_back(Work::Settle(self.settles));
        }
        // What is dragged stays under the pointer.
        if let Some(pointer) = self.pointer.filter(|_| self.action.is_going_on()) {
            self.moved(pointer);
        }
    }

    // ------------------------------------------------------------------------------ the tools

    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// Chooses what the pointer does. What was being done ends; a text being written stays.
    pub fn choose_tool(&mut self, tool: Tool) {
        self.touched();
        self.give_up_action();
        self.finish_writing();
        if tool != Tool::Select {
            self.deselect();
        }
        self.tool = tool;
        self.is_planned = false;
        match tool {
            Tool::Image => {
                // The place is asked for afterwards: they go in the middle of the page.
                self.tool = Tool::Select;
                self.pasting = None;
                self.events.add(Event::ChooseImages);
            }
            // With one already it is put with a click; the panel has the button for another.
            Tool::Signature if self.signature.is_none() => {
                self.events.add(Event::MakeSignature);
            }
            _ => {}
        }
        self.changed();
    }

    /// The person has done something.
    fn touched(&mut self) {
        self.touches += 1;
    }

    fn moment(&self) -> Moment {
        Moment {
            selections: self.selections,
            touches: self.touches,
        }
    }

    /// An object is on the page.
    fn tool_is_done(&mut self) {
        if !self.tool.stays() {
            self.tool = Tool::Select;
        }
    }

    // ------------------------------------------------------------------------------ the objects

    /// The numbers of what is selected, all on one page, as in [`Editor::objects`]: some objects, or one
    /// line or image of the document.
    pub fn selected(&self) -> &[ObjectId] {
        self.state.selected_numbers()
    }

    /// The object as it is now, also in the middle of a drag.
    pub fn object(&self, id: ObjectId) -> Option<Arc<Object>> {
        let object = self.state.find(id)?;
        Some(self.now(object))
    }

    fn image(&self, image: ImageRef) -> Option<&Arc<Image>> {
        self.images.get(image.0 as usize)
    }

    /// The pixels to draw for an image of [`Look::draws`]. It can be smaller than the image: what is
    /// saved is all of it.
    pub fn picture(&self, image: ImageRef) -> Option<Arc<Picture>> {
        let of_piece = || self.figures.picture(image).cloned();
        let shown = self.image(image).map(|image| image.shown.clone());
        shown.or_else(of_piece)
    }

    fn page_size(&self, page: PageKey) -> Size {
        self.view.page_size(page).unwrap_or(Size::new(1.0, 1.0))
    }

    fn new_id(&mut self) -> ObjectId {
        let id = ObjectId(self.next_id);
        self.next_id += 1;
        id
    }

    /// Changes what is on the pages, in one step of undo with this name. Without a real change
    /// there is no step.
    fn commit(
        &mut self,
        name: &'static str,
        merge: Merge,
        change: impl FnOnce(&mut State),
    ) -> bool {
        let before = self.state.clone();
        change(&mut self.state);
        self.leave_out_missing(&before);
        if self.state.has_same_objects(&before) {
            self.changed();
            return false;
        }
        self.revisions += 1;
        self.state.revision = self.revisions;
        if merge == Merge::Never || merge != self.merge {
            self.history.did(name, before);
            self.history.forget_beyond(MOST_STEPS);
        }
        self.merge = merge;
        self.dropped = None;
        self.look_after();
        self.tell_covered();
        true
    }

    /// After the objects have changed.
    fn look_after(&mut self) {
        // The pages may have to be drawn with other changes.
        self.plan_again();
        self.orders
            .push_back(Work::SmallLater(self.state.revision, SMALL_WAITS));
        self.forget_old_small();
        let there: HashSet<ObjectId> = self.state.all().map(|object| object.id).collect();
        self.looks.keep_only(|id| there.contains(&id));
        self.told_covered.retain(|id| there.contains(id));
        self.changed();
    }

    /// Says it once, when an object goes under something that hides it.
    fn tell_covered(&mut self) {
        let covered: HashSet<ObjectId> = self.covered().into_iter().collect();
        let is_new = covered.iter().any(|id| !self.told_covered.contains(id));
        self.told_covered = covered;
        if is_new {
            self.tell(self.text("app.editor.covered", &[]));
        }
    }

    /// The objects partly under a form field or an annotation, which every program draws over
    /// them. To mark them, such as beside their properties.
    pub fn covered(&self) -> Vec<ObjectId> {
        let mut covered = Vec::new();
        for page in self.state.pages() {
            let above = self.known.above.get(0).and_then(|above| above.get(&page.0));
            let Some(above) = above.filter(|_| self.is_there(page)) else {
                continue;
            };
            let on_page = self.state.on(page).iter();
            let hidden = on_page.filter(|object| self.looks.is_covered(object, above, fonts()));
            covered.extend(hidden.map(|object| object.id));
        }
        covered
    }

    /// Whether these can be added without going over the limits of a list. If not, it says so.
    fn has_room_for(&mut self, new: &[Object]) -> bool {
        let count = self.state.all().count() + new.len();
        let content: usize = new.iter().map(|object| object.content.amount()).sum();
        let content = content + self.amount_without(None);
        self.is_within_limits(count <= MAX_OBJECTS && content <= MAX_CONTENT)
    }

    /// The same for a change of what was already there, in the place of the one there may be.
    fn has_room_for_edit(&mut self, new: &sets::Edited) -> bool {
        let piece = new.change.piece;
        let others = self
            .state
            .all_edits()
            .filter(|edited| edited.change.piece != piece);
        let count = others.count() + 1;
        let content = new.change.amount() + self.amount_without(Some(piece));
        self.is_within_limits(count <= MAX_CHANGES && content <= MAX_CONTENT)
    }

    fn is_within_limits(&mut self, has_room: bool) -> bool {
        if !has_room {
            self.tell(self.text("app.editor.full", &[]));
        }
        has_room
    }

    /// What all that is added and changed takes of [`MAX_CONTENT`], but for the change of this piece.
    fn amount_without(&self, piece: Option<PieceId>) -> usize {
        let objects = self.state.all().map(|object| object.content.amount());
        let edits = self.state.all_edits();
        let edits = edits.filter(|edited| Some(edited.change.piece) != piece);
        objects
            .chain(edits.map(|edited| edited.change.amount()))
            .sum()
    }

    /// Adds some objects to a page, selected, and leaves none of them out of it. The images they
    /// speak of are already here.
    fn put(&mut self, name: &'static str, page: PageKey, objects: Vec<Object>) -> bool {
        self.put_as(name, page, objects, true, true)
    }

    /// Without selecting them, for what arrives while the person is doing something else.
    fn put_as(
        &mut self,
        name: &'static str,
        page: PageKey,
        mut objects: Vec<Object>,
        selects: bool,
        is_brought_in: bool,
    ) -> bool {
        if objects.is_empty() || !self.has_room_for(&objects) {
            return false;
        }
        for object in &mut objects {
            object.page = page;
            object.id = self.new_id();
        }
        if is_brought_in {
            objects = self.kept_on_page(page, objects);
        }
        let ids: Vec<ObjectId> = objects.iter().map(|object| object.id).collect();
        self.commit(name, Merge::Never, |state| {
            for object in objects {
                state.add(object);
            }
            if selects {
                state.select(page, ids);
            }
        });
        self.changed();
        true
    }

    fn deselect(&mut self) {
        self.select(self.state.page, Vec::new());
    }

    fn select(&mut self, page: PageKey, ids: Vec<ObjectId>) {
        let is_other = (page, &ids) != (self.state.page, &self.state.selected);
        if is_other || self.state.piece().is_some() {
            self.remember_selected();
            self.state.select(page, ids);
            self.let_go_of_touched();
            self.selections += 1;
            self.merge = Merge::Never;
            self.changed();
        }
    }

    /// Before something else is: see [`Command::OtherKind`].
    fn remember_selected(&mut self) {
        let object = self.state.selected.first().copied();
        self.last_object = object.or(self.last_object);
        self.last_piece = self.state.piece().or(self.last_piece);
    }

    fn select_piece(&mut self, piece: PieceId) {
        if self.state.piece() != Some(piece) {
            self.remember_selected();
            self.state.select_piece(piece);
            self.let_go_of_touched();
            self.selections += 1;
            self.merge = Merge::Never;
            self.changed();
        }
    }

    /// Scrolls to what is selected if it is out of sight.
    fn reveal_selected(&mut self) {
        let of_piece = || {
            self.selected_spot()
                .and_then(|spot| Rect::around(spot.quad.0))
        };
        if let Some(bounds) = self.state.bounds_of_chosen().or_else(of_piece) {
            self.reveal(self.state.page, bounds);
        }
    }

    fn reveal(&mut self, page: PageKey, on_page: Rect) {
        let to_window = self.view.to_window(page);
        let corners = pdfapp_page::Quad::from(on_page).0;
        let Some(place) = Rect::around(corners.map(|corner| to_window.apply(corner))) else {
            return;
        };
        let screen = self.view.screen();
        let is_in_sight = place.left >= 0.0
            && place.top >= 0.0
            && place.right <= screen.width
            && place.bottom <= screen.height;
        if !is_in_sight {
            self.view.reveal(place);
            self.view_changed(false);
        }
    }
}

/// In the middle of a part of a page.
fn centered(center: Point, size: Size) -> Placement {
    Placement {
        center,
        size,
        angle: 0.0,
    }
}

fn is_text(object: &Object) -> bool {
    matches!(object.content, Content::Text(_))
}
