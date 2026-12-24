//! Settings as they are written to the vault and to backup files.
//!
//! A version that does not know a protocol cannot read settings that name it,
//! and one such host keeps it from opening the whole tree. So a protocol added
//! later is written as [`Protocol::Telnet`], which every version loads and none
//! connects, with the real one beside it in a field that others skip.

use rustremote_core::Protocol;
use serde::de::{DeserializeOwned, Error as _};
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Map, Value};

/// Field beside `protocol` that names the real protocol.
const REAL: &str = "real_protocol";

/// Whether versions before this one know `protocol`.
fn known_to_all(protocol: Protocol) -> bool {
    protocol != Protocol::Serial
}

/// The protocol set on a settings object, if it has one of its own.
fn protocol_of(object: &Map<String, Value>) -> Option<Protocol> {
    let value = object.get("protocol")?.get("value")?;
    Protocol::deserialize(value).ok()
}

/// Run `change` on every object in `json`.
fn each_object(json: &mut Value, change: &impl Fn(&mut Map<String, Value>)) {
    match json {
        Value::Object(object) => {
            change(object);
            object.values_mut().for_each(|v| each_object(v, change));
        }
        Value::Array(list) => list.iter_mut().for_each(|v| each_object(v, change)),
        _ => {}
    }
}

fn to_value<T: Serialize>(value: &T) -> serde_json::Result<Value> {
    let mut json = serde_json::to_value(value)?;
    each_object(&mut json, &|object| {
        if let Some(real) = protocol_of(object).filter(|p| !known_to_all(*p)) {
            object.insert(REAL.into(), json!(real));
            object.insert("protocol".into(), json!({ "value": Protocol::Telnet }));
        }
    });
    Ok(json)
}

fn from_value<T: DeserializeOwned>(mut json: Value) -> serde_json::Result<T> {
    each_object(&mut json, &|object| {
        let real = object.remove(REAL);
        // One that this version does not know either stays Telnet.
        let real = real.and_then(|value| Protocol::deserialize(value).ok());
        if let (Some(real), Some(Protocol::Telnet)) = (real, protocol_of(object)) {
            object.insert("protocol".into(), json!({ "value": real }));
        }
    });
    serde_json::from_value(json)
}

/// The text to store for settings or something that holds them.
pub(crate) fn to_string<T: Serialize>(value: &T) -> serde_json::Result<String> {
    serde_json::to_string(&to_value(value)?)
}

/// Read what [`to_string`] or an older version has written.
pub(crate) fn from_str<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    from_value(serde_json::from_str(text)?)
}

/// [`to_string`] for a field with `#[serde(with = "crate::stored")]`.
pub(crate) fn serialize<T: Serialize, S: Serializer>(
    value: &T,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    to_value(value)
        .map_err(S::Error::custom)?
        .serialize(serializer)
}

/// [`from_str`] for a field with `#[serde(with = "crate::stored")]`.
pub(crate) fn deserialize<'de, T: DeserializeOwned, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    from_value(Value::deserialize(deserializer)?).map_err(D::Error::custom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::serial::{SerialLine, SerialParity};
    use rustremote_core::{Connection, ConnectionTree, Inheritable, Settings};

    fn settings() -> Settings {
        Settings {
            protocol: Inheritable::Value(Protocol::Serial),
            serial_line: Inheritable::Value(SerialLine {
                baud: 115_200,
                parity: SerialParity::Even,
                ..SerialLine::default()
            }),
            ..Settings::default()
        }
    }

    #[test]
    fn a_serial_host_is_telnet_for_older_versions() {
        let text = to_string(&settings()).unwrap();
        let json: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["protocol"]["value"], "telnet");
        assert_eq!(from_str::<Settings>(&text).unwrap(), settings());
        // Real Telnet hosts and ones that inherit are left alone.
        for protocol in [
            Inheritable::Value(Protocol::Telnet),
            Inheritable::Value(Protocol::Ssh),
            Inheritable::Inherit,
        ] {
            let same = Settings {
                protocol,
                ..settings()
            };
            let text = to_string(&same).unwrap();
            assert!(!text.contains(REAL));
            assert_eq!(from_str::<Settings>(&text).unwrap(), same);
        }
    }

    #[test]
    fn a_protocol_of_a_later_version_does_not_stop_the_tree() {
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "Consoles").unwrap();
        let conn = Connection {
            host: "COM3".into(),
            settings: settings(),
            ..Connection::default()
        };
        let id = tree.add_connection(Some(folder), "core", conn).unwrap();
        let text = to_string(&tree).unwrap();
        assert_eq!(from_str::<ConnectionTree>(&text).unwrap(), tree);
        let later = text.replace("\"serial\"", "\"quantum\"");
        assert_ne!(later, text);
        let tree: ConnectionTree = from_str(&later).unwrap();
        assert_eq!(
            tree.resolve_settings(id).unwrap().protocol,
            Protocol::Telnet
        );
    }
}
