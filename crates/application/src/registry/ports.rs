use std::io;

use time::OffsetDateTime;

use domain::{
    account::UserId,
    eth::EthAddress,
    registry::{
        ApiKeyId, AttributionId, CategoryId, CategorySlug, ClaimId, ClaimStatus, ClusterId,
        DismissalId, EntityId, EntityKind, FactId, FieldId, OperationId, RelationId,
    },
};

use crate::{
    account::{StoreError, User},
    registry::model::{
        ApiKey, Attribution, Category, Claim, Cluster, Created, Dismissal, Entity, EntityRef, Fact,
        Field, Member, Operation, Page, Relation, UnknownField, Visibility,
    },
};

#[derive(Clone, Debug, Default)]
pub struct EntityFilter {
    pub search: Option<String>,
    pub category: Option<CategorySlug>,
    pub kind: Option<EntityKind>,
}

#[async_trait::async_trait]
pub trait CategoryStore: Send + Sync {
    async fn categories(&self) -> Result<Vec<Category>, io::Error>;

    async fn category(&self, id: CategoryId) -> Result<Option<Category>, io::Error>;

    async fn insert_category(&self, category: &Category) -> Result<(), StoreError>;

    async fn update_category(&self, category: &Category) -> Result<(), StoreError>;

    async fn delete_category(&self, id: CategoryId) -> Result<bool, StoreError>;
}

#[async_trait::async_trait]
pub trait EntityStore: Send + Sync {
    async fn entities(
        &self,
        visible: &Visibility,
        filter: &EntityFilter,
        page: &Page,
    ) -> Result<Vec<Entity>, io::Error>;

    async fn entity(&self, id: EntityId, visible: &Visibility)
    -> Result<Option<Entity>, io::Error>;

    async fn entities_named(
        &self,
        name: &str,
        visible: &Visibility,
    ) -> Result<Vec<Entity>, io::Error>;

    async fn entities_by_id(&self, ids: &[EntityId]) -> Result<Vec<Entity>, io::Error>;

    async fn children(
        &self,
        id: EntityId,
        visible: &Visibility,
    ) -> Result<Vec<EntityRef>, io::Error>;

    async fn ancestors(&self, id: EntityId) -> Result<Vec<EntityId>, io::Error>;

    async fn insert_entity(&self, entity: &Entity) -> Result<(), StoreError>;

    async fn update_entity(&self, entity: &Entity) -> Result<(), StoreError>;

    async fn entity_clusters(
        &self,
        id: EntityId,
        visible: &Visibility,
        chain_id: Option<u64>,
    ) -> Result<Vec<Cluster>, io::Error>;
}

#[async_trait::async_trait]
pub trait ClusterStore: Send + Sync {
    async fn cluster(
        &self,
        id: ClusterId,
        visible: &Visibility,
    ) -> Result<Option<Cluster>, io::Error>;

    async fn clusters(
        &self,
        ids: &[ClusterId],
        visible: &Visibility,
    ) -> Result<Vec<Cluster>, io::Error>;

    async fn members(&self, id: ClusterId, page: &Page) -> Result<Vec<Member>, io::Error>;

    async fn memberships(
        &self,
        visible: &Visibility,
        addresses: &[(u64, EthAddress)],
    ) -> Result<Vec<Member>, io::Error>;

    async fn create_cluster(
        &self,
        op: &Operation,
        cluster: &Cluster,
        members: &[Member],
    ) -> Result<(), StoreError>;

    async fn add_members(
        &self,
        op: &Operation,
        cluster: ClusterId,
        members: &[Member],
    ) -> Result<(), StoreError>;

    async fn merge_clusters(
        &self,
        op: &Operation,
        target: ClusterId,
        sources: &[ClusterId],
    ) -> Result<(), StoreError>;

    async fn split_cluster(
        &self,
        op: &Operation,
        source: ClusterId,
        split: &Cluster,
        addresses: &[EthAddress],
    ) -> Result<(), StoreError>;

    async fn operation(
        &self,
        id: OperationId,
        visible: &Visibility,
    ) -> Result<Option<Operation>, io::Error>;

    async fn history(
        &self,
        cluster: ClusterId,
        visible: &Visibility,
        page: &Page,
    ) -> Result<Vec<Operation>, io::Error>;

    async fn revert(&self, op: OperationId, revert: &Operation) -> Result<(), StoreError>;
}

#[async_trait::async_trait]
pub trait AttributionStore: Send + Sync {
    async fn attributions_on(
        &self,
        visible: &Visibility,
        addresses: &[(u64, EthAddress)],
        clusters: &[ClusterId],
    ) -> Result<Vec<Attribution>, io::Error>;

    async fn attributions_within(
        &self,
        visible: &Visibility,
        clusters: &[ClusterId],
    ) -> Result<Vec<(ClusterId, Attribution)>, io::Error>;

    async fn attributions_of(
        &self,
        entity: EntityId,
        visible: &Visibility,
        page: &Page,
    ) -> Result<Vec<Attribution>, io::Error>;

    async fn attribution(
        &self,
        id: AttributionId,
        visible: &Visibility,
    ) -> Result<Option<Attribution>, io::Error>;

    async fn insert_attributions(&self, created: &[Created]) -> Result<(), StoreError>;

    async fn retire_attribution(&self, op: &Operation, id: AttributionId)
    -> Result<(), StoreError>;
}

#[async_trait::async_trait]
pub trait IdentityStore: Send + Sync {
    async fn fields(&self, visible: &Visibility) -> Result<Vec<Field>, io::Error>;

    async fn field(&self, id: FieldId, visible: &Visibility) -> Result<Option<Field>, io::Error>;

    async fn insert_field(&self, field: &Field) -> Result<(), StoreError>;

    async fn update_field(&self, field: &Field) -> Result<(), StoreError>;

    async fn retire_field(&self, id: FieldId, now: OffsetDateTime) -> Result<(), io::Error>;

    async fn facts_of(
        &self,
        entities: &[EntityId],
        visible: &Visibility,
    ) -> Result<Vec<Fact>, io::Error>;

    async fn fact(&self, id: FactId, visible: &Visibility) -> Result<Option<Fact>, io::Error>;

    async fn insert_fact(&self, fact: &Fact) -> Result<(), StoreError>;

    async fn unknown_fields(&self, visible: &Visibility) -> Result<Vec<UnknownField>, io::Error>;

    async fn unknown_facts(&self, visible: &Visibility, key: &str) -> Result<Vec<Fact>, io::Error>;

    async fn adopt_facts(
        &self,
        field: FieldId,
        facts: &[(FactId, String)],
    ) -> Result<(), io::Error>;

    async fn retire_facts(
        &self,
        ids: &[FactId],
        by: UserId,
        now: OffsetDateTime,
    ) -> Result<(), io::Error>;

    async fn relations_of(
        &self,
        entities: &[EntityId],
        visible: &Visibility,
    ) -> Result<Vec<Relation>, io::Error>;

    async fn relation(
        &self,
        id: RelationId,
        visible: &Visibility,
    ) -> Result<Option<Relation>, io::Error>;

    async fn insert_relation(&self, relation: &Relation) -> Result<(), StoreError>;

    async fn retire_relation(
        &self,
        id: RelationId,
        by: UserId,
        now: OffsetDateTime,
    ) -> Result<(), io::Error>;
}

#[async_trait::async_trait]
pub trait ClaimStore: Send + Sync {
    async fn claims(
        &self,
        visible: &Visibility,
        status: Option<ClaimStatus>,
        page: &Page,
    ) -> Result<Vec<Claim>, io::Error>;

    async fn claim(&self, id: ClaimId, visible: &Visibility) -> Result<Option<Claim>, io::Error>;

    async fn insert_claim(&self, claim: &Claim) -> Result<(), StoreError>;

    async fn decide_claim(&self, claim: &Claim) -> Result<bool, io::Error>;
}

#[async_trait::async_trait]
pub trait ApiKeyStore: Send + Sync {
    async fn keys(&self, user: UserId) -> Result<Vec<ApiKey>, io::Error>;

    async fn insert_key(&self, key: &ApiKey, digest: &[u8]) -> Result<(), StoreError>;

    async fn revoke_key(
        &self,
        id: ApiKeyId,
        user: UserId,
        now: OffsetDateTime,
    ) -> Result<bool, io::Error>;

    async fn revoke_named(
        &self,
        name: &str,
        user: UserId,
        now: OffsetDateTime,
    ) -> Result<u64, io::Error>;

    async fn by_key_digest(
        &self,
        digest: &[u8],
        now: OffsetDateTime,
    ) -> Result<Option<(User, ApiKey)>, io::Error>;
}

#[async_trait::async_trait]
pub trait DismissalStore: Send + Sync {
    async fn dismissals(
        &self,
        user: UserId,
        entities: &[EntityId],
    ) -> Result<Vec<Dismissal>, io::Error>;

    async fn dismiss(&self, dismissal: &Dismissal) -> Result<(), StoreError>;

    async fn restore(&self, id: DismissalId, user: UserId) -> Result<bool, io::Error>;
}
