use domain::{
    account::{LabelId, LabelVersionId, UserId},
    eth::EthAddress,
};

use crate::{
    account::{
        AccountError,
        labels::{FULL_CONFIDENCE, LabelService, MAX_EVIDENCE},
        model::{LabelMark, LabelMarkVersion},
    },
    registry::Actor,
};

pub const MAX_MARKED_VALUE: usize = 512;

impl LabelService {
    pub async fn marks(&self, actor: &Actor) -> Result<Vec<LabelMark>, AccountError> {
        Ok(self.labels.marks(actor.user.id).await?)
    }

    pub async fn set_mark(&self, user: UserId, mut mark: LabelMark) -> Result<(), AccountError> {
        if mark.value.trim().is_empty() || mark.value.len() > MAX_MARKED_VALUE {
            return Err(AccountError::Invalid(format!(
                "a label value takes 1 to {MAX_MARKED_VALUE} bytes"
            )));
        }
        if mark.hidden && mark.main {
            return Err(AccountError::Invalid(
                "a hidden label cannot be the main one".to_owned(),
            ));
        }
        mark.evidence = mark
            .evidence
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        if mark
            .evidence
            .as_ref()
            .is_some_and(|text| text.chars().count() > MAX_EVIDENCE)
        {
            return Err(AccountError::Invalid(format!(
                "evidence takes at most {MAX_EVIDENCE} characters"
            )));
        }
        match mark.confidence {
            Some(confidence) if confidence > FULL_CONFIDENCE => {
                return Err(AccountError::Invalid(
                    "confidence is a percent from 0 to 100".to_owned(),
                ));
            }
            Some(FULL_CONFIDENCE) => mark.confidence = None,
            _ => {}
        }
        Ok(self.labels.set_mark(user, &mark).await?)
    }

    pub async fn mark_versions(
        &self,
        actor: &Actor,
        chain_id: u64,
        address: EthAddress,
        value: &str,
    ) -> Result<Vec<LabelMarkVersion>, AccountError> {
        Ok(self
            .labels
            .mark_versions(actor.user.id, chain_id, address, value)
            .await?)
    }

    pub async fn delete_mark_version(
        &self,
        actor: &Actor,
        version: LabelVersionId,
    ) -> Result<(), AccountError> {
        if self
            .labels
            .delete_mark_version(actor.user.id, version)
            .await?
        {
            Ok(())
        } else {
            Err(AccountError::NotFound("label version"))
        }
    }

    pub async fn version_counts(
        &self,
        ids: &[LabelId],
    ) -> Result<Vec<(LabelId, u32)>, AccountError> {
        Ok(self.labels.version_counts(ids).await?)
    }

    pub async fn mark_version_counts(
        &self,
        actor: &Actor,
    ) -> Result<Vec<(u64, EthAddress, String, u32)>, AccountError> {
        Ok(self.labels.mark_version_counts(actor.user.id).await?)
    }
}
