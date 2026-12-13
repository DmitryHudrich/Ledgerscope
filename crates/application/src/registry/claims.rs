use std::{collections::HashMap, sync::Arc};

use time::OffsetDateTime;

use domain::{
    eth::SourceKind,
    registry::{ClaimId, ClaimStatus, Confidence, Evidence},
};

use crate::{
    account::AccountError,
    registry::{
        attributions::AttributionService,
        gate::Gate,
        identity::IdentityService,
        model::{Actor, Claim, ClaimPayload, Page, Paged, ScopeInput},
        origin::Origin,
        ports::ClaimStore,
    },
};

pub struct ClaimService {
    claims: Arc<dyn ClaimStore>,
    attributions: Arc<AttributionService>,
    identity: Arc<IdentityService>,
    gate: Arc<Gate>,
    auto_accept: HashMap<SourceKind, f32>,
}

impl ClaimService {
    pub fn new(
        claims: Arc<dyn ClaimStore>,
        attributions: Arc<AttributionService>,
        identity: Arc<IdentityService>,
        gate: Arc<Gate>,
        auto_accept: HashMap<SourceKind, f32>,
    ) -> Self {
        Self {
            claims,
            attributions,
            identity,
            gate,
            auto_accept,
        }
    }

    pub async fn list(
        &self,
        actor: &Actor,
        status: Option<ClaimStatus>,
        page: Page,
    ) -> Result<Paged<Claim>, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let found = self
            .claims
            .claims(&viewer.visibility(), status, &page)
            .await?;
        Ok(Paged::cut(found, &page, |claim| claim.id.uuid()))
    }

    pub async fn submit(
        &self,
        actor: &Actor,
        scope: &ScopeInput,
        payload: ClaimPayload,
    ) -> Result<Claim, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let resolved = viewer.scope(scope)?;
        viewer.writable(resolved)?;
        let origin = Origin::of(actor);
        let confidence = Confidence::parse(payload.confidence())?;

        let claim = Claim {
            id: ClaimId::new(),
            scope: resolved,
            payload,
            source_kind: origin.source_kind,
            source_name: origin.source_name.clone(),
            confidence,
            status: ClaimStatus::Pending,
            created_by: actor.user.id,
            created_at: OffsetDateTime::now_utc(),
            decided_by: None,
            decided_at: None,
            decision_note: String::new(),
            result_id: None,
        };
        self.claims.insert_claim(&claim).await?;

        let threshold = self
            .auto_accept
            .get(&claim.source_kind)
            .copied()
            .unwrap_or(f32::INFINITY);
        if confidence.value() < threshold {
            return Ok(claim);
        }
        match self
            .apply(actor, scope, claim.clone(), "accepted on confidence", false)
            .await
        {
            Err(AccountError::Conflict(reason) | AccountError::Invalid(reason)) => {
                tracing::info!("claim {} waits for review: {reason}", claim.id);
                Ok(claim)
            }
            decided => decided,
        }
    }

    pub async fn accept(
        &self,
        actor: &Actor,
        id: ClaimId,
        note: &str,
        accept_conflict: bool,
    ) -> Result<Claim, AccountError> {
        let (scope, claim) = self.pending(actor, id).await?;
        self.apply(actor, &scope, claim, note, accept_conflict)
            .await
    }

    pub async fn reject(
        &self,
        actor: &Actor,
        id: ClaimId,
        note: &str,
    ) -> Result<Claim, AccountError> {
        let (_, claim) = self.pending(actor, id).await?;
        self.decide(actor, claim, ClaimStatus::Rejected, note, None)
            .await
    }

    async fn pending(
        &self,
        actor: &Actor,
        id: ClaimId,
    ) -> Result<(ScopeInput, Claim), AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let claim = self
            .claims
            .claim(id, &viewer.visibility())
            .await?
            .ok_or(AccountError::NotFound("claim"))?;
        viewer.writable(claim.scope)?;
        if claim.status != ClaimStatus::Pending {
            return Err(AccountError::Conflict(format!(
                "the claim is already {}",
                claim.status
            )));
        }
        let scope = match claim.scope {
            domain::registry::Scope::Global => ScopeInput::Global,
            domain::registry::Scope::Owned(domain::account::Owner::User(_)) => ScopeInput::User,
            domain::registry::Scope::Owned(domain::account::Owner::Team(team_id)) => {
                ScopeInput::Team { team_id }
            }
        };
        Ok((scope, claim))
    }

    async fn apply(
        &self,
        actor: &Actor,
        scope: &ScopeInput,
        claim: Claim,
        note: &str,
        accept_conflict: bool,
    ) -> Result<Claim, AccountError> {
        let origin = Origin {
            source_kind: claim.source_kind,
            source_name: claim.source_name.clone(),
        };
        let result = match claim.payload.clone() {
            ClaimPayload::Attribution(mut new) => {
                new.accept_conflict |= accept_conflict;
                self.attributions
                    .create_as(actor, &origin, scope, new)
                    .await?
                    .attribution
                    .id
                    .uuid()
            }
            ClaimPayload::Fact(new) => self
                .identity
                .add_fact_as(actor, &origin, scope, new)
                .await?
                .id
                .uuid(),
            ClaimPayload::Relation(new) => self
                .identity
                .add_relation_as(actor, &origin, scope, new)
                .await?
                .id
                .uuid(),
        };
        self.decide(actor, claim, ClaimStatus::Accepted, note, Some(result))
            .await
    }

    async fn decide(
        &self,
        actor: &Actor,
        claim: Claim,
        status: ClaimStatus,
        note: &str,
        result: Option<uuid::Uuid>,
    ) -> Result<Claim, AccountError> {
        let decided = Claim {
            status,
            decided_by: Some(actor.user.id),
            decided_at: Some(OffsetDateTime::now_utc()),
            decision_note: Evidence::parse(note)?.into_inner(),
            result_id: result,
            ..claim
        };
        if !self.claims.decide_claim(&decided).await? {
            return Err(AccountError::Conflict(
                "the claim was decided meanwhile".to_owned(),
            ));
        }
        Ok(decided)
    }
}
