use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use serde_json::json;
use time::OffsetDateTime;

use domain::{
    eth::EthAddress,
    registry::{ClusterId, Heuristic, MemberId, OperationId, OperationKind},
};

use crate::{
    account::AccountError,
    registry::{
        gate::{Gate, Viewer},
        model::{Actor, Cluster, Member, Operation, Page, Paged, ScopeInput},
        origin::Origin,
        ports::ClusterStore,
    },
};

pub const MAX_CLUSTER_ADDRESSES: usize = 10_000;

#[derive(Clone, Debug)]
pub struct NewCluster {
    pub scope: ScopeInput,
    pub chain_id: u64,
    pub addresses: Vec<EthAddress>,
    pub heuristic: Heuristic,
    pub reason: String,
}

pub struct ClusterService {
    clusters: Arc<dyn ClusterStore>,
    gate: Arc<Gate>,
}

impl ClusterService {
    pub fn new(clusters: Arc<dyn ClusterStore>, gate: Arc<Gate>) -> Self {
        Self { clusters, gate }
    }

    pub async fn get(&self, actor: &Actor, id: ClusterId) -> Result<Cluster, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        self.visible(&viewer, id).await
    }

    pub async fn members(
        &self,
        actor: &Actor,
        id: ClusterId,
        page: Page,
    ) -> Result<Paged<Member>, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        self.visible(&viewer, id).await?;
        let found = self.clusters.members(id, &page).await?;
        Ok(Paged::cut(found, &page, |member| member.id.uuid()))
    }

    pub async fn history(
        &self,
        actor: &Actor,
        id: ClusterId,
        page: Page,
    ) -> Result<Paged<Operation>, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        self.visible(&viewer, id).await?;
        let found = self
            .clusters
            .history(id, &viewer.visibility(), &page)
            .await?;
        Ok(Paged::cut(found, &page, |op| op.id.uuid()))
    }

    pub async fn create(
        &self,
        actor: &Actor,
        new: NewCluster,
    ) -> Result<(Cluster, Operation), AccountError> {
        let (viewer, scope) = self.gate.scoped(actor, &new.scope).await?;
        viewer.writable(scope)?;
        let addresses = distinct(new.addresses)?;
        heuristic_fits(new.heuristic)?;

        let now = OffsetDateTime::now_utc();
        let cluster = Cluster {
            id: ClusterId::new(),
            scope,
            chain_id: new.chain_id,
            size: addresses.len() as u64,
            created_by: actor.user.id,
            created_at: now,
            updated_at: now,
            retired_at: None,
            merged_into: None,
        };
        let op = Origin::of(actor).operation(
            actor,
            scope,
            OperationKind::ClusterCreate,
            &new.reason,
            vec![cluster.id],
            json!({ "cluster": cluster.id, "addresses": addresses.len(), "heuristic": new.heuristic }),
        )?;
        let members = members(&cluster, &addresses, new.heuristic, op.id, now);
        self.clusters
            .create_cluster(&op, &cluster, &members)
            .await?;
        Ok((cluster, op))
    }

    pub async fn add(
        &self,
        actor: &Actor,
        id: ClusterId,
        addresses: Vec<EthAddress>,
        heuristic: Heuristic,
        reason: &str,
    ) -> Result<(Cluster, Operation), AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let cluster = self.live(&viewer, id).await?;
        viewer.writable(cluster.scope)?;
        let addresses = distinct(addresses)?;
        heuristic_fits(heuristic)?;

        let op = Origin::of(actor).operation(
            actor,
            cluster.scope,
            OperationKind::ClusterAdd,
            reason,
            vec![cluster.id],
            json!({ "cluster": cluster.id, "addresses": addresses.len(), "heuristic": heuristic }),
        )?;
        let members = members(&cluster, &addresses, heuristic, op.id, op.created_at);
        self.clusters.add_members(&op, cluster.id, &members).await?;
        Ok((self.visible(&viewer, id).await?, op))
    }

    pub async fn merge(
        &self,
        actor: &Actor,
        ids: Vec<ClusterId>,
        target: Option<ClusterId>,
        reason: &str,
    ) -> Result<(Cluster, Operation), AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let mut ids: Vec<ClusterId> = ids.into_iter().chain(target).collect();
        let mut seen = HashSet::new();
        ids.retain(|id| seen.insert(*id));
        if ids.len() < 2 {
            return Err(AccountError::invalid("a merge takes at least two clusters"));
        }

        let mut found: HashMap<ClusterId, Cluster> = self
            .clusters
            .clusters(&ids, &viewer.visibility())
            .await?
            .into_iter()
            .map(|cluster| (cluster.id, cluster))
            .collect();
        let clusters = ids
            .iter()
            .map(|id| {
                found
                    .remove(id)
                    .ok_or(AccountError::NotFound("cluster"))
                    .and_then(alive)
            })
            .collect::<Result<Vec<Cluster>, AccountError>>()?;
        let first = &clusters[0];
        if clusters
            .iter()
            .any(|cluster| cluster.chain_id != first.chain_id || cluster.scope != first.scope)
        {
            return Err(AccountError::invalid(
                "only clusters of one chain and one scope merge",
            ));
        }
        viewer.writable(first.scope)?;

        let target = match target {
            Some(target) => target,
            None => clusters
                .iter()
                .max_by_key(|cluster| (cluster.size, std::cmp::Reverse(cluster.id)))
                .map(|cluster| cluster.id)
                .unwrap_or(first.id),
        };
        let sources: Vec<ClusterId> = ids.iter().copied().filter(|id| *id != target).collect();

        let op = Origin::of(actor).operation(
            actor,
            first.scope,
            OperationKind::ClusterMerge,
            reason,
            ids.clone(),
            json!({ "target": target, "sources": sources }),
        )?;
        self.clusters.merge_clusters(&op, target, &sources).await?;
        Ok((self.visible(&viewer, target).await?, op))
    }

    pub async fn split(
        &self,
        actor: &Actor,
        id: ClusterId,
        addresses: Vec<EthAddress>,
        reason: &str,
    ) -> Result<(Cluster, Operation), AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let source = self.live(&viewer, id).await?;
        viewer.writable(source.scope)?;
        let addresses = distinct(addresses)?;
        if addresses.len() as u64 >= source.size {
            return Err(AccountError::invalid(
                "a split must leave at least one address behind",
            ));
        }

        let now = OffsetDateTime::now_utc();
        let split = Cluster {
            id: ClusterId::new(),
            scope: source.scope,
            chain_id: source.chain_id,
            size: addresses.len() as u64,
            created_by: actor.user.id,
            created_at: now,
            updated_at: now,
            retired_at: None,
            merged_into: None,
        };
        let op = Origin::of(actor).operation(
            actor,
            source.scope,
            OperationKind::ClusterSplit,
            reason,
            vec![source.id, split.id],
            json!({ "source": source.id, "split": split.id, "addresses": addresses.len() }),
        )?;
        self.clusters
            .split_cluster(&op, source.id, &split, &addresses)
            .await?;
        Ok((self.visible(&viewer, split.id).await?, op))
    }

    pub async fn revert(
        &self,
        actor: &Actor,
        id: OperationId,
        reason: &str,
    ) -> Result<Operation, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let original = self
            .clusters
            .operation(id, &viewer.visibility())
            .await?
            .ok_or(AccountError::NotFound("operation"))?;
        viewer.writable(original.scope)?;
        if original.kind == OperationKind::Revert {
            return Err(AccountError::Conflict(
                "a revert is final, repeat the original operation instead".to_owned(),
            ));
        }
        if original.reverted_by.is_some() {
            return Err(AccountError::Conflict(
                "this operation is already reverted".to_owned(),
            ));
        }

        let mut op = Origin::of(actor).operation(
            actor,
            original.scope,
            OperationKind::Revert,
            reason,
            original.clusters.clone(),
            json!({ "reverts": original.id, "kind": original.kind }),
        )?;
        op.reverts = Some(original.id);
        self.clusters.revert(original.id, &op).await?;
        Ok(op)
    }

    async fn visible(&self, viewer: &Viewer, id: ClusterId) -> Result<Cluster, AccountError> {
        self.clusters
            .cluster(id, &viewer.visibility())
            .await?
            .ok_or(AccountError::NotFound("cluster"))
    }

    async fn live(&self, viewer: &Viewer, id: ClusterId) -> Result<Cluster, AccountError> {
        alive(self.visible(viewer, id).await?)
    }
}

fn alive(cluster: Cluster) -> Result<Cluster, AccountError> {
    let id = cluster.id;
    match cluster.merged_into {
        _ if cluster.retired_at.is_none() => Ok(cluster),
        Some(into) => Err(AccountError::Conflict(format!(
            "cluster {id} was merged into {into}"
        ))),
        None => Err(AccountError::Conflict(format!("cluster {id} is retired"))),
    }
}

fn distinct(raw: Vec<EthAddress>) -> Result<Vec<EthAddress>, AccountError> {
    let mut seen = HashSet::new();
    let addresses: Vec<EthAddress> = raw.into_iter().filter(|a| seen.insert(*a)).collect();
    if addresses.is_empty() {
        return Err(AccountError::invalid("name at least one address"));
    }
    if addresses.len() > MAX_CLUSTER_ADDRESSES {
        return Err(AccountError::invalid(format!(
            "at most {MAX_CLUSTER_ADDRESSES} addresses at a time"
        )));
    }
    Ok(addresses)
}

fn heuristic_fits(heuristic: Heuristic) -> Result<(), AccountError> {
    if heuristic.utxo_only() {
        return Err(AccountError::invalid(format!(
            "{heuristic} needs a utxo chain, none is served yet"
        )));
    }
    Ok(())
}

fn members(
    cluster: &Cluster,
    addresses: &[EthAddress],
    heuristic: Heuristic,
    op: OperationId,
    now: OffsetDateTime,
) -> Vec<Member> {
    addresses
        .iter()
        .map(|address| Member {
            id: MemberId::new(),
            cluster: cluster.id,
            chain_id: cluster.chain_id,
            address: *address,
            heuristic,
            added_by_op: op,
            added_at: now,
        })
        .collect()
}
