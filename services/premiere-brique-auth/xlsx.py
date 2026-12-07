"""A minimal, bounded reader for the `.xlsx` exports La Première Brique produces.

Standard library only (`zipfile` and `xml.etree`), so the shared sidecar base gains no
dependency. It reads cell values as text, by sheet name, and nothing else: no styles,
no formulas, no dates as numbers (LPB writes its dates as `JJ/MM/AAAA` text).

The file comes from LPB's S3 bucket, not from the member, but it is still untrusted
input: its size, the number of entries and the uncompressed size are capped, and a
document type declaration (the vector of XML entity expansion) is refused.
"""

import io
import re
import zipfile
import zlib
from xml.etree import ElementTree
from xml.parsers import expat

MAX_FILE_BYTES = 10 * 1024 * 1024
MAX_ENTRIES = 200
MAX_UNCOMPRESSED_BYTES = 80 * 1024 * 1024
MAX_ROWS = 50_000
MAX_COLUMNS = 200

_MAIN = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
_REL = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"
_PKG_REL = "{http://schemas.openxmlformats.org/package/2006/relationships}"
_COLUMN = re.compile(r"^([A-Z]{1,3})\d+$")


class XlsxError(Exception):
    """The bytes are not a workbook this reader accepts."""


def _refuse_declaration(*_: object) -> None:
    raise XlsxError("document type declaration refused")


def _xml(archive: zipfile.ZipFile, name: str) -> ElementTree.Element:
    try:
        data = archive.read(name)
    except KeyError as exc:
        raise XlsxError(f"missing {name}") from exc
    except (zipfile.BadZipFile, zlib.error, EOFError, OSError, RuntimeError, NotImplementedError) as exc:
        # A bad CRC, a corrupt or encrypted member: the archive opened, its content did not.
        raise XlsxError(f"unreadable {name}") from exc
    # A first pass through expat refuses any document type or entity declaration, whatever the
    # encoding (a byte search would miss a UTF-16 one); then ElementTree builds the tree.
    check = expat.ParserCreate()
    check.StartDoctypeDeclHandler = _refuse_declaration
    check.EntityDeclHandler = _refuse_declaration
    try:
        check.Parse(data, True)
        return ElementTree.fromstring(data)
    except (expat.ExpatError, ElementTree.ParseError) as exc:
        raise XlsxError(f"unreadable {name}") from exc


def _column_index(reference: str) -> int:
    match = _COLUMN.match(reference)
    if not match:
        raise XlsxError("bad cell reference")
    index = 0
    for letter in match.group(1):
        index = index * 26 + ord(letter) - ord("A") + 1
    return index - 1


def _text(element: ElementTree.Element | None) -> str:
    # A shared or inline string may be split into runs (<r><t>…</t></r>).
    if element is None:
        return ""
    return "".join(t.text or "" for t in element.iter(f"{_MAIN}t"))


def read_sheets(data: bytes) -> dict[str, list[list[str]]]:
    """Every sheet as rows of text cells, keyed by sheet name. Empty cells are ''."""
    if len(data) > MAX_FILE_BYTES:
        raise XlsxError("file too large")
    try:
        archive = zipfile.ZipFile(io.BytesIO(data))
    except zipfile.BadZipFile as exc:
        raise XlsxError("not a zip archive") from exc
    with archive:
        entries = archive.infolist()
        if len(entries) > MAX_ENTRIES or sum(e.file_size for e in entries) > MAX_UNCOMPRESSED_BYTES:
            raise XlsxError("archive too large")

        shared: list[str] = []
        if "xl/sharedStrings.xml" in archive.namelist():
            shared = [_text(si) for si in _xml(archive, "xl/sharedStrings.xml").iter(f"{_MAIN}si")]

        targets = {
            rel.get("Id"): rel.get("Target", "")
            for rel in _xml(archive, "xl/_rels/workbook.xml.rels").iter(f"{_PKG_REL}Relationship")
        }
        sheets: dict[str, list[list[str]]] = {}
        for sheet in _xml(archive, "xl/workbook.xml").iter(f"{_MAIN}sheet"):
            target = targets.get(sheet.get(f"{_REL}id"), "")
            path = target.lstrip("/") if target.startswith("/") else "xl/" + target
            sheets[sheet.get("name", "")] = _rows(_xml(archive, path), shared)
        return sheets


def _rows(root: ElementTree.Element, shared: list[str]) -> list[list[str]]:
    rows: list[list[str]] = []
    for row in root.iter(f"{_MAIN}row"):
        if len(rows) >= MAX_ROWS:
            raise XlsxError("too many rows")
        cells: dict[int, str] = {}
        for position, cell in enumerate(row.iter(f"{_MAIN}c")):
            # LPB omits empty cells, so a cell's column comes from its reference.
            reference = cell.get("r")
            column = _column_index(reference) if reference else position
            if column >= MAX_COLUMNS:
                raise XlsxError("too many columns")
            kind = cell.get("t")
            if kind == "s":
                try:
                    value = shared[int(_text_of(cell, "v"))]
                except (ValueError, IndexError) as exc:
                    raise XlsxError("bad shared string index") from exc
            elif kind == "inlineStr":
                value = _text(cell.find(f"{_MAIN}is"))
            else:
                value = _text_of(cell, "v")
            cells[column] = value.strip()
        width = max(cells) + 1 if cells else 0
        rows.append([cells.get(i, "") for i in range(width)])
    return rows


def _text_of(cell: ElementTree.Element, tag: str) -> str:
    child = cell.find(f"{_MAIN}{tag}")
    return child.text or "" if child is not None else ""
