use std::collections::HashMap;

use serde::Deserialize;

use domain::eth::{EthAddress, SourceKind, Tag, TagSource, TagSubject};

use super::{Flows, Heuristic};

const TRON_BRIDGES: &str = include_str!("../../../data/tron-bridges.json");

#[derive(Deserialize)]
struct Listing {
    entities: Vec<ListedEntity>,
}

#[derive(Deserialize)]
struct ListedEntity {
    name: String,
    addresses: Vec<ListedAddress>,
}

#[derive(Deserialize)]
struct ListedAddress {
    chain: u64,
    address: String,
    #[serde(default)]
    arrivals_only: bool,
    provenance: ListedProvenance,
}

#[derive(Deserialize)]
struct ListedProvenance {
    confidence: f32,
    evidence: String,
}

pub struct Bridge {
    pub name: String,
    pub confidence: f32,
    pub evidence: String,
    arrivals_only: bool,
}

pub struct KnownBridges {
    listed: HashMap<EthAddress, Bridge>,
}

impl KnownBridges {
    pub fn on(chain_id: u64) -> Self {
        let listing = serde_json::from_str::<Listing>(TRON_BRIDGES)
            .inspect_err(|error| tracing::error!("the list of bridges is unreadable: {error}"))
            .map(|listing| listing.entities)
            .unwrap_or_default();
        let mut listed = HashMap::new();
        for entity in listing {
            for entry in entity.addresses {
                if entry.chain != chain_id {
                    continue;
                }
                match EthAddress::parse_any(&entry.address) {
                    Ok(address) => {
                        listed.insert(
                            address,
                            Bridge {
                                name: entity.name.clone(),
                                confidence: entry.provenance.confidence,
                                evidence: entry.provenance.evidence,
                                arrivals_only: entry.arrivals_only,
                            },
                        );
                    }
                    Err(error) => tracing::error!("bridge {}: {error}", entry.address),
                }
            }
        }
        Self { listed }
    }

    pub fn listed(&self, address: &EthAddress) -> Option<&Bridge> {
        self.listed.get(address)
    }

    pub fn origin(&self) -> TagSource {
        TagSource::new(SourceKind::Agent, "tron-bridges", 1)
    }
}

impl Heuristic for KnownBridges {
    fn source(&self) -> TagSource {
        self.origin()
    }

    fn tag(&self, flows: &Flows<'_>) -> Vec<Tag> {
        flows
            .actors()
            .filter_map(|actor| {
                let bridge = self.listed.get(actor.address())?;
                Some(
                    Tag::new(
                        TagSubject::Address(*actor.address()),
                        if bridge.arrivals_only {
                            "entity.bridge.arrivals"
                        } else {
                            "entity.bridge"
                        },
                        self.source(),
                    )
                    .with_confidence(bridge.confidence)
                    .with_note(format!("{}: {}", bridge.name, bridge.evidence)),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use domain::eth::{Actor, ActorKind};

    use super::*;

    const TRON: u64 = 728_126_428;

    #[test]
    fn every_listed_bridge_has_a_readable_address_and_evidence() {
        let bridges = KnownBridges::on(TRON);
        let listing: Listing = serde_json::from_str(TRON_BRIDGES).unwrap();
        let written: usize = listing.entities.iter().map(|e| e.addresses.len()).sum();
        assert_eq!(bridges.listed.len(), written);
        assert!(bridges.listed.values().all(|b| !b.evidence.is_empty()));
    }

    #[test]
    fn a_bridge_is_tagged_only_on_its_own_chain() {
        let address = EthAddress::parse_any("TX2Ut1reF59i2WPzsYVoMfA25EkUkavnd5").unwrap();
        let actors = vec![Actor::new(address, ActorKind::Eoa, Vec::new())];
        let tags = KnownBridges::on(TRON).tag(&Flows::new(&[], &actors));
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].key(), "entity.bridge");
        assert!(tags[0].note().starts_with("deBridge"));
        assert!(
            KnownBridges::on(1)
                .tag(&Flows::new(&[], &actors))
                .is_empty()
        );
    }
}
