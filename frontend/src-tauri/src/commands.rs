//! Everything the interface can ask for.

use fontripper_core::checks::{Finding, Severity};
use fontripper_core::export::build;
use fontripper_core::fitting::{Fit, fit};
use fontripper_core::library::{Listing, Project, ProjectDraft, Statement};
use fontripper_core::matching::{Match, rank};
use fontripper_core::measure::reference::{Analysis, Correction, analyze};
use fontripper_core::measure::style::ReferenceStyle;
use fontripper_core::preview::{Description, Glyph, describe, glyph_list, preview_font};
use fontripper_core::recipe::{BaseRef, Recipe};
use serde::{Deserialize, Serialize};
use tauri::ipc::{Request, Response};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use uuid::Uuid;

use crate::failure::Failure;
use crate::payload::Payload;
use crate::state::{Library, State};

type Answer<T> = Result<T, Failure>;

/// Runs font work away from the threads that keep the window responsive. A panic becomes an error, because the
/// interface would otherwise wait forever for an answer.
async fn run<T: Send + 'static>(
    app: AppHandle,
    work: impl FnOnce(&Library) -> Answer<T> + Send + 'static,
) -> Answer<T> {
    let task = tauri::async_runtime::spawn_blocking(move || work(app.state::<State>().library()?));
    task.await.unwrap_or_else(|_| {
        Err(Failure::new("unexpected", "Something went wrong inside FontRipper. Undo the last change and try again."))
    })
}

#[tauri::command]
pub async fn list_bases(app: AppHandle) -> Answer<Listing<Description>> {
    run(app, |library| {
        let Listing { items, problems } = library.fonts.list();
        let items = items.iter().map(|base| describe(base)).collect::<Result<_, _>>()?;
        Ok(Listing { items, problems })
    })
    .await
}

#[tauri::command]
pub async fn list_glyphs(app: AppHandle, id: String) -> Answer<Vec<Glyph>> {
    run(app, move |library| Ok(glyph_list(&*library.base(&id)?)?)).await
}

#[tauri::command]
pub async fn license_text(app: AppHandle, id: String) -> Answer<String> {
    run(app, move |library| Ok(String::from_utf8_lossy(&library.base(&id)?.license_text).into_owned())).await
}

#[tauri::command]
pub async fn base_font(app: AppHandle, id: String) -> Answer<Response> {
    run(app, move |library| Ok(Response::new(preview_font(&*library.base(&id)?)?))).await
}

/// Files: the font, and the license file if there is one.
#[tauri::command]
pub async fn upload_font(app: AppHandle, request: Request<'_>) -> Answer<Description> {
    let Payload { details, files } = Payload::<Statement>::read(request.body())?;
    run(app, move |library| {
        let mut files = files.into_iter();
        let font = files.next().unwrap_or_default();
        let license = files.next().map(|license| String::from_utf8_lossy(&license).into_owned());
        Ok(describe(&*library.fonts.add(font, details, license)?)?)
    })
    .await
}

#[derive(Deserialize)]
struct Reading {
    text: String,
    correction: Option<Correction>,
}

/// The image is dropped when this returns, so a correction sends it again.
#[tauri::command]
pub async fn analyze_reference(app: AppHandle, request: Request<'_>) -> Answer<Analysis> {
    let Payload { details, files } = Payload::<Reading>::read(request.body())?;
    let image = files.into_iter().next().unwrap_or_default();
    run(app, move |_| Ok(analyze(&image, &details.text, details.correction.as_ref())?)).await
}

#[tauri::command]
pub async fn match_bases(app: AppHandle, style: ReferenceStyle) -> Answer<Vec<Match>> {
    run(app, move |_| {
        style.validate()?;
        Ok(rank(&style))
    })
    .await
}

#[tauri::command]
pub async fn fit_axes(app: AppHandle, base: BaseRef, style: ReferenceStyle) -> Answer<Fit> {
    run(app, move |library| {
        style.validate()?;
        let found = library.base(&base.id)?;
        if found.sha256 != base.sha256 {
            return Err(Failure::new("base_mismatch", "The base font has changed. Restart FontRipper and try again."));
        }
        Ok(fit(&found.data, &found.start_location()?, &style)?)
    })
    .await
}

#[tauri::command]
pub async fn edited_font(app: AppHandle, recipe: Recipe) -> Answer<Response> {
    run(app, move |library| {
        recipe.validate()?;
        Ok(Response::new(library.previews.edited(&*library.base(&recipe.base.id)?, &recipe)?))
    })
    .await
}

#[derive(Serialize)]
pub struct CheckReport {
    blocked: bool,
    findings: Vec<Finding>,
}

#[tauri::command]
pub async fn check_font(app: AppHandle, recipe: Recipe) -> Answer<CheckReport> {
    run(app, move |library| {
        let checked = build(&*library.base(&recipe.base.id)?, &recipe)?;
        let findings = checked.findings().to_vec();
        Ok(CheckReport { blocked: findings.iter().any(|finding| finding.severity == Severity::Error), findings })
    })
    .await
}

/// Asks where to save the ZIP file. Returns its path, or nothing if the user cancels.
#[tauri::command]
pub async fn export_font(app: AppHandle, window: WebviewWindow, recipe: Recipe) -> Answer<Option<String>> {
    run(app, move |library| {
        let package = build(&*library.base(&recipe.base.id)?, &recipe)?.into_package()?;
        let dialog = window.dialog().file().set_parent(&window).set_title("Export font");
        let chosen = dialog.add_filter("ZIP file", &["zip"]).set_file_name(&package.filename).blocking_save_file();
        let Some(path) = chosen.and_then(|path| path.into_path().ok()) else {
            return Ok(None);
        };
        std::fs::write(&path, &package.archive).map_err(|reason| {
            Failure::new("cannot_save", format!("The font can't be saved to {}: {reason}", path.display()))
        })?;
        Ok(Some(path.display().to_string()))
    })
    .await
}

#[tauri::command]
pub async fn list_projects(app: AppHandle) -> Answer<Listing<Project>> {
    run(app, |library| Ok(library.projects.list()?)).await
}

#[tauri::command]
pub async fn save_project(app: AppHandle, draft: ProjectDraft, id: Option<Uuid>) -> Answer<Project> {
    run(app, move |library| Ok(library.projects.save(draft, id)?)).await
}

#[tauri::command]
pub async fn delete_project(app: AppHandle, id: Uuid) -> Answer<()> {
    run(app, move |library| Ok(library.projects.delete(id)?)).await
}

/// Returns true if the user agrees to lose their changes.
#[tauri::command]
pub async fn confirm_discard(app: AppHandle, window: WebviewWindow) -> Answer<bool> {
    run(app, move |_| {
        let question = window.dialog().message("Discard unsaved changes to this project?").title("FontRipper");
        let buttons = MessageDialogButtons::OkCancelCustom("Discard changes".into(), "Keep editing".into());
        Ok(question.kind(MessageDialogKind::Warning).buttons(buttons).parent(&window).blocking_show())
    })
    .await
}
