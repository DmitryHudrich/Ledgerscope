use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use time::OffsetDateTime;

use domain::{
    eth::EthAddress,
    registry::{AddressRole, ClusterId, DismissalId, EntityId, FieldKind, RelationId},
};

use crate::{
    account::AccountError,
    eth::marks::{Mark, Marker},
    registry::{
        attributions::{AttributionService, MAX_LOOKUP},
        entities::redact,
        gate::Gate,
        interplay::{self, Interplay, Place, Transfer},
        model::{Actor, Cluster, Dismissal, Entity, Fact, Provenance, Relation, Visibility},
        ports::{DismissalStore, IdentityStore},
        resolve::{Path, Resolved},
    },
};

pub const MAX_GRAPH_ADDRESSES: usize = 10_000;
pub const MAX_GRAPH_ENTITIES: usize = 300;
pub const MAX_TRANSFERS: usize = 50_000;
const MAX_SHARED_VALUE: usize = 12;
const MAX_BASIS: usize = 300;
const MIN_NAME_CHARS: usize = 3;

#[derive(Clone, Debug)]
pub struct GraphMember {
    pub address: EthAddress,
    pub path: Path,
    pub role: AddressRole,
    pub provenance: Provenance,
    pub cluster: Option<ClusterId>,
    pub primary: bool,
}

#[derive(Clone, Debug)]
pub struct GraphEntity {
    pub entity: Entity,
    pub members: Vec<GraphMember>,
    pub clusters: Vec<Cluster>,
    pub facts: Vec<Fact>,
    pub relations: Vec<Relation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkBasis {
    Field {
        key: String,
        label: String,
        value: String,
    },
    Relation {
        id: RelationId,
        kind: domain::registry::RelationKind,
    },
}

#[derive(Clone, Debug)]
pub struct EntityLink {
    pub from: EntityId,
    pub to: EntityId,
    pub basis: LinkBasis,
    pub provenance: Vec<Provenance>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub low: EntityId,
    pub high: EntityId,
    pub basis: String,
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, Default)]
pub struct Overlay {
    pub entities: Vec<GraphEntity>,
    pub links: Vec<EntityLink>,
    pub suggestions: Vec<Suggestion>,
    pub dismissed: Vec<Dismissal>,
    pub unattributed: usize,
    pub truncated: bool,
}

#[derive(Clone, Debug)]
pub struct InterplayReport {
    pub interplay: Interplay,
    pub entities: Vec<Entity>,
}

#[derive(Clone, Debug)]
pub struct FieldInfo {
    pub label: String,
    pub kind: FieldKind,
}

pub struct GraphEntityService {
    attributions: Arc<AttributionService>,
    identity: Arc<dyn IdentityStore>,
    dismissals: Arc<dyn DismissalStore>,
    gate: Arc<Gate>,
}

impl GraphEntityService {
    pub fn new(
        attributions: Arc<AttributionService>,
        identity: Arc<dyn IdentityStore>,
        dismissals: Arc<dyn DismissalStore>,
        gate: Arc<Gate>,
    ) -> Self {
        Self {
            attributions,
            identity,
            dismissals,
            gate,
        }
    }

    pub async fn dismiss(
        &self,
        actor: &Actor,
        suggestion: Suggestion,
    ) -> Result<Dismissal, AccountError> {
        if !actor.can_write() {
            return Err(AccountError::forbidden("this api key only reads"));
        }
        let (low, high) = ordered(suggestion.low, suggestion.high)
            .ok_or_else(|| AccountError::invalid("a suggestion joins two different entities"))?;
        let basis = suggestion.basis.trim().to_owned();
        if basis.is_empty() || basis.chars().count() > MAX_BASIS {
            return Err(AccountError::invalid(format!(
                "the basis takes 1 to {MAX_BASIS} characters"
            )));
        }
        let dismissal = Dismissal {
            id: DismissalId::new(),
            user: actor.user.id,
            low,
            high,
            basis,
            label: suggestion.label.chars().take(MAX_BASIS).collect(),
            value: suggestion.value.chars().take(MAX_BASIS).collect(),
            created_at: OffsetDateTime::now_utc(),
        };
        self.dismissals.dismiss(&dismissal).await?;
        Ok(dismissal)
    }

    pub async fn restore(&self, actor: &Actor, id: DismissalId) -> Result<(), AccountError> {
        if !actor.can_write() {
            return Err(AccountError::forbidden("this api key only reads"));
        }
        if self.dismissals.restore(id, actor.user.id).await? {
            Ok(())
        } else {
            Err(AccountError::NotFound("dismissed suggestion"))
        }
    }

    async fn resolved(
        &self,
        visible: &Visibility,
        chain_id: u64,
        addresses: &[EthAddress],
    ) -> Result<Vec<Resolved>, AccountError> {
        if addresses.len() > MAX_GRAPH_ADDRESSES {
            return Err(AccountError::invalid(format!(
                "at most {MAX_GRAPH_ADDRESSES} addresses at a time"
            )));
        }
        let mut unique: Vec<EthAddress> = addresses.to_vec();
        unique.sort();
        unique.dedup();
        let items: Vec<(u64, EthAddress)> = unique.iter().map(|a| (chain_id, *a)).collect();
        let now = OffsetDateTime::now_utc();
        let mut found = Vec::with_capacity(items.len());
        for chunk in items.chunks(MAX_LOOKUP) {
            found.extend(
                self.attributions
                    .resolve_visible(visible, chunk, now)
                    .await?,
            );
        }
        Ok(found)
    }

    pub async fn overlay(
        &self,
        actor: &Actor,
        chain_id: u64,
        addresses: &[EthAddress],
    ) -> Result<Overlay, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let visible = viewer.visibility();
        let resolved = self.resolved(&visible, chain_id, addresses).await?;

        let mut unattributed = 0;
        let mut grouped: HashMap<EntityId, (Entity, Vec<GraphMember>, Vec<Cluster>)> =
            HashMap::new();
        for resolved in resolved {
            if resolved.best().is_none() || resolved.entities.is_empty() {
                unattributed += 1;
                continue;
            }
            for (index, entity) in resolved.entities.iter().enumerate() {
                let Some(effective) = resolved.attributions.iter().find(|effective| {
                    effective.current && effective.attribution.entity == entity.id
                }) else {
                    continue;
                };
                let slot = grouped
                    .entry(entity.id)
                    .or_insert_with(|| (entity.clone(), Vec::new(), Vec::new()));
                if let Some(cluster) = &resolved.cluster
                    && !slot.2.iter().any(|known| known.id == cluster.id)
                {
                    slot.2.push(cluster.clone());
                }
                let role = if effective.path == Path::Direct {
                    effective.attribution.role
                } else {
                    AddressRole::Unknown
                };
                slot.1.push(GraphMember {
                    address: resolved.address,
                    path: effective.path,
                    role,
                    provenance: effective.attribution.provenance.clone(),
                    cluster: resolved.cluster.as_ref().map(|cluster| cluster.id),
                    primary: index == 0,
                });
            }
        }

        let mut ranked: Vec<(Entity, Vec<GraphMember>, Vec<Cluster>)> =
            grouped.into_values().collect();
        ranked.sort_by(|left, right| {
            right
                .1
                .len()
                .cmp(&left.1.len())
                .then_with(|| left.0.name.cmp(&right.0.name))
        });
        let truncated = ranked.len() > MAX_GRAPH_ENTITIES;
        ranked.truncate(MAX_GRAPH_ENTITIES);

        let ids: Vec<EntityId> = ranked.iter().map(|(entity, _, _)| entity.id).collect();
        let mut facts_by: HashMap<EntityId, Vec<Fact>> = HashMap::new();
        for fact in self.identity.facts_of(&ids, &visible).await? {
            facts_by
                .entry(fact.entity)
                .or_default()
                .push(redact(&viewer, fact));
        }
        let mut relations_by =
            relations_by_entity(self.identity.relations_of(&ids, &visible).await?);

        let mut entities = Vec::with_capacity(ranked.len());
        for (entity, mut members, clusters) in ranked {
            members.sort_by_key(|member| member.address);
            let facts = facts_by.remove(&entity.id).unwrap_or_default();
            let relations = relations_by.remove(&entity.id).unwrap_or_default();
            entities.push(GraphEntity {
                entity,
                members,
                clusters,
                facts,
                relations,
            });
        }

        let fields: HashMap<String, FieldInfo> = self
            .identity
            .fields(&visible)
            .await?
            .into_iter()
            .map(|field| {
                (
                    field.key.as_str().to_owned(),
                    FieldInfo {
                        label: field.label,
                        kind: field.kind,
                    },
                )
            })
            .collect();
        let links = link_entities(&entities, &fields);
        let on_graph: Vec<EntityId> = entities.iter().map(|graph| graph.entity.id).collect();
        let dismissed = if on_graph.len() < 2 {
            Vec::new()
        } else {
            self.dismissals.dismissals(actor.user.id, &on_graph).await?
        };
        let suggestions = suggest_links(&entities, &fields, &links)
            .into_iter()
            .filter(|suggestion| {
                !dismissed.iter().any(|gone| {
                    gone.low == suggestion.low
                        && gone.high == suggestion.high
                        && gone.basis == suggestion.basis
                })
            })
            .collect();

        Ok(Overlay {
            entities,
            links,
            suggestions,
            dismissed,
            unattributed,
            truncated,
        })
    }

    pub async fn interplay(
        &self,
        actor: &Actor,
        transfers: &[Transfer],
        markers: &BTreeMap<u64, Box<dyn Marker>>,
    ) -> Result<InterplayReport, AccountError> {
        if transfers.len() > MAX_TRANSFERS {
            return Err(AccountError::invalid(format!(
                "at most {MAX_TRANSFERS} transfers at a time"
            )));
        }
        let viewer = self.gate.viewer(actor).await?;
        let visible = viewer.visibility();
        let mut chains: BTreeMap<u64, HashSet<EthAddress>> = BTreeMap::new();
        for transfer in transfers {
            for (chain, address) in [transfer.from, transfer.to] {
                chains.entry(chain).or_default().insert(address);
            }
        }

        let mut owner: HashMap<Place, EntityId> = HashMap::new();
        let mut entities: HashMap<EntityId, Entity> = HashMap::new();
        let mut services: HashSet<Place> = HashSet::new();
        for (chain, addresses) in chains {
            let addresses: Vec<EthAddress> = addresses.into_iter().collect();
            for resolved in self.resolved(&visible, chain, &addresses).await? {
                if resolved.best().is_none() {
                    continue;
                }
                let Some(entity) = resolved.entity else {
                    continue;
                };
                owner.insert((chain, resolved.address), entity.id);
                entities.entry(entity.id).or_insert(entity);
            }
            let Some(marker) = markers.get(&chain) else {
                continue;
            };
            services.extend(
                marker
                    .marks(&addresses)
                    .await?
                    .into_iter()
                    .filter(|(_, marks)| marks.iter().any(Mark::pooled))
                    .map(|(address, _)| (chain, address)),
            );
        }
        let interplay = interplay::analyze(transfers, &owner, &services);
        let mut entities: Vec<Entity> = entities.into_values().collect();
        entities.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(InterplayReport {
            interplay,
            entities,
        })
    }
}

fn relations_by_entity(relations: Vec<Relation>) -> HashMap<EntityId, Vec<Relation>> {
    let mut by: HashMap<EntityId, Vec<Relation>> = HashMap::new();
    for relation in relations {
        if relation.to.id != relation.from.id {
            by.entry(relation.to.id).or_default().push(relation.clone());
        }
        by.entry(relation.from.id).or_default().push(relation);
    }
    by
}

fn linkable(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Text | FieldKind::Url | FieldKind::Email | FieldKind::Phone | FieldKind::Handle
    )
}

pub fn names_field(key: &str) -> bool {
    key == "full_name" || key == "legal_name" || key.ends_with("_name")
}

fn ordered(a: EntityId, b: EntityId) -> Option<(EntityId, EntityId)> {
    match a.uuid().cmp(&b.uuid()) {
        std::cmp::Ordering::Less => Some((a, b)),
        std::cmp::Ordering::Greater => Some((b, a)),
        std::cmp::Ordering::Equal => None,
    }
}

fn name_key(value: &str) -> Option<String> {
    let normal = comparable(FieldKind::Text, value);
    let mut words: Vec<&str> = normal
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    words.sort_unstable();
    let key = words.join(" ");
    (key.chars().count() >= MIN_NAME_CHARS).then_some(key)
}

pub fn suggest_links(
    entities: &[GraphEntity],
    fields: &HashMap<String, FieldInfo>,
    links: &[EntityLink],
) -> Vec<Suggestion> {
    let mut named: BTreeMap<String, Vec<(EntityId, String, String)>> = BTreeMap::new();
    for graph in entities {
        let mut names: Vec<(String, String)> = vec![("Name".to_owned(), graph.entity.name.clone())];
        names.extend(
            graph
                .entity
                .aliases
                .iter()
                .map(|alias| ("Alias".to_owned(), alias.clone())),
        );
        for fact in &graph.facts {
            if !names_field(&fact.field_key) {
                continue;
            }
            let Some(value) = &fact.value else {
                continue;
            };
            let label = fields
                .get(&fact.field_key)
                .map_or_else(|| fact.field_key.clone(), |field| field.label.clone());
            names.push((label, value.clone()));
        }
        for (label, value) in names {
            if let Some(key) = name_key(&value) {
                named
                    .entry(key)
                    .or_default()
                    .push((graph.entity.id, label, value));
            }
        }
    }

    let linked: HashSet<(EntityId, EntityId)> = links
        .iter()
        .filter(|link| matches!(link.basis, LinkBasis::Relation { .. }))
        .filter_map(|link| ordered(link.from, link.to))
        .collect();

    let mut seen: HashSet<(EntityId, EntityId, String)> = HashSet::new();
    let mut suggestions = Vec::new();
    for (key, holders) in named {
        let distinct: HashSet<EntityId> = holders.iter().map(|(id, _, _)| *id).collect();
        if distinct.len() < 2 || distinct.len() > MAX_SHARED_VALUE {
            continue;
        }
        for (index, (a, label, value)) in holders.iter().enumerate() {
            for (b, _, _) in &holders[index + 1..] {
                let Some((low, high)) = ordered(*a, *b) else {
                    continue;
                };
                let basis = format!("name:{key}");
                if linked.contains(&(low, high)) || !seen.insert((low, high, basis.clone())) {
                    continue;
                }
                suggestions.push(Suggestion {
                    low,
                    high,
                    basis,
                    label: label.clone(),
                    value: value.clone(),
                });
            }
        }
    }
    suggestions
}

pub fn comparable(kind: FieldKind, value: &str) -> String {
    let lowered = value.trim().to_lowercase().replace('ё', "е");
    let squeezed = lowered.split_whitespace().collect::<Vec<_>>().join(" ");
    match kind {
        FieldKind::Handle => squeezed.trim_start_matches('@').to_owned(),
        FieldKind::Url => squeezed.trim_end_matches('/').to_owned(),
        _ => squeezed,
    }
}

pub fn link_entities(
    entities: &[GraphEntity],
    fields: &HashMap<String, FieldInfo>,
) -> Vec<EntityLink> {
    let on_graph: HashSet<EntityId> = entities.iter().map(|graph| graph.entity.id).collect();
    let mut shared: BTreeMap<(String, String), Vec<(EntityId, &Fact)>> = BTreeMap::new();
    for graph in entities {
        for fact in &graph.facts {
            let Some(value) = fact.value.as_deref() else {
                continue;
            };
            let Some(field) = fields.get(&fact.field_key) else {
                continue;
            };
            if !linkable(field.kind) || names_field(&fact.field_key) {
                continue;
            }
            let key = comparable(field.kind, value);
            if key.is_empty() {
                continue;
            }
            shared
                .entry((fact.field_key.clone(), key))
                .or_default()
                .push((graph.entity.id, fact));
        }
    }

    let mut links = Vec::new();
    for ((field_key, _), holders) in shared {
        let mut by_entity: BTreeMap<EntityId, Vec<&Fact>> = BTreeMap::new();
        for (entity, fact) in holders {
            by_entity.entry(entity).or_default().push(fact);
        }
        if by_entity.len() < 2 || by_entity.len() > MAX_SHARED_VALUE {
            continue;
        }
        let label = fields
            .get(&field_key)
            .map_or_else(|| field_key.clone(), |field| field.label.clone());
        let holders: Vec<(EntityId, Vec<&Fact>)> = by_entity.into_iter().collect();
        for (index, (from, from_facts)) in holders.iter().enumerate() {
            for (to, to_facts) in &holders[index + 1..] {
                let value = from_facts
                    .first()
                    .and_then(|fact| fact.value.clone())
                    .unwrap_or_default();
                links.push(EntityLink {
                    from: *from,
                    to: *to,
                    basis: LinkBasis::Field {
                        key: field_key.clone(),
                        label: label.clone(),
                        value,
                    },
                    provenance: from_facts
                        .iter()
                        .chain(to_facts.iter())
                        .map(|fact| fact.provenance.clone())
                        .collect(),
                });
            }
        }
    }

    let mut seen: HashSet<RelationId> = HashSet::new();
    for graph in entities {
        for relation in &graph.relations {
            if relation.from.id == relation.to.id
                || !on_graph.contains(&relation.from.id)
                || !on_graph.contains(&relation.to.id)
                || !seen.insert(relation.id)
            {
                continue;
            }
            links.push(EntityLink {
                from: relation.from.id,
                to: relation.to.id,
                basis: LinkBasis::Relation {
                    id: relation.id,
                    kind: relation.kind,
                },
                provenance: vec![relation.provenance.clone()],
            });
        }
    }

    links
}

#[cfg(test)]
mod tests {
    use domain::{
        account::UserId,
        eth::SourceKind,
        registry::{Confidence, EntityKind, FactId, FieldId, Method, RelationKind, Scope},
    };

    use super::*;
    use crate::registry::model::EntityRef;

    fn provenance() -> Provenance {
        Provenance {
            method: Method::Osint,
            source_kind: SourceKind::User,
            source_name: "test".to_owned(),
            confidence: Confidence::parse(0.8).unwrap(),
            evidence: String::new(),
        }
    }

    fn entity(name: &str) -> Entity {
        let now = OffsetDateTime::now_utc();
        Entity {
            id: EntityId::new(),
            scope: Scope::Global,
            shared_with: Vec::new(),
            kind: EntityKind::Person,
            name: name.to_owned(),
            aliases: Vec::new(),
            parent: None,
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

    fn fact(entity: &Entity, key: &str, value: Option<&str>) -> Fact {
        Fact {
            id: FactId::new(),
            scope: Scope::Global,
            entity: entity.id,
            field: Some(FieldId::new()),
            known: true,
            field_key: key.to_owned(),
            sensitive: false,
            value: value.map(str::to_owned),
            provenance: provenance(),
            observed_at: None,
            created_by: UserId::new(),
            created_at: OffsetDateTime::now_utc(),
        }
    }

    fn graph(entity: Entity, facts: Vec<Fact>, relations: Vec<Relation>) -> GraphEntity {
        GraphEntity {
            entity,
            members: Vec::new(),
            clusters: Vec::new(),
            facts,
            relations,
        }
    }

    fn fields() -> HashMap<String, FieldInfo> {
        HashMap::from([
            (
                "telegram".to_owned(),
                FieldInfo {
                    label: "Telegram".to_owned(),
                    kind: FieldKind::Handle,
                },
            ),
            (
                "full_name".to_owned(),
                FieldInfo {
                    label: "ФИО".to_owned(),
                    kind: FieldKind::Text,
                },
            ),
            (
                "country".to_owned(),
                FieldInfo {
                    label: "Country".to_owned(),
                    kind: FieldKind::Country,
                },
            ),
        ])
    }

    #[test]
    fn a_shared_handle_links_two_entities() {
        let alice = entity("Alice");
        let bob = entity("Bob");
        let carol = entity("Carol");
        let entities = vec![
            graph(
                alice.clone(),
                vec![fact(&alice, "telegram", Some("@Shadow"))],
                Vec::new(),
            ),
            graph(
                bob.clone(),
                vec![fact(&bob, "telegram", Some("shadow"))],
                Vec::new(),
            ),
            graph(
                carol.clone(),
                vec![fact(&carol, "telegram", Some("other"))],
                Vec::new(),
            ),
        ];

        let links = link_entities(&entities, &fields());

        assert_eq!(links.len(), 1);
        let ends = HashSet::from([links[0].from, links[0].to]);
        assert_eq!(ends, HashSet::from([alice.id, bob.id]));
        assert!(matches!(
            &links[0].basis,
            LinkBasis::Field { key, label, .. } if key == "telegram" && label == "Telegram"
        ));
        assert_eq!(links[0].provenance.len(), 2);
    }

    #[test]
    fn names_match_regardless_of_case_spacing_and_yo() {
        let a = entity("A");
        let b = entity("B");
        let entities = vec![
            graph(
                a.clone(),
                vec![fact(&a, "full_name", Some("Пётр  Иванов"))],
                Vec::new(),
            ),
            graph(
                b.clone(),
                vec![fact(&b, "full_name", Some("петр иванов"))],
                Vec::new(),
            ),
        ];

        assert!(link_entities(&entities, &fields()).is_empty());
        let suggested = suggest_links(&entities, &fields(), &[]);
        assert_eq!(suggested.len(), 1);
        assert_eq!(suggested[0].label, "ФИО");
    }

    #[test]
    fn the_same_name_in_any_word_order_is_only_suggested() {
        let a = entity("Иван Петров");
        let b = entity("петров  иван");
        let c = entity("Someone else");
        let entities = vec![
            graph(a.clone(), Vec::new(), Vec::new()),
            graph(b.clone(), Vec::new(), Vec::new()),
            graph(c, Vec::new(), Vec::new()),
        ];

        let suggested = suggest_links(&entities, &fields(), &[]);

        assert_eq!(suggested.len(), 1);
        assert_eq!(suggested[0].basis, "name:иван петров");
        let pair = ordered(a.id, b.id).unwrap();
        assert_eq!((suggested[0].low, suggested[0].high), pair);
    }

    #[test]
    fn a_relation_already_made_silences_the_suggestion() {
        let a = entity("Shadow");
        let b = entity("shadow");
        let entities = vec![
            graph(a.clone(), Vec::new(), Vec::new()),
            graph(b.clone(), Vec::new(), Vec::new()),
        ];
        let relation = EntityLink {
            from: b.id,
            to: a.id,
            basis: LinkBasis::Relation {
                id: RelationId::new(),
                kind: RelationKind::AssociatedWith,
            },
            provenance: Vec::new(),
        };

        assert!(suggest_links(&entities, &fields(), &[relation]).is_empty());
    }

    #[test]
    fn hidden_values_and_coarse_fields_do_not_link() {
        let a = entity("A");
        let b = entity("B");
        let entities = vec![
            graph(
                a.clone(),
                vec![fact(&a, "country", Some("RU")), fact(&a, "telegram", None)],
                Vec::new(),
            ),
            graph(
                b.clone(),
                vec![fact(&b, "country", Some("RU")), fact(&b, "telegram", None)],
                Vec::new(),
            ),
        ];

        assert!(link_entities(&entities, &fields()).is_empty());
    }

    #[test]
    fn a_relation_links_only_when_both_ends_are_on_the_graph() {
        let a = entity("A");
        let b = entity("B");
        let away = entity("Away");
        let relation = |to: &Entity| Relation {
            id: RelationId::new(),
            scope: Scope::Global,
            from: EntityRef {
                id: a.id,
                name: a.name.clone(),
                kind: a.kind,
            },
            to: to.as_ref(),
            kind: RelationKind::OwnerOf,
            provenance: provenance(),
            facts: Vec::new(),
            valid_from: None,
            valid_to: None,
            created_by: UserId::new(),
            created_at: OffsetDateTime::now_utc(),
        };
        let both = relation(&b);
        let entities = vec![
            graph(a.clone(), Vec::new(), vec![both.clone(), relation(&away)]),
            graph(b.clone(), Vec::new(), vec![both]),
        ];

        let links = link_entities(&entities, &fields());

        assert_eq!(links.len(), 1);
        assert_eq!((links[0].from, links[0].to), (a.id, b.id));
    }
}
