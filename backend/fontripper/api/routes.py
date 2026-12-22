from dataclasses import asdict
from typing import Annotated

from fastapi import APIRouter, Depends, File, Form, HTTPException, Request, Response, UploadFile
from pydantic import BaseModel, Field, ValidationError

from fontripper import bases
from fontripper.bases import Base
from fontripper.catalog import store as catalog
from fontripper.checks.findings import Severity
from fontripper.export.package import checked_package, export
from fontripper.fitting.fit import fit
from fontripper.geometry.build import BaseMismatch
from fontripper.geometry.recipe import BaseRef, Recipe
from fontripper.licensing.gate import Attestation, Basis, FontRejected, evaluate, open_truetype
from fontripper.matching.rank import rank
from fontripper.measure.page import MAX_MARKS, UnreadableImage
from fontripper.measure.reference import Correction, InvalidCorrection, analyze
from fontripper.measure.segment import Segment
from fontripper.measure.style import ReferenceStyle
from fontripper.preview import describe, edited_preview, glyph_list, preview_font, start_location
from fontripper.projects import Project, ProjectDraft, ProjectStore
from fontripper.storage import UploadStore

# The largest bundled font is 4 MB; this leaves room for large CJK variable fonts.
MAX_FONT_BYTES = 30 * 1024 * 1024
MAX_LICENSE_BYTES = 256 * 1024
MAX_IMAGE_BYTES = 20 * 1024 * 1024

router = APIRouter(prefix="/api")


def upload_store(request: Request) -> UploadStore:
    return request.app.state.uploads


def project_store(request: Request) -> ProjectStore:
    return request.app.state.projects


Uploads = Annotated[UploadStore, Depends(upload_store)]
Projects = Annotated[ProjectStore, Depends(project_store)]


def _read(file: UploadFile, limit: int, label: str) -> bytes:
    data = file.file.read(limit + 1)
    if len(data) > limit:
        raise FontRejected("too_large", f"The {label} is larger than {limit // 1024:,} KB.")
    return data


def find_base(base_id: str, uploads: UploadStore) -> Base:
    base = bases.from_catalog(base_id) if base_id in catalog.entries() else uploads.load(base_id)
    if base is None:
        raise HTTPException(404, {"code": "base_not_found", "message": "That base font does not exist."})
    return base


@router.get("/catalog")
def list_catalog() -> list[dict]:
    return list(catalog.entries().values())


@router.get("/bases")
def list_bases(uploads: Uploads) -> list[dict]:
    return [describe(base) for base in [*map(bases.from_catalog, catalog.entries()), *uploads.list()]]


@router.get("/bases/{base_id}")
def get_base(base_id: str, uploads: Uploads) -> dict:
    return describe(find_base(base_id, uploads))


@router.get("/bases/{base_id}/license")
def get_license(base_id: str, uploads: Uploads) -> Response:
    return Response(find_base(base_id, uploads).license_text, media_type="text/plain; charset=utf-8")


@router.get("/bases/{base_id}/glyphs")
def get_glyphs(base_id: str, uploads: Uploads) -> list[dict]:
    return glyph_list(find_base(base_id, uploads))


@router.get("/bases/{base_id}/preview.ttf")
def get_preview_font(base_id: str, uploads: Uploads) -> Response:
    return Response(
        preview_font(find_base(base_id, uploads)),
        media_type="font/ttf",
        # Clients add the font's hash to the URL, so a changed file gets a new address.
        headers={"Cache-Control": "private, max-age=31536000, immutable"},
    )


@router.post("/uploads", status_code=201)
def upload_font(
    uploads: Uploads,
    font: Annotated[UploadFile, File()],
    license_confirmed: Annotated[bool, Form()] = False,
    attestation: Annotated[Attestation | None, Form()] = None,
    license_file: Annotated[UploadFile | None, File()] = None,
) -> dict:
    data = _read(font, MAX_FONT_BYTES, "font")
    approval = evaluate(
        data,
        catalog_hashes=catalog.ids_by_hash(),
        license_confirmed=license_confirmed,
        attestation=attestation,
    )
    if approval.basis is Basis.CATALOG:
        return describe(bases.from_catalog(catalog.ids_by_hash()[approval.sha256]))
    supplied = None
    if license_file:
        supplied = _read(license_file, MAX_LICENSE_BYTES, "license file").decode("utf-8", errors="replace")
    base = bases.from_upload(data, approval, supplied)
    uploads.save(base, approval)
    return describe(base)


class SegmentInput(BaseModel):
    text: str = Field(max_length=8)
    marks: list[int] = Field(min_length=1, max_length=20)
    line: int = Field(ge=0)


class CorrectionInput(BaseModel):
    angle: float = Field(ge=-45, le=45, allow_inf_nan=False)
    segments: list[SegmentInput] = Field(max_length=MAX_MARKS)


@router.post("/reference")
def analyze_reference(
    image: Annotated[UploadFile, File()],
    text: Annotated[str, Form(min_length=1, max_length=200)],
    correction: Annotated[str | None, Form()] = None,
) -> dict:
    """Measure an image. The image is discarded when the request ends, so corrections send it again."""
    parsed = None
    if correction:
        try:
            given = CorrectionInput.model_validate_json(correction)
        except ValidationError as error:
            raise InvalidCorrection("The letter boxes could not be read. Read the image again.") from error
        parsed = Correction(given.angle, [Segment(s.text, tuple(s.marks), s.line) for s in given.segments])
    data = image.file.read(MAX_IMAGE_BYTES + 1)
    if len(data) > MAX_IMAGE_BYTES:
        raise UnreadableImage(f"The image is larger than {MAX_IMAGE_BYTES // 1024 // 1024} MB.")
    return asdict(analyze(data, text, parsed))


@router.post("/match")
def match_bases(style: ReferenceStyle) -> list[dict]:
    return rank(style)


class FitInput(BaseModel):
    base: BaseRef
    reference: ReferenceStyle


@router.post("/fit")
def fit_axes(request: FitInput, uploads: Uploads) -> dict:
    base = find_base(request.base.id, uploads)
    if request.base.sha256 != base.sha256:
        raise BaseMismatch("The base font has changed. Reload the page and try again.")
    font = open_truetype(base.data)
    return asdict(fit(font, start_location(base, font), request.reference))


class PreviewInput(BaseModel):
    recipe: Recipe
    text: str | None = Field(default=None, max_length=5000)
    """Limits the font to these letters. Without it, the font has every glyph."""


@router.post("/preview")
def preview_edits(request: PreviewInput, uploads: Uploads) -> Response:
    base = find_base(request.recipe.base.id, uploads)
    return Response(edited_preview(base, request.recipe, request.text), media_type="font/ttf")


@router.post("/check")
def check_font(recipe: Recipe, uploads: Uploads) -> dict:
    _, findings = checked_package(find_base(recipe.base.id, uploads), recipe)
    return {
        "blocked": any(f.severity is Severity.ERROR for f in findings),
        "findings": [asdict(f) for f in findings],
    }


@router.post("/export")
def export_font(recipe: Recipe, uploads: Uploads) -> Response:
    package = export(find_base(recipe.base.id, uploads), recipe)
    return Response(
        package.archive,
        media_type="application/zip",
        headers={"Content-Disposition": f'attachment; filename="{package.filename}"'},
    )


def _require_project(project: Project | None) -> Project:
    if project is None:
        raise HTTPException(404, {"code": "project_not_found", "message": "That project no longer exists."})
    return project


@router.get("/projects")
def list_projects(projects: Projects) -> list[Project]:
    return projects.list()


@router.post("/projects", status_code=201)
def create_project(draft: ProjectDraft, projects: Projects) -> Project:
    return projects.save(draft)


@router.put("/projects/{project_id}")
def update_project(project_id: str, draft: ProjectDraft, projects: Projects) -> Project:
    _require_project(projects.get(project_id))
    return projects.save(draft, project_id)


@router.delete("/projects/{project_id}", status_code=204)
def delete_project(project_id: str, projects: Projects) -> None:
    if not projects.delete(project_id):
        _require_project(None)
