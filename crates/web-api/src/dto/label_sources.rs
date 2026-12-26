use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use application::eth::{ProviderInfo, QueueControl, RefetchProgress, StoredLabel};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LabelSourcesQuery {
    pub chain: Option<String>,
    pub provider: Option<String>,
    pub q: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProgressQuery {
    pub chain: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct ProviderResponse {
    name: String,
    refetchable: bool,
    labels: usize,
}

impl ProviderResponse {
    pub fn new(info: ProviderInfo, labels: usize) -> Self {
        Self {
            name: info.name,
            refetchable: info.refetchable,
            labels,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct SourcedLabelResponse {
    address: String,
    value: String,
    source: String,
    warning: bool,
    fetched_at: Option<u64>,
}

impl SourcedLabelResponse {
    pub fn new(address: &domain::eth::EthAddress, label: &domain::eth::AddressLabel) -> Self {
        Self {
            address: address.to_string(),
            value: label.value().to_owned(),
            source: label.source().to_owned(),
            warning: label.is_warning(),
            fetched_at: None,
        }
    }
}

impl From<StoredLabel> for SourcedLabelResponse {
    fn from(label: StoredLabel) -> Self {
        Self {
            address: label.address.to_string(),
            value: label.value,
            source: label.source,
            warning: label.warning,
            fetched_at: label.fetched_at,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct LabelSourcesResponse {
    chain_id: u64,
    total: usize,
    providers: Vec<ProviderResponse>,
    labels: Vec<SourcedLabelResponse>,
    progress: ProgressResponse,
}

impl LabelSourcesResponse {
    pub fn new(
        chain_id: u64,
        total: usize,
        providers: Vec<ProviderResponse>,
        labels: Vec<SourcedLabelResponse>,
        progress: ProgressResponse,
    ) -> Self {
        Self {
            chain_id,
            total,
            providers,
            labels,
            progress,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ProgressResponse {
    running: bool,
    paused: bool,
    provider: Option<String>,
    total: usize,
    done: usize,
    failed: usize,
    note: Option<String>,
}

impl From<RefetchProgress> for ProgressResponse {
    fn from(progress: RefetchProgress) -> Self {
        Self {
            running: progress.running,
            paused: progress.paused,
            provider: progress.provider,
            total: progress.total,
            done: progress.done,
            failed: progress.failed,
            note: progress.note,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FetchLabelsRequest {
    pub chain: Option<String>,
    pub addresses: Vec<String>,
    #[serde(default)]
    pub force: bool,
    pub provider: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StoredLabelsRequest {
    pub chain: Option<String>,
    pub addresses: Vec<String>,
}

#[derive(Serialize, ToSchema)]
pub struct StoredLabelsResponse {
    chain_id: u64,
    labels: Vec<SourcedLabelResponse>,
}

impl StoredLabelsResponse {
    pub fn new(chain_id: u64, labels: Vec<SourcedLabelResponse>) -> Self {
        Self { chain_id, labels }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueueActionDto {
    Pause,
    Resume,
    Cancel,
}

impl From<QueueActionDto> for QueueControl {
    fn from(action: QueueActionDto) -> Self {
        match action {
            QueueActionDto::Pause => Self::Pause,
            QueueActionDto::Resume => Self::Resume,
            QueueActionDto::Cancel => Self::Cancel,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ControlLabelsRequest {
    pub chain: Option<String>,
    pub action: QueueActionDto,
}
