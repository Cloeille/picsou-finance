"""Assembles desktop/runtime from the Docker release, for `cargo tauri build` to bundle.

The backend and SQLite database are not here: the shell links `backend-rs` (with embedded SQLite)
and runs it in-process.

  runtime/spa/        frontend/dist          (build it first: make desktop does)
  runtime/python/     CPython of the sidecar base image's minor (python-build-standalone)
  runtime/sidecars/   the remaining Chromium sidecars, the shared lib/ and their packages in site/

Versions come from `.github/scripts/sidecars.py --desktop`, so the desktop app follows the
Docker release. Every download is checked against its published SHA-256. Targets: Linux and
Windows on x86_64 (`--target windows`) and macOS on Apple Silicon (`--target macos`); default: this machine.
"""

import argparse
import hashlib
import io
import http.client
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import time
import urllib.error
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[2]
RUNTIME = ROOT / "desktop/runtime"
# Pinned: a rebuild of the same commit fetches the same CPython, and no GitHub API call
# (60 per hour unauthenticated) is needed. Bump by hand.
PYTHON_BUILD = "20261110"
PYTHON_RELEASE = f"https://github.com/astral-sh/python-build-standalone/releases/download/{PYTHON_BUILD}"
# Per target: the OS family, the triple of the CPython build, and the sys.platform that can
# install its wheels.
TARGETS = {
    "linux": {
        "os": "linux",
        "triple": "x86_64-unknown-linux-gnu",
        "platform": "linux",
    },
    "windows": {
        "os": "windows",
        "triple": "x86_64-pc-windows-msvc",
        "platform": "win32",
    },
    # Apple Silicon only: Intel Macs are no longer sold, and a second build doubles the release.
    "macos": {
        "os": "macos",
        "triple": "aarch64-apple-darwin",
        "platform": "darwin",
    },
}
# The 6 pure-HTTP bank sidecars run natively in-process inside backend-rs (`native://<service>`):
# Desktop no longer ships Python copies of them.
NATIVE_SIDECARS = frozenset({
    "bourso-auth",
    "cic-auth",
    "cmes-auth",
    "degiro-auth",
    "natixis-auth",
    "sofidy-auth",
})
# The shared packages of services/base needed by the remaining Chromium sidecars.
# `euro_information` was only used by cic-auth and cmes-auth (both now native Rust).
SHARED_LIBS = ("picsou_sidecar", "bpce")


def pins():
    out = subprocess.run([sys.executable, str(ROOT / ".github/scripts/sidecars.py"), "--desktop"],
                         capture_output=True, text=True, check=True).stdout
    return json.loads(out)


def _open(url, timeout):
    # Some mirrors refuse Python's default User-Agent with a 403.
    return urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "picsou-desktop-build"}), timeout=timeout)


# A GitHub release asset redirects to a short-lived signed URL. On a busy runner it can
# expire before the request (HTTP 618 "jwt:expired"), and mirrors fail now and then: ask the
# original URL again, which signs a fresh one. A missing file (404, 410) is not retried.
RETRY_DELAYS = (5, 15)


def _read(url, timeout, sleep=time.sleep):
    for delay in (*RETRY_DELAYS, None):
        try:
            with _open(url, timeout) as response:
                return response.read()
        except urllib.error.HTTPError as error:
            if delay is None or error.code in (404, 410):
                raise
            print(f"{url}: HTTP {error.code}, retrying in {delay}s", file=sys.stderr)
        except (urllib.error.URLError, OSError, http.client.IncompleteRead) as error:
            # IncompleteRead (body cut short of its Content-Length) is an HTTPException, not an OSError.
            if delay is None:
                raise
            print(f"{url}: {error}, retrying in {delay}s", file=sys.stderr)
        sleep(delay)


def download(url, sha256, sleep=time.sleep):
    # A cut or garbled body fails the checksum like a tampered one: ask again before giving up.
    for delay in (*RETRY_DELAYS, None):
        body = _read(url, 120, sleep)
        if hashlib.sha256(body).hexdigest() == sha256.strip().split()[0]:
            return body
        if delay is None:
            sys.exit(f"checksum mismatch for {url}")
        print(f"{url}: checksum mismatch, retrying in {delay}s", file=sys.stderr)
        sleep(delay)


# The NSIS toolset `tauri build --bundles nsis` downloads into %LOCALAPPDATA%\tauri\NSIS, once,
# with no retry: a cut download fails the build with "hash mismatch of downloaded file". Placed
# here first, through the retrying download, Tauri finds it complete and skips the download.
# These are the files and hashes of @tauri-apps/cli 2.12.4; a CLI that wants another NSIS finds a
# different NSIS.exe and downloads its own, as before.
NSIS_ZIP = ("https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip",
            "ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8")
NSIS_TAURI_UTILS = ("https://github.com/tauri-apps/nsis-tauri-utils/releases/download/"
                    "nsis_tauri_utils-v0.5.3/nsis_tauri_utils.dll",
                    "5ba143b5db4a87d32d6e7802e033330aae56cbceabe0d1e3ba41948385ad4709")


# What Tauri 2.12.4 (crates/tauri-bundler/.../nsis/mod.rs) checks in the cache before it builds: these
# files exist, then NSIS.exe matches its hash, then the utility DLL does. Any miss and it wipes the
# folder and downloads by itself, so the guard below asks for the same, with SHA-256.
NSIS_EXE_SHA256 = "78e17de55fa013be7620487e85b6676c204c6c51d7ebabb74ee8a9cfce6252a0"
NSIS_REQUIRED_FILES = (
    "makensis.exe", "Bin/makensis.exe", "Stubs/lzma-x86-unicode", "Stubs/lzma_solid-x86-unicode",
    "Plugins/x86-unicode/additional/nsis_tauri_utils.dll",
    "Include/MUI2.nsh", "Include/FileFunc.nsh", "Include/x64.nsh", "Include/nsDialogs.nsh",
    "Include/WinMessages.nsh", "Include/Win/COM.nsh", "Include/Win/Propkey.nsh",
    "Include/Win/RestartManager.nsh",
)


def _has_sha256(path, sha256):
    return path.is_file() and hashlib.sha256(path.read_bytes()).hexdigest() == sha256


def nsis_toolset(tools):
    """Tauri's NSIS toolset in `tools` (its cache folder), unless already there."""
    nsis = tools / "NSIS"
    utils = nsis / NSIS_REQUIRED_FILES[4]
    # Same bar as Tauri's: an older NSIS (valid DLL, other NSIS.exe) or a cut file is replaced here,
    # through the retrying download, instead of by Tauri's single try.
    if all((nsis / name).is_file() for name in NSIS_REQUIRED_FILES) \
            and _has_sha256(nsis / "NSIS.exe", NSIS_EXE_SHA256) \
            and _has_sha256(utils, NSIS_TAURI_UTILS[1]):
        return
    # Both downloads first: a failed second one must not leave a wiped NSIS folder behind.
    zipped, dll = download(*NSIS_ZIP), download(*NSIS_TAURI_UTILS)
    extract(zipped, nsis, strip_top=True)
    utils.parent.mkdir(parents=True, exist_ok=True)
    utils.write_bytes(dll)


def text(url):
    return _read(url, 60).decode()


def extract(archive, target, strip_top=False):
    shutil.rmtree(target, ignore_errors=True)
    target.mkdir(parents=True)
    if archive[:2] == b"PK":
        with zipfile.ZipFile(io.BytesIO(archive)) as zipped:
            for info in zipped.infolist():
                parts = Path(info.filename).parts[1 if strip_top else 0:]
                if not parts or info.is_dir() or ".." in parts:
                    continue
                path = target.joinpath(*parts)
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(zipped.read(info))
        return
    with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
        for member in tar.getmembers():
            if strip_top:
                parts = Path(member.name).parts[1:]
                if not parts:
                    continue
                member.name = str(Path(*parts))
            tar.extract(member, target, filter="data")


def python_asset(minor, triple):
    """The newest stripped CPython build of the base image's minor in PYTHON_BUILD, and its SHA-256."""
    pattern = re.compile(rf"cpython-{re.escape(minor)}\.(\d+)\+{PYTHON_BUILD}-{triple}-install_only_stripped\.tar\.gz")
    found = []
    for line in text(f"{PYTHON_RELEASE}/SHA256SUMS").splitlines():
        sha256, _, name = line.partition("  ")
        if m := pattern.fullmatch(name.strip()):
            found.append((int(m.group(1)), name.strip(), sha256))
    if not found:
        sys.exit(f"no python-build-standalone {minor} build for {triple} in {PYTHON_BUILD}")
    _, name, sha256 = max(found)
    return f"{PYTHON_RELEASE}/{name}", sha256


def trim_python(home):
    """Drops what no sidecar imports (Tk, IDLE, pip once used, headers, the test suite)."""
    lib = next(p for p in (home / "lib", home / "Lib") if p.exists())
    stdlib = lib / "python3.12" if (lib / "python3.12").exists() else lib
    doomed = [home / "include", home / "share", home / "tcl", home / "Scripts"]
    doomed += [stdlib / d for d in ("idlelib", "tkinter", "turtledemo", "ensurepip", "test", "lib2to3", "site-packages")]
    if stdlib != lib:
        # Linux: lib/ holds the Tcl/Tk trees next to python3.12/. On Windows lib/ IS the stdlib,
        # where these prefixes would also match threading.py.
        doomed += [p for p in lib.iterdir() if p.name.startswith(("tcl", "tk", "itcl", "thread", "libtcl", "libtk", "pkgconfig"))]
    doomed += [p for p in home.glob("DLLs/_tkinter*")] + [p for p in home.glob("DLLs/t*86t.dll")]
    # Linux: _tkinter links libtcl/libtk, which are gone; linuxdeploy (AppImage) fails on it.
    doomed += list((stdlib / "lib-dynload").glob("_tkinter*")) if (stdlib / "lib-dynload").exists() else []
    for path in doomed:
        if path.is_dir():
            shutil.rmtree(path)
        elif path.exists() or path.is_symlink():
            path.unlink()
    # tauri-bundler dereferences symlinks when copying resources into .app/.deb/AppImage, which
    # turns `python` and `python3` symlinks into extra 17 MB copies of `python3.12`. Flatten
    # `bin/python3` into the single real binary that `sidecars.rs` invokes and drop the rest.
    bin_dir = home / "bin"
    if bin_dir.is_dir():
        py3 = bin_dir / "python3"
        if py3.is_symlink():
            real = py3.resolve()
            py3.unlink()
            shutil.move(str(real), str(py3))
        for entry in list(bin_dir.iterdir()):
            if entry.name != "python3":
                if entry.is_dir() and not entry.is_symlink():
                    shutil.rmtree(entry)
                else:
                    entry.unlink()


def image_files(dockerfile):
    """The files a sidecar's Dockerfile copies into its image: the desktop ships the same ones."""
    files = []
    for line in dockerfile.read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if parts[:1] == ["COPY"] and not any(p.startswith("--") for p in parts):
            files += parts[1:-1]
    if "main.py" not in files:
        sys.exit(f"{dockerfile} copies no main.py")
    return files


def sidecars(manifest, target):
    """CPython, the Chromium sidecars and their pinned packages, with sidecars.json."""
    url, sha256 = python_asset(manifest["python"], target["triple"])
    extract(download(url, sha256), RUNTIME / "python", strip_top=True)
    python = RUNTIME / "python" / ("python.exe" if target["os"] == "windows" else "bin/python3")
    out = RUNTIME / "sidecars"
    shutil.rmtree(out, ignore_errors=True)
    # Wheels must match the bundled interpreter, so the runtime is built on its own OS.
    subprocess.run([str(python), "-m", "pip", "install", "--quiet", "--no-compile", "--only-binary=:all:",
                    "--target", str(out / "site"), "-r", str(ROOT / "services/base/requirements.txt"),
                    "-r", str(ROOT / "services/base/requirements-chromium.txt")], check=True)
    compile_later = [out]
    # The image's rule: no test helper (test_*.py, testing.py) in the shipped libraries.
    tests = shutil.ignore_patterns("test_*.py", "testing.py", "__pycache__")
    for lib in SHARED_LIBS:
        shutil.copytree(ROOT / "services/base" / lib, out / "lib" / lib, ignore=tests)
    # Chromium itself is not bundled: the app downloads it on the first Chromium sidecar start.
    # Pure-HTTP sidecars in NATIVE_SIDECARS run natively in Rust and are not shipped as Python.
    shipped = [
        s for s in manifest["sidecars"]
        if s["desktop"] and s["base"] == "chromium" and s["service"] not in NATIVE_SIDECARS
    ]
    for sidecar in shipped:
        folder = ROOT / "services" / sidecar["service"]
        (out / sidecar["service"]).mkdir(parents=True)
        for name in image_files(folder / "Dockerfile"):
            shutil.copy2(folder / name, out / sidecar["service"] / name)
    (RUNTIME / "sidecars.json").write_text(json.dumps(shipped, indent=2), encoding="utf-8")
    # The ones the desktop cannot run via Python (Camoufox): the UI marks them "not available on
    # desktop" unless the native Tauri WebView bridge serves them (`webview_bank::PROVIDED_SERVICES`).
    left_out = [s["service"] for s in manifest["sidecars"] if not s["desktop"]]
    (RUNTIME / "sidecars-unavailable.json").write_text(json.dumps(left_out), encoding="utf-8")
    trim_python(RUNTIME / "python")
    # Bytecode once at build time, hash-checked so bundling's new mtimes do not invalidate it:
    # otherwise every cold start recompiles FastAPI and pydantic.
    subprocess.run([str(python), "-m", "compileall", "-q", "--invalidation-mode", "unchecked-hash",
                    *map(str, compile_later), str(RUNTIME / "python")], check=True)
    # The trimmed runtime must still import what every sidecar needs, as the app will run it.
    path = os.pathsep.join([str(out / "lib"), str(out / "site")])
    subprocess.run([str(python), "-c", "import threading, asyncio, uvicorn, fastapi, httpx, picsou_sidecar, playwright.async_api"],
                   check=True, env={**os.environ, "PYTHONPATH": path, "PYTHONNOUSERSITE": "1"})
    return [s["service"] for s in shipped]


def main():
    parser = argparse.ArgumentParser()
    here = next(name for name, t in TARGETS.items() if t["platform"] == sys.platform) if sys.platform in ("linux", "win32", "darwin") else "linux"
    parser.add_argument("--target", choices=TARGETS, default=here)
    target = TARGETS[parser.parse_args().target]
    manifest = pins()
    if not (ROOT / "frontend/dist/index.html").exists():
        sys.exit("build frontend/dist first (make desktop)")
    native = target["platform"] == sys.platform
    # Clean artifacts from older runtimes: the shell no longer bundles a JRE or PostgreSQL.
    for gone in ("jre", "app.jar", "postgres", "pgtools"):
        path = RUNTIME / gone
        if path.is_dir():
            shutil.rmtree(path)
        elif path.exists():
            path.unlink()

    shutil.rmtree(RUNTIME / "spa", ignore_errors=True)
    shutil.copytree(ROOT / "frontend/dist", RUNTIME / "spa")
    if not native:
        print(f"warning: no sidecars, a {target['os']} runtime built elsewhere cannot install their wheels", file=sys.stderr)
    served = sidecars(manifest, target) if native else []
    if target["os"] == "windows" and sys.platform == "win32":
        nsis_toolset(Path(os.environ["LOCALAPPDATA"]) / "tauri")
    print(f"runtime ready: embedded SQLite, sidecars: {', '.join(served) or 'none'}")


if __name__ == "__main__":
    main()
