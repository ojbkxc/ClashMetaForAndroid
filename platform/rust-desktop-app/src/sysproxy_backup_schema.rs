//! Decode the exact original Windows HKCU proxy values. In legacy snapshots
//! enable was a required DWORD; the new form can explicitly represent absence.
//! Missing fields (unlike explicit null), duplicate/unknown keys and malformed
//! text are never authority to remove or replace any registry value.
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WindowsProxyBackup {
    #[serde(deserialize_with = "present_option")]
    pub(crate) enable: Option<u32>,
    #[serde(deserialize_with = "present_text")]
    pub(crate) server: Option<String>,
    #[serde(deserialize_with = "present_text")]
    pub(crate) override_list: Option<String>,
}

fn present_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where D: Deserializer<'de>, T: Deserialize<'de> {
    Option::<T>::deserialize(deserializer)
}

fn present_text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = present_option::<D, String>(deserializer)?;
    // RegQueryValueExW snapshots are bounded to 64 KiB including terminator.
    // Embedded NULs or text that cannot round-trip the same bound are invalid.
    if value.as_ref().is_some_and(|s| s.contains('\0') || s.encode_utf16().count() >= 32768) {
        return Err(serde::de::Error::custom("invalid system proxy backup string"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decode(json: &str) -> Result<WindowsProxyBackup, serde_json::Error> {
        serde_json::from_slice(json.as_bytes())
    }

    #[test]
    fn legacy_numeric_dword_and_explicit_absence_are_compatible() {
        let old = decode(r#"{"enable":1,"server":"fixture.invalid:8080","override_list":null}"#).unwrap();
        assert_eq!(old.enable, Some(1));
        assert_eq!(old.server.as_deref(), Some("fixture.invalid:8080"));
        assert!(old.override_list.is_none());
        let absent = decode(r#"{"enable":null,"server":null,"override_list":null}"#).unwrap();
        assert!(absent.enable.is_none() && absent.server.is_none() && absent.override_list.is_none());
        let bytes = serde_json::to_vec(&absent).unwrap();
        let reread: WindowsProxyBackup = serde_json::from_slice(&bytes).unwrap();
        assert!(reread == absent);
    }

    #[test]
    fn missing_duplicate_unknown_and_wrong_types_are_rejected() {
        for json in [
            r#"{}"#,
            r#"{"server":null,"override_list":null}"#,
            r#"{"enable":null,"override_list":null}"#,
            r#"{"enable":null,"server":null}"#,
            r#"{"enable":1,"enable":null,"server":null,"override_list":null}"#,
            r#"{"enable":1,"server":null,"override_list":null,"unknown":0}"#,
            r#"{"enable":"1","server":null,"override_list":null}"#,
            r#"{"enable":-1,"server":null,"override_list":null}"#,
            r#"{"enable":0,"server":12,"override_list":null}"#,
        ] { assert!(decode(json).is_err(), "invalid schema accepted"); }
    }

    #[test]
    fn unroundtrippable_registry_strings_are_rejected() {
        assert!(decode(r#"{"enable":0,"server":"a\u0000b","override_list":null}"#).is_err());
        // Non-BMP characters count as two UTF-16 units.
        let long = serde_json::json!({"enable":0,"server":"😀".repeat(16384),"override_list":null});
        assert!(serde_json::from_value::<WindowsProxyBackup>(long).is_err());
        let maximum = serde_json::json!({"enable":0,"server":"x".repeat(32767),"override_list":null});
        assert!(serde_json::from_value::<WindowsProxyBackup>(maximum).is_ok());
    }
}
