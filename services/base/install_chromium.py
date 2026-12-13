"""Download Playwright browsers on the build host for the target Linux image."""

import os
from pathlib import Path
import subprocess
import sys


# Playwright's Debian platform name and the ELF e_machine value for that CPU.
TARGETS = {"amd64": ("debian12-x64", 62), "arm64": ("debian12-arm64", 183)}


def install(arch, directory):
    if arch not in TARGETS:
        raise ValueError(f"Unsupported Chromium architecture: {arch}")
    platform, machine = TARGETS[arch]
    subprocess.run(
        ["playwright", "install", "chromium"],
        env={**os.environ, "PLAYWRIGHT_HOST_PLATFORM_OVERRIDE": platform, "PLAYWRIGHT_BROWSERS_PATH": str(directory)},
        check=True,
    )
    # A future driver could ignore the override and silently package host executables.
    # Check the three payloads without trying to run a foreign binary under QEMU.
    for pattern in ("chromium-*/**/chrome", "chromium_headless_shell-*/**/chrome-headless-shell", "ffmpeg-*/ffmpeg-linux"):
        matches = list(directory.glob(pattern))
        if len(matches) != 1:
            raise ValueError(f"Expected one {pattern} for {arch}, found {len(matches)}")
        with matches[0].open("rb") as binary:
            header = binary.read(20)
        if not header.startswith(b"\x7fELF\x02\x01") or header[18:20] != machine.to_bytes(2, "little"):
            raise ValueError(f"{matches[0]} is not a Linux {arch} executable")


if __name__ == "__main__":
    install(sys.argv[1], Path("/opt/playwright-browsers"))
