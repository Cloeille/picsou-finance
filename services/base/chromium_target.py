"""Select and verify the Playwright browser payload for the target Linux image."""

import argparse
import os
from pathlib import Path


# Playwright's Debian platform name and the ELF e_machine value for that CPU.
TARGETS = {"amd64": ("debian12-x64", 62), "arm64": ("debian12-arm64", 183)}


def platform_for(arch):
    if arch not in TARGETS:
        raise ValueError(f"Unsupported Chromium architecture: {arch}")
    return TARGETS[arch][0]


def verify(arch, directory):
    machine = TARGETS[arch][1]
    # A future driver could ignore the override and silently package host executables.
    # Check both payloads without trying to run a foreign binary under QEMU.
    for pattern in ("chromium_headless_shell-*/**/chrome-headless-shell", "ffmpeg-*/ffmpeg-linux"):
        matches = list(directory.glob(pattern))
        if len(matches) != 1:
            raise ValueError(f"Expected one {pattern} for {arch}, found {len(matches)}")
        with matches[0].open("rb") as binary:
            header = binary.read(20)
        if not header.startswith(b"\x7fELF\x02\x01") or header[18:20] != machine.to_bytes(2, "little"):
            raise ValueError(f"{matches[0]} is not a Linux {arch} executable")
    # No sidecar runs the full browser, and it more than doubles the browser layer.
    if any(directory.glob("chromium-*")):
        raise ValueError("The full Chromium is installed next to its headless shell")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("platform", "verify"))
    parser.add_argument("arch", choices=TARGETS)
    args = parser.parse_args()
    if args.action == "platform":
        print(platform_for(args.arch))
    else:
        verify(args.arch, Path(os.environ["PLAYWRIGHT_BROWSERS_PATH"]))
