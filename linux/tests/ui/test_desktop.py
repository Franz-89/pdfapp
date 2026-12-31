"""What the app asks of the desktop: the chooser, the portals, the file manager."""

import json
import os
import shutil
import signal
import subprocess
import sys
import time
import unittest
from pathlib import Path

import pyatspi

from uitest import BINARY, PAPERS, Case, drag, has_state, picture, pointer, read, wait

HERE = Path(__file__).parent


class Desktop(Case):
    def setUp(self):
        super().setUp()
        self.log = self.folder / ".calls"
        self.answers = self.folder / ".answers"
        self.answer()
        program = [sys.executable, HERE / "false_desktop.py", self.log, self.answers]
        desktop = subprocess.Popen(program)
        self.addCleanup(lambda: (desktop.kill(), desktop.wait()))
        wait("the desktop", lambda: self.calls("ready"))

    def answer(self, files=(), folder=None, documents=None, delay=0, cancels=False):
        answers = {
            "files": [Path(file).as_uri() for file in files],
            "folder": Path(folder or self.folder).as_uri(),
            "delay": delay,
            "cancels": cancels,
            "documents": {one: str(path) for one, path in (documents or {}).items()},
        }
        self.answers.write_text(json.dumps(answers))

    def calls(self, method):
        lines = self.log.read_text().splitlines() if self.log.exists() else []
        calls = [json.loads(line) for line in lines]
        return [call[1:] for call in calls if call[0] == method]

    def in_portal(self, name, kind="plain", of=None):
        """A file as the document portal shows it: alone in a folder of its own. It stands for
        the file `of`, with its contents and its time."""
        folder = Path(os.environ["XDG_RUNTIME_DIR"]) / "doc" / f"id-{name.split('.')[0]}"
        folder.mkdir(parents=True, exist_ok=True)
        self.addCleanup(folder.rmdir)
        path = self.make(kind, folder / name)
        if of:
            shutil.copy2(of, path)
        self.addCleanup(path.unlink)
        return path

    def open_with_portals(self, *files, **extra):
        return self.open(*files, extra={"GDK_DEBUG": "portals", **extra})

    def test_files_chosen_are_where_they_really_are(self):
        real = self.make("plain", "a.pdf")
        self.answer(files=[self.in_portal("a.pdf", of=real)], documents={"id-a": real})
        app = self.open_with_portals()
        app.key("ctrl+o")
        app.settle("a.pdf")
        app.choose("rotate")
        app.start("rotate")
        app.result()
        self.assertEqual(read(self.folder / "a-rotated.pdf")[0], "1 90")
        self.assertQuiet(app)

    def test_files_come_in_the_order_in_which_they_were_given(self):
        real = self.make("plain", "b.pdf")
        # Longer than two starts of the app on a busy computer.
        self.answer(documents={"id-b": real}, delay=5000)
        app = self.open_with_portals(self.make("plain", "a.pdf"))
        app.settle("a.pdf")
        app.choose("rotate")
        for path in (self.in_portal("b.pdf", of=real), self.make("plain", "c.pdf")):
            subprocess.run([BINARY, path], env=app.env, check=True, timeout=20)
        # While the portal is thinking, a job would start without them.
        app.find("label", app.text("app.adding"))
        self.assertFalse(app.can_press("tool.rotate.name"))
        app.settle("a.pdf", "b.pdf", "c.pdf")
        app.start("rotate")
        app.result()
        self.assertTrue((self.folder / "b-rotated.pdf").exists())
        self.assertQuiet(app)

    def test_a_disk_that_does_not_answer_is_not_waited_for(self):
        self.answer(documents={"id-b": self.folder / "slow-disk/b.pdf"})
        app = self.open_with_portals(self.in_portal("b.pdf"), **self.preloaded("slow_disk.c"))
        app.settle("b.pdf")
        app.choose("rotate")
        app.find("label", app.text("app.destination.unreachable"))
        self.assertQuiet(app)

    def test_two_clicks_open_a_document(self):
        app = self.open_with_portals(self.make("plain", "a.pdf"))
        app.settle("a.pdf")
        x, y, _, _ = app.place(app.cells()[0])
        app.give_keyboard()
        pointer("mousemove", x, y, "click", "--repeat", 2, "--delay", 80, 1)
        wait("the other program", lambda: self.calls("OpenFile"))
        self.assertQuiet(app)

    def test_inserted_pages_go_after_those_selected(self):
        new = self.make("named", "b.pdf", 2)
        self.answer(files=[new])
        app = self.open_with_portals(self.make("named", "a.pdf", 4))
        app.settle("a.pdf")
        app.choose("organize")
        app.click_page(2)
        app.click("app.pages.insert")
        app.select_settles(3, 4)
        app.start("organize")
        app.result()
        order = [line.split()[0] for line in read(self.folder / "a-organized.pdf")]
        self.assertEqual(order, ["a1", "a2", "b1", "b2", "a3", "a4"])
        self.assertQuiet(app)

    def test_without_the_real_folder_it_asks_where_to_save(self):
        there = self.folder / "elsewhere"
        there.mkdir()
        self.answer(folder=there)
        app = self.open_with_portals(self.in_portal("b.pdf"))
        app.settle("b.pdf")
        app.choose("rotate")
        app.find("label", app.text("app.destination.unreachable"))
        app.screenshot("no-folder")
        app.start("rotate")
        app.result()
        self.assertEqual(self.calls("ChooseFolder"), [[app.text("app.destination")]])
        self.assertEqual(read(there / "b-rotated.pdf")[0], "1 90")
        self.assertQuiet(app)

    def test_the_results_are_shown_in_the_file_manager_and_opened(self):
        app = self.open_with_portals(self.make("plain", "a.pdf"))
        app.settle("a.pdf")
        app.choose("rotate")
        app.start("rotate")
        app.result()
        app.click("app.menu.reveal")
        new = (self.folder / "a-rotated.pdf").as_uri()
        wait("the file manager", lambda: self.calls("ShowItems") == [[[new]]])
        app.click("app.menu.open")
        wait("the other program", lambda: self.calls("OpenFile"))
        self.assertQuiet(app)

    def edited(self, *files, **options):
        """The editor, with a rectangle that is in no file."""
        app = self.open_with_portals(*files, **options)
        app.settle()
        app.resize(1200, 800)
        app.edit()
        app.draw("rectangle", (100, 120), (260, 200))
        return app

    def test_closing_can_save_a_file_of_the_portal(self):
        """Beside it there is no place: it asks for a folder, as saving does."""
        chosen = self.folder / "chosen"
        chosen.mkdir()
        self.answer(folder=chosen)
        app = self.edited(self.in_portal("b.pdf"))
        app.key("ctrl+q")
        app.find("button", app.text("app.editor.unsaved.discard"))
        # The usual answer: the bar has a button with the same name.
        app.key("Return")
        self.assertEqual(app.process.wait(timeout=30), 0)
        self.assertEqual(len(self.calls("ChooseFolder")), 1)
        self.assertEqual([path.name for path in chosen.iterdir()], ["b-edited.pdf"])
        self.assertEqual(self.files().count("b-edited.pdf"), 1)

    def test_an_image_as_signature(self):
        """One that is none, or that is cut short, leaves the sheet as it is, with what was drawn."""
        false = self.folder / "false.png"
        false.write_bytes(b"this is no image")
        whole = picture(self.folder / "true.png", 300, 120)
        cut = self.folder / "cut.png"
        cut.write_bytes(whole.read_bytes()[: whole.stat().st_size // 2])
        self.answer(files=[false])
        app = self.open_with_portals(self.make("lease", "a.pdf", 2))
        app.settle()
        app.resize(1200, 800)
        app.edit()
        app.tool_now("signature")
        paper = app.find("image", app.text("app.editor.signature.draw"))
        left, top, _, _ = app.bounds(paper)
        app.wait_until_still(left, top, 480, 180)
        drag((left + 60, top + 60), (left + 200, top + 120))
        pointer("mouseup", 1)
        sign = app.find("button", app.text("app.editor.signature.use"))
        wait("a line", lambda: has_state(sign, pyatspi.STATE_SENSITIVE))
        app.click("app.editor.signature.image")
        wait("the question", lambda: len(self.calls("ChooseFiles")) == 1)
        wait("the message", lambda: any("false.png" in n.name for n in app.all("label")))
        app.screenshot("signature-no-image", is_still=False)
        self.assertTrue(has_state(sign, pyatspi.STATE_SENSITIVE))
        self.answer(files=[cut])
        app.click("app.editor.signature.image")
        wait("the message", lambda: any("cut.png" in n.name for n in app.all("label")))
        self.assertTrue(has_state(sign, pyatspi.STATE_SENSITIVE))
        self.assertEqual(app.added(), [])
        self.answer(files=[whole])
        app.click("app.editor.signature.image")
        wait("the signature", lambda: len(app.added()) == 1)
        self.assertFalse(app.is_shown("image", app.text("app.editor.signature.draw")))
        self.assertQuiet(app)

    def test_no_folder_no_closing(self):
        """Who sends the question about the folder away has not said to lose anything."""
        self.answer(cancels=True)
        app = self.edited(self.in_portal("b.pdf"))
        app.key("ctrl+q")
        app.find("button", app.text("app.editor.unsaved.discard"))
        # The usual answer: the bar has a button with the same name.
        app.key("Return")
        wait("the question about the folder", lambda: self.calls("ChooseFolder"))
        self.assertEqual(len(app.added()), 1)
        self.assertNotIn("b-edited.pdf", self.files())
        # And it can be asked again, once the desktop has answered.
        discard = app.text("app.editor.unsaved.discard")

        def asked_again():
            app.key("ctrl+q")
            time.sleep(0.5)
            return app.is_shown("button", discard)

        wait("the question again", asked_again)
        app.click("app.editor.unsaved.discard")
        self.assertEqual(app.process.wait(timeout=30), 0)

    def test_the_session_does_not_end_over_what_is_not_saved(self):
        app = self.edited(self.make("lease", "a.pdf", 2))
        wait("the session to be held", lambda: self.calls("Inhibit"))
        flags, reason = self.calls("Inhibit")[-1]
        self.assertEqual(flags, 1)
        self.assertIn("a.pdf", reason)
        # Also at the tools, where the pages are out of sight.
        app.click("app.menu.back")
        app.find("list item", app.text("tool.edit.name"))
        time.sleep(1)
        self.assertEqual(self.calls("Close"), [])
        app.edit()
        app.key("ctrl+s")
        app.find("button", app.text("app.action.continue"))
        wait("the session to be free", lambda: self.calls("Close"))
        self.assertQuiet(app)

    def assertSaved(self):
        """There is one new file, whole, and what was added is in it."""
        made = [name for name in self.files() if name.startswith("a-edited")]
        self.assertEqual(made, ["a-edited.pdf"])
        drawn = []
        for name in ("a.pdf", "a-edited.pdf"):
            picture = self.folder / f"{name}.ppm"
            subprocess.run([PAPERS, "draw", str(self.folder / name), "400", str(picture)], check=True)
            drawn.append(picture.read_bytes())
            picture.unlink()
        self.assertEqual(len(drawn[0]), len(drawn[1]))
        self.assertNotEqual(*drawn)

    def test_told_to_end_it_saves(self):
        """At the end of the session nobody can answer any more: what was added goes in a new file. The
        system can send more than one of them, one right after the other."""
        end, closed, stop = signal.SIGTERM, signal.SIGHUP, signal.SIGINT
        for told in ([end], [closed], [stop], [end, closed], [closed, end], [end, end, closed, stop]):
            with self.subTest(told=[one.name for one in told]):
                app = self.edited(self.make("lease", "a.pdf", 2))
                for one in told:
                    app.process.send_signal(one)
                code = app.process.wait(timeout=30)
                # First what matters most to who was working.
                self.assertSaved()
                self.assertEqual(code, 0)
                (self.folder / "a-edited.pdf").unlink()

    def test_signals_that_arrive_together(self):
        """Each one interrupted the one before, on the small stack that Rust has for them. On some processors there
        was no room for three, and the app fell before saving anything. Here there is room for one."""
        small = self.preloaded("small_signal_stack.c")
        end, closed, stop = signal.SIGTERM, signal.SIGHUP, signal.SIGINT
        # The first two are what the system sends at the end of a session.
        for told in ([end, closed], [end, closed, stop]):
            with self.subTest(told=[one.name for one in told]):
                app = self.edited(self.make("lease", "a.pdf", 2), **small)
                # On one processor, and with all of them there when it goes on, the same thread has them all.
                for thread in os.listdir(f"/proc/{app.process.pid}/task"):
                    os.sched_setaffinity(int(thread), {min(os.sched_getaffinity(0))})
                app.process.send_signal(signal.SIGSTOP)
                state = Path(f"/proc/{app.process.pid}/stat")
                wait("the app to stop", lambda: ") T " in state.read_text())
                for one in told:
                    app.process.send_signal(one)
                app.process.send_signal(signal.SIGCONT)
                code = app.process.wait(timeout=30)
                self.assertSaved()
                self.assertEqual(code, 0)
                (self.folder / "a-edited.pdf").unlink()

    def test_told_to_end_while_it_saves_on_a_dead_disk(self):
        """The saving began from the question about closing, and never ends."""
        there = self.folder / "slow-disk"
        there.mkdir()
        self.answer(folder=there)
        app = self.edited(self.in_portal("b.pdf"), **self.preloaded("slow_disk.c"))
        app.key("ctrl+q")
        app.find("button", app.text("app.editor.unsaved.discard"))
        app.key("Return")
        wait("the folder", lambda: self.calls("ChooseFolder"))
        time.sleep(1)
        self.assertIsNone(app.process.poll())
        start = time.monotonic()
        app.process.terminate()
        self.assertEqual(app.process.wait(timeout=30), 0)
        self.assertLess(time.monotonic() - start, 8)
        self.assertIn("could not be saved", app.log())

    def test_told_to_end_over_a_question_and_another_file(self):
        """The question is about the results, and the usual name is taken."""
        app = self.edited(self.make("lease", "a.pdf", 2))
        app.key("ctrl+s")
        app.find("button", app.text("app.action.continue"))
        first = (self.folder / "a-edited.pdf").read_bytes()
        app.draw("ellipse", (320, 120), (480, 200))
        app.click("app.action.continue")
        app.find("button", app.text("app.editor.unsaved.discard"))
        app.process.terminate()
        self.assertEqual(app.process.wait(timeout=30), 0)
        self.assertEqual((self.folder / "a-edited.pdf").read_bytes(), first)
        self.assertEqual(len([name for name in self.files() if name.startswith("a-edited")]), 2)

    def test_told_to_end_when_it_cannot_save(self):
        """It ends all the same, leaves nothing behind and says it, without the name of the file."""
        kept = self.folder / "kept"
        kept.mkdir()
        app = self.edited(self.make("lease", "kept/private.pdf", 2))
        shutil.rmtree(kept)
        app.process.terminate()
        start = time.monotonic()
        self.assertEqual(app.process.wait(timeout=30), 0)
        self.assertLess(time.monotonic() - start, 8)
        self.assertEqual([name for name in self.files() if name.endswith(".pdf")], [])
        self.assertIn("could not be saved", app.log())
        self.assertNotIn("private", app.log())

    def test_told_to_end_with_nothing_added(self):
        app = self.open_with_portals(self.make("lease", "a.pdf", 2))
        app.settle()
        app.edit()
        app.process.terminate()
        self.assertEqual(app.process.wait(timeout=30), 0)
        self.assertEqual(self.files().count("a-edited.pdf"), 0)

    def test_told_to_end_with_nowhere_to_save_it_asks(self):
        app = self.edited(self.in_portal("b.pdf"))
        app.process.terminate()
        app.find("button", app.text("app.editor.unsaved.save"))
        self.assertIsNone(app.process.poll())

    def test_the_session_does_not_end_in_the_middle_of_a_job(self):
        app = self.open_with_portals(self.make("heavy", "a.pdf", 400))
        app.settle("a.pdf")
        app.choose("compress")
        self.assertEqual(self.calls("Inhibit"), [])
        app.start("compress")
        wait("the session to be held", lambda: self.calls("Inhibit"))
        # 1 is the end of the session.
        self.assertEqual(self.calls("Inhibit"), [[1, app.text("tool.compress.name")]])
        self.assertEqual(self.calls("Close"), [])
        app.click("app.action.stop")
        wait("the session to be let go", lambda: self.calls("Close"))
        self.assertQuiet(app)

    def test_a_folder_for_the_results(self):
        there = self.folder / "elsewhere"
        there.mkdir()
        self.answer(folder=there)
        app = self.open_with_portals(self.make("plain", "a.pdf"))
        app.settle("a.pdf")
        app.choose("rotate")
        app.reach(app.find("list item", app.text("app.destination")))
        app.key("Return")
        app.find("label", "elsewhere")
        there.rmdir()
        app.start("rotate")
        app.find("label", app.text("app.destination.missing", "elsewhere"))
        app.screenshot("folder-gone")
        app.click("app.destination.beside")
        app.start("rotate")
        app.result()
        self.assertTrue((self.folder / "a-rotated.pdf").exists())
        self.assertQuiet(app)


if __name__ == "__main__":
    unittest.main()
