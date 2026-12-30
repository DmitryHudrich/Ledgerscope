use std::{io, sync::Arc};

use time::OffsetDateTime;

use domain::{
    eth::{EthAddress, TagSource},
    registry::{AddressRole, Risk},
};

use crate::{
    account::AccountError,
    eth::marks::{Mark, Marker, Marks, UNLABELED},
    registry::{
        Actor, AttributionService, Effective, Gate, MAX_LOOKUP, Path, Resolved, Visibility,
    },
};

pub struct RegistryMarker {
    attributions: Arc<AttributionService>,
    visible: Visibility,
    chain_id: u64,
}

impl RegistryMarker {
    pub async fn new(
        attributions: Arc<AttributionService>,
        gate: &Gate,
        actor: &Actor,
        chain_id: u64,
    ) -> Result<Self, AccountError> {
        Ok(Self {
            attributions,
            visible: gate.viewer(actor).await?.visibility(),
            chain_id,
        })
    }
}

#[async_trait::async_trait]
impl Marker for RegistryMarker {
    async fn marks(&self, addresses: &[EthAddress]) -> Result<Marks, io::Error> {
        let items: Vec<(u64, EthAddress)> = addresses
            .iter()
            .map(|address| (self.chain_id, *address))
            .collect();
        let mut marks = Marks::new();
        for chunk in items.chunks(MAX_LOOKUP) {
            let resolved = self
                .attributions
                .resolve_visible(&self.visible, chunk, OffsetDateTime::now_utc())
                .await
                .map_err(|error| io::Error::other(error.to_string()))?;
            for resolved in resolved {
                let found = marks_of(&resolved);
                if !found.is_empty() {
                    marks.entry(resolved.address).or_default().extend(found);
                }
            }
        }
        Ok(marks)
    }
}

fn marks_of(resolved: &Resolved) -> Vec<Mark> {
    let mut marks = Vec::new();
    for entity in &resolved.entities {
        let Some(effective) = resolved
            .attributions
            .iter()
            .find(|effective| effective.current && effective.attribution.entity == entity.id)
        else {
            continue;
        };
        let provenance = &effective.attribution.provenance;
        let mark = |category: &str, risk: Risk| Mark {
            category: category.to_owned(),
            name: entity.name.clone(),
            risk,
            confidence: provenance.confidence.value(),
            source: TagSource::new(provenance.source_kind, provenance.source_name.clone(), 1),
            note: note_of(effective),
            since: None,
            until: None,
        };
        if entity.categories.is_empty() {
            marks.push(mark(UNLABELED, entity.risk().unwrap_or(Risk::None)));
        }
        for category in &entity.categories {
            marks.push(mark(
                &category.slug,
                entity.risk_override.unwrap_or(category.default_risk),
            ));
        }
    }
    marks
}

fn note_of(effective: &Effective) -> String {
    let evidence = &effective.attribution.provenance.evidence;
    match effective.attribution.role {
        AddressRole::Unknown => evidence.clone(),
        _ if effective.path != Path::Direct => evidence.clone(),
        role if evidence.is_empty() => role.as_str().to_owned(),
        role => format!("{role}: {evidence}"),
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::U256;

    use domain::{
        account::UserId,
        chain::Bucket,
        eth::SourceKind,
        registry::{
            AttributionId, CategoryId, Confidence, EntityId, EntityKind, Method, OperationId, Scope,
        },
    };

    use super::*;
    use crate::{
        eth::{
            exposure::{Exposure, ExposureRow, Standing},
            marks::BucketMarks,
            rules::{Rule, RuleSet},
        },
        registry::{Attribution, CategoryRef, Entity, Provenance, Target},
        taint::{Asset, Direction, TaintMethod},
    };

    fn held(role: AddressRole, categories: &[&str]) -> Resolved {
        let now = OffsetDateTime::now_utc();
        let address = EthAddress::from([1; 20]);
        let entity = Entity {
            id: EntityId::new(),
            scope: Scope::Global,
            shared_with: Vec::new(),
            kind: EntityKind::Organization,
            name: "Kraken".to_owned(),
            aliases: Vec::new(),
            parent: None,
            categories: categories
                .iter()
                .map(|slug| CategoryRef {
                    id: CategoryId::new(),
                    slug: (*slug).to_owned(),
                    name: (*slug).to_owned(),
                    default_risk: Risk::Low,
                })
                .collect(),
            jurisdiction: None,
            website: None,
            description: String::new(),
            risk_override: None,
            created_by: UserId::new(),
            created_at: now,
            updated_at: now,
        };
        let attribution = Attribution {
            id: AttributionId::new(),
            scope: Scope::Global,
            chain_id: 1,
            target: Target::Address(address),
            entity: entity.id,
            role,
            provenance: Provenance {
                method: Method::Osint,
                source_kind: SourceKind::User,
                source_name: "Alice".to_owned(),
                confidence: Confidence::parse(0.8).unwrap(),
                evidence: "https://example.com/proof".to_owned(),
            },
            valid_from: None,
            valid_to: None,
            created_by: UserId::new(),
            created_at: now,
            added_by_op: OperationId::new(),
            restored_from: None,
        };
        Resolved {
            chain_id: 1,
            address,
            cluster: None,
            attributions: vec![Effective {
                attribution,
                path: Path::Direct,
                derived_from: None,
                current: true,
                entity: None,
                support: 1,
            }],
            entity: Some(entity.clone()),
            entities: vec![entity],
            role,
        }
    }

    #[test]
    fn a_deposit_address_of_an_exchange_stops_a_trace_like_its_hot_wallet() {
        for role in [
            AddressRole::Deposit,
            AddressRole::HotWallet,
            AddressRole::ColdWallet,
        ] {
            let marks = marks_of(&held(role, &["exchange"]));
            assert_eq!(marks.len(), 1);
            assert!(marks[0].pooled());
            assert_eq!(marks[0].source.name(), "Alice");
            assert_eq!(marks[0].note, format!("{role}: https://example.com/proof"));
        }
        let unknown = marks_of(&held(AddressRole::Unknown, &["exchange"]));
        assert_eq!(unknown[0].note, "https://example.com/proof");
    }

    #[test]
    fn an_address_whose_time_has_passed_is_not_marked() {
        let mut resolved = held(AddressRole::Deposit, &["exchange"]);
        resolved.attributions[0].current = false;
        assert!(marks_of(&resolved).is_empty());
    }

    #[test]
    fn a_rule_on_exchanges_sees_a_written_down_address() {
        let resolved = held(AddressRole::Deposit, &["exchange"]);
        let bucket = Bucket::of_eth(resolved.chain_id, &resolved.address);
        let marks = BucketMarks::from([(bucket, marks_of(&resolved))]);
        let exposure = Exposure {
            direction: Direction::Forward,
            method: TaintMethod::Haircut,
            asset: Asset::native(1),
            total: U256::from(100),
            unattributed: U256::ZERO,
            rows: vec![ExposureRow {
                address: bucket,
                standing: Standing::Arrived,
                amount: U256::from(60),
                share_bps: 6_000,
                hops: Some(1),
                first: Some(1),
                last: Some(2),
            }],
            categories: Vec::new(),
        };
        let rules = RuleSet {
            rules: vec![Rule {
                categories: vec!["exchange".to_owned()],
                ..RuleSet::standard().rules[0].clone()
            }],
            ..RuleSet::standard()
        };
        let verdicts = rules.judge(&[exposure], &marks);
        assert_eq!(verdicts.len(), 1);
        assert_eq!(verdicts[0].amount, U256::from(60));
        assert_eq!(verdicts[0].grounds[0].name, "Kraken");
    }
}
