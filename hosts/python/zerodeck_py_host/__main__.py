"""Entry point for `python -m zerodeck_py_host`: runs the isolated plugin worker CLI."""

from __future__ import annotations

from .runner import main

if __name__ == "__main__":
    main()
