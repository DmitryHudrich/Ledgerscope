use std::{collections::HashSet, io};

use time::OffsetDateTime;

use domain::{
    account::{
        CanvasId, CanvasOpening, CanvasTitle, CanvasVersionId, DisplayName, Email, LabelId,
        LabelVersionId, LinkId, RpcNodeId, ShareAccess, TeamId, TeamName, TeamRole, UserId,
        VersionKind,
    },
    eth::{Currency, EthAddress},
    registry::Scope,
};

use crate::{
    account::{
        StoreError,
        model::{
            Canvas, CanvasRecord, CanvasShare, CanvasSummary, CanvasVersion, Credentials,
            DiscoverStep, DiscoveredNode, LabelMark, LabelMarkVersion, LabelVersion, Member,
            Membership, PublicLink, RpcHeader, RpcNode, SharedRpcNode, Team, User, UserLabel,
        },
    },
    registry::Visibility,
};

#[async_trait::async_trait]
pub trait UserStore: Send + Sync {
    async fn insert(&self, user: &User, password_hash: &str) -> Result<(), StoreError>;

    async fn credentials(&self, email: &Email) -> Result<Option<Credentials>, io::Error>;

    async fn credentials_of(&self, id: UserId) -> Result<Option<Credentials>, io::Error>;

    async fn by_email(&self, email: &Email) -> Result<Option<User>, io::Error>;

    async fn rename(&self, id: UserId, name: &DisplayName) -> Result<(), io::Error>;

    async fn currency(&self, id: UserId) -> Result<Option<Currency>, io::Error>;

    async fn set_currency(&self, id: UserId, currency: Option<Currency>) -> Result<(), io::Error>;

    async fn set_password_hash(&self, id: UserId, password_hash: &str) -> Result<(), io::Error>;
}

#[async_trait::async_trait]
pub trait SessionStore: Send + Sync {
    async fn insert(
        &self,
        digest: &[u8],
        user: UserId,
        expires_at: OffsetDateTime,
    ) -> Result<(), io::Error>;

    async fn user(&self, digest: &[u8], now: OffsetDateTime) -> Result<Option<User>, io::Error>;

    async fn delete(&self, digest: &[u8]) -> Result<(), io::Error>;

    async fn delete_all(&self, user: UserId) -> Result<(), io::Error>;

    async fn purge_expired(&self, now: OffsetDateTime) -> Result<u64, io::Error>;
}

#[async_trait::async_trait]
pub trait TeamStore: Send + Sync {
    async fn insert(&self, team: &Team, owner: UserId) -> Result<(), StoreError>;

    async fn memberships(&self, user: UserId) -> Result<Vec<Membership>, io::Error>;

    async fn directory(&self) -> Result<Vec<Team>, io::Error>;

    async fn membership(&self, team: TeamId, user: UserId)
    -> Result<Option<Membership>, io::Error>;

    async fn members(&self, team: TeamId) -> Result<Vec<Member>, io::Error>;

    async fn add_member(
        &self,
        team: TeamId,
        user: UserId,
        role: TeamRole,
    ) -> Result<(), StoreError>;

    async fn set_role(&self, team: TeamId, user: UserId, role: TeamRole) -> Result<(), StoreError>;

    async fn remove_member(&self, team: TeamId, user: UserId) -> Result<(), StoreError>;

    async fn rename(&self, team: TeamId, name: &TeamName) -> Result<(), io::Error>;

    async fn delete(&self, team: TeamId) -> Result<(), io::Error>;
}

#[derive(Clone, Debug, Default)]
pub struct CanvasChange {
    pub title: Option<CanvasTitle>,
    pub chain_id: Option<u64>,
    pub document: Option<serde_json::Value>,
    pub opening: Option<CanvasOpening>,
}

#[async_trait::async_trait]
pub trait CanvasStore: Send + Sync {
    async fn insert(&self, canvas: &Canvas) -> Result<(), StoreError>;

    async fn record(&self, id: CanvasId, viewer: UserId)
    -> Result<Option<CanvasRecord>, io::Error>;

    async fn document(&self, id: CanvasId) -> Result<Option<serde_json::Value>, io::Error>;

    async fn list(&self, viewer: UserId) -> Result<Vec<CanvasRecord>, io::Error>;

    async fn update(
        &self,
        id: CanvasId,
        change: &CanvasChange,
        expected_version: i64,
        by: UserId,
    ) -> Result<CanvasSummary, StoreError>;

    async fn delete(&self, id: CanvasId) -> Result<(), io::Error>;

    async fn hand_over(&self, id: CanvasId, from: UserId, to: TeamId) -> Result<bool, io::Error>;

    async fn shares(&self, id: CanvasId) -> Result<Vec<CanvasShare>, io::Error>;

    async fn put_share(
        &self,
        id: CanvasId,
        user: UserId,
        access: ShareAccess,
    ) -> Result<(), io::Error>;

    async fn remove_share(&self, id: CanvasId, user: UserId) -> Result<bool, io::Error>;

    async fn insert_link(&self, link: &PublicLink, digest: &[u8]) -> Result<(), io::Error>;

    async fn links(&self, id: CanvasId) -> Result<Vec<PublicLink>, io::Error>;

    async fn revoke_link(
        &self,
        id: CanvasId,
        link: LinkId,
        now: OffsetDateTime,
    ) -> Result<bool, io::Error>;

    async fn by_link(&self, digest: &[u8]) -> Result<Option<Canvas>, io::Error>;

    async fn insert_version(
        &self,
        version: &CanvasVersion,
        document: &serde_json::Value,
    ) -> Result<(), io::Error>;

    async fn versions(&self, canvas: CanvasId) -> Result<Vec<CanvasVersion>, io::Error>;

    async fn version(
        &self,
        canvas: CanvasId,
        id: CanvasVersionId,
    ) -> Result<Option<(CanvasVersion, serde_json::Value)>, io::Error>;

    async fn latest_version(
        &self,
        canvas: CanvasId,
        kind: VersionKind,
    ) -> Result<Option<(CanvasVersion, serde_json::Value)>, io::Error>;

    async fn prune_versions(
        &self,
        canvas: CanvasId,
        kind: VersionKind,
        keep: usize,
    ) -> Result<(), io::Error>;

    async fn delete_version(
        &self,
        canvas: CanvasId,
        id: CanvasVersionId,
    ) -> Result<bool, io::Error>;
}

#[async_trait::async_trait]
pub trait LabelStore: Send + Sync {
    async fn visible(
        &self,
        visible: &Visibility,
        chain_id: Option<u64>,
        addresses: Option<&[EthAddress]>,
    ) -> Result<Vec<UserLabel>, io::Error>;

    async fn label(
        &self,
        id: LabelId,
        visible: &Visibility,
    ) -> Result<Option<UserLabel>, io::Error>;

    async fn labels(
        &self,
        ids: &[LabelId],
        visible: &Visibility,
    ) -> Result<Vec<UserLabel>, io::Error>;

    async fn team_name(&self, team: TeamId) -> Result<Option<String>, io::Error>;

    async fn insert_new(&self, labels: &[UserLabel]) -> Result<HashSet<LabelId>, io::Error>;

    async fn update(
        &self,
        label: &UserLabel,
        new_version_by: Option<UserId>,
    ) -> Result<(), StoreError>;

    async fn delete(&self, ids: &[LabelId]) -> Result<(), io::Error>;

    async fn move_scope(
        &self,
        id: LabelId,
        scope: Scope,
        at: OffsetDateTime,
    ) -> Result<(), StoreError>;

    async fn user_names(&self, ids: &[UserId]) -> Result<Vec<(UserId, String)>, io::Error>;

    async fn marks(&self, user: UserId) -> Result<Vec<LabelMark>, io::Error>;

    async fn set_mark(&self, user: UserId, mark: &LabelMark) -> Result<(), io::Error>;

    async fn mark_versions(
        &self,
        user: UserId,
        chain_id: u64,
        address: EthAddress,
        value: &str,
    ) -> Result<Vec<LabelMarkVersion>, io::Error>;

    async fn delete_mark_version(
        &self,
        user: UserId,
        version: LabelVersionId,
    ) -> Result<bool, io::Error>;

    async fn versions(&self, id: LabelId) -> Result<Vec<LabelVersion>, io::Error>;

    async fn version_counts(&self, ids: &[LabelId]) -> Result<Vec<(LabelId, u32)>, io::Error>;

    async fn mark_version_counts(
        &self,
        user: UserId,
    ) -> Result<Vec<(u64, EthAddress, String, u32)>, io::Error>;

    async fn delete_version(
        &self,
        label: LabelId,
        version: LabelVersionId,
    ) -> Result<VersionDeleted, StoreError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionDeleted {
    Missing,
    Kept,
    LabelGone,
}

#[async_trait::async_trait]
pub trait RpcNodeStore: Send + Sync {
    fn encrypts(&self) -> bool;

    async fn list(&self, user: UserId, chain_id: Option<u64>) -> Result<Vec<RpcNode>, io::Error>;

    async fn get(&self, id: RpcNodeId, user: UserId) -> Result<Option<RpcNode>, io::Error>;

    async fn insert(&self, node: &RpcNode) -> Result<(), StoreError>;

    async fn update(&self, node: &RpcNode) -> Result<bool, StoreError>;

    async fn delete(&self, id: RpcNodeId, user: UserId) -> Result<bool, io::Error>;
}

#[async_trait::async_trait]
pub trait SharedRpcStore: Send + Sync {
    fn encrypts(&self) -> bool;

    async fn list(&self, chain_id: Option<u64>) -> Result<Vec<SharedRpcNode>, io::Error>;

    async fn get(&self, id: RpcNodeId) -> Result<Option<SharedRpcNode>, io::Error>;

    async fn insert(&self, node: &SharedRpcNode) -> Result<(), StoreError>;

    async fn insert_new(&self, nodes: &[SharedRpcNode]) -> Result<usize, io::Error>;

    async fn update(&self, node: &SharedRpcNode) -> Result<bool, StoreError>;

    async fn delete(&self, id: RpcNodeId) -> Result<Option<u64>, io::Error>;

    async fn discovered(&self) -> Result<Vec<u64>, io::Error>;

    async fn mark_discovered(&self, chain_id: u64) -> Result<(), io::Error>;
}

#[async_trait::async_trait]
pub trait RpcPoolControl: Send + Sync {
    async fn apply(&self, chain_id: u64, nodes: &[SharedRpcNode]) -> Result<(), String>;

    async fn discover(
        &self,
        chain_id: u64,
        refresh: bool,
        observe: &(dyn Fn(DiscoverStep) + Send + Sync),
    ) -> Result<Vec<DiscoveredNode>, String>;
}

#[async_trait::async_trait]
pub trait RpcNodeProbe: Send + Sync {
    async fn probe(
        &self,
        chain_id: u64,
        url: &str,
        headers: &[RpcHeader],
    ) -> Result<String, String>;
}

pub trait PasswordHasher: Send + Sync {
    fn hash(&self, password: &str) -> Result<String, io::Error>;

    fn verify(&self, password: &str, hash: &str) -> bool;
}

pub trait TokenMint: Send + Sync {
    fn mint(&self) -> String;

    fn digest(&self, token: &str) -> Vec<u8>;
}
