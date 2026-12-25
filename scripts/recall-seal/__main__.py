"""yebisu-seal: the examiner of the night recorder. Returns numbers only.

Run it as `python3 -I scripts/recall-seal <command>`; docs/night-replay-seal.md
says which three commands the owner needs.
"""

import sys

from yebisu_seal.cli import main

if __name__ == "__main__":
    sys.exit(main())
