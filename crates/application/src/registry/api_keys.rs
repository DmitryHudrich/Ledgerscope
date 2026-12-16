use std::sync::Arc;

use time::OffsetDateTime;

use domain::{
    eth::SourceKind,
    registry::{ApiKeyId, KeyName, KeyScope},
};

use crate::{
    account::{AccountError, User, ports::TokenMint},
    registry::{
        model::{Actor, ApiKey, KeyGrant, MintedKey, Via},
        ports::ApiKeyStore,
    },
};

pub const API_KEY_PREFIX: &str = "lsk_";

pub struct ApiKeyService {
    keys: Arc<dyn ApiKeyStore>,
    tokens: Arc<dyn TokenMint>,
    max_per_user: usize,
}

impl ApiKeyService {
    pub fn new(
        keys: Arc<dyn ApiKeyStore>,
        tokens: Arc<dyn TokenMint>,
        max_per_user: usize,
    ) -> Self {
        Self {
            keys,
            tokens,
            max_per_user,
        }
    }

    pub fn looks_like_key(token: &str) -> bool {
        token.starts_with(API_KEY_PREFIX)
    }

    pub async fn list(&self, user: &User) -> Result<Vec<ApiKey>, AccountError> {
        Ok(self.keys.keys(user.id).await?)
    }

    pub async fn create(
        &self,
        user: &User,
        name: &str,
        scope: KeyScope,
        source_kind: SourceKind,
    ) -> Result<MintedKey, AccountError> {
        let name = KeyName::parse(name)?.into_inner();
        if source_kind == SourceKind::Heuristic {
            return Err(AccountError::invalid(
                "heuristics run inside the server, a key speaks for a user, provider or agent",
            ));
        }
        let live = self
            .keys
            .keys(user.id)
            .await?
            .iter()
            .filter(|key| key.revoked_at.is_none())
            .count();
        if live >= self.max_per_user {
            return Err(AccountError::Conflict(format!(
                "at most {} live api keys per account, revoke one first",
                self.max_per_user
            )));
        }

        let token = format!("{API_KEY_PREFIX}{}", self.tokens.mint());
        let key = ApiKey {
            id: ApiKeyId::new(),
            user: user.id,
            name,
            scope,
            source_kind,
            created_at: OffsetDateTime::now_utc(),
            last_used_at: None,
            revoked_at: None,
        };
        self.keys
            .insert_key(&key, &self.tokens.digest(&token))
            .await?;
        Ok(MintedKey { key, token })
    }

    pub async fn rotate(
        &self,
        user: &User,
        name: &str,
        scope: KeyScope,
        source_kind: SourceKind,
    ) -> Result<MintedKey, AccountError> {
        let name = KeyName::parse(name)?.into_inner();
        let now = OffsetDateTime::now_utc();
        for key in self.keys.keys(user.id).await? {
            if key.revoked_at.is_none() && key.name == name {
                self.keys.revoke_key(key.id, user.id, now).await?;
            }
        }
        self.create(user, &name, scope, source_kind).await
    }

    pub async fn revoke(&self, user: &User, id: ApiKeyId) -> Result<(), AccountError> {
        if self
            .keys
            .revoke_key(id, user.id, OffsetDateTime::now_utc())
            .await?
        {
            Ok(())
        } else {
            Err(AccountError::NotFound("api key"))
        }
    }

    pub async fn authenticate(&self, token: &str) -> Result<Option<Actor>, AccountError> {
        if !Self::looks_like_key(token) {
            return Ok(None);
        }
        let found = self
            .keys
            .by_key_digest(&self.tokens.digest(token), OffsetDateTime::now_utc())
            .await?;
        Ok(found.map(|(user, key)| Actor {
            user,
            via: Via::Key(KeyGrant {
                id: key.id,
                name: key.name,
                scope: key.scope,
                source_kind: key.source_kind,
            }),
            canvas: None,
        }))
    }
}
