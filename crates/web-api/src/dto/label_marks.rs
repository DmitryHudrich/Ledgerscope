use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use utoipa::{IntoParams, ToSchema};

use application::account::{LabelMark, LabelMarkVersion};

#[derive(Serialize, ToSchema)]
pub struct LabelMarkResponse {
    chain_id: u64,
    address: String,
    value: String,
    hidden: bool,
    main: bool,
    confidence: Option<u8>,
    evidence: Option<String>,
}

impl From<LabelMark> for LabelMarkResponse {
    fn from(mark: LabelMark) -> Self {
        Self {
            chain_id: mark.chain_id,
            address: mark.address.to_string(),
            value: mark.value,
            hidden: mark.hidden,
            main: mark.main,
            confidence: mark.confidence,
            evidence: mark.evidence,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LabelMarkRequest {
    pub chain_id: u64,
    pub address: String,
    pub value: String,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub main: bool,
    #[serde(default)]
    pub confidence: Option<u8>,
    #[serde(default)]
    pub evidence: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LabelMarkVersionsQuery {
    pub chain_id: u64,
    pub address: String,
    pub value: String,
}

#[derive(Serialize, ToSchema)]
pub struct LabelMarkVersionResponse {
    id: String,
    confidence: Option<u8>,
    evidence: Option<String>,
    changed_by_name: String,
    created_at: String,
    current: bool,
}

impl LabelMarkVersionResponse {
    pub fn list(versions: Vec<LabelMarkVersion>) -> Vec<Self> {
        versions
            .into_iter()
            .enumerate()
            .map(|(index, version)| Self {
                id: version.id.to_string(),
                confidence: version.confidence,
                evidence: version.evidence,
                changed_by_name: version.changed_by_name,
                created_at: version.created_at.format(&Rfc3339).unwrap_or_default(),
                current: index == 0,
            })
            .collect()
    }
}
