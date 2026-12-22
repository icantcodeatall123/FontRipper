use std::path::Path;
use std::sync::Arc;

use fontripper_core::base::Base;
use fontripper_core::library::{FontStore, ProjectStore};
use fontripper_core::preview::Previews;

use crate::failure::Failure;

pub struct Library {
    pub fonts: FontStore,
    pub projects: ProjectStore,
    pub previews: Previews,
}

impl Library {
    fn open(folder: &Path) -> Result<Self, Failure> {
        Ok(Self {
            fonts: FontStore::open(folder.join("fonts"))?,
            projects: ProjectStore::open(folder.join("projects"))?,
            previews: Previews::default(),
        })
    }

    pub fn base(&self, id: &str) -> Result<Arc<Base>, Failure> {
        self.fonts.find(id).ok_or_else(|| Failure::new("base_not_found", "That base font does not exist."))
    }
}

/// Keeps the reason if the folder cannot be used, so that the window can open and show it.
pub struct State(Result<Library, Failure>);

impl State {
    pub fn open(folder: &Path) -> Self {
        Self(Library::open(folder))
    }

    pub fn library(&self) -> Result<&Library, Failure> {
        self.0.as_ref().map_err(Failure::clone)
    }
}
