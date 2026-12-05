"""Start the released adapter only after a document folder has been selected."""
from pathlib import Path
import argparse


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", required=True, help="Existing absolute document folder selected in the client")
    args = parser.parse_args(argv)
    root = Path(args.root)
    if not root.is_absolute() or "${" in args.root:
        parser.error("Choose an existing document folder in the extension settings; an absolute path is required.")
    try:
        root = root.resolve(strict=True)
    except (OSError, RuntimeError):
        parser.error("The selected document folder is unavailable. Choose an existing folder in the extension settings.")
    if not root.is_dir():
        parser.error("The selected document path is not a folder. Choose a folder in the extension settings.")
    from fullbleed_mcp import main as adapter_main

    return adapter_main(["--root", str(root)])


if __name__ == "__main__":
    raise SystemExit(main())
