//! SHA-256 and the signature check, both from Windows.

use std::io::Read;

use windows::Win32::Foundation::NTSTATUS;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC,
    BCRYPT_FLAGS, BCRYPT_HASH_HANDLE, BCRYPT_KEY_HANDLE, BCRYPT_SHA256_ALG_HANDLE,
    BCryptCreateHash, BCryptDestroyHash, BCryptDestroyKey, BCryptFinishHash, BCryptHashData,
    BCryptImportKeyPair, BCryptVerifySignature,
};

pub(crate) type Sha256 = [u8; 32];

/// The two halves of a public P-256 key, one after the other.
pub(crate) type PublicKey = [u8; 64];

struct Hash(BCRYPT_HASH_HANDLE);

impl Drop for Hash {
    fn drop(&mut self) {
        // SAFETY: Created by this module and destroyed once.
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}

struct Key(BCRYPT_KEY_HANDLE);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: Imported by this module and destroyed once.
        let _ = unsafe { BCryptDestroyKey(self.0) };
    }
}

fn check(status: NTSTATUS) -> std::io::Result<()> {
    status.ok().map_err(std::io::Error::other)
}

/// The hash and the length of everything the reader has.
pub(crate) fn sha256(mut from: impl Read) -> std::io::Result<(Sha256, u64)> {
    let mut hash = Hash(BCRYPT_HASH_HANDLE::default());
    // SAFETY: The handle is writable and Windows allocates the object itself.
    check(unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash.0, None, None, 0) })?;
    let mut buffer = vec![0; 64 * 1024];
    let mut length = 0;
    loop {
        let count = from.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        length += count as u64;
        // SAFETY: The hash is live and the slice has `count` bytes.
        check(unsafe { BCryptHashData(hash.0, &buffer[..count], 0) })?;
    }
    let mut result = Sha256::default();
    // SAFETY: The buffer has the size of a SHA-256 hash.
    check(unsafe { BCryptFinishHash(hash.0, &mut result, 0) })?;
    Ok((result, length))
}

/// Whether the owner of this key signed exactly this text (ECDSA, P-256,
/// SHA-256). Anything unexpected counts as no.
pub(crate) fn is_signed(text: &[u8], signature: &[u8], key: &PublicKey) -> bool {
    let Ok((hash, _)) = sha256(text) else {
        return false;
    };
    if signature.len() != 64 {
        return false;
    }
    let mut blob = Vec::with_capacity(72);
    blob.extend(BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend(32u32.to_le_bytes());
    blob.extend(key);
    let mut handle = Key(BCRYPT_KEY_HANDLE::default());
    // SAFETY: The blob is a header with the key size, then both halves.
    let imported = unsafe {
        BCryptImportKeyPair(
            BCRYPT_ECDSA_P256_ALG_HANDLE,
            None,
            BCRYPT_ECCPUBLIC_BLOB,
            &mut handle.0,
            &blob,
            0,
        )
    };
    // SAFETY: The key is live; the slices have the sizes P-256 needs.
    imported.is_ok()
        && unsafe { BCryptVerifySignature(handle.0, None, &hash, signature, BCRYPT_FLAGS(0)) }
            .is_ok()
}

/// Bytes written as two hexadecimal digits each.
pub(crate) fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits = text.as_bytes();
    if digits.len() != N * 2 {
        return None;
    }
    let mut bytes = [0; N];
    for (byte, pair) in bytes.iter_mut().zip(digits.as_chunks::<2>().0) {
        let digit = |digit: u8| char::from(digit).to_digit(16);
        *byte = (digit(pair[0])? * 16 + digit(pair[1])?) as u8;
    }
    Some(bytes)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows::Win32::Security::Cryptography::{
        BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair, BCryptSignHash,
    };

    /// A key made for one test.
    pub(crate) struct TestKey(Key);

    impl TestKey {
        pub(crate) fn new() -> Self {
            let mut key = Key(BCRYPT_KEY_HANDLE::default());
            // SAFETY: The handle is writable, then live.
            unsafe {
                check(BCryptGenerateKeyPair(
                    BCRYPT_ECDSA_P256_ALG_HANDLE,
                    &mut key.0,
                    256,
                    0,
                ))
                .unwrap();
                check(BCryptFinalizeKeyPair(key.0, 0)).unwrap();
            }
            Self(key)
        }

        pub(crate) fn public(&self) -> PublicKey {
            let (mut blob, mut size) = ([0; 72], 0);
            // SAFETY: The buffer has the size of a P-256 public key.
            check(unsafe {
                BCryptExportKey(
                    self.0.0,
                    None,
                    BCRYPT_ECCPUBLIC_BLOB,
                    Some(&mut blob),
                    &mut size,
                    0,
                )
            })
            .unwrap();
            blob[8..].try_into().unwrap()
        }

        pub(crate) fn sign(&self, text: &[u8]) -> Vec<u8> {
            let (hash, _) = sha256(text).unwrap();
            let (mut signature, mut size) = (vec![0; 64], 0);
            // SAFETY: The buffer has the size of a P-256 signature.
            check(unsafe {
                BCryptSignHash(
                    self.0.0,
                    None,
                    &hash,
                    Some(&mut signature),
                    &mut size,
                    BCRYPT_FLAGS(0),
                )
            })
            .unwrap();
            signature
        }
    }

    #[test]
    fn the_hash_is_the_known_one() {
        let (hash, length) = sha256(&b"abc"[..]).unwrap();
        let known = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(Some(hash), from_hex(known));
        assert_eq!(length, 3);
    }

    #[test]
    fn only_the_right_key_and_text_pass() {
        let (key, other) = (TestKey::new(), TestKey::new());
        let signature = key.sign(b"text");
        assert!(is_signed(b"text", &signature, &key.public()));
        assert!(!is_signed(b"Text", &signature, &key.public()));
        assert!(!is_signed(b"text", &signature, &other.public()));
        assert!(!is_signed(b"text", &signature[..63], &key.public()));
        assert!(!is_signed(b"text", &[], &key.public()));
        assert!(!is_signed(b"text", &[0; 64], &key.public()));
        // Not a point on the curve.
        assert!(!is_signed(b"text", &signature, &[0; 64]));
        let mut changed = signature.clone();
        changed[40] ^= 1;
        assert!(!is_signed(b"text", &changed, &key.public()));
    }

    #[test]
    fn hexadecimal_needs_the_exact_length() {
        assert_eq!(from_hex::<2>("0aFf"), Some([0x0a, 0xff]));
        for text in ["", "0a", "0aff00", "0ag0", "+a+b", "0a f"] {
            assert_eq!(from_hex::<2>(text), None, "{text:?}");
        }
    }
}
