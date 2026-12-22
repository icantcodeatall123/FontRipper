//! Reads messages that carry files. Files inside JSON would be sent as lists of numbers, which takes seconds for a large
//! font, so the interface sends one block of bytes instead: the length of a JSON header, the header, and the files.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use tauri::ipc::InvokeBody;

use crate::failure::Failure;

pub struct Payload<T> {
    pub details: T,
    pub files: Vec<Vec<u8>>,
}

#[derive(Deserialize)]
struct Header<T> {
    details: T,
    sizes: Vec<usize>,
}

impl<T: DeserializeOwned> Payload<T> {
    pub fn read(body: &InvokeBody) -> Result<Self, Failure> {
        let InvokeBody::Raw(bytes) = body else {
            return Err(Failure::new("payload", "The file could not be read. Try again."));
        };
        Self::parse(bytes).ok_or_else(|| Failure::new("payload", "The file could not be read. Try again."))
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        let (length, rest) = bytes.split_first_chunk()?;
        let (header, mut rest) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        let Header { details, sizes } = serde_json::from_slice(header).ok()?;
        let mut files = Vec::new();
        for size in sizes {
            let (file, after) = rest.split_at_checked(size)?;
            files.push(file.to_vec());
            rest = after;
        }
        rest.is_empty().then_some(Self { details, files })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(header: &str, files: &[u8]) -> Vec<u8> {
        [&(header.len() as u32).to_le_bytes(), header.as_bytes(), files].concat()
    }

    #[test]
    fn files_are_separated() {
        let sent = message(r#"{"details":"Größe","sizes":[2,0,1]}"#, &[1, 2, 3]);
        let read: Payload<String> = Payload::parse(&sent).unwrap();
        assert_eq!((read.details.as_str(), read.files), ("Größe", vec![vec![1, 2], vec![], vec![3]]));
    }

    #[test]
    fn broken_messages_are_refused() {
        let good = message(r#"{"details":"x","sizes":[2]}"#, &[1, 2]);
        for length in 0..good.len() {
            assert!(Payload::<String>::parse(&good[..length]).is_none(), "{length}");
        }
        assert!(Payload::<String>::parse(&[good.as_slice(), &[3]].concat()).is_none());
        assert!(Payload::<String>::parse(&message(r#"{"details":1,"sizes":[]}"#, &[])).is_none());
        let huge = message(&format!(r#"{{"details":"x","sizes":[{}]}}"#, usize::MAX), &[1]);
        assert!(Payload::<String>::parse(&huge).is_none());
    }
}
