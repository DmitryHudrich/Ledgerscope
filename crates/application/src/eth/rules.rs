use std::collections::BTreeSet;

use alloy_primitives::U256;
use serde::{Deserialize, Serialize};

use domain::{chain::Bucket, registry::Risk};

use crate::{
    eth::{
        exposure::{Exposure, part_bps},
        marks::{BucketMarks, Mark},
    },
    taint::{Asset, Direction, FULL_SHARE_BPS},
};

const MAX_RULES: usize = 50;
const MAX_TITLE: usize = 160;
const MAX_CATEGORIES: usize = 30;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleDirection {
    #[default]
    Any,
    Forward,
    Backward,
}

impl RuleDirection {
    fn covers(self, direction: Direction) -> bool {
        matches!(
            (self, direction),
            (RuleDirection::Any, _)
                | (RuleDirection::Forward, Direction::Forward)
                | (RuleDirection::Backward, Direction::Backward)
        )
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub min_risk: Option<Risk>,
    #[serde(default)]
    pub direction: RuleDirection,
    #[serde(default)]
    pub max_hops: Option<u32>,
    #[serde(default)]
    pub min_share_bps: u64,
    pub verdict: Risk,
}

impl Rule {
    fn matches(&self, mark: &Mark) -> bool {
        (self.categories.is_empty() || self.categories.contains(&mark.category))
            && self.min_risk.is_none_or(|risk| mark.risk >= risk)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct RuleSet {
    pub name: String,
    pub version: u32,
    pub rules: Vec<Rule>,
}

#[derive(Clone, Debug)]
pub struct Verdict {
    pub rule: String,
    pub title: String,
    pub risk: Risk,
    pub direction: Direction,
    pub asset: Asset,
    pub amount: U256,
    pub share_bps: u64,
    pub nearest: Option<u32>,
    pub addresses: Vec<Bucket>,
    pub grounds: Vec<Mark>,
}

impl RuleSet {
    pub fn standard() -> Self {
        let rule = |id: &str, title: &str, categories: &[&str], hops, share, verdict| Rule {
            id: id.to_owned(),
            title: title.to_owned(),
            categories: categories.iter().map(|slug| (*slug).to_owned()).collect(),
            min_risk: None,
            direction: RuleDirection::Any,
            max_hops: hops,
            min_share_bps: share,
            verdict,
        };
        let illicit = &[
            "illicit",
            "scam",
            "stolen_funds",
            "ransomware",
            "darknet_market",
        ];
        Self {
            name: "standard".to_owned(),
            version: 1,
            rules: vec![
                rule(
                    "sanctions_direct",
                    "Direct dealings with a sanctioned address",
                    &["sanctioned_entity"],
                    Some(1),
                    0,
                    Risk::Severe,
                ),
                rule(
                    "sanctions_indirect",
                    "Sanctioned address further along the trace",
                    &["sanctioned_entity"],
                    None,
                    0,
                    Risk::High,
                ),
                rule(
                    "issuer_frozen",
                    "Address frozen by the token issuer",
                    &["issuer_frozen"],
                    None,
                    0,
                    Risk::High,
                ),
                rule(
                    "illicit_direct",
                    "Direct dealings with an illicit address",
                    illicit,
                    Some(1),
                    0,
                    Risk::High,
                ),
                rule(
                    "illicit_share",
                    "At least 5% linked to illicit addresses",
                    illicit,
                    None,
                    500,
                    Risk::High,
                ),
                rule(
                    "mixer_near",
                    "At least 5% through a mixer within three hops",
                    &["mixer"],
                    Some(3),
                    500,
                    Risk::High,
                ),
                rule(
                    "mixer_any",
                    "A mixer on the trace",
                    &["mixer"],
                    None,
                    0,
                    Risk::Medium,
                ),
                rule(
                    "high_risk_services",
                    "At least 25% through gambling or P2P exchange",
                    &["gambling", "p2p_exchange"],
                    None,
                    2_500,
                    Risk::Medium,
                ),
            ],
        }
    }

    pub fn check(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.chars().count() > MAX_TITLE {
            return Err(format!("the name takes 1 to {MAX_TITLE} characters"));
        }
        if self.rules.is_empty() || self.rules.len() > MAX_RULES {
            return Err(format!("a rule set takes 1 to {MAX_RULES} rules"));
        }
        let mut ids = BTreeSet::new();
        for rule in &self.rules {
            if rule.id.is_empty()
                || rule.id.len() > 64
                || !rule
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
            {
                return Err(format!(
                    "\"{}\" is not a rule id: use a-z, 0-9 and _",
                    rule.id
                ));
            }
            if !ids.insert(rule.id.as_str()) {
                return Err(format!("two rules share the id {}", rule.id));
            }
            if rule.title.trim().is_empty() || rule.title.chars().count() > MAX_TITLE {
                return Err(format!("rule {} needs a title", rule.id));
            }
            if rule.categories.is_empty() && rule.min_risk.is_none() {
                return Err(format!(
                    "rule {} needs categories or a minimal risk",
                    rule.id
                ));
            }
            if rule.categories.len() > MAX_CATEGORIES {
                return Err(format!("rule {} names too many categories", rule.id));
            }
            if rule.min_share_bps > FULL_SHARE_BPS {
                return Err(format!("rule {} asks for more than 100%", rule.id));
            }
        }
        Ok(())
    }

    pub fn judge(&self, exposures: &[Exposure], marks: &BucketMarks) -> Vec<Verdict> {
        let mut verdicts = Vec::new();
        for exposure in exposures {
            for rule in self
                .rules
                .iter()
                .filter(|rule| rule.direction.covers(exposure.direction))
            {
                let mut amount = U256::ZERO;
                let mut nearest: Option<u32> = None;
                let mut addresses = Vec::new();
                let mut grounds: Vec<Mark> = Vec::new();
                for row in &exposure.rows {
                    if rule
                        .max_hops
                        .is_some_and(|limit| row.hops.is_none_or(|hops| hops > limit))
                        || row.hops == Some(0)
                    {
                        continue;
                    }
                    let mut hit = false;
                    for mark in marks.get(&row.address).into_iter().flatten() {
                        let timely = match (row.first, row.last) {
                            (Some(first), Some(last)) => mark.in_force(first, last),
                            _ => mark.open(),
                        };
                        if rule.matches(mark) && (timely || mark.open()) {
                            hit = true;
                            if !grounds.contains(mark) {
                                grounds.push(mark.clone());
                            }
                        }
                    }
                    if !hit {
                        continue;
                    }
                    amount = amount.saturating_add(row.amount);
                    nearest = match (nearest, row.hops) {
                        (Some(known), Some(hops)) => Some(known.min(hops)),
                        (known, hops) => known.or(hops),
                    };
                    if !addresses.contains(&row.address) {
                        addresses.push(row.address);
                    }
                }
                let share_bps = part_bps(amount, exposure.total);
                if addresses.is_empty() || share_bps < rule.min_share_bps {
                    continue;
                }
                verdicts.push(Verdict {
                    rule: rule.id.clone(),
                    title: rule.title.clone(),
                    risk: rule.verdict,
                    direction: exposure.direction,
                    asset: exposure.asset.clone(),
                    amount,
                    share_bps,
                    nearest,
                    addresses,
                    grounds,
                });
            }
        }
        verdicts.sort_by(|left, right| {
            right
                .risk
                .cmp(&left.risk)
                .then_with(|| right.share_bps.cmp(&left.share_bps))
                .then_with(|| left.rule.cmp(&right.rule))
        });
        verdicts
    }
}

#[cfg(test)]
mod tests {
    use domain::eth::TagSource;

    use super::*;
    use crate::{
        eth::exposure::{ExposureRow, Standing},
        taint::TaintMethod,
    };

    fn row(byte: u8, amount: u64, hops: u32) -> ExposureRow {
        ExposureRow {
            address: Bucket::of_eth(1, &domain::eth::EthAddress::from([byte; 20])),
            standing: Standing::Source,
            amount: U256::from(amount),
            share_bps: amount,
            hops: Some(hops),
            first: Some(100),
            last: Some(200),
        }
    }

    fn exposure(rows: Vec<ExposureRow>) -> Exposure {
        Exposure {
            direction: Direction::Backward,
            method: TaintMethod::Haircut,
            asset: Asset::native(1),
            total: U256::from(10_000),
            unattributed: U256::ZERO,
            rows,
            categories: Vec::new(),
        }
    }

    fn marked(byte: u8, category: &str, risk: Risk, until: Option<u64>) -> BucketMarks {
        BucketMarks::from([(
            Bucket::of_eth(1, &domain::eth::EthAddress::from([byte; 20])),
            vec![Mark {
                category: category.to_owned(),
                name: "x".to_owned(),
                risk,
                confidence: 1.0,
                source: TagSource::heuristic("test", 1),
                note: String::new(),
                since: Some(1),
                until,
            }],
        )])
    }

    fn fired(verdicts: &[Verdict]) -> Vec<&str> {
        verdicts.iter().map(|v| v.rule.as_str()).collect()
    }

    #[test]
    fn the_standard_set_is_valid() {
        assert_eq!(RuleSet::standard().check(), Ok(()));
    }

    #[test]
    fn a_direct_sanction_is_severe_and_an_indirect_one_is_high() {
        let marks = marked(1, "sanctioned_entity", Risk::Severe, None);
        let rules = RuleSet::standard();
        assert_eq!(
            fired(&rules.judge(&[exposure(vec![row(1, 1, 1)])], &marks)),
            vec!["sanctions_direct", "sanctions_indirect"]
        );
        assert_eq!(
            fired(&rules.judge(&[exposure(vec![row(1, 1, 2)])], &marks)),
            vec!["sanctions_indirect"]
        );
    }

    #[test]
    fn a_share_below_the_threshold_does_not_fire() {
        let marks = marked(1, "mixer", Risk::High, None);
        let rules = RuleSet::standard();
        assert_eq!(
            fired(&rules.judge(&[exposure(vec![row(1, 499, 2)])], &marks)),
            vec!["mixer_any"]
        );
        assert_eq!(
            fired(&rules.judge(&[exposure(vec![row(1, 500, 2)])], &marks)),
            vec!["mixer_near", "mixer_any"]
        );
    }

    #[test]
    fn a_listing_lifted_before_the_transfer_does_not_fire() {
        let marks = marked(1, "sanctioned_entity", Risk::Severe, Some(50));
        assert!(
            RuleSet::standard()
                .judge(&[exposure(vec![row(1, 9_000, 1)])], &marks)
                .is_empty()
        );
    }

    #[test]
    fn a_broken_rule_set_is_refused() {
        let mut rules = RuleSet::standard();
        rules.rules[1].id = rules.rules[0].id.clone();
        assert!(rules.check().is_err());
        rules.rules.clear();
        assert!(rules.check().is_err());
    }
}
