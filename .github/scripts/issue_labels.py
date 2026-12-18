"""Labels a new issue gets when the form that opened it did not set them.

  TITLE="<issue title>" LABELS='["bug"]' AUTHOR_ASSOCIATION=<author_association> issue_labels.py

Prints the labels to add, comma separated, or nothing.

- Type: the in-app "report a broken connector" button opens issues/new without a template, so no
  form label applies. An issue with no type label (bug, enhancement, documentation, question) gets
  one from its title.
- `awaiting-go`: a feature proposal from outside the maintainers waits for a maintainer go, and a
  maintainer removes the label to give it. Contributors cannot set labels, so this does it.
"""

import json
import os
import re

TYPES = {"bug", "enhancement", "documentation", "question"}
MAINTAINERS = {"OWNER", "MEMBER", "COLLABORATOR"}
AWAITING_GO = "awaiting-go"
FROM_TITLE = (
    (re.compile(r"^(Broken bank connector:|fix[(:])", re.I), "bug"),
    (re.compile(r"^((feat|refactor)[(:]|Connector (request|proposal))", re.I), "enhancement"),
    (re.compile(r"^docs[(:]", re.I), "documentation"),
)


def labels_to_add(title, labels, author_association):
    have = set(labels)
    if not have & TYPES:
        inferred = next((label for pattern, label in FROM_TITLE if pattern.match(title)), None)
        if inferred:
            have.add(inferred)
    if "enhancement" in have and author_association not in MAINTAINERS:
        have.add(AWAITING_GO)
    return sorted(have - set(labels))


def main():
    added = labels_to_add(os.environ.get("TITLE", ""), json.loads(os.environ.get("LABELS") or "[]"),
                          os.environ.get("AUTHOR_ASSOCIATION", ""))
    print(",".join(added))


if __name__ == "__main__":
    main()
