use std::collections::HashMap;

use serde::{
    Deserialize, Serialize,
    de::{IntoDeserializer, value::Error as ValueError},
};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};

use application::account::{
    BulkOutcome, LabelFilter, LabelGroup, LabelOrigin, LabelPage, LabelRow, ProviderLabel,
    auto_evidence,
};
use domain::{
    account::{LabelId, UserId},
    eth::{EthAddress, SourceKind},
};

use crate::{
    dto::{
        account::{LabelSourceRequest, UserLabelResponse, parse_id},
        registry::{ScopeDto, SourceKindDto},
    },
    routes::ApiError,
};

#[derive(Clone, Copy, Debug, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LabelOriginDto {
    User,
    Team,
    Global,
    Canvas,
    Case,
    Shared,
    Provider,
}

impl From<LabelOriginDto> for LabelOrigin {
    fn from(origin: LabelOriginDto) -> Self {
        match origin {
            LabelOriginDto::User => Self::User,
            LabelOriginDto::Team => Self::Team,
            LabelOriginDto::Global => Self::Global,
            LabelOriginDto::Canvas => Self::Canvas,
            LabelOriginDto::Case => Self::Case,
            LabelOriginDto::Shared => Self::Shared,
            LabelOriginDto::Provider => Self::Provider,
        }
    }
}

#[derive(Debug, Default, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LabelTableQuery {
    #[param(required = false)]
    pub chain_id: Vec<u64>,
    #[param(required = false)]
    pub origin: Vec<LabelOriginDto>,
    #[param(required = false)]
    pub kind: Vec<SourceKindDto>,
    #[param(required = false)]
    pub source: Vec<String>,
    #[param(required = false)]
    pub author: Vec<String>,
    pub from: Option<i64>,
    pub until: Option<i64>,
    pub q: Option<String>,
    #[param(required = false)]
    pub conflicts: bool,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

fn parsed<T: std::str::FromStr>(name: &str, raw: &str) -> Result<T, ApiError> {
    raw.parse()
        .map_err(|_| ApiError::bad_request(format!("{raw} is not a valid {name}")))
}

fn named<'de, T: Deserialize<'de>>(name: &str, raw: &'de str) -> Result<T, ApiError> {
    T::deserialize(IntoDeserializer::<ValueError>::into_deserializer(raw))
        .map_err(|_| ApiError::bad_request(format!("{raw} is not a valid {name}")))
}

fn moment(raw: Option<i64>) -> Result<Option<OffsetDateTime>, ApiError> {
    raw.map(|seconds| {
        OffsetDateTime::from_unix_timestamp(seconds)
            .map_err(|_| ApiError::bad_request(format!("{seconds} is not a unix time")))
    })
    .transpose()
}

impl LabelTableQuery {
    pub fn from_pairs(pairs: Vec<(String, String)>) -> Result<Self, ApiError> {
        let mut query = Self::default();
        for (name, raw) in pairs {
            let value = raw.trim();
            if value.is_empty() {
                continue;
            }
            match name.as_str() {
                "chain_id" => query.chain_id.push(parsed(&name, value)?),
                "origin" => query.origin.push(named(&name, value)?),
                "kind" => query.kind.push(named(&name, value)?),
                "source" => query.source.push(value.to_owned()),
                "author" => query.author.push(value.to_owned()),
                "from" => query.from = Some(parsed(&name, value)?),
                "until" => query.until = Some(parsed(&name, value)?),
                "q" => query.q = Some(value.to_owned()),
                "conflicts" => query.conflicts = parsed(&name, value)?,
                "offset" => query.offset = Some(parsed(&name, value)?),
                "limit" => query.limit = Some(parsed(&name, value)?),
                _ => {}
            }
        }
        Ok(query)
    }

    pub fn filter(&self) -> Result<LabelFilter, ApiError> {
        Ok(LabelFilter {
            chain_ids: self.chain_id.clone(),
            origins: self.origin.iter().copied().map(Into::into).collect(),
            kinds: self.kind.iter().copied().map(Into::into).collect(),
            sources: self.source.clone(),
            authors: self
                .author
                .iter()
                .map(|raw| parse_id::<UserId>(raw, "user"))
                .collect::<Result<_, _>>()?,
            from: moment(self.from)?,
            until: moment(self.until)?,
            text: self.q.as_deref().map(str::to_lowercase),
            conflicts_only: self.conflicts,
        })
    }
}

#[derive(Serialize, ToSchema)]
pub struct ProviderRowResponse {
    value: String,
    source: String,
    warning: bool,
    fetched_at: Option<u64>,
    evidence: String,
}

impl From<&ProviderLabel> for ProviderRowResponse {
    fn from(label: &ProviderLabel) -> Self {
        Self {
            value: label.value.clone(),
            source: label.source.clone(),
            warning: label.warning,
            fetched_at: label.fetched_at,
            evidence: auto_evidence(SourceKind::Provider, &label.source, "", ""),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct LabelRowResponse {
    own: Option<UserLabelResponse>,
    provider: Option<ProviderRowResponse>,
    matched: bool,
    versions: u32,
}

#[derive(Default)]
pub struct VersionCounts {
    pub own: HashMap<LabelId, u32>,
    pub provided: HashMap<(u64, EthAddress, String), u32>,
}

impl VersionCounts {
    fn of(&self, row: &LabelRow) -> u32 {
        match row {
            LabelRow::Own(visible) => self.own.get(&visible.label.id).copied().unwrap_or(1),
            LabelRow::Provider(label) => {
                let key = (label.chain_id, label.address, label.value.clone());
                self.provided.get(&key).copied().unwrap_or_default() + 1
            }
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct LabelGroupResponse {
    chain_id: u64,
    address: String,
    conflict: bool,
    labels: Vec<LabelRowResponse>,
}

impl LabelGroupResponse {
    fn new(group: &LabelGroup, counts: &VersionCounts) -> Self {
        Self {
            chain_id: group.chain_id,
            address: group.address.to_string(),
            conflict: group.conflict,
            labels: group
                .rows
                .iter()
                .map(|(row, matched)| {
                    let (own, provider) = match row {
                        LabelRow::Own(visible) => (Some(visible.as_ref().into()), None),
                        LabelRow::Provider(label) => (None, Some(label.into())),
                    };
                    LabelRowResponse {
                        own,
                        provider,
                        matched: *matched,
                        versions: counts.of(row),
                    }
                })
                .collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct WritableLabelResponse {
    id: String,
    chain_id: u64,
    address: String,
}

#[derive(Serialize, ToSchema)]
pub struct LabelAuthorResponse {
    id: String,
    name: String,
}

#[derive(Serialize, ToSchema)]
pub struct LabelTableResponse {
    groups: Vec<LabelGroupResponse>,
    total_addresses: usize,
    total_labels: usize,
    conflicts: usize,
    writable: Vec<WritableLabelResponse>,
    writable_truncated: bool,
    sources: Vec<String>,
    authors: Vec<LabelAuthorResponse>,
}

impl LabelTableResponse {
    pub fn new(page: LabelPage, authors: Vec<(UserId, String)>, counts: &VersionCounts) -> Self {
        Self {
            groups: page
                .groups
                .iter()
                .map(|group| LabelGroupResponse::new(group, counts))
                .collect(),
            total_addresses: page.total_addresses,
            total_labels: page.total_labels,
            conflicts: page.conflicts,
            writable: page
                .writable
                .iter()
                .map(|visible| WritableLabelResponse {
                    id: visible.label.id.to_string(),
                    chain_id: visible.label.chain_id,
                    address: visible.label.address.to_string(),
                })
                .collect(),
            writable_truncated: page.writable_truncated,
            sources: page.sources,
            authors: authors
                .into_iter()
                .map(|(id, name)| LabelAuthorResponse {
                    id: id.to_string(),
                    name,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LabelBulkActionRequest {
    Delete,
    Share { team_ids: Vec<String> },
    Move { scope: ScopeDto },
    Source { source: LabelSourceRequest },
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LabelBulkRequest {
    pub ids: Vec<String>,
    pub action: LabelBulkActionRequest,
}

#[derive(Serialize, ToSchema)]
pub struct LabelBulkFailure {
    id: String,
    code: &'static str,
    error: String,
}

#[derive(Serialize, ToSchema)]
pub struct LabelBulkResponse {
    done: usize,
    failed: Vec<LabelBulkFailure>,
}

impl LabelBulkResponse {
    pub fn new(outcomes: Vec<BulkOutcome>) -> Self {
        let mut done = 0;
        let mut failed = Vec::new();
        for item in outcomes {
            match item.outcome {
                Ok(()) => done += 1,
                Err(error) => {
                    let error = ApiError::from(error);
                    failed.push(LabelBulkFailure {
                        id: item.id.to_string(),
                        code: crate::routes::error_code(error.status()),
                        error: error.message().to_owned(),
                    });
                }
            }
        }
        Self { done, failed }
    }
}
