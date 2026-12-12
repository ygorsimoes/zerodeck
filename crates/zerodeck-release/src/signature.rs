//! Detached Ed25519 signatures and pinned trusted roots shared by release documents.

use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;

use crate::Error;

#[derive(Debug, Deserialize)]
struct TrustedRoot {
    keys: Vec<String>,
}

/// Parses a `{keys: [hex, ...]}` trusted-root document.
pub(crate) fn keys_from_document(document: &[u8]) -> Result<Vec<VerifyingKey>, Error> {
    let root: TrustedRoot = serde_json::from_slice(document)?;
    if root.keys.is_empty() {
        return Err(Error::Channel("trusted root lists no key".to_owned()));
    }
    root.keys
        .iter()
        .map(|key| {
            let raw: [u8; 32] = hex::decode(key)
                .map_err(|error| Error::Channel(format!("invalid trusted key hex: {error}")))?
                .try_into()
                .map_err(|_| Error::Channel("trusted key is not 32 bytes".to_owned()))?;
            VerifyingKey::from_bytes(&raw)
                .map_err(|error| Error::Channel(format!("invalid trusted key: {error}")))
        })
        .collect()
}

/// Verifies a detached signature over the exact document bytes with any trusted key.
pub(crate) fn verify_detached(
    document: &[u8],
    signature_hex: &[u8],
    keys: &[VerifyingKey],
) -> Result<(), Error> {
    let signature = hex::decode(String::from_utf8_lossy(signature_hex).trim())
        .map_err(|error| Error::Channel(format!("invalid signature hex: {error}")))?;
    let signature: [u8; 64] = signature
        .try_into()
        .map_err(|_| Error::Channel("signature is not 64 bytes".to_owned()))?;
    let signature = Signature::from_bytes(&signature);
    keys.iter()
        .any(|key| key.verify_strict(document, &signature).is_ok())
        .then_some(())
        .ok_or_else(|| Error::Channel("no trusted key verifies the document".to_owned()))
}
