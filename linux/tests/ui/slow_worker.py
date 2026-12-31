#!/usr/bin/env python3
"""The engine on a computer that is busy: whatever it is asked it hears a moment later."""

import os
import subprocess
import sys
import threading
import time

worker = subprocess.Popen([os.environ["REAL_WORKER"], *sys.argv[1:]], stdin=subprocess.PIPE)


def pass_on():
    while asked := os.read(0, 1 << 16):
        time.sleep(float(os.environ["WORKER_DELAY"]))
        worker.stdin.write(asked)
        worker.stdin.flush()
    worker.stdin.close()


threading.Thread(target=pass_on, daemon=True).start()
sys.exit(worker.wait())
