use std::collections::{HashMap, HashSet};

use time::OffsetDateTime;

use domain::{
    account::Owner,
    eth::EthAddress,
    registry::{AddressRole, AttributionId, ClusterId, EntityId, Scope},
};

use crate::registry::model::{Attribution, Cluster, Entity, EntityRef, Member, Target};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Path {
    Direct,
    Cluster,
    Propagation,
}

#[derive(Clone, Debug)]
pub struct Effective {
    pub attribution: Attribution,
    pub path: Path,
    pub derived_from: Option<AttributionId>,
    pub current: bool,
    pub entity: Option<EntityRef>,
    pub support: usize,
}

#[derive(Clone, Debug)]
pub struct Resolved {
    pub chain_id: u64,
    pub address: EthAddress,
    pub cluster: Option<Cluster>,
    pub attributions: Vec<Effective>,
    pub entity: Option<Entity>,
    pub role: AddressRole,
    pub conflict: bool,
}

impl Resolved {
    pub fn best(&self) -> Option<&Effective> {
        self.attributions
            .first()
            .filter(|effective| effective.current)
    }
}

#[derive(Default)]
pub struct Known {
    pub members: Vec<Member>,
    pub clusters: HashMap<ClusterId, Cluster>,
    pub attributions: Vec<Attribution>,
    pub within: Vec<(ClusterId, Attribution)>,
    pub entities: HashMap<EntityId, Entity>,
}

fn specificity(scope: Scope) -> u8 {
    match scope {
        Scope::Owned(Owner::User(_)) => 0,
        Scope::Owned(Owner::Team(_)) => 1,
        Scope::Global => 2,
    }
}

pub fn resolve(items: &[(u64, EthAddress)], known: &Known, at: OffsetDateTime) -> Vec<Resolved> {
    let mut clusters_of: HashMap<(u64, EthAddress), Vec<&Cluster>> = HashMap::new();
    for member in &known.members {
        if let Some(cluster) = known.clusters.get(&member.cluster) {
            clusters_of
                .entry((member.chain_id, member.address))
                .or_default()
                .push(cluster);
        }
    }

    let mut on_address: HashMap<(u64, EthAddress), Vec<&Attribution>> = HashMap::new();
    let mut on_cluster: HashMap<ClusterId, Vec<&Attribution>> = HashMap::new();
    for attribution in &known.attributions {
        match attribution.target {
            Target::Address(address) => on_address
                .entry((attribution.chain_id, address))
                .or_default()
                .push(attribution),
            Target::Cluster(cluster) => on_cluster.entry(cluster).or_default().push(attribution),
        }
    }

    let mut within: HashMap<ClusterId, Vec<&Attribution>> = HashMap::new();
    for (cluster, attribution) in &known.within {
        within.entry(*cluster).or_default().push(attribution);
    }

    items
        .iter()
        .map(|&(chain_id, address)| {
            let mut clusters = clusters_of
                .get(&(chain_id, address))
                .cloned()
                .unwrap_or_default();
            clusters
                .sort_by_key(|cluster| (specificity(cluster.scope), std::cmp::Reverse(cluster.id)));

            let mut seen = HashSet::new();
            let mut found = Vec::new();
            let mut push = |attribution: &Attribution, path: Path| {
                if !seen.insert(attribution.id) {
                    return;
                }
                found.push(Effective {
                    attribution: attribution.clone(),
                    path,
                    derived_from: (path == Path::Propagation).then_some(attribution.id),
                    current: attribution.valid_at(at),
                    entity: known.entities.get(&attribution.entity).map(Entity::as_ref),
                    support: 1,
                });
            };

            for attribution in on_address.get(&(chain_id, address)).into_iter().flatten() {
                push(attribution, Path::Direct);
            }
            for cluster in &clusters {
                for attribution in on_cluster.get(&cluster.id).into_iter().flatten() {
                    push(attribution, Path::Cluster);
                }
            }
            for cluster in &clusters {
                for attribution in within.get(&cluster.id).into_iter().flatten() {
                    push(attribution, Path::Propagation);
                }
            }

            found.sort_by(|a, b| {
                b.current
                    .cmp(&a.current)
                    .then(a.path.cmp(&b.path))
                    .then(
                        b.attribution
                            .provenance
                            .confidence
                            .value()
                            .total_cmp(&a.attribution.provenance.confidence.value()),
                    )
                    .then(b.attribution.created_at.cmp(&a.attribution.created_at))
            });

            let conflict = conflicting(&found, &known.entities);
            let found = collapse(found);
            let best_entity = found
                .first()
                .filter(|effective| effective.current)
                .and_then(|effective| known.entities.get(&effective.attribution.entity))
                .cloned();
            let role = found
                .iter()
                .find(|effective| effective.current && effective.path == Path::Direct)
                .map_or(AddressRole::Unknown, |effective| effective.attribution.role);

            Resolved {
                chain_id,
                address,
                cluster: clusters.first().map(|cluster| (*cluster).clone()),
                attributions: found,
                entity: best_entity,
                role,
                conflict,
            }
        })
        .collect()
}

fn collapse(found: Vec<Effective>) -> Vec<Effective> {
    let mut kept: Vec<Effective> = Vec::with_capacity(found.len());
    let mut spread: HashMap<(EntityId, bool), usize> = HashMap::new();
    for effective in found {
        if effective.path != Path::Propagation {
            kept.push(effective);
            continue;
        }
        let key = (effective.attribution.entity, effective.current);
        match spread.get(&key) {
            Some(&index) => kept[index].support += 1,
            None => {
                spread.insert(key, kept.len());
                kept.push(effective);
            }
        }
    }
    kept
}

pub fn conflicting(found: &[Effective], entities: &HashMap<EntityId, Entity>) -> bool {
    let current: Vec<EntityId> = found
        .iter()
        .filter(|effective| effective.current)
        .map(|effective| effective.attribution.entity)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let parent = |id: &EntityId| {
        entities
            .get(id)
            .and_then(|entity| entity.parent.as_ref())
            .map(|parent| parent.id)
    };

    current.iter().enumerate().any(|(i, a)| {
        current[i + 1..]
            .iter()
            .any(|b| parent(a) != Some(*b) && parent(b) != Some(*a))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::model::Provenance;
    use domain::{
        account::{TeamId, UserId},
        eth::SourceKind,
        registry::{Confidence, EntityKind, Heuristic, MemberId, Method, OperationId},
    };
    use time::Duration;

    fn address(byte: u8) -> EthAddress {
        EthAddress::from([byte; 20])
    }

    fn entity(name: &str, parent: Option<&Entity>) -> Entity {
        let now = OffsetDateTime::now_utc();
        Entity {
            id: EntityId::new(),
            scope: Scope::Global,
            kind: EntityKind::Organization,
            name: name.to_owned(),
            aliases: Vec::new(),
            parent: parent.map(Entity::as_ref),
            categories: Vec::new(),
            jurisdiction: None,
            website: None,
            description: String::new(),
            risk_override: None,
            created_by: UserId::new(),
            created_at: now,
            updated_at: now,
        }
    }

    fn cluster(scope: Scope) -> Cluster {
        let now = OffsetDateTime::now_utc();
        Cluster {
            id: ClusterId::new(),
            scope,
            chain_id: 1,
            size: 0,
            created_by: UserId::new(),
            created_at: now,
            updated_at: now,
            retired_at: None,
            merged_into: None,
        }
    }

    fn member(cluster: &Cluster, address: EthAddress) -> Member {
        Member {
            id: MemberId::new(),
            cluster: cluster.id,
            chain_id: 1,
            address,
            heuristic: Heuristic::Manual,
            added_by_op: OperationId::new(),
            added_at: OffsetDateTime::now_utc(),
        }
    }

    fn attribution(target: Target, entity: &Entity, confidence: f32) -> Attribution {
        Attribution {
            id: AttributionId::new(),
            scope: Scope::Global,
            chain_id: 1,
            target,
            entity: entity.id,
            role: AddressRole::Deposit,
            provenance: Provenance {
                method: Method::Osint,
                source_kind: SourceKind::User,
                source_name: "test".to_owned(),
                confidence: Confidence::parse(confidence).unwrap(),
                evidence: String::new(),
            },
            valid_from: None,
            valid_to: None,
            created_by: UserId::new(),
            created_at: OffsetDateTime::now_utc(),
            added_by_op: OperationId::new(),
            restored_from: None,
        }
    }

    fn known(entities: &[&Entity]) -> Known {
        Known {
            entities: entities.iter().map(|e| (e.id, (*e).clone())).collect(),
            ..Known::default()
        }
    }

    #[test]
    fn an_address_attribution_spreads_over_its_cluster() {
        let binance = entity("Binance", None);
        let group = cluster(Scope::Global);
        let mut known = known(&[&binance]);
        known.clusters.insert(group.id, group.clone());
        known.members = vec![member(&group, address(1)), member(&group, address(2))];
        let source = attribution(Target::Address(address(1)), &binance, 0.9);
        known.within = vec![(group.id, source.clone())];
        known.attributions = vec![source.clone()];

        let resolved = resolve(
            &[(1, address(1)), (1, address(2)), (1, address(3))],
            &known,
            OffsetDateTime::now_utc(),
        );

        assert_eq!(resolved[0].best().unwrap().path, Path::Direct);
        assert_eq!(resolved[0].role, AddressRole::Deposit);
        let spread = resolved[1].best().unwrap();
        assert_eq!(spread.path, Path::Propagation);
        assert_eq!(spread.derived_from, Some(source.id));
        assert_eq!(resolved[1].entity.as_ref().unwrap().name, "Binance");
        assert_eq!(resolved[1].role, AddressRole::Unknown);
        assert!(resolved[2].best().is_none());
        assert!(resolved[2].cluster.is_none());
    }

    #[test]
    fn two_entities_on_one_cluster_raise_a_conflict_unless_one_owns_the_other() {
        let binance = entity("Binance", None);
        let binance_us = entity("Binance US", Some(&binance));
        let garantex = entity("Garantex", None);
        let group = cluster(Scope::Global);

        let mut family = known(&[&binance, &binance_us]);
        family.clusters.insert(group.id, group.clone());
        family.members = vec![member(&group, address(1))];
        family.attributions = vec![
            attribution(Target::Cluster(group.id), &binance, 0.9),
            attribution(Target::Address(address(1)), &binance_us, 0.8),
        ];
        assert!(!resolve(&[(1, address(1))], &family, OffsetDateTime::now_utc())[0].conflict);

        let mut feud = known(&[&binance, &garantex]);
        feud.clusters.insert(group.id, group.clone());
        feud.members = vec![member(&group, address(1))];
        feud.attributions = vec![
            attribution(Target::Cluster(group.id), &binance, 0.9),
            attribution(Target::Cluster(group.id), &garantex, 0.6),
        ];
        let resolved = resolve(&[(1, address(1))], &feud, OffsetDateTime::now_utc());
        assert!(resolved[0].conflict);
        assert_eq!(resolved[0].attributions.len(), 2);
        assert_eq!(resolved[0].entity.as_ref().unwrap().name, "Binance");
    }

    #[test]
    fn an_expired_attribution_stays_listed_but_does_not_lead() {
        let old = entity("Old owner", None);
        let new = entity("New owner", None);
        let now = OffsetDateTime::now_utc();
        let mut known = known(&[&old, &new]);
        let mut expired = attribution(Target::Address(address(1)), &old, 1.0);
        expired.valid_to = Some(now - Duration::days(1));
        let current = attribution(Target::Address(address(1)), &new, 0.5);
        known.attributions = vec![expired, current];

        let resolved = &resolve(&[(1, address(1))], &known, now)[0];

        assert_eq!(resolved.entity.as_ref().unwrap().name, "New owner");
        assert!(!resolved.conflict);
        assert_eq!(resolved.attributions.len(), 2);
        assert!(!resolved.attributions[1].current);

        let past = &resolve(&[(1, address(1))], &known, now - Duration::days(2))[0];
        assert!(past.conflict);
    }

    #[test]
    fn many_addresses_of_one_entity_spread_as_one_line() {
        let binance = entity("Binance", None);
        let group = cluster(Scope::Global);
        let mut known = known(&[&binance]);
        known.clusters.insert(group.id, group.clone());
        known.members = vec![member(&group, address(9))];
        known.within = (1..=40)
            .map(|byte| {
                (
                    group.id,
                    attribution(
                        Target::Address(address(byte)),
                        &binance,
                        f32::from(byte) / 100.0,
                    ),
                )
            })
            .collect();

        let resolved = &resolve(&[(1, address(9))], &known, OffsetDateTime::now_utc())[0];

        assert_eq!(resolved.attributions.len(), 1);
        assert_eq!(resolved.attributions[0].support, 40);
        assert_eq!(
            resolved.attributions[0]
                .attribution
                .provenance
                .confidence
                .value(),
            0.4
        );
    }

    #[test]
    fn the_most_specific_cluster_is_shown() {
        let global = cluster(Scope::Global);
        let team = cluster(Scope::Owned(Owner::Team(TeamId::new())));
        let mut known = Known::default();
        known.clusters.insert(global.id, global.clone());
        known.clusters.insert(team.id, team.clone());
        known.members = vec![member(&global, address(1)), member(&team, address(1))];

        let resolved = &resolve(&[(1, address(1))], &known, OffsetDateTime::now_utc())[0];

        assert_eq!(resolved.cluster.as_ref().unwrap().id, team.id);
    }

    #[test]
    fn the_same_address_on_another_chain_stays_apart() {
        let binance = entity("Binance", None);
        let mut known = known(&[&binance]);
        known.attributions = vec![attribution(Target::Address(address(1)), &binance, 1.0)];

        let resolved = resolve(&[(56, address(1))], &known, OffsetDateTime::now_utc());

        assert!(resolved[0].attributions.is_empty());
    }
}
