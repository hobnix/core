//! The error object of a public route (ADR 0039 rule 8) and the codes of the contract (scripts/lib/error-codes.tsv, layer `run`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A public request named a field the server does not know (ADR 0039 rule 7).
pub const UNKNOWN_FIELD: &str = "api.unknown-field";
/// A start came without the `Idempotency-Key` header (ADR 0039 rule 13, D3).
pub const REQUEST_ID_MISSING: &str = "api.request-id-missing";
/// The `Idempotency-Key` of a start was used before for another input (ADR 0039 rule 13).
pub const REQUEST_ID_REUSED: &str = "job.request-id-reused";

/// The error answer of a public route. Answers are open (ADR 0039 rule 7): a field this type does not know is ignored when it is read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    /// A code of the catalogue (ADR 0028); programs act on it.
    pub code: String,
    /// An English sentence for people; it may change, programs never parse it.
    pub error: String,
    /// Facts about the error; its keys are listed per code in the catalogue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Map<String, Value>>,
}

impl ErrorBody {
    /// An error with a code and a sentence, without details.
    pub fn new(code: impl Into<String>, error: impl Into<String>) -> ErrorBody {
        ErrorBody {
            code: code.into(),
            error: error.into(),
            details: None,
        }
    }
}
