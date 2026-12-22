"""Uploaded base fonts: files on disk, license records in SQLite."""

import json
import os
import sqlite3
from collections.abc import Iterator
from contextlib import contextmanager
from datetime import UTC, datetime
from pathlib import Path

from fontripper.bases import Base
from fontripper.licensing.gate import Approval, Basis
from fontripper.licensing.notices import License

SCHEMA = """
CREATE TABLE IF NOT EXISTS uploads (
    id TEXT PRIMARY KEY,
    sha256 TEXT NOT NULL UNIQUE,
    family TEXT NOT NULL,
    license TEXT NOT NULL,
    license_file TEXT NOT NULL,
    license_text BLOB NOT NULL,
    copyright TEXT NOT NULL,
    reserved_font_names TEXT NOT NULL,
    trademarks TEXT NOT NULL,
    basis TEXT NOT NULL,
    attestation TEXT,
    approved_at TEXT NOT NULL
)
"""


def data_directory() -> Path:
    return Path(os.environ.get("FONTRIPPER_DATA", "data"))


class Database:
    def __init__(self, root: Path):
        root.mkdir(parents=True, exist_ok=True)
        self._path = root / "fontripper.db"

    @contextmanager
    def connect(self) -> Iterator[sqlite3.Connection]:
        db = sqlite3.connect(self._path)
        db.row_factory = sqlite3.Row
        try:
            with db:
                yield db
        finally:
            db.close()


class UploadStore:
    def __init__(self, database: Database, root: Path):
        self._database = database
        self.fonts = root / "uploads"
        self.fonts.mkdir(parents=True, exist_ok=True)
        with database.connect() as db:
            db.execute(SCHEMA)

    def save(self, base: Base, approval: Approval) -> None:
        (self.fonts / f"{base.sha256}.ttf").write_bytes(base.data)
        with self._database.connect() as db:
            db.execute(
                "INSERT OR REPLACE INTO uploads VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                (
                    base.id,
                    base.sha256,
                    base.family,
                    base.license,
                    base.license_file,
                    base.license_text,
                    json.dumps(base.copyright),
                    json.dumps(base.reserved_font_names),
                    json.dumps(base.trademarks),
                    approval.basis,
                    approval.attestation,
                    datetime.now(UTC).isoformat(timespec="seconds"),
                ),
            )

    def load(self, base_id: str) -> Base | None:
        with self._database.connect() as db:
            row = db.execute("SELECT * FROM uploads WHERE id = ?", (base_id,)).fetchone()
        return self._base(row) if row else None

    def list(self) -> list[Base]:
        with self._database.connect() as db:
            rows = db.execute("SELECT * FROM uploads ORDER BY family, id").fetchall()
        return [self._base(row) for row in rows]

    def _base(self, row: sqlite3.Row) -> Base:
        return Base(
            id=row["id"],
            family=row["family"],
            sha256=row["sha256"],
            data=(self.fonts / f"{row['sha256']}.ttf").read_bytes(),
            license=License(row["license"]),
            license_file=row["license_file"],
            license_text=row["license_text"],
            copyright=json.loads(row["copyright"]),
            reserved_font_names=json.loads(row["reserved_font_names"]),
            trademarks=json.loads(row["trademarks"]),
            basis=Basis(row["basis"]),
        )
