// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! The RustCrypto primitives used by the PDF Standard Security Handler.
mod error;
mod provider;
mod rust_provider;
mod types;

pub use error::Error;
pub use provider::Hasher;
pub use types::{AesKeySize, HashAlgorithm, Padding};

pub fn active() -> &'static dyn provider::CryptoProvider {
    static PROVIDER: rust_provider::RustCryptoProvider = rust_provider::RustCryptoProvider::new();
    &PROVIDER
}
