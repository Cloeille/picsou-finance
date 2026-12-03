"""Reads Firefox's accessibility tree and prints what the relogin needs as JSON.

Run with Debian's /usr/bin/python3 (`python3-gi` is not importable by the
image's own Python), never imported. The environment carries the display's own
DBUS_SESSION_BUS_ADDRESS and DISPLAY. Like a screen reader it only reads: roles,
names, DOM ids and screen extents. Field values and page text are never output
(an alert's text only as a length).

Output: {"elements": [{role, id, name, autocomplete, invalid, x, y, w, h, text_len}],
         "url": str | null, "titles": [str]}
"""

import json
import sys

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

ROLES = {"entry", "password text", "push button", "radio button", "alert"}
MAX_DEPTH = 60
MAX_NODES = 30000


def extents(node):
    box = node.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
    return box.x, box.y, box.width, box.height


def text_length(node, depth=0):
    """How much text sits in the node, recursively, as a number only."""
    try:
        total = len(node.get_name() or "")
        if depth < 3:
            for i in range(node.get_child_count()):
                total += text_length(node.get_child_at_index(i), depth + 1)
        return total
    except Exception:
        return 0


def scan():
    elements, titles, urls, budget = [], [], [], [MAX_NODES]

    def walk(node, depth):
        if node is None or depth > MAX_DEPTH or budget[0] <= 0:
            return
        budget[0] -= 1
        try:
            role = node.get_role_name()
            if role == "frame":
                titles.append(node.get_name() or "")
            elif role == "document web":
                url = node.get_document_iface().get_document_attribute_value("DocURL")
                if url:
                    urls.append(url)
            elif role in ROLES:
                x, y, w, h = extents(node)
                if w > 0 and h > 0:
                    attrs = node.get_attributes() or {}
                    elements.append({
                        "role": role, "id": attrs.get("id", ""), "name": node.get_name() or "",
                        "autocomplete": attrs.get("autocomplete", ""), "invalid": attrs.get("invalid", ""),
                        "x": x + w // 2, "y": y + h // 2, "w": w, "h": h,
                        "text_len": text_length(node) if role == "alert" else 0,
                    })
            for i in range(node.get_child_count()):
                walk(node.get_child_at_index(i), depth + 1)
        except Exception:
            return

    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if app is not None and "irefox" in (app.get_name() or ""):
            walk(app, 0)
    return {"elements": elements, "url": urls[0] if urls else None, "titles": titles}


if __name__ == "__main__":
    json.dump(scan(), sys.stdout)
    sys.stdout.write("\n")
