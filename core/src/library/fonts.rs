use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::{Listing, Result, create_folder, disk, json_files, now, write};
use crate::base::Base;
use crate::catalog;
use crate::licensing::{Attestation, Refusal, evaluate};

/// The largest bundled font is 4 MB. This leaves room for large variable fonts for Chinese, Japanese, and Korean.
pub const MAX_FONT_BYTES: usize = 30 * 1024 * 1024;
pub const MAX_LICENSE_BYTES: usize = 256 * 1024;

/// What the user said about their rights to one font file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Statement {
    #[serde(default)]
    pub license_confirmed: bool,
    #[serde(default)]
    pub attestation: Option<Attestation>,
}

/// Stored next to the font. Everything else is read from the font again, so it cannot drift from the file.
#[derive(Serialize, Deserialize)]
struct Record {
    #[serde(flatten)]
    statement: Statement,
    license: Option<String>,
    approved_at: String,
}

/// The bundled fonts, and the ones that the user added.
pub struct FontStore {
    folder: PathBuf,
    added: Mutex<BTreeMap<String, Arc<Base>>>,
    problems: Vec<String>,
}

impl FontStore {
    pub fn open(folder: PathBuf) -> Result<Self> {
        create_folder(&folder)?;
        let read = |record: PathBuf| {
            approved(&record).map_err(|reason| format!("The added font {} can't be used: {reason}", record.display()))
        };
        let (mut added, mut problems) = (BTreeMap::new(), Vec::new());
        for result in json_files(&folder)?.into_par_iter().map(read).collect::<Vec<_>>() {
            match result {
                Ok(base) => drop(added.insert(base.id.clone(), Arc::new(base))),
                Err(problem) => problems.push(problem),
            }
        }
        Ok(Self { folder, added: Mutex::new(added), problems })
    }

    fn added(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Arc<Base>>> {
        // A panic elsewhere cannot leave the map half changed.
        self.added.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn list(&self) -> Listing<Arc<Base>> {
        let mut added: Vec<Arc<Base>> = self.added().values().cloned().collect();
        added.sort_by(|a, b| (&a.family, &a.id).cmp(&(&b.family, &b.id)));
        let bundled = catalog::entries().iter().map(|entry| Arc::new(Base::from_catalog(entry)));
        Listing { items: bundled.chain(added).collect(), problems: self.problems.clone() }
    }

    pub fn find(&self, id: &str) -> Option<Arc<Base>> {
        let bundled = || catalog::entry(id).map(|entry| Arc::new(Base::from_catalog(entry)));
        self.added().get(id).cloned().or_else(bundled)
    }

    /// Stores the font only if the license gate accepts it.
    pub fn add(&self, data: Vec<u8>, statement: Statement, license: Option<String>) -> Result<Arc<Base>> {
        for (size, limit, label) in [
            (data.len(), MAX_FONT_BYTES, "font"),
            (license.as_ref().map_or(0, String::len), MAX_LICENSE_BYTES, "license file"),
        ] {
            if size > limit {
                let message = format!("The {label} is larger than {} KB.", limit / 1024);
                return Err(Refusal::new("too_large", message).into());
            }
        }
        let base = Arc::new(admit(data, &statement, license.as_deref())?);
        if catalog::entry(&base.id).is_some() {
            return Ok(base);
        }
        let record = Record { statement, license, approved_at: now() };
        let json = serde_json::to_vec_pretty(&record).expect("a record is always valid JSON");
        // Without its record, a font is ignored. Writing the record last means that it always describes a whole file.
        write(&self.folder.join(format!("{}.ttf", base.sha256)), &base.data)?;
        write(&self.folder.join(format!("{}.json", base.sha256)), &json)?;
        self.added().insert(base.id.clone(), base.clone());
        Ok(base)
    }
}

fn admit(data: Vec<u8>, statement: &Statement, license: Option<&str>) -> std::result::Result<Base, Refusal> {
    let approval = evaluate(&data, statement.license_confirmed, statement.attestation)?;
    match catalog::entries().iter().find(|entry| entry.sha256 == approval.sha256) {
        Some(entry) => Ok(Base::from_catalog(entry)),
        None => Base::from_upload(data, approval, license),
    }
}

/// Runs the license gate again. The user's statement covers one exact file, so the file must still be that one.
fn approved(record_path: &Path) -> std::result::Result<Base, String> {
    let font_path = record_path.with_extension("ttf");
    let read = |path: &Path| std::fs::read(path).map_err(|reason| disk(path)(reason).to_string());
    let record: Record = serde_json::from_slice(&read(record_path)?).map_err(|error| error.to_string())?;
    let data = read(&font_path)?;
    if font_path.file_stem().and_then(|stem| stem.to_str()) != Some(&catalog::sha256(&data)) {
        return Err("The file has changed since you added it. Upload it again.".into());
    }
    admit(data, &record.statement, record.license.as_deref()).map_err(|refusal| refusal.message)
}
