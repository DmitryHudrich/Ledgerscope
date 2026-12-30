use std::{collections::HashMap, io, sync::Arc};

use domain::{
    chain::Bucket,
    eth::{EthAddress, TagSource},
    registry::Risk,
};

use crate::eth::{
    ports::LabelProvider,
    tags::{KnownBridges, label_category},
};

pub const UNLABELED: &str = "unlabeled";
pub const SANCTIONED: &str = "sanctioned_entity";
pub const FROZEN: &str = "issuer_frozen";

const POOLED: &[&str] = &[
    "exchange",
    "p2p_exchange",
    "mixer",
    "bridge",
    "defi_protocol",
    "gambling",
    "merchant_services",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub category: String,
    pub name: String,
    pub risk: Risk,
    pub confidence: f32,
    pub source: TagSource,
    pub note: String,
    pub since: Option<u64>,
    pub until: Option<u64>,
}

impl Mark {
    pub fn pooled(&self) -> bool {
        POOLED.contains(&self.category.as_str())
    }

    pub fn open(&self) -> bool {
        self.until.is_none()
    }

    pub fn in_force(&self, from: u64, to: u64) -> bool {
        self.since.is_none_or(|since| since <= to) && self.until.is_none_or(|until| until > from)
    }
}

pub type Marks = HashMap<EthAddress, Vec<Mark>>;
pub type BucketMarks = HashMap<Bucket, Vec<Mark>>;

#[async_trait::async_trait]
pub trait Marker: Send + Sync {
    async fn marks(&self, addresses: &[EthAddress]) -> Result<Marks, io::Error>;
}

pub fn default_risk(category: &str) -> Risk {
    match category {
        "exchange" | "bridge" | "defi_protocol" | "merchant_services" => Risk::Low,
        "p2p_exchange" | "gambling" => Risk::Medium,
        "mixer" | FROZEN => Risk::High,
        "illicit" | "scam" | "stolen_funds" | "ransomware" | "darknet_market" | SANCTIONED => {
            Risk::Severe
        }
        _ => Risk::None,
    }
}

pub fn leading(marks: &[Mark]) -> Option<&Mark> {
    marks.iter().max_by(|left, right| {
        left.open()
            .cmp(&right.open())
            .then_with(|| left.risk.cmp(&right.risk))
            .then_with(|| left.confidence.total_cmp(&right.confidence))
            .then_with(|| right.category.cmp(&left.category))
    })
}

#[derive(Default)]
pub struct Markers {
    markers: Vec<Arc<dyn Marker>>,
}

impl Markers {
    pub fn new(markers: Vec<Arc<dyn Marker>>) -> Self {
        Self { markers }
    }

    pub fn push(&mut self, marker: Arc<dyn Marker>) {
        self.markers.push(marker);
    }
}

#[async_trait::async_trait]
impl Marker for Markers {
    async fn marks(&self, addresses: &[EthAddress]) -> Result<Marks, io::Error> {
        let mut all = Marks::new();
        for marker in &self.markers {
            for (address, marks) in marker.marks(addresses).await? {
                all.entry(address).or_default().extend(marks);
            }
        }
        Ok(all)
    }
}

pub struct LabelMarker {
    labels: Arc<dyn LabelProvider>,
}

impl LabelMarker {
    pub fn new(labels: Arc<dyn LabelProvider>) -> Self {
        Self { labels }
    }
}

#[async_trait::async_trait]
impl Marker for LabelMarker {
    async fn marks(&self, addresses: &[EthAddress]) -> Result<Marks, io::Error> {
        let labels = self.labels.fetch_labels_for(addresses).await?;
        let mut marks = Marks::new();
        for (address, labels) in labels {
            for label in labels {
                let Some((category, word)) = label_category(&label) else {
                    continue;
                };
                marks.entry(address).or_default().push(Mark {
                    category: category.to_owned(),
                    name: label.value().to_owned(),
                    risk: default_risk(category),
                    confidence: 0.7,
                    source: TagSource::heuristic("label_keywords", 2),
                    note: format!(
                        "label \"{}\" from {} mentions \"{word}\"",
                        label.value(),
                        label.source()
                    ),
                    since: None,
                    until: None,
                });
            }
        }
        Ok(marks)
    }
}

#[async_trait::async_trait]
impl Marker for KnownBridges {
    async fn marks(&self, addresses: &[EthAddress]) -> Result<Marks, io::Error> {
        Ok(addresses
            .iter()
            .filter_map(|address| {
                let bridge = self.listed(address)?;
                Some((
                    *address,
                    vec![Mark {
                        category: "bridge".to_owned(),
                        name: bridge.name.clone(),
                        risk: default_risk("bridge"),
                        confidence: bridge.confidence,
                        source: self.origin(),
                        note: bridge.evidence.clone(),
                        since: None,
                        until: None,
                    }],
                ))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn mark(category: &str, risk: Risk) -> Mark {
        Mark {
            category: category.to_owned(),
            name: category.to_owned(),
            risk,
            confidence: 1.0,
            source: TagSource::heuristic("test", 1),
            note: String::new(),
            since: None,
            until: None,
        }
    }

    #[test]
    fn the_riskiest_open_mark_leads() {
        let mut lifted = mark(SANCTIONED, Risk::Severe);
        lifted.until = Some(10);
        let marks = [
            lifted,
            mark("exchange", Risk::Low),
            mark("mixer", Risk::High),
        ];
        assert_eq!(leading(&marks).map(|m| m.category.as_str()), Some("mixer"));
    }

    #[test]
    fn a_mark_counts_only_within_its_period() {
        let mut listed = mark(SANCTIONED, Risk::Severe);
        listed.since = Some(100);
        listed.until = Some(200);
        assert!(!listed.in_force(10, 90));
        assert!(listed.in_force(90, 110));
        assert!(!listed.in_force(200, 300));
    }

    #[test]
    fn a_personal_wallet_does_not_pool_funds() {
        assert!(mark("mixer", Risk::High).pooled());
        assert!(!mark("stolen_funds", Risk::Severe).pooled());
        assert!(!mark("other", Risk::None).pooled());
    }
}
