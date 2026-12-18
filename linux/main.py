"""Bridge for the Python versions of RubyDown (1.5.x) on Linux.

Their updater unpacks this package, replaces its program folder with `src/` and starts
`main.py`. From here on RubyDown is the Rust program next to this file: this launcher only
hands over to it, so the old menu entry and autostart entry keep working."""
import os
import sys

here = os.path.dirname(os.path.abspath(__file__))
program = os.path.join(here, 'rubydown')
os.chmod(program, 0o755)  # unzipping does not keep the executable bit
os.execv(program, [program] + sys.argv[1:])
