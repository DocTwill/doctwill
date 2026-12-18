// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
use super::error::Result;
use super::types::{AesKeySize, HashAlgorithm, Padding};

/// Incremental hashing.
///
/// Modeled after the `digest` crate's `DynDigest` so providers can
/// trivially adapt — but stripped to just the operations PDF needs
/// (no XOF, no variable-output, no reset).
pub trait Hasher: Send {
    /// Feed input into the hash state. May be called any number of
    /// times before [`Self::finalize`].
    fn update(&mut self, data: &[u8]);

    fn finalize(self: Box<Self>) -> Vec<u8>;
}

/// Symmetric encryption operations PDF needs.
pub trait SymmetricCipher: Send + Sync {
    /// AES-CBC encrypt.
    ///
    /// `key.len()` must equal `key_size.key_bytes()`; `iv.len()` must
    /// be 16. With [`Padding::None`], `data.len()` must be a multiple
    /// of 16.
    fn aes_cbc_encrypt(
        &self,
        key_size: AesKeySize,
        key: &[u8],
        iv: &[u8],
        data: &[u8],
        padding: Padding,
    ) -> Result<Vec<u8>>;

    /// AES-CBC decrypt. Same argument constraints as
    /// [`Self::aes_cbc_encrypt`].
    fn aes_cbc_decrypt(
        &self,
        key_size: AesKeySize,
        key: &[u8],
        iv: &[u8],
        data: &[u8],
        padding: Padding,
    ) -> Result<Vec<u8>>;

    /// RC4 encrypt/decrypt (the operation is symmetric so one method
    /// covers both directions).
    ///
    /// Required for PDF Standard Security R≤4 (ISO 32000-1 §7.6.3).
    fn rc4(&self, key: &[u8], data: &[u8]) -> Result<Vec<u8>>;
}
pub trait CryptoProvider: Send + Sync + 'static {
    /// Human-readable provider name for logs / SBOM annotations.
    fn name(&self) -> &'static str;

    fn hasher(&self, algo: HashAlgorithm) -> Result<Box<dyn Hasher>>;
    fn symmetric(&self) -> &dyn SymmetricCipher;
    fn random_bytes(&self, out: &mut [u8]) -> Result<()>;
}
