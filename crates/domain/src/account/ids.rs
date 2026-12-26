use std::{fmt, str::FromStr};

use uuid::Uuid;

macro_rules! id {
    ($name:ident) => {
        id!($name, new_v4);
    };
    ($name:ident, $make:ident) => {
        #[derive(
            Clone,
            Copy,
            Debug,
            PartialEq,
            Eq,
            Hash,
            PartialOrd,
            Ord,
            serde::Serialize,
            serde::Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            pub fn new() -> Self {
                Self(Uuid::$make())
            }

            pub fn from_uuid(uuid: Uuid) -> Self {
                Self(uuid)
            }

            pub fn uuid(&self) -> Uuid {
                self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;

            fn from_str(raw: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(raw).map(Self)
            }
        }
    };
}

pub(crate) use id;

id!(UserId);
id!(TeamId);
id!(CanvasId);
id!(CanvasVersionId);
id!(LabelId);
id!(LabelVersionId);
id!(LinkId);
id!(RpcNodeId);
id!(ObservationId);
id!(IpLinkId);
id!(CaseId);
id!(CommentId);
