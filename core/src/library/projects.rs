use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{LibraryError, Listing, Result, create_folder, disk, json_files, now, write};
use crate::measure::style::ReferenceStyle;
use crate::recipe::Recipe;

const MAX_NAME_LENGTH: usize = 80;

/// Holds the measurements of a reference image but never the image. See hard rule 2 in CLAUDE.md.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectDraft {
    pub name: String,
    pub recipe: Recipe,
    pub reference: Option<ReferenceStyle>,
}

impl ProjectDraft {
    fn validate(&self) -> std::result::Result<(), String> {
        if self.name.trim().is_empty() || self.name.chars().count() > MAX_NAME_LENGTH {
            return Err(format!("A project needs a name of up to {MAX_NAME_LENGTH} characters."));
        }
        self.recipe.validate().map_err(|error| error.to_string())?;
        self.reference.as_ref().map_or(Ok(()), ReferenceStyle::validate).map_err(|error| error.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Project {
    pub id: Uuid,
    #[serde(flatten)]
    pub draft: ProjectDraft,
    pub updated_at: String,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    #[serde(flatten)]
    draft: ProjectDraft,
    updated_at: String,
}

pub struct ProjectStore {
    folder: PathBuf,
}

impl ProjectStore {
    pub fn open(folder: PathBuf) -> Result<Self> {
        create_folder(&folder)?;
        Ok(Self { folder })
    }

    fn path(&self, id: Uuid) -> PathBuf {
        self.folder.join(format!("{}.json", id.simple()))
    }

    /// Newest first.
    pub fn list(&self) -> Result<Listing<Project>> {
        let (mut items, mut problems) = (Vec::new(), Vec::new());
        for path in json_files(&self.folder)? {
            match load(&path) {
                Ok(project) => items.push(project),
                Err(reason) => problems.push(format!("The project {} can't be read: {reason}", path.display())),
            }
        }
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
        Ok(Listing { items, problems })
    }

    /// Replaces the project that `id` names, or makes a new one.
    pub fn save(&self, draft: ProjectDraft, id: Option<Uuid>) -> Result<Project> {
        draft.validate().map_err(LibraryError::Invalid)?;
        if id.is_some_and(|id| !self.path(id).exists()) {
            return Err(LibraryError::NoSuchProject);
        }
        let id = id.unwrap_or_else(Uuid::new_v4);
        let stored = Stored { draft, updated_at: now() };
        let json = serde_json::to_vec_pretty(&stored).expect("a project is always valid JSON");
        write(&self.path(id), &json)?;
        Ok(Project { id, draft: stored.draft, updated_at: stored.updated_at })
    }

    pub fn delete(&self, id: Uuid) -> Result<()> {
        let path = self.path(id);
        std::fs::remove_file(&path).map_err(|reason| match reason.kind() {
            std::io::ErrorKind::NotFound => LibraryError::NoSuchProject,
            _ => disk(&path)(reason),
        })
    }
}

fn load(path: &std::path::Path) -> std::result::Result<Project, String> {
    let name = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
    let id = Uuid::parse_str(name).map_err(|_| "Its file name is not a project number.")?;
    let data = std::fs::read(path).map_err(|error| error.to_string())?;
    let Stored { draft, updated_at } = serde_json::from_slice(&data).map_err(|error| error.to_string())?;
    draft.validate()?;
    Ok(Project { id, draft, updated_at })
}
