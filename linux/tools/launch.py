"""Prints how long the app takes from its start to its first frame."""

import subprocess

from uitest import BINARY, environment

env = environment()
env["PDFAPP_MEASURE_LAUNCH"] = "1"
subprocess.run([BINARY], env=env, check=True, timeout=30)
