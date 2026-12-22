"""Blocks export names that a base font's license or trademarks do not allow."""

import re

FAMILY_PATTERN = re.compile(r"[A-Za-z][A-Za-z0-9]*(?:[ -][A-Za-z0-9]+)*")
# Shorter names, such as "M+", would match inside almost any word.
MIN_SUBSTRING_LENGTH = 4


class NameBlocked(Exception):
    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code
        self.message = message


def _squash(name: str) -> str:
    return re.sub(r"[\W_]", "", name).casefold()


def _words(name: str) -> list[str]:
    return [w.casefold() for w in re.findall(r"[A-Z]+(?![a-z])|[A-Z]?[a-z]+|\d+", name)]


def _contains_words(name: str, protected: str) -> bool:
    words, target = _words(name), _squash(protected)
    return bool(target) and any(
        "".join(words[i:j]) == target for i in range(len(words)) for j in range(i + 1, len(words) + 1)
    )


def _contains_reserved(name: str, reserved: str) -> bool:
    squashed = _squash(reserved)
    if len(squashed) >= MIN_SUBSTRING_LENGTH:
        return squashed in _squash(name)
    return reserved.casefold() in name.casefold().split() or _contains_words(name, reserved)


def check_export_name(family: str, style: str, *, reserved: list[str], protected: list[str]) -> None:
    """Raise NameBlocked if the name is malformed or uses a name that belongs to the base font.

    Reserved Font Names match anywhere in the name. Family names and trademarks match only as whole
    words, because a base such as "Inter" would otherwise block names like "Winter".
    """
    for label, value in (("Family name", family), ("Style name", style)):
        if not FAMILY_PATTERN.fullmatch(value):
            raise NameBlocked(
                "invalid_name",
                f"{label} must start with a letter and use only A-Z, 0-9, and single spaces or hyphens.",
            )
    full_name = f"{family} {style}"
    for name in reserved:
        if _contains_reserved(full_name, name):
            raise NameBlocked(
                "reserved_font_name",
                f'"{name}" is a Reserved Font Name of the base font. '
                "The Open Font License does not allow a modified version to use it. Choose another name.",
            )
    for name in protected:
        if _contains_words(full_name, name):
            raise NameBlocked(
                "base_font_name",
                f'"{name}" is the name or a trademark of the base font. Choose a name that does not include it.',
            )
