"""fall.py FOLDER COUNT SIGNALS: the test of an app that is told to end, again and again, with a core of each fall."""
import os, resource, signal, subprocess, sys, unittest
from pathlib import Path

ROOT = Path(os.environ["PDFAPP_ROOT"])
sys.path.insert(0, str(ROOT / "linux/tests/ui"))
import test_desktop as T
from uitest import PAPERS

resource.setrlimit(resource.RLIMIT_CORE, (resource.RLIM_INFINITY,) * 2)
HERE, COUNT = Path(sys.argv[1]).resolve(), int(sys.argv[2])
TOLD = [getattr(signal, "SIG" + n) for n in sys.argv[3].split(",")]
MOST = int(os.environ.get("MOST_FALLS", "5"))
HERE.mkdir(parents=True, exist_ok=True)
os.chdir(HERE)


class Fall(T.Desktop):
    def test_it(self):
        falls = tries = 0
        for n in range(COUNT):
            app = self.edited(self.make("lease", "a.pdf", 2))
            for one in TOLD:
                app.process.send_signal(one)
            code = app.process.wait(timeout=30)
            tries += 1
            new = self.folder / "a-edited.pdf"
            state = "no file"
            if new.exists():
                drawn = subprocess.run([PAPERS, "draw", str(new), "400", "/dev/null"], capture_output=True)
                state = f"file of {new.stat().st_size} bytes, " + ("whole" if drawn.returncode == 0 else "BROKEN")
            if code != 0:
                falls += 1
                for core in HERE.glob("core*"):
                    if "-try" not in core.name:
                        core.rename(HERE / f"{core.name}-try{n}")
                print("FALL", HERE.name, n, "code", code, "|", state, "|", self.files(), "|", app.log()[-250:].replace("\n", " / "), flush=True)
            elif n == 0:
                print("FIRST", HERE.name, "code 0 |", state, flush=True)
            app.stop()
            new.unlink(missing_ok=True)
            if falls >= MOST:
                break
        print("DONE", HERE.name, "tries", tries, "falls", falls, flush=True)


for name in [name for name in dir(T.Desktop) if name.startswith("test_")]:
    setattr(Fall, name, None)
del T.Desktop
unittest.main(argv=["fall", "Fall"], exit=False)
