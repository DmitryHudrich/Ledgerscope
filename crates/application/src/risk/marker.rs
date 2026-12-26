use std::{io, sync::Arc};

use time::OffsetDateTime;

use domain::{
    eth::{EthAddress, TagSource},
    registry::Risk,
};

use crate::{
    account::AccountError,
    eth::marks::{Mark, Marker, Marks, UNLABELED},
    registry::{Actor, AttributionService, Gate, MAX_LOOKUP, Visibility},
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
                for entity in &resolved.entities {
                    let Some(effective) = resolved.attributions.iter().find(|effective| {
                        effective.current && effective.attribution.entity == entity.id
                    }) else {
                        continue;
                    };
                    let provenance = &effective.attribution.provenance;
                    let mark = |category: &str, risk: Risk| Mark {
                        category: category.to_owned(),
                        name: entity.name.clone(),
                        risk,
                        confidence: provenance.confidence.value(),
                        source: TagSource::new(
                            provenance.source_kind,
                            provenance.source_name.clone(),
                            1,
                        ),
                        note: provenance.evidence.clone(),
                        since: None,
                        until: None,
                    };
                    let slot = marks.entry(resolved.address).or_default();
                    if entity.categories.is_empty() {
                        slot.push(mark(UNLABELED, entity.risk().unwrap_or(Risk::None)));
                    }
                    for category in &entity.categories {
                        slot.push(mark(
                            &category.slug,
                            entity.risk_override.unwrap_or(category.default_risk),
                        ));
                    }
                }
            }
        }
        Ok(marks)
    }
}
