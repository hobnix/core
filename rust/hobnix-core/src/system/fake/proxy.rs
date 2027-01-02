//! A reverse proxy and the services behind it from memory.

use crate::system::{KeyFile, ProviderQuestion, Proxy};
use std::collections::BTreeMap;

/// What a test says there is.
#[derive(Debug, Default)]
pub struct FakeProxy {
    /// The variant.
    pub variant: Option<String>,
    /// The answers of the provider.
    pub answers: BTreeMap<ProviderQuestion, String>,
    /// The DNS records.
    pub dns: String,
    /// The key files by secret name.
    pub keys: BTreeMap<String, KeyFile>,
    /// The body by URL.
    pub bodies: BTreeMap<String, String>,
}

impl Proxy for FakeProxy {
    fn has_provider(&self, variant: &str) -> bool {
        self.variant.as_deref() == Some(variant)
    }

    fn ask(&self, _variant: &str, question: ProviderQuestion) -> Option<String> {
        self.answers.get(&question).cloned()
    }

    fn dns_records(&self) -> String {
        self.dns.clone()
    }

    fn key_file(&self, secret: &str) -> KeyFile {
        self.keys.get(secret).copied().unwrap_or(KeyFile::Absent)
    }

    fn fetch(&self, url: &str, _key: Option<(&str, &str)>) -> Option<String> {
        self.bodies.get(url).cloned()
    }
}
