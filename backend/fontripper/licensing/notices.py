"""Reads license declarations and reserved names from font metadata and license files."""

import re
from enum import StrEnum

from fontTools.ttLib import TTFont

COPYRIGHT, TRADEMARK, LICENSE, LICENSE_URL = 0, 7, 13, 14


class License(StrEnum):
    OFL = "OFL-1.1"
    APACHE = "Apache-2.0"
    OTHER = "other"


_TEXT_PATTERNS = {
    License.OFL: re.compile(r"\bSIL\s+Open\s+Font\s+License\b", re.I),
    License.APACHE: re.compile(r"\bApache\s+License,?\s+(Version\s+)?2\.0\b", re.I),
}
_URL_PATTERNS = {
    License.OFL: re.compile(r"^https?://(scripts\.sil\.org/OFL|(www\.)?openfontlicense\.org)\b", re.I),
    License.APACHE: re.compile(r"^https?://(www\.)?apache\.org/licenses/LICENSE-2\.0\b", re.I),
}
_NEGATED = re.compile(r"\b(not|never|no longer)\b[^.]{0,60}\b(Open\s+Font|Apache)\s+License\b", re.I)

_FILE_HEADINGS = {
    License.OFL: re.compile(r"SIL\s+OPEN\s+FONT\s+LICENSE\s+Version\s+1\.1"),
    License.APACHE: re.compile(r"Apache\s+License\s+Version\s+2\.0"),
}


def license_of_file(text: str) -> License:
    found = [lic for lic, heading in _FILE_HEADINGS.items() if heading.search(text)]
    return found[0] if len(found) == 1 else License.OTHER


def name_records(font: TTFont, name_id: int) -> list[str]:
    """Distinct values for a name ID, preferred English record first."""
    preferred = font["name"].getDebugName(name_id)
    values = [preferred] if preferred else []
    values += [r.toUnicode(errors="replace") for r in font["name"].names if r.nameID == name_id]
    return [v for v in dict.fromkeys(v.strip() for v in values) if v]


def declared_license(font: TTFont) -> License | None:
    """The open license declared by name IDs 13 and 14, or None if absent or contradictory."""
    texts, urls = name_records(font, LICENSE), name_records(font, LICENSE_URL)
    if any(_NEGATED.search(t) for t in texts):
        return None
    # A license text that names no open license outranks an open license URL:
    # foundries can link to a license page while shipping proprietary terms in ID 13.
    if texts and not any(p.search(texts[0]) for p in _TEXT_PATTERNS.values()):
        return None
    found = {lic for lic, p in _TEXT_PATTERNS.items() if any(p.search(t) for t in texts)}
    found |= {lic for lic, p in _URL_PATTERNS.items() if any(p.search(u) for u in urls)}
    return found.pop() if len(found) == 1 else None


_RFN_CLAUSE = re.compile(
    # "with" separates a declaration from the OFL body, which only says "the Reserved Font Name(s)".
    r"\bwith\s+(?:the\s+)?Reserved\s+Font\s+Names?\s*:?\s*(.+?)"
    r"(?=This\s+Font\s+Software|All\s+Rights\s+Reserved|^\s*Copyright|\n\s*\n|\Z)",
    re.I | re.S | re.M,
)
_QUOTED = re.compile(r"\"([^\"]+)\"|“([^”]+)”|‘([^’]+)’|(?<!\w)'([^']+)'(?!\w)")


def reserved_font_names(*texts: str) -> list[str]:
    names: list[str] = []
    for text in texts:
        for clause in _RFN_CLAUSE.findall(text):
            quoted = ["".join(groups) for groups in _QUOTED.findall(clause)]
            if not quoted:
                first_sentence = re.split(r"[.;\n]", clause, maxsplit=1)[0]
                quoted = re.split(r",|\band\b", first_sentence)
            names += [n.strip(" .,") for n in quoted]
    return list(dict.fromkeys(n for n in names if n))


_TRADEMARK = re.compile(r"^\s*[\"“]?(.+?)[\"”]?\s+(?:is|are)\s+(?:an?\s+)?(?:registered\s+)?trademarks?\b", re.I)


def trademark_names(*texts: str) -> list[str]:
    names: list[str] = []
    for text in texts:
        for sentence in re.split(r"(?<=[.;])\s+|\n", text):
            if match := _TRADEMARK.match(sentence):
                names += [n.strip(' "“”.,®™') for n in re.split(r",|\band\b", match[1])]
    return list(dict.fromkeys(n for n in names if n))
