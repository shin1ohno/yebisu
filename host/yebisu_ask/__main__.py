"""The command line. Outside Herdr the hook ends here, before anything else is loaded."""

import sys


def main(argv):
    if argv[:1] == ["hook"]:
        if argv[1:] == ["claude"]:
            from yebisu_ask.hold import hook
            hook()
        return 0
    from yebisu_ask.manage import command
    return command(argv)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
