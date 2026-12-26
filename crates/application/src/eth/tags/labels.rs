use domain::eth::{AddressLabel, Tag, TagSource, TagSubject};

use super::{Flows, Heuristic};

const KEYWORDS: &[(&str, &[&str])] = &[
    (
        "entity.exchange",
        &[
            "binance",
            "coinbase",
            "kraken",
            "okx",
            "okex",
            "bybit",
            "kucoin",
            "huobi",
            "htx",
            "bitfinex",
            "gate.io",
            "bitget",
            "mexc",
            "crypto.com",
            "exchange",
        ],
    ),
    (
        "entity.bridge",
        &[
            "bridge",
            "wormhole",
            "stargate",
            "layerzero",
            "hop protocol",
            "across",
            "synapse",
            "multichain",
            "orbiter",
            "portal",
        ],
    ),
    (
        "entity.mixer",
        &["tornado", "mixer", "railgun", "sinbad", "blender"],
    ),
    (
        "entity.dex",
        &[
            "uniswap",
            "sushiswap",
            "sunswap",
            "curve",
            "1inch",
            "0x protocol",
            "pancakeswap",
            "router",
        ],
    ),
    (
        "entity.lending",
        &["aave", "compound", "morpho", "maker", "spark"],
    ),
    ("entity.sanctioned", &["ofac", "sanction"]),
    ("entity.illicit", &["exploit", "hacker", "phish", "scam"]),
];

const CATEGORIES: &[(&str, &str)] = &[
    ("entity.sanctioned", "sanctioned_entity"),
    ("entity.illicit", "illicit"),
    ("entity.mixer", "mixer"),
    ("entity.exchange", "exchange"),
    ("entity.bridge", "bridge"),
    ("entity.dex", "defi_protocol"),
    ("entity.lending", "defi_protocol"),
];

pub fn label_category(label: &AddressLabel) -> Option<(&'static str, &'static str)> {
    let value = label.value().to_lowercase();
    CATEGORIES
        .iter()
        .filter(|(key, _)| !label.is_warning() || *key == "entity.illicit")
        .find_map(|(key, category)| {
            let (_, words) = KEYWORDS.iter().find(|(known, _)| known == key)?;
            words
                .iter()
                .find(|word| value.contains(*word))
                .map(|word| (*category, *word))
        })
}

pub struct LabelKeywords;

impl Heuristic for LabelKeywords {
    fn source(&self) -> TagSource {
        TagSource::heuristic("label_keywords", 2)
    }

    fn tag(&self, flows: &Flows<'_>) -> Vec<Tag> {
        let mut tags = Vec::new();

        for actor in flows.actors() {
            for (key, words) in KEYWORDS {
                let hit = actor
                    .labels()
                    .iter()
                    .filter(|label| !label.is_warning())
                    .find_map(|label| {
                        let value = label.value().to_lowercase();
                        words
                            .iter()
                            .find(|word| value.contains(*word))
                            .map(|word| (label, *word))
                    });
                let Some((label, word)) = hit else {
                    continue;
                };
                tags.push(
                    Tag::new(TagSubject::Address(*actor.address()), *key, self.source())
                        .with_confidence(0.7)
                        .with_note(format!(
                            "label \"{}\" from {} mentions \"{word}\"",
                            label.value(),
                            label.source()
                        )),
                );
            }
        }

        tags
    }
}

#[cfg(test)]
mod tests {
    use domain::eth::{Actor, ActorKind, AddressLabel};

    use super::*;
    use crate::eth::tags::fixtures::address;

    #[test]
    fn a_provider_label_names_the_entity_and_keeps_its_origin() {
        let actors = vec![Actor::new(
            address(1),
            ActorKind::Eoa,
            vec![AddressLabel::new(
                "Binance 14".to_owned(),
                "etherscan-json".to_owned(),
            )],
        )];
        let tags = LabelKeywords.tag(&Flows::new(&[], &actors));

        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].key(), "entity.exchange");
        assert!(tags[0].note().contains("etherscan-json"));
    }

    #[test]
    fn a_scam_is_not_a_sanction() {
        let named = |value: &str| {
            label_category(&AddressLabel::new(
                value.to_owned(),
                "etherscan-json".to_owned(),
            ))
            .map(|(category, _)| category)
        };
        assert_eq!(named("Fake_Phishing123"), Some("illicit"));
        assert_eq!(named("OFAC: Garantex Exchange"), Some("sanctioned_entity"));
        assert_eq!(named("Bybit Exploiter 4"), Some("illicit"));
        assert_eq!(named("Bybit 7"), Some("exchange"));
        assert_eq!(named("alice.eth"), None);
    }

    #[test]
    fn a_warning_does_not_name_the_entity() {
        let actors = vec![Actor::new(
            address(1),
            ActorKind::Eoa,
            vec![AddressLabel::warning(
                "Fake Binance".to_owned(),
                "tronscan".to_owned(),
            )],
        )];
        assert!(LabelKeywords.tag(&Flows::new(&[], &actors)).is_empty());
    }
}
