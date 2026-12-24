//! Keeps the identity key encrypted on disk with Windows' own data protection (DPAPI). Windows ties it to this Windows
//! account on this PC, so a copy of the data folder cannot be used to act as its owner anywhere else. It does not stop
//! programs running as the same person, which can ask Windows for the key just as we do.

use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::PCWSTR;

/// Starts a locked key, and says how it was locked.
const MARK: &[u8] = b"earlybird/dpapi/1:";
/// Mixed in, so another program's protected data is never taken for our key. Not a secret.
const PURPOSE: &[u8] = b"earlybird/identity/1";

/// The key as it may be stored. Never 32 bytes long, which is how a key in the clear is told apart.
pub fn lock(secret: &[u8; 32]) -> Result<Vec<u8>> {
    let sealed = convert(secret, |data, purpose, out| unsafe {
        CryptProtectData(data, PCWSTR::null(), Some(purpose), None, None, CRYPTPROTECT_UI_FORBIDDEN, out)
    })
    .context("Windows could not encrypt your identity key")?;
    let locked = [MARK, &sealed].concat();
    // This is the only copy there will be, so make sure it opens again.
    ensure!(unlock(&locked)? == *secret, "Windows did not give back the identity key it encrypted");
    Ok(locked)
}

pub fn unlock(locked: &[u8]) -> Result<[u8; 32]> {
    let sealed = locked.strip_prefix(MARK).context("the stored identity key is damaged")?;
    let secret = convert(sealed, |data, purpose, out| unsafe {
        CryptUnprotectData(data, None, Some(purpose), None, None, CRYPTPROTECT_UI_FORBIDDEN, out)
    })
    .context(
        "Windows could not unlock the identity key in this data folder. It only opens on the PC and Windows account \
         that made it. To use your identity here, move the folder somewhere else, start Earlybird again and choose \
         \"Restore a backup\"",
    )?;
    secret.as_slice().try_into().context("the stored identity key is damaged")
}

/// Runs one of the two Windows calls and takes over what it returns.
fn convert(
    data: &[u8],
    call: impl FnOnce(
        *const CRYPT_INTEGER_BLOB,
        *const CRYPT_INTEGER_BLOB,
        *mut CRYPT_INTEGER_BLOB,
    ) -> windows::core::Result<()>,
) -> Result<Vec<u8>> {
    // Windows only reads through these two, though the type has no way to say so.
    let blob = |bytes: &[u8]| CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB::default();
    call(&blob(data), &blob(PURPOSE), &mut out)?;
    ensure!(!out.pbData.is_null(), "Windows returned nothing");
    // SAFETY: on success Windows hands over `cbData` bytes at `pbData`, ours to wipe and free.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let copy = bytes.to_vec();
        bytes.fill(0);
        LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_key_opens_again_and_does_not_show_the_key() {
        let secret = [7; 32];
        let locked = lock(&secret).unwrap();
        assert_eq!(unlock(&locked).unwrap(), secret);
        assert!(locked.len() > 32 && !locked.windows(32).any(|part| part == secret));
    }

    #[test]
    fn a_changed_or_foreign_key_is_refused() {
        let mut locked = lock(&[7; 32]).unwrap();
        *locked.last_mut().unwrap() ^= 1;
        let error = format!("{:#}", unlock(&locked).unwrap_err());
        assert!(error.contains("Restore a backup"), "{error}");
        assert!(unlock(&[7; 32]).is_err());
    }
}
