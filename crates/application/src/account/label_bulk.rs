use time::OffsetDateTime;

use domain::account::{LabelId, TeamId};

use crate::{
    account::{
        AccountError,
        labels::{LabelChange, LabelService, MAX_LABEL_BATCH, SourceInput},
    },
    registry::{Actor, ScopeInput},
};

#[derive(Clone, Debug)]
pub enum BulkAction {
    Delete,
    Share(Vec<TeamId>),
    Move(ScopeInput),
    Source(SourceInput),
}

#[derive(Debug)]
pub struct BulkOutcome {
    pub id: LabelId,
    pub outcome: Result<(), AccountError>,
}

impl LabelService {
    pub async fn bulk(
        &self,
        actor: &Actor,
        ids: Vec<LabelId>,
        action: BulkAction,
    ) -> Result<Vec<BulkOutcome>, AccountError> {
        if ids.len() > MAX_LABEL_BATCH {
            return Err(AccountError::invalid(format!(
                "at most {MAX_LABEL_BATCH} labels at a time"
            )));
        }
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let outcome = self.apply(actor, id, &action).await;
            out.push(BulkOutcome { id, outcome });
        }
        Ok(out)
    }

    async fn apply(
        &self,
        actor: &Actor,
        id: LabelId,
        action: &BulkAction,
    ) -> Result<(), AccountError> {
        match action {
            BulkAction::Delete => self.delete(actor, id).await,
            BulkAction::Share(teams) => self.revise(actor, id, None, Some(teams.clone())).await,
            BulkAction::Source(source) => self.revise(actor, id, Some(source.clone()), None).await,
            BulkAction::Move(input) => self.move_to(actor, id, input).await,
        }
    }

    async fn revise(
        &self,
        actor: &Actor,
        id: LabelId,
        source: Option<SourceInput>,
        share_with: Option<Vec<TeamId>>,
    ) -> Result<(), AccountError> {
        let label = self.writable(actor, id).await?;
        self.update(
            actor,
            id,
            LabelChange {
                value: label.value.into_inner(),
                note: label.note,
                source,
                share_with,
            },
        )
        .await?;
        Ok(())
    }

    async fn move_to(
        &self,
        actor: &Actor,
        id: LabelId,
        input: &ScopeInput,
    ) -> Result<(), AccountError> {
        self.writable(actor, id).await?;
        let (viewer, scope) = self.gate.scoped(actor, input).await?;
        viewer.writable(scope)?;
        Ok(self
            .labels
            .move_scope(id, scope, OffsetDateTime::now_utc())
            .await?)
    }
}
