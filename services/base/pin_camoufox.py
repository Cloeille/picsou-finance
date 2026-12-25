import hashlib
import os
import platform
import secrets
import shutil
import tempfile
from pathlib import Path

from camoufox import pkgman
from camoufox.addons import DefaultAddons, confirm_paths, get_addon_path
from camoufox.pkgman import CamoufoxFetcher, Version, unzip, webdl

CAMOUFOX_VERSION = '152.0.4'
CAMOUFOX_RELEASE = 'beta.30'
CAMOUFOX_SHA256 = {
    'x86_64': '5720d45b894ce1770543de024c6f10d514b38be560fa2dc3226b3d8586caf672',
    'arm64': '60447260af8bebdb0ec3f2aa72f687b879e5598367303de2e3fdbc7a5be8c124',
}

# Versioned AMO XPI URLs and SHA-256 digests for every DefaultAddons entry.
PINNED_ADDONS = {
    DefaultAddons.UBO: (
        'https://addons.mozilla.org/firefox/downloads/file/5316374/ublock_origin-1.77.4.xpi',
        '5ffd52b863d5a02a639423e90252f7a7f8866c5599e360970f4d1f69dfc4b74a',
    ),
}

# Camoufox ships the fonts of the three systems it can imitate, over two thirds of the installed browser
# for macOS and Windows. Every sidecar launches with os='linux', which names the Linux families only.
# Firefox still reads all three folders: five of those families (Noto Sans Armenian, Kannada, Myanmar and
# Oriya, Noto Serif Myanmar) took their light and bold weights from the macOS file of the same name. A
# page that measures them now sees what the Linux files hold.
UNUSED_FONTS = ('macos', 'windows')


def verify_sha256(stream, expected_sha256, label):
    stream.flush()
    stream.seek(0)
    digest = hashlib.sha256()
    while chunk := stream.read(1024 * 1024):
        digest.update(chunk)
    stream.seek(0)
    actual = digest.hexdigest()
    if actual != expected_sha256:
        raise ValueError(
            f'SHA-256 mismatch for {label}: expected {expected_sha256}, got {actual}'
        )
    return actual


class Pinned(CamoufoxFetcher):
    @staticmethod
    def get_platform_arch():
        machine = platform.machine().lower()
        architectures = {
            'x86_64': 'x86_64',
            'amd64': 'x86_64',
            'aarch64': 'arm64',
            'arm64': 'arm64',
        }
        try:
            return architectures[machine]
        except KeyError:
            raise RuntimeError(f'Unsupported architecture: {machine}') from None

    def fetch_latest(self):
        self._version_obj = Version(release=CAMOUFOX_RELEASE, version=CAMOUFOX_VERSION)
        self._url = (
            'https://github.com/daijro/camoufox/releases/download/'
            f'v{CAMOUFOX_VERSION}-{CAMOUFOX_RELEASE}/'
            f'camoufox-{CAMOUFOX_VERSION}-{CAMOUFOX_RELEASE}-lin.{self.arch}.zip'
        )

    def download_file(self, file, url):
        expected = CAMOUFOX_SHA256[self.arch]
        buffer = webdl(url, desc=f'Downloading Camoufox ({self.arch})', buffer=file)
        verify_sha256(buffer, expected, f'camoufox ({self.arch})')
        return buffer


def download_addons(addons=None):
    selected = list(DefaultAddons) if addons is None else list(addons)
    for addon in selected:
        if addon not in PINNED_ADDONS:
            raise KeyError(f'Unpinned Camoufox addon: {addon.name}')
        url, expected_sha256 = PINNED_ADDONS[addon]
        addon_path = Path(get_addon_path(addon.name))
        if addon_path.exists():
            confirm_paths([str(addon_path)])
            continue

        addon_path.parent.mkdir(parents=True, exist_ok=True)
        staging = addon_path.parent / f'.{addon.name}.{secrets.token_hex(12)}.tmp'
        staging.mkdir()
        try:
            with tempfile.NamedTemporaryFile() as xpi:
                webdl(url, desc=f'Downloading addon ({addon.name})', buffer=xpi, bar=False)
                verify_sha256(xpi, expected_sha256, f'addon {addon.name}')
                unzip(xpi, str(staging), f'Extracting addon ({addon.name})', bar=False)
            confirm_paths([str(staging)])
            os.replace(staging, addon_path)
        except Exception:
            shutil.rmtree(staging, ignore_errors=True)
            raise


def drop_unused_fonts():
    fonts = pkgman.INSTALL_DIR / 'fonts'
    if not any((fonts / 'linux').glob('*')):
        raise FileNotFoundError(f'No Linux fonts in {fonts}: the layout of the Camoufox archive changed')
    for system in UNUSED_FONTS:
        # A missing folder raises: a new Camoufox that renames it must not bring the fonts back unseen.
        shutil.rmtree(fonts / system)


def install():
    Pinned().install()
    # In the same image layer as the download: a later deletion would not make the image smaller.
    drop_unused_fonts()
    download_addons()


if __name__ == '__main__':
    install()
