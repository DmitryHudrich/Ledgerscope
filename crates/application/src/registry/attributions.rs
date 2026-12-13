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
            Actor, Attribution, Entity, NewAttribution, Operation, ScopeInput, Target, TargetInput,
            Visibility,
        },
        origin::{Origin, check_period},
        ports::{AttributionStore, ClusterStore, EntityStore},
        resolve::{Known, Path, Resolved, resolve},
    },
};

pub const MAX_LOOKUP: usize = 1_000;
pub const REGISTRY_SOURCE: &str = "registry";

#[derive(Clone, Debug)]
pub struct Created {
    pub attribution: Attribution,
    pub conflict: bool,
    pub operation: Operation,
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
        let viewer = self.gate.viewer(actor).await?;
        let visible = viewer.visibility();
        let scope = viewer.scope(scope)?;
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

        let now = OffsetDateTime::now_utc();
        let (chain_id, target, clusters, existing) = match &new.target {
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
                let existing = self
                    .resolve_visible(&visible, &item, now)
                    .await?
                    .into_iter()
                    .flat_map(|resolved| resolved.attributions)
                    .map(|effective| effective.attribution)
                    .collect();
                (*chain_id, Target::Address(address), clusters, existing)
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
                let mut existing = self
                    .attributions
                    .attributions_on(&visible, &[], &[cluster.id])
                    .await?;
                existing.extend(
                    self.attributions
                        .attributions_within(&visible, &[cluster.id])
                        .await?
                        .into_iter()
                        .map(|(_, attribution)| attribution),
                );
                (
                    cluster.chain_id,
                    Target::Cluster(cluster.id),
                    vec![cluster.id],
                    existing,
                )
            }
        };

        let rivals = self
            .rivals(&entity, &existing, new.valid_from, new.valid_to)
            .await?;
        if !rivals.is_empty() && !new.accept_conflict {
            return Err(AccountError::Conflict(format!(
                "already attributed to {}, resend with accept_conflict to keep both",
                rivals.join(", ")
            )));
        }

        let id = AttributionId::new();
        let operation = origin.operation(
            actor,
            scope,
            OperationKind::AttributionCreate,
            &format!("attributed to {}", entity.name),
            clusters,
            json!({ "attribution": id, "entity": entity.id, "conflict": !rivals.is_empty() }),
        )?;
        let attribution = Attribution {
            id,
            scope,
            chain_id,
            target,
            entity: entity.id,
            role: new.role.unwrap_or(AddressRole::Unknown),
            provenance,
            valid_from: new.valid_from,
            valid_to: new.valid_to,
            created_by: actor.user.id,
            created_at: now,
            added_by_op: operation.id,
            restored_from: None,
        };
        self.attributions
            .insert_attribution(&operation, &attribution)
            .await?;

        Ok(Created {
            attribution,
            conflict: !rivals.is_empty(),
            operation,
        })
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

    async fn rivals(
        &self,
        entity: &Entity,
        existing: &[Attribution],
        from: Option<OffsetDateTime>,
        to: Option<OffsetDateTime>,
    ) -> Result<Vec<String>, AccountError> {
        let other: Vec<EntityId> = existing
            .iter()
            .filter(|attribution| attribution.entity != entity.id && attribution.overlaps(from, to))
            .map(|attribution| attribution.entity)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        if other.is_empty() {
            return Ok(Vec::new());
        }
        let parent = entity.parent.as_ref().map(|parent| parent.id);
        let mut names: Vec<String> = self
            .entities
            .entities_by_id(&other)
            .await?
            .into_iter()
            .filter(|rival| {
                Some(rival.id) != parent && rival.parent.as_ref().map(|p| p.id) != Some(entity.id)
            })
            .map(|rival| format!("{} ({})", rival.name, rival.id))
            .collect();
        names.sort();
        Ok(names)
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

pub fn scope_label(scope: Scope) -> &'static str {
    match scope {
        Scope::Global => "global",
        Scope::Owned(domain::account::Owner::User(_)) => "user",
        Scope::Owned(domain::account::Owner::Team(_)) => "team",
    }
}
