import uuid
from datetime import UTC, datetime

from pydantic import BaseModel, Field

from fontripper.geometry.recipe import Recipe
from fontripper.measure.style import ReferenceStyle
from fontripper.storage import Database

SCHEMA = """
CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    recipe TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    reference TEXT
)
"""


class ProjectDraft(BaseModel):
    name: str = Field(min_length=1, max_length=80)
    recipe: Recipe
    reference: ReferenceStyle | None = None


class Project(ProjectDraft):
    id: str
    updated_at: str


class ProjectStore:
    def __init__(self, database: Database):
        self._database = database
        with database.connect() as db:
            db.execute(SCHEMA)
            # Databases from before reference measurement lack this column.
            if "reference" not in {row["name"] for row in db.execute("PRAGMA table_info(projects)")}:
                db.execute("ALTER TABLE projects ADD COLUMN reference TEXT")

    def list(self) -> list[Project]:
        with self._database.connect() as db:
            rows = db.execute("SELECT * FROM projects ORDER BY updated_at DESC, id").fetchall()
        return [self._project(row) for row in rows]

    def get(self, project_id: str) -> Project | None:
        with self._database.connect() as db:
            row = db.execute("SELECT * FROM projects WHERE id = ?", (project_id,)).fetchone()
        return self._project(row) if row else None

    def save(self, draft: ProjectDraft, project_id: str | None = None) -> Project:
        project = Project(
            id=project_id or uuid.uuid4().hex,
            name=draft.name,
            recipe=draft.recipe,
            reference=draft.reference,
            updated_at=datetime.now(UTC).isoformat(),
        )
        with self._database.connect() as db:
            db.execute(
                "INSERT OR REPLACE INTO projects (id, name, recipe, updated_at, reference) VALUES (?, ?, ?, ?, ?)",
                (
                    project.id,
                    project.name,
                    project.recipe.model_dump_json(),
                    project.updated_at,
                    project.reference.model_dump_json() if project.reference else None,
                ),
            )
        return project

    def delete(self, project_id: str) -> bool:
        with self._database.connect() as db:
            return db.execute("DELETE FROM projects WHERE id = ?", (project_id,)).rowcount > 0

    @staticmethod
    def _project(row) -> Project:
        return Project(
            id=row["id"],
            name=row["name"],
            recipe=Recipe.model_validate_json(row["recipe"]),
            reference=ReferenceStyle.model_validate_json(row["reference"]) if row["reference"] else None,
            updated_at=row["updated_at"],
        )
