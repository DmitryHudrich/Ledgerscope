use time::OffsetDateTime;

use domain::{
    eth::SourceKind,
    registry::{
        ClusterId, Confidence, Evidence, OperationId, OperationKind, Reason, Scope, SourceName,
    },
};

use crate::{
    account::AccountError,
    registry::model::{Actor, Operation, Provenance, ProvenanceInput},
};

#[derive(Clone, Debug)]
pub struct Origin {
    pub source_kind: SourceKind,
    pub source_name: String,
}

impl Origin {
    pub fn of(actor: &Actor) -> Self {
        Self {
            source_kind: actor.source_kind(),
            source_name: actor.default_source_name(),
        }
    }

    pub fn provenance(&self, input: &ProvenanceInput) -> Result<Provenance, AccountError> {
        let source_name = match input.source_name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => SourceName::parse(name)?.into_inner(),
            _ => self.fallback_name()?,
        };
        Ok(Provenance {
            method: input.method,
            source_kind: self.source_kind,
            source_name,
            confidence: Confidence::parse(input.confidence)?,
            evidence: Evidence::parse(&input.evidence)?.into_inner(),
        })
    }

    pub fn operation(
        &self,
        actor: &Actor,
        scope: Scope,
        kind: OperationKind,
        reason: &str,
        clusters: Vec<ClusterId>,
        payload: serde_json::Value,
    ) -> Result<Operation, AccountError> {
        Ok(Operation {
            id: OperationId::new(),
            scope,
            kind,
            reason: Reason::parse(reason)?.into_inner(),
            clusters,
            payload,
            actor: actor.user.id,
            actor_name: actor.user.name.as_str().to_owned(),
            source_kind: self.source_kind,
            source_name: self.fallback_name()?,
            reverts: None,
            reverted_by: None,
            created_at: OffsetDateTime::now_utc(),
        })
    }

    fn fallback_name(&self) -> Result<String, AccountError> {
        Ok(SourceName::parse(&self.source_name)?.into_inner())
    }
}

pub fn check_period(
    from: Option<OffsetDateTime>,
    to: Option<OffsetDateTime>,
) -> Result<(), AccountError> {
    match (from, to) {
        (Some(from), Some(to)) if to <= from => {
            Err(AccountError::invalid("valid_to must come after valid_from"))
        }
        _ => Ok(()),
    }
}
