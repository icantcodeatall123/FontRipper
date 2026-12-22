from pathlib import Path

from fastapi import FastAPI, Request
from fastapi.responses import JSONResponse

from fontripper.api.routes import router
from fontripper.export.package import ChecksFailed
from fontripper.fitting.fit import CannotFit
from fontripper.geometry.build import BaseMismatch
from fontripper.geometry.instance import InvalidLocation
from fontripper.geometry.operations import CannotEdit
from fontripper.licensing.gate import FontRejected
from fontripper.licensing.reserved_names import NameBlocked
from fontripper.measure.page import UnreadableImage
from fontripper.measure.reference import InvalidCorrection
from fontripper.projects import ProjectStore
from fontripper.storage import Database, UploadStore, data_directory


def _error(code: str, message: str) -> JSONResponse:
    return JSONResponse({"detail": {"code": code, "message": message}}, status_code=422)


def create_app(data: Path | None = None) -> FastAPI:
    app = FastAPI(title="FontRipper")
    root = data or data_directory()
    database = Database(root)
    app.state.uploads = UploadStore(database, root)
    app.state.projects = ProjectStore(database)
    app.include_router(router)

    @app.exception_handler(FontRejected)
    @app.exception_handler(NameBlocked)
    def rejected(_: Request, error: FontRejected | NameBlocked) -> JSONResponse:
        return _error(error.code, error.message)

    @app.exception_handler(InvalidLocation)
    def invalid_location(_: Request, error: InvalidLocation) -> JSONResponse:
        return _error("invalid_location", str(error))

    @app.exception_handler(UnreadableImage)
    @app.exception_handler(InvalidCorrection)
    def unusable_reference(_: Request, error: UnreadableImage | InvalidCorrection) -> JSONResponse:
        return _error("unusable_reference", str(error))

    @app.exception_handler(CannotFit)
    def cannot_fit(_: Request, error: CannotFit) -> JSONResponse:
        return _error("cannot_fit", str(error))

    @app.exception_handler(CannotEdit)
    def cannot_edit(_: Request, error: CannotEdit) -> JSONResponse:
        return _error("cannot_edit", str(error))

    @app.exception_handler(ChecksFailed)
    def checks_failed(_: Request, error: ChecksFailed) -> JSONResponse:
        return _error("checks_failed", str(error))

    @app.exception_handler(BaseMismatch)
    def base_mismatch(_: Request, error: BaseMismatch) -> JSONResponse:
        return _error("base_mismatch", str(error))

    return app
