"""Verify an actual Linux no-GUI service binary and the resolved Cargo graph."""
import re
from pathlib import Path
import subprocess
import sys

# Match GUI families, not portable Rust networking, TLS, or compression crates.
GUI_CRATES = re.compile(r"\b(?:tao|wry|tray-icon|gtk(?:-sys)?|gdk(?:-sys)?|gdk-pixbuf(?:-sys)?|webkit2gtk(?:-sys)?|javascriptcore-rs(?:-sys)?|glib(?:-sys)?|gio(?:-sys)?) v[0-9]")
GUI_LIBS = re.compile(r"lib(?:gtk|gdk|webkit|javascriptcore|glib|gobject|gio|pango|cairo|atk|X11|Xext|wayland)[^\s\]]*\.so", re.I)


def main(binary, tree_file):
    exe = str(Path(binary).resolve())
    tree = Path(tree_file).read_text(encoding="utf-8")
    if GUI_CRATES.search(tree):
        raise RuntimeError("headless Cargo graph contains a GUI dependency")
    for command in (["readelf", "-d", exe], ["ldd", exe]):
        result = subprocess.run(command, check=True, text=True, capture_output=True,
                                timeout=15)
        if GUI_LIBS.search(result.stdout) or "not found" in result.stdout:
            raise RuntimeError("headless ELF has a GUI or missing runtime dependency")
    if subprocess.check_output([exe, "--build-flavor"], text=True, timeout=10).strip() != "headless":
        raise RuntimeError("incorrect headless executable build feature")
    print("headless feature, resolved Cargo graph, and direct/transitive ELF dependencies: passed")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
