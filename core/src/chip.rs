//! This computer's security chip (TPM 2.0), as the keeper of a secret behind a
//! PIN. The chip counts wrong tries itself and then refuses all of them for
//! hours: a program on this computer cannot run through the PINs, and on
//! another computer what is on the disk opens nothing.

use zeroize::Zeroizing;

pub type Secret = Zeroizing<[u8; 32]>;

#[derive(Clone, Debug, PartialEq)]
pub enum ChipError {
    /// Another PIN.
    Refused,
    /// Not now, or not any more: the PIN may well be right.
    Unavailable,
}

/// `auth` is printable text: a chip may cut zero bytes off its end.
pub trait Chip: Send + Sync {
    /// Keep a secret; returns the name it has in the chip and what to store.
    fn keep(&self, auth: &str, secret: &Secret) -> Result<(String, Vec<u8>), ChipError>;
    fn open(&self, name: &str, auth: &str, kept: &[u8]) -> Result<Secret, ChipError>;
    fn has(&self, name: &str) -> bool;
    fn forget(&self, name: &str);
}

#[cfg(not(windows))]
pub fn system() -> Option<std::sync::Arc<dyn Chip>> {
    None
}

/// The chip, on a computer that has one that works.
#[cfg(windows)]
pub fn system() -> Option<std::sync::Arc<dyn Chip>> {
    tpm::Tpm::open().map(|tpm| std::sync::Arc::new(tpm) as _)
}

#[cfg(windows)]
mod tpm {
    use super::{Chip, ChipError, Secret};
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::NTE_PERM;
    use windows_sys::Win32::Security::Cryptography::*;
    use zeroize::{Zeroize, Zeroizing};

    /// Keys of this app only: `forget` deletes nothing else.
    const PREFIX: &str = "SSH Helper PIN ";
    const BLOCK: usize = 256;

    struct Handle(usize);

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { NCryptFreeObject(self.0) };
        }
    }

    pub struct Tpm(Handle);

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn done(what: &str, status: i32) -> Result<(), ChipError> {
        if status == 0 {
            return Ok(());
        }
        eprintln!("security chip: {what} failed ({:#010x})", status as u32);
        Err(ChipError::Unavailable)
    }

    fn with_padding<T>(run: impl FnOnce(*const core::ffi::c_void) -> T) -> T {
        let hash = wide("SHA256");
        let padding = BCRYPT_OAEP_PADDING_INFO { pszAlgId: hash.as_ptr(), pbLabel: null_mut(), cbLabel: 0 };
        run((&raw const padding).cast())
    }

    impl Tpm {
        pub fn open() -> Option<Self> {
            let mut handle = 0;
            let status = unsafe { NCryptOpenStorageProvider(&mut handle, MS_PLATFORM_CRYPTO_PROVIDER, 0) };
            (status == 0).then(|| Tpm(Handle(handle)))
        }

        fn key(&self, name: &str) -> Option<Handle> {
            let mut key = 0;
            let name = wide(name.starts_with(PREFIX).then_some(name)?);
            // Silent: Windows would ask for the PIN in a window of its own.
            let status = unsafe { NCryptOpenKey(self.0.0, &mut key, name.as_ptr(), 0, NCRYPT_SILENT_FLAG) };
            (status == 0).then(|| Handle(key))
        }
    }

    fn set(key: &Handle, property: windows_sys::core::PCWSTR, value: &[u8]) -> i32 {
        unsafe { NCryptSetProperty(key.0, property, value.as_ptr(), value.len() as u32, NCRYPT_SILENT_FLAG) }
    }

    impl Chip for Tpm {
        fn keep(&self, auth: &str, secret: &Secret) -> Result<(String, Vec<u8>), ChipError> {
            let name = format!("{PREFIX}{}", uuid::Uuid::new_v4());
            let mut key = 0;
            let text = wide(&name);
            done("creating a key", unsafe { NCryptCreatePersistedKey(self.0.0, &mut key, NCRYPT_RSA_ALGORITHM, text.as_ptr(), 0, 0) })?;
            let key = Handle(key);
            done("the key's size", set(&key, NCRYPT_LENGTH_PROPERTY, &(BLOCK as u32 * 8).to_le_bytes()))?;
            done("the key's use", set(&key, NCRYPT_KEY_USAGE_PROPERTY, &NCRYPT_ALLOW_DECRYPT_FLAG.to_le_bytes()))?;
            done("the key's PIN", set(&key, NCRYPT_PCP_USAGEAUTH_PROPERTY, auth.as_bytes()))?;
            done("making the key", unsafe { NCryptFinalizeKey(key.0, NCRYPT_SILENT_FLAG) })?;
            let (mut kept, mut length) = (vec![0; BLOCK], 0);
            let status = with_padding(|padding| unsafe {
                NCryptEncrypt(key.0, secret.as_ptr(), secret.len() as u32, padding, kept.as_mut_ptr(), BLOCK as u32, &mut length, NCRYPT_PAD_OAEP_FLAG | NCRYPT_SILENT_FLAG)
            });
            if let Err(error) = done("keeping the secret", status) {
                self.forget(&name);
                return Err(error);
            }
            kept.truncate(length as usize);
            Ok((name, kept))
        }

        fn open(&self, name: &str, auth: &str, kept: &[u8]) -> Result<Secret, ChipError> {
            let key = self.key(name).ok_or(ChipError::Unavailable)?;
            done("giving the PIN", set(&key, NCRYPT_PCP_USAGEAUTH_PROPERTY, auth.as_bytes()))?;
            let (mut plain, mut length) = (Zeroizing::new([0u8; BLOCK]), 0);
            let status = with_padding(|padding| unsafe {
                NCryptDecrypt(key.0, kept.as_ptr(), kept.len() as u32, padding, plain.as_mut_ptr(), BLOCK as u32, &mut length, NCRYPT_PAD_OAEP_FLAG | NCRYPT_SILENT_FLAG)
            });
            if status == NTE_PERM {
                return Err(ChipError::Refused);
            }
            done("opening the secret", status)?;
            let mut secret: Secret = Zeroizing::new([0; 32]);
            if length as usize != secret.len() {
                plain.zeroize();
                return Err(ChipError::Unavailable);
            }
            secret.copy_from_slice(&plain[..32]);
            Ok(secret)
        }

        fn has(&self, name: &str) -> bool {
            self.key(name).is_some()
        }

        fn forget(&self, name: &str) {
            if let Some(key) = self.key(name) {
                // Frees the handle too, unless it fails.
                if unsafe { NCryptDeleteKey(key.0, 0) } == 0 {
                    std::mem::forget(key);
                }
            }
        }
    }
}

/// Counts like the real one, and forgets nothing by itself.
#[cfg(test)]
pub mod fake {
    use super::{Chip, ChipError, Secret};
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

    #[derive(Default)]
    pub struct Fake {
        kept: Mutex<HashMap<String, (String, Secret)>>,
        pub wrong: AtomicU32,
        pub away: AtomicBool,
    }

    impl Fake {
        pub fn copy(&self, from: &Fake, name: &str) {
            let held = from.kept.lock().unwrap()[name].clone();
            self.kept.lock().unwrap().insert(name.into(), held);
        }

        pub fn count(&self) -> usize {
            self.kept.lock().unwrap().len()
        }
    }

    impl Chip for Fake {
        fn keep(&self, auth: &str, secret: &Secret) -> Result<(String, Vec<u8>), ChipError> {
            if self.away.load(SeqCst) {
                return Err(ChipError::Unavailable);
            }
            let name = uuid::Uuid::new_v4().to_string();
            self.kept.lock().unwrap().insert(name.clone(), (auth.into(), secret.clone()));
            Ok((name, b"kept".to_vec()))
        }

        fn open(&self, name: &str, auth: &str, kept: &[u8]) -> Result<Secret, ChipError> {
            let held = self.kept.lock().unwrap();
            let (right, secret) = held.get(name).filter(|_| kept == b"kept" && !self.away.load(SeqCst)).ok_or(ChipError::Unavailable)?;
            if right == auth {
                return Ok(secret.clone());
            }
            self.wrong.fetch_add(1, SeqCst);
            Err(ChipError::Refused)
        }

        fn has(&self, name: &str) -> bool {
            self.kept.lock().unwrap().contains_key(name)
        }

        fn forget(&self, name: &str) {
            self.kept.lock().unwrap().remove(name);
        }
    }
}
