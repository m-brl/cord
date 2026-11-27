//! `X-Super-Properties` header encoding.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use crate::ClientProperties;

/// Encodes properties as the web client does: compact JSON, then standard base64.
pub fn encode(properties: &ClientProperties) -> String {
    let json = serde_json::to_vec(properties).expect("ClientProperties always serializes");
    STANDARD.encode(json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UserAgent;

    #[test]
    fn roundtrips_through_base64_json() {
        let props = ClientProperties::web_linux(681625, "en-US", &UserAgent::default());
        let decoded = STANDARD.decode(encode(&props)).unwrap();
        let back: ClientProperties = serde_json::from_slice(&decoded).unwrap();
        assert_eq!(back, props);
    }
}
