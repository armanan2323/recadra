//! Typed identifiers. Each is a UUID string with its own Rust type, so a scene id
//! cannot be passed where a source id is expected.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
        #[serde(transparent)]
        #[ts(export, type = "string")]
        pub struct $name(pub String);

        impl $name {
            /// Creates a new random id.
            #[allow(clippy::new_without_default)]
            pub fn new() -> Self {
                Self(uuid::Uuid::new_v4().to_string())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }
    };
}

id_type!(/// Identifies a scene.
    SceneId);
id_type!(/// Identifies a source, which several scenes may share.
    SourceId);
id_type!(/// Identifies one placement of a source in a scene.
    ItemId);
id_type!(/// Identifies a filter on a source.
    FilterId);
id_type!(/// Identifies a scene collection.
    CollectionId);
id_type!(/// Identifies an output profile.
    ProfileId);
id_type!(/// Identifies an entry in the recordings list.
    RecordingId);
