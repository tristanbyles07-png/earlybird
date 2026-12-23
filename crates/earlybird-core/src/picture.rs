//! Pictures people choose for themselves. A picture is known by the hash of its bytes, so whoever hands one over cannot
//! swap it for another.

use serde::{Deserialize, Serialize};

/// The hash of a picture file's bytes.
pub type PictureId = [u8; 32];

/// Largest picture file kept or accepted from anyone.
pub const MAX_PICTURE_BYTES: usize = 8 * 1024 * 1024;

/// The pictures someone goes by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pictures {
    /// Beside their name and messages.
    pub photo: Option<PictureId>,
    /// Across the top of their profile.
    pub banner: Option<PictureId>,
}

impl Pictures {
    pub fn ids(&self) -> impl Iterator<Item = PictureId> + use<> {
        [self.photo, self.banner].into_iter().flatten()
    }
}

pub fn picture_id(data: &[u8]) -> PictureId {
    *blake3::hash(data).as_bytes()
}
