//! Protocol version checks.

use crate::errors;
use crate::rpc::ErrorObject;

pub const PROTOCOL_VERSION: &str = "1.0";
pub const PROTOCOL_MAJOR: u32 = 1;

pub fn check_protocol_version(client_version: &str) -> Result<(), ErrorObject> {
    let major = parse_major(client_version).ok_or_else(|| {
        errors::unsupported_protocol(format!(
            "invalid protocolVersion '{client_version}'; expected {PROTOCOL_VERSION}"
        ))
    })?;
    if major != PROTOCOL_MAJOR {
        return Err(errors::unsupported_protocol(format!(
            "unsupported protocolVersion '{client_version}'; server supports {PROTOCOL_VERSION}"
        )));
    }
    Ok(())
}

fn parse_major(version: &str) -> Option<u32> {
    let (major, _) = version.split_once('.')?;
    major.parse().ok()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn accepts_same_major() {
        assert!(check_protocol_version("1.0").is_ok());
        assert!(check_protocol_version("1.9").is_ok());
    }

    #[test]
    fn rejects_major_mismatch() {
        let err = check_protocol_version("2.0").unwrap_err();
        assert_eq!(err.code, -32010);
    }

    #[test]
    fn rejects_invalid_version() {
        let err = check_protocol_version("abc").unwrap_err();
        assert_eq!(err.code, -32010);
    }
}
