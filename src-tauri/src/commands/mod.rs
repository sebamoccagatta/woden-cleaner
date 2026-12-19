//! Thin IPC layer: no business logic. Commands take no paths and no
//! user-supplied data; failures are serialized as a stable `{ code, message }`.

pub mod cleanup;
pub mod scan;
pub mod system;

use serde::Serialize;

/// Error shape mirrored by `IpcError` in `src/shared/ipc/invoke.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandError {
    pub code: &'static str,
    pub message: String,
}

impl CommandError {
    pub fn internal() -> Self {
        Self {
            code: "internal",
            message: "La operación no pudo completarse.".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_to_the_stable_code_and_message_shape() {
        let json = serde_json::to_value(CommandError::internal()).expect("serializes");
        assert_eq!(json["code"], "internal");
        assert!(json["message"].is_string());
        assert_eq!(json.as_object().map(|object| object.len()), Some(2));
    }
}
