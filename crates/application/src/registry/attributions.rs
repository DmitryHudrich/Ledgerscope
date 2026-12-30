use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use serde_json::json;
use time::OffsetDateTime;

use domain::{
    eth::{AddressLabel, EthAddress},
    registry::{AddressRole, AttributionId, ClusterId, EntityId, OperationKind, Scope},
};

use crate::{
    account::{AccountError, User},
    registry::{
        gate::{Gate, Viewer},
        model::{
            Actor, Attribution, Created, Entity, NewAttribution, Operation, Provenance,
            ProvenanceInput, ScopeInput, Target, TargetInput, Visibility,
        },
        origin::{Origin, check_period},
        ports::{AttributionStore, ClusterStore, EntityStore},
        resolve::{Known, Path, Resolved, resolve},
    },
};

pub const MAX_LOOKUP: usize = 1_000;
pub const MAX_BATCH: usize = 1_000;
pub const REGISTRY_SOURCE: &str = "registry";

#[derive(Clone, Debug)]
pub struct AddressItem {
    pub chain_id: u64,
    pub address: EthAddress,
    pub role: Option<AddressRole>,
}

#[derive(Clone, Debug)]
pub(crate) struct AddressClaim {
    pub item: AddressItem,
    pub provenance: ProvenanceInput,
}

#[derive(Debug)]
pub enum BatchOutcome {
    Attributed(Box<Created>),
    AlreadyThere(AttributionId),
    Failed(AccountError),
}

#[derive(Debug)]
pub struct BatchItem {
    pub chain_id: u64,
    pub address: EthAddress,
    pub outcome: BatchOutcome,
}

pub struct AttributionService {
    attributions: Arc<dyn AttributionStore>,
    clusters: Arc<dyn ClusterStore>,
    entities: Arc<dyn EntityStore>,
    gate: Arc<Gate>,
}

impl AttributionService {
    pub fn new(
        attributions: Arc<dyn AttributionStore>,
        clusters: Arc<dyn ClusterStore>,
        entities: Arc<dyn EntityStore>,
        gate: Arc<Gate>,
    ) -> Self {
        Self {
            attributions,
            clusters,
            entities,
            gate,
        }
    }

    pub async fn resolve(
        &self,
        actor: &Actor,
        items: &[(u64, EthAddress)],
        at: Option<OffsetDateTime>,
    ) -> Result<Vec<Resolved>, AccountError> {
        if items.len() > MAX_LOOKUP {
            return Err(AccountError::invalid(format!(
                "at most {MAX_LOOKUP} addresses at a time"
            )));
        }
        let viewer = self.gate.viewer(actor).await?;
        self.resolve_visible(
            &viewer.visibility(),
            items,
            at.unwrap_or_else(OffsetDateTime::now_utc),
        )
        .await
    }

    pub async fn for_graph(
        &self,
        user: &User,
        chain_id: u64,
        addresses: &[EthAddress],
    ) -> Result<HashMap<EthAddress, Vec<AddressLabel>>, AccountError> {
        let viewer = self.gate.viewer(&Actor::session(user.clone())).await?;
        let items: Vec<(u64, EthAddress)> = addresses.iter().map(|a| (chain_id, *a)).collect();
        let mut found = HashMap::new();
        for chunk in items.chunks(MAX_LOOKUP) {
            let resolved = self
                .resolve_visible(&viewer.visibility(), chunk, OffsetDateTime::now_utc())
                .await?;
            for resolved in resolved {
                let (Some(best), Some(entity)) = (resolved.best(), &resolved.entity) else {
                    continue;
                };
                let path = match best.path {
                    Path::Direct => best.attribution.provenance.method.as_str(),
                    Path::Cluster => "cluster",
                    Path::Propagation => "propagation",
                };
                found.insert(
                    resolved.address,
                    vec![AddressLabel::new(
                        entity.name.clone(),
                        format!("{REGISTRY_SOURCE}:{path}"),
                    )],
                );
            }
        }
        Ok(found)
    }

    pub async fn get(&self, actor: &Actor, id: AttributionId) -> Result<Attribution, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        self.visible(&viewer, id).await
    }

    pub async fn create(
        &self,
        actor: &Actor,
        scope: &ScopeInput,
        new: NewAttribution,
    ) -> Result<Created, AccountError> {
        self.create_as(actor, &Origin::of(actor), scope, new).await
    }

    pub(crate) async fn create_as(
        &self,
        actor: &Actor,
        origin: &Origin,
        scope: &ScopeInput,
        new: NewAttribution,
    ) -> Result<Created, AccountError> {
        let (viewer, scope) = self.gate.scoped(actor, scope).await?;
        let visible = viewer.visibility();
        viewer.writable(scope)?;
        let provenance = origin.provenance(&new.provenance)?;
        check_period(new.valid_from, new.valid_to)?;

        let entity = self
            .entities
            .entity(new.entity_id, &visible)
            .await?
            .ok_or(AccountError::NotFound("entity"))?;
        if !scope.can_reference(entity.scope) {
            return Err(AccountError::invalid("the entity lives in another scope"));
        }

        let (chain_id, target, clusters) = match &new.target {
            TargetInput::Address { chain_id, address } => {
                let address = EthAddress::parse_any(address).map_err(|error| {
                    AccountError::invalid(format!("{address} is not an address: {error}"))
                })?;
                let item = [(*chain_id, address)];
                let clusters: Vec<ClusterId> = self
                    .clusters
                    .memberships(&visible, &item)
                    .await?
                    .into_iter()
                    .map(|member| member.cluster)
                    .collect();
                (*chain_id, Target::Address(address), clusters)
            }
            TargetInput::Cluster { cluster_id } => {
                let cluster = self
                    .clusters
                    .cluster(*cluster_id, &visible)
                    .await?
                    .ok_or(AccountError::NotFound("cluster"))?;
                if cluster.retired_at.is_some() {
                    return Err(AccountError::Conflict(format!(
                        "cluster {cluster_id} is retired"
                    )));
                }
                if !scope.can_reference(cluster.scope) {
                    return Err(AccountError::invalid("the cluster lives in another scope"));
                }
                if new.role.is_some_and(|role| role != AddressRole::Unknown) {
                    return Err(AccountError::invalid(
                        "a role belongs to an address, not to a cluster",
                    ));
                }
                (
                    cluster.chain_id,
                    Target::Cluster(cluster.id),
                    vec![cluster.id],
                )
            }
        };

        let created = drafted(
            actor,
            origin,
            &entity,
            Placed {
                scope,
                chain_id,
                target,
                clusters,
                role: new.role.unwrap_or(AddressRole::Unknown),
                valid_from: new.valid_from,
                valid_to: new.valid_to,
            },
            provenance,
        )?;
        self.attributions
            .insert_attributions(std::slice::from_ref(&created))
            .await?;
        Ok(created)
    }

    pub async fn attribute_many(
        &self,
        actor: &Actor,
        scope: &ScopeInput,
        entity: EntityId,
        items: Vec<AddressItem>,
        provenance: &ProvenanceInput,
    ) -> Result<Vec<BatchItem>, AccountError> {
        if items.len() > MAX_BATCH {
            return Err(AccountError::invalid(format!(
                "at most {MAX_BATCH} addresses at a time"
            )));
        }
        let (viewer, resolved) = self.gate.scoped(actor, scope).await?;
        viewer.writable(resolved)?;
        let mut seen = HashSet::new();
        let items: Vec<AddressItem> = items
            .into_iter()
            .filter(|item| seen.insert((item.chain_id, item.address)))
            .collect();
        let keys: Vec<(u64, EthAddress)> = items
            .iter()
            .map(|item| (item.chain_id, item.address))
            .collect();
        let mut held: HashMap<(u64, EthAddress), AttributionId> = HashMap::new();
        for chunk in keys.chunks(MAX_LOOKUP) {
            for attribution in self
                .attributions
                .attributions_on(&viewer.visibility(), chunk, &[])
                .await?
            {
                if let Target::Address(address) = attribution.target
                    && attribution.entity == entity
                    && attribution.scope == resolved
                {
                    held.insert((attribution.chain_id, address), attribution.id);
                }
            }
        }

        let (known, fresh): (Vec<AddressItem>, Vec<AddressItem>) = items
            .into_iter()
            .partition(|item| held.contains_key(&(item.chain_id, item.address)));
        let claims = fresh
            .into_iter()
            .map(|item| AddressClaim {
                item,
                provenance: provenance.clone(),
            })
            .collect();
        let mut outcomes: HashMap<(u64, EthAddress), BatchOutcome> = known
            .into_iter()
            .filter_map(|item| {
                let key = (item.chain_id, item.address);
                Some((key, BatchOutcome::AlreadyThere(*held.get(&key)?)))
            })
            .collect();
        for item in self
            .attribute_claims(actor, &viewer, resolved, entity, claims)
            .await?
        {
            outcomes.insert((item.chain_id, item.address), item.outcome);
        }
        Ok(keys
            .into_iter()
            .filter_map(|(chain_id, address)| {
                Some(BatchItem {
                    chain_id,
                    address,
                    outcome: outcomes.remove(&(chain_id, address))?,
                })
            })
            .collect())
    }

    pub(crate) async fn attribute_claims(
        &self,
        actor: &Actor,
        viewer: &Viewer,
        scope: Scope,
        entity: EntityId,
        claims: Vec<AddressClaim>,
    ) -> Result<Vec<BatchItem>, AccountError> {
        if claims.is_empty() {
            return Ok(Vec::new());
        }
        let visible = viewer.visibility();
        let origin = Origin::of(actor);
        let entity = match self.entities.entity(entity, &visible).await? {
            None => Err(AccountError::NotFound("entity")),
            Some(entity) if !scope.can_reference(entity.scope) => {
                Err(AccountError::invalid("the entity lives in another scope"))
            }
            Some(entity) => Ok(entity),
        };
        let keys: Vec<(u64, EthAddress)> = claims
            .iter()
            .map(|claim| (claim.item.chain_id, claim.item.address))
            .collect();
        let mut clusters: HashMap<(u64, EthAddress), Vec<ClusterId>> = HashMap::new();
        for chunk in keys.chunks(MAX_LOOKUP) {
            for member in self.clusters.memberships(&visible, chunk).await? {
                clusters
                    .entry((member.chain_id, member.address))
                    .or_default()
                    .push(member.cluster);
            }
        }

        let mut created = Vec::with_capacity(claims.len());
        let mut refused: HashMap<(u64, EthAddress), AccountError> = HashMap::new();
        for AddressClaim { item, provenance } in claims {
            let key = (item.chain_id, item.address);
            let draft = origin.provenance(&provenance).and_then(|provenance| {
                let entity = entity.as_ref().map_err(AccountError::repeat)?;
                drafted(
                    actor,
                    &origin,
                    entity,
                    Placed {
                        scope,
                        chain_id: item.chain_id,
                        target: Target::Address(item.address),
                        clusters: clusters.remove(&key).unwrap_or_default(),
                        role: item.role.unwrap_or(AddressRole::Unknown),
                        valid_from: None,
                        valid_to: None,
                    },
                    provenance,
                )
            });
            match draft {
                Ok(draft) => created.push(draft),
                Err(error) => {
                    refused.insert(key, error);
                }
            }
        }

        let stored = self
            .attributions
            .insert_attributions(&created)
            .await
            .map_err(AccountError::from);
        let mut created = created.into_iter();
        Ok(keys
            .into_iter()
            .filter_map(|key| {
                let outcome = match (refused.remove(&key), &stored) {
                    (Some(error), _) => BatchOutcome::Failed(error),
                    (None, Err(error)) => BatchOutcome::Failed(error.repeat()),
                    (None, Ok(())) => BatchOutcome::Attributed(Box::new(created.next()?)),
                };
                Some(BatchItem {
                    chain_id: key.0,
                    address: key.1,
                    outcome,
                })
            })
            .collect())
    }

    pub async fn retire(
        &self,
        actor: &Actor,
        id: AttributionId,
        reason: &str,
    ) -> Result<Operation, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let attribution = self.visible(&viewer, id).await?;
        viewer.writable(attribution.scope)?;

        let clusters = match attribution.target {
            Target::Cluster(cluster) => vec![cluster],
            Target::Address(address) => self
                .clusters
                .memberships(&viewer.visibility(), &[(attribution.chain_id, address)])
                .await?
                .into_iter()
                .map(|member| member.cluster)
                .collect(),
        };
        let operation = Origin::of(actor).operation(
            actor,
            attribution.scope,
            OperationKind::AttributionRetire,
            reason,
            clusters,
            json!({ "attribution": attribution.id, "entity": attribution.entity }),
        )?;
        self.attributions
            .retire_attribution(&operation, attribution.id)
            .await?;
        Ok(operation)
    }

    pub(crate) async fn resolve_visible(
        &self,
        visible: &Visibility,
        items: &[(u64, EthAddress)],
        at: OffsetDateTime,
    ) -> Result<Vec<Resolved>, AccountError> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let members = self.clusters.memberships(visible, items).await?;
        let cluster_ids: Vec<ClusterId> = members
            .iter()
            .map(|member| member.cluster)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let clusters = self
            .clusters
            .clusters(&cluster_ids, visible)
            .await?
            .into_iter()
            .map(|cluster| (cluster.id, cluster))
            .collect();
        let attributions = self
            .attributions
            .attributions_on(visible, items, &cluster_ids)
            .await?;
        let within = self
            .attributions
            .attributions_within(visible, &cluster_ids)
            .await?;

        let entity_ids: Vec<EntityId> = attributions
            .iter()
            .chain(within.iter().map(|(_, attribution)| attribution))
            .map(|attribution| attribution.entity)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let entities = self
            .entities
            .entities_by_id(&entity_ids)
            .await?
            .into_iter()
            .map(|entity| (entity.id, entity))
            .collect();

        let known = Known {
            members,
            clusters,
            attributions,
            within,
            entities,
        };
        Ok(resolve(items, &known, at))
    }

    async fn visible(
        &self,
        viewer: &Viewer,
        id: AttributionId,
    ) -> Result<Attribution, AccountError> {
        self.attributions
            .attribution(id, &viewer.visibility())
            .await?
            .ok_or(AccountError::NotFound("attribution"))
    }
}

struct Placed {
    scope: Scope,
    chain_id: u64,
    target: Target,
    clusters: Vec<ClusterId>,
    role: AddressRole,
    valid_from: Option<OffsetDateTime>,
    valid_to: Option<OffsetDateTime>,
}

fn drafted(
    actor: &Actor,
    origin: &Origin,
    entity: &Entity,
    placed: Placed,
    provenance: Provenance,
) -> Result<Created, AccountError> {
    let id = AttributionId::new();
    let operation = origin.operation(
        actor,
        placed.scope,
        OperationKind::AttributionCreate,
        &format!("attributed to {}", entity.name),
        placed.clusters,
        json!({ "attribution": id, "entity": entity.id }),
    )?;
    let attribution = Attribution {
        id,
        scope: placed.scope,
        chain_id: placed.chain_id,
        target: placed.target,
        entity: entity.id,
        role: placed.role,
        provenance,
        valid_from: placed.valid_from,
        valid_to: placed.valid_to,
        created_by: actor.user.id,
        created_at: OffsetDateTime::now_utc(),
        added_by_op: operation.id,
        restored_from: None,
    };
    Ok(Created {
        attribution,
        operation,
    })
}

pub fn scope_label(scope: Scope) -> &'static str {
    scope.as_str()
}
