use std::{fmt, str::FromStr};

use uuid::Uuid;

use crate::account::ids::id;

id!(ApiKeyId, now_v7);
id!(CategoryId, now_v7);
id!(EntityId, now_v7);
id!(ClusterId, now_v7);
id!(MemberId, now_v7);
id!(AttributionId, now_v7);
id!(OperationId, now_v7);
id!(FieldId, now_v7);
id!(FactId, now_v7);
id!(RelationId, now_v7);
id!(ClaimId, now_v7);
id!(DismissalId, now_v7);
id!(RuleSetId, now_v7);
id!(WatchId, now_v7);
id!(WatchEventId, now_v7);
