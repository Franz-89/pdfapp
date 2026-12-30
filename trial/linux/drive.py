"""Uses the trial as a person would: real keys and mouse on a virtual screen, and reads the accessibility tree."""
import os, subprocess, sys, time
import pyatspi
way, turn = sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else "0"
out = "/out"
def sh(*a): return subprocess.run(a, capture_output=True, text=True).stdout.strip()
def x(*a): sh("xdotool", *a); time.sleep(0.25)
log = open(f"{out}/{way}-{turn}.log", "w+")
app = subprocess.Popen(["/t/debug/trial", way, turn], stdout=log, stderr=subprocess.STDOUT)
time.sleep(3)
win = sh("xdotool", "search", "--name", "^trial$").split()[0]
x("windowmove", win, "0", "0"); x("windowfocus", win); time.sleep(0.5)
def last():
    log.flush(); lines = open(log.name).read().strip().split("\n"); return lines[-1]
def say(what): print(f"  {what}: {last()}", flush=True)
def shot(name): time.sleep(0.4); sh("import", "-window", "root", "-crop", "520x520+0+0", f"{out}/linux-{way}-{turn}-{name}.png")
print("==", way, turn)
def find(node, depth=0):
    for i in range(node.childCount):
        c = node[i]
        if c is None: continue
        try: c.queryText(); return c
        except NotImplementedError: pass
        r = find(c, depth + 1)
        if r: return r
def tree():
    desk = pyatspi.Registry.getDesktop(0)
    for a in desk:
        if a and a.childCount and a[0] and a[0].name == "trial":
            return find(a)
if turn == "0":
    x("type", "ciao "); say("typed")
    x("key", "dead_grave", "a"); x("key", "dead_tilde", "n"); x("key", "dead_tilde", "e"); say("dead keys")
    x("key", "ctrl+z"); say("ctrl z")
    x("key", "ctrl+a", "BackSpace")
    sh("ibus", "engine", "anthy"); time.sleep(1)
    x("type", "--delay", "80", "nihon"); say("anthy kana"); shot("kana")
    x("key", "space"); x("key", "space"); time.sleep(0.7); say("anthy candidates"); shot("candidates")
    print("  candidate window:", [sh("xdotool", "getwindowgeometry", w).replace("\n", " ") for w in sh("xdotool", "search", "--onlyvisible", "--class", "ibus-ui").split()])
    x("key", "Return"); say("anthy confirmed")
    sh("ibus", "engine", "xkb:us::eng"); time.sleep(0.7)
    x("key", "ctrl+a", "BackSpace")
    subprocess.run(["xclip", "-selection", "clipboard", "-t", "UTF8_STRING"], input="gras\u2028setto\r\nx שלום 😀".encode())
    x("key", "ctrl+v"); time.sleep(0.5); say("paste"); shot("pasted")
    x("key", "ctrl+a", "BackSpace")
text = "uno due tre quattro cinque sei sette otto nove dieci"
x("type", "--delay", "15", text); say("typed")
x("key", "ctrl+Left"); x("key", "ctrl+Left"); say("two words left")
x("key", "ctrl+shift+Right"); say("select a word right")
x("key", "Up"); say("up"); x("key", "End"); say("end"); x("key", "Home"); say("home")
import math
a = math.radians(float(turn)); left = 20 if turn == "0" else 250
bx, by = 58, 12  # in the box: on the second word
px, py = round(left + bx * math.cos(a) - by * math.sin(a)), round(20 + bx * math.sin(a) + by * math.cos(a))
x("mousemove", str(px), str(py)); x("click", "1"); say("click"); time.sleep(0.6)
x("click", "--repeat", "2", "--delay", "60", "1"); say("double click on 'due'"); shot("selected"); time.sleep(0.7)
if turn != "0":
    x("click", "1"); sh("ibus", "engine", "anthy"); time.sleep(1); x("type", "--delay", "80", "ka"); x("key", "space"); x("key", "space"); time.sleep(0.7); shot("candidates")
    print("  caret at about", px, py, "candidate window:", [sh("xdotool", "getwindowgeometry", w).replace("\n", " ") for w in sh("xdotool", "search", "--onlyvisible", "--class", "ibus-ui").split()])
    x("key", "Escape", "Escape"); sh("ibus", "engine", "xkb:us::eng")
t = tree()
if t:
    q = t.queryText()
    print("  AT-SPI role", t.getRoleName(), "name", repr(t.name), "states", [s for s in ("editable", "multi-line", "focused") if t.getState().contains(getattr(pyatspi, "STATE_" + s.upper().replace("-", "_")))])
    print("  text", repr(q.getText(0, -1)), "caret", q.caretOffset, "selections", [q.getSelection(i) for i in range(q.getNSelections())])
    at, n = 0, q.characterCount
    while at < n:
        s, a, b = q.getStringAtOffset(at, pyatspi.TEXT_GRANULARITY_LINE)
        print("  line", repr(s), a, b, "extents", tuple(q.getRangeExtents(a, max(a, b - 1), pyatspi.WINDOW_COORDS)))
        if b <= at: break
        at = b
    print("  word", q.getStringAtOffset(5, pyatspi.TEXT_GRANULARITY_WORD), "char", q.getStringAtOffset(5, pyatspi.TEXT_GRANULARITY_CHAR))
    print("  editable text interface", "yes" if "EditableText" in pyatspi.listInterfaces(t) else "no")
else: print("  nothing in the tree")
app.terminate()
