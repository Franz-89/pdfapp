"""Prints what the apps ask a screen reader to say, a line each."""

import pyatspi


def main():
    say = lambda event: print(event.any_data, flush=True)  # noqa: E731
    pyatspi.Registry.registerEventListener(say, "object:announcement")
    print("ready", flush=True)
    pyatspi.Registry.start()


if __name__ == "__main__":
    main()
